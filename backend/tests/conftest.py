import os
from pathlib import Path

# Must be set before anything imports app.* (settings are read once).
TEST_DB = os.environ.get(
    "TEST_DATABASE_URL", "postgresql+asyncpg://fbooks:fbooks@localhost:5432/fbooks_test"
)
os.environ.update(
    FBOOKS_ENV="test",
    FBOOKS_DATABASE_URL=TEST_DB,
    FBOOKS_DEV_LOGIN="true",
    FBOOKS_ADMIN_EMAILS='["admin@example.com"]',
    FBOOKS_BASE_URL="http://localhost:8000",
    FBOOKS_DATA_DIR=str(Path(__file__).parent / ".data"),
)

import httpx  # noqa: E402
import pytest  # noqa: E402
from alembic.config import Config  # noqa: E402
from sqlalchemy import text  # noqa: E402

from alembic import command  # noqa: E402
from app import ratelimit  # noqa: E402
from app.db import get_engine  # noqa: E402
from app.main import app  # noqa: E402
from app.models import Base  # noqa: E402

ORIGIN = "http://localhost:8000"


@pytest.fixture(scope="session", autouse=True)
def migrated_db() -> None:
    """Build the test schema from the real migrations (also exercises up/down)."""
    cfg = Config(str(Path(__file__).parents[1] / "alembic.ini"))
    command.downgrade(cfg, "base")
    command.upgrade(cfg, "head")


@pytest.fixture(scope="session", autouse=True)
def clean_data_dir():
    import shutil

    data = Path(os.environ["FBOOKS_DATA_DIR"])
    shutil.rmtree(data, ignore_errors=True)
    yield
    shutil.rmtree(data, ignore_errors=True)


@pytest.fixture(autouse=True)
def fresh_rate_limits():
    ratelimit.reset()


@pytest.fixture(autouse=True)
async def clean_db():
    yield
    tables = ", ".join(t.name for t in Base.metadata.sorted_tables)
    async with get_engine().begin() as conn:
        await conn.execute(text(f"TRUNCATE {tables} RESTART IDENTITY CASCADE"))


def make_client(*, origin: str | None = ORIGIN) -> httpx.AsyncClient:
    headers = {"Origin": origin} if origin else {}
    return httpx.AsyncClient(
        transport=httpx.ASGITransport(app=app), base_url=ORIGIN, headers=headers
    )


@pytest.fixture
async def client():
    async with make_client() as c:
        yield c


async def login(c: httpx.AsyncClient, sub: str, email: str | None = None, **kw) -> httpx.Response:
    body = {"sub": sub, "email": email, "name": sub, **kw}
    return await c.post("/api/auth/dev-login", json=body)


@pytest.fixture
async def admin(client: httpx.AsyncClient) -> httpx.AsyncClient:
    r = await login(client, "admin-sub", "admin@example.com")
    assert r.status_code == 200, r.text
    return client


async def new_invite(admin_client: httpx.AsyncClient, **body) -> str:
    r = await admin_client.post("/api/admin/invites", json=body)
    assert r.status_code == 201, r.text
    return r.json()["token"]


async def join(admin_client: httpx.AsyncClient, sub: str) -> httpx.AsyncClient:
    """A fresh signed-in member (caller closes the client)."""
    token = await new_invite(admin_client)
    c = make_client()
    r = await login(c, sub, f"{sub}@example.com", invite=token)
    assert r.status_code == 200, r.text
    return c


@pytest.fixture
async def alice(admin: httpx.AsyncClient):
    c = await join(admin, "alice")
    yield c
    await c.aclose()


@pytest.fixture
async def bob(admin: httpx.AsyncClient):
    c = await join(admin, "bob")
    yield c
    await c.aclose()


async def upload(c: httpx.AsyncClient, data, filename: str = "book.pdf") -> httpx.Response:
    return await c.post(
        "/api/books",
        params={"filename": filename},
        content=data,
        headers={"Content-Type": "application/octet-stream"},
    )
