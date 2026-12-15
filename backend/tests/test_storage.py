import hashlib
from pathlib import Path

import pytest

from app.storage import InvalidKeyError, LocalStorage, make_key


def test_put_exists_delete(tmp_path: Path) -> None:
    store = LocalStorage(tmp_path / "data")
    src = tmp_path / "in.pdf"
    src.write_bytes(b"%PDF-1.7 hello")
    sha = hashlib.sha256(src.read_bytes()).hexdigest()
    key = make_key("books", sha, "pdf")

    assert not store.exists(key)
    store.put(src, key)
    store.put(src, key)  # idempotent
    assert store.exists(key)
    assert store.path(key).read_bytes() == src.read_bytes()
    store.delete(key)
    store.delete(key)  # missing_ok
    assert not store.exists(key)


@pytest.mark.parametrize(
    "key",
    [
        "../etc/passwd",
        "books/../../x.pdf",
        "/abs/path.pdf",
        "books/ab/short.pdf",
        "books/zz/" + "z" * 64 + ".pdf",
        "other/ab/" + "a" * 64 + ".pdf",
    ],
)
def test_rejects_bad_keys(tmp_path: Path, key: str) -> None:
    with pytest.raises(InvalidKeyError):
        LocalStorage(tmp_path).path(key)
