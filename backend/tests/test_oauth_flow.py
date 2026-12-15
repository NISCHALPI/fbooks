"""Drives the real /login and /callback endpoints with a fake Authlib client, so the invite's
trip through the signed `fbooks_oauth` cookie, the 303 redirects and the session cookie are all
exercised the way a browser would."""

import httpx
import pytest
from fastapi.responses import RedirectResponse
from sqlalchemy import select

from app.db import get_sessionmaker
from app.main import app
from app.models import Invite
from tests.conftest import ORIGIN, make_client, new_invite


class FakeProviderClient:
    def __init__(self, token=None, user=None, emails=None, fail=False):
        self.token, self.user, self.emails, self.fail = token, user, emails, fail

    async def authorize_redirect(self, request, redirect_uri):
        assert redirect_uri == f"{ORIGIN}/api/auth/{request.path_params['provider']}/callback"
        return RedirectResponse("https://provider.example/authorize?state=abc")

    async def authorize_access_token(self, request):
        if self.fail:
            raise RuntimeError("provider said no")
        return self.token

    async def get(self, path, token=None):
        body = {"user": self.user, "user/emails": self.emails}[path]
        return httpx.Response(200, json=body)


class FakeOAuth:
    def __init__(self, **clients):
        self.clients = clients

    def create_client(self, name):
        return self.clients.get(name)


@pytest.fixture
def fake_oauth():
    original = app.state.oauth

    def install(**clients):
        app.state.oauth = FakeOAuth(**clients)

    yield install
    app.state.oauth = original


GOOGLE_TOKEN = {
    "userinfo": {"sub": "g-42", "email": "gina@example.com", "email_verified": True, "name": "Gina"}
}


async def uses() -> int:
    async with get_sessionmaker()() as db:
        return (await db.execute(select(Invite.uses))).scalar_one()


async def test_google_login_with_invite_end_to_end(admin, fake_oauth) -> None:
    token = await new_invite(admin)
    fake_oauth(google=FakeProviderClient(token=GOOGLE_TOKEN))
    async with make_client() as browser:
        r = await browser.get(f"/api/auth/google/login?invite={token}")
        assert r.status_code == 307 and r.headers["location"].startswith("https://provider")
        assert "fbooks_oauth" in browser.cookies  # invite is parked in the signed cookie

        r = await browser.get("/api/auth/google/callback?code=x&state=abc")
        assert r.status_code == 303 and r.headers["location"] == "/"
        assert "fbooks_session" in browser.cookies

        me = (await browser.get("/api/auth/me")).json()
        assert me["email"] == "gina@example.com" and me["role"] == "user"
    assert await uses() == 1


async def test_github_login_uses_verified_primary_email(admin, fake_oauth) -> None:
    token = await new_invite(admin, locked_email="hank@example.com")
    fake_oauth(
        github=FakeProviderClient(
            token={"access_token": "t"},
            user={"id": 99, "login": "hank", "name": None, "avatar_url": "https://a/x.png"},
            emails=[
                {"email": "hank@example.com", "primary": True, "verified": True},
                {"email": "other@example.com", "primary": False, "verified": True},
            ],
        )
    )
    async with make_client() as browser:
        await browser.get(f"/api/auth/github/login?invite={token}")
        r = await browser.get("/api/auth/github/callback?code=x&state=abc")
        assert r.status_code == 303 and r.headers["location"] == "/"
        assert (await browser.get("/api/auth/me")).json()["name"] == "hank"


async def test_callback_without_invite_for_new_user_is_refused(fake_oauth) -> None:
    fake_oauth(google=FakeProviderClient(token=GOOGLE_TOKEN))
    async with make_client() as browser:
        await browser.get("/api/auth/google/login")
        r = await browser.get("/api/auth/google/callback?code=x&state=abc")
        assert r.status_code == 303
        assert r.headers["location"] == "/login?error=invite_required"
        assert (await browser.get("/api/auth/me")).status_code == 401


async def test_login_with_bogus_invite_is_refused_before_leaving_the_site(fake_oauth) -> None:
    fake_oauth(google=FakeProviderClient(token=GOOGLE_TOKEN))
    async with make_client() as browser:
        r = await browser.get("/api/auth/google/login?invite=bogus")
        assert r.status_code == 303 and r.headers["location"] == "/login?error=invalid_invite"


async def test_provider_failure_redirects_with_error(fake_oauth) -> None:
    fake_oauth(google=FakeProviderClient(fail=True))
    async with make_client() as browser:
        await browser.get("/api/auth/google/login")
        r = await browser.get("/api/auth/google/callback?error=access_denied")
        assert r.status_code == 303 and r.headers["location"] == "/login?error=oauth_failed"


async def test_unconfigured_provider_is_404(fake_oauth) -> None:
    fake_oauth()
    async with make_client() as browser:
        assert (await browser.get("/api/auth/google/login")).status_code == 404
