//! The shared catalog as members use it: browsing, libraries, submitting and reporting.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use axum_extra::extract::Query;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    app::App,
    catalog::{self, NewTagName, Submission, shelves},
    error::{ApiError, ErrorBody},
    extract::{self, Format},
    library::{self, Book, CatalogStatus, DocumentType, NewDetails, TypeCount},
    lookup::{self, Found, Wanted},
    rate_limit::Limit,
    session::CurrentUser,
    tags,
};

const MAX_PAGE: i64 = 100;
const MAX_TAG_FILTERS: usize = 10;
const MAX_SEARCH_CHARS: usize = 200;
const MAX_TAG_NAME: usize = 100;

// Browsing ---------------------------------------------------------------------------------------

#[derive(Deserialize, ToSchema, Clone, Copy, Default)]
#[serde(rename_all = "lowercase")]
pub enum CatalogSort {
    #[default]
    Newest,
    Title,
    Author,
    /// In the most libraries first.
    Popular,
}

impl CatalogSort {
    fn name(self) -> &'static str {
        match self {
            CatalogSort::Newest => "newest",
            CatalogSort::Title => "title",
            CatalogSort::Author => "author",
            CatalogSort::Popular => "popular",
        }
    }
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CatalogQuery {
    /// Matches titles, authors, descriptions, ISBNs and tag names.
    q: Option<String>,
    /// Catalog tags. A book must match each, itself or through a tag below it.
    #[serde(default)]
    tag: Vec<Uuid>,
    #[param(inline)]
    sort: Option<CatalogSort>,
    #[param(inline)]
    format: Option<Format>,
    /// Only documents of this type.
    #[param(inline)]
    document_type: Option<DocumentType>,
    /// Only books nobody has given a type.
    untyped: Option<bool>,
    /// From 1 to 100.
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub struct CatalogItem {
    book: Book,
    /// How many libraries it is in.
    readers: i64,
}

#[derive(Serialize, ToSchema)]
pub struct CatalogPage {
    items: Vec<CatalogItem>,
    total: i64,
}

struct Filter<'a> {
    q: &'a str,
    tags: &'a [Uuid],
    format: Option<&'a str>,
    document_type: Option<&'a str>,
    untyped: bool,
    sort: &'a str,
}

/// Published books that match, a page at a time, and how many match in all.
async fn search(
    app: &App,
    user: &CurrentUser,
    filter: Filter<'_>,
    limit: i64,
    offset: i64,
) -> Result<CatalogPage, ApiError> {
    let pattern = format!(
        "%{}%",
        filter
            .q
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    );
    // The word search matches whole words; the patterns find a title while it is being typed.
    let rows = sqlx::query!(
        r#"SELECT b.id, count(*) OVER () AS "total!",
                  (SELECT count(*) FROM library_items i WHERE i.book_id = b.id) AS "readers!"
           FROM books b JOIN files f ON f.sha256 = b.file_sha256
           WHERE b.catalog_status = 'published'
             AND ($1 = '' OR b.search @@ websearch_to_tsquery('simple', $1)
                  OR b.title ILIKE $2 OR b.author ILIKE $2
                  OR EXISTS (
                      SELECT 1 FROM book_tags bt JOIN tags t ON t.id = bt.tag_id
                      WHERE bt.book_id = b.id AND (t.name ILIKE $2 OR EXISTS (
                          SELECT 1 FROM tag_aliases a WHERE a.tag_id = t.id AND a.alias ILIKE $2
                      ))
                  ))
             AND ($3::text IS NULL OR f.format = $3)
             AND NOT EXISTS (
                 SELECT 1 FROM unnest($4::uuid[]) AS wanted(id) WHERE NOT EXISTS (
                     WITH RECURSIVE below AS (
                         SELECT t.id FROM tags t WHERE t.id = wanted.id AND t.owner_id IS NULL
                         UNION ALL
                         SELECT t.id FROM tags t JOIN below ON t.parent_id = below.id
                     )
                     SELECT 1 FROM book_tags bt JOIN below ON below.id = bt.tag_id
                     WHERE bt.book_id = b.id
                 )
             )
             AND ($8::text IS NULL OR b.document_type = $8)
             AND (NOT $9 OR b.document_type IS NULL)
           ORDER BY
             CASE WHEN $5 = 'title' THEN lower(b.title) END,
             CASE WHEN $5 = 'author' THEN lower(b.author) END NULLS LAST,
             CASE WHEN $5 = 'author' THEN lower(b.title) END,
             CASE WHEN $5 = 'popular'
                  THEN (SELECT count(*) FROM library_items i WHERE i.book_id = b.id) END DESC,
             b.published_at DESC, b.id
           LIMIT $6 OFFSET $7"#,
        filter.q,
        pattern,
        filter.format,
        filter.tags,
        filter.sort,
        limit,
        offset,
        filter.document_type,
        filter.untyped,
    )
    .fetch_all(&app.db)
    .await?;
    let total = rows.first().map_or(0, |row| row.total);
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    let items = library::books(&app.db, user, &ids)
        .await?
        .into_iter()
        .map(|book| CatalogItem {
            readers: rows
                .iter()
                .find(|row| row.id == book.id)
                .map_or(0, |row| row.readers),
            book,
        })
        .collect();
    Ok(CatalogPage { items, total })
}

