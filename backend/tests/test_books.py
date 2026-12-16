import asyncio
import io

import httpx
import pytest
from PIL import Image
from sqlalchemy import select, text

from app.config import get_settings
from app.db import get_sessionmaker
from app.models import User
from app.storage import get_storage, tmp_dir
from tests.conftest import join, make_client, upload
from tests.samples import (
    make_epub,
    make_scanned_pdf,
    make_text_pdf,
)


async def storage_used(email: str) -> int:
    async with get_sessionmaker()() as db:
        return (await db.execute(select(User.storage_used).where(User.email == email))).scalar_one()


def no_temp_files() -> bool:
    return not list(tmp_dir().iterdir())


# ---- happy paths ----------------------------------------------------------------------


async def test_text_pdf_metadata_cover_and_text_layer(alice) -> None:
    r = await upload(alice, make_text_pdf("t1"), "whatever.pdf")
    assert r.status_code == 201, r.text
    b = r.json()
    assert (b["title"], b["author"], b["format"]) == ("Real Analysis", "W. Rudin", "pdf")
    assert b["description"] == "A test subject"
    assert b["has_text_layer"] is True and b["has_cover"] is True
    assert b["visibility"] == "private" and b["is_owner"] is True
    assert no_temp_files()

    cover = await alice.get(f"/api/books/{b['id']}/cover")
    assert cover.status_code == 200 and cover.headers["content-type"] == "image/webp"
    assert "private" in cover.headers["cache-control"]
    w, h = Image.open(io.BytesIO(cover.content)).size
    assert w <= 400 and h <= 600


async def test_file_roundtrip_and_range_requests(alice) -> None:
    data = make_text_pdf("t2")
    book = (await upload(alice, data)).json()
    full = await alice.get(f"/api/books/{book['id']}/file")
    assert full.status_code == 200 and full.content == data
    assert full.headers["content-type"] == "application/pdf"
    assert full.headers["accept-ranges"] == "bytes"
    assert full.headers["x-content-type-options"] == "nosniff"

    part = await alice.get(f"/api/books/{book['id']}/file", headers={"Range": "bytes=10-49"})
    assert part.status_code == 206 and part.content == data[10:50]
    assert part.headers["content-range"] == f"bytes 10-49/{len(data)}"
    tail = await alice.get(f"/api/books/{book['id']}/file", headers={"Range": "bytes=-20"})
    assert tail.status_code == 206 and tail.content == data[-20:]


async def test_scanned_pdf_is_flagged_without_text_layer(alice) -> None:
    b = (await upload(alice, make_scanned_pdf("s1"), "scan.pdf")).json()
    assert b["has_text_layer"] is False and b["has_cover"] is True


async def test_epub_metadata_and_cover(alice) -> None:
    r = await upload(alice, make_epub("e1"), "x.epub")
    assert r.status_code == 201, r.text
    b = r.json()
    assert (b["title"], b["author"], b["language"], b["format"]) == (
        "Functional Analysis", "P. Lax", "en", "epub",
    )  # fmt: skip
    assert b["description"] == "A fine book"  # html stripped
    assert b["has_cover"] is True
    file = await alice.get(f"/api/books/{b['id']}/file")
    assert file.headers["content-type"] == "application/epub+zip"


async def test_title_falls_back_to_filename(alice) -> None:
    pdf = make_text_pdf("fb", title="", author="")
    b = (await upload(alice, pdf, "my_great-book.pdf")).json()
    assert b["title"] == "my great book"


# ---- hostile input --------------------------------------------------------------------


async def test_epub_external_entity_is_not_resolved(alice) -> None:
    doctype = '<!DOCTYPE package [<!ENTITY xxe SYSTEM "file:///etc/passwd">]>\n'
    epub = make_epub("xxe", title="&xxe;", doctype=doctype)
    r = await upload(alice, epub, "evil.epub")
    body = r.text
    assert "root:" not in body, "file contents leaked into the response"
    if r.status_code == 201:
        assert "root:" not in (r.json()["title"] or "")


@pytest.mark.parametrize(
    ("data", "name", "status", "code"),
    [
        (b"MZ\x90\x00 this is an executable", "totally-a-book.pdf", 415, "unsupported_format"),
        (b"just some text pretending to be an epub", "x.epub", 415, "unsupported_format"),
        (make_epub("m", mimetype=b"application/zip"), "x.epub", 415, "unsupported_format"),
        (b"%PDF-1.4\nthis is not really a pdf at all\n", "x.pdf", 422, "invalid_file"),
    ],
)
async def test_rejects_bad_files(alice, data, name, status, code) -> None:
    r = await upload(alice, data, name)
    assert r.status_code == status and r.json()["detail"]["code"] == code
    assert no_temp_files()
    assert (await alice.get("/api/books")).json()["total"] == 0


