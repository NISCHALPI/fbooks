use std::time::Duration;

use axum::{Json, extract::State, http::StatusCode};
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    app::App,
    error::{ApiError, ErrorBody},
};

#[derive(Serialize, ToSchema)]
pub struct Health {
    status: &'static str,
}

#[utoipa::path(
    get,
    path = "/api/healthz",
    tag = "meta",
    responses((status = OK, body = Health), (status = SERVICE_UNAVAILABLE, body = ErrorBody)),
)]
pub async fn healthz(State(app): State<App>) -> Result<Json<Health>, ApiError> {
    let ping = sqlx::query("SELECT 1").execute(&app.db);
    match tokio::time::timeout(Duration::from_secs(3), ping).await {
        Ok(Ok(_)) => Ok(Json(Health { status: "ok" })),
        outcome => {
            tracing::warn!("health check: database unavailable: {outcome:?}");
            Err(ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "database_unavailable",
            ))
        }
    }
}