#[utoipa::path(
    get,
    operation_id = "browse_catalog",
    path = "/api/catalog",
    tag = "catalog",
    params(CatalogQuery),
    responses((status = OK, body = CatalogPage), (status = UNPROCESSABLE_ENTITY, body = ErrorBody)),
)]
pub async fn browse(
    State(app): State<App>,
    user: CurrentUser,
    Query(query): Query<CatalogQuery>,
) -> Result<Json<CatalogPage>, ApiError> {
    let limit = query.limit.unwrap_or(48);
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
    let filter = || Filter {
        q,
        tags: &query.tag,
        format: query.format.map(Format::as_str),
        document_type: query.document_type.map(DocumentType::as_str),
        untyped: query.untyped.unwrap_or(false),
        sort: query.sort.unwrap_or_default().name(),
    };
    let mut page = search(&app, &user, filter(), limit, offset).await?;
    if page.items.is_empty() && offset > 0 {
        // Past the end, where no row carries the count.
        page.total = search(&app, &user, filter(), 1, 0).await?.total;
    }
    Ok(Json(page))
}

/// How many books of each type are in the catalog.
#[utoipa::path(
    get,
    operation_id = "catalog_types",
    path = "/api/catalog/types",
    tag = "catalog",
    responses((status = OK, body = Vec<TypeCount>)),
)]
pub async fn types(
    State(app): State<App>,
    _user: CurrentUser,
) -> Result<Json<Vec<TypeCount>>, ApiError> {
    let rows = sqlx::query!(
        r#"SELECT document_type, count(*) AS "count!" FROM books
           WHERE catalog_status = 'published' GROUP BY document_type"#,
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

#[derive(Serialize, ToSchema)]
pub struct Shelf {
    tag_id: Uuid,
    name: String,
    total: usize,
    /// The newest of them.
    items: Vec<CatalogItem>,
}

const SHELVES: usize = 4;
const BOOKS_PER_SHELF: i64 = 12;

/// The catalog tags with the most books, each with its newest.
#[utoipa::path(
    get,
    operation_id = "catalog_shelves",
    path = "/api/catalog/shelves",
    tag = "catalog",
    responses((status = OK, body = Vec<Shelf>)),
)]
pub async fn catalog_shelves(
    State(app): State<App>,
    user: CurrentUser,
) -> Result<Json<Vec<Shelf>>, ApiError> {
    let tree = tags::load(&app.db, None).await?;
    let tagged: Vec<(Uuid, Uuid)> = sqlx::query!(
        "SELECT t.tag_id, t.book_id FROM book_tags t JOIN books b ON b.id = t.book_id
         WHERE b.catalog_status = 'published'",
    )
    .fetch_all(&app.db)
    .await?
    .into_iter()
    .map(|row| (row.tag_id, row.book_id))
    .collect();
    let mut found = Vec::new();
    for (tag_id, total) in shelves::pick(&tree, &tagged, SHELVES) {
        let filter = Filter {
            q: "",
            tags: &[tag_id],
            format: None,
            document_type: None,
            untyped: false,
            sort: "newest",
        };
        let page = search(&app, &user, filter, BOOKS_PER_SHELF, 0).await?;
        let name = tree
            .tags
            .iter()
            .find(|tag| tag.id == tag_id)
            .map(|tag| tag.name.clone())
            .unwrap_or_default();
        found.push(Shelf {
            tag_id,
            name,
            total,
            items: page.items,
        });
    }
    Ok(Json(found))
}

