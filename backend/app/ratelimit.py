"""Sliding-window rate limits, kept in memory.

State belongs to the process, so this assumes a single uvicorn worker (which is how the Docker
image runs). Behind Caddy the client address comes from X-Forwarded-For, which Caddy overwrites.
"""

import ipaddress
import math
import time
from collections import deque

from fastapi import HTTPException, Request

from app.config import get_settings
from app.deps import CurrentUser

# name -> window in seconds. How many calls fit in a window is the setting `rate_limit_<name>`.
WINDOWS = {"public": 600, "uploads": 3600, "reports": 3600, "new_tags": 3600}
_MAX_KEYS = 20_000

_hits: dict[tuple[str, str], deque[float]] = {}


def reset() -> None:
    _hits.clear()


def _prune(now: float) -> None:
    for key, hits in list(_hits.items()):
        if not hits or hits[-1] <= now - WINDOWS[key[0]]:
            del _hits[key]


def check(name: str, key: str) -> None:
    now, window = time.monotonic(), WINDOWS[name]
    if len(_hits) >= _MAX_KEYS:
        _prune(now)
    hits = _hits.setdefault((name, key), deque())
    while hits and hits[0] <= now - window:
        hits.popleft()
    if len(hits) >= getattr(get_settings(), f"rate_limit_{name}"):
        wait = math.ceil(hits[0] + window - now) if hits else window
        raise HTTPException(429, {"code": "rate_limited"}, headers={"Retry-After": str(wait)})
    hits.append(now)


def client_key(host: str | None) -> str:
    try:
        ip = ipaddress.ip_address(host or "")
    except ValueError:
        return host or "unknown"
    if isinstance(ip, ipaddress.IPv6Address):
        if ip.ipv4_mapped:
            return str(ip.ipv4_mapped)
        # One subscriber usually controls a whole /64, so individual addresses mean nothing.
        return str(ipaddress.ip_network((ip, 64), strict=False))
    return str(ip)


def per_ip(name: str):
    async def dependency(request: Request) -> None:
        check(name, client_key(request.client.host if request.client else None))

    return dependency


def per_user(name: str):
    async def dependency(user: CurrentUser) -> None:
        check(name, str(user.id))

    return dependency
