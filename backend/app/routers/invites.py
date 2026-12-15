from fastapi import APIRouter

from app.deps import DB
from app.services.invites import invite_is_usable

# Public: the invite landing page asks whether a link is still good before offering sign-in.
router = APIRouter(prefix="/api/invites", tags=["invites"])


@router.get("/{token}")
async def check_invite(token: str, db: DB) -> dict[str, bool]:
    return {"valid": await invite_is_usable(db, token)}