// Libraries --------------------------------------------------------------------------------------

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AddQuery {
    /// Add it even though you have your own copy of the file.
    anyway: Option<bool>,
}

#[utoipa::path(
    post,
    operation_id = "add_to_library",
    path = "/api/books/{id}/library",
    tag = "catalog",
    params(("id" = Uuid, Path), AddQuery),
    responses(
        (status = NO_CONTENT),
        (status = NOT_FOUND, body = ErrorBody),
        (status = CONFLICT, body = ErrorBody),
    ),
)]
pub async fn add_to_library(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Query(query): Query<AddQuery>,
) -> Result<StatusCode, ApiError> {
    catalog::add_to_library(&app.db, &user, id, query.anyway.unwrap_or(false)).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete,
    operation_id = "remove_from_library",
    path = "/api/books/{id}/library",
    tag = "catalog",
    params(("id" = Uuid, Path)),
    responses(
        (status = NO_CONTENT),
        (status = NOT_FOUND, body = ErrorBody),
        (status = CONFLICT, body = ErrorBody),
    ),
)]
pub async fn remove_from_library(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    catalog::remove_from_library(&app.db, &app.storage, &user, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// Submitting -------------------------------------------------------------------------------------

#[derive(Deserialize, ToSchema)]
pub struct SuggestedTag {
    pub name: String,
    pub parent_id: Option<Uuid>,
}

impl SuggestedTag {
    pub fn checked(self) -> Result<NewTagName, ApiError> {
        let name = extract::clean(&self.name, MAX_TAG_NAME + 1, false)
            .filter(|name| name.chars().count() <= MAX_TAG_NAME)
            .ok_or_else(|| ApiError::invalid("invalid_request"))?;
        Ok(NewTagName {
            name,
            parent_id: self.parent_id,
        })
    }
}

#[derive(Deserialize, ToSchema)]
pub struct NewSubmission {
    /// What the catalog copy will say. Title and author are required.
    details: NewDetails,
    #[serde(default)]
    tag_ids: Vec<Uuid>,
    suggested_tag: Option<SuggestedTag>,
    /// "I am allowed to share this book."
    may_share: bool,
}

#[derive(Serialize, ToSchema)]
pub struct Submitted {
    /// The catalog copy.
    id: Uuid,
}

/// Sends a copy of your book to the catalog, to wait for an admin.
#[utoipa::path(
    post,
    operation_id = "submit_book",
    path = "/api/books/{id}/submit",
    tag = "catalog",
    params(("id" = Uuid, Path)),
    request_body = NewSubmission,
    responses(
        (status = CREATED, body = Submitted),
        (status = NOT_FOUND, body = ErrorBody),
        (status = CONFLICT, body = ErrorBody),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody),
    ),
)]
pub async fn submit(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(new): Json<NewSubmission>,
) -> Result<(StatusCode, Json<Submitted>), ApiError> {
    let submission = Submission {
        details: new.details,
        tag_ids: new.tag_ids,
        suggestion: new.suggested_tag.map(SuggestedTag::checked).transpose()?,
        may_share: new.may_share,
    };
    let id = catalog::submit(&app.db, &user, id, submission).await?;
    Ok((StatusCode::CREATED, Json(Submitted { id })))
}

