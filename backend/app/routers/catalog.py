"""The shared catalog: browsing it, getting books into it, and taking them out again.

A book's visibility only changes through conditional updates that name the state it must be in,
so two people acting at once (an owner withdrawing while an admin approves) can't both win.

    private/rejected --submit--> pending --approve--> public
                 pending --withdraw--> private        public --unpublish--> private
                 pending --reject--> rejected         published --take down--> rejected, final
"""

import uuid
from datetime import datetime
from typing import Annotated, Literal

from fastapi import APIRouter, Depends, HTTPException, Query
from pydantic import BaseModel, ConfigDict, Field, StringConstraints
from sqlalchemy import delete, exists, func, or_, select, update
from sqlalchemy.dialects.postgresql import insert as pg_insert

from app.deps import DB, AdminUser, CurrentUser, require_admin, require_user
from app.models import (
    Book,
    BookTag,
    LibraryItem,
    LibraryItemTag,
    Report,
    Tag,
    TagAlias,
    User,
)
from app.ratelimit import per_user
from app.routers.books import BookOut, _accessible, to_out
from app.services import tags as tag_service

router = APIRouter(prefix="/api", tags=["catalog"], dependencies=[Depends(require_user)])
admin_router = APIRouter(
    prefix="/api/admin", tags=["moderation"], dependencies=[Depends(require_admin)]
)

TagIds = Annotated[list[uuid.UUID], Field(max_length=30)]
Reason = Annotated[
    str,
    StringConstraints(strip_whitespace=True, min_length=1, max_length=2000, pattern=r"^[^\x00]+$"),
]


class TagIdsIn(BaseModel):
    model_config = ConfigDict(extra="forbid")

    tag_ids: TagIds


class ReasonIn(BaseModel):
    model_config = ConfigDict(extra="forbid")

    reason: Reason


class BookDetails(BaseModel):
    book: BookOut
    owner_name: str
    in_library: bool
    taken_down: bool
    reject_reason: str | None
    catalog_tags: list[uuid.UUID]
    personal_tags: list[uuid.UUID]


def _wrong_state() -> HTTPException:
    return HTTPException(409, {"code": "wrong_state"})


async def _set_catalog_tags(db, book_id: uuid.UUID, tag_ids: list[uuid.UUID]) -> None:
    # Under the catalog lock, so a tag can't be deleted or merged away between check and insert.
    tree = await tag_service.locked(db, None)
    if not tag_ids:
        raise HTTPException(422, {"code": "tag_required"})
    if not set(tag_ids) <= tree.by_id.keys():
        raise HTTPException(404, {"code": "tag_not_found"})
    await db.execute(delete(BookTag).where(BookTag.book_id == book_id))
    db.add_all(BookTag(book_id=book_id, tag_id=t) for t in set(tag_ids))
    await db.flush()


@router.get("/books/{book_id}/details")
async def book_details(book_id: uuid.UUID, db: DB, user: CurrentUser) -> BookDetails:
    book = await _accessible(db, user, book_id)
    mine = book.owner_id == user.id
    reviewing = user.role == "admin" and book.visibility == "pending"
    catalog_tags: list[uuid.UUID] = []
    if mine or reviewing or book.visibility == "public":
        catalog_tags = list(
            await db.scalars(select(BookTag.tag_id).where(BookTag.book_id == book_id))
        )
    return BookDetails(
        book=to_out(book, user),
        owner_name=await db.scalar(select(User.name).where(User.id == book.owner_id)) or "",
        in_library=await db.get(LibraryItem, (user.id, book_id)) is not None,
        taken_down=book.taken_down,
        reject_reason=book.reject_reason if mine else None,
        catalog_tags=catalog_tags,
        personal_tags=list(
            await db.scalars(
                select(LibraryItemTag.tag_id).where(
                    LibraryItemTag.user_id == user.id, LibraryItemTag.book_id == book_id
                )
            )
        ),
    )


async def _owner_transition(db, user, book_id, from_states: list[str], **values) -> None:
    book = await _accessible(db, user, book_id)
    if book.owner_id != user.id:
        raise HTTPException(403, {"code": "not_owner"})
    moved = await db.scalar(
        update(Book)
        .where(Book.id == book_id, Book.visibility.in_(from_states), ~Book.taken_down)
        .values(**values)
        .returning(Book.id)
    )
    if moved is None:
        raise _wrong_state()


