//! Puts the routes and the protections around them together.

use std::{any::Any, sync::Arc};

use axum::{
    Router,
    extract::{DefaultBodyLimit, FromRef},
    http::{HeaderName, HeaderValue},
    middleware::{from_fn, from_fn_with_state},
    response::{IntoResponse, Response},
};
use axum_extra::extract::cookie::Key;
use reqwest::Client;
use sqlx::PgPool;
use tokio::sync::Semaphore;
use tower_http::catch_panic::CatchPanicLayer;
use utoipa::OpenApi;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    cross_site::refuse_cross_site,
    error::{ApiError, one_error_format},
    library::ingest::Slots,
    lookup::LookupEndpoints,
    oauth::{self, AllEndpoints},
    rate_limit::RateLimiter,
    routes::{account, admin, auth, books, catalog, health, invites, moderation, reading, tags},
    session::require_sign_in,
    settings::Settings,
    storage::Storage,
};

/// Enough for any JSON we accept. Uploads get their own limit.
const MAX_BODY_BYTES: usize = 1024 * 1024;
/// Reading a file's details is the CPU-heavy part of an upload, so only this many at a time.
const MAX_PARALLEL_EXTRACTIONS: usize = 2;
/// Uploads one member can have arriving at once, so nobody fills the disk with half-sent files.
/// The page sends two.
const MAX_UPLOADS_AT_ONCE: u32 = 4;
/// Zips of someone's books take disk space and time to build.
const MAX_PARALLEL_DOWNLOADS: usize = 2;

/// What every request handler can reach.
#[derive(Clone)]
pub struct App {
    pub settings: Arc<Settings>,
    pub db: PgPool,
    pub limiter: Arc<RateLimiter>,
    pub http: Client,
    pub endpoints: Arc<AllEndpoints>,
    /// Where book details are looked up.
    pub lookup: Arc<LookupEndpoints>,
    /// Encrypts the cookie that lives only while someone is signing in.
    pub cookie_key: Key,
    pub storage: Storage,
    pub extraction: Arc<Semaphore>,
    pub uploading: Slots,
    /// Who is having a zip of their books built, and how many are being built in all.
    pub downloading: Slots,
    pub zipping: Arc<Semaphore>,
}

impl FromRef<App> for Key {
    fn from_ref(app: &App) -> Key {
        app.cookie_key.clone()
    }
}

impl App {
    pub fn new(settings: Settings, db: PgPool) -> Self {
        // Settings made sure the secret is long enough for this.
        let cookie_key = Key::derive_from(settings.sign_in_cookie_secret.as_bytes());
        let storage = Storage::new(
            settings.file_storage_dir.clone(),
            settings.min_free_disk_mb.saturating_mul(1024 * 1024),
        );
        Self {
            storage,
            extraction: Arc::new(Semaphore::new(MAX_PARALLEL_EXTRACTIONS)),
            uploading: Slots::new(MAX_UPLOADS_AT_ONCE, "too_many_uploads_at_once"),
            downloading: Slots::new(1, "download_in_progress"),
            zipping: Arc::new(Semaphore::new(MAX_PARALLEL_DOWNLOADS)),
            settings: Arc::new(settings),
            db,
            limiter: Arc::default(),
            http: oauth::http_client(),
            endpoints: Arc::default(),
            lookup: Arc::default(),
            cookie_key,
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
        .routes(routes!(auth::login))
        .routes(routes!(auth::callback))
        .routes(routes!(auth::test_sign_in))
        .routes(routes!(auth::me))
        .routes(routes!(auth::terms_text))
        .routes(routes!(auth::accept_terms))
        .routes(routes!(auth::logout))
        .routes(routes!(invites::check))
        .routes(routes!(admin::create_invite, admin::list_invites))
        .routes(routes!(admin::revoke_invite))
        .routes(routes!(admin::list_members))
        .routes(routes!(admin::suspend))
        .routes(routes!(admin::unsuspend))
        .routes(routes!(admin::set_role))
        .routes(routes!(admin::set_upload_limit))
        .routes(routes!(admin::remove_member))
        .routes(routes!(admin::undo_removal))
        .routes(routes!(admin::delete_member))
        .routes(routes!(account::download))
        .routes(routes!(account::check_download))
        .routes(routes!(account::delete))
        .routes(routes!(admin::storage, admin::set_default_limit))
        .routes(routes!(books::list, books::upload))
        .routes(routes!(books::details, books::edit, books::delete))
        .routes(routes!(books::file))
        .routes(routes!(books::cover))
        .routes(routes!(books::types))
        .routes(routes!(books::set_type))
        .routes(routes!(books::my_storage))
        .routes(routes!(reading::get_progress, reading::put_progress))
        .routes(routes!(
            reading::list_annotations,
            reading::create_annotation
        ))
        .routes(routes!(reading::change_annotation))
        .routes(routes!(reading::kept_notes))
        .routes(routes!(reading::delete_note))
        .routes(routes!(reading::start_session))
        .routes(routes!(reading::save_session))
        .routes(routes!(reading::stats))
        .routes(routes!(tags::list, tags::create))
        .routes(routes!(tags::change, tags::delete))
        .routes(routes!(tags::merge))
        .routes(routes!(tags::set_on_book))
        .routes(routes!(catalog::browse))
        .routes(routes!(catalog::catalog_shelves))
        .routes(routes!(catalog::types))
        .routes(routes!(
            catalog::add_to_library,
            catalog::remove_from_library
        ))
        .routes(routes!(catalog::submit))
        .routes(routes!(catalog::my_submissions))
        .routes(routes!(catalog::withdraw))
        .routes(routes!(catalog::request_removal))
        .routes(routes!(catalog::report))
        .routes(routes!(catalog::lookup_details))
        .routes(routes!(catalog::notices))
        .routes(routes!(catalog::read_notices))
        .routes(routes!(moderation::review_queue))
        .routes(routes!(moderation::approve))
        .routes(routes!(moderation::reject))
        .routes(routes!(moderation::remove))
        .routes(routes!(moderation::restore))
        .routes(routes!(moderation::take_down))
        .routes(routes!(moderation::set_tags))
        .routes(routes!(moderation::set_downloads))
        .routes(routes!(
            moderation::link_edition,
            moderation::unlink_edition
        ))
        .routes(routes!(moderation::removed_books))
        .routes(routes!(moderation::reports))
        .routes(routes!(moderation::dismiss_report))
        .routes(routes!(moderation::removal_requests))
        .routes(routes!(moderation::approve_removal))
        .routes(routes!(moderation::refuse_removal))
        .routes(routes!(moderation::history))
        .routes(routes!(moderation::member_titles))
        .routes(routes!(moderation::remove_member_book))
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
