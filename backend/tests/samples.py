"""Generators for sample books. Each takes `unique` so content (hence sha256) differs per test."""

import io
import zipfile

from PIL import Image, ImageDraw

LOREM = "The quick brown fox jumps over the lazy dog while reading a very long mathematical text."


def make_text_pdf(
    unique: str = "", title: str = "Real Analysis", author: str = "W. Rudin", pages: int = 1
) -> bytes:
    """`pages` pages; page n says "Page n of N" in large type so tests can read where they are."""
    n = pages
    first_page = 3
    kids = " ".join(f"{first_page + 2 * i} 0 R" for i in range(n))
    font_obj = first_page + 2 * n
    info_obj = font_obj + 1
    objs: list[bytes] = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        f"<< /Type /Pages /Kids [{kids}] /Count {n} >>".encode(),
    ]
    for i in range(n):
        page_obj = first_page + 2 * i
        text = f"Page {i + 1} of {n}" if n > 1 else LOREM + f" {unique}"
        content = f"BT /F1 24 Tf 72 700 Td ({text}) Tj ET".encode()
        objs.append(
            f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {page_obj + 1} 0 R "
            f"/Resources << /Font << /F1 {font_obj} 0 R >> >> >>".encode()
        )
        objs.append(b"<< /Length %d >>\nstream\n" % len(content) + content + b"\nendstream")
    objs.append(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
    objs.append(f"<< /Title ({title}) /Author ({author}) /Subject (A test subject) >>".encode())
    out = b"%PDF-1.4\n"
    offsets = []
    for i, body in enumerate(objs, 1):
        offsets.append(len(out))
        out += f"{i} 0 obj\n".encode() + body + b"\nendobj\n"
    xref = len(out)
    out += f"xref\n0 {len(objs) + 1}\n0000000000 65535 f \n".encode()
    out += b"".join(f"{o:010d} 00000 n \n".encode() for o in offsets)
    out += (
        f"trailer\n<< /Size {len(objs) + 1} /Root 1 0 R /Info {info_obj} 0 R >>\n"
        f"startxref\n{xref}\n%%EOF\n"
    ).encode()
    return out


def make_scanned_pdf(unique: str = "") -> bytes:
    """A PDF whose only content is a picture: no text layer."""
    im = Image.new("RGB", (600, 800), "white")
    ImageDraw.Draw(im).text((50, 50), f"scanned page {unique}", fill="black")
    buf = io.BytesIO()
    im.save(buf, "PDF")
    return buf.getvalue()


def png_bytes(color: str = "red", size=(800, 1200)) -> bytes:
    buf = io.BytesIO()
    Image.new("RGB", size, color).save(buf, "PNG")
    return buf.getvalue()


def make_epub(
    unique: str = "",
    title: str = "Functional Analysis",
    author: str = "P. Lax",
    doctype: str = "",
    mimetype: bytes = b"application/epub+zip",
    cover: bytes | None = None,
    chapters: int = 1,
    inline_script: str = "",
) -> bytes:
    items = "\n".join(
        f'  <item id="c{i}" href="c{i}.xhtml" media-type="application/xhtml+xml"/>'
        for i in range(1, chapters + 1)
    )
    if chapters > 1:  # a navigable table of contents (EPUB 2 NCX)
        items += '\n  <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>'
    spine = "".join(f'<itemref idref="c{i}"/>' for i in range(1, chapters + 1))
    opf = f"""<?xml version="1.0" encoding="utf-8"?>
{doctype}<package xmlns="http://www.idpf.org/2007/opf" version="2.0" unique-identifier="id">
 <metadata xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:opf="http://www.idpf.org/2007/opf">
  <dc:identifier id="id">urn:uuid:{unique or "x"}</dc:identifier>
  <dc:title>{title}</dc:title>
  <dc:creator>{author}</dc:creator>
  <dc:language>en</dc:language>
  <dc:description>&lt;p&gt;A &lt;b&gt;fine&lt;/b&gt; book&lt;/p&gt;</dc:description>
  <meta name="cover" content="cover-img"/>
 </metadata>
 <manifest>
  <item id="cover-img" href="images/cover.png" media-type="image/png"/>
{items}
 </manifest>
 <spine{' toc="ncx"' if chapters > 1 else ""}>{spine}</spine>
</package>"""
    container = (
        '<?xml version="1.0"?><container version="1.0" '
        'xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles>'
        '<rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>'
        "</rootfiles></container>"
    )
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as zf:
        zf.writestr("mimetype", mimetype, compress_type=zipfile.ZIP_STORED)
        zf.writestr("META-INF/container.xml", container)
        zf.writestr("OEBPS/content.opf", opf)
        if chapters > 1:
            points = "".join(
                f'<navPoint id="n{i}" playOrder="{i}"><navLabel><text>Chapter {i}</text></navLabel>'
                f'<content src="c{i}.xhtml"/></navPoint>'
                for i in range(1, chapters + 1)
            )
            zf.writestr(
                "OEBPS/toc.ncx",
                '<?xml version="1.0" encoding="utf-8"?>'
                '<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1">'
                f"<head/><docTitle><text>{title}</text></docTitle><navMap>{points}</navMap></ncx>",
            )
        for i in range(1, chapters + 1):
            body = "".join(
                f"<p>{LOREM} Chapter {i}, paragraph {j}. {unique}</p>" for j in range(30)
            )
            head = f"<head><title>Chapter {i}</title></head>"
            script = (
                f'<script type="text/javascript">{inline_script}</script>' if inline_script else ""
            )
            page = (
                '<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml">'
                f"{head}<body><h1>Chapter {i}</h1>{script}{body}</body></html>"
                if chapters > 1
                else f"<html><body><p>Chapter one {unique}</p></body></html>"
            )
            zf.writestr(f"OEBPS/c{i}.xhtml", page)
        zf.writestr("OEBPS/images/cover.png", cover or png_bytes("navy"))
    return buf.getvalue()