@router.post("/books/{book_id}/submit", status_code=204)
async def submit(book_id: uuid.UUID, body: TagIdsIn, db: DB, user: CurrentUser) -> None:
    await _owner_transition(
        db, user, book_id, ["private", "rejected"], visibility="pending", reject_reason=None
    )
    await _set_catalog_tags(db, book_id, body.tag_ids)
    await db.commit()


@router.post("/books/{book_id}/withdraw", status_code=204)
async def withdraw(book_id: uuid.UUID, db: DB, user: CurrentUser) -> None:
    await _owner_transition(db, user, book_id, ["pending"], visibility="private")
    await db.commit()


@router.post("/books/{book_id}/unpublish", status_code=204)
async def unpublish(book_id: uuid.UUID, db: DB, user: CurrentUser) -> None:
    await _owner_transition(db, user, book_id, ["public"], visibility="private")
    await db.commit()


@router.post("/books/{book_id}/library", status_code=204)
async def add_to_library(book_id: uuid.UUID, db: DB, user: CurrentUser) -> None:
    # FOR SHARE: a takedown updates this row, so it either waits for us (and then removes the
    # library entry) or finishes first (and we see the book is no longer public).
    found = await db.scalar(
        select(Book.id)
        .where(Book.id == book_id, Book.visibility == "public")
        .with_for_update(read=True)
    )
    if found is None:
        raise HTTPException(404, "Book not found")
    await db.execute(
        pg_insert(LibraryItem).values(user_id=user.id, book_id=book_id).on_conflict_do_nothing()
    )
    await db.commit()


@router.delete("/books/{book_id}/library", status_code=204)
async def remove_from_library(book_id: uuid.UUID, db: DB, user: CurrentUser) -> None:
    book = await _accessible(db, user, book_id)
    if book.owner_id == user.id:
        raise HTTPException(409, {"code": "owner_must_delete"})
    await db.execute(
        delete(LibraryItem).where(LibraryItem.user_id == user.id, LibraryItem.book_id == book_id)
    )
    await db.commit()


@router.put("/books/{book_id}/personal-tags", status_code=204)
async def set_personal_tags(book_id: uuid.UUID, body: TagIdsIn, db: DB, user: CurrentUser) -> None:
    tree = await tag_service.locked(db, user.id)
    held = await db.scalar(
        select(LibraryItem.book_id)
        .where(LibraryItem.user_id == user.id, LibraryItem.book_id == book_id)
        .with_for_update(read=True)
    )
    if held is None:
        raise HTTPException(404, "Book not found")
    if not set(body.tag_ids) <= tree.by_id.keys():
        raise HTTPException(404, {"code": "tag_not_found"})
    await db.execute(
        delete(LibraryItemTag).where(
            LibraryItemTag.user_id == user.id, LibraryItemTag.book_id == book_id
        )
    )
    db.add_all(
        LibraryItemTag(user_id=user.id, book_id=book_id, tag_id=t) for t in set(body.tag_ids)
    )
    await db.commit()


@router.post(
    "/books/{book_id}/report", status_code=204, dependencies=[Depends(per_user("reports"))]
)
async def report(book_id: uuid.UUID, body: ReasonIn, db: DB, user: CurrentUser) -> None:
    book = await _accessible(db, user, book_id)
    if book.published_at is None or book.owner_id == user.id:
        raise _wrong_state()
    already = await db.scalar(
        select(
            exists().where(
                Report.book_id == book_id, Report.reporter_id == user.id, Report.status == "open"
            )
        )
    )
    if not already:
        db.add(Report(book_id=book_id, reporter_id=user.id, reason=body.reason))
    await db.commit()


class CatalogItem(BaseModel):
    book: BookOut
    owner_name: str
    in_library: bool
    readers: int = 0  # members who have it in their library, the owner included


class Shelf(BaseModel):
    tag_id: uuid.UUID
    name: str
    total: int
    items: list[CatalogItem]


class CatalogPage(BaseModel):
    items: list[CatalogItem]
    total: int


def _like(q: str) -> str:
    escaped = q.replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_")
    return f"%{escaped}%"


def _readers():
    return (
        select(func.count()).where(LibraryItem.book_id == Book.id).correlate(Book).scalar_subquery()
    )


