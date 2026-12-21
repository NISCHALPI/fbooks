//! Deleting accounts.
//!
//! A **soft delete** locks someone out of everything but downloading their books, and can be
//! undone until the time is up. Then they are **purged**. A **hard delete** and deleting yourself
//! happen at once. All three end in [`delete`].

use serde::Serialize;
use sqlx::PgConnection;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    accounts::{identity_hash, revoke_invites_of},
    app::App,
    catalog::{self, Actor},
    error::ApiError,
    library::release_file,
    session::{CurrentUser, Role},
    settings::Settings,
};

/// How long someone removed has to download their books.
pub const DOWNLOAD_DAYS: i64 = 7;

/// What someone who was removed is told.
#[derive(Serialize, ToSchema, Clone, Debug)]
pub struct Leaving {
    pub reason: String,
    /// The account is deleted for good from this moment.
    #[serde(with = "time::serde::rfc3339")]
    pub purge_after: OffsetDateTime,
}

/// How much of fbooks an account opens. Owners aren't asked: theirs is always open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Full,
    DownloadOnly,
    None,
}

impl Access {
    /// `purge_after` is set for someone soft deleted. That counts before a suspension: a suspended
    /// person who is removed still gets to download. Once the time is up nothing is open, whether
    /// or not the purge has run.
    pub fn of(suspended: bool, purge_after: Option<OffsetDateTime>, now: OffsetDateTime) -> Self {
        match purge_after {
            Some(end) if now < end => Access::DownloadOnly,
            Some(_) => Access::None,
            None if suspended => Access::None,
            None => Access::Full,
        }
    }
}

/// For what happens on a timer. No account can have this id.
const SYSTEM: Actor<'static> = Actor {
    id: Uuid::nil(),
    name: "fbooks",
};

async fn record_account(
    db: &mut PgConnection,
    event: &str,
    actor: Actor<'_>,
    subject: (Uuid, &str),
    reason: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO history (event, actor_id, actor_name, subject_id, subject_name, reason)
         VALUES ($1, $2, $3, $4, $5, $6)",
        event,
        actor.id,
        actor.name,
        subject.0,
        subject.1,
        reason,
    )
    .execute(db)
    .await?;
    Ok(())
}

// Soft delete ------------------------------------------------------------------------------------

/// The caller has checked that `actor` may do this to someone with the stored role `role`.
pub async fn soft_delete(
    app: &App,
    actor: &CurrentUser,
    id: Uuid,
    role: &str,
    reason: &str,
) -> Result<(), ApiError> {
    let reason = catalog::reason(reason)?;
    let now = OffsetDateTime::now_utc();
    let mut transaction = app.db.begin().await?;
    let name = sqlx::query_scalar!(
        "UPDATE users SET deleted_at = $3, deleted_by = $4, deletion_reason = $5, purge_after = $6
         WHERE id = $1 AND role = $2 AND deleted_at IS NULL
         RETURNING name",
        id,
        role,
        now,
        actor.id,
        reason,
        now + time::Duration::days(DOWNLOAD_DAYS),
    )
    .fetch_optional(&mut *transaction)
    .await?;
    let Some(name) = name else {
        // Already removed, or their role changed since it was checked.
        return Err(catalog::wrong_state());
    };
    revoke_invites_of(&mut transaction, id).await?;
    record_account(
        &mut transaction,
        "account_soft_deleted",
        actor.into(),
        (id, &name),
        Some(&reason),
    )
    .await?;
    transaction.commit().await?;
    Ok(())
}

/// Whoever did it, or an owner, can take it back until the time is up.
pub async fn undo(app: &App, actor: &CurrentUser, id: Uuid, role: &str) -> Result<(), ApiError> {
    let mut transaction = app.db.begin().await?;
    let row = sqlx::query!(
        "SELECT name, role, deleted_by, purge_after FROM users WHERE id = $1 FOR UPDATE",
        id,
    )
    .fetch_optional(&mut *transaction)
    .await?
    .ok_or_else(ApiError::not_found)?;
    let still_open = row
        .purge_after
        .is_some_and(|end| OffsetDateTime::now_utc() < end);
    if !still_open || row.role != role {
        return Err(catalog::wrong_state());
    }
    if actor.role != Role::Owner && row.deleted_by != Some(actor.id) {
        return Err(ApiError::forbidden());
    }
    sqlx::query!(
        "UPDATE users SET deleted_at = NULL, deleted_by = NULL, deletion_reason = NULL,
             purge_after = NULL
         WHERE id = $1",
        id,
    )
    .execute(&mut *transaction)
    .await?;
    record_account(
        &mut transaction,
        "account_deletion_undone",
        actor.into(),
        (id, &row.name),
        None,
    )
    .await?;
    transaction.commit().await?;
    Ok(())
}

/// An address put on the owner list takes back any removal: an owner is never deleted.
pub async fn keep_owners(db: &mut PgConnection, settings: &Settings) -> Result<(), sqlx::Error> {
    let kept = sqlx::query!(
        "UPDATE users SET deleted_at = NULL, deleted_by = NULL, deletion_reason = NULL,
             purge_after = NULL
         WHERE email = ANY($1) AND deleted_at IS NOT NULL
         RETURNING id, name",
        &settings.owner_emails,
    )
    .fetch_all(&mut *db)
    .await?;
    for user in kept {
        record_account(
            db,
            "account_deletion_undone",
            SYSTEM,
            (user.id, &user.name),
            None,
        )
        .await?;
    }
    Ok(())
}

// Deleting for good ------------------------------------------------------------------------------

