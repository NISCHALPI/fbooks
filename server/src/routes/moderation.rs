//! Running the catalog, and members' personal titles. Everything here is under `/api/admin/`, which
//! only admins and owners can reach.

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

use super::{
    admin::{changed_meanwhile, may},
    catalog::{Reason, SuggestedTag},
};
use crate::{
    app::App,
    catalog,
    error::{ApiError, ErrorBody},
    library::{self, Book},
    roles::Action,
    session::{CurrentUser, Role},
};

// Review -----------------------------------------------------------------------------------------

#[derive(Serialize, ToSchema)]
pub struct Suggestion {
    name: String,
    parent_id: Option<Uuid>,
}

#[derive(Serialize, ToSchema)]
pub struct Review {
    book: Book,
    submitted_by: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    submitted_at: OffsetDateTime,
    tag_ids: Vec<Uuid>,
    /// A tag the submitter wants that the catalog doesn't have.
    suggested_tag: Option<Suggestion>,
}

/// What is waiting, the longest first.
#[utoipa::path(
    get,
    operation_id = "review_queue",
    path = "/api/admin/submissions",
    tag = "moderation",
    responses((status = OK, body = Vec<Review>)),
)]
pub async fn review_queue(
    State(app): State<App>,
    user: CurrentUser,
) -> Result<Json<Vec<Review>>, ApiError> {
    let rows = sqlx::query!(
        r#"SELECT b.id, b.submitted_at AS "submitted_at!", u.name AS "submitted_by?",
                  ARRAY(SELECT tag_id FROM book_tags t WHERE t.book_id = b.id) AS "tag_ids!",
                  s.name AS "suggested_name?", s.parent_id AS "suggested_parent?"
           FROM books b
           LEFT JOIN users u ON u.id = b.submitted_by
           LEFT JOIN tag_suggestions s ON s.book_id = b.id
           WHERE b.catalog_status = 'pending'
           ORDER BY b.submitted_at, b.id"#,
    )
    .fetch_all(&app.db)
    .await?;
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    let books = library::books(&app.db, &user, &ids).await?;
    Ok(Json(
        books
            .into_iter()
            .filter_map(|book| {
                let row = rows.iter().find(|row| row.id == book.id)?;
                Some(Review {
                    submitted_by: row.submitted_by.clone(),
                    submitted_at: row.submitted_at,
                    tag_ids: row.tag_ids.clone(),
                    suggested_tag: row.suggested_name.clone().map(|name| Suggestion {
                        name,
                        parent_id: row.suggested_parent,
                    }),
                    book,
                })
            })
            .collect(),
    ))
}

#[derive(Deserialize, ToSchema)]
pub struct Approval {
    #[serde(default)]
    tag_ids: Vec<Uuid>,
    /// Made, or found if it now exists, and put on the book too.
    new_tag: Option<SuggestedTag>,
}

#[utoipa::path(
    post,
    operation_id = "approve_submission",
    path = "/api/admin/submissions/{id}/approve",
    tag = "moderation",
    params(("id" = Uuid, Path)),
    request_body = Approval,
    responses((status = NO_CONTENT), (status = CONFLICT, body = ErrorBody)),
)]
pub async fn approve(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<Approval>,
) -> Result<StatusCode, ApiError> {
    let new_tag = body.new_tag.map(SuggestedTag::checked).transpose()?;
    catalog::approve(&app.db, &user, id, body.tag_ids, new_tag).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    operation_id = "reject_submission",
    path = "/api/admin/submissions/{id}/reject",
    tag = "moderation",
    params(("id" = Uuid, Path)),
    request_body = Reason,
    responses((status = NO_CONTENT), (status = CONFLICT, body = ErrorBody)),
)]
pub async fn reject(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<Reason>,
) -> Result<StatusCode, ApiError> {
    catalog::reject(&app.db, &app.storage, &user, id, &body.reason).await?;
    Ok(StatusCode::NO_CONTENT)
}

// Catalog books ----------------------------------------------------------------------------------

#[derive(Deserialize, ToSchema)]
pub struct Note {
    /// Shown to the person it concerns.
    note: Option<String>,
}

