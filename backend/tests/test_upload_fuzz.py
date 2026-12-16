# ruff: noqa: S311, E501  (seeded randomness is the point; fixtures read better unwrapped)
"""Hostile uploads. Whatever the bytes are, the answer must be a clean accept or a clean refusal:
never a 500, never a temp file left behind, never a stored blob that no book points to."""

import io
import random
import struct
import zipfile
import zlib
from pathlib import Path

import pytest
from sqlalchemy import select

from app.config import get_settings
from app.db import get_engine
from app.models import Book
from app.services import extract
from tests.conftest import upload
from tests.samples import make_epub, make_text_pdf, png_bytes

CLEAN = {201, 400, 409, 413, 415, 422}


def _files(root: Path) -> set[str]:
    return {str(p.relative_to(root)) for p in root.rglob("*") if p.is_file()}


@pytest.fixture
def check(alice, monkeypatch):
    """Upload bytes and assert everything that must hold no matter what they were."""
    monkeypatch.setattr(get_settings(), "rate_limit_uploads", 1_000_000)
    store = get_settings().data_dir / "files"
    before = _files(store)

    async def run(data: bytes, label: str = "") -> int:
        try:
            r = await upload(alice, data)
        except Exception as e:
            pytest.fail(f"{label}: unhandled {type(e).__name__}: {e}")
        assert r.status_code in CLEAN, f"{label}: {r.status_code} {r.text}"

        tmp = get_settings().data_dir / "tmp"
        assert not tmp.exists() or not _files(tmp), f"{label}: left files in tmp"
        async with get_engine().connect() as conn:
            rows = (await conn.execute(select(Book.file_key, Book.cover_key))).all()
        referenced = {key for row in rows for key in row if key}
        orphans = _files(store) - before - referenced
        assert not orphans, f"{label}: orphaned {orphans}"

        if r.status_code == 201:
            book = r.json()
            served = await alice.get(f"/api/books/{book['id']}/file")
            assert served.status_code == 200, label
            expected = {"pdf": "application/pdf", "epub": "application/epub+zip"}[book["format"]]
            assert served.headers["content-type"] == expected, label
            assert served.headers["x-content-type-options"] == "nosniff", label
            assert "sandbox" in served.headers["content-security-policy"], label
        return r.status_code

    return run


def _zip(members: dict[str, bytes], compression: int = zipfile.ZIP_DEFLATED) -> bytes:
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", compression) as zf:
        for name, data in members.items():
            zf.writestr(name, data)
    return buf.getvalue()


def _epub_with(**replace: bytes) -> bytes:
    """A valid EPUB with some members swapped out. Keys: container, opf, cover."""
    names = {
        "container": "META-INF/container.xml",
        "opf": "OEBPS/content.opf",
        "cover": "OEBPS/images/cover.png",
    }
    with zipfile.ZipFile(io.BytesIO(make_epub("base"))) as zf:
        members = {i.filename: zf.read(i) for i in zf.infolist()}
    members |= {names[k]: v for k, v in replace.items()}
    return _zip(members)


def _opf(cover_href: str = "images/cover.png", title: str = "T") -> bytes:
    return f"""<?xml version="1.0"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
 <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{title}</dc:title></metadata>
 <manifest><item id="c" properties="cover-image" href="{cover_href}" media-type="image/png"/></manifest>
</package>""".encode()


def _set_zip_field(data: bytes, offset_local: int, offset_central: int, value: int) -> bytes:
    """Overwrite a 16-bit header field of every member after `mimetype`."""
    out = bytearray(data)
    for signature, offset in ((b"PK\x03\x04", offset_local), (b"PK\x01\x02", offset_central)):
        at, first = out.find(signature), True
        while at != -1:
            if not first:
                struct.pack_into("<H", out, at + offset, value)
            first = False
            at = out.find(signature, at + 4)
    return bytes(out)


def _png_bomb() -> bytes:
    """A tiny PNG whose header claims 60000 x 60000 pixels."""

    def chunk(kind: bytes, body: bytes) -> bytes:
        return (
            struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
        )

    header = struct.pack(">IIBBBBB", 60_000, 60_000, 8, 2, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(b"\0" * 1000))
        + chunk(b"IEND", b"")
    )


LAUGHS = (
    '<?xml version="1.0"?><!DOCTYPE c [<!ENTITY a "ha">'
    + "".join(
        f'<!ENTITY {new} "{("&" + old + ";") * 10}">'
        for old, new in zip("abcdefghi", "bcdefghij", strict=True)
    )
    + ']><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">&j;</container>'
).encode()

XXE = (
    b'<?xml version="1.0"?><!DOCTYPE c [<!ENTITY x SYSTEM "file:///etc/passwd">]>'
    b'<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">&x;</container>'
)

