"""Content-addressed file storage behind a small protocol (local disk now, S3/R2 later)."""

import os
import re
import shutil
from functools import lru_cache
from pathlib import Path
from typing import Protocol

from app.config import get_settings

_KEY_RE = re.compile(r"^(books|covers)/[0-9a-f]{2}/[0-9a-f]{64}\.(pdf|epub|webp)$")


class InvalidKeyError(ValueError):
    pass


def make_key(kind: str, sha256: str, ext: str) -> str:
    key = f"{kind}/{sha256[:2]}/{sha256}.{ext}"
    if not _KEY_RE.match(key):
        raise InvalidKeyError(key)
    return key


class StorageDriver(Protocol):
    def put(self, src: Path, key: str) -> None: ...
    def put_bytes(self, data: bytes, key: str) -> None: ...
    def path(self, key: str) -> Path: ...
    def exists(self, key: str) -> bool: ...
    def delete(self, key: str) -> None: ...


class LocalStorage:
    def __init__(self, root: Path) -> None:
        self.root = root.resolve()

    def path(self, key: str) -> Path:
        if not _KEY_RE.match(key):
            raise InvalidKeyError(key)
        p = (self.root / key).resolve()
        if not p.is_relative_to(self.root):  # defence in depth
            raise InvalidKeyError(key)
        return p

    def put(self, src: Path, key: str) -> None:
        dest = self.path(key)
        if dest.exists():  # content-addressed: identical bytes already stored
            return
        dest.parent.mkdir(parents=True, exist_ok=True)
        tmp = dest.with_suffix(dest.suffix + ".tmp")
        shutil.copyfile(src, tmp)
        os.replace(tmp, dest)  # atomic on the same filesystem

    def put_bytes(self, data: bytes, key: str) -> None:
        dest = self.path(key)
        if dest.exists():
            return
        dest.parent.mkdir(parents=True, exist_ok=True)
        tmp = dest.with_suffix(dest.suffix + ".tmp")
        tmp.write_bytes(data)
        os.replace(tmp, dest)

    def exists(self, key: str) -> bool:
        return self.path(key).is_file()

    def delete(self, key: str) -> None:
        self.path(key).unlink(missing_ok=True)


@lru_cache
def get_storage() -> LocalStorage:
    return LocalStorage(get_settings().data_dir / "files")


def tmp_dir() -> Path:
    """Scratch space for in-flight uploads (same filesystem as the store so moves are cheap)."""
    path = (get_settings().data_dir / "tmp").resolve()
    path.mkdir(parents=True, exist_ok=True)
    return path