#[derive(Serialize, ToSchema)]
pub struct MySubmission {
    /// The catalog copy.
    id: Uuid,
    title: String,
    status: CatalogStatus,
    #[serde(with = "time::serde::rfc3339")]
    submitted_at: OffsetDateTime,
    /// You have asked for it to be removed and no admin has answered.
    removal_requested: bool,
}

/// What you have submitted that is waiting or in the catalog.
#[utoipa::path(
    get,
    operation_id = "my_submissions",
    path = "/api/submissions",
    tag = "catalog",
    responses((status = OK, body = Vec<MySubmission>)),
)]
pub async fn my_submissions(
    State(app): State<App>,
    user: CurrentUser,
) -> Result<Json<Vec<MySubmission>>, ApiError> {
    let rows = sqlx::query!(
        r#"SELECT b.id, b.title, b.catalog_status AS "status!", b.submitted_at AS "submitted_at!",
                  EXISTS (SELECT 1 FROM removal_requests r
                          WHERE r.book_id = b.id AND r.status = 'open') AS "requested!"
           FROM books b
           WHERE b.submitted_by = $1 AND b.catalog_status IN ('pending', 'published')
           ORDER BY b.submitted_at DESC"#,
        user.id,
    )
    .fetch_all(&app.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| MySubmission {
                id: row.id,
                title: row.title,
                status: CatalogStatus::from_stored(&row.status),
                submitted_at: row.submitted_at,
                removal_requested: row.requested,
            })
            .collect(),
    ))
}

#[utoipa::path(
    post,
    operation_id = "withdraw_submission",
    path = "/api/submissions/{id}/withdraw",
    tag = "catalog",
    params(("id" = Uuid, Path, description = "The catalog copy")),
    responses(
        (status = NO_CONTENT),
        (status = NOT_FOUND, body = ErrorBody),
        (status = CONFLICT, body = ErrorBody),
    ),
)]
pub async fn withdraw(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    catalog::withdraw(&app.db, &app.storage, &user, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema)]
pub struct Reason {
    pub reason: String,
}

/// Only an admin can remove an accepted book. Its submitter can ask.
#[utoipa::path(
    post,
    operation_id = "request_removal",
    path = "/api/submissions/{id}/removal-request",
    tag = "catalog",
    params(("id" = Uuid, Path, description = "The catalog copy")),
    request_body = Reason,
    responses(
        (status = NO_CONTENT),
        (status = NOT_FOUND, body = ErrorBody),
        (status = CONFLICT, body = ErrorBody),
    ),
)]
pub async fn request_removal(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<Reason>,
) -> Result<StatusCode, ApiError> {
    catalog::request_removal(&app.db, &user, id, &body.reason).await?;
    Ok(StatusCode::NO_CONTENT)
}

// Reporting --------------------------------------------------------------------------------------

