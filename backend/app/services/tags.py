"""Tag trees. One tree of admin-curated catalog tags (owner None) and one per member.

A tree is small, so every operation loads its whole scope and does the checks in Python. Every
mutation first takes that scope's advisory lock: otherwise two concurrent moves could each pass
the cycle check and together form a cycle.
"""

import re
import unicodedata
import uuid
from collections import defaultdict

from sqlalchemy import delete, func, literal, select, update
from sqlalchemy.dialects.postgresql import insert as pg_insert
from sqlalchemy.ext.asyncio import AsyncSession

from app.models import BookTag, LibraryItemTag, Tag, TagAlias

MAX_DEPTH = 4
MAX_TAGS_PER_SCOPE = 2000


class TagError(Exception):
    def __init__(self, status: int, code: str, **extra) -> None:
        super().__init__(code)
        self.status, self.code, self.extra = status, code, extra


def slugify(name: str) -> str:
    s = unicodedata.normalize("NFKC", name).lower()
    return re.sub(r"[\W_]+", "-", s).strip("-")[:120] or "tag"


class Tree:
    def __init__(self, tags: list[Tag]) -> None:
        self.by_id = {t.id: t for t in tags}
        self.children: dict[uuid.UUID | None, list[Tag]] = defaultdict(list)
        for t in tags:
            self.children[t.parent_id].append(t)

    def get(self, tag_id: uuid.UUID) -> Tag:
        tag = self.by_id.get(tag_id)
        if tag is None:
            raise TagError(404, "tag_not_found")
        return tag

    def depth(self, tag_id: uuid.UUID | None) -> int:
        """1 for a root tag, 0 for "no parent"."""
        n = 0
        while tag_id is not None:
            n += 1
            tag_id = self.by_id[tag_id].parent_id
        return n

    def height(self, tag_id: uuid.UUID) -> int:
        return 1 + max((self.height(c.id) for c in self.children[tag_id]), default=0)

    def subtree(self, tag_id: uuid.UUID) -> set[uuid.UUID]:
        out = {tag_id}
        for c in self.children[tag_id]:
            out |= self.subtree(c.id)
        return out

    def check_name_free(
        self, name: str, parent_id: uuid.UUID | None, but: uuid.UUID | None = None
    ) -> None:
        for t in self.children[parent_id]:
            if t.id != but and t.name.lower() == name.lower():
                raise TagError(409, "name_taken", names=[t.name])


def _scope(owner_id: uuid.UUID | None):
    return Tag.owner_id.is_(None) if owner_id is None else Tag.owner_id == owner_id


async def load(db: AsyncSession, owner_id: uuid.UUID | None) -> Tree:
    rows = await db.scalars(
        select(Tag).where(_scope(owner_id)).order_by(Tag.sort_order, func.lower(Tag.name))
    )
    return Tree(list(rows))


async def locked(db: AsyncSession, owner_id: uuid.UUID | None) -> Tree:
    key = f"tags:{owner_id or 'catalog'}"
    await db.execute(select(func.pg_advisory_xact_lock(func.hashtextextended(key, 0))))
    return await load(db, owner_id)


async def create(
    db: AsyncSession, owner_id: uuid.UUID | None, name: str, parent_id: uuid.UUID | None
) -> Tag:
    tree = await locked(db, owner_id)
    if len(tree.by_id) >= MAX_TAGS_PER_SCOPE:
        raise TagError(409, "too_many_tags")
    if parent_id is not None:
        tree.get(parent_id)
    if tree.depth(parent_id) + 1 > MAX_DEPTH:
        raise TagError(409, "too_deep", max=MAX_DEPTH)
    tree.check_name_free(name, parent_id)
    tag = Tag(owner_id=owner_id, parent_id=parent_id, name=name, slug=slugify(name))
    db.add(tag)
    await db.flush()
    return tag


