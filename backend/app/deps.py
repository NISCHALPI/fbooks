from typing import Annotated

from fastapi import Depends, HTTPException, Request
from sqlalchemy.ext.asyncio import AsyncSession

from app.config import get_settings
from app.db import get_session
from app.models import User
from app.services.auth import user_for_session

DB = Annotated[AsyncSession, Depends(get_session)]


async def require_user(request: Request, db: DB) -> User:
    """Default-deny gate. Every router except the explicit public ones depends on this."""
    token = request.cookies.get(get_settings().session_cookie_name)
    user = await user_for_session(db, token) if token else None
    if user is None:
        raise HTTPException(status_code=401, detail="Not signed in")
    # End the read transaction now. Otherwise this request keeps a pooled connection "idle in
    # transaction" for its whole life, which for a slow upload or a file stream is minutes.
    await db.commit()
    return user


async def require_admin(user: Annotated[User, Depends(require_user)]) -> User:
    if user.role != "admin":
        raise HTTPException(status_code=403, detail="Admins only")
    return user


CurrentUser = Annotated[User, Depends(require_user)]
AdminUser = Annotated[User, Depends(require_admin)]
