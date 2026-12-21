//! Your library: uploading, listing, a book's details, its file and cover.

use axum::{
    Json,
    body::Body,
    extract::{Path, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use axum_extra::extract::Query;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use tower_http::services::ServeFile;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    app::App,
    error::{ApiError, ErrorBody},
    extract::{self, MAX_AUTHOR, MAX_DESCRIPTION, MAX_LANGUAGE, MAX_TITLE},
    library::{self, Book, FINISHED_PERCENT, ingest},
    rate_limit::Limit,
    session::CurrentUser,
};

// Upload -----------------------------------------------------------------------------------------

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct UploadName {
    /// The file's name, for a title when the file has none.
    filename: Option<String>,
}

/// The body is the file itself (not a form), so the size limit applies while it arrives.
#[utoipa::path(
    post,
    operation_id = "upload_book",
    path = "/api/books",
    tag = "books",
    params(UploadName),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses(
        (status = CREATED, body = Book),
        (status = BAD_REQUEST, body = ErrorBody),
        (status = CONFLICT, body = ErrorBody),
        (status = PAYLOAD_TOO_LARGE, body = ErrorBody),
        (status = UNSUPPORTED_MEDIA_TYPE, body = ErrorBody),
    ),
)]
pub async fn upload(
    State(app): State<App>,
    user: CurrentUser,
    Query(query): Query<UploadName>,
    headers: HeaderMap,
    body: Body,
) -> Result<(StatusCode, Json<Book>), ApiError> {
    app.limiter
        .check(&app.settings, Limit::Uploads, &user.id.to_string())?;
    let _slot = app.uploading.take(user.id)?;

    // Refuse early what says it is too big. What arrives is counted whatever it says.
    let max_bytes = app.settings.max_upload_file_mb.saturating_mul(1024 * 1024);
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    if let Some(declared) = declared {
        if declared > max_bytes {
            return Err(ingest::too_large(max_bytes));
        }
        let storage = storage_of(&app, user.id).await?;
        let after = i64::try_from(declared)
            .unwrap_or(i64::MAX)
            .saturating_add(storage.used_bytes);
        if after > storage.limit_bytes {
            return Err(ingest::over_limit(storage.limit_bytes));
        }
    }

    let arrived = ingest::receive(&app, body, max_bytes).await?;
    // On its own task: once the file is here, a dropped connection must not stop this half way.
    let name = query.filename.unwrap_or_default();
    let id = tokio::spawn(ingest::add(app.clone(), user.id, arrived, name))
        .await
        .map_err(|_| ApiError::internal())??;
    let book = library::book(&app.db, &user, id).await?;
    Ok((StatusCode::CREATED, Json(book)))
}

#[derive(Serialize, ToSchema)]
pub struct MyStorage {
    used_bytes: i64,
    limit_bytes: i64,
    /// The largest single file.
    max_file_bytes: u64,
}

async fn storage_of(app: &App, user: Uuid) -> Result<MyStorage, ApiError> {
    let mut connection = app.db.acquire().await?;
    let limit_bytes = sqlx::query_scalar!(
        r#"SELECT coalesce(u.upload_limit_bytes, s.default_upload_limit_bytes) AS "limit!"
           FROM users u, app_settings s WHERE u.id = $1"#,
        user,
    )
    .fetch_one(&mut *connection)
    .await?;
    Ok(MyStorage {
        used_bytes: library::used_bytes(&mut connection, user).await?,
        limit_bytes,
        max_file_bytes: app.settings.max_upload_file_mb.saturating_mul(1024 * 1024),
    })
}

/// How much of your upload limit you have used.
#[utoipa::path(get, path = "/api/storage", tag = "books", responses((status = OK, body = MyStorage)))]
pub async fn my_storage(
    State(app): State<App>,
    user: CurrentUser,
) -> Result<Json<MyStorage>, ApiError> {
    Ok(Json(storage_of(&app, user.id).await?))
}

// Library ----------------------------------------------------------------------------------------

const MAX_PAGE: i64 = 100;
const MAX_TAG_FILTERS: usize = 10;
const MAX_SEARCH_CHARS: usize = 200;

