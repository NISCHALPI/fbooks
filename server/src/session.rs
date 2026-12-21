//! Being signed in: a random value in a cookie, its hash in the database.

use axum::{
    extract::{FromRequestParts, MatchedPath, Request, State},
    http::{Method, request::Parts},
    middleware::Next,
    response::{IntoResponse, Response},
};
use axum_extra::extract::{
    CookieJar,
    cookie::{Cookie, SameSite},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{app::App, error::ApiError, settings::Settings};

/// Everything that can be reached without signing in. Every other route, including ones added
/// later and addresses that don't exist, needs a session. Paths are as written in the routes.
pub const PUBLIC_ROUTES: &[(Method, &str)] = &[
    (Method::GET, "/api/healthz"),
    (Method::GET, "/api/auth/providers"),
    (Method::POST, "/api/auth/test-sign-in"),
    (Method::POST, "/api/auth/logout"),
];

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
    let public = request
        .extensions()
        .get::<MatchedPath>()
        .is_some_and(|path| {
            PUBLIC_ROUTES
                .iter()
                .any(|(m, p)| *m == method && *p == path.as_str())
        });
    if public {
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
    request.extensions_mut().insert(found.user);
    let response = next.run(request).await;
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
    if settings.is_production() {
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
        .secure(settings.is_production())
        .same_site(SameSite::Lax)
        .max_age(lifetime(settings))
        .build()
}

fn lifetime(settings: &Settings) -> time::Duration {
    time::Duration::days(settings.stay_signed_in_days.into())
}

fn hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// Starts a session and returns the value for the cookie.
pub async fn start(app: &App, user_id: Uuid) -> Result<String, sqlx::Error> {
    let token = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>());
    sqlx::query!(
        "INSERT INTO sessions (token_hash, user_id, expires_at) VALUES ($1, $2, $3)",
        hash(&token),
        user_id,
        time::OffsetDateTime::now_utc() + lifetime(&app.settings),
    )
    .execute(&app.db)
    .await?;
    Ok(token)
}

pub async fn end(db: &PgPool, token: &str) -> Result<(), sqlx::Error> {
    sqlx::query!("DELETE FROM sessions WHERE token_hash = $1", hash(token))
        .execute(db)
        .await?;
    Ok(())
}

async fn user_for_token(app: &App, token: &str) -> Result<Option<FoundSession>, sqlx::Error> {
    let now = time::OffsetDateTime::now_utc();
    let token_hash = hash(token);
    let Some(row) = sqlx::query!(
        "SELECT u.id, u.name, u.email, u.role, s.expires_at
         FROM sessions s JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = $1 AND s.expires_at > $2",
        token_hash,
        now,
    )
    .fetch_optional(&app.db)
    .await?
    else {
        return Ok(None);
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
    let owner = row
        .email
        .as_deref()
        .is_some_and(|email| app.settings.is_owner_email(email));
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
    };
    Ok(Some(FoundSession { user, renewed }))
}
