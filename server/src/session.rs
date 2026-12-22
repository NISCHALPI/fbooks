//! Being signed in: a random value in a cookie, its hash in the database.

use axum::{
    extract::{FromRequestParts, MatchedPath, Request, State},
    http::{Method, StatusCode, request::Parts},
    middleware::Next,
    response::{IntoResponse, Response},
};
use axum_extra::extract::{
    CookieJar,
    cookie::{Cookie, SameSite},
};
use serde::Serialize;
use sqlx::PgPool;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    app::App,
    deletion::{Access, Leaving},
    error::ApiError,
    security::{hash_token, new_token},
    settings::Settings,
    terms,
};

/// Everything that can be reached without signing in. Every other route, including ones added
/// later and addresses that don't exist, needs a session. Paths are as written in the routes.
pub const PUBLIC_ROUTES: &[(Method, &str)] = &[
    (Method::GET, "/api/healthz"),
    (Method::GET, "/api/auth/providers"),
    (Method::POST, "/api/auth/test-sign-in"),
    (Method::POST, "/api/auth/logout"),
    (Method::GET, "/api/auth/{provider}/login"),
    (Method::GET, "/api/auth/{provider}/callback"),
    (Method::GET, "/api/invites/{token}"),
    (Method::GET, "/api/terms"),
];

/// All that someone signed in can do before agreeing to the terms.
pub const ALLOWED_BEFORE_TERMS: &[(Method, &str)] = &[
    (Method::GET, "/api/auth/me"),
    (Method::POST, "/api/auth/accept-terms"),
    // Someone who declines can still take their books and go.
    (Method::GET, "/api/account/download"),
    (Method::GET, "/api/account/download/check"),
    (Method::DELETE, "/api/account"),
];

/// All that someone whose account is being deleted can do: take their books.
pub const ALLOWED_WHEN_LEAVING: &[(Method, &str)] = &[
    (Method::GET, "/api/auth/me"),
    (Method::GET, "/api/account/download"),
    (Method::GET, "/api/account/download/check"),
];

/// Every route under this is for admins and the owner.
const ADMIN_PREFIX: &str = "/api/admin/";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Owner,
    Admin,
    Member,
}

/// The signed-in person. Handlers ask for this by naming it as an argument.
#[derive(Clone, Debug)]
pub struct CurrentUser {
    pub id: Uuid,
    pub name: String,
    pub email: Option<String>,
    pub role: Role,
    /// Whether they agreed to the current terms.
    pub terms_accepted: bool,
    /// Set for someone who was removed and may only download.
    pub leaving: Option<Leaving>,
}

impl<S: Send + Sync> FromRequestParts<S> for CurrentUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, ApiError> {
        parts
            .extensions
            .get::<CurrentUser>()
            .cloned()
            .ok_or_else(ApiError::not_signed_in)
    }
}

pub async fn require_sign_in(State(app): State<App>, mut request: Request, next: Next) -> Response {
    // HEAD is answered by the GET route.
    let method = match request.method() {
        &Method::HEAD => Method::GET,
        other => other.clone(),
    };
    // Empty for an address that doesn't exist.
    let path = request
        .extensions()
        .get::<MatchedPath>()
        .map(|path| path.as_str().to_owned())
        .unwrap_or_default();
    let listed = |routes: &[(Method, &str)]| routes.iter().any(|(m, p)| *m == method && *p == path);
    if listed(PUBLIC_ROUTES) {
        return next.run(request).await;
    }
    let jar = CookieJar::from_headers(request.headers());
    let Some(token) = jar
        .get(cookie_name(&app.settings))
        .map(|cookie| cookie.value().to_owned())
    else {
        return ApiError::not_signed_in().into_response();
    };
    let found = match user_for_token(&app, &token).await {
        Ok(Some(found)) => found,
        Ok(None) => return ApiError::not_signed_in().into_response(),
        Err(error) => return ApiError::from(error).into_response(),
    };
    let leaving = found.user.leaving.is_some();
    let refusal = if leaving {
        (!listed(ALLOWED_WHEN_LEAVING)).then_some("account_leaving")
    } else if !found.user.terms_accepted && !listed(ALLOWED_BEFORE_TERMS) {
        Some("terms_not_accepted")
    } else if path.starts_with(ADMIN_PREFIX) && found.user.role == Role::Member {
        Some("forbidden")
    } else {
        None
    };
    let response = match refusal {
        Some(code) => ApiError::new(StatusCode::FORBIDDEN, code).into_response(),
        None => {
            request.extensions_mut().insert(found.user);
            next.run(request).await
        }
    };
    if found.renewed {
        // The browser drops the cookie at its own expiry date, so that has to move too.
        return (jar.add(cookie(&app.settings, token)), response).into_response();
    }
    response
}

