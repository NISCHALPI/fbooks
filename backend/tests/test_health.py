from app.db import get_session
from app.main import app


async def test_healthy(client):
    r = await client.get("/api/healthz")
    assert (r.status_code, r.json()) == (200, {"status": "ok"})


async def test_unhealthy_when_the_database_is_down(client):
    class Down:
        async def execute(self, *_):
            raise ConnectionRefusedError

    app.dependency_overrides[get_session] = lambda: Down()
    try:
        r = await client.get("/api/healthz")
    finally:
        app.dependency_overrides.clear()
    assert r.status_code == 503
