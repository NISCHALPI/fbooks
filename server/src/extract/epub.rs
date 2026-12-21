//! EPUBs are zip files of XML. Only the few members needed are read, each with a size cap, and the
//! XML reader knows no entities but the five built in, so a file can't make it fetch or expand
//! anything.

use std::{
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
};

use quick_xml::{Reader, XmlVersion, events::Event};
use zip::ZipArchive;

use super::{
    Extracted, MAX_AUTHOR, MAX_DESCRIPTION, MAX_LANGUAGE, MAX_TITLE, Refused, clean, cover,
};

const MAX_ENTRIES: u16 = 20_000;
/// The zip's own list of what is in it.
const MAX_DIRECTORY_BYTES: u32 = 8 * 1024 * 1024;
const MAX_MEMBER_BYTES: u64 = 20 * 1024 * 1024;
const MAX_DEPTH: usize = 128;
/// One title or description. Cut to its real limit afterwards.
const MAX_TEXT_BYTES: usize = 100_000;
const MEDIA_TYPE: &[u8] = b"application/epub+zip";

type Archive = ZipArchive<BufReader<File>>;

/// Reads the end of the zip and refuses one that announces an enormous list of contents, before
/// the zip library builds that list in memory.
fn modest_directory(file: &mut File) -> Option<bool> {
    const END_LENGTH: usize = 22;
    let length = file.seek(SeekFrom::End(0)).ok()?;
    // The end record is followed only by a comment of at most 65535 bytes.
    let tail_length = length.min(END_LENGTH as u64 + 0xFFFF + 20);
    file.seek(SeekFrom::Start(length - tail_length)).ok()?;
    let mut tail = Vec::with_capacity(tail_length as usize);
    file.take(tail_length).read_to_end(&mut tail).ok()?;
    let at = (0..=tail.len().checked_sub(END_LENGTH)?)
        .rev()
        .find(|&i| tail[i..].starts_with(b"PK\x05\x06"))?;
    let entries = u16::from_le_bytes(tail[at + 10..at + 12].try_into().ok()?);
    let size = u32::from_le_bytes(tail[at + 12..at + 16].try_into().ok()?);
    // A zip64 record would replace these numbers with its own. No real EPUB needs one.
    let zip64 = at >= 20 && tail[at - 20..].starts_with(b"PK\x06\x07");
    Some(!zip64 && entries <= MAX_ENTRIES && size <= MAX_DIRECTORY_BYTES)
}

fn open(path: &Path) -> Option<Archive> {
    let mut file = File::open(path).ok()?;
    if !modest_directory(&mut file)? {
        return None;
    }
    file.rewind().ok()?;
    ZipArchive::new(BufReader::new(file)).ok()
}

