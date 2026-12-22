//! The shared catalog. A catalog book is a separate copy, made when a personal book is submitted.
//!
//! Every change to a catalog book takes its file's lock and then the book's row, in that order, and
//! looks at the state again under them. So two people acting at once (a submitter withdrawing
//! while an admin approves, or the last two readers letting go of a removed book) can't both win.

mod history;
pub mod shelves;

use axum::http::StatusCode;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

pub use history::{Actor, Entry, edited, record};

use crate::{
    error::ApiError,
    extract,
    library::{CatalogStatus, NewDetails, lock_file, release_file},
    session::CurrentUser,
    storage::Storage,
    tags,
};

const MAX_REASON: usize = 2000;
pub const MAX_TAGS_ON_A_BOOK: usize = 30;

fn conflict(code: &'static str) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, code)
}

/// Someone else got there first, or it was never in the state this needs.
pub fn wrong_state() -> ApiError {
    conflict("wrong_state")
}

fn already_in_catalog(published: Option<Uuid>) -> ApiError {
    let error = conflict("already_in_catalog");
    match published {
        Some(id) => error.with("book_id", id.to_string()),
        None => error,
    }
}

/// A reason someone has to read.
pub fn reason(text: &str) -> Result<String, ApiError> {
    extract::clean(text, MAX_REASON, true).ok_or_else(|| ApiError::invalid("reason_required"))
}

/// Shown in the app to someone it concerns; fbooks sends no email.
pub async fn notify(
    db: &mut PgConnection,
    user: Uuid,
    kind: &str,
    book: Option<Uuid>,
    title: &str,
    reason: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO notices (user_id, kind, book_id, book_title, reason)
         SELECT id, $2, $3, $4, $5 FROM users WHERE id = $1",
        user,
        kind,
        book,
        title,
        reason,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// A catalog book, locked until the transaction ends.
struct Locked {
    id: Uuid,
    title: String,
    sha256: Vec<u8>,
    status: CatalogStatus,
    submitted_by: Option<Uuid>,
    submitter: Option<String>,
}

impl Locked {
    fn require(&self, status: CatalogStatus) -> Result<(), ApiError> {
        if self.status == status {
            Ok(())
        } else {
            Err(wrong_state())
        }
    }

    /// An event about this book, with whoever submitted it as the one it was done to.
    fn entry<'a>(&'a self, event: &'a str, reason: Option<&'a str>) -> Entry<'a> {
        Entry {
            event,
            subject: self.submitted_by.zip(self.submitter.as_deref()),
            book: Some(self.id),
            title: &self.title,
            sha256: &self.sha256,
            reason,
        }
    }

    /// Tells the submitter, unless they did it themselves.
    async fn tell_submitter(
        &self,
        db: &mut PgConnection,
        actor: &CurrentUser,
        kind: &str,
        book: Option<Uuid>,
        reason: Option<&str>,
    ) -> Result<(), sqlx::Error> {
        match self.submitted_by {
            Some(submitter) if submitter != actor.id => {
                notify(db, submitter, kind, book, &self.title, reason).await
            }
            _ => Ok(()),
        }
    }
}

async fn lock(db: &mut PgConnection, id: Uuid) -> Result<Locked, ApiError> {
    // A book's file never changes, so it can be read before the lock.
    let sha256 = sqlx::query_scalar!(
        "SELECT file_sha256 FROM books WHERE id = $1 AND owner_id IS NULL",
        id,
    )
    .fetch_optional(&mut *db)
    .await?
    .ok_or_else(ApiError::not_found)?;
    lock_file(db, &sha256).await?;
    // Not `FOR UPDATE`: that would also block the key-share lock a foreign key takes, so a tag
    // change (tree lock, then a `book_tags` row pointing here) and an approval (this lock, then
    // the tree lock) would deadlock. Deleting the book takes the stronger lock then.
    let row = sqlx::query!(
        r#"SELECT b.title, b.catalog_status AS "status!", b.submitted_by, u.name AS "submitter?"
           FROM books b LEFT JOIN users u ON u.id = b.submitted_by
           WHERE b.id = $1 AND b.owner_id IS NULL
           FOR NO KEY UPDATE OF b"#,
        id,
    )
    .fetch_optional(db)
    .await?
    .ok_or_else(ApiError::not_found)?;
    Ok(Locked {
        id,
        title: row.title,
        sha256,
        status: CatalogStatus::from_stored(&row.status),
        submitted_by: row.submitted_by,
        submitter: row.submitter,
    })
}

