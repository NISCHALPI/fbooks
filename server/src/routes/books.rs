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

use super::sharing::{self, CatalogInfo, Sharing};
use crate::{
    app::App,
    catalog,
    error::{ApiError, ErrorBody},
    library::{
        self, Book, DocumentType, FINISHED_PERCENT, NewDetails, TypeCount,
        ingest::{self, Slot},
    },
    rate_limit::Limit,
    session::CurrentUser,
    storage::Room,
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
        (status = INSUFFICIENT_STORAGE, body = ErrorBody),
    ),
)]
pub async fn upload(
    State(app): State<App>,
    user: CurrentUser,
    Query(query): Query<UploadName>,
    headers: HeaderMap,
    mut body: Body,
) -> Result<(StatusCode, Json<Book>), ApiError> {
    let max_bytes = app.settings.max_upload_file_mb.saturating_mul(1024 * 1024);
    let (slot, room) = match admit(&app, user.id, &headers, max_bytes).await {
        Ok(admitted) => admitted,
        // Answering while the file is still on its way would cut off the proxy in the middle of
        // sending it, and the sender would get "bad gateway" instead of the reason.
        Err(refusal) => {
            ingest::discard(&mut body, max_bytes).await;
            return Err(refusal);
        }
    };

    let arrived = ingest::receive(&app, body, max_bytes, room).await?;
    // On its own task: once the file is here, a dropped connection must not stop this half way.
    // The member's upload slot goes with it, and is only given back once the work is done.
    let name = query.filename.unwrap_or_default();
    let work = ingest::add(app.clone(), user.id, arrived, name);
    let id = tokio::spawn(async move {
        let _slot = slot;
        work.await
    })
    .await
    .map_err(|_| ApiError::internal())??;
    // Not there a moment after being added: the account was deleted meanwhile.
    let book = library::books(&app.db, &user, &[id])
        .await?
        .pop()
        .ok_or_else(ApiError::not_signed_in)?;
    Ok((StatusCode::CREATED, Json(book)))
}

/// What can be said about an upload before any of it is read: whether this member may send one
/// now, and whether what it says it is would fit, under their limit and on the disk. What arrives
/// is counted whatever it says.
async fn admit(
    app: &App,
    user: Uuid,
    headers: &HeaderMap,
    max_bytes: u64,
) -> Result<(Slot, Room), ApiError> {
    app.limiter
        .check(&app.settings, Limit::Uploads, &user.to_string())?;
    let slot = app.uploading.take(user)?;
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    if let Some(declared) = declared {
        if declared > max_bytes {
            return Err(ingest::too_large(max_bytes));
        }
        let storage = storage_of(app, user).await?;
        let after = i64::try_from(declared)
            .unwrap_or(i64::MAX)
            .saturating_add(storage.used_bytes);
        if after > storage.limit_bytes {
            return Err(ingest::over_limit(storage.limit_bytes));
        }
    }
    let room = app.storage.room_for(declared.unwrap_or(max_bytes))?;
    Ok((slot, room))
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
    .fetch_optional(&mut *connection)
    .await?
    // Deleted since the request was let in.
    .ok_or_else(ApiError::not_signed_in)?;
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
    /// Only documents of this type.
    #[param(inline)]
    document_type: Option<DocumentType>,
    /// Only books nobody has given a type.
    untyped: Option<bool>,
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
    let page = async |limit: i64, offset: i64| {
        sqlx::query!(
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
             AND ($11::text IS NULL OR b.document_type = $11)
             AND (NOT $12 OR b.document_type IS NULL)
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
            query.document_type.map(DocumentType::as_str),
            query.untyped.unwrap_or(false),
        )
        .fetch_all(&app.db)
        .await
    };
    let rows = page(limit, offset).await?;
    let mut total = rows.first().map_or(0, |row| row.total);
    if rows.is_empty() && offset > 0 {
        // Past the end, where no row carries the count.
        total = page(1, 0).await?.first().map_or(0, |row| row.total);
    }
    let ids: Vec<Uuid> = rows.into_iter().map(|row| row.id).collect();
    let items = library::books(&app.db, &user, &ids).await?;
    Ok(Json(LibraryPage { items, total }))
}

/// How many books of each type are in your library.
#[utoipa::path(
    get,
    operation_id = "library_types",
    path = "/api/books/types",
    tag = "books",
    responses((status = OK, body = Vec<TypeCount>)),
)]
pub async fn types(
    State(app): State<App>,
    user: CurrentUser,
) -> Result<Json<Vec<TypeCount>>, ApiError> {
    let rows = sqlx::query!(
        r#"SELECT b.document_type, count(*) AS "count!"
           FROM library_items l JOIN books b ON b.id = l.book_id
           WHERE l.user_id = $1 AND can_read(b, $1, $2)
           GROUP BY b.document_type"#,
        user.id,
        library::is_admin(&user),
    )
    .fetch_all(&app.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| TypeCount {
                document_type: row
                    .document_type
                    .as_deref()
                    .and_then(DocumentType::from_stored),
                count: row.count,
            })
            .collect(),
    ))
}