async def change(db: AsyncSession, owner_id: uuid.UUID | None, tag_id: uuid.UUID, fields: dict):
    tree = await locked(db, owner_id)
    tag = tree.get(tag_id)
    name = fields.get("name") or tag.name
    parent_id = fields.get("parent_id", tag.parent_id)
    if parent_id != tag.parent_id and parent_id is not None:
        tree.get(parent_id)
        if parent_id in tree.subtree(tag_id):
            raise TagError(409, "cycle")
        if tree.depth(parent_id) + tree.height(tag_id) > MAX_DEPTH:
            raise TagError(409, "too_deep", max=MAX_DEPTH)
    tree.check_name_free(name, parent_id, but=tag_id)
    tag.name, tag.slug, tag.parent_id = name, slugify(name), parent_id
    if fields.get("aliases") is not None:
        await db.execute(delete(TagAlias).where(TagAlias.tag_id == tag_id))
        db.add_all(TagAlias(tag_id=tag_id, alias=a) for a in dict.fromkeys(fields["aliases"]))
    await db.flush()


async def _move_uses(db: AsyncSession, src: uuid.UUID, dst: uuid.UUID) -> None:
    await db.execute(
        pg_insert(BookTag)
        .from_select(
            ["book_id", "tag_id"],
            select(BookTag.book_id, literal(dst)).where(BookTag.tag_id == src),
        )
        .on_conflict_do_nothing()
    )
    await db.execute(
        pg_insert(LibraryItemTag)
        .from_select(
            ["user_id", "book_id", "tag_id"],
            select(LibraryItemTag.user_id, LibraryItemTag.book_id, literal(dst)).where(
                LibraryItemTag.tag_id == src
            ),
        )
        .on_conflict_do_nothing()
    )


async def merge(
    db: AsyncSession, owner_id: uuid.UUID | None, tag_id: uuid.UUID, into_id: uuid.UUID
) -> None:
    tree = await locked(db, owner_id)
    tag, into = tree.get(tag_id), tree.get(into_id)
    if into_id in tree.subtree(tag_id):
        raise TagError(409, "cycle")
    children = tree.children[tag_id]
    taken = {t.name.lower() for t in tree.children[into_id]}
    clashes = [c.name for c in children if c.name.lower() in taken]
    if clashes:
        raise TagError(409, "name_taken", names=clashes)
    if tree.depth(into_id) + tree.height(tag_id) - 1 > MAX_DEPTH:
        raise TagError(409, "too_deep", max=MAX_DEPTH)
    await _move_uses(db, tag_id, into_id)
    aliases = set(await db.scalars(select(TagAlias.alias).where(TagAlias.tag_id == tag_id)))
    await db.execute(
        pg_insert(TagAlias)
        .values([{"tag_id": into_id, "alias": a} for a in aliases | {tag.name}])
        .on_conflict_do_nothing()
    )
    await db.execute(update(Tag).where(Tag.parent_id == tag_id).values(parent_id=into.id))
    await db.execute(delete(Tag).where(Tag.id == tag_id))


async def remove(db: AsyncSession, owner_id: uuid.UUID | None, tag_id: uuid.UUID) -> None:
    tree = await locked(db, owner_id)
    tag = tree.get(tag_id)
    parent = tag.parent_id
    siblings = {t.name.lower() for t in tree.children[parent] if t.id != tag_id}
    clashes = [
        c.name for c in tree.children[tag_id] if c.name.lower() in siblings | {tag.name.lower()}
    ]
    if clashes:
        raise TagError(409, "name_taken", names=clashes)
    if parent is not None:
        await _move_uses(db, tag_id, parent)
    elif owner_id is None:
        used = await db.scalar(
            select(func.count()).select_from(BookTag).where(BookTag.tag_id == tag_id)
        )
        if used:
            raise TagError(409, "tag_in_use", books=used)
    await db.execute(update(Tag).where(Tag.parent_id == tag_id).values(parent_id=parent))
    await db.execute(delete(Tag).where(Tag.id == tag_id))
