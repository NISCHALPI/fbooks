"""Reading time and the numbers on the stats page."""

import uuid
from datetime import date, timedelta
from typing import Annotated

from fastapi import APIRouter, Depends, HTTPException, Query
from pydantic import BaseModel, Field
from sqlalchemy import Date, cast, exists, func, select, text, update

from app.deps import DB, CurrentUser, require_user
from app.models import Book, LibraryItem, ReadingProgress, ReadingSession
from app.routers.books import BookOut, to_out
from app.services.books import get_accessible_book

router = APIRouter(prefix="/api", tags=["stats"], dependencies=[Depends(require_user)])

FINISHED_PERCENT = 99.5
STREAK_MIN_SECONDS = 60
MAX_SESSION_SECONDS = 24 * 3600
CLOCK_SLACK_SECONDS = 60


class SessionOut(BaseModel):
    id: int
    seconds: int


class SessionIn(BaseModel):
    # The total for this session so far, not an increment, so a retried save can't count twice.
    seconds: Annotated[int, Field(ge=0, le=MAX_SESSION_SECONDS)]


@router.post("/books/{book_id}/sessions", status_code=201)
async def start_session(book_id: uuid.UUID, db: DB, user: CurrentUser) -> SessionOut:
    if await get_accessible_book(db, user, book_id) is None:
        raise HTTPException(404, "Book not found")
    row = ReadingSession(user_id=user.id, book_id=book_id, seconds=0)
    db.add(row)
    await db.flush()
    out = SessionOut(id=row.id, seconds=0)
    await db.commit()
    return out


@router.put("/books/{book_id}/sessions/{session_id}")
async def save_session(
    book_id: uuid.UUID, session_id: int, body: SessionIn, db: DB, user: CurrentUser
) -> SessionOut:
    if await get_accessible_book(db, user, book_id) is None:
        raise HTTPException(404, "Book not found")
    elapsed = func.floor(func.extract("epoch", func.now() - ReadingSession.started_at))
    seconds = await db.scalar(
        update(ReadingSession)
        .where(
            ReadingSession.id == session_id,
            ReadingSession.user_id == user.id,
            ReadingSession.book_id == book_id,
        )
        .values(
            # Never goes down, and never exceeds the time that has really passed.
            seconds=func.greatest(
                ReadingSession.seconds, func.least(body.seconds, elapsed + CLOCK_SLACK_SECONDS)
            )
        )
        .returning(ReadingSession.seconds)
    )
    if seconds is None:
        raise HTTPException(404, "Session not found")
    await db.commit()
    return SessionOut(id=session_id, seconds=seconds)


class DayOut(BaseModel):
    day: date
    seconds: int


YEAR_DAYS = 53 * 7


class StatsOut(BaseModel):
    continue_reading: list[BookOut]
    finished: int
    total_seconds: int
    week_seconds: int
    month_seconds: int
    current_streak: int
    longest_streak: int
    days: list[DayOut]  # the last 30 local days, oldest first, including empty ones
    # Days with reading in the last 53 weeks (371 days), oldest first, for the year heatmap.
    year: list[DayOut]


def streaks(active: set[date], today: date) -> tuple[int, int]:
    """(current, longest) runs of consecutive days. The current run may end yesterday: a streak
    isn't broken until a whole day has passed without reading."""
    longest = run = 0
    previous: date | None = None
    for d in sorted(active):
        run = run + 1 if previous is not None and d - previous == timedelta(days=1) else 1
        longest = max(longest, run)
        previous = d
    current = 0
    d = today if today in active else today - timedelta(days=1)
    while d in active:
        current += 1
        d -= timedelta(days=1)
    return current, longest


@router.get("/stats")
async def get_stats(
    db: DB,
    user: CurrentUser,
    tz: Annotated[str, Query(max_length=100)] = "UTC",
) -> StatsOut:
    # Postgres does the date maths, so Postgres decides which zone names are valid.
    known = await db.scalar(
        text("select exists (select 1 from pg_timezone_names where name = :tz)"), {"tz": tz}
    )
    if not known:
        raise HTTPException(422, {"code": "unknown_timezone"})

    today: date = await db.scalar(select(cast(func.timezone(tz, func.now()), Date)))
    day = cast(func.timezone(tz, ReadingSession.started_at), Date).label("day")
    rows = (
        await db.execute(
            select(day, func.sum(ReadingSession.seconds))
            .where(ReadingSession.user_id == user.id)
            .group_by(text("day"))
        )
    ).all()
    per_day = {d: int(s) for d, s in rows}

    def since(n: int) -> int:
        first = today - timedelta(days=n - 1)
        return sum(s for d, s in per_day.items() if d >= first)

    current, longest = streaks({d for d, s in per_day.items() if s >= STREAK_MIN_SECONDS}, today)

    in_library = (
        select(Book, ReadingProgress.percent)
        .join(ReadingProgress, ReadingProgress.book_id == Book.id)
        .where(
            ReadingProgress.user_id == user.id,
            exists().where(LibraryItem.user_id == user.id, LibraryItem.book_id == Book.id),
        )
    )
    reading = (
        await db.execute(
            in_library.where(
                ReadingProgress.percent > 0, ReadingProgress.percent < FINISHED_PERCENT
            )
            .order_by(ReadingProgress.updated_at.desc())
            .limit(12)
        )
    ).all()
    finished = await db.scalar(
        select(func.count()).select_from(
            in_library.where(ReadingProgress.percent >= FINISHED_PERCENT).subquery()
        )
    )

    return StatsOut(
        continue_reading=[to_out(b, user, pct) for b, pct in reading],
        finished=finished or 0,
        total_seconds=sum(per_day.values()),
        week_seconds=since(7),
        month_seconds=since(30),
        current_streak=current,
        longest_streak=longest,
        days=[
            DayOut(day=d, seconds=per_day.get(d, 0))
            for d in (today - timedelta(days=i) for i in range(29, -1, -1))
        ],
        year=[
            DayOut(day=d, seconds=s)
            for d, s in sorted(per_day.items())
            if d > today - timedelta(days=YEAR_DAYS) and s > 0
        ],
    )