/// A removed book that nobody has is deleted for good. Returns whether it was.
async fn sweep(db: &mut PgConnection, id: Uuid) -> Result<bool, sqlx::Error> {
    let done = sqlx::query!(
        "DELETE FROM books WHERE id = $1 AND catalog_status = 'removed'
         AND NOT EXISTS (SELECT 1 FROM library_items WHERE book_id = $1)",
        id,
    )
    .execute(db)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// After a book is gone. A file that can't be removed now is only wasted space.
async fn drop_file(db: &PgPool, storage: &Storage, sha256: &[u8]) {
    if let Err(error) = release_file(db, storage, sha256).await {
        tracing::warn!("could not remove the file of a deleted book: {error:?}");
    }
}

/// Deletes every removed book that nobody has, as happens when the last people who had one are
/// deleted.
pub async fn sweep_unheld(db: &PgPool, storage: &Storage) -> Result<(), ApiError> {
    let ids = sqlx::query_scalar!(
        "SELECT id FROM books b WHERE catalog_status = 'removed'
         AND NOT EXISTS (SELECT 1 FROM library_items i WHERE i.book_id = b.id)"
    )
    .fetch_all(db)
    .await?;
    for id in ids {
        let mut transaction = db.begin().await?;
        // One at a time, under its lock, so it can't be restored meanwhile.
        let Ok(book) = lock(&mut transaction, id).await else {
            continue;
        };
        let gone = sweep(&mut transaction, id).await?;
        transaction.commit().await?;
        if gone {
            drop_file(db, storage, &book.sha256).await;
        }
    }
    Ok(())
}

// Submitting -------------------------------------------------------------------------------------

pub struct NewTagName {
    pub name: String,
    pub parent_id: Option<Uuid>,
}

pub struct Submission {
    pub details: NewDetails,
    pub tag_ids: Vec<Uuid>,
    /// A tag the catalog doesn't have yet, for the admin to decide on.
    pub suggestion: Option<NewTagName>,
    /// "I am allowed to share this".
    pub may_share: bool,
}

/// Makes the catalog copy of a personal book, to wait for review. Returns its id.
pub async fn submit(
    db: &PgPool,
    user: &CurrentUser,
    personal: Uuid,
    submission: Submission,
) -> Result<Uuid, ApiError> {
    let details = submission.details.checked(true)?;
    if !submission.may_share {
        return Err(ApiError::invalid("may_share_required"));
    }
    if submission.tag_ids.len() > MAX_TAGS_ON_A_BOOK {
        return Err(ApiError::invalid("invalid_request"));
    }
    if submission.tag_ids.is_empty() && submission.suggestion.is_none() {
        return Err(ApiError::invalid("tag_required"));
    }

    let mut transaction = db.begin().await?;
    let sha256 = sqlx::query_scalar!(
        "SELECT file_sha256 FROM books WHERE id = $1 AND owner_id = $2 FOR SHARE",
        personal,
        user.id,
    )
    .fetch_optional(&mut *transaction)
    .await?
    .ok_or_else(ApiError::not_found)?;
    lock_file(&mut transaction, &sha256).await?;

    let blocked = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM blocked_files WHERE sha256 = $1) AS "blocked!""#,
        sha256,
    )
    .fetch_one(&mut *transaction)
    .await?;
    if blocked {
        return Err(conflict("file_blocked"));
    }
    let taken = sqlx::query!(
        "SELECT id, catalog_status FROM books
         WHERE file_sha256 = $1 AND catalog_status IN ('pending', 'published')",
        sha256,
    )
    .fetch_optional(&mut *transaction)
    .await?;
    if let Some(taken) = taken {
        let published = taken.catalog_status.as_deref() == Some("published");
        return Err(already_in_catalog(published.then_some(taken.id)));
    }

    let id = sqlx::query_scalar!(
        "INSERT INTO books (file_sha256, title, author, description, language, isbn, publisher,
             published_year, edition, document_type, catalog_status, submitted_by, submitted_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $11, 'pending', $10, now())
         RETURNING id",
        sha256,
        details.title,
        details.author,
        details.description,
        details.language,
        details.isbn,
        details.publisher,
        details.published_year,
        details.edition,
        user.id,
        details.document_type.map(|kind| kind.as_str()),
    )
    .fetch_one(&mut *transaction)
    .await?;

    let tree = tags::locked(&mut transaction, None).await?;
    if !submission.tag_ids.iter().all(|&tag| tree.has(tag)) {
        return Err(tags::no_such_tag());
    }
    put_tags(&mut transaction, id, &submission.tag_ids).await?;
    if let Some(suggestion) = submission.suggestion {
        if suggestion.parent_id.is_some_and(|tag| !tree.has(tag)) {
            return Err(tags::no_such_tag());
        }
        sqlx::query!(
            "INSERT INTO tag_suggestions (book_id, name, parent_id) VALUES ($1, $2, $3)",
            id,
            suggestion.name,
            suggestion.parent_id,
        )
        .execute(&mut *transaction)
        .await?;
    }
    let entry = Entry {
        event: "submitted",
        subject: Some((user.id, &user.name)),
        book: Some(id),
        title: &details.title,
        sha256: &sha256,
        reason: None,
    };
    record(&mut transaction, user, entry).await?;
    transaction.commit().await?;
    Ok(id)
}