#[derive(Deserialize, ToSchema, Clone, Copy, Default)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    /// Newest first.
    #[default]
    Added,
    /// Last read first.
    Recent,
    Title,
    Author,
    /// Most read first.
    Progress,
}

impl Sort {
    fn name(self) -> &'static str {
        match self {
            Sort::Added => "added",
            Sort::Recent => "recent",
            Sort::Title => "title",
            Sort::Author => "author",
            Sort::Progress => "progress",
        }
    }
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LibraryQuery {
    /// From 1 to 100.
    limit: Option<i64>,
    offset: Option<i64>,
    /// Your own tags. A book must match each, itself or through a tag below it.
    #[serde(default)]
    tag: Vec<Uuid>,
    q: Option<String>,
    #[param(inline)]
    sort: Option<Sort>,
    /// Only books that are started and not finished.
    reading: Option<bool>,
}

#[derive(Serialize, ToSchema)]
pub struct LibraryPage {
    items: Vec<Book>,
    total: i64,
}

fn contains_pattern(text: &str) -> String {
    let escaped = text
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

#[utoipa::path(
    get,
    operation_id = "list_books",
    path = "/api/books",
    tag = "books",
    params(LibraryQuery),
    responses((status = OK, body = LibraryPage), (status = UNPROCESSABLE_ENTITY, body = ErrorBody)),
)]
pub async fn list(
    State(app): State<App>,
    user: CurrentUser,
    Query(query): Query<LibraryQuery>,
) -> Result<Json<LibraryPage>, ApiError> {
    let limit = query.limit.unwrap_or(50);
    let offset = query.offset.unwrap_or(0);
    let q = query.q.unwrap_or_default();
    let q = q.trim();
    if !(1..=MAX_PAGE).contains(&limit)
        || offset < 0
        || query.tag.len() > MAX_TAG_FILTERS
        || q.chars().count() > MAX_SEARCH_CHARS
    {
        return Err(ApiError::invalid("invalid_request"));
    }
    // The word search matches whole words; the patterns find a title while it is being typed.
    let rows = sqlx::query!(
        r#"SELECT b.id, count(*) OVER () AS "total!"
           FROM library_items l
           JOIN books b ON b.id = l.book_id
           LEFT JOIN reading_progress p ON p.book_id = b.id AND p.user_id = l.user_id
           WHERE l.user_id = $1 AND can_read(b, $1, $2)
             AND ($3 = '' OR b.search @@ websearch_to_tsquery('simple', $3)
                  OR b.title ILIKE $4 OR b.author ILIKE $4)
             AND (NOT $5 OR (p.percent > 0 AND p.percent < $6))
             AND NOT EXISTS (
                 SELECT 1 FROM unnest($7::uuid[]) AS wanted(id) WHERE NOT EXISTS (
                     WITH RECURSIVE below AS (
                         SELECT t.id FROM tags t WHERE t.id = wanted.id AND t.owner_id = $1
                         UNION ALL
                         SELECT t.id FROM tags t JOIN below ON t.parent_id = below.id
                     )
                     SELECT 1 FROM library_item_tags lt JOIN below ON below.id = lt.tag_id
                     WHERE lt.user_id = $1 AND lt.book_id = b.id
                 )
             )
           ORDER BY
             CASE WHEN $8 = 'title' THEN lower(b.title) END,
             CASE WHEN $8 = 'author' THEN lower(b.author) END NULLS LAST,
             CASE WHEN $8 = 'author' THEN lower(b.title) END,
             CASE WHEN $8 = 'recent' THEN p.updated_at END DESC NULLS LAST,
             CASE WHEN $8 = 'progress' THEN p.percent END DESC NULLS LAST,
             l.added_at DESC, b.id
           LIMIT $9 OFFSET $10"#,
        user.id,
        library::is_admin(&user),
        q,
        contains_pattern(q),
        query.reading.unwrap_or(false),
        FINISHED_PERCENT,
        &query.tag,
        query.sort.unwrap_or_default().name(),
        limit,
        offset,
    )
    .fetch_all(&app.db)
    .await?;
    let total = rows.first().map_or(0, |row| row.total);
    let ids: Vec<Uuid> = rows.into_iter().map(|row| row.id).collect();
    let items = library::books(&app.db, &user, &ids).await?;
    Ok(Json(LibraryPage { items, total }))
}