/// Takes a book out of the catalog. Members who have it keep it.
#[utoipa::path(
    post,
    operation_id = "remove_catalog_book",
    path = "/api/admin/books/{id}/remove",
    tag = "moderation",
    params(("id" = Uuid, Path)),
    request_body = Note,
    responses((status = NO_CONTENT), (status = CONFLICT, body = ErrorBody)),
)]
pub async fn remove(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<Note>,
) -> Result<StatusCode, ApiError> {
    catalog::remove(&app.db, &app.storage, &user, id, body.note.as_deref()).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    operation_id = "restore_catalog_book",
    path = "/api/admin/books/{id}/restore",
    tag = "moderation",
    params(("id" = Uuid, Path)),
    responses((status = NO_CONTENT), (status = CONFLICT, body = ErrorBody)),
)]
pub async fn restore(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    catalog::restore(&app.db, &user, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Removes a book from the catalog and every library, and blocks its file.
#[utoipa::path(
    post,
    operation_id = "take_down_book",
    path = "/api/admin/books/{id}/takedown",
    tag = "moderation",
    params(("id" = Uuid, Path)),
    request_body = Reason,
    responses((status = NO_CONTENT), (status = CONFLICT, body = ErrorBody)),
)]
pub async fn take_down(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<Reason>,
) -> Result<StatusCode, ApiError> {
    catalog::take_down(&app.db, &app.storage, &user, id, &body.reason).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema)]
pub struct CatalogTags {
    tag_ids: Vec<Uuid>,
}

#[utoipa::path(
    put,
    operation_id = "set_catalog_tags",
    path = "/api/admin/books/{id}/tags",
    tag = "moderation",
    params(("id" = Uuid, Path)),
    request_body = CatalogTags,
    responses((status = NO_CONTENT), (status = NOT_FOUND, body = ErrorBody)),
)]
pub async fn set_tags(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<CatalogTags>,
) -> Result<StatusCode, ApiError> {
    catalog::change_tags(&app.db, &user, id, body.tag_ids).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema)]
pub struct Downloads {
    /// False makes the book read-only: members can read it here but not save the file.
    allowed: bool,
}

#[utoipa::path(
    put,
    operation_id = "set_downloads",
    path = "/api/admin/books/{id}/downloads",
    tag = "moderation",
    params(("id" = Uuid, Path)),
    request_body = Downloads,
    responses((status = NO_CONTENT), (status = NOT_FOUND, body = ErrorBody)),
)]
pub async fn set_downloads(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<Downloads>,
) -> Result<StatusCode, ApiError> {
    catalog::set_downloads(&app.db, &user, id, body.allowed).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema)]
pub struct OtherEdition {
    other_id: Uuid,
}

#[utoipa::path(
    post,
    operation_id = "link_edition",
    path = "/api/admin/books/{id}/editions",
    tag = "moderation",
    params(("id" = Uuid, Path)),
    request_body = OtherEdition,
    responses((status = NO_CONTENT), (status = NOT_FOUND, body = ErrorBody)),
)]
pub async fn link_edition(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<OtherEdition>,
) -> Result<StatusCode, ApiError> {
    catalog::link_editions(&app.db, &user, id, body.other_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete,
    operation_id = "unlink_edition",
    path = "/api/admin/books/{id}/editions",
    tag = "moderation",
    params(("id" = Uuid, Path)),
    responses((status = NO_CONTENT), (status = NOT_FOUND, body = ErrorBody)),
)]
pub async fn unlink_edition(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    catalog::unlink_edition(&app.db, &user, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, ToSchema)]
pub struct RemovedBook {
    id: Uuid,
    title: String,
    author: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    removed_at: OffsetDateTime,
    /// How many members still have it.
    readers: i64,
}

/// Books out of the catalog that someone still has, so they can be restored.
#[utoipa::path(
    get,
    operation_id = "removed_books",
    path = "/api/admin/removed-books",
    tag = "moderation",
    responses((status = OK, body = Vec<RemovedBook>)),
)]
pub async fn removed_books(State(app): State<App>) -> Result<Json<Vec<RemovedBook>>, ApiError> {
    let books = sqlx::query!(
        r#"SELECT b.id, b.title, b.author, b.removed_at AS "removed_at!",
                  (SELECT count(*) FROM library_items i WHERE i.book_id = b.id) AS "readers!"
           FROM books b WHERE b.catalog_status = 'removed'
           ORDER BY b.removed_at DESC"#,
    )
    .fetch_all(&app.db)
    .await?
    .into_iter()
    .map(|row| RemovedBook {
        id: row.id,
        title: row.title,
        author: row.author,
        removed_at: row.removed_at,
        readers: row.readers,
    })
    .collect();
    Ok(Json(books))
}

