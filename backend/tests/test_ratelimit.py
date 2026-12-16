import pytest

from app import ratelimit
from app.config import get_settings
from app.services import extract
from tests.conftest import upload
from tests.samples import make_text_pdf


@pytest.fixture
def limit(monkeypatch):
    def set_to(name: str, n: int) -> None:
        monkeypatch.setattr(get_settings(), f"rate_limit_{name}", n)

    return set_to


async def test_invite_checks_are_limited_by_address(client, limit):
    limit("public", 3)
    for _ in range(3):
        assert (await client.get("/api/invites/nope")).status_code == 200
    r = await client.get("/api/invites/nope")
    assert (r.status_code, r.json()["detail"]["code"]) == (429, "rate_limited")
    assert 0 < int(r.headers["retry-after"]) <= 600


@pytest.mark.parametrize("path", ["/api/auth/google/login", "/api/auth/github/callback"])
async def test_oauth_routes_are_limited(client, limit, path):
    limit("public", 0)
    assert (await client.get(path)).status_code == 429


async def test_uploads_are_limited_per_member(alice, bob, limit):
    limit("uploads", 2)
    for i in range(2):
        assert (await upload(alice, make_text_pdf(f"a{i}"))).status_code == 201
    assert (await upload(alice, make_text_pdf("a2"))).status_code == 429
    assert (await upload(bob, make_text_pdf("b0"))).status_code == 201


async def test_reports_are_limited(alice, limit):
    limit("reports", 0)
    book = (await upload(alice, make_text_pdf("r"))).json()["id"]
    r = await alice.post(f"/api/books/{book}/report", json={"reason": "x"})
    assert r.status_code == 429


async def test_new_tags_are_limited(alice, limit):
    limit("new_tags", 1)
    body = {"scope": "personal", "name": "one"}
    assert (await alice.post("/api/tags", json=body)).status_code == 201
    assert (await alice.post("/api/tags", json=body | {"name": "two"})).status_code == 429


async def test_a_signed_out_caller_is_told_to_sign_in_not_to_slow_down(client, limit):
    limit("uploads", 0)
    assert (await upload(client, b"x")).status_code == 401


def test_the_window_slides(monkeypatch, limit):
    limit("reports", 2)
    now = [1000.0]
    monkeypatch.setattr(ratelimit.time, "monotonic", lambda: now[0])
    ratelimit.check("reports", "k")
    ratelimit.check("reports", "k")
    with pytest.raises(Exception, match="rate_limited"):
        ratelimit.check("reports", "k")
    now[0] += 3601
    ratelimit.check("reports", "k")


@pytest.mark.parametrize(
    ("host", "key"),
    [
        ("203.0.113.9", "203.0.113.9"),
        ("::ffff:203.0.113.9", "203.0.113.9"),
        ("2001:db8:1:2:aaaa::1", "2001:db8:1:2::/64"),
        ("2001:db8:1:2:bbbb::2", "2001:db8:1:2::/64"),
        (None, "unknown"),
    ],
)
def test_client_key(host, key):
    assert ratelimit.client_key(host) == key


async def test_external_tools_run_with_a_memory_limit(monkeypatch):
    monkeypatch.setattr(extract, "TOOL_MEMORY_BYTES", 300 * 1024 * 1024)
    out = await extract._run("sh", "-c", "ulimit -v")
    assert out is not None and out.strip() == str(300 * 1024).encode()
