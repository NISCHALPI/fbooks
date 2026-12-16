import uuid

import pytest
from sqlalchemy import insert, select, update

from app.db import get_engine
from app.models import Book, BookTag, LibraryItemTag
from tests.conftest import upload
from tests.samples import make_text_pdf


async def make(c, name: str, parent: str | None = None, scope: str = "catalog") -> str:
    r = await c.post("/api/tags", json={"scope": scope, "name": name, "parent_id": parent})
    assert r.status_code == 201, r.text
    return r.json()["id"]


async def tags(c, scope: str = "catalog") -> dict[str, dict]:
    r = await c.get("/api/tags", params={"scope": scope})
    assert r.status_code == 200, r.text
    return {t["name"]: t for t in r.json()}


async def tagged_book(c, tag: str, unique: str, visibility: str = "public") -> str:
    book = (await upload(c, make_text_pdf(unique))).json()["id"]
    async with get_engine().begin() as conn:
        await conn.execute(insert(BookTag).values(book_id=book, tag_id=tag))
        await conn.execute(update(Book).where(Book.id == book).values(visibility=visibility))
    return book


async def test_only_admins_edit_catalog_tags(admin, alice):
    tag = await make(admin, "Science")
    assert "Science" in await tags(alice)
    r = await alice.post("/api/tags", json={"scope": "catalog", "name": "Mine"})
    assert r.status_code == 403
    assert (await alice.patch(f"/api/tags/{tag}", json={"name": "x"})).status_code == 403
    assert (await alice.delete(f"/api/tags/{tag}")).status_code == 403


async def test_personal_tags_are_invisible_and_untouchable_by_others(admin, alice, bob):
    secret = await make(alice, "Thesis", scope="personal")
    for c in (bob, admin):
        assert await tags(c, "personal") == {}
        assert "Thesis" not in await tags(c)
        assert (await c.patch(f"/api/tags/{secret}", json={"name": "x"})).status_code == 404
        assert (await c.delete(f"/api/tags/{secret}")).status_code == 404
    r = await bob.post("/api/tags", json={"scope": "personal", "name": "x", "parent_id": secret})
    assert r.status_code == 404
    mine = await make(bob, "Mine", scope="personal")
    r = await bob.post(f"/api/tags/{mine}/merge", json={"into": secret})
    assert r.status_code == 404


async def test_a_personal_tag_cannot_hang_under_a_catalog_tag(admin, alice):
    cat = await make(admin, "Science")
    r = await alice.post("/api/tags", json={"scope": "personal", "name": "x", "parent_id": cat})
    assert r.status_code == 404


async def test_names_are_unique_among_siblings_ignoring_case(admin):
    a = await make(admin, "Science")
    r = await admin.post("/api/tags", json={"scope": "catalog", "name": "science"})
    assert r.status_code == 409
    await make(admin, "Science", parent=a)  # fine one level down
    b = await make(admin, "History")
    assert (await admin.patch(f"/api/tags/{b}", json={"name": "SCIENCE"})).status_code == 409


async def test_depth_counts_the_whole_moved_subtree(admin):
    a = await make(admin, "a")
    b = await make(admin, "b", a)
    c = await make(admin, "c", b)
    await make(admin, "d", c)
    x = await make(admin, "x")
    await make(admin, "y", x)
    r = await admin.patch(f"/api/tags/{x}", json={"parent_id": c})
    assert (r.status_code, r.json()["detail"]["code"]) == (409, "too_deep")
    assert (await admin.patch(f"/api/tags/{x}", json={"parent_id": b})).status_code == 204


async def test_a_tag_cannot_move_under_itself_or_its_descendants(admin):
    a = await make(admin, "a")
    b = await make(admin, "b", a)
    for target in (a, b):
        r = await admin.patch(f"/api/tags/{a}", json={"parent_id": target})
        assert (r.status_code, r.json()["detail"]["code"]) == (409, "cycle")