async def _items(db, user, where, order, limit: int, offset: int = 0) -> list[CatalogItem]:
    mine = exists().where(LibraryItem.user_id == user.id, LibraryItem.book_id == Book.id)
    readers = _readers()
    rows = (
        await db.execute(
            select(Book, User.name, mine, readers)
            .join(User, User.id == Book.owner_id)
            .where(*where)
            .order_by(*order(readers), Book.id)
            .limit(limit)
            .offset(offset)
        )
    ).all()
    return [
        CatalogItem(book=to_out(b, user), owner_name=n, in_library=m, readers=r)
        for b, n, m, r in rows
    ]


CatalogSort = Literal["newest", "title", "author", "popular"]
_ORDERS = {
    "newest": lambda _: [Book.published_at.desc().nulls_last()],
    "title": lambda _: [func.lower(Book.title)],
    "author": lambda _: [func.lower(Book.author).nulls_last(), func.lower(Book.title)],
    "popular": lambda r: [r.desc(), Book.published_at.desc().nulls_last()],
}


@router.get("/catalog")
async def browse(
    db: DB,
    user: CurrentUser,
    q: Annotated[str, Query(max_length=200, pattern=r"^[^\x00]*$")] = "",
    tag: Annotated[list[uuid.UUID], Query(max_length=10)] = [],  # noqa: B006
    sort: CatalogSort = "newest",
    format: Literal["epub", "pdf"] | None = None,
    limit: Annotated[int, Query(ge=1, le=100)] = 48,
    offset: Annotated[int, Query(ge=0)] = 0,
) -> CatalogPage:
    where = [Book.visibility == "public"]
    if format:
        where.append(Book.format == format)
    if tag:
        tree = await tag_service.load(db, None)
        for t in tag:  # each selected tag must match, itself or through a tag below it
            ids = tree.subtree(t) if t in tree.by_id else set()
            where.append(exists().where(BookTag.book_id == Book.id, BookTag.tag_id.in_(ids)))
    if q.strip():
        like = _like(q.strip())
        where.append(
            or_(
                Book.search.op("@@")(func.websearch_to_tsquery("simple", q)),
                # Full-text search matches whole words; these find a title while it's being typed.
                Book.title.ilike(like),
                Book.author.ilike(like),
                exists().where(
                    BookTag.book_id == Book.id,
                    BookTag.tag_id == Tag.id,
                    or_(
                        Tag.name.ilike(like),
                        exists().where(TagAlias.tag_id == Tag.id, TagAlias.alias.ilike(like)),
                    ),
                ),
            )
        )
    total = await db.scalar(select(func.count()).select_from(Book).where(*where))
    return CatalogPage(
        items=await _items(db, user, where, _ORDERS[sort], limit, offset), total=total or 0
    )


@router.get("/catalog/shelves")
async def shelves(
    db: DB,
    user: CurrentUser,
    count: Annotated[int, Query(ge=1, le=8)] = 4,
    per_shelf: Annotated[int, Query(ge=1, le=24)] = 12,
) -> list[Shelf]:
    """The catalog tags with the most books, each with its newest books.

    A tag counts the books tagged with it or anything below it. Once a tag is picked, the tags
    above and below it are skipped, so the shelves don't repeat each other.
    """
    tree = await tag_service.load(db, None)
    tagged: dict[uuid.UUID, set[uuid.UUID]] = {}
    for book_id, tag_id in (
        await db.execute(
            select(BookTag.book_id, BookTag.tag_id)
            .join(Book, Book.id == BookTag.book_id)
            .where(Book.visibility == "public")
        )
    ).all():
        tagged.setdefault(tag_id, set()).add(book_id)
    sizes = {
        t: len(set().union(*(tagged.get(s, set()) for s in tree.subtree(t)))) for t in tree.by_id
    }
    picked: list[uuid.UUID] = []
    taken: set[uuid.UUID] = set()
    for t in sorted(sizes, key=lambda t: (-sizes[t], tree.by_id[t].name.lower())):
        if sizes[t] < 2 or len(picked) == count:
            break
        if t in taken:
            continue
        picked.append(t)
        taken |= tree.subtree(t)
        parent = tree.by_id[t].parent_id
        while parent is not None:
            taken.add(parent)
            parent = tree.by_id[parent].parent_id
    out = []
    for t in picked:
        where = [
            Book.visibility == "public",
            exists().where(BookTag.book_id == Book.id, BookTag.tag_id.in_(tree.subtree(t))),
        ]
        out.append(
            Shelf(
                tag_id=t,
                name=tree.by_id[t].name,
                total=sizes[t],
                items=await _items(db, user, where, _ORDERS["newest"], per_shelf),
            )
        )
    return out


