"""Format sniffing, metadata and cover extraction for uploaded books.

Everything here handles hostile input:
- PDFs are only ever opened by poppler subprocesses with a timeout (killed on expiry).
- EPUBs are read as zip members (never extracted to disk) with per-member size caps, and parsed
  with an XML parser that resolves no entities and touches no network (no XXE).
- Cover decoding is bounded by Pillow's decompression-bomb limit.
"""

import asyncio
import io
import posixpath
import re
import shutil
import tempfile
import zipfile
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import unquote

from lxml import etree
from PIL import Image, ImageOps

from app.storage import tmp_dir

Image.MAX_IMAGE_PIXELS = 40_000_000  # over 2x this raises DecompressionBombError

TOOL_TIMEOUT = 20  # seconds per poppler call
TOOL_MEMORY_BYTES = 1024**3  # address space per poppler call
MAX_MEMBER_BYTES = 20 * 1024 * 1024
MAX_ZIP_ENTRIES = 20_000
COVER_BOX = (400, 600)
MIN_TEXT_CHARS = 40  # fewer non-space chars than this in the first pages => scanned

NS_CONTAINER = "urn:oasis:names:tc:opendocument:xmlns:container"
NS_OPF = "http://www.idpf.org/2007/opf"
NS_DC = "http://purl.org/dc/elements/1.1/"


class InvalidBook(Exception):
    """The bytes look like a PDF/EPUB but are not usable."""


@dataclass
class Extracted:
    format: str
    title: str | None = None
    author: str | None = None
    description: str | None = None
    language: str | None = None
    has_text_layer: bool | None = None
    cover_webp: bytes | None = None


# ---- sniffing -------------------------------------------------------------------------


def sniff_format(path: Path) -> str | None:
    """Decide the format from content only; filename and Content-Type are never trusted."""
    with path.open("rb") as f:
        head = f.read(1024)
    if b"%PDF-" in head:
        return "pdf"
    if head[:4] == b"PK\x03\x04":
        try:
            with zipfile.ZipFile(path) as zf:
                if len(zf.infolist()) > MAX_ZIP_ENTRIES:
                    return None
                names = set(zf.namelist())
                if "META-INF/container.xml" not in names or "mimetype" not in names:
                    return None
                with zf.open("mimetype") as m:
                    if m.read(64).strip() != b"application/epub+zip":
                        return None
        except Exception:  # noqa: BLE001 - zipfile raises many types on hostile input
            return None
        return "epub"
    return None


# ---- images ---------------------------------------------------------------------------


def to_cover_webp(data: bytes) -> bytes | None:
    try:
        with Image.open(io.BytesIO(data)) as im:
            im = ImageOps.exif_transpose(im)
            if im.mode in ("RGBA", "LA", "P"):
                im = im.convert("RGBA")
                bg = Image.new("RGB", im.size, "white")
                bg.paste(im, mask=im.split()[-1])
                im = bg
            else:
                im = im.convert("RGB")
            im.thumbnail(COVER_BOX)
            out = io.BytesIO()
            im.save(out, "WEBP", quality=82, method=4)
            return out.getvalue()
    except (Image.UnidentifiedImageError, Image.DecompressionBombError, OSError, ValueError):
        return None


# ---- PDF ------------------------------------------------------------------------------


def _limited(args: tuple[str, ...]) -> tuple[str, ...]:
    # prlimit sets the limit and then execs the tool, so it's still one process to kill. It ships
    # with util-linux; on a system without it (macOS in dev) the timeout is the only limit.
    prlimit = shutil.which("prlimit")
    return (prlimit, f"--as={TOOL_MEMORY_BYTES}", "--", *args) if prlimit else args


async def _run(*args: str) -> bytes | None:
    proc = await asyncio.create_subprocess_exec(
        *_limited(args), stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.DEVNULL
    )
    try:
        out, _ = await asyncio.wait_for(proc.communicate(), TOOL_TIMEOUT)
    except TimeoutError:
        return None
    finally:
        if proc.returncode is None:  # timed out, or the request was cancelled
            proc.kill()
            await proc.wait()
    return out if proc.returncode == 0 else None