// One book ---------------------------------------------------------------------------------------

#[derive(Serialize, ToSchema)]
pub struct BookDetails {
    book: Book,
    /// Your own tags on it.
    personal_tags: Vec<Uuid>,
}

async fn details_of(app: &App, user: &CurrentUser, id: Uuid) -> Result<BookDetails, ApiError> {
    let book = library::book(&app.db, user, id).await?;
    let personal_tags = sqlx::query_scalar!(
        "SELECT tag_id FROM library_item_tags WHERE user_id = $1 AND book_id = $2",
        user.id,
        id,
    )
    .fetch_all(&app.db)
    .await?;
    Ok(BookDetails {
        book,
        personal_tags,
    })
}

#[utoipa::path(
    get,
    operation_id = "book_details",
    path = "/api/books/{id}",
    tag = "books",
    params(("id" = Uuid, Path)),
    responses((status = OK, body = BookDetails), (status = NOT_FOUND, body = ErrorBody)),
)]
pub async fn details(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<BookDetails>, ApiError> {
    Ok(Json(details_of(&app, &user, id).await?))
}

/// Everything that can be changed about a book. What is left out or empty is cleared.
#[derive(Deserialize, ToSchema)]
pub struct NewDetails {
    title: String,
    author: Option<String>,
    description: Option<String>,
    language: Option<String>,
    isbn: Option<String>,
    publisher: Option<String>,
    published_year: Option<i32>,
    edition: Option<String>,
}

const MAX_ISBN: usize = 32;
const MAX_PUBLISHER: usize = 200;
const MAX_EDITION: usize = 100;

/// Personal books are edited by their owner, catalog books by admins (#1).
#[utoipa::path(
    put,
    operation_id = "edit_book",
    path = "/api/books/{id}",
    tag = "books",
    params(("id" = Uuid, Path)),
    request_body = NewDetails,
    responses(
        (status = OK, body = BookDetails),
        (status = FORBIDDEN, body = ErrorBody),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody),
    ),
)]
pub async fn edit(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(new): Json<NewDetails>,
) -> Result<Json<BookDetails>, ApiError> {
    let book = library::book(&app.db, &user, id).await?;
    if !book.can_edit {
        return Err(ApiError::forbidden());
    }
    let optional = |value: Option<String>, max, lines| {
        value.and_then(|value| extract::clean(&value, max, lines))
    };
    let title = extract::clean(&new.title, MAX_TITLE, false)
        .ok_or_else(|| ApiError::invalid("title_required"))?;
    let author = optional(new.author, MAX_AUTHOR, false);
    if book.is_catalog && author.is_none() {
        return Err(ApiError::invalid("author_required"));
    }
    if new
        .published_year
        .is_some_and(|year| !(0..=2999).contains(&year))
    {
        return Err(ApiError::invalid("invalid_year"));
    }

    let mut transaction = app.db.begin().await?;
    let done = sqlx::query!(
        "UPDATE books SET title = $4, author = $5, description = $6, language = $7, isbn = $8,
                publisher = $9, published_year = $10, edition = $11, updated_at = now()
         WHERE id = $1 AND (owner_id = $2 OR (owner_id IS NULL AND $3))",
        id,
        user.id,
        library::is_admin(&user),
        title,
        author,
        optional(new.description, MAX_DESCRIPTION, true),
        optional(new.language, MAX_LANGUAGE, false),
        optional(new.isbn, MAX_ISBN, false),
        optional(new.publisher, MAX_PUBLISHER, false),
        new.published_year,
        optional(new.edition, MAX_EDITION, false),
    )
    .execute(&mut *transaction)
    .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    // Changes to the catalog are traceable (#11).
    if book.is_catalog {
        sqlx::query!(
            "INSERT INTO history (event, actor_id, actor_name, book_id, book_title)
             VALUES ('details_edited', $1, $2, $3, $4)",
            user.id,
            user.name,
            id,
            title,
        )
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await?;
    Ok(Json(details_of(&app, &user, id).await?))
}

/// Deletes your own personal book. Notes, progress and reading time stay (Q10, Q11).
#[utoipa::path(
    delete,
    operation_id = "delete_book",
    path = "/api/books/{id}",
    tag = "books",
    params(("id" = Uuid, Path)),
    responses((status = NO_CONTENT), (status = FORBIDDEN, body = ErrorBody)),
)]
pub async fn delete(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let deleted = sqlx::query_scalar!(
        "DELETE FROM books WHERE id = $1 AND owner_id = $2 RETURNING file_sha256",
        id,
        user.id,
    )
    .fetch_optional(&app.db)
    .await?;
    let Some(sha256) = deleted else {
        // A catalog book one can see is refused; anything else doesn't exist.
        library::must_read(&app.db, &user, id).await?;
        return Err(ApiError::forbidden());
    };
    // The book is gone. A file that can't be removed now is only wasted space.
    if let Err(error) = library::release_file(&app.db, &app.storage, &sha256).await {
        tracing::warn!("could not remove the file of a deleted book: {error:?}");
    }
    Ok(StatusCode::NO_CONTENT)
}

