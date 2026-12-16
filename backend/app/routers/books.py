import asyncio
import re
import uuid
from datetime import datetime
from pathlib import Path
from typing import Annotated, Literal

from fastapi import APIRouter, Depends, HTTPException, Query, Request
from fastapi.responses import FileResponse
from pydantic import BaseModel, Field
from sqlalchemy import exists, func, or_, select, update
from sqlalchemy.dialects.postgresql import insert as pg_insert

from app.config import get_settings
from app.deps import DB, CurrentUser, require_user
from app.models import Book, LibraryItem, LibraryItemTag, ReadingProgress, User
from app.ratelimit import per_user
from app.services import tags as tag_service
from app.services.books import (
    IngestError,
    delete_book,
    get_accessible_book,
    ingest_book,
    receive_upload,
)
from app.storage import get_storage, tmp_dir

router = APIRouter(prefix="/api/books", tags=["books"], dependencies=[Depends(require_user)])

MEDIA_TYPES = {"pdf": "application/pdf", "epub": "application/epub+zip"}


class BookOut(BaseModel):
    id: uuid.UUID
    title: str
    author: str | None
    description: str | None
    language: str | None
    format: str
    size_bytes: int
    has_cover: bool
    has_text_layer: bool | None
    visibility: str
    is_owner: bool
    created_at: datetime
    progress_percent: float | None = None
    last_read_at: datetime | None = None  # filled in on library lists only


def to_out(
    book: Book, user: User, progress: float | None = None, last_read: datetime | None = None
) -> BookOut:
    return BookOut(
        id=book.id,
        title=book.title,
        author=book.author,
        description=book.description,
        language=book.language,
        format=book.format,
        size_bytes=book.size_bytes,
        has_cover=book.cover_key is not None,
        has_text_layer=book.has_text_layer,
        visibility=book.visibility,
        is_owner=book.owner_id == user.id,
        created_at=book.created_at,
        progress_percent=progress,
        last_read_at=last_read,
    )


def _http(e: IngestError) -> HTTPException:
    return HTTPException(e.status, detail={"code": e.code, **e.extra})


async def _accessible(db, user, book_id: uuid.UUID) -> Book:
    book = await get_accessible_book(db, user, book_id)
    if book is None:
        raise HTTPException(404, "Book not found")
    return book


@router.post(
    "",
    status_code=201,
    dependencies=[Depends(per_user("uploads"))],
)
async def upload_book(
    request: Request,
    db: DB,
    user: CurrentUser,
    filename: Annotated[str, Query(max_length=300)] = "book",
) -> BookOut:
    """Raw-body upload (not multipart), so the size cap applies while bytes arrive instead of
    after the framework has already buffered the whole file."""
    settings = get_settings()
    declared = request.headers.get("content-length")
    if declared and declared.isdigit():
        if int(declared) > settings.max_upload_bytes:
            raise HTTPException(
                413, {"code": "file_too_large", "max_bytes": settings.max_upload_bytes}
            )
        if user.storage_used + int(declared) > settings.user_quota_bytes:
            raise HTTPException(413, {"code": "quota_exceeded"})
    tmp = tmp_dir() / f"{uuid.uuid4().hex}.upload"
    try:
        sha, size = await receive_upload(request, tmp, settings.max_upload_bytes)
        book = await ingest_book(db, user, tmp, sha, size, filename)
    except IngestError as e:
        raise _http(e) from e
    finally:
        tmp.unlink(missing_ok=True)
    return to_out(book, user)


class LibraryPage(BaseModel):
    items: list[BookOut]
    total: int


def _like(q: str) -> str:
    escaped = q.replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_")
    return f"%{escaped}%"


LibrarySort = Literal["added", "recent", "title", "author", "progress"]


