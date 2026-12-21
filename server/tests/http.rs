//! Requests against the whole server, each test with its own empty database.

use std::net::SocketAddr;

use axum::{
    Router,
    body::Body,
    extract::connect_info::MockConnectInfo,
    http::{Method, Request, Response, StatusCode, header},
    routing::get,
};
use fbooks::{
    app::{self, App},
    session::PUBLIC_ROUTES,
    settings::Settings,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const SITE: &str = "http://localhost:5173";

fn settings(extra: &[(&str, &str)]) -> Settings {
    Settings::from_lookup(|name| {
        let base = [
            ("FBOOKS_MODE", "development"),
            ("FBOOKS_PUBLIC_URL", SITE),
            ("FBOOKS_OWNER_EMAILS", "owner@example.com"),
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

fn server(db: PgPool, extra: &[(&str, &str)]) -> Router {
    app::router(App::new(settings(extra), db))
        .layer(MockConnectInfo(SocketAddr::from(([127, 0, 0, 1], 40000))))
}

struct Call {
    method: Method,
    path: String,
    cookie: Option<String>,
    headers: Vec<(&'static str, String)>,
    body: Option<String>,
}

fn request(method: Method, path: &str) -> Call {
    Call {
        method,
        path: path.to_owned(),
        cookie: None,
        headers: Vec::new(),
        body: None,
    }
}

impl Call {
    fn cookie(mut self, cookie: &str) -> Self {
        self.cookie = Some(cookie.to_owned());
        self
    }

    fn header(mut self, name: &'static str, value: &str) -> Self {
        self.headers.push((name, value.to_owned()));
        self
    }

    fn json(mut self, body: Value) -> Self {
        self.body = Some(body.to_string());
        self.header("content-type", "application/json")
    }

    async fn send(self, server: &Router) -> Response<Body> {
        let mut builder = Request::builder().method(self.method).uri(self.path);
        if let Some(cookie) = self.cookie {
            builder = builder.header(header::COOKIE, cookie);
        }
        for (name, value) in self.headers {
            builder = builder.header(name, value);
        }
        let body = self.body.map_or_else(Body::empty, Body::from);
        server
            .clone()
            .oneshot(builder.body(body).unwrap())
            .await
            .unwrap()
    }
}

async fn body_of(response: Response<Body>) -> Value {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| panic!("not JSON: {:?}", String::from_utf8_lossy(&bytes)))
}

#[track_caller]
fn cookie_from(response: &Response<Body>) -> String {
    let set = response.headers()[header::SET_COOKIE].to_str().unwrap();
    set.split(';').next().unwrap().to_owned()
}

async fn sign_in(server: &Router, identity: &str, email: &str) -> String {
    let response = request(Method::POST, "/api/auth/test-sign-in")
        .json(json!({ "identity": identity, "email": email }))
        .send(server)
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    cookie_from(&response)
}

async fn me(server: &Router, cookie: &str) -> Value {
    let response = request(Method::GET, "/api/auth/me")
        .cookie(cookie)
        .send(server)
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    body_of(response).await
}

/// Walks the API description, so a new route is covered without touching this test.
#[sqlx::test]
async fn every_route_needs_sign_in_unless_listed_as_public(db: PgPool) {
    let server = server(db, &[]);
    let description = serde_json::to_value(app::openapi()).unwrap();
    let mut public_seen = 0;
    let mut checked = 0;
    for (path, operations) in description["paths"].as_object().unwrap() {
        for method in operations.as_object().unwrap().keys() {
            let method = Method::from_bytes(method.to_uppercase().as_bytes()).unwrap();
            // Path parameters stand in for any value.
            let address = path.replace(['{', '}'], "");
            let status = request(method.clone(), &address)
                .send(&server)
                .await
                .status();
            if PUBLIC_ROUTES.contains(&(method.clone(), path.as_str())) {
                assert_ne!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
                public_seen += 1;
            } else {
                assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
                checked += 1;
            }
        }
    }
    assert_eq!(
        public_seen,
        PUBLIC_ROUTES.len(),
        "a public route that doesn't exist is listed"
    );
    assert!(checked > 0);
}

#[sqlx::test]
async fn a_route_added_without_a_word_about_access_is_protected(db: PgPool) {
    let app = App::new(settings(&[]), db);
    let added = Router::new().route("/api/added-later", get(|| async { "secret" }));
    let server = app::protect(app.clone(), added).with_state(app);
    let response = request(Method::GET, "/api/added-later").send(&server).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn unknown_addresses_and_other_methods_need_sign_in_too(db: PgPool) {
    let server = server(db, &[]);
    for (method, path) in [
        (Method::GET, "/api/nothing"),
        (Method::DELETE, "/api/healthz"),
        (Method::GET, "/api/auth/logout"),
    ] {
        let response = request(method.clone(), path).send(&server).await;
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "{method} {path}"
        );
        assert_eq!(body_of(response).await, json!({ "code": "not_signed_in" }));
    }
    let head = request(Method::HEAD, "/api/healthz").send(&server).await;
    assert_eq!(head.status(), StatusCode::OK);
}

#[sqlx::test]
async fn signing_in_and_out(db: PgPool) {
    let server = server(db, &[]);
    let response = request(Method::POST, "/api/auth/test-sign-in")
        .json(json!({ "identity": "ada", "email": "Ada@Example.com" }))
        .send(&server)
        .await;
    let set = response.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .to_owned();
    for part in [
        "fbooks_session=",
        "HttpOnly",
        "SameSite=Lax",
        "Path=/",
        "Max-Age=2592000",
    ] {
        assert!(set.contains(part), "{set}");
    }
    let cookie = cookie_from(&response);
    let user = me(&server, &cookie).await;
    assert_eq!(user["name"], "ada");
    assert_eq!(user["email"], "ada@example.com");
    assert_eq!(user["role"], "member");

    let again = sign_in(&server, "ada", "ada@example.com").await;
    assert_eq!(me(&server, &again).await["id"], user["id"]);

    let out = request(Method::POST, "/api/auth/logout")
        .cookie(&cookie)
        .header("origin", SITE)
        .send(&server)
        .await;
    assert_eq!(out.status(), StatusCode::NO_CONTENT);
    let after = request(Method::GET, "/api/auth/me")
        .cookie(&cookie)
        .send(&server)
        .await;
    assert_eq!(after.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn the_owner_comes_from_the_settings(db: PgPool) {
    let server = server(db.clone(), &[]);
    let cookie = sign_in(&server, "boss", "owner@example.com").await;
    assert_eq!(me(&server, &cookie).await["role"], "owner");
    // Nothing about it is stored.
    let stored: String = sqlx::query_scalar("SELECT role FROM users")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(stored, "member");

    // A second account cannot get there by using an address that is already taken.
    let other = sign_in(&server, "impostor", "owner@example.com").await;
    let user = me(&server, &other).await;
    assert_eq!(user["role"], "member");
    assert_eq!(user["email"], Value::Null);
}

#[sqlx::test]
async fn expired_sessions_stop_working_and_used_ones_are_renewed(db: PgPool) {
    let server = server(db.clone(), &[]);
    let cookie = sign_in(&server, "ada", "ada@example.com").await;
    let days_left = || async {
        sqlx::query_scalar::<_, f64>(
            "SELECT (extract(epoch FROM expires_at - now()) / 86400)::float8 FROM sessions",
        )
        .fetch_one(&db)
        .await
        .unwrap()
    };
    let expire_in = |interval: &'static str| {
        sqlx::query("UPDATE sessions SET expires_at = now() + $1::interval")
            .bind(interval)
            .execute(&db)
    };

    let ask = || {
        request(Method::GET, "/api/auth/me")
            .cookie(&cookie)
            .send(&server)
    };
    assert!(!ask().await.headers().contains_key(header::SET_COOKIE));

    expire_in("1 day").await.unwrap();
    let renewing = ask().await;
    assert!(days_left().await > 29.0);
    // The browser's copy is renewed too, or it would be thrown away on the old date.
    let set = renewing.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(set.starts_with(&format!("{cookie};")), "{set}");
    assert!(set.contains("Max-Age=2592000"), "{set}");

    expire_in("-1 second").await.unwrap();
    let response = request(Method::GET, "/api/auth/me")
        .cookie(&cookie)
        .send(&server)
        .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn another_website_cannot_change_anything(db: PgPool) {
    let server = server(
        db,
        &[("FBOOKS_DEV_FRONTEND_URLS", "http://localhost:4000/")],
    );
    let cookie = sign_in(&server, "ada", "ada@example.com").await;
    let logout = || request(Method::POST, "/api/auth/logout").cookie(&cookie);

    for attempt in [
        logout(),
        logout().header("origin", "https://evil.example"),
        logout().header("origin", "null"),
        logout().header("referer", "https://evil.example/page"),
        logout().header("origin", "http://localhost:5174"),
    ] {
        let response = attempt.send(&server).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            body_of(response).await,
            json!({ "code": "cross_site_blocked" })
        );
    }
    me(&server, &cookie).await;

    for allowed in [
        logout().header("origin", SITE),
        logout().header("referer", "http://localhost:5173/library"),
        logout().header("origin", "http://localhost:4000"),
    ] {
        assert_eq!(allowed.send(&server).await.status(), StatusCode::NO_CONTENT);
    }
}

#[sqlx::test]
async fn errors_have_one_shape(db: PgPool) {
    let server = server(db, &[]);
    let cookie = sign_in(&server, "ada", "ada@example.com").await;
    let post = || request(Method::POST, "/api/auth/test-sign-in");

    let cases = [
        (
            request(Method::GET, "/api/nothing").cookie(&cookie),
            404,
            "not_found",
        ),
        (
            request(Method::GET, "/api/auth/test-sign-in").cookie(&cookie),
            405,
            "method_not_allowed",
        ),
        (post(), 415, "unsupported_content_type"),
        (post().json(json!({ "nope": 1 })), 422, "invalid_request"),
        (
            post().json(json!({ "identity": "  " })),
            422,
            "invalid_request",
        ),
        (
            post().json(json!({ "identity": "a\u{0}b" })),
            422,
            "invalid_text",
        ),
        (
            post().json(json!({ "identity": "x".repeat(2 * 1024 * 1024) })),
            413,
            "too_large",
        ),
    ];
    for (attempt, status, code) in cases {
        let response = attempt.send(&server).await;
        assert_eq!(response.status().as_u16(), status, "{code}");
        assert_eq!(response.headers()["x-robots-tag"], "noindex, nofollow");
        assert_eq!(body_of(response).await, json!({ "code": code }));
    }
}

#[sqlx::test]
async fn sign_in_is_limited_per_real_visitor(db: PgPool) {
    let server = server(db, &[("FBOOKS_MAX_SIGN_IN_ATTEMPTS_PER_10_MINUTES", "2")]);
    let attempt = |visitor: &str| {
        request(Method::POST, "/api/auth/test-sign-in")
            .header("x-forwarded-for", visitor)
            .json(json!({ "identity": "ada" }))
    };
    for _ in 0..2 {
        assert_eq!(attempt("203.0.113.1").send(&server).await.status(), 204);
    }
    let limited = attempt("203.0.113.1").send(&server).await;
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(limited.headers().contains_key(header::RETRY_AFTER));
    assert_eq!(body_of(limited).await, json!({ "code": "rate_limited" }));
    // Someone else behind the same proxy is not affected.
    assert_eq!(attempt("203.0.113.2").send(&server).await.status(), 204);
}

#[sqlx::test]
async fn test_sign_in_is_off_unless_allowed(db: PgPool) {
    let server = server(db, &[("FBOOKS_ALLOW_TEST_SIGN_IN", "false")]);
    let response = request(Method::POST, "/api/auth/test-sign-in")
        .json(json!({ "identity": "ada" }))
        .send(&server)
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let providers = request(Method::GET, "/api/auth/providers")
        .send(&server)
        .await;
    assert_eq!(
        body_of(providers).await,
        json!({ "providers": [], "test_sign_in": false })
    );
}

#[sqlx::test]
async fn health(db: PgPool) {
    let server = server(db.clone(), &[]);
    let response = request(Method::GET, "/api/healthz").send(&server).await;
    assert_eq!(body_of(response).await, json!({ "status": "ok" }));
    db.close().await;
    let response = request(Method::GET, "/api/healthz").send(&server).await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        body_of(response).await,
        json!({ "code": "database_unavailable" })
    );
}
