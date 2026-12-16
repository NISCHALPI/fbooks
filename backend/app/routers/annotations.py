"""Bookmarks, highlights and notes. Always private to the member who made them."""

import uuid
from datetime import datetime
from typing import Annotated, Literal

from fastapi import APIRouter, Depends, HTTPException
from pydantic import BaseModel, ConfigDict, Field, StringConstraints
from sqlalchemy import delete, func, select, update

from app.deps import DB, CurrentUser, require_user
from app.models import Annotation
from app.services.books import get_accessible_book

router = APIRouter(
    prefix="/api/books/{book_id}/annotations",
    tags=["annotations"],
    dependencies=[Depends(require_user)],
)

MAX_PER_BOOK = 5000

Kind = Literal["bookmark", "highlight", "note"]
# A fixed palette: the client turns these into colours, so free text never reaches SVG or CSS.
Color = Literal["yellow", "green", "blue", "pink"]


def _no_nul(max_length: int, min_length: int = 0):
    # Postgres text and jsonb cannot hold U+0000; refuse it here instead of failing in the insert.
    return StringConstraints(min_length=min_length, max_length=max_length, pattern=r"^[^\x00]*$")


Locator = Annotated[str, _no_nul(2000, 1)]
Label = Annotated[str, _no_nul(300)]
Quote = Annotated[str, _no_nul(2000)]
Note = Annotated[str, _no_nul(10_000)]


class AnnotationIn(BaseModel):
    model_config = ConfigDict(extra="forbid")

    kind: Kind
    # An EPUB CFI (a range, for highlights) or a PDF position. Opaque to the server.
    locator: Locator
    # Stored with it so the list can be sorted and labelled without opening the book.
    percent: Annotated[float, Field(ge=0, le=100)]
    label: Label = ""
    quote: Quote | None = None
    note: Note | None = None
    color: Color | None = None


class AnnotationPatch(BaseModel):
    model_config = ConfigDict(extra="forbid")

    note: Note | None = None
    color: Color | None = None


class AnnotationOut(BaseModel):
    id: uuid.UUID
    kind: Kind
    locator: str
    percent: float
    label: str
    quote: str | None
    note: str | None
    color: Color | None
    created_at: datetime
    updated_at: datetime


def _out(a: Annotation) -> AnnotationOut:
    return AnnotationOut(
        id=a.id,
        kind=a.kind,
        locator=a.locator["loc"],
        percent=a.locator["percent"],
        label=a.locator.get("label", ""),
        quote=a.quote,
        note=a.note,
        color=a.color,
        created_at=a.created_at,
        updated_at=a.updated_at,
    )


async def _check_access(db, user, book_id: uuid.UUID) -> None:
    if await get_accessible_book(db, user, book_id) is None:
        raise HTTPException(404, "Book not found")


@router.get("")
async def list_annotations(book_id: uuid.UUID, db: DB, user: CurrentUser) -> list[AnnotationOut]:
    await _check_access(db, user, book_id)
    rows = await db.scalars(
        select(Annotation)
        .where(Annotation.user_id == user.id, Annotation.book_id == book_id)
        .order_by(Annotation.locator["percent"].as_float(), Annotation.created_at)
    )
    return [_out(a) for a in rows]


@router.post("", status_code=201)
async def create_annotation(
    book_id: uuid.UUID, body: AnnotationIn, db: DB, user: CurrentUser
) -> AnnotationOut:
    await _check_access(db, user, book_id)
    count = await db.scalar(
        select(func.count())
        .select_from(Annotation)
        .where(Annotation.user_id == user.id, Annotation.book_id == book_id)
    )
    if (count or 0) >= MAX_PER_BOOK:
        raise HTTPException(409, {"code": "too_many_annotations", "max": MAX_PER_BOOK})
    a = Annotation(
        user_id=user.id,
        book_id=book_id,
        kind=body.kind,
        locator={"loc": body.locator, "percent": body.percent, "label": body.label},
        quote=body.quote,
        note=body.note,
        color=body.color,
    )
    db.add(a)
    await db.flush()
    await db.refresh(a)
    out = _out(a)
    await db.commit()
    return out


@router.patch("/{annotation_id}")
async def update_annotation(
    book_id: uuid.UUID, annotation_id: uuid.UUID, body: AnnotationPatch, db: DB, user: CurrentUser
) -> AnnotationOut:
    await _check_access(db, user, book_id)
    a = (
        await db.scalars(
            update(Annotation)
            .where(
                Annotation.id == annotation_id,
                Annotation.user_id == user.id,
                Annotation.book_id == book_id,
            )
            .values(**body.model_dump(exclude_unset=True), updated_at=func.now())
            .returning(Annotation)
        )
    ).first()
    if a is None:
        raise HTTPException(404, "Annotation not found")
    out = _out(a)
    await db.commit()
    return out


@router.delete("/{annotation_id}", status_code=204)
async def delete_annotation(
    book_id: uuid.UUID, annotation_id: uuid.UUID, db: DB, user: CurrentUser
) -> None:
    await _check_access(db, user, book_id)
    gone = await db.scalar(
        delete(Annotation)
        .where(
            Annotation.id == annotation_id,
            Annotation.user_id == user.id,
            Annotation.book_id == book_id,
        )
        .returning(Annotation.id)
    )
    if gone is None:
        raise HTTPException(404, "Annotation not found")
    await db.commit()
