use axum::{Json, extract::State, http::StatusCode};
use axum_extra::extract::CookieJar;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    accounts::{self, Identity},
    app::App,
    error::{ApiError, ErrorBody},
    rate_limit::Limit,
    session::{self, CurrentUser, Role},
    visitor::Visitor,
};

#[derive(Serialize, ToSchema)]
pub struct Providers {
    /// Sign-in providers that are set up.
    providers: Vec<&'static str>,
    test_sign_in: bool,
}

#[utoipa::path(get, path = "/api/auth/providers", tag = "auth", responses((status = OK, body = Providers)))]
pub async fn providers(State(app): State<App>) -> Json<Providers> {
    // GitHub and Google sign-in arrive with accounts; until then nothing is listed.
    Json(Providers {
        providers: Vec::new(),
        test_sign_in: app.settings.allow_test_sign_in,
    })
}

#[derive(Deserialize, ToSchema)]
pub struct TestSignIn {
    /// Stands for the provider's user id: the same value opens the same account.
    identity: String,
    /// Treated as an address the provider vouched for.
    email: Option<String>,
    name: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct Me {
    id: Uuid,
    name: String,
    email: Option<String>,
    role: Role,
}

/// Only for development and the browser tests: signs in as anyone, without a provider.
#[utoipa::path(
    post,
    path = "/api/auth/test-sign-in",
    tag = "auth",
    request_body = TestSignIn,
    responses(
        (status = NO_CONTENT),
        (status = NOT_FOUND, body = ErrorBody, description = "Test sign-in is off"),
        (status = TOO_MANY_REQUESTS, body = ErrorBody),
    ),
)]
pub async fn test_sign_in(
    State(app): State<App>,
    Visitor(visitor): Visitor,
    jar: CookieJar,
    Json(body): Json<TestSignIn>,
) -> Result<(CookieJar, StatusCode), ApiError> {
    if !app.settings.allow_test_sign_in {
        return Err(ApiError::not_found());
    }
    app.limiter.check(&app.settings, Limit::SignIn, &visitor)?;
    let identity = body.identity.trim();
    if identity.is_empty() {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_request",
        ));
    }
    let user_id = accounts::sign_in(
        &app.db,
        &Identity {
            provider: "test",
            provider_user_id: identity,
            verified_email: body.email.as_deref(),
            name: body
                .name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or(identity),
        },
    )
    .await?;
    let token = session::start(&app, user_id).await?;
    Ok((
        jar.add(session::cookie(&app.settings, token)),
        StatusCode::NO_CONTENT,
    ))
}

#[utoipa::path(
    get,
    path = "/api/auth/me",
    tag = "auth",
    responses((status = OK, body = Me), (status = UNAUTHORIZED, body = ErrorBody)),
)]
pub async fn me(user: CurrentUser) -> Json<Me> {
    Json(Me {
        id: user.id,
        name: user.name,
        email: user.email,
        role: user.role,
    })
}

#[utoipa::path(post, path = "/api/auth/logout", tag = "auth", responses((status = NO_CONTENT)))]
pub async fn logout(
    State(app): State<App>,
    jar: CookieJar,
) -> Result<(CookieJar, StatusCode), ApiError> {
    if let Some(cookie) = jar.get(session::cookie_name(&app.settings)) {
        session::end(&app.db, cookie.value()).await?;
    }
    let removal = session::cookie(&app.settings, String::new());
    Ok((jar.remove(removal), StatusCode::NO_CONTENT))
}
