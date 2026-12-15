import re

import httpx

from app.main import app

# The ONLY endpoints reachable without a session. Adding a route here is a security decision.
PUBLIC = {
    ("GET", "/api/healthz"),
    ("GET", "/api/auth/providers"),
    ("GET", "/api/auth/{provider}/login"),
    ("GET", "/api/auth/{provider}/callback"),
    ("POST", "/api/auth/dev-login"),
    ("POST", "/api/auth/logout"),
    ("GET", "/api/invites/{token}"),
}
METHODS = {"get", "post", "put", "patch", "delete"}


def _iter_routes(routes):
    for r in routes:
        inner = getattr(r, "original_router", None)  # FastAPI wraps included routers
        if inner is not None:
            yield from _iter_routes(inner.routes)
        else:
            yield r


def test_no_api_route_is_hidden_from_openapi() -> None:
    """The deny test below walks the OpenAPI schema, so a route with include_in_schema=False
    would escape it. Forbid those (file/cover endpoints are the usual temptation)."""
    seen = 0
    for route in _iter_routes(app.router.routes):
        path = getattr(route, "path", None)
        assert path is not None, f"unrecognised route object {type(route).__name__}: update walker"
        if path.startswith("/api") and path not in {"/api/docs", "/api/openapi.json"}:
            seen += 1
            assert route.include_in_schema, f"{path} is hidden from OpenAPI; the deny test is blind"
    assert seen > len(PUBLIC), "walker found too few routes: test would be vacuous"


async def test_every_api_route_requires_a_session_unless_allowlisted(
    client: httpx.AsyncClient,
) -> None:
    schema = app.openapi()
    found = {(m.upper(), p) for p, ops in schema["paths"].items() for m in ops if m in METHODS}
    assert PUBLIC <= found, f"allowlist names routes that do not exist: {PUBLIC - found}"
    assert len(found) > len(PUBLIC), "OpenAPI exposed no protected routes: test would be vacuous"

    uuid = "00000000-0000-0000-0000-000000000000"
    async with httpx.AsyncClient(
        transport=httpx.ASGITransport(app=app), base_url="http://localhost:8000"
    ) as anon:  # no cookie, no Origin
        for method, path in sorted(found - PUBLIC):
            url = re.sub(r"\{[^}]+\}", uuid, path)
            r = await anon.request(method, url)
            assert r.status_code == 401, (
                f"{method} {path} returned {r.status_code} without a session"
            )


async def test_robots_and_noindex_header(client: httpx.AsyncClient) -> None:
    r = await client.get("/robots.txt")
    assert "Disallow: /" in r.text
    assert "noindex" in r.headers["x-robots-tag"]
