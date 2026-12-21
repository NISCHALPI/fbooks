//! Turning an identity vouched for by a sign-in provider into an account.
//! Invites, suspension and linking a second provider come with accounts (phase 3).

use sqlx::PgPool;
use uuid::Uuid;

pub struct Identity<'a> {
    pub provider: &'a str,
    pub provider_user_id: &'a str,
    /// Only an address the provider vouches for. Unverified addresses are never passed in.
    pub verified_email: Option<&'a str>,
    pub name: &'a str,
}

/// The account this identity opens, created on first use.
pub async fn sign_in(db: &PgPool, identity: &Identity<'_>) -> Result<Uuid, sqlx::Error> {
    let mut transaction = db.begin().await?;
    let known = sqlx::query_scalar!(
        "SELECT user_id FROM sign_in_accounts WHERE provider = $1 AND provider_user_id = $2",
        identity.provider,
        identity.provider_user_id,
    )
    .fetch_optional(&mut *transaction)
    .await?;
    if let Some(user_id) = known {
        return Ok(user_id);
    }
    // An address already in use is left out rather than handed to a second account.
    let user_id = sqlx::query_scalar!(
        "INSERT INTO users (name, email)
         SELECT $1, CASE WHEN EXISTS (SELECT 1 FROM users WHERE email = lower($2))
                         THEN NULL ELSE lower($2) END
         RETURNING id",
        identity.name,
        identity.verified_email,
    )
    .fetch_one(&mut *transaction)
    .await?;
    sqlx::query!(
        "INSERT INTO sign_in_accounts (provider, provider_user_id, user_id) VALUES ($1, $2, $3)",
        identity.provider,
        identity.provider_user_id,
        user_id,
    )
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(user_id)
}