// Reports and removal requests -------------------------------------------------------------------

/// A report or a request: someone saying something about a catalog book.
#[derive(Serialize, ToSchema)]
pub struct Complaint {
    id: Uuid,
    book_id: Uuid,
    title: String,
    /// Who said it, if they still have an account.
    by: Option<String>,
    reason: String,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
}

#[utoipa::path(
    get,
    operation_id = "open_reports",
    path = "/api/admin/reports",
    tag = "moderation",
    responses((status = OK, body = Vec<Complaint>)),
)]
pub async fn reports(State(app): State<App>) -> Result<Json<Vec<Complaint>>, ApiError> {
    let reports = sqlx::query_as!(
        Complaint,
        r#"SELECT r.id, r.book_id, b.title, u.name AS "by?", r.reason, r.created_at
           FROM reports r JOIN books b ON b.id = r.book_id
           LEFT JOIN users u ON u.id = r.reporter_id
           WHERE r.status = 'open' ORDER BY r.created_at"#,
    )
    .fetch_all(&app.db)
    .await?;
    Ok(Json(reports))
}

#[utoipa::path(
    post,
    operation_id = "dismiss_report",
    path = "/api/admin/reports/{id}/dismiss",
    tag = "moderation",
    params(("id" = Uuid, Path)),
    responses((status = NO_CONTENT), (status = NOT_FOUND, body = ErrorBody)),
)]
pub async fn dismiss_report(
    State(app): State<App>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let done = sqlx::query!(
        "UPDATE reports SET status = 'dismissed' WHERE id = $1 AND status = 'open'",
        id,
    )
    .execute(&app.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    operation_id = "removal_requests",
    path = "/api/admin/removal-requests",
    tag = "moderation",
    responses((status = OK, body = Vec<Complaint>)),
)]
pub async fn removal_requests(State(app): State<App>) -> Result<Json<Vec<Complaint>>, ApiError> {
    let requests = sqlx::query_as!(
        Complaint,
        r#"SELECT r.id, r.book_id, b.title, u.name AS "by?", r.reason, r.created_at
           FROM removal_requests r JOIN books b ON b.id = r.book_id
           LEFT JOIN users u ON u.id = r.requester_id
           WHERE r.status = 'open' ORDER BY r.created_at"#,
    )
    .fetch_all(&app.db)
    .await?;
    Ok(Json(requests))
}

#[utoipa::path(
    post,
    operation_id = "approve_removal",
    path = "/api/admin/removal-requests/{id}/approve",
    tag = "moderation",
    params(("id" = Uuid, Path)),
    request_body = Note,
    responses((status = NO_CONTENT), (status = CONFLICT, body = ErrorBody)),
)]
pub async fn approve_removal(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<Note>,
) -> Result<StatusCode, ApiError> {
    catalog::approve_removal(&app.db, &app.storage, &user, id, body.note.as_deref()).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    operation_id = "refuse_removal",
    path = "/api/admin/removal-requests/{id}/refuse",
    tag = "moderation",
    params(("id" = Uuid, Path)),
    request_body = Note,
    responses((status = NO_CONTENT), (status = CONFLICT, body = ErrorBody)),
)]
pub async fn refuse_removal(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<Note>,
) -> Result<StatusCode, ApiError> {
    catalog::refuse_removal(&app.db, &user, id, body.note.as_deref()).await?;
    Ok(StatusCode::NO_CONTENT)
}

// History ----------------------------------------------------------------------------------------

