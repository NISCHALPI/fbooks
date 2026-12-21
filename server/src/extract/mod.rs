//! Reads an uploaded file: what it is, what it is called, and its cover.
//!
//! Every byte here is chosen by whoever uploaded it. PDFs are only opened by poppler, run apart
//! from the server with limits on time and memory. EPUBs are read member by member, never unpacked
//! to disk. Nothing from a file reaches the database without going through `clean`.

mod cover;
mod epub;
mod pdf;

use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

use serde::Serialize;
use utoipa::ToSchema;

pub use pdf::check_tools;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Pdf,
    Epub,
}

impl Format {
    /// As stored, and as the file extension.
    pub fn as_str(self) -> &'static str {
        match self {
            Format::Pdf => "pdf",
            Format::Epub => "epub",
        }
    }

    pub fn from_stored(text: &str) -> Self {
        // The database allows nothing but these two.
        if text == "epub" {
            Format::Epub
        } else {
            Format::Pdf
        }
    }

    pub fn media_type(self) -> &'static str {
        match self {
            Format::Pdf => "application/pdf",
            Format::Epub => "application/epub+zip",
        }
    }
}

#[derive(Debug, Default)]
pub struct Extracted {
    pub title: Option<String>,
    pub author: Option<String>,
    pub description: Option<String>,
    pub language: Option<String>,
    /// False for a scan: pictures of pages, with no words to select or search.
    pub has_text_layer: Option<bool>,
    pub cover_webp: Option<Vec<u8>>,
}

#[derive(Debug)]
pub enum Refused {
    /// Neither a PDF nor an EPUB.
    Unsupported,
    /// It says it is one, but can't be read.
    Damaged,
    /// Our fault, not the file's.
    Io(io::Error),
}

impl From<io::Error> for Refused {
    fn from(error: io::Error) -> Self {
        Refused::Io(error)
    }
}

/// Decides the format from the content alone (never the name or what the browser says) and reads
/// the details. `work` is an empty folder for pictures made along the way.
pub async fn extract(path: &Path, work: &Path) -> Result<(Format, Extracted), Refused> {
    let format = {
        let path = path.to_owned();
        blocking(move || sniff(&path)).await??
    };
    let extracted = match format {
        Format::Pdf => pdf::read(path, work).await?,
        Format::Epub => {
            let path = path.to_owned();
            blocking(move || epub::read(&path)).await??
        }
    };
    Ok((format, extracted))
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Refused> {
    // It fails only if the work panicked, which is a damaged file we did not expect.
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| Refused::Damaged)
}

fn sniff(path: &Path) -> Result<Format, Refused> {
    let mut head = Vec::with_capacity(1024);
    File::open(path)?.take(1024).read_to_end(&mut head)?;
    if head.windows(5).any(|window| window == b"%PDF-") {
        return Ok(Format::Pdf);
    }
    if head.starts_with(b"PK\x03\x04") && epub::looks_like_one(path) {
        return Ok(Format::Epub);
    }
    Err(Refused::Unsupported)
}

/// Text from a file, made fit to store and show: no control characters (Postgres cannot hold NUL),
/// no stray space, no endless values. `None` when nothing is left.
pub fn clean(text: &str, max_chars: usize, keep_lines: bool) -> Option<String> {
    let text: String = text
        .chars()
        .map(|c| match c {
            '\n' | '\t' if keep_lines => c,
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let text = if keep_lines {
        text.trim().to_owned()
    } else {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let cut: String = text.chars().take(max_chars).collect();
    let cut = cut.trim_end();
    (!cut.is_empty()).then(|| cut.to_owned())
}

pub const MAX_TITLE: usize = 500;
pub const MAX_AUTHOR: usize = 500;
pub const MAX_DESCRIPTION: usize = 5000;
pub const MAX_LANGUAGE: usize = 35;

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn text_from_files_is_tamed() {
        assert_eq!(clean("  a\0b\r\n c ", 100, false).as_deref(), Some("a b c"));
        assert_eq!(clean("one\ntwo\0", 100, true).as_deref(), Some("one\ntwo"));
        assert_eq!(clean("héllo wörld", 6, false).as_deref(), Some("héllo"));
        assert_eq!(clean(" \0\t ", 100, false), None);
    }
}