async def extract_pdf(path: Path) -> Extracted:
    info_raw, text_raw = await asyncio.gather(
        _run("pdfinfo", "-enc", "UTF-8", str(path)),
        _run("pdftotext", "-f", "1", "-l", "5", "-enc", "UTF-8", str(path), "-"),
    )
    if info_raw is None and text_raw is None:
        raise InvalidBook("poppler could not open the PDF")  # corrupt (or encrypted) file

    fields: dict[str, str] = {}
    for line in (info_raw or b"").decode("utf-8", "replace").splitlines():
        key, _, value = line.partition(":")
        fields[key.strip()] = value.strip()

    has_text = None
    if text_raw is not None:
        has_text = len("".join(text_raw.decode("utf-8", "replace").split())) >= MIN_TEXT_CHARS

    cover = None
    with tempfile.TemporaryDirectory(dir=tmp_dir()) as d:
        prefix = Path(d) / "cover"
        done = await _run(
            "pdftoppm", "-f", "1", "-l", "1", "-png", "-singlefile",
            "-scale-to", "900", str(path), str(prefix),
        )  # fmt: skip
        png = prefix.with_suffix(".png")
        if done is not None and png.is_file():
            cover = await asyncio.to_thread(lambda: to_cover_webp(png.read_bytes()))

    return Extracted(
        format="pdf",
        title=fields.get("Title") or None,
        author=fields.get("Author") or None,
        description=fields.get("Subject") or None,
        has_text_layer=has_text,
        cover_webp=cover,
    )


# ---- EPUB -----------------------------------------------------------------------------


def _parser() -> etree.XMLParser:
    return etree.XMLParser(
        resolve_entities=False, no_network=True, load_dtd=False, huge_tree=False, recover=False
    )


def _safe_member(base_dir: str, href: str) -> str:
    name = posixpath.normpath(posixpath.join(base_dir, unquote(href).split("#")[0]))
    if name.startswith(("..", "/")):
        raise InvalidBook("path escapes the archive")
    return name


def _read_member(zf: zipfile.ZipFile, name: str) -> bytes:
    try:
        with zf.open(name) as f:
            data = f.read(MAX_MEMBER_BYTES + 1)  # bound by what we actually read, not by headers
    except KeyError as e:
        raise InvalidBook(f"missing {name}") from e
    if len(data) > MAX_MEMBER_BYTES:
        raise InvalidBook(f"{name} too large")
    return data


def _text(el: etree._Element | None) -> str | None:
    if el is None:
        return None
    value = " ".join("".join(el.itertext()).split())
    return value or None


def extract_epub(path: Path) -> Extracted:
    try:
        with zipfile.ZipFile(path) as zf:
            container = etree.fromstring(_read_member(zf, "META-INF/container.xml"), _parser())
            rootfile = container.find(f".//{{{NS_CONTAINER}}}rootfile")
            if rootfile is None or not rootfile.get("full-path"):
                raise InvalidBook("no rootfile")
            opf_path = _safe_member("", rootfile.get("full-path"))
            opf = etree.fromstring(_read_member(zf, opf_path), _parser())

            creators = [_text(e) for e in opf.iterfind(f".//{{{NS_DC}}}creator")]
            description = _text(opf.find(f".//{{{NS_DC}}}description"))
            if description:
                description = re.sub(r"<[^>]+>", " ", description)
                description = " ".join(description.split())[:2000] or None
            meta = Extracted(
                format="epub",
                title=_text(opf.find(f".//{{{NS_DC}}}title")),
                author=", ".join(c for c in creators if c) or None,
                description=description,
                language=_text(opf.find(f".//{{{NS_DC}}}language")),
                has_text_layer=True,
            )

            href = _cover_href(opf)
            if href:
                try:
                    data = _read_member(zf, _safe_member(posixpath.dirname(opf_path), href))
                    meta.cover_webp = to_cover_webp(data)
                except InvalidBook:
                    pass  # a broken cover never blocks the upload
            return meta
    except InvalidBook:
        raise
    except Exception as e:
        # Besides BadZipFile and XMLSyntaxError, a crafted archive can raise NotImplementedError
        # (compression method), RuntimeError (encrypted), zlib.error, EOFError and more.
        raise InvalidBook(f"{type(e).__name__}: {e}") from e


def _cover_href(opf: etree._Element) -> str | None:
    items = {i.get("id"): i for i in opf.iterfind(f".//{{{NS_OPF}}}manifest/{{{NS_OPF}}}item")}
    for item in items.values():  # EPUB 3
        if "cover-image" in (item.get("properties") or "").split():
            return item.get("href")
    for meta in opf.iterfind(f".//{{{NS_OPF}}}metadata/{{{NS_OPF}}}meta"):  # EPUB 2
        if meta.get("name") == "cover" and meta.get("content") in items:
            return items[meta.get("content")].get("href")
    return None