async def test_concurrent_moves_cannot_form_a_cycle(admin):
    import asyncio

    a, b = await make(admin, "a"), await make(admin, "b")
    codes = sorted(
        r.status_code
        for r in await asyncio.gather(
            admin.patch(f"/api/tags/{a}", json={"parent_id": b}),
            admin.patch(f"/api/tags/{b}", json={"parent_id": a}),
        )
    )
    assert codes == [204, 409]


async def test_counts_include_descendants_and_only_public_books(admin):
    a = await make(admin, "Science")
    b = await make(admin, "Physics", a)
    await tagged_book(admin, b, "one")
    await tagged_book(admin, a, "two")
    await tagged_book(admin, b, "hidden", visibility="private")
    got = await tags(admin)
    assert (got["Science"]["count"], got["Physics"]["count"]) == (2, 1)


async def test_merge_moves_books_children_and_keeps_the_old_name_as_an_alias(admin):
    old = await make(admin, "PDEs")
    child = await make(admin, "Elliptic", old)
    new = await make(admin, "Differential equations")
    book = await tagged_book(admin, old, "one")
    async with get_engine().begin() as conn:  # already on both: must not collide
        await conn.execute(insert(BookTag).values(book_id=book, tag_id=new))
    assert (await admin.post(f"/api/tags/{old}/merge", json={"into": new})).status_code == 204
    got = await tags(admin)
    assert "PDEs" not in got
    assert got["Differential equations"]["aliases"] == ["PDEs"]
    assert got["Elliptic"]["parent_id"] == new
    assert got["Differential equations"]["count"] == 1
    assert got["Elliptic"]["id"] == child


async def test_merge_refuses_when_children_would_clash(admin):
    a, b = await make(admin, "a"), await make(admin, "b")
    await make(admin, "Same", a)
    await make(admin, "same", b)
    r = await admin.post(f"/api/tags/{a}/merge", json={"into": b})
    assert (r.status_code, r.json()["detail"]["names"]) == (409, ["Same"])


async def test_merge_into_itself_is_refused(admin):
    a = await make(admin, "a")
    assert (await admin.post(f"/api/tags/{a}/merge", json={"into": a})).status_code == 409


async def test_deleting_a_tag_moves_its_books_and_children_up(admin):
    a = await make(admin, "Science")
    b = await make(admin, "Physics", a)
    c = await make(admin, "Optics", b)
    book = await tagged_book(admin, b, "one")
    assert (await admin.delete(f"/api/tags/{b}")).status_code == 204
    got = await tags(admin)
    assert got["Optics"]["parent_id"] == a
    assert got["Optics"]["id"] == c
    async with get_engine().connect() as conn:
        rows = (await conn.execute(select(BookTag.tag_id).where(BookTag.book_id == book))).all()
    assert rows == [(uuid.UUID(a),)]


async def test_a_root_catalog_tag_with_books_cannot_be_deleted(admin):
    a = await make(admin, "Science")
    await tagged_book(admin, a, "one")
    r = await admin.delete(f"/api/tags/{a}")
    assert (r.status_code, r.json()["detail"]["code"]) == (409, "tag_in_use")


async def test_a_root_personal_tag_in_use_can_be_deleted(alice):
    t = await make(alice, "Later", scope="personal")
    book = (await upload(alice, make_text_pdf("p"))).json()["id"]
    me = (await alice.get("/api/auth/me")).json()["id"]
    async with get_engine().begin() as conn:
        await conn.execute(insert(LibraryItemTag).values(user_id=me, book_id=book, tag_id=t))
    assert (await alice.delete(f"/api/tags/{t}")).status_code == 204
    assert (await alice.get(f"/api/books/{book}")).status_code == 200


@pytest.mark.parametrize("name", ["", "   ", "x" * 101, "nul\x00"])
async def test_bad_names(admin, name):
    r = await admin.post("/api/tags", json={"scope": "catalog", "name": name})
    assert r.status_code == 422


async def test_seed_loads_the_example_tree_once(admin):
    from app.seed import seed

    created = await seed()
    assert created > 5
    got = await tags(admin)
    assert got["Physics"]["parent_id"] == got["Science"]["id"]
    assert got["Machine learning"]["aliases"] == ["ML"]
    assert await seed() == 0