async def test_plain_zip_is_not_an_epub(alice) -> None:
    buf = io.BytesIO()
    import zipfile

    with zipfile.ZipFile(buf, "w") as zf:
        zf.writestr("hello.txt", "hi")
    assert (await upload(alice, buf.getvalue(), "a.epub")).status_code == 415


async def test_empty_upload_rejected(alice) -> None:
    r = await upload(alice, b"")
    assert r.status_code == 400 and r.json()["detail"]["code"] == "empty_upload"


async def test_oversize_rejected_by_declared_length(alice, monkeypatch) -> None:
    monkeypatch.setattr(get_settings(), "max_upload_bytes", 2000)
    r = await upload(alice, make_text_pdf("big") + b"0" * 3000)
    assert r.status_code == 413 and r.json()["detail"]["code"] == "file_too_large"
    assert no_temp_files()


async def test_oversize_rejected_when_streamed_without_content_length(alice, monkeypatch) -> None:
    monkeypatch.setattr(get_settings(), "max_upload_bytes", 2000)

    async def chunks():
        for _ in range(10):  # 10 KB, never declared up front
            yield b"%PDF-1.4 " + b"x" * 1000

    r = await alice.post("/api/books", content=chunks())
    assert r.status_code == 413
    assert no_temp_files()


# ---- quota, dedupe, concurrency -------------------------------------------------------


async def test_quota_enforced_and_failed_upload_not_charged(alice, monkeypatch) -> None:
    first = make_text_pdf("q1")
    monkeypatch.setattr(get_settings(), "user_quota_bytes", len(first) + 50)
    assert (await upload(alice, first)).status_code == 201
    r = await upload(alice, make_text_pdf("q2"))
    assert r.status_code == 413 and r.json()["detail"]["code"] == "quota_exceeded"
    assert await storage_used("alice@example.com") == len(first)
    assert (await alice.get("/api/books")).json()["total"] == 1


async def test_parallel_uploads_cannot_both_fit_under_quota(alice, monkeypatch) -> None:
    a, b = make_text_pdf("p1"), make_text_pdf("p2")
    monkeypatch.setattr(get_settings(), "user_quota_bytes", max(len(a), len(b)) + 50)
    ra, rb = await asyncio.gather(upload(alice, a), upload(alice, b))
    assert sorted([ra.status_code, rb.status_code]) == [201, 413]
    assert await storage_used("alice@example.com") <= get_settings().user_quota_bytes


async def test_duplicate_upload_by_same_user_is_409(alice) -> None:
    data = make_text_pdf("d1")
    first = (await upload(alice, data)).json()
    r = await upload(alice, data)
    assert r.status_code == 409
    assert r.json()["detail"] == {"code": "duplicate", "book_id": first["id"]}
    assert await storage_used("alice@example.com") == len(data)


async def test_parallel_duplicate_uploads_yield_one_book(alice) -> None:
    data = make_text_pdf("d2")
    results = await asyncio.gather(*(upload(alice, data) for _ in range(4)))
    assert sorted(r.status_code for r in results) == [201, 409, 409, 409]
    assert (await alice.get("/api/books")).json()["total"] == 1


async def test_shared_blob_is_reference_counted(alice, bob) -> None:
    data = make_text_pdf("shared")
    a = (await upload(alice, data)).json()
    b = (await upload(bob, data)).json()
    assert a["id"] != b["id"]
    key = next(iter(await _keys()))
    assert get_storage().exists(key)

    assert (await alice.delete(f"/api/books/{a['id']}")).status_code == 204
    assert get_storage().exists(key), "bob still references the blob"
    assert (await bob.get(f"/api/books/{b['id']}/file")).content == data

    assert (await bob.delete(f"/api/books/{b['id']}")).status_code == 204
    assert not get_storage().exists(key), "last reference gone: blob removed"
    assert await storage_used("alice@example.com") == 0
    assert await storage_used("bob@example.com") == 0


async def _keys() -> list[str]:
    async with get_sessionmaker()() as db:
        rows = (await db.execute(text("select distinct file_key from books"))).all()
    return [r[0] for r in rows]