/// Bounded by what actually comes out, not by what the zip claims.
fn member(archive: &mut Archive, name: &str) -> Result<Vec<u8>, Refused> {
    let entry = archive.by_name(name).map_err(|_| Refused::Damaged)?;
    let mut data = Vec::new();
    entry
        .take(MAX_MEMBER_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(|_| Refused::Damaged)?;
    if data.len() as u64 > MAX_MEMBER_BYTES {
        return Err(Refused::Damaged);
    }
    Ok(data)
}

pub fn looks_like_one(path: &Path) -> bool {
    let Some(mut archive) = open(path) else {
        return false;
    };
    let says_so = archive.by_name("mimetype").ok().and_then(|entry| {
        let mut text = Vec::new();
        entry.take(64).read_to_end(&mut text).ok()?;
        Some(text.trim_ascii() == MEDIA_TYPE)
    });
    says_so == Some(true) && archive.index_for_name("META-INF/container.xml").is_some()
}

pub fn read(path: &Path) -> Result<Extracted, Refused> {
    let mut archive = open(path).ok_or(Refused::Damaged)?;
    let container = member(&mut archive, "META-INF/container.xml")?;
    let rootfile = root_file(&container)?;
    let package_path = inside_archive("", &rootfile).ok_or(Refused::Damaged)?;
    let package = read_package(&member(&mut archive, &package_path)?)?;

    let folder = package_path
        .rsplit_once('/')
        .map_or("", |(folder, _)| folder);
    // A broken or missing cover never blocks the upload.
    let cover_webp = package
        .cover_href()
        .and_then(|href| inside_archive(folder, href))
        .and_then(|name| member(&mut archive, &name).ok())
        .and_then(|data| cover::to_webp(&data));

    Ok(Extracted {
        title: clean(&package.title, MAX_TITLE, false),
        author: clean(&package.creators.join(", "), MAX_AUTHOR, false),
        description: clean(&plain_text(&package.description), MAX_DESCRIPTION, false),
        language: clean(&package.language, MAX_LANGUAGE, false),
        has_text_layer: Some(true),
        cover_webp,
    })
}

/// The member a link points to, or `None` if it would leave the archive.
fn inside_archive(folder: &str, href: &str) -> Option<String> {
    let href = href.split('#').next().unwrap_or_default();
    let href = percent_encoding::percent_decode_str(href)
        .decode_utf8()
        .ok()?;
    if href.starts_with('/') || href.contains('\0') {
        return None;
    }
    let mut parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
    for part in href.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// An element as the reader goes through the document.
struct Element {
    name: String,
    attributes: Vec<(String, String)>,
}

impl Element {
    fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

enum Step<'a> {
    Open(Element),
    Text(&'a str),
    Close,
}

/// Goes through a document, giving names without their prefixes.
fn walk(xml: &[u8], mut visit: impl FnMut(Step<'_>)) -> Result<(), Refused> {
    let text = String::from_utf8_lossy(xml);
    let mut reader = Reader::from_str(text.trim_start_matches('\u{feff}'));
    let mut depth = 0;
    loop {
        let event = reader.read_event().map_err(|_| Refused::Damaged)?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(tag) | Event::Empty(tag) => {
                let attributes = tag
                    .attributes()
                    .filter_map(Result::ok)
                    .filter_map(|a| {
                        // Fails on an entity of the file's own making, which is left out.
                        let value = a.normalized_value(XmlVersion::Implicit1_0).ok()?;
                        Some((a.key.local_name().as_ref().to_owned(), value.into_owned()))
                    })
                    .collect();
                visit(Step::Open(Element {
                    name: tag.local_name().as_ref().to_owned(),
                    attributes,
                }));
                if empty {
                    visit(Step::Close);
                } else {
                    depth += 1;
                    if depth > MAX_DEPTH {
                        return Err(Refused::Damaged);
                    }
                }
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                visit(Step::Close);
            }
            Event::Text(part) => visit(Step::Text(&part.xml10_content())),
            Event::CData(part) => visit(Step::Text(&part.xml10_content())),
            Event::GeneralRef(reference) => {
                if let Ok(Some(c)) = reference.resolve_char_ref() {
                    visit(Step::Text(c.encode_utf8(&mut [0; 4])));
                } else if let Some(text) =
                    quick_xml::escape::resolve_predefined_entity(&reference.xml10_content())
                {
                    visit(Step::Text(text));
                }
            }
            Event::Eof => return Ok(()),
            _ => {}
        }
    }
}

fn root_file(container: &[u8]) -> Result<String, Refused> {
    let mut found = None;
    walk(container, |step| {
        if let Step::Open(element) = step
            && element.name == "rootfile"
            && found.is_none()
        {
            found = element.attribute("full-path").map(str::to_owned);
        }
    })?;
    found.ok_or(Refused::Damaged)
}

struct Item {
    id: String,
    href: String,
    is_cover: bool,
}

#[derive(Default)]
struct Package {
    title: String,
    creators: Vec<String>,
    description: String,
    language: String,
    items: Vec<Item>,
    /// How EPUB 2 names the cover.
    cover_id: Option<String>,
}

impl Package {
    fn cover_href(&self) -> Option<&str> {
        self.items
            .iter()
            .find(|item| item.is_cover)
            .or_else(|| {
                let id = self.cover_id.as_ref()?;
                self.items.iter().find(|item| &item.id == id)
            })
            .map(|item| item.href.as_str())
    }
}

fn read_package(xml: &[u8]) -> Result<Package, Refused> {
    let mut package = Package::default();
    // The open elements' names, and the text being collected for the one at this depth.
    let mut open: Vec<String> = Vec::new();
    let mut collecting: Option<(usize, String)> = None;
    walk(xml, |step| match step {
        Step::Open(element) => {
            let in_metadata = open.iter().any(|name| name == "metadata");
            match element.name.as_str() {
                "title" | "creator" | "description" | "language"
                    if in_metadata && collecting.is_none() =>
                {
                    collecting = Some((open.len(), String::new()));
                }
                "item" => package.items.push(Item {
                    id: element.attribute("id").unwrap_or_default().to_owned(),
                    href: element.attribute("href").unwrap_or_default().to_owned(),
                    is_cover: element
                        .attribute("properties")
                        .is_some_and(|p| p.split_whitespace().any(|word| word == "cover-image")),
                }),
                "meta" if element.attribute("name") == Some("cover") => {
                    package.cover_id = element.attribute("content").map(str::to_owned);
                }
                _ => {}
            }
            open.push(element.name);
        }
        Step::Text(part) => {
            if let Some((_, text)) = &mut collecting
                && text.len() + part.len() <= MAX_TEXT_BYTES
            {
                text.push_str(part);
            }
        }
        Step::Close => {
            let Some(name) = open.pop() else { return };
            if collecting
                .as_ref()
                .is_some_and(|(depth, _)| *depth == open.len())
            {
                let (_, text) = collecting.take().unwrap_or_default();
                match name.as_str() {
                    "title" if package.title.is_empty() => package.title = text,
                    "creator" if package.creators.len() < 20 => {
                        if let Some(creator) = clean(&text, MAX_AUTHOR, false) {
                            package.creators.push(creator);
                        }
                    }
                    "description" if package.description.is_empty() => package.description = text,
                    "language" if package.language.is_empty() => package.language = text,
                    _ => {}
                }
            }
        }
    })?;
    Ok(package)
}

/// Descriptions are often HTML; we show plain text.
fn plain_text(html: &str) -> String {
    let text = without_tags(html);
    let entity = |name: &str| match name {
        "nbsp" => Some(" "),
        name => quick_xml::escape::resolve_predefined_entity(name),
    };
    // A lone `&` or an entity we don't know leaves it as it was.
    match quick_xml::escape::unescape_with(&text, entity) {
        Ok(decoded) => decoded.into_owned(),
        Err(_) => text,
    }
}

fn without_tags(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        let Some(length) = rest[start..].find('>') else {
            break;
        };
        text.push_str(&rest[..start]);
        text.push(' ');
        rest = &rest[start + length + 1..];
    }
    text.push_str(rest);
    text
}

#[cfg(test)]
mod tests {
    use super::{inside_archive, without_tags};

    #[test]
    fn links_cannot_leave_the_archive() {
        assert_eq!(
            inside_archive("OEBPS", "images/a%20b.png#x").as_deref(),
            Some("OEBPS/images/a b.png")
        );
        assert_eq!(
            inside_archive("OEBPS", "../cover.png").as_deref(),
            Some("cover.png")
        );
        for bad in ["../../x", "/etc/passwd", "a%00b", "%2e%2e/%2e%2e/x"] {
            assert_eq!(inside_archive("OEBPS", bad), None, "{bad}");
        }
    }

    #[test]
    fn tags_are_dropped_from_descriptions() {
        let words: Vec<_> = without_tags("<p>A <b>fine</b> book</p> a < b")
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        assert_eq!(words, ["A", "fine", "book", "a", "<", "b"]);
    }
}