@router.get("")
async def list_library(
    db: DB,
    user: CurrentUser,
    limit: Annotated[int, Query(ge=1, le=100)] = 50,
    offset: Annotated[int, Query(ge=0)] = 0,
    tag: Annotated[list[uuid.UUID], Query(max_length=10)] = [],  # noqa: B006
    q: Annotated[str, Query(max_length=200, pattern=r"^[^\x00]*$")] = "",
    sort: LibrarySort = "added",
    reading: bool = False,
) -> LibraryPage:
    """`sort`: added (newest first), recent (last read first), title, author, progress (most
    read first). `reading` keeps only books that are started but not finished."""
    where = [LibraryItem.user_id == user.id]
    if tag:
        tree = await tag_service.load(db, user.id)
        for t in tag:  # each selected tag must match, itself or through a tag below it
            ids = tree.subtree(t) if t in tree.by_id else set()
            where.append(
                exists().where(
                    LibraryItemTag.user_id == user.id,
                    LibraryItemTag.book_id == LibraryItem.book_id,
                    LibraryItemTag.tag_id.in_(ids),
                )
            )
    if q.strip():
        like = _like(q.strip())
        where.append(
            or_(
                Book.search.op("@@")(func.websearch_to_tsquery("simple", q)),
                # Full-text search matches whole words; these find a title while it's being typed.
                Book.title.ilike(like),
                Book.author.ilike(like),
            )
        )
    if reading:
        where += [ReadingProgress.percent > 0, ReadingProgress.percent < 100]
    joined = (
        select(Book, ReadingProgress.percent, ReadingProgress.updated_at)
        .select_from(LibraryItem)
        .join(Book, LibraryItem.book_id == Book.id)
        .outerjoin(
            ReadingProgress,
            (ReadingProgress.book_id == Book.id) & (ReadingProgress.user_id == user.id),
        )
        .where(*where)
    )
    order = {
        "added": [LibraryItem.added_at.desc()],
        "recent": [ReadingProgress.updated_at.desc().nulls_last(), LibraryItem.added_at.desc()],
        "title": [func.lower(Book.title)],
        "author": [func.lower(Book.author).nulls_last(), func.lower(Book.title)],
        "progress": [ReadingProgress.percent.desc().nulls_last(), LibraryItem.added_at.desc()],
    }[sort]
    total = await db.scalar(select(func.count()).select_from(joined.subquery()))
    rows = (await db.execute(joined.order_by(*order, Book.id).limit(limit).offset(offset))).all()
    return LibraryPage(items=[to_out(b, user, pct, at) for b, pct, at in rows], total=total or 0)


@router.get("/{book_id}")
async def get_book(book_id: uuid.UUID, db: DB, user: CurrentUser) -> BookOut:
    return to_out(await _accessible(db, user, book_id), user)


class BookPatch(BaseModel):
    title: Annotated[str, Field(min_length=1, max_length=500)] | None = None
    author: Annotated[str, Field(max_length=500)] | None = None
    description: Annotated[str, Field(max_length=5000)] | None = None
    language: Annotated[str, Field(max_length=35)] | None = None


@router.patch("/{book_id}")
async def patch_book(book_id: uuid.UUID, body: BookPatch, db: DB, user: CurrentUser) -> BookOut:
    book = await _accessible(db, user, book_id)
    if book.owner_id != user.id:
        raise HTTPException(403, "Only the owner can edit this book")
    values = body.model_dump(exclude_unset=True)
    if values.get("title", "") is None:
        del values["title"]  # title can't be cleared
    if values:
        # One conditional statement, so an edit can't slip in as the book is being approved.
        edited = await db.scalar(
            update(Book)
            .where(Book.id == book_id, Book.visibility.in_(["private", "rejected"]))
            .values(**values)
            .returning(Book.id)
        )
        if edited is None:
            # What the admin approves is what members see; unpublish or withdraw to edit.
            raise HTTPException(409, {"code": "locked_while_shared"})
        await db.refresh(book)
    await db.commit()
    return to_out(book, user)


@router.delete("/{book_id}", status_code=204)
async def remove_book(book_id: uuid.UUID, db: DB, user: CurrentUser) -> None:
    book = await _accessible(db, user, book_id)
    try:
        await delete_book(db, user, book)
    except IngestError as e:
        raise _http(e) from e