/// Takes back a submission that is still waiting.
pub async fn withdraw(
    db: &PgPool,
    storage: &Storage,
    user: &CurrentUser,
    id: Uuid,
) -> Result<(), ApiError> {
    let mut transaction = db.begin().await?;
    let book = lock(&mut transaction, id).await?;
    if book.submitted_by != Some(user.id) {
        return Err(ApiError::not_found());
    }
    book.require(CatalogStatus::Pending)?;
    record(&mut transaction, user, book.entry("withdrawn", None)).await?;
    sqlx::query!("DELETE FROM books WHERE id = $1", id)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    drop_file(db, storage, &book.sha256).await;
    Ok(())
}

// Review -----------------------------------------------------------------------------------------

async fn put_tags(db: &mut PgConnection, book: Uuid, tags: &[Uuid]) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO book_tags (book_id, tag_id) SELECT $1, unnest($2::uuid[])
         ON CONFLICT DO NOTHING",
        book,
        tags,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Replaces a catalog book's tags. It keeps at least one.
async fn replace_tags(
    db: &mut PgConnection,
    book: Uuid,
    mut ids: Vec<Uuid>,
    new: Option<NewTagName>,
) -> Result<(), ApiError> {
    if ids.len() > MAX_TAGS_ON_A_BOOK {
        return Err(ApiError::invalid("invalid_request"));
    }
    let tree = tags::locked(db, None).await?;
    if !ids.iter().all(|&tag| tree.has(tag)) {
        return Err(tags::no_such_tag());
    }
    if let Some(new) = new {
        // Someone may have made it since it was suggested.
        let existing = tree
            .tags
            .iter()
            .find(|tag| {
                tag.parent_id == new.parent_id && tag.name.to_lowercase() == new.name.to_lowercase()
            })
            .map(|tag| tag.id);
        ids.push(match existing {
            Some(id) => id,
            None => tags::create(db, None, &new.name, new.parent_id).await?,
        });
    }
    if ids.is_empty() {
        return Err(ApiError::invalid("tag_required"));
    }
    sqlx::query!("DELETE FROM book_tags WHERE book_id = $1", book)
        .execute(&mut *db)
        .await?;
    put_tags(db, book, &ids).await?;
    Ok(())
}

/// Publishes a waiting book with the tags the admin settled on.
pub async fn approve(
    db: &PgPool,
    admin: &CurrentUser,
    id: Uuid,
    tag_ids: Vec<Uuid>,
    new_tag: Option<NewTagName>,
) -> Result<(), ApiError> {
    let mut transaction = db.begin().await?;
    let book = lock(&mut transaction, id).await?;
    book.require(CatalogStatus::Pending)?;
    replace_tags(&mut transaction, id, tag_ids, new_tag).await?;
    sqlx::query!("DELETE FROM tag_suggestions WHERE book_id = $1", id)
        .execute(&mut *transaction)
        .await?;
    sqlx::query!(
        "UPDATE books SET catalog_status = 'published', published_at = now(), updated_at = now()
         WHERE id = $1",
        id,
    )
    .execute(&mut *transaction)
    .await?;
    record(&mut transaction, admin, book.entry("approved", None)).await?;
    book.tell_submitter(
        &mut transaction,
        admin,
        "submission_approved",
        Some(id),
        None,
    )
    .await?;
    transaction.commit().await?;
    Ok(())
}

