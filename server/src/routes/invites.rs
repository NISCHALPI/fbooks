use axum::{
    Json,
    extract::{Path, State},
};
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    accounts,
    app::App,
    error::{ApiError, ErrorBody},
    rate_limit::Limit,
    visitor::Visitor,
};

#[derive(Serialize, ToSchema)]
pub struct InviteCheck {
    valid: bool,
}

/// The invite page asks this before offering to sign in.
#[utoipa::path(
    get,
    path = "/api/invites/{token}",
    tag = "invites",
    params(("token" = String, Path)),
    responses((status = OK, body = InviteCheck), (status = TOO_MANY_REQUESTS, body = ErrorBody)),
)]
pub async fn check(
    State(app): State<App>,
    Visitor(visitor): Visitor,
    Path(token): Path<String>,
) -> Result<Json<InviteCheck>, ApiError> {
    app.limiter.check(&app.settings, Limit::SignIn, &visitor)?;
    let valid = accounts::invite_is_usable(&app, &token).await?;
    Ok(Json(InviteCheck { valid }))
}
