"""Sessions and the invite-gated sign-in flow shared by OAuth callbacks and dev login."""

from dataclasses import dataclass
from datetime import UTC, datetime, timedelta

from sqlalchemy import delete, func, select, update
from sqlalchemy.ext.asyncio import AsyncSession

from app.config import get_settings
from app.models import Invite, InviteRedemption, OAuthAccount, User
from app.models import Session as SessionRow
from app.security import hash_token, new_token


class SignInError(Exception):
    code = "sign_in_failed"


class InviteRequired(SignInError):
    code = "invite_required"


class InviteInvalid(SignInError):
    code = "invalid_invite"


class AccountSuspended(SignInError):
    code = "suspended"


@dataclass(frozen=True)
class ProviderIdentity:
    provider: str
    provider_user_id: str
    email: str | None
    email_verified: bool
    name: str
    avatar_url: str | None = None

    @property
    def verified_email(self) -> str | None:
        """The email, only if the provider vouches for it. Unverified emails are never trusted."""
        return self.email.lower() if self.email and self.email_verified else None


def _now() -> datetime:
    return datetime.now(UTC)


def is_admin_email(email: str | None) -> bool:
    if not email:
        return False
    return email.lower() in {e.lower() for e in get_settings().admin_emails}


# ---- sessions -------------------------------------------------------------------------


async def create_session(db: AsyncSession, user: User) -> str:
    token = new_token()
    ttl = timedelta(days=get_settings().session_ttl_days)
    db.add(SessionRow(id=hash_token(token), user_id=user.id, expires_at=_now() + ttl))
    await db.commit()
    return token


async def user_for_session(db: AsyncSession, token: str) -> User | None:
    now = _now()
    row = (
        await db.execute(
            select(SessionRow, User)
            .join(User, User.id == SessionRow.user_id)
            .where(SessionRow.id == hash_token(token), SessionRow.expires_at > now)
        )
    ).first()
    if row is None:
        return None
    session_row, user = row
    if user.status != "active":
        return None
    ttl = timedelta(days=get_settings().session_ttl_days)
    if session_row.expires_at - now < ttl / 2:  # sliding expiry
        session_row.expires_at = now + ttl
        await db.commit()
    return user


async def end_session(db: AsyncSession, token: str) -> None:
    await db.execute(delete(SessionRow).where(SessionRow.id == hash_token(token)))
    await db.commit()


async def end_all_sessions(db: AsyncSession, user_id) -> None:
    await db.execute(delete(SessionRow).where(SessionRow.user_id == user_id))


# ---- sign-in --------------------------------------------------------------------------


async def _redeem_invite(db: AsyncSession, token: str, identity: ProviderIdentity) -> Invite:
    """Atomically claim one use of an invite. The conditional UPDATE is the race guard: two
    concurrent redemptions of a single-use invite cannot both match `uses < max_uses`."""
    claimed = (
        await db.execute(
            update(Invite)
            .where(
                Invite.token_hash == hash_token(token),
                Invite.uses < Invite.max_uses,
                Invite.revoked_at.is_(None),
                Invite.expires_at > func.now(),
            )
            .values(uses=Invite.uses + 1)
            .returning(Invite)
        )
    ).scalar_one_or_none()
    if claimed is None:
        raise InviteInvalid
    if claimed.locked_email and claimed.locked_email.lower() != identity.verified_email:
        raise InviteInvalid  # caller rolls back, which also undoes the use increment
    return claimed


async def complete_sign_in(
    db: AsyncSession, identity: ProviderIdentity, invite_token: str | None
) -> User:
    """Log in an existing identity, or create an account if (and only if) the sign-in is
    authorised by a valid invite or by ADMIN_EMAILS. Commits on success, rolls back on error."""
    try:
        user = await _sign_in(db, identity, invite_token)
        await db.commit()
        return user
    except BaseException:
        await db.rollback()
        raise


async def _sign_in(db: AsyncSession, identity: ProviderIdentity, invite_token: str | None) -> User:
    email = identity.verified_email
    admin = is_admin_email(email)

    account = (
        await db.execute(
            select(OAuthAccount).where(
                OAuthAccount.provider == identity.provider,
                OAuthAccount.provider_user_id == identity.provider_user_id,
            )
        )
    ).scalar_one_or_none()

    user: User | None = None
    if account is not None:
        user = await db.get(User, account.user_id)
    elif email:
        # Link a second provider only through a verified email on both sides.
        user = (
            await db.execute(
                select(User).where(func.lower(User.email) == email, User.email_verified.is_(True))
            )
        ).scalar_one_or_none()
        if user is not None:
            db.add(
                OAuthAccount(
                    provider=identity.provider,
                    provider_user_id=identity.provider_user_id,
                    user_id=user.id,
                )
            )

    if user is not None:
        if user.status != "active":
            raise AccountSuspended
        if admin and user.role != "admin":
            user.role = "admin"
        return user

    # New account: needs an invite, unless the verified email is a configured admin.
    invite: Invite | None = None
    if not admin:
        if not invite_token:
            raise InviteRequired
        invite = await _redeem_invite(db, invite_token, identity)

    taken = (
        email and (await db.execute(select(User.id).where(func.lower(User.email) == email))).first()
    )
    user = User(
        name=identity.name or "Reader",
        email=None if taken else email,
        email_verified=bool(email and not taken),
        avatar_url=identity.avatar_url,
        role="admin" if admin else "user",
        invited_by=invite.created_by if invite else None,
    )
    db.add(user)
    await db.flush()
    db.add(
        OAuthAccount(
            provider=identity.provider,
            provider_user_id=identity.provider_user_id,
            user_id=user.id,
        )
    )
    if invite:
        db.add(InviteRedemption(invite_id=invite.id, user_id=user.id))
    return user