// One book ---------------------------------------------------------------------------------------

#[derive(Serialize, ToSchema)]
pub struct BookDetails {
    book: Book,
    /// Your own tags on it.
    personal_tags: Vec<Uuid>,
    /// Only for a catalog book.
    catalog: Option<CatalogInfo>,
    /// Only for your own book: what has become of submitting it.
    sharing: Option<Sharing>,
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
    let catalog = if book.is_catalog {
        Some(sharing::catalog_info(app, user, id).await?)
    } else {
        None
    };
    let sharing = if book.is_owner {
        Some(sharing::of_personal(app, user, id).await?)
    } else {
        None
    };
    Ok(BookDetails {
        book,
        personal_tags,
        catalog,
        sharing,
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

/// Personal books are edited by their owner, catalog books by admins.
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
    let new = new.checked(book.is_catalog)?;

    let mut transaction = app.db.begin().await?;
    let done = sqlx::query!(
        "UPDATE books SET title = $4, author = $5, description = $6, language = $7, isbn = $8,
                publisher = $9, published_year = $10, edition = $11, document_type = $12,
                updated_at = now()
         WHERE id = $1 AND (owner_id = $2 OR (owner_id IS NULL AND $3))",
        id,
        user.id,
        library::is_admin(&user),
        new.title,
        new.author,
        new.description,
        new.language,
        new.isbn,
        new.publisher,
        new.published_year,
        new.edition,
        new.document_type.map(DocumentType::as_str),
    )
    .execute(&mut *transaction)
    .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    // Changes to the catalog are traceable.
    if book.is_catalog {
        catalog::edited(&mut transaction, &user, id).await?;
    }
    transaction.commit().await?;
    Ok(Json(details_of(&app, &user, id).await?))
}

#[derive(Deserialize, ToSchema)]
pub struct NewType {
    /// Null clears it.
    document_type: Option<DocumentType>,
}

/// Changes only what type of document it is, so that sorting books out can't undo another change to
/// their details. Allowed to whoever may edit the book.
#[utoipa::path(
    put,
    operation_id = "set_book_type",
    path = "/api/books/{id}/type",
    tag = "books",
    params(("id" = Uuid, Path)),
    request_body = NewType,
    responses(
        (status = NO_CONTENT),
        (status = FORBIDDEN, body = ErrorBody),
        (status = NOT_FOUND, body = ErrorBody),
    ),
)]
pub async fn set_type(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(new): Json<NewType>,
) -> Result<StatusCode, ApiError> {
    let book = library::book(&app.db, &user, id).await?;
    if !book.can_edit {
        return Err(ApiError::forbidden());
    }
    let mut transaction = app.db.begin().await?;
    let done = sqlx::query!(
        "UPDATE books SET document_type = $4, updated_at = now()
         WHERE id = $1 AND (owner_id = $2 OR (owner_id IS NULL AND $3))",
        id,
        user.id,
        library::is_admin(&user),
        new.document_type.map(DocumentType::as_str),
    )
    .execute(&mut *transaction)
    .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    if book.is_catalog && book.document_type != new.document_type {
        catalog::edited(&mut transaction, &user, id).await?;
    }
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes your own personal book. Notes, progress and reading time stay.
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
    /// Save the file instead of showing it.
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

/// Opened in a tab, or followed as a link, rather than fetched by the reader. Browsers say which in
/// `Sec-Fetch-Mode`. A book with downloads off is only handed to the reader: this keeps honest
/// people from saving it, but anyone who can read a book can in the end keep its bytes.
fn opened_as_page(request: &Request) -> bool {
    request
        .headers()
        .get("sec-fetch-mode")
        .is_some_and(|mode| mode == "navigate")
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
        (status = FORBIDDEN, body = ErrorBody),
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
    if !found.downloads_allowed && (query.download.unwrap_or(false) || opened_as_page(&request)) {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "downloads_off"));
    }
    let path = app.storage.book(&found.sha256, found.format);
    let missing = || {
        tracing::error!("the file of book {id} is missing from storage");
        ApiError::not_found()
    };
    let mut response = match ServeFile::new(path).try_call(request).await {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err(missing()),
        answer => answer?,
    };
    if response.status() == StatusCode::NOT_FOUND {
        return Err(missing());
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
        // The answer depends on whether it was opened as a page (see `opened_as_page`), so the
        // browser must not hand a tab the copy it kept for the reader.
        headers.insert(header::VARY, HeaderValue::from_static("Sec-Fetch-Mode"));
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
    let picture = match tokio::fs::read(app.storage.cover(&found.sha256)).await {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            tracing::error!("the cover of book {id} is missing from storage");
            return Err(ApiError::not_found());
        }
        read => read?,
    };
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