const HISTORY_PAGE: i64 = 50;

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct HistoryQuery {
    /// Only entries older than this one, for the next page.
    before: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub struct HistoryEntry {
    id: i64,
    #[serde(with = "time::serde::rfc3339")]
    happened_at: OffsetDateTime,
    event: String,
    actor_name: String,
    subject_name: Option<String>,
    book_title: Option<String>,
    reason: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct HistoryPage {
    /// Newest first.
    entries: Vec<HistoryEntry>,
    more: bool,
}

/// Who did what to the catalog, and account deletions.
#[utoipa::path(
    get,
    operation_id = "catalog_history",
    path = "/api/admin/history",
    tag = "moderation",
    params(HistoryQuery),
    responses((status = OK, body = HistoryPage)),
)]
pub async fn history(
    State(app): State<App>,
    user: CurrentUser,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<HistoryPage>, ApiError> {
    // Only an owner sees the titles of admins' personal books, so also of the ones removed.
    let mut entries = sqlx::query_as!(
        HistoryEntry,
        "SELECT id, happened_at, event, actor_name, subject_name, book_title, reason
         FROM history
         WHERE ($1::bigint IS NULL OR id < $1)
           AND ($2 OR event <> 'personal_book_removed' OR subject_id = $3
                OR details ->> 'subject_role' = 'member')
         ORDER BY id DESC LIMIT $4",
        query.before,
        user.role == Role::Owner,
        user.id,
        HISTORY_PAGE + 1,
    )
    .fetch_all(&app.db)
    .await?;
    let more = entries.len() > HISTORY_PAGE as usize;
    entries.truncate(HISTORY_PAGE as usize);
    Ok(Json(HistoryPage { entries, more }))
}

// Members' personal books -------------------------------------------------------------------

/// A title, and nothing that would say what is in the book.
#[derive(Serialize, ToSchema)]
pub struct PersonalTitle {
    id: Uuid,
    title: String,
}

#[utoipa::path(
    get,
    operation_id = "member_titles",
    path = "/api/admin/members/{id}/books",
    tag = "moderation",
    params(("id" = Uuid, Path)),
    responses((status = OK, body = Vec<PersonalTitle>), (status = FORBIDDEN, body = ErrorBody)),
)]
pub async fn member_titles(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<PersonalTitle>>, ApiError> {
    may(&app, &user, id, Action::ModerateBooks).await?;
    let titles = sqlx::query_as!(
        PersonalTitle,
        "SELECT id, title FROM books WHERE owner_id = $1 ORDER BY lower(title), id",
        id,
    )
    .fetch_all(&app.db)
    .await?;
    Ok(Json(titles))
}

/// Deletes a member's personal book. A reason is required, and they see it.
#[utoipa::path(
    delete,
    operation_id = "remove_member_book",
    path = "/api/admin/members/{id}/books/{book_id}",
    tag = "moderation",
    params(("id" = Uuid, Path), ("book_id" = Uuid, Path)),
    request_body = Reason,
    responses(
        (status = NO_CONTENT),
        (status = FORBIDDEN, body = ErrorBody),
        (status = NOT_FOUND, body = ErrorBody),
        (status = CONFLICT, body = ErrorBody),
    ),
)]
pub async fn remove_member_book(
    State(app): State<App>,
    user: CurrentUser,
    Path((id, book)): Path<(Uuid, Uuid)>,
    Json(body): Json<Reason>,
) -> Result<StatusCode, ApiError> {
    let stored = may(&app, &user, id, Action::ModerateBooks).await?;
    let why = catalog::reason(&body.reason)?;
    let mut transaction = app.db.begin().await?;
    // Naming the role: if they were made an admin meanwhile, this does nothing.
    let gone = sqlx::query!(
        "DELETE FROM books b USING users u
         WHERE b.id = $1 AND b.owner_id = $2 AND u.id = b.owner_id AND u.role = $3
         RETURNING b.title, b.file_sha256, u.name",
        book,
        id,
        stored,
    )
    .fetch_optional(&mut *transaction)
    .await?;
    let Some(gone) = gone else {
        let still_there = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM books WHERE id = $1 AND owner_id = $2) AS "there!""#,
            book,
            id,
        )
        .fetch_one(&mut *transaction)
        .await?;
        return Err(if still_there {
            changed_meanwhile()
        } else {
            ApiError::not_found()
        });
    };
    sqlx::query!(
        "INSERT INTO history (event, actor_id, actor_name, subject_id, subject_name, book_id,
             book_title, file_sha256, reason, details)
         VALUES ('personal_book_removed', $1, $2, $3, $4, $5, $6, $7, $8,
             jsonb_build_object('subject_role', $9::text))",
        user.id,
        user.name,
        id,
        gone.name,
        book,
        gone.title,
        gone.file_sha256,
        why,
        stored,
    )
    .execute(&mut *transaction)
    .await?;
    catalog::notify(
        &mut transaction,
        id,
        "personal_book_removed",
        None,
        &gone.title,
        Some(&why),
    )
    .await?;
    transaction.commit().await?;
    if let Err(error) = library::release_file(&app.db, &app.storage, &gone.file_sha256).await {
        tracing::warn!("could not remove the file of a deleted book: {error:?}");
    }
    Ok(StatusCode::NO_CONTENT)
}
