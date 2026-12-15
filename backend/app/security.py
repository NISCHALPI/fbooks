import hashlib
import secrets


def new_token() -> str:
    return secrets.token_urlsafe(32)


def hash_token(token: str) -> str:
    """Only this hash is ever stored; the raw token lives in the cookie / invite link."""
    return hashlib.sha256(token.encode()).hexdigest()
