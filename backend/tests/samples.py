"""Generators for sample books. Each takes `unique` so content (hence sha256) differs per test."""

import io
import zipfile

from PIL import Image, ImageDraw

LOREM = "The quick brown fox jumps over the lazy dog while reading a very long mathematical text."


def make_text_pdf(
    unique: str = "", title: str = "Real Analysis", author: str = "W. Rudin"
) -> bytes:
    content = f"BT /F1 14 Tf 72 700 Td ({LOREM} {unique}) Tj ET".encode()
    objs = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R "
        b"/Resources << /Font << /F1 5 0 R >> >> >>",
        b"<< /Length %d >>\nstream\n" % len(content) + content + b"\nendstream",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        f"<< /Title ({title}) /Author ({author}) /Subject (A test subject) >>".encode(),
    ]
    out = b"%PDF-1.4\n"
    offsets = []
    for i, body in enumerate(objs, 1):
        offsets.append(len(out))
        out += f"{i} 0 obj\n".encode() + body + b"\nendobj\n"
    xref = len(out)
    out += f"xref\n0 {len(objs) + 1}\n0000000000 65535 f \n".encode()
    out += b"".join(f"{o:010d} 00000 n \n".encode() for o in offsets)
    out += (
        f"trailer\n<< /Size {len(objs) + 1} /Root 1 0 R /Info 6 0 R >>\nstartxref\n{xref}\n%%EOF\n"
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
) -> bytes:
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
  <item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/>
 </manifest>
 <spine><itemref idref="c1"/></spine>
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
        zf.writestr("OEBPS/c1.xhtml", f"<html><body><p>Chapter one {unique}</p></body></html>")
        zf.writestr("OEBPS/images/cover.png", cover or png_bytes("navy"))
    return buf.getvalue()
