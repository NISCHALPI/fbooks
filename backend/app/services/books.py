import asyncio
import hashlib
import logging
import re
import uuid
import weakref
from pathlib import Path

import aiofiles
from fastapi import Request
from sqlalchemy import delete, exists, func, or_, select, update
from sqlalchemy.ext.asyncio import AsyncSession

from app.config import get_settings
from app.models import Book, LibraryItem, User
from app.services import extract
from app.storage import get_storage, make_key

log = logging.getLogger(__name__)

# Reading a book's metadata and cover is the expensive, CPU-bound part of an upload. One semaphore
# per event loop (the server has one; each test gets its own).
MAX_PARALLEL_EXTRACTIONS = 2
_extraction_slots: weakref.WeakKeyDictionary = weakref.WeakKeyDictionary()


def _extraction_slot() -> asyncio.Semaphore:
    loop = asyncio.get_running_loop()
    if loop not in _extraction_slots:
        _extraction_slots[loop] = asyncio.Semaphore(MAX_PARALLEL_EXTRACTIONS)
    return _extraction_slots[loop]


class IngestError(Exception):
    def __init__(self, status: int, code: str, **extra) -> None:
        super().__init__(code)
        self.status, self.code, self.extra = status, code, extra


# ---- upload ---------------------------------------------------------------------------


async def receive_upload(request: Request, dest: Path, max_bytes: int) -> tuple[str, int]:
    """Stream the raw request body to disk, hashing as we go and enforcing the cap on bytes
    actually received (Content-Length can lie or be absent with chunked encoding)."""
    digest, size = hashlib.sha256(), 0
    async with aiofiles.open(dest, "wb") as f:
        async for chunk in request.stream():
            size += len(chunk)
            if size > max_bytes:
                raise IngestError(413, "file_too_large", max_bytes=max_bytes)
            digest.update(chunk)
            await f.write(chunk)
    if size == 0:
        raise IngestError(400, "empty_upload")
    return digest.hexdigest(), size


def _clean(value: str | None, limit: int) -> str | None:
    """Metadata comes out of the uploaded file. Postgres text can't hold NUL."""
    if value is None:
        return None
    return value.replace("\x00", "").strip()[:limit] or None


def _fallback_title(filename: str) -> str:
    stem = re.sub(r"[_\-.]+", " ", Path(filename).stem).strip()
    return stem or "Untitled"


async def _lock_blob(db: AsyncSession, sha: str) -> None:
    """Serialise everything that creates or removes the blob for this content hash. Held until
    the surrounding transaction ends."""
    await db.execute(select(func.pg_advisory_xact_lock(func.hashtextextended(sha, 0))))


