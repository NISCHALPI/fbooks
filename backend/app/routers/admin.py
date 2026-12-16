import uuid
from datetime import datetime
from typing import Annotated, Literal

from fastapi import APIRouter, Depends, HTTPException
from pydantic import BaseModel, Field
from sqlalchemy import select

from app.config import get_settings
from app.deps import DB, AdminUser, require_admin
from app.models import User
from app.services import auth as auth_service
from app.services import invites as invite_service

router = APIRouter(prefix="/api/admin", tags=["admin"], dependencies=[Depends(require_admin)])


class InviteIn(BaseModel):
    locked_email: str | None = None
    max_uses: Annotated[int, Field(ge=1, le=100)] = 1
    expires_in_days: Annotated[int | None, Field(ge=1, le=90)] = None


class InviteCreated(BaseModel):
    id: uuid.UUID
    token: str
    url: str


class JoinedOut(BaseModel):
    id: uuid.UUID
    name: str
    email: str | None


class InviteOut(BaseModel):
    id: uuid.UUID
    locked_email: str | None
    max_uses: int
    uses: int
    expires_at: datetime
    created_at: datetime
    state: Literal["active", "used", "expired", "revoked"]
    joined: list[JoinedOut]


class MemberOut(BaseModel):
    id: uuid.UUID
    name: str
    email: str | None
    role: Literal["user", "admin"]
    status: Literal["active", "suspended"]
    created_at: datetime


@router.post("/invites", status_code=201)
async def create_invite(body: InviteIn, db: DB, admin: AdminUser) -> InviteCreated:
    invite, token = await invite_service.create_invite(
        db,
        admin,
        locked_email=body.locked_email,
        max_uses=body.max_uses,
        expires_in_days=body.expires_in_days,
    )
    base = get_settings().base_url.rstrip("/")
    # The raw link is returned exactly once; only its hash is stored.
    return {"id": str(invite.id), "token": token, "url": f"{base}/invite/{token}"}


@router.get("/invites")
async def list_invites(db: DB) -> list[InviteOut]:
    return await invite_service.list_invites(db)


@router.post("/invites/{invite_id}/revoke", status_code=204)
async def revoke_invite(invite_id: uuid.UUID, db: DB) -> None:
    if not await invite_service.revoke_invite(db, invite_id):
        raise HTTPException(404)


@router.get("/users")
async def list_users(db: DB) -> list[MemberOut]:
    users = (await db.execute(select(User).order_by(User.created_at))).scalars().all()
    return [
        {
            "id": str(u.id),
            "name": u.name,
            "email": u.email,
            "role": u.role,
            "status": u.status,
            "created_at": u.created_at,
        }
        for u in users
    ]


@router.post("/users/{user_id}/suspend", status_code=204)
async def suspend_user(user_id: uuid.UUID, db: DB, admin: AdminUser) -> None:
    if user_id == admin.id:
        raise HTTPException(400, "You cannot suspend yourself")
    user = await db.get(User, user_id)
    if user is None:
        raise HTTPException(404)
    user.status = "suspended"
    await auth_service.end_all_sessions(db, user.id)  # takes effect immediately
    await db.commit()


@router.post("/users/{user_id}/unsuspend", status_code=204)
async def unsuspend_user(user_id: uuid.UUID, db: DB) -> None:
    user = await db.get(User, user_id)
    if user is None:
        raise HTTPException(404)
    user.status = "active"
    await db.commit()