pub async fn reject(
    db: &PgPool,
    storage: &Storage,
    admin: &CurrentUser,
    id: Uuid,
    why: &str,
) -> Result<(), ApiError> {
    let why = reason(why)?;
    let mut transaction = db.begin().await?;
    let book = lock(&mut transaction, id).await?;
    book.require(CatalogStatus::Pending)?;
    record(&mut transaction, admin, book.entry("rejected", Some(&why))).await?;
    book.tell_submitter(
        &mut transaction,
        admin,
        "submission_rejected",
        None,
        Some(&why),
    )
    .await?;
    sqlx::query!("DELETE FROM books WHERE id = $1", id)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    drop_file(db, storage, &book.sha256).await;
    Ok(())
}

pub async fn change_tags(
    db: &PgPool,
    admin: &CurrentUser,
    id: Uuid,
    tag_ids: Vec<Uuid>,
) -> Result<(), ApiError> {
    let mut transaction = db.begin().await?;
    let book = lock(&mut transaction, id).await?;
    replace_tags(&mut transaction, id, tag_ids, None).await?;
    record(&mut transaction, admin, book.entry("details_edited", None)).await?;
    transaction.commit().await?;
    Ok(())
}

/// Lets members save a catalog book's file, or makes it read-only. Doing what is already so does
/// nothing, and goes in no history.
pub async fn set_downloads(
    db: &PgPool,
    admin: &CurrentUser,
    id: Uuid,
    allowed: bool,
) -> Result<(), ApiError> {
    let mut transaction = db.begin().await?;
    let book = lock(&mut transaction, id).await?;
    let changed = sqlx::query!(
        "UPDATE books SET downloads_allowed = $2, updated_at = now()
         WHERE id = $1 AND downloads_allowed <> $2",
        id,
        allowed,
    )
    .execute(&mut *transaction)
    .await?
    .rows_affected()
        > 0;
    if changed {
        let event = if allowed {
            "downloads_turned_on"
        } else {
            "downloads_turned_off"
        };
        record(&mut transaction, admin, book.entry(event, None)).await?;
    }
    transaction.commit().await?;
    Ok(())
}

// Removing ---------------------------------------------------------------------------------------

/// Takes a published book out of the catalog. Members who have it keep it. Returns whether nobody
/// did, so that it is gone.
async fn unpublish(db: &mut PgConnection, id: Uuid) -> Result<bool, sqlx::Error> {
    sqlx::query!(
        "UPDATE books SET catalog_status = 'removed', removed_at = now(), updated_at = now()
         WHERE id = $1",
        id,
    )
    .execute(&mut *db)
    .await?;
    sqlx::query!(
        "UPDATE reports SET status = 'resolved' WHERE book_id = $1 AND status = 'open'",
        id,
    )
    .execute(&mut *db)
    .await?;
    sweep(db, id).await
}

/// Marks the open request for this book as decided: the one named, or any. Returns whether there
/// was one.
async fn settle_request(
    db: &mut PgConnection,
    admin: &CurrentUser,
    book: Uuid,
    request: Option<Uuid>,
    approved: bool,
    note: Option<&str>,
) -> Result<bool, sqlx::Error> {
    let done = sqlx::query!(
        "UPDATE removal_requests
         SET status = $2, decided_by = $3, decided_at = now(), decision_note = $4
         WHERE book_id = $1 AND status = 'open' AND ($5::uuid IS NULL OR id = $5)",
        book,
        if approved { "approved" } else { "refused" },
        admin.id,
        note,
        request,
    )
    .execute(db)
    .await?;
    Ok(done.rows_affected() > 0)
}

pub async fn remove(
    db: &PgPool,
    storage: &Storage,
    admin: &CurrentUser,
    id: Uuid,
    why: Option<&str>,
) -> Result<(), ApiError> {
    remove_answering(db, storage, admin, id, None, why).await
}

