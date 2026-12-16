import asyncio
import logging

from fastapi import APIRouter, Depends, FastAPI, HTTPException
from fastapi.responses import JSONResponse, PlainTextResponse
from sqlalchemy import text
from sqlalchemy.exc import DBAPIError
from starlette.middleware.sessions import SessionMiddleware

from app.config import get_settings
from app.deps import DB, require_user
from app.middleware import csrf_origin_check
from app.routers import admin, annotations, auth, books, catalog, invites, stats, tags
from app.services.oauth import build_oauth

meta = APIRouter(prefix="/api")


@meta.get("/healthz", tags=["meta"])
async def healthz(db: DB) -> dict[str, str]:
    try:
        async with asyncio.timeout(3):
            await db.execute(text("select 1"))
    except Exception as e:  # noqa: BLE001 - whatever the reason, we can't serve requests
        logging.getLogger(__name__).warning("health check: database unavailable: %r", e)
        raise HTTPException(503, {"code": "database_unavailable"}) from None
    return {"status": "ok"}


async def unstorable_text(request, exc: DBAPIError) -> JSONResponse:
    # 22021: the text can't be stored, in practice because it contains a NUL character. That is
    # bad input wherever it turns up (a note, a title, a query parameter), not a server error.
    if getattr(exc.orig, "sqlstate", None) == "22021":
        return JSONResponse({"detail": {"code": "invalid_text"}}, status_code=422)
    raise exc


def create_app() -> FastAPI:
    settings = get_settings()
    app = FastAPI(
        title="fbooks",
        docs_url=None if settings.is_prod else "/api/docs",
        redoc_url=None,
        openapi_url=None if settings.is_prod else "/api/openapi.json",
    )
    app.state.oauth = build_oauth(settings)
    app.add_exception_handler(DBAPIError, unstorable_text)

    app.middleware("http")(csrf_origin_check)
    # Signed, short-lived cookie that only carries the OAuth `state` and the pending invite.
    app.add_middleware(
        SessionMiddleware,
        secret_key=settings.secret_key,
        session_cookie="fbooks_oauth",
        max_age=600,
        same_site="lax",
        https_only=settings.is_prod,
        path="/api/auth",
    )

    # Explicitly public (see tests/test_default_deny.py for the allowlist it enforces).
    app.include_router(meta)
    app.include_router(auth.public_router)
    app.include_router(invites.router)

    # Everything below requires a session.
    app.include_router(auth.router, dependencies=[Depends(require_user)])
    app.include_router(books.router)  # router-level require_user
    app.include_router(annotations.router)  # router-level require_user
    app.include_router(stats.router)  # router-level require_user
    app.include_router(tags.router)  # router-level require_user
    app.include_router(catalog.router)  # router-level require_user
    app.include_router(catalog.admin_router)  # router-level require_admin
    app.include_router(admin.router)  # admin router carries require_admin (which needs a user)

    @app.get("/robots.txt", include_in_schema=False)
    async def robots() -> PlainTextResponse:
        return PlainTextResponse("User-agent: *\nDisallow: /\n")

    @app.middleware("http")
    async def noindex(request, call_next):
        response = await call_next(request)
        response.headers["X-Robots-Tag"] = "noindex, nofollow"
        return response

    return app


app = create_app()