def _download_name(book: Book) -> str:
    stem = re.sub(r"[^\w .,()-]+", "", book.title).strip()[:80] or "book"
    return f"{stem}.{book.format}"


@router.get("/{book_id}/file")
async def book_file(book_id: uuid.UUID, db: DB, user: CurrentUser) -> FileResponse:
    """Auth-checked, Range-capable (HTTP 206) stream of the original file."""
    book = await _accessible(db, user, book_id)
    await db.commit()  # release the connection before streaming the body
    path = get_storage().path(book.file_key)
    if not await asyncio.to_thread(path.is_file):
        raise HTTPException(404, "File missing from storage")
    return FileResponse(
        path,
        media_type=MEDIA_TYPES[book.format],
        filename=_download_name(book),
        content_disposition_type="inline",
        headers={
            "Cache-Control": "private, max-age=3600",
            "X-Content-Type-Options": "nosniff",
            "Content-Security-Policy": "default-src 'none'; sandbox",
        },
    )


@router.get("/{book_id}/cover")
async def book_cover(book_id: uuid.UUID, db: DB, user: CurrentUser) -> FileResponse:
    book = await _accessible(db, user, book_id)
    await db.commit()
    if not book.cover_key:
        raise HTTPException(404, "No cover")
    path: Path = get_storage().path(book.cover_key)
    if not await asyncio.to_thread(path.is_file):
        raise HTTPException(404, "No cover")
    return FileResponse(
        path,
        media_type="image/webp",
        headers={"Cache-Control": "private, max-age=86400", "X-Content-Type-Options": "nosniff"},
    )


class ProgressIn(BaseModel):
    # An EPUB CFI or a PDF position; opaque to the server.
    locator: Annotated[str, Field(min_length=1, max_length=2000)]
    percent: Annotated[float, Field(ge=0, le=100)]
    # The `updated_at` this device last saw. The save only applies if nobody has written since,
    # so a stale device (an idle tab, an offline phone) can't overwrite a further position.
    # Null means "I have never saved this book".
    base: datetime | None = None


class ProgressOut(BaseModel):
    locator: str | None
    percent: float
    updated_at: datetime | None


def _progress_out(row: ReadingProgress | None) -> ProgressOut:
    if row is None:
        return ProgressOut(locator=None, percent=0, updated_at=None)
    return ProgressOut(locator=row.locator, percent=row.percent, updated_at=row.updated_at)


@router.get("/{book_id}/progress")
async def get_progress(book_id: uuid.UUID, db: DB, user: CurrentUser) -> ProgressOut:
    await _accessible(db, user, book_id)
    return _progress_out(await db.get(ReadingProgress, (user.id, book_id)))


@router.put("/{book_id}/progress", responses={409: {"description": "Saved elsewhere since `base`"}})
async def put_progress(
    book_id: uuid.UUID, body: ProgressIn, db: DB, user: CurrentUser
) -> ProgressOut:
    """Save the reading position (compare-and-set on `base`, one atomic statement).

    409 carries the current position so the client can offer it instead of overwriting it."""
    await _accessible(db, user, book_id)
    stmt = pg_insert(ReadingProgress).values(
        user_id=user.id, book_id=book_id, locator=body.locator, percent=body.percent
    )
    stmt = stmt.on_conflict_do_update(
        index_elements=["user_id", "book_id"],
        set_={
            "locator": stmt.excluded.locator,
            "percent": stmt.excluded.percent,
            "updated_at": func.now(),
        },
        where=ReadingProgress.updated_at == body.base,
    ).returning(ReadingProgress)
    row = (await db.execute(stmt)).scalars().first()
    if row is None:
        current = await db.get(ReadingProgress, (user.id, book_id), populate_existing=True)
        await db.commit()
        raise HTTPException(
            409,
            detail={
                "code": "progress_conflict",
                "current": _progress_out(current).model_dump(mode="json"),
            },
        )
    out = _progress_out(row)
    await db.commit()
    return out