/// Removes a published book. Given a request, it is that request being approved: if someone
/// answered it meanwhile, nothing happens.
async fn remove_answering(
    db: &PgPool,
    storage: &Storage,
    admin: &CurrentUser,
    id: Uuid,
    request: Option<Uuid>,
    why: Option<&str>,
) -> Result<(), ApiError> {
    let why = why.and_then(|why| extract::clean(why, MAX_REASON, true));
    let mut transaction = db.begin().await?;
    let book = lock(&mut transaction, id).await?;
    book.require(CatalogStatus::Published)?;
    // Removing a book someone asked to have removed answers them.
    let asked = settle_request(&mut transaction, admin, id, request, true, why.as_deref()).await?;
    if request.is_some() && !asked {
        return Err(wrong_state());
    }
    let (event, kind) = if asked {
        ("removal_approved", "removal_approved")
    } else {
        ("removed", "catalog_book_removed")
    };
    record(&mut transaction, admin, book.entry(event, why.as_deref())).await?;
    let gone = unpublish(&mut transaction, id).await?;
    let link = (!gone).then_some(id);
    book.tell_submitter(&mut transaction, admin, kind, link, why.as_deref())
        .await?;
    transaction.commit().await?;
    if gone {
        drop_file(db, storage, &book.sha256).await;
    }
    Ok(())
}

/// The submitter asks for their published book to be removed.
pub async fn request_removal(
    db: &PgPool,
    user: &CurrentUser,
    id: Uuid,
    why: &str,
) -> Result<(), ApiError> {
    let why = reason(why)?;
    let mut transaction = db.begin().await?;
    let book = lock(&mut transaction, id).await?;
    if book.submitted_by != Some(user.id) {
        return Err(ApiError::not_found());
    }
    book.require(CatalogStatus::Published)?;
    let done = sqlx::query!(
        "INSERT INTO removal_requests (book_id, requester_id, reason) VALUES ($1, $2, $3)
         ON CONFLICT (book_id) WHERE status = 'open' DO NOTHING",
        id,
        user.id,
        why,
    )
    .execute(&mut *transaction)
    .await?;
    if done.rows_affected() > 0 {
        record(
            &mut transaction,
            user,
            book.entry("removal_requested", Some(&why)),
        )
        .await?;
    }
    transaction.commit().await?;
    Ok(())
}

async fn book_of_request(db: &PgPool, request: Uuid) -> Result<Uuid, ApiError> {
    sqlx::query_scalar!(
        "SELECT book_id FROM removal_requests WHERE id = $1 AND status = 'open'",
        request,
    )
    .fetch_optional(db)
    .await?
    .ok_or_else(wrong_state)
}

pub async fn approve_removal(
    db: &PgPool,
    storage: &Storage,
    admin: &CurrentUser,
    request: Uuid,
    note: Option<&str>,
) -> Result<(), ApiError> {
    let id = book_of_request(db, request).await?;
    remove_answering(db, storage, admin, id, Some(request), note).await
}

pub async fn refuse_removal(
    db: &PgPool,
    admin: &CurrentUser,
    request: Uuid,
    note: Option<&str>,
) -> Result<(), ApiError> {
    let note = note.and_then(|note| extract::clean(note, MAX_REASON, true));
    let id = book_of_request(db, request).await?;
    let mut transaction = db.begin().await?;
    let book = lock(&mut transaction, id).await?;
    if !settle_request(
        &mut transaction,
        admin,
        id,
        Some(request),
        false,
        note.as_deref(),
    )
    .await?
    {
        return Err(wrong_state());
    }
    record(
        &mut transaction,
        admin,
        book.entry("removal_refused", note.as_deref()),
    )
    .await?;
    book.tell_submitter(
        &mut transaction,
        admin,
        "removal_refused",
        Some(id),
        note.as_deref(),
    )
    .await?;
    transaction.commit().await?;
    Ok(())
}

/// Puts a removed book back, while anyone still has it.
pub async fn restore(db: &PgPool, admin: &CurrentUser, id: Uuid) -> Result<(), ApiError> {
    let mut transaction = db.begin().await?;
    let book = lock(&mut transaction, id).await?;
    book.require(CatalogStatus::Removed)?;
    let other = sqlx::query!(
        "SELECT id, catalog_status FROM books
         WHERE file_sha256 = $1 AND catalog_status IN ('pending', 'published')",
        book.sha256,
    )
    .fetch_optional(&mut *transaction)
    .await?;
    if let Some(other) = other {
        let published = other.catalog_status.as_deref() == Some("published");
        return Err(already_in_catalog(published.then_some(other.id)));
    }
    sqlx::query!(
        "UPDATE books SET catalog_status = 'published', removed_at = NULL, updated_at = now()
         WHERE id = $1",
        id,
    )
    .execute(&mut *transaction)
    .await?;
    record(&mut transaction, admin, book.entry("restored", None)).await?;
    transaction.commit().await?;
    Ok(())
}

