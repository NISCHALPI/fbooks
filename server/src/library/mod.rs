//! Books as one person sees them, and the files behind them.
//!
//! Who may open a book is decided in one place, the database function `can_read`.

pub mod ingest;

use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    error::ApiError,
    extract::{self, Format, MAX_AUTHOR, MAX_DESCRIPTION, MAX_LANGUAGE, MAX_TITLE},
    session::{CurrentUser, Role},
    storage::Storage,
};

/// From here on a book counts as finished.
pub const FINISHED_PERCENT: f64 = 99.5;

/// Where a catalog book stands.
#[derive(Serialize, ToSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CatalogStatus {
    /// Waiting for an admin to review it.
    Pending,
    Published,
    /// No longer in the catalog. Whoever had it keeps it.
    Removed,
}

impl CatalogStatus {
    pub fn from_stored(text: &str) -> Self {
        // The database allows nothing but these three.
        match text {
            "pending" => Self::Pending,
            "published" => Self::Published,
            _ => Self::Removed,
        }
    }
}

/// What kind of document a book is. What it is about is for tags to say.
#[derive(Serialize, Deserialize, ToSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DocumentType {
    /// Any book that isn't one of the others.
    Book,
    Textbook,
    Paper,
    Thesis,
    ResearchNotes,
    LectureNotes,
    Slides,
    Report,
    Manual,
}

impl DocumentType {
    pub const ALL: [Self; 9] = [
        Self::Book,
        Self::Textbook,
        Self::Paper,
        Self::Thesis,
        Self::ResearchNotes,
        Self::LectureNotes,
        Self::Slides,
        Self::Report,
        Self::Manual,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Book => "book",
            Self::Textbook => "textbook",
            Self::Paper => "paper",
            Self::Thesis => "thesis",
            Self::ResearchNotes => "research_notes",
            Self::LectureNotes => "lecture_notes",
            Self::Slides => "slides",
            Self::Report => "report",
            Self::Manual => "manual",
        }
    }

    pub fn from_stored(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }
}

/// How many books are of one type.
#[derive(Serialize, ToSchema)]
pub struct TypeCount {
    /// Null counts the books nobody has given a type.
    pub document_type: Option<DocumentType>,
    pub count: i64,
}

#[derive(Serialize, ToSchema)]
pub struct Book {
    pub id: Uuid,
    pub title: String,
    pub author: Option<String>,
    pub description: Option<String>,
    pub language: Option<String>,
    pub isbn: Option<String>,
    pub publisher: Option<String>,
    pub published_year: Option<i32>,
    pub edition: Option<String>,
    /// Null until someone says.
    pub document_type: Option<DocumentType>,
    pub format: Format,
    pub size_bytes: i64,
    pub has_cover: bool,
    /// False for a scanned book.
    pub has_text_layer: Option<bool>,
    /// A shared catalog book. Otherwise it is someone's personal one.
    pub is_catalog: bool,
    /// Only for catalog books.
    pub catalog_status: Option<CatalogStatus>,
    /// Your own personal book.
    pub is_owner: bool,
    /// You may change its details: your personal book, or a catalog book if you are an admin.
    pub can_edit: bool,
    /// The file may be saved. Always so for personal books; an admin can turn it off for a catalog
    /// book, which can then only be read here.
    pub downloads_allowed: bool,
    pub in_library: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// How far you have read it.
    pub progress_percent: Option<f64>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_read_at: Option<OffsetDateTime>,
}

const MAX_ISBN: usize = 32;
const MAX_PUBLISHER: usize = 200;
const MAX_EDITION: usize = 100;

/// Everything that can be said about a book. What is left out or empty is cleared.
#[derive(Deserialize, ToSchema)]
pub struct NewDetails {
    pub title: String,
    pub author: Option<String>,
    pub description: Option<String>,
    pub language: Option<String>,
    pub isbn: Option<String>,
    pub publisher: Option<String>,
    pub published_year: Option<i32>,
    pub edition: Option<String>,
    pub document_type: Option<DocumentType>,
}

impl NewDetails {
    /// Tidied and cut to length. A catalog book needs an author as well as a title.
    pub fn checked(self, for_catalog: bool) -> Result<NewDetails, ApiError> {
        let optional = |value: Option<String>, max, lines| {
            value.and_then(|value| extract::clean(&value, max, lines))
        };
        let title = extract::clean(&self.title, MAX_TITLE, false)
            .ok_or_else(|| ApiError::invalid("title_required"))?;
        let author = optional(self.author, MAX_AUTHOR, false);
        if for_catalog && author.is_none() {
            return Err(ApiError::invalid("author_required"));
        }
        if self
            .published_year
            .is_some_and(|year| !(0..=2999).contains(&year))
        {
            return Err(ApiError::invalid("invalid_year"));
        }
        Ok(NewDetails {
            title,
            author,
            description: optional(self.description, MAX_DESCRIPTION, true),
            language: optional(self.language, MAX_LANGUAGE, false),
            isbn: optional(self.isbn, MAX_ISBN, false),
            publisher: optional(self.publisher, MAX_PUBLISHER, false),
            published_year: self.published_year,
            edition: optional(self.edition, MAX_EDITION, false),
            document_type: self.document_type,
        })
    }
}

pub fn is_admin(user: &CurrentUser) -> bool {
    user.role != Role::Member
}

