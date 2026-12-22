//! The one shape every error has: `{"code": "...", ...details}`. The frontend turns codes into
//! sentences.

use axum::{
    Json,
    extract::Request,
    http::{HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use serde_json::{Map, Value};
use utoipa::ToSchema;

/// How errors look in the API description.
#[derive(Serialize, ToSchema)]
pub struct ErrorBody {
    pub code: String,
}

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    /// More about this error, such as the limit that was passed.
    pub details: Map<String, Value>,
    pub retry_after_seconds: Option<u64>,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str) -> Self {
        Self {
            status,
            code,
            details: Map::new(),
            retry_after_seconds: None,
        }
    }

    /// Adds something the frontend can use, such as the limit that was passed.
    pub fn with(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.details.insert(name.to_owned(), value.into());
        self
    }

    pub fn forbidden() -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden")
    }

    /// Input that can't be accepted, when there is nothing more to say than what was wrong.
    pub fn invalid(code: &'static str) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, code)
    }

    pub fn not_signed_in() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "not_signed_in")
    }

    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found")
    }

    /// The disk is too full to take more files.
    pub fn server_full() -> Self {
        Self::new(StatusCode::INSUFFICIENT_STORAGE, "server_full")
    }

    pub fn internal() -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    }

    /// The code for an error that was not raised by us: a bad body, a wrong method and so on.
    fn code_for(status: StatusCode) -> &'static str {
        match status {
            StatusCode::NOT_FOUND => "not_found",
            StatusCode::METHOD_NOT_ALLOWED => "method_not_allowed",
            StatusCode::PAYLOAD_TOO_LARGE => "too_large",
            StatusCode::UNSUPPORTED_MEDIA_TYPE => "unsupported_content_type",
            status if status.is_server_error() => "internal_error",
            _ => "invalid_request",
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut body = self.details;
        body.insert("code".into(), self.code.into());
        let mut response = (self.status, Json(body)).into_response();
        if let Some(seconds) = self.retry_after_seconds {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        }
        response
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        // 22021: text that cannot be stored, in practice because it has a NUL character in it.
        // That is bad input wherever it turns up, not a fault of the server.
        if let sqlx::Error::Database(database) = &error
            && database.code().as_deref() == Some("22021")
        {
            return Self::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_text");
        }
        // 23503: a row named something that is no longer there, such as a book deleted between
        // the check that it may be read and the save of a note on it.
        if let sqlx::Error::Database(database) = &error
            && database.code().as_deref() == Some("23503")
        {
            tracing::info!("refused, something it names is gone: {error}");
            return Self::not_found();
        }
        // Postgres and Rust disagree on a few capitals, Greek and Turkish ones among them, so a name
        // that passed our own check can still be taken.
        if let sqlx::Error::Database(database) = &error
            && database.constraint() == Some("tags_name_unique_among_siblings")
        {
            return crate::tags::name_taken(Vec::new());
        }
        tracing::error!("database error: {error}");
        Self::internal()
    }
}

impl From<std::io::Error> for ApiError {
    fn from(error: std::io::Error) -> Self {
        tracing::error!("file error: {error}");
        if error.kind() == std::io::ErrorKind::StorageFull {
            return Self::server_full();
        }
        Self::internal()
    }
}

/// Rewrites errors that axum produces as plain text into our shape, keeping their headers.
pub async fn one_error_format(request: Request, next: Next) -> Response {
    let response = next.run(request).await;
    let status = response.status();
    if !(status.is_client_error() || status.is_server_error()) || is_json(&response) {
        return response;
    }
    let mut replacement = ApiError::new(status, ApiError::code_for(status)).into_response();
    for (name, value) in response.headers() {
        if name != header::CONTENT_TYPE && name != header::CONTENT_LENGTH {
            replacement.headers_mut().append(name, value.clone());
        }
    }
    replacement
}

fn is_json(response: &Response) -> bool {
    response
        .headers()
        .get(header::CONTENT_TYPE)
        .is_some_and(|value| value.as_bytes().starts_with(b"application/json"))
}
