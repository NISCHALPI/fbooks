use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
};
use axum_extra::extract::{
    CookieJar, PrivateCookieJar,
    cookie::{Cookie, SameSite},
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    accounts::{self, Identity, SignInError},
    app::App,
    deletion::Leaving,
    error::{ApiError, ErrorBody},
    oauth::{self, Provider},
    rate_limit::Limit,
    security::new_token,
    session::{self, CurrentUser, Role},
    terms,
    visitor::Visitor,
};

/// Remembers one trip to a provider and back.
const ATTEMPT_COOKIE: &str = "fbooks_sign_in";

#[derive(Serialize, Deserialize)]
struct Attempt {
    provider: String,
    state: String,
    verifier: String,
    invite: Option<String>,
}

fn attempt_cookie(app: &App, value: String) -> Cookie<'static> {
    Cookie::build((ATTEMPT_COOKIE, value))
        .path("/api/auth")
        .http_only(true)
        .secure(app.settings.secure_cookies())
        // Strict would keep it from being sent on the way back from the provider.
        .same_site(SameSite::Lax)
        .max_age(time::Duration::minutes(10))
        .build()
}

fn failed(code: &str) -> Redirect {
    Redirect::to(&format!("/login?error={code}"))
}

#[derive(Serialize, ToSchema)]
pub struct Providers {
    /// Sign-in providers that are set up.
    providers: Vec<&'static str>,
    test_sign_in: bool,
}

#[utoipa::path(get, path = "/api/auth/providers", tag = "auth", responses((status = OK, body = Providers)))]
pub async fn providers(State(app): State<App>) -> Json<Providers> {
    Json(Providers {
        providers: Provider::ALL
            .into_iter()
            .filter(|p| p.client(&app.settings).is_some())
            .map(Provider::name)
            .collect(),
        test_sign_in: app.settings.allow_test_sign_in,
    })
}

#[derive(Deserialize, IntoParams)]
pub struct LoginQuery {
    /// The token from an invite link, when joining.
    invite: Option<String>,
}

/// Sends the browser to the provider.
#[utoipa::path(
    get,
    path = "/api/auth/{provider}/login",
    tag = "auth",
    params(("provider" = String, Path), LoginQuery),
    responses((status = SEE_OTHER), (status = NOT_FOUND, body = ErrorBody)),
)]
pub async fn login(
    State(app): State<App>,
    Visitor(visitor): Visitor,
    jar: PrivateCookieJar,
    Path(provider): Path<String>,
    Query(query): Query<LoginQuery>,
) -> Result<Response, ApiError> {
    let provider = Provider::from_name(&provider).ok_or_else(ApiError::not_found)?;
    let client = provider
        .client(&app.settings)
        .ok_or_else(ApiError::not_found)?;
    app.limiter.check(&app.settings, Limit::SignIn, &visitor)?;
    let invite = query.invite.filter(|invite| !invite.is_empty());
    // Say so now, not after the trip to the provider.
    if let Some(invite) = &invite
        && !accounts::invite_is_usable(&app, invite).await?
    {
        return Ok(failed("invalid_invite").into_response());
    }
    let attempt = Attempt {
        provider: provider.name().into(),
        state: new_token(),
        verifier: new_token(),
        invite,
    };
    let url = oauth::authorize_url(
        provider,
        app.endpoints.of(provider),
        &app.settings,
        client,
        &attempt.state,
        &attempt.verifier,
    )
    .map_err(|error| {
        tracing::error!("cannot build the sign-in address: {error:#}");
        ApiError::internal()
    })?;
    let value = serde_json::to_string(&attempt).map_err(|_| ApiError::internal())?;
    Ok((jar.add(attempt_cookie(&app, value)), Redirect::to(&url)).into_response())
}

#[derive(Deserialize, IntoParams)]
pub struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
}

