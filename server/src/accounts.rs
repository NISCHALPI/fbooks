//! Turning an identity vouched for by a sign-in provider into an account. Every way of signing in
//! ends here.

use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    app::App,
    deletion::{self, Access},
    security,
    settings::Settings,
};

/// Makes sign-ins take turns, so two can't both create the same account. They are rare.
const SIGN_IN_LOCK: i64 = 0x6662_6f6f_6b73;

pub struct Identity {
    pub provider: &'static str,
    pub provider_user_id: String,
    /// Only an address the provider vouches for. Unverified addresses are never passed in.
    pub verified_email: Option<String>,
    pub name: String,
    pub avatar_url: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    InviteRequired,
    InvalidInvite,
    Suspended,
    /// Removed earlier: only an owner's invite lets them back.
    Removed,
}

impl Refusal {
    pub fn code(self) -> &'static str {
        match self {
            Refusal::InviteRequired => "invite_required",
            Refusal::InvalidInvite => "invalid_invite",
            Refusal::Suspended => "suspended",
            Refusal::Removed => "removed",
        }
    }
}

#[derive(Debug)]
pub enum SignInError {
    Refused(Refusal),
    Database(sqlx::Error),
}

impl From<sqlx::Error> for SignInError {
    fn from(error: sqlx::Error) -> Self {
        SignInError::Database(error)
    }
}

impl From<Refusal> for SignInError {
    fn from(refusal: Refusal) -> Self {
        SignInError::Refused(refusal)
    }
}

/// How someone who was removed is remembered: a hash of `email:<address>` or
/// `<provider>:<user id>`. The address must be lowercased first, or it will never match.
pub fn identity_hash(kind: &str, value: &str) -> Vec<u8> {
    Sha256::digest(format!("{kind}:{value}").as_bytes()).to_vec()
}

/// Stops the links someone made from letting anyone in, themselves under another name included.
pub async fn revoke_invites_of(db: &mut PgConnection, id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE invites SET revoked_at = now() WHERE created_by = $1 AND revoked_at IS NULL",
        id,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Brings stored accounts in line with `FBOOKS_OWNER_EMAILS`, which only changes across a restart,
/// so this runs at start. An owner holds no stored role, so that one taken off the list becomes a
/// member, and links made by someone who is now a plain member stop working.
pub async fn apply_owner_list(db: &PgPool, settings: &Settings) -> Result<(), sqlx::Error> {
    let mut transaction = db.begin().await?;
    sqlx::query!(
        "UPDATE users SET role = 'member' WHERE email = ANY($1)",
        &settings.owner_emails,
    )
    .execute(&mut *transaction)
    .await?;
    sqlx::query!(
        "UPDATE invites SET revoked_at = now()
         WHERE revoked_at IS NULL AND created_by IN (
             SELECT id FROM users
             WHERE role = 'member' AND NOT coalesce(email, '') = ANY($1)
         )",
        &settings.owner_emails,
    )
    .execute(&mut *transaction)
    .await?;
    deletion::keep_owners(&mut transaction, settings).await?;
    transaction.commit().await
}

/// Whether this link would still let someone join.
pub async fn invite_is_usable(app: &App, token: &str) -> Result<bool, sqlx::Error> {
    let usable = sqlx::query_scalar!(
        r#"SELECT EXISTS (
             SELECT 1 FROM invites
             WHERE token_hash = $1 AND uses < max_uses AND revoked_at IS NULL
               AND expires_at > now()
           ) AS "usable!""#,
        security::hash_token(token),
    )
    .fetch_one(&app.db)
    .await?;
    Ok(usable)
}

/// The account this identity opens. A new one needs an invite, unless the address is an owner's.
/// Nothing is changed when the answer is a refusal, so a failed attempt uses up no invite.
pub async fn sign_in(
    app: &App,
    identity: &Identity,
    invite: Option<&str>,
) -> Result<Uuid, SignInError> {
    let email = identity
        .verified_email
        .as_deref()
        .map(|email| email.trim().to_lowercase())
        .filter(|email| !email.is_empty());

    // Dropping the transaction without committing, on any refusal, undoes everything.
    let mut transaction = app.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(SIGN_IN_LOCK)
        .execute(&mut *transaction)
        .await?;

    let user_id = match existing_account(&mut transaction, identity, email.as_deref()).await? {
        Some(user_id) => {
            follow_owner_address(app, &mut transaction, user_id, email.as_deref()).await?;
            let user = sqlx::query!(
                r#"SELECT email, suspended_at IS NOT NULL AS "suspended!", purge_after
                   FROM users WHERE id = $1"#,
                user_id,
            )
            .fetch_one(&mut *transaction)
            .await?;
            let owner = user
                .email
                .as_deref()
                .is_some_and(|email| app.settings.is_owner_email(email));
            // Someone removed can still sign in, to download their books.
            if !owner {
                match Access::of(user.suspended, user.purge_after, OffsetDateTime::now_utc()) {
                    Access::Full | Access::DownloadOnly => {}
                    Access::None if user.purge_after.is_some() => {
                        return Err(Refusal::Removed.into());
                    }
                    Access::None => return Err(Refusal::Suspended.into()),
                }
            }
            user_id
        }
        None => new_account(app, &mut transaction, identity, email.as_deref(), invite).await?,
    };
    transaction.commit().await?;
    Ok(user_id)
}

