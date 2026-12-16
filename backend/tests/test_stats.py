from datetime import UTC, date, datetime, timedelta

import pytest
from sqlalchemy import insert, select, update

from app.db import get_engine
from app.models import ReadingSession, User
from app.routers.stats import streaks
from tests.conftest import upload
from tests.samples import make_text_pdf

D = date(2026, 6, 15)


def days(*ago: int) -> set[date]:
    return {D - timedelta(days=n) for n in ago}


@pytest.mark.parametrize(
    ("active", "expected"),
    [
        (set(), (0, 0)),
        (days(0), (1, 1)),
        (days(1), (1, 1)),  # nothing yet today: yesterday's streak still stands
        (days(2), (0, 1)),  # a whole day missed
        (days(0, 1, 2), (3, 3)),
        (days(1, 2, 3, 4), (4, 4)),
        (days(0, 1, 10, 11, 12, 13, 14), (2, 5)),
    ],
)
def test_streaks(active, expected):
    assert streaks(active, D) == expected


@pytest.fixture
async def book(alice) -> str:
    r = await upload(alice, make_text_pdf(pages=3))
    assert r.status_code == 201, r.text
    return r.json()["id"]


async def start(c, book: str) -> int:
    r = await c.post(f"/api/books/{book}/sessions")
    assert r.status_code == 201, r.text
    return r.json()["id"]


async def save(c, book: str, sid: int, seconds: int):
    return await c.put(f"/api/books/{book}/sessions/{sid}", json={"seconds": seconds})


async def test_session_time_never_goes_down_and_repeats_do_not_add(alice, book):
    sid = await start(alice, book)
    assert (await save(alice, book, sid, 40)).json()["seconds"] == 40
    assert (await save(alice, book, sid, 40)).json()["seconds"] == 40
    assert (await save(alice, book, sid, 10)).json()["seconds"] == 40


async def test_session_time_is_capped_by_time_that_really_passed(alice, book):
    sid = await start(alice, book)
    assert 60 <= (await save(alice, book, sid, 80_000)).json()["seconds"] <= 65
    async with get_engine().begin() as conn:
        await conn.execute(
            update(ReadingSession).values(started_at=datetime.now(UTC) - timedelta(hours=1))
        )
    assert 3600 <= (await save(alice, book, sid, 80_000)).json()["seconds"] <= 3670


@pytest.mark.parametrize("seconds", [-1, 100_000])
async def test_session_bad_input(alice, book, seconds):
    sid = await start(alice, book)
    assert (await save(alice, book, sid, seconds)).status_code == 422


async def test_sessions_are_private(alice, bob, book):
    sid = await start(alice, book)
    assert (await bob.post(f"/api/books/{book}/sessions")).status_code == 404
    assert (await save(bob, book, sid, 30)).status_code == 404
    mine = (await upload(bob, make_text_pdf(pages=2))).json()["id"]
    assert (await save(bob, mine, sid, 30)).status_code == 404


async def test_days_are_the_readers_local_days(alice, book):
    now = datetime.now(UTC)
    late = (now - timedelta(days=5)).replace(hour=23, minute=30, second=0, microsecond=0)
    async with get_engine().begin() as conn:
        uid = await conn.scalar(select(User.id).where(User.email == "alice@example.com"))
        await conn.execute(
            insert(ReadingSession).values(user_id=uid, book_id=book, started_at=late, seconds=600)
        )

    async def day_read(tz: str) -> list[str]:
        r = await alice.get("/api/stats", params={"tz": tz})
        assert r.status_code == 200, r.text
        return [d["day"] for d in r.json()["days"] if d["seconds"]]

    assert await day_read("UTC") == [late.date().isoformat()]
    # 23:30 UTC is already the next morning in Kathmandu (+5:45).
    assert await day_read("Asia/Kathmandu") == [(late.date() + timedelta(days=1)).isoformat()]


async def test_bad_timezone(alice):
    r = await alice.get("/api/stats", params={"tz": "Mars/Olympus_Mons"})
    assert r.status_code == 422


async def test_summary(alice, book):
    empty = (await alice.get("/api/stats")).json()
    assert (empty["total_seconds"], empty["current_streak"], empty["finished"]) == (0, 0, 0)
    assert empty["continue_reading"] == []
    assert len(empty["days"]) == 30
    assert empty["year"] == []

    await save(alice, book, await start(alice, book), 60)
    r = await alice.put(f"/api/books/{book}/progress", json={"locator": "p2@0.000", "percent": 40})
    s = (await alice.get("/api/stats")).json()
    assert (s["total_seconds"], s["week_seconds"], s["month_seconds"]) == (60, 60, 60)
    assert (s["current_streak"], s["longest_streak"]) == (1, 1)
    assert [b["id"] for b in s["continue_reading"]] == [book]
    assert [d["seconds"] for d in s["year"]] == [60]
    listed = (await alice.get("/api/books")).json()["items"][0]
    assert listed["progress_percent"] == 40 and listed["last_read_at"] is not None

    await alice.put(
        f"/api/books/{book}/progress",
        json={"locator": "p3@0.900", "percent": 100, "base": r.json()["updated_at"]},
    )
    s = (await alice.get("/api/stats")).json()
    assert s["continue_reading"] == []
    assert s["finished"] == 1


async def test_stats_are_your_own(alice, bob, book):
    await save(alice, book, await start(alice, book), 60)
    assert (await bob.get("/api/stats")).json()["total_seconds"] == 0
