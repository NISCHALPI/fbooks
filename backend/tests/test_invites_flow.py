import asyncio
from datetime import UTC, datetime, timedelta

import httpx
from sqlalchemy import select, text

from app.db import get_sessionmaker
from app.models import Invite, User
from app.security import hash_token
from tests.conftest import login, make_client, new_invite


async def count_users() -> int:
    async with get_sessionmaker()() as db:
        return len((await db.execute(select(User.id))).all())


async def test_signin_without_invite_creates_no_account(client: httpx.AsyncClient) -> None:
    r = await login(client, "stranger", "stranger@example.com")
    assert r.status_code == 403
    assert r.json()["detail"] == "invite_required"
    assert await count_users() == 0
    assert (await client.get("/api/auth/me")).status_code == 401


async def test_admin_email_signs_in_without_invite(admin: httpx.AsyncClient) -> None:
    me = (await admin.get("/api/auth/me")).json()
    assert me["role"] == "admin"
    assert me["email"] == "admin@example.com"


async def test_unverified_admin_email_is_not_promoted(client: httpx.AsyncClient) -> None:
    r = await login(client, "imposter", "admin@example.com", email_verified=False)
    assert r.status_code == 403
    assert await count_users() == 0


async def test_invite_creates_account_and_is_single_use(admin: httpx.AsyncClient) -> None:
    token = await new_invite(admin)
    async with make_client() as alice, make_client() as bob:
        r = await login(alice, "alice", "alice@example.com", invite=token)
        assert r.status_code == 200 and r.json()["role"] == "user"
        assert (await alice.get("/api/auth/me")).json()["email"] == "alice@example.com"

        r = await login(bob, "bob", "bob@example.com", invite=token)
        assert r.status_code == 403 and r.json()["detail"] == "invalid_invite"
    invites = (await admin.get("/api/admin/invites")).json()
    assert invites[0]["state"] == "used"
    assert [u["email"] for u in invites[0]["joined"]] == ["alice@example.com"]


async def test_raw_token_is_never_stored(admin: httpx.AsyncClient) -> None:
    token = await new_invite(admin)
    async with get_sessionmaker()() as db:
        invite = (await db.execute(select(Invite))).scalar_one()
    assert invite.token_hash == hash_token(token) != token


async def test_invite_check_endpoint(admin: httpx.AsyncClient) -> None:
    token = await new_invite(admin)
    async with make_client() as anon:
        assert (await anon.get(f"/api/invites/{token}")).json() == {"valid": True}
        assert (await anon.get("/api/invites/nope")).json() == {"valid": False}


async def test_expired_invite_refused(admin: httpx.AsyncClient) -> None:
    token = await new_invite(admin)
    async with get_sessionmaker()() as db:
        await db.execute(text("update invites set expires_at = now() - interval '1 minute'"))
        await db.commit()
    async with make_client() as c:
        r = await login(c, "late", "late@example.com", invite=token)
        assert r.status_code == 403
        assert (await c.get(f"/api/invites/{token}")).json() == {"valid": False}


async def test_revoked_invite_refused(admin: httpx.AsyncClient) -> None:
    token = await new_invite(admin)
    invite_id = (await admin.get("/api/admin/invites")).json()[0]["id"]
    assert (await admin.post(f"/api/admin/invites/{invite_id}/revoke")).status_code == 204
    async with make_client() as c:
        assert (await login(c, "x", "x@example.com", invite=token)).status_code == 403


async def test_locked_email_enforced_and_failed_attempt_does_not_burn_the_invite(
    admin: httpx.AsyncClient,
) -> None:
    token = await new_invite(admin, locked_email="Carol@Example.com")
    async with make_client() as c:
        assert (await login(c, "m", "mallory@example.com", invite=token)).status_code == 403
        # Right address but not verified by the provider: still refused.
        r = await login(c, "c0", "carol@example.com", email_verified=False, invite=token)
        assert r.status_code == 403
    async with get_sessionmaker()() as db:
        assert (await db.execute(select(Invite.uses))).scalar_one() == 0
    async with make_client() as c:
        assert (await login(c, "c1", "carol@example.com", invite=token)).status_code == 200


async def test_concurrent_redemption_of_single_use_invite_has_one_winner(
    admin: httpx.AsyncClient,
) -> None:
    token = await new_invite(admin)
    clients = [make_client() for _ in range(6)]
    try:
        results = await asyncio.gather(
            *(
                login(c, f"racer{i}", f"r{i}@example.com", invite=token)
                for i, c in enumerate(clients)
            )
        )
    finally:
        await asyncio.gather(*(c.aclose() for c in clients))
    assert sorted(r.status_code for r in results) == [200, 403, 403, 403, 403, 403]
    assert await count_users() == 2  # admin + exactly one winner


async def test_multi_use_invite_respects_max_uses(admin: httpx.AsyncClient) -> None:
    token = await new_invite(admin, max_uses=2)
    codes = []
    for i in range(3):
        async with make_client() as c:
            codes.append((await login(c, f"u{i}", f"u{i}@example.com", invite=token)).status_code)
    assert codes == [200, 200, 403]


async def test_suspension_is_immediate_and_reversible(admin: httpx.AsyncClient) -> None:
    token = await new_invite(admin)
    async with make_client() as user:
        uid = (await login(user, "dave", "dave@example.com", invite=token)).json()["id"]
        assert (await user.get("/api/auth/me")).status_code == 200

        assert (await admin.post(f"/api/admin/users/{uid}/suspend")).status_code == 204
        assert (await user.get("/api/auth/me")).status_code == 401  # session killed at once
        r = await login(user, "dave", "dave@example.com")
        assert r.status_code == 403 and r.json()["detail"] == "suspended"

        assert (await admin.post(f"/api/admin/users/{uid}/unsuspend")).status_code == 204
        assert (await login(user, "dave", "dave@example.com")).status_code == 200


async def test_admin_cannot_suspend_self(admin: httpx.AsyncClient) -> None:
    me = (await admin.get("/api/auth/me")).json()
    assert (await admin.post(f"/api/admin/users/{me['id']}/suspend")).status_code == 400


async def test_regular_user_cannot_use_admin_api(admin: httpx.AsyncClient) -> None:
    token = await new_invite(admin)
    async with make_client() as user:
        await login(user, "erin", "erin@example.com", invite=token)
        assert (await user.get("/api/admin/users")).status_code == 403
        assert (await user.post("/api/admin/invites", json={})).status_code == 403


async def test_second_provider_links_only_through_verified_email(admin: httpx.AsyncClient) -> None:
    token = await new_invite(admin)
    async with make_client() as c:
        first = (await login(c, "g-1", "frank@example.com", provider="google", invite=token)).json()
    async with make_client() as c:
        again = await login(c, "gh-1", "frank@example.com", provider="github")
        assert again.status_code == 200 and again.json()["id"] == first["id"]
    async with make_client() as c:  # unverified address must NOT link to frank's account
        r = await login(c, "gh-2", "frank@example.com", provider="github", email_verified=False)
        assert r.status_code == 403
    assert await count_users() == 2


async def test_logout_ends_session(admin: httpx.AsyncClient) -> None:
    assert (await admin.post("/api/auth/logout")).status_code == 204
    assert (await admin.get("/api/auth/me")).status_code == 401


async def test_expiry_default_is_seven_days(admin: httpx.AsyncClient) -> None:
    await new_invite(admin)
    async with get_sessionmaker()() as db:
        inv = (await db.execute(select(Invite))).scalar_one()
    delta = inv.expires_at - datetime.now(UTC)
    assert timedelta(days=6, hours=23) < delta <= timedelta(days=7)