# ---- access control -------------------------------------------------------------------


async def test_private_books_are_invisible_to_other_members(alice, bob) -> None:
    book = (await upload(alice, make_text_pdf("priv"))).json()
    bid = book["id"]
    for method, path in [
        ("GET", f"/api/books/{bid}"),
        ("GET", f"/api/books/{bid}/file"),
        ("GET", f"/api/books/{bid}/cover"),
        ("PATCH", f"/api/books/{bid}"),
        ("DELETE", f"/api/books/{bid}"),
    ]:
        r = await bob.request(method, path, json={"title": "x"} if method == "PATCH" else None)
        assert r.status_code == 404, f"{method} {path} -> {r.status_code}"
    assert (await bob.get("/api/books")).json() == {"items": [], "total": 0}


async def test_public_book_readable_but_not_editable_or_deletable_by_others(alice, bob) -> None:
    bid = (await upload(alice, make_text_pdf("pub"))).json()["id"]
    async with get_sessionmaker()() as db:
        await db.execute(text("update books set visibility = 'public'"))
        await db.commit()
    assert (await bob.get(f"/api/books/{bid}/file")).status_code == 200
    assert (await bob.patch(f"/api/books/{bid}", json={"title": "mine"})).status_code == 403
    assert (await bob.delete(f"/api/books/{bid}")).status_code == 403
    # even the owner must unpublish first
    r = await alice.delete(f"/api/books/{bid}")
    assert r.status_code == 409 and r.json()["detail"]["code"] == "unpublish_first"


async def test_library_pagination_newest_first(alice) -> None:
    ids = [(await upload(alice, make_text_pdf(f"l{i}"), f"{i}.pdf")).json()["id"] for i in range(3)]
    page = (await alice.get("/api/books", params={"limit": 2})).json()
    assert page["total"] == 3 and [b["id"] for b in page["items"]] == [ids[2], ids[1]]
    rest = (await alice.get("/api/books", params={"limit": 2, "offset": 2})).json()
    assert [b["id"] for b in rest["items"]] == [ids[0]]
    assert (await alice.get("/api/books", params={"limit": 0})).status_code == 422


async def test_library_search_matches_title_and_author_while_typing(alice) -> None:
    a = (await upload(alice, make_text_pdf("s1", title="Topology", author="Munkres"))).json()["id"]
    b = (await upload(alice, make_text_pdf("s2", title="Algebra", author="Artin"))).json()["id"]
    await upload(alice, make_text_pdf("s3", title="100% Proof_s", author="X"))

    def ids(r: httpx.Response) -> list[str]:
        return [x["id"] for x in r.json()["items"]]

    assert ids(await alice.get("/api/books", params={"q": "topo"})) == [a]
    assert ids(await alice.get("/api/books", params={"q": "ARTIN"})) == [b]
    # LIKE wildcards are matched literally.
    assert (await alice.get("/api/books", params={"q": "%"})).json()["total"] == 1
    assert (await alice.get("/api/books", params={"q": "f_s"})).json()["total"] == 1
    assert (await alice.get("/api/books", params={"q": "nothing"})).json() == {
        "items": [],
        "total": 0,
    }


async def test_library_sorts_and_reading_filter(alice) -> None:
    def make(t: str, au: str | None) -> bytes:
        return make_text_pdf(t, title=t, author=au or "")

    z = (await upload(alice, make("zeta", "Adams"))).json()["id"]
    a = (await upload(alice, make("alpha", "Young"))).json()["id"]
    m = (await upload(alice, make("Mid", "baker"))).json()["id"]

    async def order(**params) -> list[str]:
        r = await alice.get("/api/books", params=params)
        assert r.status_code == 200, r.text
        return [x["id"] for x in r.json()["items"]]

    assert await order(sort="title") == [a, m, z]
    assert await order(sort="author") == [z, m, a]
    assert await order() == [m, a, z]  # newest first

    await alice.put(f"/api/books/{z}/progress", json={"locator": "p1", "percent": 30})
    await alice.put(f"/api/books/{a}/progress", json={"locator": "p1", "percent": 100})
    await alice.put(f"/api/books/{m}/progress", json={"locator": "p1", "percent": 0})
    assert await order(sort="recent") == [m, a, z]
    assert await order(sort="progress") == [a, z, m]
    r = (await alice.get("/api/books", params={"reading": True, "sort": "recent"})).json()
    assert r["total"] == 1 and [x["id"] for x in r["items"]] == [z]
    assert (await alice.get("/api/books", params={"sort": "nope"})).status_code == 422


