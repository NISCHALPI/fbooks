from tests.conftest import ORIGIN, login, make_client

URL, BODY = "/api/admin/invites", {}


async def _admin_cookie() -> dict[str, str]:
    async with make_client() as c:
        assert (await login(c, "admin-sub", "admin@example.com")).status_code == 200
        return dict(c.cookies)


async def test_cross_origin_post_with_valid_cookie_is_blocked() -> None:
    cookies = await _admin_cookie()
    async with make_client(origin="https://evil.example") as evil:
        evil.cookies.update(cookies)
        assert (await evil.post(URL, json=BODY)).status_code == 403


async def test_post_without_origin_or_referer_is_blocked() -> None:
    cookies = await _admin_cookie()
    async with make_client(origin=None) as c:
        c.cookies.update(cookies)
        assert (await c.post(URL, json=BODY)).status_code == 403


async def test_same_origin_and_referer_fallback_pass() -> None:
    cookies = await _admin_cookie()
    async with make_client(origin=ORIGIN) as ok:
        ok.cookies.update(cookies)
        assert (await ok.post(URL, json=BODY)).status_code == 201
    async with make_client(origin=None) as c:
        c.cookies.update(cookies)
        r = await c.post(URL, json=BODY, headers={"Referer": f"{ORIGIN}/admin/invites"})
        assert r.status_code == 201


async def test_safe_methods_are_not_blocked() -> None:
    cookies = await _admin_cookie()
    async with make_client(origin="https://evil.example") as c:
        c.cookies.update(cookies)
        assert (await c.get("/api/auth/me")).status_code == 200


async def test_null_origin_is_blocked() -> None:
    cookies = await _admin_cookie()
    async with make_client(origin="null") as c:
        c.cookies.update(cookies)
        assert (await c.post("/api/auth/logout")).status_code == 403
