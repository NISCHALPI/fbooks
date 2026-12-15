from datetime import UTC, datetime, timedelta

from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from app.config import get_settings
from app.models import Invite, InviteRedemption, User
from app.security import hash_token, new_token


async def create_invite(
    db: AsyncSession,
    admin: User,
    *,
    locked_email: str | None = None,
    max_uses: int = 1,
    expires_in_days: int | None = None,
) -> tuple[Invite, str]:
    """Returns the invite row and the raw token. The raw token is not stored; show it once."""
    token = new_token()
    days = expires_in_days or get_settings().invite_default_days
    invite = Invite(
        token_hash=hash_token(token),
        created_by=admin.id,
        locked_email=locked_email.strip().lower() if locked_email else None,
        max_uses=max_uses,
        expires_at=datetime.now(UTC) + timedelta(days=days),
    )
    db.add(invite)
    await db.commit()
    return invite, token


async def invite_is_usable(db: AsyncSession, token: str) -> bool:
    invite = (
        await db.execute(select(Invite).where(Invite.token_hash == hash_token(token)))
    ).scalar_one_or_none()
    return bool(
        invite
        and invite.revoked_at is None
        and invite.uses < invite.max_uses
        and invite.expires_at > datetime.now(UTC)
    )


async def list_invites(db: AsyncSession) -> list[dict]:
    invites = (await db.execute(select(Invite).order_by(Invite.created_at.desc()))).scalars().all()
    joined = (
        await db.execute(
            select(InviteRedemption.invite_id, User.id, User.name, User.email).join(
                User, User.id == InviteRedemption.user_id
            )
        )
    ).all()
    by_invite: dict = {}
    for invite_id, uid, name, email in joined:
        by_invite.setdefault(invite_id, []).append({"id": str(uid), "name": name, "email": email})
    now = datetime.now(UTC)
    out = []
    for i in invites:
        if i.revoked_at:
            state = "revoked"
        elif i.uses >= i.max_uses:
            state = "used"
        elif i.expires_at <= now:
            state = "expired"
        else:
            state = "active"
        out.append(
            {
                "id": str(i.id),
                "locked_email": i.locked_email,
                "max_uses": i.max_uses,
                "uses": i.uses,
                "expires_at": i.expires_at,
                "created_at": i.created_at,
                "state": state,
                "joined": by_invite.get(i.id, []),
            }
        )
    return out


async def revoke_invite(db: AsyncSession, invite_id) -> bool:
    invite = await db.get(Invite, invite_id)
    if invite is None:
        return False
    if invite.revoked_at is None:
        invite.revoked_at = datetime.now(UTC)
        await db.commit()
    return True
