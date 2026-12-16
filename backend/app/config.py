from functools import lru_cache
from pathlib import Path

from pydantic import model_validator
from pydantic_settings import BaseSettings, SettingsConfigDict

_DEV_SECRET = "dev-only-insecure-secret"  # noqa: S105


class Settings(BaseSettings):
    model_config = SettingsConfigDict(env_file=".env", env_prefix="FBOOKS_", extra="ignore")

    env: str = "dev"  # dev | test | prod
    database_url: str = "postgresql+asyncpg://fbooks:fbooks@localhost:5432/fbooks"
    data_dir: Path = Path("./data")
    base_url: str = "http://localhost:8000"
    secret_key: str = _DEV_SECRET  # signs short-lived OAuth state cookies
    admin_emails: list[str] = []
    extra_origins: list[str] = []  # additional allowed Origins (e.g. the Vite dev server)
    session_ttl_days: int = 30
    invite_default_days: int = 7
    google_client_id: str | None = None
    google_client_secret: str | None = None
    github_client_id: str | None = None
    github_client_secret: str | None = None
    dev_login: bool = False  # test/dev-only sign-in that bypasses OAuth; never in prod
    max_upload_bytes: int = 100 * 1024 * 1024
    user_quota_bytes: int = 2 * 1024 * 1024 * 1024
    # Windows are in app/ratelimit.py. The public one is per IP address, and generous because a
    # whole department can share one address; the others are per member.
    rate_limit_public: int = 120  # invite checks and OAuth round trips, per 10 minutes
    rate_limit_uploads: int = 120  # per hour
    rate_limit_reports: int = 20  # per hour
    rate_limit_new_tags: int = 300  # per hour

    @model_validator(mode="after")
    def _prod_safety(self) -> "Settings":
        if self.is_prod and self.secret_key == _DEV_SECRET:
            raise ValueError("FBOOKS_SECRET_KEY must be set in production")
        if self.is_prod and self.dev_login:
            raise ValueError("FBOOKS_DEV_LOGIN must not be enabled in production")
        if self.is_prod and not (
            (self.google_client_id and self.google_client_secret)
            or (self.github_client_id and self.github_client_secret)
        ):
            raise ValueError(
                "Nobody could sign in: set the client ID and secret for Google, GitHub or both "
                "(FBOOKS_GOOGLE_CLIENT_ID / FBOOKS_GOOGLE_CLIENT_SECRET, "
                "FBOOKS_GITHUB_CLIENT_ID / FBOOKS_GITHUB_CLIENT_SECRET)"
            )
        return self

    @property
    def session_cookie_name(self) -> str:
        return "__Host-fbooks_session" if self.is_prod else "fbooks_session"

    @property
    def allowed_origins(self) -> set[str]:
        return {self.base_url.rstrip("/"), *(o.rstrip("/") for o in self.extra_origins)}

    @property
    def is_prod(self) -> bool:
        return self.env == "prod"


@lru_cache
def get_settings() -> Settings:
    return Settings()
