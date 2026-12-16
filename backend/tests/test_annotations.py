import uuid

import pytest

from tests.conftest import make_client, upload
from tests.samples import make_text_pdf


@pytest.fixture
async def book(alice) -> str:
    r = await upload(alice, make_text_pdf())
    assert r.status_code == 201, r.text
    return r.json()["id"]


def url(book: str, aid: str | None = None) -> str:
    base = f"/api/books/{book}/annotations"
    return f"{base}/{aid}" if aid else base


BOOKMARK = {"kind": "bookmark", "locator": "p3@0.250", "percent": 12.5, "label": "Page 3 / 20"}


async def test_create_list_edit_delete(alice, book):
    assert (await alice.get(url(book))).json() == []
    r = await alice.post(url(book), json=BOOKMARK)
    assert r.status_code == 201, r.text
    made = r.json()
    assert made["label"] == "Page 3 / 20"
    assert made["note"] is None

    r = await alice.patch(url(book, made["id"]), json={"note": "come back to this"})
    assert r.status_code == 200, r.text
    assert r.json()["note"] == "come back to this"
    # A patch only touches the fields it names.
    r = await alice.patch(url(book, made["id"]), json={"color": "green"})
    assert (r.json()["note"], r.json()["color"]) == ("come back to this", "green")
    r = await alice.patch(url(book, made["id"]), json={"note": None})
    assert r.json()["note"] is None

    assert (await alice.delete(url(book, made["id"]))).status_code == 204
    assert (await alice.get(url(book))).json() == []
    assert (await alice.delete(url(book, made["id"]))).status_code == 404


async def test_listed_in_book_order(alice, book):
    for pct in (80, 5, 40):
        await alice.post(url(book), json={**BOOKMARK, "percent": pct})
    assert [a["percent"] for a in (await alice.get(url(book))).json()] == [5, 40, 80]


@pytest.mark.parametrize(
    "patch",
    [
        {"kind": "doodle"},
        {"locator": ""},
        {"locator": "x" * 2001},
        {"percent": 101},
        {"percent": -1},
        {"label": "x" * 301},
        {"quote": "x" * 2001},
        {"note": "x" * 10_001},
        {"note": "nul \x00 byte"},
        {"locator": "nul\x00"},
        {"color": "url(https://example.com)"},
        {"user_id": str(uuid.uuid4())},
    ],
)
async def test_bad_input_is_rejected(alice, book, patch):
    r = await alice.post(url(book), json={**BOOKMARK, **patch})
    assert r.status_code == 422, r.text


async def test_annotations_are_private_even_on_a_shared_book(admin, alice, bob, book):
    from sqlalchemy import update

    from app.db import get_engine
    from app.models import Book

    made = (await alice.post(url(book), json=BOOKMARK)).json()
    async with get_engine().begin() as conn:
        await conn.execute(update(Book).values(visibility="public"))

    # Bob can read the book now, but Alice's marks don't exist as far as he is concerned.
    assert (await bob.get(url(book))).json() == []
    assert (await bob.patch(url(book, made["id"]), json={"note": "mine now"})).status_code == 404
    assert (await bob.delete(url(book, made["id"]))).status_code == 404
    assert (await admin.get(url(book))).json() == []
    assert (await alice.get(url(book))).json()[0]["note"] is None


async def test_cannot_annotate_a_book_you_cannot_read(bob, book):
    assert (await bob.get(url(book))).status_code == 404
    assert (await bob.post(url(book), json=BOOKMARK)).status_code == 404


async def test_annotation_id_is_scoped_to_its_book(alice, book):
    other = (await upload(alice, make_text_pdf(pages=2))).json()["id"]
    made = (await alice.post(url(book), json=BOOKMARK)).json()
    assert (await alice.delete(url(other, made["id"]))).status_code == 404


async def test_needs_a_session(book):
    async with make_client() as anon:
        assert (await anon.get(url(book))).status_code == 401
