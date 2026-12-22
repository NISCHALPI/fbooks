//! Everything someone can take with them: one zip of their personal books, with their notes,
//! highlights and bookmarks.

use std::{
    collections::HashSet,
    fmt::Write as _,
    fs::File,
    io::{self, BufWriter, Write},
};

use tempfile::NamedTempFile;
use uuid::Uuid;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::{
    app::App,
    error::ApiError,
    extract::Format,
    library::ingest::Slot,
    storage::{Room, Storage},
};

/// Bytes of a file name, without its ending. File systems allow 255 for all of it.
const MAX_NAME: usize = 150;

struct Book {
    title: String,
    format: Format,
    sha256: Vec<u8>,
    size_bytes: i64,
}

struct Note {
    title: String,
    author: Option<String>,
    kind: String,
    percent: f64,
    label: Option<String>,
    quote: Option<String>,
    note: Option<String>,
}

/// A title as the name of a file, the same on every computer.
fn file_name(title: &str) -> String {
    let mut name: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    while name.len() > MAX_NAME {
        name.pop();
    }
    let name = name.trim_matches(['.', ' ']);
    if name.is_empty() {
        "Untitled".to_owned()
    } else {
        name.to_owned()
    }
}

/// `books/<title>.<ending>`, numbered if the title was used already.
fn entry_name(taken: &mut HashSet<String>, title: &str, ending: &str) -> String {
    let title = file_name(title);
    let mut name = format!("books/{title}.{ending}");
    let mut number = 1;
    // Some file systems take no notice of capitals.
    while !taken.insert(name.to_lowercase()) {
        number += 1;
        name = format!("books/{title} ({number}).{ending}");
    }
    name
}

/// The same shape as the export on the "Kept notes" page.
fn markdown(notes: &[Note]) -> String {
    let mut out = String::new();
    let mut book = None;
    for note in notes {
        let this = (note.title.as_str(), note.author.as_deref());
        if book != Some(this) {
            book = Some(this);
            let author = note.author.as_deref();
            let _ = match author {
                Some(author) => writeln!(out, "# {} — {author}\n", note.title),
                None => writeln!(out, "# {}\n", note.title),
            };
        }
        let kind = match note.kind.as_str() {
            "bookmark" => "Bookmark",
            "highlight" => "Highlight",
            _ => "Note",
        };
        let place = match note.label.as_deref() {
            Some(label) if !label.is_empty() => label.to_owned(),
            _ => format!("{:.0}%", note.percent),
        };
        let _ = writeln!(out, "## {kind}, {place}\n");
        if let Some(quote) = &note.quote {
            for line in quote.lines() {
                let _ = writeln!(out, "> {line}");
            }
            out.push('\n');
        }
        if let Some(text) = &note.note {
            let _ = writeln!(out, "{text}\n");
        }
    }
    out
}

