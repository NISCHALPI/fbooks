from typing import Literal
from urllib.parse import quote

from fastapi import APIRouter, Depends, HTTPException, Request, Response
from fastapi.responses import RedirectResponse
from pydantic import BaseModel

from app.config import get_settings
from app.deps import DB, CurrentUser
from app.ratelimit import per_ip
from app.services import auth as auth_service
from app.services.auth import ProviderIdentity, SignInError
from app.services.invites import invite_is_usable
from app.services.oauth import (
    configured_providers,
    identity_from_github,
    identity_from_google,
)

# Public: sign-in has to work before there is a session.
public_router = APIRouter(prefix="/api/auth", tags=["auth"])
# Needs a session.
router = APIRouter(prefix="/api/auth", tags=["auth"])


def _set_session_cookie(response: Response, token: str) -> None:
    settings = get_settings()
    response.set_cookie(
        settings.session_cookie_name,
        token,
        max_age=settings.session_ttl_days * 86400,
        httponly=True,
        secure=settings.is_prod,
        samesite="lax",
        path="/",
    )


def _login_error(code: str) -> RedirectResponse:
    return RedirectResponse(f"/login?error={quote(code)}", status_code=303)


class ProvidersOut(BaseModel):
    providers: list[str]
    dev_login: bool


@public_router.get("/providers")
async def providers() -> ProvidersOut:
    s = get_settings()
    return ProvidersOut(providers=configured_providers(s), dev_login=s.dev_login)


@public_router.get("/{provider}/login", dependencies=[Depends(per_ip("public"))])
async def oauth_login(
    provider: Literal["google", "github"], request: Request, db: DB, invite: str | None = None
):
    client = request.app.state.oauth.create_client(provider)
    if client is None:
        raise HTTPException(404, "Provider not configured")
    if invite and not await invite_is_usable(db, invite):
        return _login_error("invalid_invite")
    request.session["invite"] = invite or ""
    redirect_uri = f"{get_settings().base_url.rstrip('/')}/api/auth/{provider}/callback"
    return await client.authorize_redirect(request, redirect_uri)


@public_router.get("/{provider}/callback", dependencies=[Depends(per_ip("public"))])
async def oauth_callback(provider: Literal["google", "github"], request: Request, db: DB):
    client = request.app.state.oauth.create_client(provider)
    if client is None:
        raise HTTPException(404, "Provider not configured")
    invite = request.session.pop("invite", "") or None
    try:
        token = await client.authorize_access_token(request)
        if provider == "google":
            identity = identity_from_google(token["userinfo"])
        else:
            profile = (await client.get("user", token=token)).json()
            emails = (await client.get("user/emails", token=token)).json()
            identity = identity_from_github(profile, emails if isinstance(emails, list) else [])
    except Exception:  # noqa: BLE001 - any provider failure is just "sign-in failed" to the user
        return _login_error("oauth_failed")
    return await _finish(db, identity, invite)


async def _finish(db, identity: ProviderIdentity, invite: str | None) -> RedirectResponse:
    try:
        user = await auth_service.complete_sign_in(db, identity, invite)
    except SignInError as e:
        return _login_error(e.code)
    session_token = await auth_service.create_session(db, user)
    response = RedirectResponse("/", status_code=303)
    _set_session_cookie(response, session_token)
    return response


class DevLoginIn(BaseModel):
    provider: str = "dev"
    sub: str
    email: str | None = None
    email_verified: bool = True
    name: str = "Dev User"
    invite: str | None = None


@public_router.post("/dev-login")
async def dev_login(body: DevLoginIn, db: DB, response: Response) -> dict:
    """Test/dev only: runs the exact same sign-in logic as OAuth without a provider."""
    if not get_settings().dev_login:
        raise HTTPException(404)
    identity = ProviderIdentity(
        provider=body.provider,
        provider_user_id=body.sub,
        email=body.email,
        email_verified=body.email_verified,
        name=body.name,
    )
    try:
        user = await auth_service.complete_sign_in(db, identity, body.invite)
    except SignInError as e:
        raise HTTPException(403, e.code) from e
    _set_session_cookie(response, await auth_service.create_session(db, user))
    return {"id": str(user.id), "role": user.role}


class MeOut(BaseModel):
    id: str
    name: str
    email: str | None
    avatar_url: str | None
    role: str


@router.get("/me")
async def me(user: CurrentUser) -> MeOut:
    return MeOut(
        id=str(user.id),
        name=user.name,
        email=user.email,
        avatar_url=user.avatar_url,
        role=user.role,
    )


@public_router.post("/logout", status_code=204)
async def logout(request: Request, db: DB, response: Response) -> None:
    settings = get_settings()
    token = request.cookies.get(settings.session_cookie_name)
    if token:
        await auth_service.end_session(db, token)
    response.delete_cookie(
        settings.session_cookie_name,
        path="/",
        secure=settings.is_prod,  # __Host- cookies can only be changed over Secure
        httponly=True,
        samesite="lax",
    )
