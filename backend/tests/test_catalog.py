import pytest

from tests.conftest import upload
from tests.samples import make_text_pdf


@pytest.fixture
async def tag(admin):
    async def make(name: str, parent: str | None = None) -> str:
        r = await admin.post(
            "/api/tags", json={"scope": "catalog", "name": name, "parent_id": parent}
        )
        assert r.status_code == 201, r.text
        return r.json()["id"]

    return make


@pytest.fixture
async def science(tag) -> str:
    return await tag("Science")


async def new_book(c, unique: str = "x", title: str = "Real Analysis") -> str:
    r = await upload(c, make_text_pdf(unique, title=title))
    assert r.status_code == 201, r.text
    return r.json()["id"]


async def submit(c, book: str, *tags: str):
    return await c.post(f"/api/books/{book}/submit", json={"tag_ids": list(tags)})


async def approve(admin, book: str, *tags: str):
    return await admin.post(f"/api/admin/books/{book}/approve", json={"tag_ids": list(tags)})


async def published(owner, admin, tag_id: str, unique: str = "x", title: str = "Real Analysis"):
    book = await new_book(owner, unique, title)
    assert (await submit(owner, book, tag_id)).status_code == 204
    assert (await approve(admin, book, tag_id)).status_code == 204
    return book


async def catalog(c, **params) -> list[str]:
    r = await c.get("/api/catalog", params=params)
    assert r.status_code == 200, r.text
    return sorted(i["book"]["title"] for i in r.json()["items"])


async def state(c, book: str) -> str:
    return (await c.get(f"/api/books/{book}")).json()["visibility"]


# ---- who can see what -----------------------------------------------------------------


async def test_an_admin_cannot_read_a_members_private_book(admin, alice):
    book = await new_book(alice)
    for suffix in ("", "/file", "/cover", "/details", "/progress", "/annotations"):
        assert (await admin.get(f"/api/books/{book}{suffix}")).status_code == 404, suffix


async def test_a_pending_book_is_readable_by_admins_and_nobody_else(admin, alice, bob, science):
    book = await new_book(alice)
    assert (await submit(alice, book, science)).status_code == 204
    assert (await admin.get(f"/api/books/{book}/file")).status_code == 200
    assert (await bob.get(f"/api/books/{book}/file")).status_code == 404
    assert await catalog(bob) == []


async def test_rejected_books_are_private_again(admin, alice, bob, science):
    book = await new_book(alice)
    await submit(alice, book, science)
    r = await admin.post(f"/api/admin/books/{book}/reject", json={"reason": "wrong edition"})
    assert r.status_code == 204
    assert (await admin.get(f"/api/books/{book}/file")).status_code == 404
    assert (await bob.get(f"/api/books/{book}")).status_code == 404
    mine = (await alice.get(f"/api/books/{book}/details")).json()
    assert mine["reject_reason"] == "wrong edition"


async def test_the_catalog_shows_only_public_books(admin, alice, science):
    await published(alice, admin, science, "a", "Shown")
    await new_book(alice, "b", "Private")
    pending = await new_book(alice, "c", "Pending")
    await submit(alice, pending, science)
    rejected = await new_book(alice, "d", "Rejected")
    await submit(alice, rejected, science)
    await admin.post(f"/api/admin/books/{rejected}/reject", json={"reason": "no"})
    assert await catalog(admin) == ["Shown"]
    assert await catalog(alice) == ["Shown"]


# ---- transitions ----------------------------------------------------------------------


async def test_submitting_needs_a_catalog_tag_and_changes_nothing_without_one(alice):
    book = await new_book(alice)
    assert (await submit(alice, book)).status_code == 422
    assert await state(alice, book) == "private"


async def test_personal_tags_cannot_be_used_as_catalog_tags(alice):
    r = await alice.post("/api/tags", json={"scope": "personal", "name": "mine"})
    book = await new_book(alice)
    assert (await submit(alice, book, r.json()["id"])).status_code == 404
    assert await state(alice, book) == "private"


async def test_catalog_tags_cannot_be_used_as_personal_tags(alice, science):
    book = await new_book(alice)
    r = await alice.put(f"/api/books/{book}/personal-tags", json={"tag_ids": [science]})
    assert r.status_code == 404