/// Locks every catalog book made from this one's file, in order of id. Locking this one first and
/// the others after could leave two people waiting on each other.
async fn lock_copies(db: &mut PgConnection, id: Uuid) -> Result<(), ApiError> {
    let sha256 = sqlx::query_scalar!(
        "SELECT file_sha256 FROM books WHERE id = $1 AND owner_id IS NULL",
        id,
    )
    .fetch_optional(&mut *db)
    .await?
    .ok_or_else(ApiError::not_found)?;
    lock_file(db, &sha256).await?;
    sqlx::query!(
        "SELECT id FROM books WHERE file_sha256 = $1 AND owner_id IS NULL ORDER BY id FOR UPDATE",
        sha256,
    )
    .fetch_all(db)
    .await?;
    Ok(())
}

/// Removes a file from the catalog and from every member's library, for good, and stops it being
/// submitted again. Personal books with the file stay.
pub async fn take_down(
    db: &PgPool,
    storage: &Storage,
    admin: &CurrentUser,
    id: Uuid,
    why: &str,
) -> Result<(), ApiError> {
    let why = reason(why)?;
    let mut transaction = db.begin().await?;
    lock_copies(&mut transaction, id).await?;
    let book = lock(&mut transaction, id).await?;
    if book.status == CatalogStatus::Pending {
        return Err(wrong_state()); // that is what rejecting is for
    }
    // Every catalog book made from this file: an older removed one, or a new one waiting.
    let copies = sqlx::query!(
        r#"SELECT b.id, b.title, b.submitted_by, u.name AS "submitter?"
           FROM books b LEFT JOIN users u ON u.id = b.submitted_by
           WHERE b.file_sha256 = $1 AND b.owner_id IS NULL
           FOR UPDATE OF b"#,
        book.sha256,
    )
    .fetch_all(&mut *transaction)
    .await?;
    let ids: Vec<Uuid> = copies.iter().map(|copy| copy.id).collect();
    let concerned = sqlx::query_scalar!(
        r#"SELECT user_id AS "user!" FROM library_items WHERE book_id = ANY($1)
           UNION
           SELECT submitted_by FROM books WHERE id = ANY($1) AND submitted_by IS NOT NULL"#,
        &ids,
    )
    .fetch_all(&mut *transaction)
    .await?;
    for user in concerned.into_iter().filter(|&user| user != admin.id) {
        notify(
            &mut transaction,
            user,
            "catalog_book_taken_down",
            None,
            &book.title,
            Some(&why),
        )
        .await?;
    }
    sqlx::query!(
        "INSERT INTO blocked_files (sha256, title, reason) VALUES ($1, $2, $3)
         ON CONFLICT (sha256) DO UPDATE SET title = $2, reason = $3, blocked_at = now()",
        book.sha256,
        book.title,
        why,
    )
    .execute(&mut *transaction)
    .await?;
    for copy in &copies {
        let entry = Entry {
            event: "taken_down",
            subject: copy.submitted_by.zip(copy.submitter.as_deref()),
            book: Some(copy.id),
            title: &copy.title,
            sha256: &book.sha256,
            reason: Some(&why),
        };
        record(&mut transaction, admin, entry).await?;
    }
    sqlx::query!("DELETE FROM books WHERE id = ANY($1)", &ids)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    drop_file(db, storage, &book.sha256).await;
    Ok(())
}

// Libraries --------------------------------------------------------------------------------------

/// Adds a published book. Someone with their own copy of the file is told, and chooses.
pub async fn add_to_library(
    db: &PgPool,
    user: &CurrentUser,
    id: Uuid,
    even_if_owned: bool,
) -> Result<(), ApiError> {
    let mut transaction = db.begin().await?;
    let book = lock(&mut transaction, id).await?;
    // Admins can open books that aren't published, but nobody can add one.
    if book.status != CatalogStatus::Published {
        return Err(ApiError::not_found());
    }
    if !even_if_owned {
        let mine = sqlx::query_scalar!(
            "SELECT id FROM books WHERE owner_id = $1 AND file_sha256 = $2",
            user.id,
            book.sha256,
        )
        .fetch_optional(&mut *transaction)
        .await?;
        if let Some(mine) = mine {
            return Err(conflict("already_yours").with("book_id", mine.to_string()));
        }
    }
    sqlx::query!(
        "INSERT INTO library_items (user_id, book_id, book_scope)
         SELECT $1, id, scope_id FROM books WHERE id = $2 ON CONFLICT DO NOTHING",
        user.id,
        id,
    )
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(())
}