/// These books as this person sees them, in the order given. Ones they may not open are left out.
pub async fn books(
    db: &PgPool,
    user: &CurrentUser,
    ids: &[Uuid],
) -> Result<Vec<Book>, sqlx::Error> {
    let admin = is_admin(user);
    let rows = sqlx::query!(
        r#"SELECT b.id, b.title, b.author, b.description, b.language, b.isbn, b.publisher,
                  b.published_year, b.edition, b.document_type, b.created_at, b.catalog_status,
                  b.downloads_allowed, f.format, f.size_bytes, f.has_cover, f.has_text_layer,
                  b.owner_id IS NULL AS "is_catalog!",
                  coalesce(b.owner_id = $1, false) AS "is_owner!",
                  l.user_id IS NOT NULL AS "in_library!",
                  p.percent AS "progress_percent?",
                  p.updated_at AS "last_read_at?"
           FROM unnest($2::uuid[]) WITH ORDINALITY AS wanted(id, position)
           JOIN books b ON b.id = wanted.id
           JOIN files f ON f.sha256 = b.file_sha256
           LEFT JOIN library_items l ON l.book_id = b.id AND l.user_id = $1
           LEFT JOIN reading_progress p ON p.book_id = b.id AND p.user_id = $1
           WHERE can_read(b, $1, $3)
           ORDER BY wanted.position"#,
        user.id,
        ids,
        admin,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Book {
            id: row.id,
            title: row.title,
            author: row.author,
            description: row.description,
            language: row.language,
            isbn: row.isbn,
            publisher: row.publisher,
            published_year: row.published_year,
            edition: row.edition,
            document_type: row
                .document_type
                .as_deref()
                .and_then(DocumentType::from_stored),
            format: Format::from_stored(&row.format),
            size_bytes: row.size_bytes,
            has_cover: row.has_cover,
            has_text_layer: row.has_text_layer,
            is_catalog: row.is_catalog,
            catalog_status: row
                .catalog_status
                .as_deref()
                .map(CatalogStatus::from_stored),
            is_owner: row.is_owner,
            can_edit: row.is_owner || (row.is_catalog && admin),
            downloads_allowed: row.downloads_allowed,
            in_library: row.in_library,
            created_at: row.created_at,
            progress_percent: row.progress_percent,
            last_read_at: row.last_read_at,
        })
        .collect())
}

/// The book, or "not found": a book someone may not open looks like one that doesn't exist.
pub async fn book(db: &PgPool, user: &CurrentUser, id: Uuid) -> Result<Book, ApiError> {
    books(db, user, &[id])
        .await?
        .pop()
        .ok_or_else(ApiError::not_found)
}

pub struct BookFile {
    pub sha256: Vec<u8>,
    pub format: Format,
    pub title: String,
    pub has_cover: bool,
    pub downloads_allowed: bool,
}

/// What is needed to hand out a book's file or cover, or "not found".
pub async fn file_of(db: &PgPool, user: &CurrentUser, id: Uuid) -> Result<BookFile, ApiError> {
    let row = sqlx::query!(
        "SELECT b.title, f.sha256, f.format, f.has_cover, b.downloads_allowed
         FROM books b JOIN files f ON f.sha256 = b.file_sha256
         WHERE b.id = $1 AND can_read(b, $2, $3)",
        id,
        user.id,
        is_admin(user),
    )
    .fetch_optional(db)
    .await?
    .ok_or_else(ApiError::not_found)?;
    Ok(BookFile {
        sha256: row.sha256,
        format: Format::from_stored(&row.format),
        title: row.title,
        has_cover: row.has_cover,
        downloads_allowed: row.downloads_allowed,
    })
}

/// "Not found" unless this person may open the book.
pub async fn must_read(db: &PgPool, user: &CurrentUser, id: Uuid) -> Result<(), ApiError> {
    file_of(db, user, id).await.map(drop)
}

/// Starting to read a published catalog book puts it in the reader's library, so a later removal
/// doesn't cut them off. Not if they have their own copy of the file: they can't be cut off,
/// and would see the book twice.
pub async fn keep_while_reading(db: &PgPool, user: Uuid, book: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO library_items (user_id, book_id, book_scope)
         SELECT $1, b.id, b.scope_id FROM books b
         WHERE b.id = $2 AND b.catalog_status = 'published' AND NOT EXISTS (
             SELECT 1 FROM books mine WHERE mine.owner_id = $1 AND mine.file_sha256 = b.file_sha256
         )
         FOR SHARE OF b
         ON CONFLICT DO NOTHING",
        user,
        book,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Bytes a member's personal books take up. Catalog books count against nobody.
pub async fn used_bytes(db: &mut PgConnection, user: Uuid) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT coalesce(sum(f.size_bytes), 0)::bigint AS "used!"
           FROM books b JOIN files f ON f.sha256 = b.file_sha256
           WHERE b.owner_id = $1"#,
        user,
    )
    .fetch_one(db)
    .await
}

/// Held, until the transaction ends, by whoever adds or removes the file with this content.
///
/// Take it after any row lock on `users`, never before, so two of these can't wait on each other.
pub async fn lock_file(db: &mut PgConnection, sha256: &[u8]) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended(encode($1, 'hex'), 0))")
        .bind(sha256)
        .execute(db)
        .await?;
    Ok(())
}

/// Removes a file, on disk too, if no book uses it any more.
pub async fn release_file(db: &PgPool, storage: &Storage, sha256: &[u8]) -> Result<(), ApiError> {
    let mut transaction = db.begin().await?;
    lock_file(&mut transaction, sha256).await?;
    sqlx::query!(
        "DELETE FROM files WHERE sha256 = $1
         AND NOT EXISTS (SELECT 1 FROM books WHERE file_sha256 = $1)",
        sha256,
    )
    .execute(&mut *transaction)
    .await?;
    let kept = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM files WHERE sha256 = $1) AS "kept!""#,
        sha256,
    )
    .fetch_one(&mut *transaction)
    .await?;
    // While still holding the lock, so an upload of the same content can't arrive in between.
    if !kept {
        storage.remove(sha256)?;
    }
    transaction.commit().await?;
    Ok(())
}
