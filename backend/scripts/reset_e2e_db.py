"""(Re)create the throwaway database used by the browser tests and migrate it.

uv run python scripts/reset_e2e_db.py
"""

import asyncio
import os
import shutil
import sys
from pathlib import Path

from alembic.config import Config
from sqlalchemy import text
from sqlalchemy.ext.asyncio import create_async_engine

from alembic import command

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

DB = "fbooks_e2e"
ADMIN_URL = os.environ.get(
    "FBOOKS_ADMIN_DATABASE_URL", "postgresql+asyncpg://fbooks:fbooks@localhost:5432/postgres"
)


async def recreate() -> None:
    engine = create_async_engine(ADMIN_URL, isolation_level="AUTOCOMMIT")
    async with engine.connect() as conn:
        await conn.execute(text(f"DROP DATABASE IF EXISTS {DB} WITH (FORCE)"))
        await conn.execute(text(f"CREATE DATABASE {DB}"))
    await engine.dispose()


if __name__ == "__main__":
    asyncio.run(recreate())
    shutil.rmtree(ROOT / ".e2e-data", ignore_errors=True)
    os.environ["FBOOKS_DATABASE_URL"] = ADMIN_URL.rsplit("/", 1)[0] + f"/{DB}"
    command.upgrade(Config(str(ROOT / "alembic.ini")), "head")
    print(f"{DB} ready")
