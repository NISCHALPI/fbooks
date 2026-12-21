//! Makes sample books. Give each a different `mark` and its content, so its hash, differs.

use std::io::{Cursor, Write};

use image::{ImageFormat, Rgb, RgbImage};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

pub struct Pdf<'a> {
    pub mark: &'a str,
    pub title: &'a str,
    pub author: &'a str,
    /// Words on the page. Without them it looks like a scan.
    pub text: bool,
}

impl Default for Pdf<'_> {
    fn default() -> Self {
        Self {
            mark: "",
            title: "Real Analysis",
            author: "W. Rudin",
            text: true,
        }
    }
}

impl Pdf<'_> {
    pub fn bytes(&self) -> Vec<u8> {
        let content = if self.text {
            format!(
                "BT /F1 24 Tf 72 700 Td (The quick brown fox jumps over the lazy dog while reading \
                 a long mathematical text. {}) Tj ET",
                self.mark
            )
        } else {
            format!("% {}\n72 600 200 100 re f", self.mark)
        };
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R >> >> >>"
                .to_owned(),
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
            format!(
                "<< /Title ({}) /Author ({}) /Subject (A test subject) >>",
                self.title, self.author
            ),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (number, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            write!(out, "{} 0 obj\n{body}\nendobj\n", number + 1).unwrap();
        }
        let xref = out.len();
        write!(out, "xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).unwrap();
        for offset in offsets {
            writeln!(out, "{offset:010} 00000 n ").unwrap();
        }
        write!(
            out,
            "trailer\n<< /Size {} /Root 1 0 R /Info 6 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .unwrap();
        out
    }
}

/// A PDF with the usual title, different for every mark.
pub fn pdf(mark: &str) -> Vec<u8> {
    Pdf {
        mark,
        ..Pdf::default()
    }
    .bytes()
}

pub fn png(width: u32, height: u32) -> Vec<u8> {
    let picture = RgbImage::from_pixel(width, height, Rgb([20, 30, 90]));
    let mut out = Cursor::new(Vec::new());
    picture.write_to(&mut out, ImageFormat::Png).unwrap();
    out.into_inner()
}

/// Named members, deflated, except that `mimetype` is stored as EPUB asks.
pub fn zip(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in members {
        let method = if *name == "mimetype" {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        writer
            .start_file(
                *name,
                SimpleFileOptions::default().compression_method(method),
            )
            .unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

pub const CONTAINER: &str = r#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;

pub fn package(mark: &str, title: &str, cover_href: &str, doctype: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
{doctype}<package xmlns="http://www.idpf.org/2007/opf" version="2.0" unique-identifier="id">
 <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
  <dc:identifier id="id">urn:uuid:{mark}</dc:identifier>
  <dc:title>{title}</dc:title>
  <dc:creator>P. Lax</dc:creator>
  <dc:language>en</dc:language>
  <dc:description>&lt;p&gt;A &lt;b&gt;fine&lt;/b&gt; book &amp;amp; more&lt;/p&gt;</dc:description>
  <meta name="cover" content="cover-img"/>
 </metadata>
 <manifest>
  <item id="cover-img" href="{cover_href}" media-type="image/png"/>
  <item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/>
 </manifest>
 <spine><itemref idref="c1"/></spine>
</package>"#
    )
}

/// The members of a good EPUB, with any of them swapped for something else.
pub fn epub_with(
    mark: &str,
    container: Option<&[u8]>,
    opf: Option<&[u8]>,
    cover: Option<&[u8]>,
) -> Vec<u8> {
    let good_package = package(mark, "Functional Analysis", "images/cover.png", "");
    let good_cover = png(800, 1200);
    let chapter = format!("<html><body><p>Chapter one {mark}</p></body></html>");
    zip(&[
        ("mimetype", b"application/epub+zip"),
        (
            "META-INF/container.xml",
            container.unwrap_or(CONTAINER.as_bytes()),
        ),
        ("OEBPS/content.opf", opf.unwrap_or(good_package.as_bytes())),
        ("OEBPS/c1.xhtml", chapter.as_bytes()),
        ("OEBPS/images/cover.png", cover.unwrap_or(&good_cover)),
    ])
}

pub fn epub(mark: &str) -> Vec<u8> {
    epub_with(mark, None, None, None)
}