async def test_only_the_owner_submits_withdraws_or_unpublishes(admin, alice, bob, science):
    book = await published(alice, admin, science)
    assert (await bob.post(f"/api/books/{book}/unpublish")).status_code == 403
    assert (await admin.post(f"/api/books/{book}/unpublish")).status_code == 403
    assert (await submit(bob, book, science)).status_code == 403


async def test_members_cannot_approve(alice, science):
    book = await new_book(alice)
    await submit(alice, book, science)
    assert (await approve(alice, book, science)).status_code == 403
    assert await state(alice, book) == "pending"


async def test_a_withdrawn_book_cannot_be_approved(admin, alice, science):
    book = await new_book(alice)
    await submit(alice, book, science)
    assert (await alice.post(f"/api/books/{book}/withdraw")).status_code == 204
    assert (await approve(admin, book, science)).status_code == 409
    assert await state(alice, book) == "private"


async def test_approving_without_a_tag_does_not_publish(admin, alice, science):
    book = await new_book(alice)
    await submit(alice, book, science)
    assert (await approve(admin, book)).status_code == 422
    assert await state(alice, book) == "pending"


async def test_metadata_is_locked_while_pending_or_public(admin, alice, science):
    book = await new_book(alice)
    edit = {"title": "Something else entirely"}
    await submit(alice, book, science)
    assert (await alice.patch(f"/api/books/{book}", json=edit)).status_code == 409
    await approve(admin, book, science)
    assert (await alice.patch(f"/api/books/{book}", json=edit)).status_code == 409
    assert await catalog(alice) == ["Real Analysis"]
    await alice.post(f"/api/books/{book}/unpublish")
    assert (await alice.patch(f"/api/books/{book}", json=edit)).status_code == 200


async def test_a_rejected_book_can_be_resubmitted(admin, alice, science):
    book = await new_book(alice)
    await submit(alice, book, science)
    await admin.post(f"/api/admin/books/{book}/reject", json={"reason": "no"})
    assert (await submit(alice, book, science)).status_code == 204


# ---- libraries ------------------------------------------------------------------------


async def test_add_and_remove_a_catalog_book(admin, alice, bob, science):
    book = await published(alice, admin, science)
    for _ in range(2):  # adding twice is harmless
        assert (await bob.post(f"/api/books/{book}/library")).status_code == 204
    assert (await bob.get("/api/books")).json()["total"] == 1
    assert (await bob.delete(f"/api/books/{book}/library")).status_code == 204
    assert (await bob.get("/api/books")).json()["total"] == 0
    assert (await alice.delete(f"/api/books/{book}/library")).status_code == 409


async def test_removing_and_adding_back_keeps_progress_and_bookmarks(admin, alice, bob, science):
    # The library page removes without asking and offers Undo, which adds the book back.
    book = await published(alice, admin, science)
    await bob.post(f"/api/books/{book}/library")
    await bob.put(f"/api/books/{book}/progress", json={"locator": "p2", "percent": 40})
    mark = {"kind": "bookmark", "locator": "p2@0.100", "percent": 40, "label": "Page 2"}
    assert (await bob.post(f"/api/books/{book}/annotations", json=mark)).status_code == 201
    assert (await bob.delete(f"/api/books/{book}/library")).status_code == 204
    assert (await bob.post(f"/api/books/{book}/library")).status_code == 204
    assert (await bob.get(f"/api/books/{book}/progress")).json()["percent"] == 40
    assert len((await bob.get(f"/api/books/{book}/annotations")).json()) == 1


async def test_only_public_books_can_be_added(alice, bob):
    book = await new_book(alice)
    assert (await bob.post(f"/api/books/{book}/library")).status_code == 404


async def test_unpublishing_leaves_the_book_with_members_who_added_it(admin, alice, bob, science):
    book = await published(alice, admin, science)
    await bob.post(f"/api/books/{book}/library")
    assert (await alice.post(f"/api/books/{book}/unpublish")).status_code == 204
    assert (await bob.get(f"/api/books/{book}/file")).status_code == 200
    assert await catalog(bob) == []