#[utoipa::path(
    post,
    operation_id = "report_book",
    path = "/api/books/{id}/report",
    tag = "catalog",
    params(("id" = Uuid, Path)),
    request_body = Reason,
    responses((status = NO_CONTENT), (status = NOT_FOUND, body = ErrorBody)),
)]
pub async fn report(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<Reason>,
) -> Result<StatusCode, ApiError> {
    let why = catalog::reason(&body.reason)?;
    let book = library::book(&app.db, &user, id).await?;
    if book.catalog_status != Some(CatalogStatus::Published) {
        return Err(catalog::wrong_state());
    }
    app.limiter
        .check(&app.settings, Limit::Reports, &user.id.to_string())?;
    // One open report per person and book is enough.
    sqlx::query!(
        "INSERT INTO reports (book_id, reporter_id, reason) VALUES ($1, $2, $3)
         ON CONFLICT (book_id, reporter_id) WHERE status = 'open' DO NOTHING",
        id,
        user.id,
        why,
    )
    .execute(&app.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

// Fetch details ----------------------------------------------------------------------------------

#[derive(Deserialize, ToSchema)]
pub struct Lookup {
    /// Used if it is given, and the title otherwise.
    isbn: Option<String>,
    title: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct LookupResults {
    results: Vec<Found>,
}

/// Asks Open Library, then Crossref. Only the ISBN or title is sent to them.
#[utoipa::path(
    post,
    operation_id = "lookup_details",
    path = "/api/book-details/lookup",
    tag = "catalog",
    request_body = Lookup,
    responses(
        (status = OK, body = LookupResults),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody),
        (status = BAD_GATEWAY, body = ErrorBody),
    ),
)]
pub async fn lookup_details(
    State(app): State<App>,
    user: CurrentUser,
    Json(body): Json<Lookup>,
) -> Result<Json<LookupResults>, ApiError> {
    let given = |value: Option<String>| {
        value.and_then(|value| extract::clean(&value, MAX_SEARCH_CHARS, false))
    };
    let wanted = match (given(body.isbn), given(body.title)) {
        (Some(isbn), _) => {
            Wanted::Isbn(lookup::isbn(&isbn).ok_or_else(|| ApiError::invalid("invalid_isbn"))?)
        }
        (None, Some(title)) => Wanted::Title(title),
        (None, None) => return Err(ApiError::invalid("title_required")),
    };
    app.limiter
        .check(&app.settings, Limit::DetailLookups, &user.id.to_string())?;
    let results = lookup::find(&app.http, &app.lookup, &wanted)
        .await
        .map_err(|_| ApiError::new(StatusCode::BAD_GATEWAY, "lookup_unavailable"))?;
    Ok(Json(LookupResults { results }))
}

// Notices ----------------------------------------------------------------------------------------

#[derive(Serialize, ToSchema)]
pub struct Notice {
    id: Uuid,
    /// `submission_approved`, `submission_rejected`, `removal_approved`, `removal_refused`,
    /// `catalog_book_removed`, `catalog_book_taken_down` or `personal_book_removed`.
    kind: String,
    /// While the book still exists.
    book_id: Option<Uuid>,
    book_title: String,
    reason: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    read: bool,
}

#[derive(Serialize, ToSchema)]
pub struct Notices {
    /// The newest 100.
    items: Vec<Notice>,
    unread: i64,
}

#[utoipa::path(
    get,
    operation_id = "list_notices",
    path = "/api/notices",
    tag = "notices",
    responses((status = OK, body = Notices)),
)]
pub async fn notices(State(app): State<App>, user: CurrentUser) -> Result<Json<Notices>, ApiError> {
    let rows = sqlx::query!(
        r#"SELECT id, kind, book_id, book_title, reason, created_at,
                  read_at IS NOT NULL AS "read!",
                  count(*) FILTER (WHERE read_at IS NULL) OVER () AS "unread!"
           FROM notices WHERE user_id = $1
           ORDER BY created_at DESC, id LIMIT 100"#,
        user.id,
    )
    .fetch_all(&app.db)
    .await?;
    let unread = rows.first().map_or(0, |row| row.unread);
    let items = rows
        .into_iter()
        .map(|row| Notice {
            id: row.id,
            kind: row.kind,
            book_id: row.book_id,
            book_title: row.book_title,
            reason: row.reason,
            created_at: row.created_at,
            read: row.read,
        })
        .collect();
    Ok(Json(Notices { items, unread }))
}

#[derive(Deserialize, ToSchema)]
pub struct ReadNotices {
    ids: Vec<Uuid>,
}

/// Marks notices as read.
#[utoipa::path(
    post,
    operation_id = "read_notices",
    path = "/api/notices/read",
    tag = "notices",
    request_body = ReadNotices,
    responses((status = NO_CONTENT)),
)]
pub async fn read_notices(
    State(app): State<App>,
    user: CurrentUser,
    Json(body): Json<ReadNotices>,
) -> Result<StatusCode, ApiError> {
    sqlx::query!(
        "UPDATE notices SET read_at = now()
         WHERE user_id = $1 AND id = ANY($2) AND read_at IS NULL",
        user.id,
        &body.ids,
    )
    .execute(&app.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
