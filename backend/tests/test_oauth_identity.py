import pytest
from pydantic import ValidationError

from app.config import Settings
from app.services.oauth import identity_from_github, identity_from_google


def test_github_uses_only_primary_verified_email() -> None:
    emails = [
        {"email": "old@x.org", "primary": False, "verified": True},
        {"email": "me@x.org", "primary": True, "verified": True},
    ]
    ident = identity_from_github({"id": 7, "login": "me", "email": "public@x.org"}, emails)
    assert ident.email == "me@x.org" and ident.verified_email == "me@x.org"
    assert ident.provider_user_id == "7"


def test_github_ignores_unverified_primary_and_public_profile_email() -> None:
    emails = [{"email": "me@x.org", "primary": True, "verified": False}]
    ident = identity_from_github({"id": 7, "login": "me", "email": "me@x.org"}, emails)
    assert ident.email is None and ident.verified_email is None


def test_github_with_no_emails_endpoint_data() -> None:
    ident = identity_from_github({"id": 9, "login": "ghost"}, [])
    assert ident.verified_email is None and ident.name == "ghost"


@pytest.mark.parametrize("flag", [False, None, "true", 1])
def test_google_requires_literal_true_email_verified(flag) -> None:
    ident = identity_from_google({"sub": "1", "email": "a@x.org", "email_verified": flag})
    assert ident.verified_email is None


def test_google_verified() -> None:
    ident = identity_from_google({"sub": "1", "email": "A@X.org", "email_verified": True})
    assert ident.verified_email == "a@x.org"


def test_prod_refuses_dev_login_and_default_secret() -> None:
    with pytest.raises(ValidationError):
        Settings(env="prod", dev_login=True, secret_key="x" * 40)
    with pytest.raises(ValidationError):
        Settings(env="prod")