async def test_owner_can_edit_metadata(alice) -> None:
    bid = (await upload(alice, make_text_pdf("ed"))).json()["id"]
    r = await alice.patch(f"/api/books/{bid}", json={"title": "Better Title", "author": "Me"})
    assert r.status_code == 200 and r.json()["title"] == "Better Title"
    assert (await alice.get(f"/api/books/{bid}")).json()["author"] == "Me"
    assert (await alice.patch(f"/api/books/{bid}", json={"title": ""})).status_code == 422


async def test_delete_frees_quota_and_removes_files(alice) -> None:
    data = make_epub("del")
    b = (await upload(alice, data, "x.epub")).json()
    assert await storage_used("alice@example.com") == len(data)
    assert (await alice.delete(f"/api/books/{b['id']}")).status_code == 204
    assert await storage_used("alice@example.com") == 0
    assert (await alice.get(f"/api/books/{b['id']}")).status_code == 404
    assert (await alice.get("/api/books")).json()["total"] == 0


async def test_anonymous_cannot_upload(admin) -> None:
    from tests.conftest import make_client

    async with make_client() as anon:
        assert (await upload(anon, make_text_pdf("anon"))).status_code == 401


_ = (httpx, join)


# ---- connection hygiene ---------------------------------------------------------------


async def idle_in_transaction() -> int:
    async with get_sessionmaker()() as db:
        return await db.scalar(
            text(
                "select count(*) from pg_stat_activity where datname = current_database() "
                "and state like 'idle in transaction%' and pid <> pg_backend_pid()"
            )
        )


async def test_slow_upload_does_not_hold_a_transaction_open(alice) -> None:
    """A request that is still receiving its body must not pin a DB connection."""
    data = make_text_pdf("slow")
    at_gate, proceed = asyncio.Event(), asyncio.Event()

    async def slow_body():
        yield data[:100]
        at_gate.set()
        await proceed.wait()
        yield data[100:]

    task = asyncio.create_task(alice.post("/api/books", content=slow_body()))
    await asyncio.wait_for(at_gate.wait(), 5)
    await asyncio.sleep(0.2)
    stuck = await idle_in_transaction()
    proceed.set()
    r = await task
    assert stuck == 0, "upload is holding a connection idle in transaction"
    assert r.status_code == 201, r.text


async def test_file_endpoint_releases_connection_before_streaming(alice) -> None:
    from app.deps import require_user  # noqa: F401
    from app.routers.books import book_file

    bid = (await upload(alice, make_text_pdf("rel"))).json()["id"]
    async with get_sessionmaker()() as db:
        user = (
            await db.execute(select(User).where(User.email == "alice@example.com"))
        ).scalar_one()
        await db.commit()
        await book_file(__import__("uuid").UUID(bid), db, user)  # returns before bytes are sent
        assert await idle_in_transaction() == 0


# ---- deletion safety ------------------------------------------------------------------


async def test_cannot_delete_a_book_other_members_still_use(alice, bob) -> None:
    from app.models import LibraryItem

    bid = (await upload(alice, make_text_pdf("inuse"))).json()["id"]
    async with get_sessionmaker()() as db:
        await db.execute(text("update books set visibility = 'public'"))
        bob_id = (
            await db.execute(select(User.id).where(User.email == "bob@example.com"))
        ).scalar_one()
        db.add(LibraryItem(user_id=bob_id, book_id=__import__("uuid").UUID(bid)))
        await db.execute(text("update books set visibility = 'private'"))  # "unpublished"
        await db.commit()

    r = await alice.delete(f"/api/books/{bid}")
    assert r.status_code == 409 and r.json()["detail"]["code"] == "in_use_by_others"
    assert (await bob.get(f"/api/books/{bid}/file")).status_code == 200  # bob keeps access
    assert (await bob.get("/api/books")).json()["total"] == 1


# ---- reading progress -----------------------------------------------------------------