struct FoundSession {
    user: CurrentUser,
    renewed: bool,
}

pub fn cookie_name(settings: &Settings) -> &'static str {
    if settings.secure_cookies() {
        // The prefix makes the browser refuse to let another host on the domain set it.
        "__Host-fbooks_session"
    } else {
        "fbooks_session"
    }
}

/// The cookie that signs someone in; also the shape needed to remove it again.
pub fn cookie(settings: &Settings, token: String) -> Cookie<'static> {
    Cookie::build((cookie_name(settings), token))
        .path("/")
        .http_only(true)
        .secure(settings.secure_cookies())
        .same_site(SameSite::Lax)
        .max_age(lifetime(settings))
        .build()
}

fn lifetime(settings: &Settings) -> time::Duration {
    time::Duration::days(settings.stay_signed_in_days.into())
}

/// Starts a session and returns the value for the cookie.
pub async fn start(app: &App, user_id: Uuid) -> Result<String, sqlx::Error> {
    let token = new_token();
    sqlx::query!(
        "INSERT INTO sessions (token_hash, user_id, expires_at) VALUES ($1, $2, $3)",
        hash_token(&token),
        user_id,
        time::OffsetDateTime::now_utc() + lifetime(&app.settings),
    )
    .execute(&app.db)
    .await?;
    Ok(token)
}

pub async fn end(db: &PgPool, token: &str) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "DELETE FROM sessions WHERE token_hash = $1",
        hash_token(token)
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Forgets sessions that ran out. They stopped working by themselves.
pub async fn delete_expired(db: &PgPool) -> Result<u64, sqlx::Error> {
    let done = sqlx::query!("DELETE FROM sessions WHERE expires_at <= now()")
        .execute(db)
        .await?;
    Ok(done.rows_affected())
}

async fn user_for_token(app: &App, token: &str) -> Result<Option<FoundSession>, sqlx::Error> {
    let now = time::OffsetDateTime::now_utc();
    let token_hash = hash_token(token);
    let Some(row) = sqlx::query!(
        r#"SELECT u.id, u.name, u.email, u.role, s.expires_at, u.terms_version,
                  u.suspended_at IS NOT NULL AS "suspended!", u.purge_after, u.deletion_reason
         FROM sessions s JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = $1 AND s.expires_at > $2"#,
        token_hash,
        now,
    )
    .fetch_optional(&app.db)
    .await?
    else {
        return Ok(None);
    };
    let owner = row
        .email
        .as_deref()
        .is_some_and(|email| app.settings.is_owner_email(email));
    // Nobody can suspend or delete an owner, so one is never locked out.
    let access = if owner {
        Access::Full
    } else {
        Access::of(row.suspended, row.purge_after, now)
    };
    let leaving = match access {
        Access::None => return Ok(None),
        Access::Full => None,
        Access::DownloadOnly => {
            row.purge_after
                .zip(row.deletion_reason)
                .map(|(purge_after, reason)| Leaving {
                    reason,
                    purge_after,
                })
        }
    };
    // Using a session past its halfway point renews it.
    let lifetime = lifetime(&app.settings);
    let renewed = row.expires_at - now < lifetime / 2;
    if renewed {
        sqlx::query!(
            "UPDATE sessions SET expires_at = $2 WHERE token_hash = $1",
            token_hash,
            now + lifetime,
        )
        .execute(&app.db)
        .await?;
    }
    let role = match row.role.as_str() {
        _ if owner => Role::Owner,
        "admin" => Role::Admin,
        _ => Role::Member,
    };
    let user = CurrentUser {
        id: row.id,
        name: row.name,
        email: row.email,
        role,
        terms_accepted: row.terms_version == Some(terms::VERSION),
        leaving,
    };
    Ok(Some(FoundSession { user, renewed }))
}
