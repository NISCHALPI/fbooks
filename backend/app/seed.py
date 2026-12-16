"""Load a starting tree of catalog tags: `python -m app.seed [tags.json]`.

Tags that already exist (same name under the same parent, ignoring case) are left alone, so it
is safe to run twice. The default file is app/seed_data/tags.json; edit it or pass your own.
"""

import asyncio
import json
import sys
import uuid
from pathlib import Path

from app.db import get_engine, get_sessionmaker
from app.models import TagAlias
from app.services import tags as svc

DEFAULT = Path(__file__).parent / "seed_data" / "tags.json"


async def seed(path: Path = DEFAULT) -> int:
    nodes = json.loads(await asyncio.to_thread(path.read_text))
    async with get_sessionmaker()() as db:
        tree = await svc.locked(db, None)
        existing = {(t.parent_id, t.name.lower()): t.id for t in tree.by_id.values()}
        created = 0

        async def walk(items: list[dict], parent: uuid.UUID | None) -> None:
            nonlocal created
            for node in items:
                tag_id = existing.get((parent, node["name"].lower()))
                if tag_id is None:
                    tag_id = (await svc.create(db, None, node["name"], parent)).id
                    db.add_all(TagAlias(tag_id=tag_id, alias=a) for a in node.get("aliases", []))
                    created += 1
                await walk(node.get("children", []), tag_id)

        await walk(nodes, None)
        await db.commit()
    return created


async def main() -> None:
    try:
        n = await seed(Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT)
    except svc.TagError as e:
        sys.exit(f"Nothing was loaded: {e.code} {e.extra or ''}")
    finally:
        await get_engine().dispose()
    print(f"Created {n} tag{'' if n == 1 else 's'}.")


if __name__ == "__main__":
    asyncio.run(main())