# ---- moderation -----------------------------------------------------------------------


class ReviewItem(BaseModel):
    book: BookOut
    owner_name: str
    catalog_tags: list[uuid.UUID]
    # The same file was taken down before, possibly under another member's name.
    matches_takedown: bool


@admin_router.get("/review")
async def review_queue(db: DB, admin: AdminUser) -> list[ReviewItem]:
    other = Book.__table__.alias()
    seen = exists().where(other.c.sha256 == Book.sha256, other.c.taken_down)
    rows = (
        await db.execute(
            select(Book, User.name, seen)
            .join(User, User.id == Book.owner_id)
            .where(Book.visibility == "pending")
            .order_by(Book.created_at)
        )
    ).all()
    tags: dict[uuid.UUID, list[uuid.UUID]] = {b.id: [] for b, _, _ in rows}
    for book_id, tag_id in (
        await db.execute(select(BookTag.book_id, BookTag.tag_id).where(BookTag.book_id.in_(tags)))
    ).all():
        tags[book_id].append(tag_id)
    return [
        ReviewItem(book=to_out(b, admin), owner_name=n, catalog_tags=tags[b.id], matches_takedown=s)
        for b, n, s in rows
    ]


@admin_router.post("/books/{book_id}/approve", status_code=204)
async def approve(book_id: uuid.UUID, body: TagIdsIn, db: DB) -> None:
    """Publish a pending book with the tags the admin settled on."""
    moved = await db.scalar(
        update(Book)
        .where(Book.id == book_id, Book.visibility == "pending")
        .values(visibility="public", published_at=func.now(), reject_reason=None)
        .returning(Book.id)
    )
    if moved is None:
        raise _wrong_state()
    await _set_catalog_tags(db, book_id, body.tag_ids)
    await db.commit()


@admin_router.post("/books/{book_id}/reject", status_code=204)
async def reject(book_id: uuid.UUID, body: ReasonIn, db: DB) -> None:
    moved = await db.scalar(
        update(Book)
        .where(Book.id == book_id, Book.visibility == "pending")
        .values(visibility="rejected", reject_reason=body.reason)
        .returning(Book.id)
    )
    if moved is None:
        raise _wrong_state()
    await db.commit()


@admin_router.post("/books/{book_id}/takedown", status_code=204)
async def take_down(book_id: uuid.UUID, body: ReasonIn, db: DB) -> None:
    # Any book that was ever published, so unpublishing first doesn't dodge a takedown.
    row = (
        await db.execute(
            update(Book)
            .where(Book.id == book_id, Book.published_at.is_not(None), ~Book.taken_down)
            .values(visibility="rejected", reject_reason=body.reason, taken_down=True)
            .returning(Book.owner_id)
        )
    ).first()
    if row is None:
        raise _wrong_state()
    await db.execute(
        delete(LibraryItem).where(LibraryItem.book_id == book_id, LibraryItem.user_id != row[0])
    )
    await db.execute(
        update(Report)
        .where(Report.book_id == book_id, Report.status == "open")
        .values(status="resolved")
    )
    await db.commit()


class ReportOut(BaseModel):
    id: uuid.UUID
    book_id: uuid.UUID
    title: str
    visibility: str
    reporter_name: str | None
    reason: str
    created_at: datetime


@admin_router.get("/reports")
async def open_reports(db: DB) -> list[ReportOut]:
    rows = (
        await db.execute(
            select(Report, Book.title, Book.visibility, User.name)
            .join(Book, Book.id == Report.book_id)
            .outerjoin(User, User.id == Report.reporter_id)
            .where(Report.status == "open")
            .order_by(Report.created_at)
        )
    ).all()
    return [
        ReportOut(
            id=r.id,
            book_id=r.book_id,
            title=t,
            visibility=v,
            reporter_name=n,
            reason=r.reason,
            created_at=r.created_at,
        )
        for r, t, v, n in rows
    ]


@admin_router.post("/reports/{report_id}/dismiss", status_code=204)
async def dismiss(report_id: uuid.UUID, db: DB) -> None:
    done = await db.scalar(
        update(Report)
        .where(Report.id == report_id, Report.status == "open")
        .values(status="dismissed")
        .returning(Report.id)
    )
    if done is None:
        raise HTTPException(404)
    await db.commit()
