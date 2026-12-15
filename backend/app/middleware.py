from urllib.parse import urlsplit

from starlette.requests import Request
from starlette.responses import JSONResponse

from app.config import get_settings

SAFE_METHODS = {"GET", "HEAD", "OPTIONS"}


def _origin_of(value: str) -> str:
    parts = urlsplit(value)
    return f"{parts.scheme}://{parts.netloc}" if parts.scheme and parts.netloc else ""


async def csrf_origin_check(request: Request, call_next):
    """Reject cross-site state-changing requests: browsers always send Origin (or Referer) on
    them, so a request from another site can never present our origin. Applies to anything
    carrying our session cookie; cookie-less requests have nothing to forge."""
    settings = get_settings()
    if request.method not in SAFE_METHODS and settings.session_cookie_name in request.cookies:
        origin = request.headers.get("origin") or _origin_of(request.headers.get("referer", ""))
        if origin.rstrip("/") not in settings.allowed_origins:
            return JSONResponse({"detail": "Cross-origin request blocked"}, status_code=403)
    return await call_next(request)