// File and cover ---------------------------------------------------------------------------------

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct FileQuery {
    /// Save the file instead of showing it (#10).
    download: Option<bool>,
}

/// What a title is called as a file: the plain form and the full one.
fn disposition(download: bool, title: &str, extension: &str) -> String {
    let kept: String = title
        .chars()
        .filter(|&c| c.is_alphanumeric() || " .,()-_".contains(c))
        .take(80)
        .collect();
    let stem = match kept.trim() {
        "" => "book",
        stem => stem,
    };
    let ascii: String = stem
        .chars()
        .map(|c| if c.is_ascii() { c } else { '_' })
        .collect();
    let full = format!("{stem}.{extension}");
    format!(
        "{}; filename=\"{ascii}.{extension}\"; filename*=UTF-8''{}",
        if download { "attachment" } else { "inline" },
        utf8_percent_encode(&full, NON_ALPHANUMERIC),
    )
}

/// The original file, with support for asking for part of it.
#[utoipa::path(
    get,
    operation_id = "book_file",
    path = "/api/books/{id}/file",
    tag = "books",
    params(("id" = Uuid, Path), FileQuery),
    responses(
        (status = OK, content_type = "application/octet-stream", body = Vec<u8>),
        (status = PARTIAL_CONTENT, content_type = "application/octet-stream", body = Vec<u8>),
        (status = NOT_FOUND, body = ErrorBody),
    ),
)]
pub async fn file(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Query(query): Query<FileQuery>,
    request: Request,
) -> Result<Response, ApiError> {
    let found = library::file_of(&app.db, &user, id).await?;
    let path = app.storage.book(&found.sha256, found.format);
    let mut response = ServeFile::new(path).try_call(request).await?;
    if response.status() == StatusCode::NOT_FOUND {
        tracing::error!("the file of book {id} is missing from storage");
        return Err(ApiError::not_found());
    }
    if response.status().is_success() {
        let name = disposition(
            query.download.unwrap_or(false),
            &found.title,
            found.format.as_str(),
        );
        let headers = response.headers_mut();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static(found.format.media_type()),
        );
        headers.insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_str(&name).map_err(|_| ApiError::internal())?,
        );
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, max-age=3600"),
        );
        headers.insert(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        );
        // A book is someone else's content: opened on its own, it may run nothing.
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; sandbox"),
        );
    }
    Ok(response.map(Body::new))
}

#[utoipa::path(
    get,
    operation_id = "book_cover",
    path = "/api/books/{id}/cover",
    tag = "books",
    params(("id" = Uuid, Path)),
    responses(
        (status = OK, content_type = "image/webp", body = Vec<u8>),
        (status = NOT_FOUND, body = ErrorBody),
    ),
)]
pub async fn cover(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    let found = library::file_of(&app.db, &user, id).await?;
    if !found.has_cover {
        return Err(ApiError::not_found());
    }
    let picture = tokio::fs::read(app.storage.cover(&found.sha256)).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/webp"),
            (header::CACHE_CONTROL, "private, max-age=86400"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        picture,
    )
        .into_response())
}