async def test_personal_tags_are_per_member(admin, alice, bob, science):
    book = await published(alice, admin, science)
    await bob.post(f"/api/books/{book}/library")
    t = (await bob.post("/api/tags", json={"scope": "personal", "name": "summer"})).json()["id"]
    url = f"/api/books/{book}/personal-tags"
    assert (await bob.put(url, json={"tag_ids": [t]})).status_code == 204
    assert (await alice.put(url, json={"tag_ids": [t]})).status_code == 404
    assert (await bob.get(f"/api/books/{book}/details")).json()["personal_tags"] == [t]
    assert (await alice.get(f"/api/books/{book}/details")).json()["personal_tags"] == []


async def test_cannot_tag_a_book_that_is_not_in_your_library(admin, alice, bob, science):
    book = await published(alice, admin, science)
    r = await bob.put(f"/api/books/{book}/personal-tags", json={"tag_ids": []})
    assert r.status_code == 404


# ---- search and filters ---------------------------------------------------------------


async def test_filtering_by_a_parent_includes_its_children(admin, alice, tag, science):
    physics = await tag("Physics", science)
    history = await tag("History")
    await published(alice, admin, physics, "a", "Optics")
    await published(alice, admin, history, "b", "Rome")
    assert await catalog(alice, tag=science) == ["Optics"]
    assert await catalog(alice, tag=history) == ["Rome"]


async def test_two_tags_combine_with_and(admin, alice, tag, science):
    history = await tag("History")
    both = await new_book(alice, "a", "History of Science")
    await submit(alice, both, science)
    assert (await approve(admin, both, science, history)).status_code == 204
    await published(alice, admin, science, "b", "Optics")
    assert await catalog(alice, tag=[science, history]) == ["History of Science"]


async def test_search_matches_title_tag_name_and_alias(admin, alice, tag):
    pde = await tag("Differential equations")
    await admin.patch(f"/api/tags/{pde}", json={"aliases": ["PDE"]})
    await published(alice, admin, pde, "a", "Sobolev Spaces")
    for q in ("sobolev", "sobol", "differential", "pde"):
        assert await catalog(alice, q=q) == ["Sobolev Spaces"], q
    assert await catalog(alice, q="astronomy") == []


@pytest.mark.parametrize("q", ["a & | b", '"unclosed', "100%", "_", "\\"])
async def test_search_survives_odd_input(admin, alice, science, q):
    await published(alice, admin, science)
    assert (await alice.get("/api/catalog", params={"q": q})).status_code == 200


async def test_sort_and_format(admin, alice, bob, science):
    first = await published(alice, admin, science, "a", "beta")
    await published(alice, admin, science, "b", "Alpha")
    await published(alice, admin, science, "c", "Gamma")
    assert (await bob.post(f"/api/books/{first}/library")).status_code == 204

    async def titles(**params):
        r = await bob.get("/api/catalog", params=params)
        assert r.status_code == 200, r.text
        return [i["book"]["title"] for i in r.json()["items"]]

    assert await titles() == ["Gamma", "Alpha", "beta"]
    assert await titles(sort="title") == ["Alpha", "beta", "Gamma"]
    assert (await titles(sort="popular"))[0] == "beta"
    items = (await bob.get("/api/catalog", params={"sort": "popular"})).json()["items"]
    assert items[0]["readers"] == 2 and items[0]["in_library"]
    assert await titles(format="pdf") == ["Gamma", "Alpha", "beta"]
    assert await titles(format="epub") == []
    assert (await bob.get("/api/catalog", params={"sort": "nope"})).status_code == 422


async def test_shelves_pick_the_biggest_tags_without_repeating_a_branch(admin, alice, tag, science):
    physics = await tag("Physics", science)
    history = await tag("History")
    await tag("Empty")
    await published(alice, admin, physics, "a", "Optics")
    await published(alice, admin, physics, "b", "Mechanics")
    await published(alice, admin, science, "c", "Chemistry")
    await published(alice, admin, history, "d", "Rome")
    await published(alice, admin, history, "e", "Greece")
    r = await alice.get("/api/catalog/shelves")
    assert r.status_code == 200, r.text
    got = {s["name"]: sorted(i["book"]["title"] for i in s["items"]) for s in r.json()}
    # Science holds Physics, so Physics isn't a shelf of its own; Empty has no books.
    assert got == {
        "Science": ["Chemistry", "Mechanics", "Optics"],
        "History": ["Greece", "Rome"],
    }
    assert [s["name"] for s in r.json()] == ["Science", "History"]