async def test_progress_roundtrip_and_library_percent(alice) -> None:
    book = (await upload(alice, make_text_pdf("pg1", pages=5))).json()
    url = f"/api/books/{book['id']}/progress"

    empty = (await alice.get(url)).json()
    assert empty == {"locator": None, "percent": 0, "updated_at": None}

    r = await alice.put(url, json={"locator": "p3@0.5", "percent": 50})
    assert r.status_code == 200 and r.json()["locator"] == "p3@0.5"
    saved = r.json()
    assert (await alice.get(url)).json()["percent"] == 50

    r = await alice.put(url, json={"locator": "p4@0", "percent": 60, "base": saved["updated_at"]})
    assert r.status_code == 200, r.text
    got = (await alice.get(url)).json()
    assert (got["locator"], got["percent"]) == ("p4@0", 60)
    assert got["updated_at"] > saved["updated_at"]
    listed = (await alice.get("/api/books")).json()["items"][0]
    assert listed["progress_percent"] == 60


async def test_progress_save_is_refused_if_another_device_saved_since(alice) -> None:
    """A stale device must not overwrite a further position; it is told what is there instead."""
    book = (await upload(alice, make_text_pdf("pg6", pages=5))).json()
    url = f"/api/books/{book['id']}/progress"
    first = (await alice.put(url, json={"locator": "p1@0", "percent": 0})).json()

    # device A (knows `first`) and device B (also knows `first`) both read on
    a = await alice.put(url, json={"locator": "p4@0", "percent": 60, "base": first["updated_at"]})
    assert a.status_code == 200
    b = await alice.put(url, json={"locator": "p2@0", "percent": 20, "base": first["updated_at"]})
    assert b.status_code == 409
    detail = b.json()["detail"]
    assert detail["code"] == "progress_conflict"
    assert detail["current"]["locator"] == "p4@0" and detail["current"]["percent"] == 60
    assert (await alice.get(url)).json()["locator"] == "p4@0"  # not overwritten

    # having seen the current value, B may now save
    ok = await alice.put(
        url, json={"locator": "p2@0", "percent": 20, "base": detail["current"]["updated_at"]}
    )
    assert ok.status_code == 200 and (await alice.get(url)).json()["locator"] == "p2@0"


async def test_progress_first_save_needs_no_base_but_a_second_blind_save_conflicts(alice) -> None:
    book = (await upload(alice, make_text_pdf("pg7"))).json()
    url = f"/api/books/{book['id']}/progress"
    assert (await alice.put(url, json={"locator": "p1@0", "percent": 1})).status_code == 200
    # a device that never saw the first save (base null) is refused rather than clobbering it
    r = await alice.put(url, json={"locator": "p1@0.9", "percent": 2})
    assert r.status_code == 409 and r.json()["detail"]["current"]["percent"] == 1


async def test_progress_rejects_bad_input(alice) -> None:
    book = (await upload(alice, make_text_pdf("pg2"))).json()
    url = f"/api/books/{book['id']}/progress"
    for body in (
        {"locator": "", "percent": 1},
        {"locator": "x", "percent": -1},
        {"locator": "x", "percent": 101},
        {"locator": "x" * 2001, "percent": 1},
        {"percent": 1},
        {"locator": "x", "percent": 1, "base": "not-a-date"},
    ):
        assert (await alice.put(url, json=body)).status_code == 422, body


async def test_progress_is_private_to_the_reader(alice, bob) -> None:
    book = (await upload(alice, make_text_pdf("pg3"))).json()
    url = f"/api/books/{book['id']}/progress"
    await alice.put(url, json={"locator": "p1@0", "percent": 10})
    # bob cannot read or write progress on a book he cannot access
    assert (await bob.get(url)).status_code == 404
    assert (await bob.put(url, json={"locator": "p9@0", "percent": 90})).status_code == 404
    assert (await alice.get(url)).json()["percent"] == 10


async def test_progress_needs_a_session_and_same_origin(alice) -> None:
    book = (await upload(alice, make_text_pdf("pg4"))).json()
    url = f"/api/books/{book['id']}/progress"
    async with make_client() as anon:
        assert (await anon.put(url, json={"locator": "x", "percent": 1})).status_code == 401
    r = await alice.put(
        url, json={"locator": "x", "percent": 1}, headers={"Origin": "https://evil.example"}
    )
    assert r.status_code == 403


async def test_multi_page_samples_are_valid(alice) -> None:
    pdf = (await upload(alice, make_text_pdf("pg5", pages=7))).json()
    assert pdf["format"] == "pdf" and pdf["has_text_layer"] is True
    epub = (await upload(alice, make_epub("pg5", chapters=4), "b.epub")).json()
    assert epub["format"] == "epub" and epub["title"] == "Functional Analysis"