stored = make_epub("fields")
CORPUS = {
    "empty": b"",
    "random": random.Random(1).randbytes(4096),
    "renamed exe": b"MZ" + random.Random(2).randbytes(4096),
    "html with a pdf marker": b"<html><script>alert(1)</script>%PDF-1.4</html>",
    "pdf marker only": b"%PDF-1.4\n",
    "truncated pdf": make_text_pdf("trunc")[:300],
    "pdf with NUL in title": make_text_pdf("nul", title="a\\000b", author="c\\000d"),
    "pdf with invalid utf-16 title": make_text_pdf("u16", title="\\376\\377\\330\\000"),
    "zip magic only": b"PK\x03\x04",
    "plain zip": _zip({"hello.txt": b"hi"}),
    "too many entries": _zip(
        {f"f{i}": b"" for i in range(extract.MAX_ZIP_ENTRIES + 1)}, zipfile.ZIP_STORED
    ),
    "opf inflates past the cap": _epub_with(opf=b" " * (extract.MAX_MEMBER_BYTES + 1)),
    "cover inflates past the cap": _epub_with(cover=b"\0" * (extract.MAX_MEMBER_BYTES + 1)),
    "cover path escapes": _epub_with(opf=_opf("../../../../etc/passwd")),
    "cover path absolute": _epub_with(opf=_opf("/etc/passwd")),
    "cover path has NUL": _epub_with(opf=_opf("a%00b.png")),
    "rootfile escapes": _epub_with(
        container=b'<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">'
        b'<rootfiles><rootfile full-path="../../x.opf"/></rootfiles></container>'
    ),
    "xxe": _epub_with(container=XXE),
    "billion laughs": _epub_with(container=LAUGHS),
    "deeply nested opf": _epub_with(opf=b"<a>" * 100_000 + b"</a>" * 100_000),
    "cover is a decompression bomb": _epub_with(cover=_png_bomb()),
    "cover is garbage": _epub_with(cover=b"\x89PNG\r\n\x1a\nnope"),
    "cover is a truncated png": _epub_with(cover=png_bytes()[:200]),
    "unknown compression method": _set_zip_field(stored, 8, 10, 99),
    "members marked encrypted": _set_zip_field(stored, 6, 8, 1),
    "pdf and zip at once": make_text_pdf("poly") + make_epub("poly"),
}


@pytest.mark.parametrize("name", CORPUS)
async def test_crafted(check, name):
    await check(CORPUS[name], name)


async def test_external_entities_are_not_resolved(alice):
    opf = (
        '<?xml version="1.0"?><!DOCTYPE p [<!ENTITY x SYSTEM "file:///etc/hostname">]>'
        '<package xmlns="http://www.idpf.org/2007/opf"><metadata '
        'xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>safe&x;</dc:title></metadata>'
        "</package>"
    )
    r = await upload(alice, _epub_with(opf=opf.encode()))
    if r.status_code == 201:
        hostname = Path("/etc/hostname")
        secret = hostname.read_text().strip() if hostname.exists() else None  # noqa: ASYNC240
        assert not secret or secret not in r.json()["title"]


def _mutations(seed: bytes, rng: random.Random, n: int):
    for i in range(n):
        data = bytearray(seed)
        kind = i % 4
        if kind == 0:
            del data[rng.randrange(1, len(data)) :]
        elif kind == 1:
            for _ in range(rng.randint(1, 12)):
                data[rng.randrange(len(data))] ^= 1 << rng.randrange(8)
        elif kind == 2:
            at = rng.randrange(len(data))
            data[at : at + rng.randint(1, 64)] = rng.randbytes(rng.randint(0, 64))
        else:  # keep the signature, scramble the tail, where zip and pdf keep their index
            at = rng.randrange(len(data) * 2 // 3, len(data))
            data[at:] = rng.randbytes(len(data) - at)
        yield bytes(data)


@pytest.mark.parametrize(
    ("name", "seed", "n"),
    [("pdf", make_text_pdf("mutate"), 120), ("epub", make_epub("mutate"), 400)],
    ids=["pdf", "epub"],
)
async def test_mutated(check, name, seed, n):
    for i, data in enumerate(_mutations(seed, random.Random(20261215), n)):
        await check(data, f"{name} mutation {i}")


async def test_nul_characters_in_typed_text_are_refused_cleanly(alice):
    book = (await upload(alice, make_text_pdf("typed"))).json()["id"]
    r = await alice.patch(f"/api/books/{book}", json={"title": "a\x00b"})
    assert (r.status_code, r.json()["detail"]["code"]) == (422, "invalid_text")
    note = {"kind": "bookmark", "locator": "1", "note": "a\x00b"}
    r = await alice.post(f"/api/books/{book}/annotations", json=note)
    assert r.status_code == 422