fn write_zip(
    out: File,
    storage: &Storage,
    books: &[Book],
    notes: &[Note],
    room: &mut Room,
) -> Result<(), zip::result::ZipError> {
    let mut zip = ZipWriter::new(BufWriter::new(out));
    let mut taken = HashSet::new();
    let mut missing = Vec::new();
    for book in books {
        let path = storage.book(&book.sha256, book.format);
        let mut file = match File::open(&path) {
            Ok(file) => file,
            // Deleted while this was being built, or lost: the rest is still worth having.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                tracing::error!("a book's file is missing from storage, left out of a download");
                missing.push(book.title.as_str());
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        // PDFs and EPUBs are compressed already.
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .large_file(file.metadata()?.len() >= u64::from(u32::MAX));
        let name = entry_name(&mut taken, &book.title, book.format.as_str());
        zip.start_file(name, options)?;
        room.used(io::copy(&mut file, &mut zip)?);
    }
    if !missing.is_empty() {
        zip.start_file("missing-books.txt", SimpleFileOptions::default())?;
        writeln!(
            zip,
            "The server no longer has the files of these books, so they aren't in this download:\n"
        )?;
        for title in missing {
            writeln!(zip, "- {title}")?;
        }
    }
    if !notes.is_empty() {
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zip.start_file("notes.md", options)?;
        zip.write_all(markdown(notes).as_bytes())?;
    }
    zip.finish()?.flush()?;
    Ok(())
}

/// Whether `build` would be let start now: not while another is being sent, nor on a full disk.
pub async fn check(app: &App, user: Uuid) -> Result<(), ApiError> {
    let _slot = app.downloading.take(user)?;
    let size = sqlx::query_scalar!(
        r#"SELECT coalesce(sum(f.size_bytes), 0)::bigint AS "size!"
           FROM books b JOIN files f ON f.sha256 = b.file_sha256 WHERE b.owner_id = $1"#,
        user,
    )
    .fetch_one(&app.db)
    .await?;
    app.storage.room_for(size.max(0) as u64)?;
    Ok(())
}

/// Builds the zip in a file that removes itself when dropped. The slot is the member's turn: kept
/// while the zip is being sent, so one member can't pile up copies on the disk.
pub async fn build(app: &App, user: Uuid) -> Result<(NamedTempFile, Slot), ApiError> {
    let slot = app.downloading.take(user)?;
    let turn = app
        .zipping
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| ApiError::internal())?;

    let books = sqlx::query!(
        "SELECT b.title, f.sha256, f.format, f.size_bytes FROM books b JOIN files f ON f.sha256 = b.file_sha256
         WHERE b.owner_id = $1 ORDER BY lower(b.title), b.created_at",
        user,
    )
    .fetch_all(&app.db)
    .await?
    .into_iter()
    .map(|row| Book {
        title: row.title,
        format: Format::from_stored(&row.format),
        sha256: row.sha256,
        size_bytes: row.size_bytes,
    })
    .collect::<Vec<_>>();
    // All of their notes, those on catalog books and on books since deleted included.
    let notes = sqlx::query_as!(
        Note,
        r#"SELECT coalesce(b.title, a.book_title, '') AS "title!",
                  coalesce(b.author, a.book_author) AS author,
                  a.kind, a.percent, a.label, a.quote, a.note
           FROM annotations a LEFT JOIN books b ON b.id = a.book_id
           WHERE a.user_id = $1
           ORDER BY 1, a.book_id, a.percent, a.created_at"#,
        user,
    )
    .fetch_all(&app.db)
    .await?;

    // The notes and the names add little to the books, which are stored as they are.
    let size = books.iter().map(|book| book.size_bytes.max(0) as u64).sum();
    let storage = app.storage.clone();
    let mut room = storage.room_for(size)?;
    let file = storage.new_file()?;
    let out = file.reopen()?;
    let (slot, built) = tokio::task::spawn_blocking(move || {
        // Held until the work ends, even if whoever asked has gone.
        let _turn = turn;
        let built = write_zip(out, &storage, &books, &notes, &mut room);
        (slot, built)
    })
    .await
    .map_err(|_| ApiError::internal())?;
    built.map_err(|error| {
        tracing::error!("could not build a download: {error}");
        ApiError::internal()
    })?;
    Ok((file, slot))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_become_safe_names() {
        assert_eq!(file_name("../../etc/passwd"), "etc passwd");
        assert_eq!(file_name("C:\\a*b?\"<>|\n"), "C a b");
        assert_eq!(file_name("  ..  "), "Untitled");
        assert!(file_name(&"é".repeat(500)).len() <= MAX_NAME);
    }

    #[test]
    fn two_books_never_get_one_name() {
        let mut taken = HashSet::new();
        assert_eq!(
            entry_name(&mut taken, "Algebra", "pdf"),
            "books/Algebra.pdf"
        );
        assert_eq!(
            entry_name(&mut taken, "algebra", "pdf"),
            "books/algebra (2).pdf"
        );
        assert_eq!(
            entry_name(&mut taken, "Algebra", "epub"),
            "books/Algebra.epub"
        );
    }
}