async def ingest_book(
    db: AsyncSession, user: User, tmp: Path, sha: str, size: int, filename: str
) -> Book:
    fmt = await asyncio.to_thread(extract.sniff_format, tmp)
    if fmt is None:
        raise IngestError(415, "unsupported_format")
    try:
        async with _extraction_slot():
            meta = await (
                extract.extract_pdf(tmp)
                if fmt == "pdf"
                else asyncio.to_thread(extract.extract_epub, tmp)
            )
    except extract.InvalidBook as e:
        raise IngestError(422, "invalid_file", reason=str(e)[:200]) from e

    settings, storage = get_settings(), get_storage()
    file_key = make_key("books", sha, fmt)
    cover_key = make_key("covers", sha, "webp") if meta.cover_webp else None
    book = Book(
        owner_id=user.id,
        title=_clean(meta.title, 500) or _clean(_fallback_title(filename), 500) or "Untitled",
        author=_clean(meta.author, 500),
        description=_clean(meta.description, 5000),
        language=_clean(meta.language, 35),
        format=fmt,
        file_key=file_key,
        cover_key=cover_key,
        size_bytes=size,
        sha256=sha,
        has_text_layer=meta.has_text_layer,
    )
    blobs_written = False
    try:
        await _lock_blob(db, sha)
        dup = (
            await db.execute(select(Book.id).where(Book.owner_id == user.id, Book.sha256 == sha))
        ).scalar_one_or_none()
        if dup:
            raise IngestError(409, "duplicate", book_id=str(dup))
        # Atomic quota claim: two parallel uploads cannot both squeeze under the limit.
        used = (
            await db.execute(
                update(User)
                .where(User.id == user.id, User.storage_used + size <= settings.user_quota_bytes)
                .values(storage_used=User.storage_used + size)
                .returning(User.storage_used)
            )
        ).scalar_one_or_none()
        if used is None:
            raise IngestError(413, "quota_exceeded", quota_bytes=settings.user_quota_bytes)

        db.add(book)
        await db.flush()
        db.add(LibraryItem(user_id=user.id, book_id=book.id))
        await db.flush()

        blobs_written = True
        await asyncio.to_thread(storage.put, tmp, file_key)
        if cover_key and meta.cover_webp:
            await asyncio.to_thread(storage.put_bytes, meta.cover_webp, cover_key)
        await db.commit()
    except BaseException:
        if blobs_written:  # still holding the lock: drop blobs nobody else references
            try:
                others = await db.scalar(
                    select(func.count())
                    .select_from(Book)
                    .where(Book.sha256 == sha, Book.id != book.id)
                )
                if not others:
                    storage.delete(file_key)
                    if cover_key:
                        storage.delete(cover_key)
            except Exception:  # noqa: BLE001 - best effort; an orphaned blob is harmless
                log.warning(
                    "could not clean up blobs for %s after failed ingest", sha, exc_info=True
                )
        await db.rollback()
        raise
    user.storage_used = used
    return book


# ---- access ---------------------------------------------------------------------------


async def get_accessible_book(db: AsyncSession, user: User, book_id: uuid.UUID) -> Book | None:
    """A book is readable by its owner, by anyone who has it in their library (this survives
    unpublishing), and by every member while it is public. Admins can also read a book while it
    is waiting for their review, and only then. Anything else is "not found"."""
    in_library = exists().where(LibraryItem.user_id == user.id, LibraryItem.book_id == Book.id)
    allowed = [Book.owner_id == user.id, Book.visibility == "public", in_library]
    if user.role == "admin":
        allowed.append(Book.visibility == "pending")
    return (
        await db.execute(select(Book).where(Book.id == book_id, or_(*allowed)))
    ).scalar_one_or_none()


# ---- delete ---------------------------------------------------------------------------


async def delete_book(db: AsyncSession, user: User, book: Book) -> None:
    if book.owner_id != user.id:
        raise IngestError(403, "not_owner")
    if book.visibility == "public":
        raise IngestError(409, "unpublish_first")
    # Other members may have it in their library (it was public once). Deleting would cascade
    # away their library entry, progress and annotations, so refuse while anyone still uses it.
    others = await db.scalar(
        select(func.count())
        .select_from(LibraryItem)
        .where(LibraryItem.book_id == book.id, LibraryItem.user_id != user.id)
    )
    if others:
        raise IngestError(409, "in_use_by_others", members=others)
    sha, size, file_key, cover_key = book.sha256, book.size_bytes, book.file_key, book.cover_key

    await _lock_blob(db, sha)
    await db.execute(delete(Book).where(Book.id == book.id))
    await db.execute(
        update(User)
        .where(User.id == user.id)
        .values(storage_used=func.greatest(User.storage_used - size, 0))
    )
    await db.commit()

    # Second transaction: re-count under the lock, because another upload of the same bytes may
    # have slipped in between. Only remove blobs nobody references any more.
    await _lock_blob(db, sha)
    refs = await db.scalar(select(func.count()).select_from(Book).where(Book.sha256 == sha))
    if not refs:
        storage = get_storage()
        storage.delete(file_key)
        if cover_key:
            storage.delete(cover_key)
    await db.commit()