pub enum How<'a> {
    /// By the person, at once. They may come back with any invite.
    Themselves(&'a CurrentUser),
    /// By an owner, at once. Only an owner's invite lets them back.
    Hard { by: &'a CurrentUser, role: &'a str },
    /// The end of a soft delete. Only an owner's invite lets them back.
    Purge,
}

/// Deletes the account, its personal books, notes and reading history, and withdraws its waiting
/// submissions. Accepted catalog books stay. Returns false if a purge found it wasn't due.
pub async fn delete(app: &App, id: Uuid, how: How<'_>) -> Result<bool, ApiError> {
    let mut transaction = app.db.begin().await?;

    // Every book the deletion touches is locked before the person, the order used everywhere
    // else: whoever acts on one of them (an admin approving, removing or answering, the member
    // submitting) holds the book and then needs the person.
    sqlx::query!(
        "SELECT id FROM books WHERE owner_id = $1 OR submitted_by = $1
         ORDER BY id FOR UPDATE",
        id,
    )
    .fetch_all(&mut *transaction)
    .await?;
    // Held to the end: an upload waits here, and then finds nobody.
    let user = sqlx::query!(
        "SELECT name, email, role, suspended_at, purge_after, deletion_reason FROM users
         WHERE id = $1 FOR UPDATE",
        id,
    )
    .fetch_optional(&mut *transaction)
    .await?;
    let Some(user) = user else {
        return match how {
            How::Purge => Ok(false),
            _ => Err(ApiError::not_found()),
        };
    };

    let (event, actor, blocked) = match how {
        // A suspension or a removal that arrived meanwhile must not be shed this way.
        How::Themselves(_) if user.suspended_at.is_some() || user.purge_after.is_some() => {
            return Err(catalog::wrong_state());
        }
        How::Themselves(me) => ("account_self_deleted", Actor::from(me), false),
        How::Hard { role, .. } if role != user.role => return Err(catalog::wrong_state()),
        How::Hard { by, .. } => ("account_hard_deleted", Actor::from(by), true),
        How::Purge => {
            let due = user
                .purge_after
                .is_some_and(|end| end <= OffsetDateTime::now_utc());
            let owner = user
                .email
                .as_deref()
                .is_some_and(|email| app.settings.is_owner_email(email));
            if !due || owner {
                return Ok(false);
            }
            ("account_purged", SYSTEM, true)
        }
    };

    let files = sqlx::query_scalar!(
        r#"SELECT file_sha256 FROM books
           WHERE owner_id = $1 OR (submitted_by = $1 AND catalog_status = 'pending')"#,
        id,
    )
    .fetch_all(&mut *transaction)
    .await?;

    let waiting = sqlx::query!(
        "DELETE FROM books WHERE submitted_by = $1 AND catalog_status = 'pending'
         RETURNING id, title, file_sha256",
        id,
    )
    .fetch_all(&mut *transaction)
    .await?;
    for book in waiting {
        let entry = catalog::Entry {
            event: "withdrawn",
            subject: Some((id, &user.name)),
            book: Some(book.id),
            title: &book.title,
            sha256: &book.file_sha256,
            reason: None,
        };
        catalog::record(&mut transaction, actor, entry).await?;
    }

    if blocked {
        let linked = sqlx::query!(
            "SELECT provider, provider_user_id FROM sign_in_accounts WHERE user_id = $1",
            id,
        )
        .fetch_all(&mut *transaction)
        .await?;
        let mut hashes: Vec<Vec<u8>> = linked
            .iter()
            .map(|account| identity_hash(&account.provider, &account.provider_user_id))
            .collect();
        hashes.extend(user.email.iter().map(|email| identity_hash("email", email)));
        sqlx::query!(
            "INSERT INTO blocked_people (identity_hash, person_id)
             SELECT unnest($1::bytea[]), $2
             ON CONFLICT (identity_hash) DO UPDATE SET person_id = $2, blocked_at = now()",
            &hashes,
            id,
        )
        .execute(&mut *transaction)
        .await?;
    }

    record_account(
        &mut transaction,
        event,
        actor,
        (id, &user.name),
        user.deletion_reason.as_deref(),
    )
    .await?;
    // Their invites stay as a record of who joined through them, but let nobody else in.
    revoke_invites_of(&mut transaction, id).await?;
    // Everything else of theirs goes with the row.
    sqlx::query!("DELETE FROM users WHERE id = $1", id)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;

    // The account is gone. What fails from here on only wastes space, and the next purge tidies
    // the books.
    for sha256 in files {
        if let Err(error) = release_file(&app.db, &app.storage, &sha256).await {
            tracing::warn!("could not remove a deleted account's file: {error:?}");
        }
    }
    if let Err(error) = catalog::sweep_unheld(&app.db, &app.storage).await {
        tracing::warn!("could not clear removed books nobody has: {error:?}");
    }
    Ok(true)
}

/// Deletes every account whose download time is over. Returns how many.
pub async fn purge_due(app: &App) -> Result<usize, ApiError> {
    let due = sqlx::query_scalar!("SELECT id FROM users WHERE purge_after <= now()")
        .fetch_all(&app.db)
        .await?;
    let mut deleted = 0;
    for id in due {
        // One that fails must not keep the others waiting.
        match delete(app, id, How::Purge).await {
            Ok(true) => deleted += 1,
            Ok(false) => {}
            Err(error) => tracing::error!("could not delete account {id}: {error:?}"),
        }
    }
    catalog::sweep_unheld(&app.db, &app.storage).await?;
    Ok(deleted)
}
