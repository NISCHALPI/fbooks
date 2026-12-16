from fastapi import APIRouter, Depends

from app.deps import DB
from app.ratelimit import per_ip
from app.services.invites import invite_is_usable

# Public: the invite landing page asks whether a link is still good before offering sign-in.
router = APIRouter(prefix="/api/invites", tags=["invites"])


@router.get("/{token}", dependencies=[Depends(per_ip("public"))])
async def check_invite(token: str, db: DB) -> dict[str, bool]:
    return {"valid": await invite_is_usable(db, token)}
