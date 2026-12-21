//! Refuses changes asked for by another website. Browsers send `Origin` (or at least `Referer`) on
//! such requests, so another site can never show ours. Only requests that carry the sign-in cookie
//! matter: without it there is nothing to borrow.

use axum::{
    extract::{Request, State},
    http::{HeaderMap, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use axum_extra::extract::CookieJar;
use url::Url;

use crate::{app::App, error::ApiError, session};

pub async fn refuse_cross_site(State(app): State<App>, request: Request, next: Next) -> Response {
    let changes_something = !matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    );
    let signed_in = CookieJar::from_headers(request.headers())
        .get(session::cookie_name(&app.settings))
        .is_some();
    if changes_something && signed_in {
        let ours =
            origin_of(request.headers()).is_some_and(|origin| app.settings.allows_origin(&origin));
        if !ours {
            return ApiError::new(StatusCode::FORBIDDEN, "cross_site_blocked").into_response();
        }
    }
    next.run(request).await
}

fn origin_of(headers: &HeaderMap) -> Option<String> {
    let address = headers
        .get(header::ORIGIN)
        .or_else(|| headers.get(header::REFERER))?
        .to_str()
        .ok()?;
    Some(Url::parse(address).ok()?.origin().ascii_serialization())
}
