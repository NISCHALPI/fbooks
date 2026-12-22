//! Your own account: taking your books with you, and deleting it.

use axum::{
    body::Body,
    extract::{Request, State},
    http::{HeaderValue, StatusCode, header},
    response::Response,
};
use axum_extra::extract::CookieJar;
use http_body_util::BodyExt;
use tower_http::services::ServeFile;

use crate::{
    app::App,
    deletion::{self, How},
    error::{ApiError, ErrorBody},
    export,
    session::{self, CurrentUser, Role},
};

/// A zip of your personal books, with your notes and bookmarks.
#[utoipa::path(
    get,
    operation_id = "download_my_books",
    path = "/api/account/download",
    tag = "account",
    responses(
        (status = OK, content_type = "application/zip", body = Vec<u8>),
        (status = TOO_MANY_REQUESTS, body = ErrorBody),
        (status = INSUFFICIENT_STORAGE, body = ErrorBody),
    ),
)]
pub async fn download(State(app): State<App>, user: CurrentUser) -> Result<Response, ApiError> {
    let (zip, slot) = export::build(&app, user.id).await?;
    // Asked for without the browser's headers: a new zip is built each time, so a part of one
    // must never be joined to a part of another.
    let mut response = ServeFile::new(zip.path())
        .try_call(Request::new(Body::empty()))
        .await?
        // Their turn ends when the sending does, finished or given up.
        .map(|body| {
            Body::new(body.map_frame(move |frame| {
                let _held = &slot;
                frame
            }))
        });
    // The file is open now, so it can lose its name: it goes when the sending ends.
    drop(zip);
    let headers = response.headers_mut();
    headers.remove(header::ACCEPT_RANGES);
    headers.remove(header::LAST_MODIFIED);
    for (name, value) in [
        (header::CONTENT_TYPE, "application/zip"),
        (
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"fbooks.zip\"",
        ),
        (header::CACHE_CONTROL, "no-store"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    Ok(response)
}

/// Whether the download would start now. A browser that is refused one doesn't show why, so the page
/// asks first.
#[utoipa::path(
    get,
    operation_id = "check_my_download",
    path = "/api/account/download/check",
    tag = "account",
    responses(
        (status = NO_CONTENT),
        (status = TOO_MANY_REQUESTS, body = ErrorBody),
        (status = INSUFFICIENT_STORAGE, body = ErrorBody),
    ),
)]
pub async fn check_download(
    State(app): State<App>,
    user: CurrentUser,
) -> Result<StatusCode, ApiError> {
    export::check(&app, user.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes your account and personal books at once. An owner can't: they leave the owner list
/// first.
#[utoipa::path(
    delete,
    operation_id = "delete_my_account",
    path = "/api/account",
    tag = "account",
    responses((status = NO_CONTENT), (status = FORBIDDEN, body = ErrorBody)),
)]
pub async fn delete(
    State(app): State<App>,
    user: CurrentUser,
    jar: CookieJar,
) -> Result<(CookieJar, StatusCode), ApiError> {
    if user.role == Role::Owner {
        return Err(ApiError::forbidden());
    }
    deletion::delete(&app, user.id, How::Themselves(&user)).await?;
    let removal = session::cookie(&app.settings, String::new());
    Ok((jar.remove(removal), StatusCode::NO_CONTENT))
}