/// Known from before, by the provider's id or else by the same verified address, which also links
/// the new identity to the account.
async fn existing_account(
    db: &mut PgConnection,
    identity: &Identity,
    email: Option<&str>,
) -> Result<Option<Uuid>, sqlx::Error> {
    let known = sqlx::query_scalar!(
        "SELECT user_id FROM sign_in_accounts WHERE provider = $1 AND provider_user_id = $2",
        identity.provider,
        identity.provider_user_id,
    )
    .fetch_optional(&mut *db)
    .await?;
    if known.is_some() {
        return Ok(known);
    }
    let Some(email) = email else {
        return Ok(None);
    };
    let same_email = sqlx::query_scalar!("SELECT id FROM users WHERE email = $1", email)
        .fetch_optional(&mut *db)
        .await?;
    if let Some(user_id) = same_email {
        link(db, identity, user_id).await?;
    }
    Ok(same_email)
}

/// Someone whose address changed at the provider, and whose new one is on the owner list, is that
/// owner: the account takes the new address. Other changes of address are not followed. One that
/// already belongs to another account stays there.
async fn follow_owner_address(
    app: &App,
    db: &mut PgConnection,
    user_id: Uuid,
    email: Option<&str>,
) -> Result<(), sqlx::Error> {
    let Some(email) = email.filter(|email| app.settings.is_owner_email(email)) else {
        return Ok(());
    };
    // An owner holds no stored role, as in apply_owner_list.
    let changed = sqlx::query!(
        "UPDATE users SET email = $2, role = 'member'
         WHERE id = $1 AND NOT coalesce(email, '') = ANY($3)
           AND NOT EXISTS (SELECT 1 FROM users WHERE email = $2)",
        user_id,
        email,
        &app.settings.owner_emails,
    )
    .execute(&mut *db)
    .await?;
    if changed.rows_affected() > 0 {
        deletion::keep_owners(db, &app.settings).await?;
    }
    Ok(())
}

async fn link(
    db: &mut PgConnection,
    identity: &Identity,
    user_id: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO sign_in_accounts (provider, provider_user_id, user_id) VALUES ($1, $2, $3)",
        identity.provider,
        identity.provider_user_id,
        user_id,
    )
    .execute(db)
    .await?;
    Ok(())
}

async fn new_account(
    app: &App,
    db: &mut PgConnection,
    identity: &Identity,
    email: Option<&str>,
    invite: Option<&str>,
) -> Result<Uuid, SignInError> {
    let owner = email.is_some_and(|email| app.settings.is_owner_email(email));
    let invite = if owner {
        None
    } else {
        let token = invite.ok_or(Refusal::InviteRequired)?;
        // Claiming a use and checking it are one statement, so a single-use link has one winner.
        let claimed = sqlx::query!(
            "UPDATE invites SET uses = uses + 1
             WHERE token_hash = $1 AND uses < max_uses AND revoked_at IS NULL
               AND expires_at > now()
             RETURNING id, created_by, made_by_owner, locked_email",
            security::hash_token(token),
        )
        .fetch_optional(&mut *db)
        .await?
        .ok_or(Refusal::InvalidInvite)?;
        if claimed.locked_email.is_some() && claimed.locked_email.as_deref() != email {
            return Err(Refusal::InvalidInvite.into());
        }
        Some(claimed)
    };

    let mut hashes = vec![identity_hash(identity.provider, &identity.provider_user_id)];
    hashes.extend(email.map(|email| identity_hash("email", email)));
    let removed = sqlx::query_scalar!(
        "SELECT DISTINCT person_id FROM blocked_people WHERE identity_hash = ANY($1)",
        &hashes,
    )
    .fetch_all(&mut *db)
    .await?;
    if !removed.is_empty() {
        if !(owner || invite.as_ref().is_some_and(|invite| invite.made_by_owner)) {
            return Err(Refusal::Removed.into());
        }
        sqlx::query!(
            "DELETE FROM blocked_people WHERE person_id = ANY($1)",
            &removed
        )
        .execute(&mut *db)
        .await?;
    }

    let name = match identity.name.trim() {
        "" => "Reader",
        name => name,
    };
    let user_id = sqlx::query_scalar!(
        "INSERT INTO users (name, email, avatar_url, invited_by) VALUES ($1, $2, $3, $4)
         RETURNING id",
        name,
        email,
        identity.avatar_url,
        invite.as_ref().and_then(|invite| invite.created_by),
    )
    .fetch_one(&mut *db)
    .await?;
    link(db, identity, user_id).await?;
    if let Some(invite) = invite {
        sqlx::query!(
            "INSERT INTO invite_redemptions (invite_id, user_id) VALUES ($1, $2)",
            invite.id,
            user_id,
        )
        .execute(&mut *db)
        .await?;
    }
    Ok(user_id)
}
