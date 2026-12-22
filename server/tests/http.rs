//! Requests against the whole server, each test with its own empty database.

mod common;

use axum::{
    Router,
    http::{Method, StatusCode, header},
    routing::get as route,
};
use common::*;
use fbooks::{
    app::{self, App},
    session::PUBLIC_ROUTES,
};
use serde_json::json;
use sqlx::PgPool;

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
    let added = Router::new().route("/api/added-later", route(|| async { "secret" }));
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
    let response = test_sign_in(
        &server,
        json!({ "identity": "boss", "email": "Owner@Example.com" }),
    )
    .await;
    let set = set_cookie(&response, "fbooks_session").unwrap().to_owned();
    for part in ["HttpOnly", "SameSite=Lax", "Path=/", "Max-Age=2592000"] {
        assert!(set.contains(part), "{set}");
    }
    let cookie = cookie_from(&response);
    let user = me(&server, &cookie).await;
    assert_eq!(user["name"], "boss");
    assert_eq!(user["email"], "owner@example.com");

    let again = test_sign_in(&server, json!({ "identity": "boss" })).await;
    assert_eq!(me(&server, &cookie_from(&again)).await["id"], user["id"]);

    let out = post("/api/auth/logout").signed(&cookie).send(&server).await;
    assert_eq!(out.status(), StatusCode::NO_CONTENT);
    let after = get("/api/auth/me").cookie(&cookie).send(&server).await;
    assert_eq!(after.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn the_owner_comes_from_the_settings(db: PgPool) {
    let server = server(db.clone(), &[]);
    let cookie = owner(&server).await;
    assert_eq!(me(&server, &cookie).await["role"], "owner");
    // Nothing about it is stored.
    let stored: String = sqlx::query_scalar("SELECT role FROM users")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(stored, "member");
}

#[sqlx::test]
async fn expired_sessions_stop_working_and_used_ones_are_renewed(db: PgPool) {
    let server = server(db.clone(), &[]);
    let cookie = owner(&server).await;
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

    let ask = || get("/api/auth/me").cookie(&cookie).send(&server);
    assert!(!ask().await.headers().contains_key(header::SET_COOKIE));

    expire_in("1 day").await.unwrap();
    let renewing = ask().await;
    assert!(days_left().await > 29.0);
    // The browser's copy is renewed too, or it would be thrown away on the old date.
    let set = set_cookie(&renewing, "fbooks_session").unwrap();
    assert!(set.starts_with(&format!("{cookie};")), "{set}");
    assert!(set.contains("Max-Age=2592000"), "{set}");

    expire_in("-1 second").await.unwrap();
    assert_eq!(ask().await.status(), StatusCode::UNAUTHORIZED);
    // It is still there until the hourly clean-up, which leaves the others alone.
    owner(&server).await;
    assert_eq!(fbooks::session::delete_expired(&db).await.unwrap(), 1);
    assert_eq!(fbooks::session::delete_expired(&db).await.unwrap(), 0);
    assert!(days_left().await > 29.0);
}

#[sqlx::test]
async fn another_website_cannot_change_anything(db: PgPool) {
    let server = server(
        db,
        &[("FBOOKS_DEV_FRONTEND_URLS", "http://localhost:4000/")],
    );
    let cookie = owner(&server).await;
    let logout = || post("/api/auth/logout").cookie(&cookie);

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
    let cookie = owner(&server).await;
    let sign_in = || post("/api/auth/test-sign-in");

    let cases = [
        (
            request(Method::GET, "/api/nothing").cookie(&cookie),
            404,
            "not_found",
        ),
        (
            get("/api/auth/test-sign-in").cookie(&cookie),
            405,
            "method_not_allowed",
        ),
        (sign_in(), 415, "unsupported_content_type"),
        (sign_in().json(json!({ "nope": 1 })), 422, "invalid_request"),
        (
            sign_in().json(json!({ "identity": "  " })),
            422,
            "invalid_request",
        ),
        (
            sign_in().json(json!({ "identity": "a\u{0}b" })),
            422,
            "invalid_text",
        ),
        (
            sign_in().json(json!({ "identity": "x".repeat(2 * 1024 * 1024) })),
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
            .json(json!({ "identity": "boss", "email": "owner@example.com" }))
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

/// The frontend's types are built from these names: two the same and one quietly gets the other's.
#[test]
fn every_operation_has_its_own_name() {
    let description = serde_json::to_value(app::openapi()).unwrap();
    let mut seen = std::collections::HashMap::new();
    for (path, operations) in description["paths"].as_object().unwrap() {
        for (method, operation) in operations.as_object().unwrap() {
            let name = operation["operationId"].as_str().unwrap().to_owned();
            if let Some(other) = seen.insert(name.clone(), format!("{method} {path}")) {
                panic!("{name}: {other} and {method} {path}");
            }
        }
    }
}
