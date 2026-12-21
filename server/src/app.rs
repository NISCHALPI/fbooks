//! Puts the routes and the protections around them together.

use std::{any::Any, sync::Arc};

use axum::{
    Router,
    extract::DefaultBodyLimit,
    http::{HeaderName, HeaderValue},
    middleware::{from_fn, from_fn_with_state},
    response::{IntoResponse, Response},
};
use sqlx::PgPool;
use tower_http::catch_panic::CatchPanicLayer;
use utoipa::OpenApi;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    cross_site::refuse_cross_site,
    error::{ApiError, one_error_format},
    rate_limit::RateLimiter,
    routes::{auth, health},
    session::require_sign_in,
    settings::Settings,
};

/// Enough for any JSON we accept. Uploads get their own limit.
const MAX_BODY_BYTES: usize = 1024 * 1024;

/// What every request handler can reach.
#[derive(Clone)]
pub struct App {
    pub settings: Arc<Settings>,
    pub db: PgPool,
    pub limiter: Arc<RateLimiter>,
}

impl App {
    pub fn new(settings: Settings, db: PgPool) -> Self {
        Self {
            settings: Arc::new(settings),
            db,
            limiter: Arc::default(),
        }
    }
}

#[derive(OpenApi)]
#[openapi(info(title = "fbooks"))]
struct Description;

/// Each route is registered once, and that one line also puts it in the API description.
fn api() -> OpenApiRouter<App> {
    OpenApiRouter::with_openapi(Description::openapi())
        .routes(routes!(health::healthz))
        .routes(routes!(auth::providers))
        .routes(routes!(auth::test_sign_in))
        .routes(routes!(auth::me))
        .routes(routes!(auth::logout))
}

/// The API description the frontend's types are generated from.
pub fn openapi() -> utoipa::openapi::OpenApi {
    api().into_openapi()
}

pub fn router(app: App) -> Router {
    let (router, _) = api().split_for_parts();
    protect(app.clone(), router).with_state(app)
}

/// The last layer added is the first to see a request.
pub fn protect(app: App, router: Router<App>) -> Router<App> {
    router
        .fallback(|| async { ApiError::not_found() })
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(from_fn_with_state(app.clone(), require_sign_in))
        .layer(from_fn_with_state(app, refuse_cross_site))
        .layer(CatchPanicLayer::custom(panicked))
        .layer(from_fn(one_error_format))
        .layer(axum::middleware::map_response(no_indexing))
}

fn panicked(_: Box<dyn Any + Send + 'static>) -> Response {
    ApiError::internal().into_response()
}

async fn no_indexing(mut response: Response) -> Response {
    response.headers_mut().insert(
        HeaderName::from_static("x-robots-tag"),
        HeaderValue::from_static("noindex, nofollow"),
    );
    response
}
