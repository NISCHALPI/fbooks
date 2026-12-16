import uuid
from collections import defaultdict
from typing import Annotated, Literal

from fastapi import APIRouter, Depends, HTTPException
from pydantic import BaseModel, ConfigDict, Field, StringConstraints
from sqlalchemy import select
from sqlalchemy.exc import IntegrityError

from app.deps import DB, CurrentUser, require_user
from app.models import Book, BookTag, LibraryItemTag, Tag, TagAlias, User
from app.ratelimit import per_user
from app.services import tags as svc

router = APIRouter(prefix="/api/tags", tags=["tags"], dependencies=[Depends(require_user)])

Name = Annotated[
    str,
    StringConstraints(strip_whitespace=True, min_length=1, max_length=100, pattern=r"^[^\x00]+$"),
]
Scope = Literal["catalog", "personal"]


class TagOut(BaseModel):
    id: uuid.UUID
    parent_id: uuid.UUID | None
    name: str
    aliases: list[str]
    # Distinct books under this tag or any tag below it: public books for catalog tags,
    # your own library for personal ones.
    count: int


class TagIn(BaseModel):
    model_config = ConfigDict(extra="forbid")

    scope: Scope
    name: Name
    parent_id: uuid.UUID | None = None


class TagPatch(BaseModel):
    model_config = ConfigDict(extra="forbid")

    name: Name | None = None
    parent_id: uuid.UUID | None = None
    aliases: Annotated[list[Name], Field(max_length=50)] | None = None


class MergeIn(BaseModel):
    into: uuid.UUID


async def _scope_of(db, user: User, tag_id: uuid.UUID) -> uuid.UUID | None:
    """The owner of a tag the caller may change. Someone else's tag does not exist."""
    row = (await db.execute(select(Tag.owner_id).where(Tag.id == tag_id))).first()
    if row is None or row[0] not in (None, user.id):
        raise HTTPException(404, {"code": "tag_not_found"})
    if row[0] is None and user.role != "admin":
        raise HTTPException(403, {"code": "admins_only"})
    return row[0]


async def _run(db, coro):
    try:
        result = await coro
        await db.commit()
        return result
    except svc.TagError as e:
        await db.rollback()
        raise HTTPException(e.status, {"code": e.code, **e.extra}) from e
    except IntegrityError as e:
        await db.rollback()
        raise HTTPException(409, {"code": "name_taken"}) from e


@router.get("")
async def list_tags(db: DB, user: CurrentUser, scope: Scope) -> list[TagOut]:
    owner = None if scope == "catalog" else user.id
    tree = await svc.load(db, owner)
    if scope == "catalog":
        uses = (
            select(BookTag.tag_id, BookTag.book_id)
            .join(Book, Book.id == BookTag.book_id)
            .where(Book.visibility == "public")
        )
    else:
        uses = select(LibraryItemTag.tag_id, LibraryItemTag.book_id).where(
            LibraryItemTag.user_id == user.id
        )
    books: dict[uuid.UUID, set] = defaultdict(set)
    for tag_id, book_id in (await db.execute(uses)).all():
        node = tag_id
        while node in tree.by_id:
            books[node].add(book_id)
            node = tree.by_id[node].parent_id
    aliases: dict[uuid.UUID, list[str]] = defaultdict(list)
    for tag_id, alias in (
        await db.execute(
            select(TagAlias.tag_id, TagAlias.alias)
            .where(TagAlias.tag_id.in_(tree.by_id))
            .order_by(TagAlias.alias)
        )
    ).all():
        aliases[tag_id].append(alias)
    return [
        TagOut(
            id=t.id,
            parent_id=t.parent_id,
            name=t.name,
            aliases=aliases[t.id],
            count=len(books[t.id]),
        )
        for t in tree.by_id.values()
    ]


class TagCreated(BaseModel):
    id: uuid.UUID


@router.post("", status_code=201, dependencies=[Depends(per_user("new_tags"))])
async def create_tag(body: TagIn, db: DB, user: CurrentUser) -> TagCreated:
    if body.scope == "catalog" and user.role != "admin":
        raise HTTPException(403, {"code": "admins_only"})
    owner = None if body.scope == "catalog" else user.id
    tag = await _run(db, svc.create(db, owner, body.name, body.parent_id))
    return TagCreated(id=tag.id)


@router.patch("/{tag_id}", status_code=204)
async def change_tag(tag_id: uuid.UUID, body: TagPatch, db: DB, user: CurrentUser) -> None:
    owner = await _scope_of(db, user, tag_id)
    await _run(db, svc.change(db, owner, tag_id, body.model_dump(exclude_unset=True)))


@router.post("/{tag_id}/merge", status_code=204)
async def merge_tag(tag_id: uuid.UUID, body: MergeIn, db: DB, user: CurrentUser) -> None:
    owner = await _scope_of(db, user, tag_id)
    await _run(db, svc.merge(db, owner, tag_id, body.into))


@router.delete("/{tag_id}", status_code=204)
async def delete_tag(tag_id: uuid.UUID, db: DB, user: CurrentUser) -> None:
    owner = await _scope_of(db, user, tag_id)
    await _run(db, svc.remove(db, owner, tag_id))
