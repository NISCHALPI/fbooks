//! Sending requests to the whole server, without a network.

#![allow(dead_code)] // each test file uses its own part

pub mod samples;

use std::net::SocketAddr;

use axum::{
    Router,
    body::Body,
    extract::connect_info::MockConnectInfo,
    http::{Method, Request, Response, StatusCode, header},
};
use fbooks::{
    app::{self, App},
    settings::Settings,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

pub const SITE: &str = "http://localhost:5173";
pub const OWNER_EMAIL: &str = "owner@example.com";

/// Development settings with test sign-in on. `extra` wins.
pub fn settings(extra: &[(&str, &str)]) -> Settings {
    Settings::from_lookup(|name| {
        let base = [
            ("FBOOKS_MODE", "development"),
            ("FBOOKS_PUBLIC_URL", SITE),
            ("FBOOKS_OWNER_EMAILS", OWNER_EMAIL),
            ("FBOOKS_DATABASE_URL", "unused-here"),
            ("FBOOKS_ALLOW_TEST_SIGN_IN", "true"),
        ];
        extra
            .iter()
            .chain(&base)
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.to_string())
    })
    .unwrap()
}

/// Everything comes from this computer, which is a trusted proxy.
pub fn serve(app: App) -> Router {
    app::router(app).layer(MockConnectInfo(SocketAddr::from(([127, 0, 0, 1], 40000))))
}

pub fn server(db: PgPool, extra: &[(&str, &str)]) -> Router {
    serve(App::new(settings(extra), db))
}

/// A server that keeps its files in a folder of its own, gone when the test is.
pub fn library(db: PgPool, extra: &[(&str, &str)]) -> (Router, tempfile::TempDir) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_str().unwrap();
    let mut all = extra.to_vec();
    all.push(("FBOOKS_FILE_STORAGE_DIR", path));
    (server(db, &all), folder)
}

pub struct Call {
    method: Method,
    path: String,
    headers: Vec<(&'static str, String)>,
    body: Option<Body>,
}

pub fn request(method: Method, path: &str) -> Call {
    Call {
        method,
        path: path.to_owned(),
        headers: Vec::new(),
        body: None,
    }
}

pub fn get(path: &str) -> Call {
    request(Method::GET, path)
}

pub fn post(path: &str) -> Call {
    request(Method::POST, path)
}

pub fn put(path: &str) -> Call {
    request(Method::PUT, path)
}

pub fn patch(path: &str) -> Call {
    request(Method::PATCH, path)
}

pub fn delete(path: &str) -> Call {
    request(Method::DELETE, path)
}

impl Call {
    pub fn header(mut self, name: &'static str, value: &str) -> Self {
        self.headers.push((name, value.to_owned()));
        self
    }

    /// The cookie alone, as another website's request would carry it.
    pub fn cookie(self, cookie: &str) -> Self {
        self.header("cookie", cookie)
    }

    /// As our own page sends it.
    pub fn signed(self, cookie: &str) -> Self {
        self.cookie(cookie).header("origin", SITE)
    }

    pub fn json(mut self, body: Value) -> Self {
        self.body = Some(Body::from(body.to_string()));
        self.header("content-type", "application/json")
    }

    pub fn body(mut self, body: Body) -> Self {
        self.body = Some(body);
        self.header("content-type", "application/octet-stream")
    }

    pub async fn send(self, server: &Router) -> Response<Body> {
        let mut builder = Request::builder().method(self.method).uri(self.path);
        for (name, value) in self.headers {
            builder = builder.header(name, value);
        }
        let body = self.body.unwrap_or_else(Body::empty);
        server
            .clone()
            .oneshot(builder.body(body).unwrap())
            .await
            .unwrap()
    }
}

pub async fn bytes_of(response: Response<Body>) -> Vec<u8> {
    response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec()
}

pub async fn body_of(response: Response<Body>) -> Value {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| panic!("not JSON: {:?}", String::from_utf8_lossy(&bytes)))
}

/// The whole `Set-Cookie` line for this cookie.
pub fn set_cookie<'a>(response: &'a Response<Body>, name: &str) -> Option<&'a str> {
    response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|value| value.to_str().unwrap())
        .find(|line| line.starts_with(&format!("{name}=")))
}

/// `name=value`, ready to send back.
#[track_caller]
pub fn cookie_from(response: &Response<Body>) -> String {
    let line = set_cookie(response, "fbooks_session").expect("no session cookie");
    line.split(';').next().unwrap().to_owned()
}

pub async fn test_sign_in(server: &Router, body: Value) -> Response<Body> {
    post("/api/auth/test-sign-in").json(body).send(server).await
}

pub async fn accept_terms(server: &Router, cookie: &str) {
    let response = post("/api/auth/accept-terms")
        .signed(cookie)
        .json(json!({ "version": fbooks::terms::VERSION }))
        .send(server)
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

/// The owner, signed in and ready.
pub async fn owner(server: &Router) -> String {
    let response = test_sign_in(server, json!({ "identity": "owner", "email": OWNER_EMAIL })).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let cookie = cookie_from(&response);
    accept_terms(server, &cookie).await;
    cookie
}

/// Makes an invite and returns its token.
pub async fn invite(server: &Router, by: &str, body: Value) -> String {
    let response = post("/api/admin/invites")
        .signed(by)
        .json(body)
        .send(server)
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let url = body_of(response).await["url"].as_str().unwrap().to_owned();
    url.strip_prefix(&format!("{SITE}/invite/"))
        .expect("the link is on our site")
        .to_owned()
}

/// A new member, invited by `by`, signed in and ready.
pub async fn join(server: &Router, by: &str, identity: &str) -> String {
    let token = invite(server, by, json!({})).await;
    let email = format!("{identity}@example.com");
    let response = test_sign_in(
        server,
        json!({ "identity": identity, "email": email, "invite": token }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT, "{identity}");
    let cookie = cookie_from(&response);
    accept_terms(server, &cookie).await;
    cookie
}

/// Sends a file as the upload page does.
pub async fn upload(server: &Router, cookie: &str, data: &[u8], name: &str) -> Response<Body> {
    post(&format!("/api/books?filename={name}"))
        .signed(cookie)
        .header("content-length", &data.len().to_string())
        .body(Body::from(data.to_vec()))
        .send(server)
        .await
}

/// Uploads and returns the new book.
#[track_caller]
pub fn added<'a>(
    server: &'a Router,
    cookie: &'a str,
    data: &'a [u8],
    name: &'a str,
) -> impl Future<Output = Value> + 'a {
    let caller = std::panic::Location::caller();
    async move {
        let response = upload(server, cookie, data, name).await;
        let status = response.status();
        let body = body_of(response).await;
        assert_eq!(status, StatusCode::CREATED, "{body} at {caller}");
        body
    }
}

pub fn id_of(book: &Value) -> &str {
    book["id"].as_str().unwrap()
}

pub async fn me(server: &Router, cookie: &str) -> Value {
    let response = get("/api/auth/me").cookie(cookie).send(server).await;
    assert_eq!(response.status(), StatusCode::OK);
    body_of(response).await
}
