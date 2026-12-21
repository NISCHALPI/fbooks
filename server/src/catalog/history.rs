//! Who did what to the catalog (#11). Rows are only ever added.

use sqlx::PgConnection;
use uuid::Uuid;

use crate::session::CurrentUser;

/// Who is written down as having done it.
#[derive(Clone, Copy)]
pub struct Actor<'a> {
    pub id: Uuid,
    pub name: &'a str,
}

impl<'a> From<&'a CurrentUser> for Actor<'a> {
    fn from(user: &'a CurrentUser) -> Self {
        Actor {
            id: user.id,
            name: &user.name,
        }
    }
}

pub struct Entry<'a> {
    pub event: &'a str,
    /// Whose submission, book or account it was done to, with the name they had.
    pub subject: Option<(Uuid, &'a str)>,
    pub book: Option<Uuid>,
    pub title: &'a str,
    pub sha256: &'a [u8],
    pub reason: Option<&'a str>,
}

pub async fn record<'a>(
    db: &mut PgConnection,
    actor: impl Into<Actor<'a>>,
    entry: Entry<'_>,
) -> Result<(), sqlx::Error> {
    let actor = actor.into();
    sqlx::query!(
        "INSERT INTO history (event, actor_id, actor_name, subject_id, subject_name, book_id,
             book_title, file_sha256, reason, confirmed_may_share)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9,
             CASE WHEN $1 = 'submitted' THEN true END)",
        entry.event,
        actor.id,
        actor.name,
        entry.subject.map(|(id, _)| id),
        entry.subject.map(|(_, name)| name),
        entry.book,
        entry.title,
        entry.sha256,
        entry.reason,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// A change to a catalog book's details.
pub async fn edited(
    db: &mut PgConnection,
    actor: &CurrentUser,
    book: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO history (event, actor_id, actor_name, book_id, book_title, file_sha256)
         SELECT 'details_edited', $1, $2, id, title, file_sha256 FROM books WHERE id = $3",
        actor.id,
        actor.name,
        book,
    )
    .execute(db)
    .await?;
    Ok(())
}
