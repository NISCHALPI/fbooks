"""Provider plumbing (Authlib) and the pure functions that turn provider payloads into a
ProviderIdentity. Only a *verified* email ever counts."""

from authlib.integrations.starlette_client import OAuth

from app.config import Settings
from app.services.auth import ProviderIdentity


def build_oauth(settings: Settings) -> OAuth:
    oauth = OAuth()
    if settings.google_client_id and settings.google_client_secret:
        oauth.register(
            "google",
            client_id=settings.google_client_id,
            client_secret=settings.google_client_secret,
            server_metadata_url="https://accounts.google.com/.well-known/openid-configuration",
            client_kwargs={"scope": "openid email profile"},
        )
    if settings.github_client_id and settings.github_client_secret:
        oauth.register(
            "github",
            client_id=settings.github_client_id,
            client_secret=settings.github_client_secret,
            authorize_url="https://github.com/login/oauth/authorize",
            access_token_url="https://github.com/login/oauth/access_token",  # noqa: S106
            api_base_url="https://api.github.com/",
            client_kwargs={"scope": "read:user user:email"},
        )
    return oauth


def configured_providers(settings: Settings) -> list[str]:
    out = []
    if settings.google_client_id and settings.google_client_secret:
        out.append("google")
    if settings.github_client_id and settings.github_client_secret:
        out.append("github")
    return out


def identity_from_google(userinfo: dict) -> ProviderIdentity:
    return ProviderIdentity(
        provider="google",
        provider_user_id=str(userinfo["sub"]),
        email=userinfo.get("email"),
        email_verified=userinfo.get("email_verified") is True,
        name=userinfo.get("name") or userinfo.get("email") or "Reader",
        avatar_url=userinfo.get("picture"),
    )


def identity_from_github(profile: dict, emails: list[dict]) -> ProviderIdentity:
    """The public profile email may be null or unverified; trust only the primary address
    that GitHub marks verified in /user/emails."""
    primary = next((e for e in emails if e.get("primary") and e.get("verified")), None)
    return ProviderIdentity(
        provider="github",
        provider_user_id=str(profile["id"]),
        email=primary["email"] if primary else None,
        email_verified=primary is not None,
        name=profile.get("name") or profile.get("login") or "Reader",
        avatar_url=profile.get("avatar_url"),
    )