/// Where the provider sends the browser back. Always answers with a redirect.
#[utoipa::path(
    get,
    path = "/api/auth/{provider}/callback",
    tag = "auth",
    params(("provider" = String, Path), CallbackQuery),
    responses((status = SEE_OTHER), (status = NOT_FOUND, body = ErrorBody)),
)]
pub async fn callback(
    State(app): State<App>,
    Visitor(visitor): Visitor,
    jar: CookieJar,
    attempts: PrivateCookieJar,
    Path(provider): Path<String>,
    Query(query): Query<CallbackQuery>,
) -> Result<Response, ApiError> {
    let provider = Provider::from_name(&provider).ok_or_else(ApiError::not_found)?;
    let client = provider
        .client(&app.settings)
        .ok_or_else(ApiError::not_found)?;
    app.limiter.check(&app.settings, Limit::SignIn, &visitor)?;

    let attempt = attempts
        .get(ATTEMPT_COOKIE)
        .and_then(|cookie| serde_json::from_str::<Attempt>(cookie.value()).ok());
    // Used once, however this ends.
    let attempts = attempts.remove(attempt_cookie(&app, String::new()));

    // The state shows that this browser started the sign-in that is now coming back.
    let attempt = attempt.filter(|attempt| {
        attempt.provider == provider.name() && query.state.as_deref() == Some(&attempt.state)
    });
    let (Some(attempt), Some(code)) = (attempt, query.code) else {
        return Ok((attempts, failed("oauth_failed")).into_response());
    };
    let identity = oauth::identity(
        &app.http,
        provider,
        app.endpoints.of(provider),
        &app.settings,
        client,
        &code,
        &attempt.verifier,
    )
    .await;
    let identity = match identity {
        Ok(identity) => identity,
        Err(error) => {
            tracing::warn!("sign-in with {} failed: {error:#}", provider.name());
            return Ok((attempts, failed("oauth_failed")).into_response());
        }
    };
    let user_id = match accounts::sign_in(&app, &identity, attempt.invite.as_deref()).await {
        Ok(user_id) => user_id,
        Err(SignInError::Refused(refusal)) => {
            return Ok((attempts, failed(refusal.code())).into_response());
        }
        Err(SignInError::Database(error)) => return Err(error.into()),
    };
    let token = session::start(&app, user_id).await?;
    let jar = jar.add(session::cookie(&app.settings, token));
    Ok((attempts, jar, Redirect::to("/")).into_response())
}

#[derive(Deserialize, ToSchema)]
pub struct TestSignIn {
    /// Stands for the provider's user id: the same value opens the same account.
    identity: String,
    /// Treated as an address the provider vouched for.
    email: Option<String>,
    name: Option<String>,
    invite: Option<String>,
}

/// Only for development and the browser tests: signs in as anyone, without a provider. The same
/// rules about invites and suspension apply.
#[utoipa::path(
    post,
    path = "/api/auth/test-sign-in",
    tag = "auth",
    request_body = TestSignIn,
    responses(
        (status = NO_CONTENT),
        (status = FORBIDDEN, body = ErrorBody, description = "An invite is needed, or the account is locked"),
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
    let subject = body.identity.trim();
    if subject.is_empty() {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_request",
        ));
    }
    let identity = Identity {
        provider: "test",
        provider_user_id: subject.into(),
        verified_email: body.email,
        name: body
            .name
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| subject.into()),
        avatar_url: None,
    };
    let invite = body.invite.as_deref().filter(|invite| !invite.is_empty());
    let user_id = match accounts::sign_in(&app, &identity, invite).await {
        Ok(user_id) => user_id,
        Err(SignInError::Refused(refusal)) => {
            return Err(ApiError::new(StatusCode::FORBIDDEN, refusal.code()));
        }
        Err(SignInError::Database(error)) => return Err(error.into()),
    };
    let token = session::start(&app, user_id).await?;
    Ok((
        jar.add(session::cookie(&app.settings, token)),
        StatusCode::NO_CONTENT,
    ))
}

#[derive(Serialize, ToSchema)]
pub struct Me {
    id: Uuid,
    name: String,
    email: Option<String>,
    role: Role,
    /// False until the current terms are agreed to; nothing else works before that.
    terms_accepted: bool,
    /// Set for someone who was removed: all they can do is download their books.
    leaving: Option<Leaving>,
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
        terms_accepted: user.terms_accepted,
        leaving: user.leaving,
    })
}

#[derive(Serialize, ToSchema)]
pub struct Terms {
    version: i32,
    /// Headings start with `## `, list entries with `- `.
    text: &'static str,
}

#[utoipa::path(get, path = "/api/terms", tag = "auth", responses((status = OK, body = Terms)))]
pub async fn terms_text() -> Json<Terms> {
    Json(Terms {
        version: terms::VERSION,
        text: terms::TEXT,
    })
}

#[derive(Deserialize, ToSchema)]
pub struct AcceptTerms {
    /// The version that was shown.
    version: i32,
}

#[utoipa::path(
    post,
    path = "/api/auth/accept-terms",
    tag = "auth",
    request_body = AcceptTerms,
    responses((status = NO_CONTENT), (status = CONFLICT, body = ErrorBody)),
)]
pub async fn accept_terms(
    State(app): State<App>,
    user: CurrentUser,
    Json(body): Json<AcceptTerms>,
) -> Result<StatusCode, ApiError> {
    // A page left open from before a change must not agree to text it never showed.
    if body.version != terms::VERSION {
        return Err(ApiError::new(StatusCode::CONFLICT, "terms_changed"));
    }
    sqlx::query!(
        "UPDATE users SET terms_version = $2, terms_accepted_at = now() WHERE id = $1",
        user.id,
        terms::VERSION,
    )
    .execute(&app.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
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