# ---- reports and takedowns ------------------------------------------------------------


async def report(c, book: str):
    return await c.post(f"/api/books/{book}/report", json={"reason": "this is pirated"})


async def takedown(admin, book: str):
    return await admin.post(f"/api/admin/books/{book}/takedown", json={"reason": "copyright"})


async def test_report_then_dismiss(admin, alice, bob, science):
    book = await published(alice, admin, science)
    assert (await report(bob, book)).status_code == 204
    assert (await report(bob, book)).status_code == 204  # no duplicate
    reports = (await admin.get("/api/admin/reports")).json()
    assert [r["reason"] for r in reports] == ["this is pirated"]
    assert (await bob.get("/api/admin/reports")).status_code == 403
    r = await admin.post(f"/api/admin/reports/{reports[0]['id']}/dismiss")
    assert r.status_code == 204
    assert (await admin.get("/api/admin/reports")).json() == []


async def test_takedown_removes_it_from_everyone_but_the_owner(admin, alice, bob, science):
    book = await published(alice, admin, science)
    await bob.post(f"/api/books/{book}/library")
    await report(bob, book)
    assert (await takedown(admin, book)).status_code == 204
    assert (await bob.get(f"/api/books/{book}/file")).status_code == 404
    assert (await bob.get("/api/books")).json()["total"] == 0
    assert (await alice.get(f"/api/books/{book}/file")).status_code == 200
    assert (await admin.get("/api/admin/reports")).json() == []


async def test_a_takedown_is_final(admin, alice, science):
    book = await published(alice, admin, science)
    await takedown(admin, book)
    assert (await submit(alice, book, science)).status_code == 409


async def test_unpublishing_first_does_not_dodge_a_takedown(admin, alice, bob, science):
    book = await published(alice, admin, science)
    await bob.post(f"/api/books/{book}/library")
    await alice.post(f"/api/books/{book}/unpublish")
    assert (await takedown(admin, book)).status_code == 204
    assert (await bob.get(f"/api/books/{book}/file")).status_code == 404


async def test_a_book_that_was_never_published_cannot_be_taken_down(admin, alice):
    book = await new_book(alice)
    assert (await takedown(admin, book)).status_code == 409


async def test_review_flags_a_file_that_was_taken_down_before(admin, alice, bob, science):
    book = await published(alice, admin, science, "same")
    await takedown(admin, book)
    again = await new_book(bob, "same")
    await submit(bob, again, science)
    queue = (await admin.get("/api/admin/review")).json()
    assert [(i["owner_name"], i["matches_takedown"]) for i in queue] == [("bob", True)]


async def test_library_filters_by_personal_tag_including_children(alice, bob):
    async def personal(name: str, parent: str | None = None) -> str:
        body = {"scope": "personal", "name": name, "parent_id": parent}
        return (await alice.post("/api/tags", json=body)).json()["id"]

    course = await personal("Course")
    week = await personal("Week 1", course)
    other = await personal("Other")
    a = await new_book(alice, "a", "Tagged")
    await new_book(alice, "b", "Untagged")
    await alice.put(f"/api/books/{a}/personal-tags", json={"tag_ids": [week]})

    async def library(c, *tags: str) -> list[str]:
        r = await c.get("/api/books", params={"tag": list(tags)})
        assert r.status_code == 200, r.text
        assert r.json()["total"] == len(r.json()["items"])
        return sorted(b["title"] for b in r.json()["items"])

    assert await library(alice, course) == ["Tagged"]
    assert await library(alice, course, other) == []
    assert await library(alice) == ["Tagged", "Untagged"]
    assert await library(bob, course) == []


async def test_a_taken_down_book_leaves_other_members_continue_reading(admin, alice, bob, science):
    book = await published(alice, admin, science)
    await bob.post(f"/api/books/{book}/library")
    r = await bob.put(
        f"/api/books/{book}/progress", json={"locator": "2", "percent": 40, "base": None}
    )
    assert r.status_code == 200, r.text
    assert len((await bob.get("/api/stats")).json()["continue_reading"]) == 1
    await takedown(admin, book)
    assert (await bob.get("/api/stats")).json()["continue_reading"] == []
