//! What a book's page says about the catalog.

use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    app::App,
    error::ApiError,
    library::{self, is_admin},
    session::CurrentUser,
};

/// Another edition, or a better scan, of the same book.
#[derive(Serialize, ToSchema)]
pub struct Edition {
    id: Uuid,
    title: String,
    edition: Option<String>,
    published_year: Option<i32>,
}

#[derive(Serialize, ToSchema)]
pub struct CatalogInfo {
    tags: Vec<Uuid>,
    /// Who submitted it. Only admins are told.
    shared_by: Option<String>,
    /// How many libraries it is in.
    readers: i64,
    you_submitted: bool,
    /// You have asked for it to be removed and no admin has answered.
    removal_requested: bool,
    editions: Vec<Edition>,
}

pub async fn catalog_info(
    app: &App,
    user: &CurrentUser,
    id: Uuid,
) -> Result<CatalogInfo, ApiError> {
    let row = sqlx::query!(
        r#"SELECT b.submitted_by, u.name AS "submitter?", b.edition_group,
                  ARRAY(SELECT tag_id FROM book_tags t WHERE t.book_id = b.id) AS "tags!",
                  (SELECT count(*) FROM library_items i WHERE i.book_id = b.id) AS "readers!",
                  EXISTS (SELECT 1 FROM removal_requests r
                          WHERE r.book_id = b.id AND r.status = 'open') AS "requested!"
           FROM books b LEFT JOIN users u ON u.id = b.submitted_by
           WHERE b.id = $1"#,
        id,
    )
    .fetch_optional(&app.db)
    .await?
    .ok_or_else(ApiError::not_found)?;
    let others = match row.edition_group {
        Some(group) => {
            sqlx::query_scalar!(
                "SELECT id FROM books WHERE edition_group = $1 AND id <> $2
             ORDER BY published_year, edition, id",
                group,
                id,
            )
            .fetch_all(&app.db)
            .await?
        }
        None => Vec::new(),
    };
    // Only the ones this person may open.
    let editions = library::books(&app.db, user, &others)
        .await?
        .into_iter()
        .map(|book| Edition {
            id: book.id,
            title: book.title,
            edition: book.edition,
            published_year: book.published_year,
        })
        .collect();
    let you_submitted = row.submitted_by == Some(user.id);
    Ok(CatalogInfo {
        tags: row.tags,
        shared_by: row.submitter.filter(|_| is_admin(user)),
        readers: row.readers,
        you_submitted,
        removal_requested: you_submitted && row.requested,
        editions,
    })
}

#[derive(Serialize, ToSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SharingState {
    NotSubmitted,
    /// Your submission is waiting for an admin.
    Pending,
    /// Your submission is in the catalog.
    Published,
    /// Your last submission was not accepted.
    Rejected,
    /// Someone else's copy of this file is in the catalog, or waiting.
    AlreadyInCatalog,
    /// This file was taken down and can't be submitted again.
    Blocked,
}

#[derive(Serialize, ToSchema)]
pub struct Sharing {
    state: SharingState,
    /// The catalog copy, if you may open it or it is your own submission.
    book_id: Option<Uuid>,
    /// Why it was not accepted, or was taken down.
    reason: Option<String>,
}

pub async fn of_personal(app: &App, user: &CurrentUser, id: Uuid) -> Result<Sharing, ApiError> {
    let sha256 = sqlx::query_scalar!("SELECT file_sha256 FROM books WHERE id = $1", id)
        .fetch_optional(&app.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let state = |state, book_id, reason| {
        Ok(Sharing {
            state,
            book_id,
            reason,
        })
    };
    let blocked = sqlx::query!("SELECT reason FROM blocked_files WHERE sha256 = $1", sha256)
        .fetch_optional(&app.db)
        .await?;
    if let Some(blocked) = blocked {
        return state(SharingState::Blocked, None, blocked.reason);
    }
    let copy = sqlx::query!(
        "SELECT id, catalog_status, submitted_by FROM books
         WHERE file_sha256 = $1 AND catalog_status IN ('pending', 'published')",
        sha256,
    )
    .fetch_optional(&app.db)
    .await?;
    if let Some(copy) = copy {
        let published = copy.catalog_status.as_deref() == Some("published");
        return match (copy.submitted_by == Some(user.id), published) {
            (true, true) => state(SharingState::Published, Some(copy.id), None),
            (true, false) => state(SharingState::Pending, Some(copy.id), None),
            (false, published) => state(
                SharingState::AlreadyInCatalog,
                published.then_some(copy.id),
                None,
            ),
        };
    }
    let last = sqlx::query!(
        "SELECT event, reason FROM history
         WHERE file_sha256 = $1 AND subject_id = $2 AND event <> 'personal_book_removed'
         ORDER BY id DESC LIMIT 1",
        sha256,
        user.id,
    )
    .fetch_optional(&app.db)
    .await?;
    match last {
        Some(last) if last.event == "rejected" => state(SharingState::Rejected, None, last.reason),
        _ => state(SharingState::NotSubmitted, None, None),
    }
}