/// Takes a catalog book out of your library. Your notes and progress on it stay.
pub async fn remove_from_library(
    db: &PgPool,
    storage: &Storage,
    user: &CurrentUser,
    id: Uuid,
) -> Result<(), ApiError> {
    let own = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM books WHERE id = $1 AND owner_id = $2) AS "own!""#,
        id,
        user.id,
    )
    .fetch_one(db)
    .await?;
    if own {
        // A personal book is nowhere but its owner's library: it is deleted instead.
        return Err(conflict("delete_instead"));
    }
    let mut transaction = db.begin().await?;
    let book = lock(&mut transaction, id).await?;
    let done = sqlx::query!(
        "DELETE FROM library_items WHERE user_id = $1 AND book_id = $2",
        user.id,
        id,
    )
    .execute(&mut *transaction)
    .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    let gone = sweep(&mut transaction, id).await?;
    transaction.commit().await?;
    if gone {
        drop_file(db, storage, &book.sha256).await;
    }
    Ok(())
}

// Editions ---------------------------------------------------------------------------------------

/// Locks these catalog books and every other edition of them, with the group each is in. Changes to
/// groups take turns, so that nobody moves a book between groups while they are being locked. The
/// books are locked in order of id, as wherever several are.
async fn lock_editions(
    db: &mut PgConnection,
    ids: &[Uuid],
) -> Result<Vec<(Uuid, Option<Uuid>)>, sqlx::Error> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('editions', 2))")
        .execute(&mut *db)
        .await?;
    let rows = sqlx::query!(
        "SELECT id, edition_group FROM books
         WHERE owner_id IS NULL AND (id = ANY($1) OR edition_group IN (
             SELECT edition_group FROM books WHERE id = ANY($1)
         ))
         ORDER BY id FOR UPDATE",
        ids,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.id, row.edition_group))
        .collect())
}

/// Says that two catalog books are editions, or better scans, of one another.
pub async fn link_editions(
    db: &PgPool,
    admin: &CurrentUser,
    id: Uuid,
    other: Uuid,
) -> Result<(), ApiError> {
    if id == other {
        return Err(ApiError::invalid("invalid_request"));
    }
    let mut transaction = db.begin().await?;
    let rows = lock_editions(&mut transaction, &[id, other]).await?;
    if ![id, other]
        .iter()
        .all(|wanted| rows.iter().any(|(book, _)| book == wanted))
    {
        return Err(ApiError::not_found());
    }
    let groups: Vec<Uuid> = rows.iter().filter_map(|(_, group)| *group).collect();
    let group = groups.first().copied().unwrap_or_else(Uuid::new_v4);
    sqlx::query!(
        "UPDATE books SET edition_group = $1 WHERE id = ANY($2) OR edition_group = ANY($3)",
        group,
        &[id, other],
        &groups,
    )
    .execute(&mut *transaction)
    .await?;
    edited(&mut transaction, admin, id).await?;
    transaction.commit().await?;
    Ok(())
}

pub async fn unlink_edition(db: &PgPool, admin: &CurrentUser, id: Uuid) -> Result<(), ApiError> {
    let mut transaction = db.begin().await?;
    let rows = lock_editions(&mut transaction, &[id]).await?;
    let group = rows
        .iter()
        .find(|(book, _)| *book == id)
        .ok_or_else(ApiError::not_found)?
        .1;
    let Some(group) = group else {
        return Ok(());
    };
    sqlx::query!("UPDATE books SET edition_group = NULL WHERE id = $1", id)
        .execute(&mut *transaction)
        .await?;
    // One book on its own is not a set of editions.
    sqlx::query!(
        "UPDATE books SET edition_group = NULL WHERE edition_group = $1
         AND (SELECT count(*) FROM books WHERE edition_group = $1) = 1",
        group,
    )
    .execute(&mut *transaction)
    .await?;
    edited(&mut transaction, admin, id).await?;
    transaction.commit().await?;
    Ok(())
}
