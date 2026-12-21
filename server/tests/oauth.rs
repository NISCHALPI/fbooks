//! GitHub and Google sign-in, against a stand-in for the providers.

mod common;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    Form, Json, Router,
    body::Body,
    extract::State,
    http::{HeaderMap, Response, StatusCode, header},
    routing::{get as route_get, post as route_post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use common::*;
use fbooks::{
    app::App,
    oauth::{AllEndpoints, Endpoints},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use url::Url;

/// What the stand-in answers, and what it was asked.
#[derive(Default)]
struct Fake {
    user: Value,
    emails: Value,
    /// The token request is refused the way GitHub does it: 200 with an error inside.
    refuse_code: bool,
    broken: bool,
    token_request: HashMap<String, String>,
}

type Shared = Arc<Mutex<Fake>>;

async fn token(
    State(fake): State<Shared>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    assert_eq!(headers[header::ACCEPT], "application/json");
    let mut fake = fake.lock().unwrap();
    fake.token_request = form;
    if fake.broken {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({})));
    }
    if fake.refuse_code {
        return (
            StatusCode::OK,
            Json(json!({ "error": "bad_verification_code" })),
        );
    }
    (StatusCode::OK, Json(json!({ "access_token": "the-token" })))
}

fn asked_properly(headers: &HeaderMap) {
    assert_eq!(headers[header::AUTHORIZATION], "Bearer the-token");
    assert_eq!(headers[header::USER_AGENT], "fbooks");
}

/// A server with both providers set up, pointing at the stand-in.
async fn setup(db: PgPool) -> (Router, Shared) {
    let fake = Shared::default();
    let provider = Router::new()
        .route("/token", route_post(token))
        .route(
            "/user",
            route_get(
                |State(fake): State<Shared>, headers: HeaderMap| async move {
                    asked_properly(&headers);
                    Json(fake.lock().unwrap().user.clone())
                },
            ),
        )
        .route(
            "/emails",
            route_get(
                |State(fake): State<Shared>, headers: HeaderMap| async move {
                    asked_properly(&headers);
                    Json(fake.lock().unwrap().emails.clone())
                },
            ),
        )
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, provider).await.unwrap() });

    let endpoints = |emails: bool| Endpoints {
        authorize: "https://provider.example/authorize".into(),
        token: format!("{base}/token"),
        user: format!("{base}/user"),
        emails: emails.then(|| format!("{base}/emails")),
    };
    let mut app = App::new(
        settings(&[
            ("FBOOKS_GITHUB_OAUTH_CLIENT_ID", "gh-id"),
            ("FBOOKS_GITHUB_OAUTH_CLIENT_SECRET", "gh-secret"),
            ("FBOOKS_GOOGLE_OAUTH_CLIENT_ID", "g-id"),
            ("FBOOKS_GOOGLE_OAUTH_CLIENT_SECRET", "g-secret"),
        ]),
        db,
    );
    app.endpoints = Arc::new(AllEndpoints {
        github: endpoints(true),
        google: endpoints(false),
    });
    (serve(app), fake)
}

fn github_says(fake: &Shared, email: &str, primary: bool, verified: bool) {
    let mut fake = fake.lock().unwrap();
    fake.user =
        json!({ "id": 42, "login": "ada", "name": "Ada", "avatar_url": "https://a.example/1" });
    fake.emails = json!([{ "email": email, "primary": primary, "verified": verified }]);
}

fn location(response: &Response<Body>) -> &str {
    response.headers()[header::LOCATION].to_str().unwrap()
}

/// The first half: what the browser is sent away with.
struct Started {
    cookie: String,
    query: HashMap<String, String>,
}

async fn start(server: &Router, provider: &str, invite: Option<&str>) -> Started {
    let path = match invite {
        Some(invite) => format!("/api/auth/{provider}/login?invite={invite}"),
        None => format!("/api/auth/{provider}/login"),
    };
    let response = get(&path).send(server).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let url = Url::parse(location(&response)).unwrap();
    assert_eq!(url.host_str(), Some("provider.example"));
    let set = set_cookie(&response, "fbooks_sign_in").unwrap();
    for part in ["HttpOnly", "SameSite=Lax", "Path=/api/auth", "Max-Age=600"] {
        assert!(set.contains(part), "{set}");
    }
    Started {
        cookie: set.split(';').next().unwrap().to_owned(),
        query: url.query_pairs().into_owned().collect(),
    }
}

async fn come_back(server: &Router, provider: &str, cookie: &str, query: &str) -> Response<Body> {
    let response = get(&format!("/api/auth/{provider}/callback?{query}"))
        .cookie(cookie)
        .send(server)
        .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    response
}

/// The whole trip; returns where the browser ends up.
async fn sign_in(server: &Router, provider: &str, invite: Option<&str>) -> Response<Body> {
    let started = start(server, provider, invite).await;
    let query = format!("code=c0de&state={}", started.query["state"]);
    come_back(server, provider, &started.cookie, &query).await
}

#[sqlx::test]
async fn joining_with_github(db: PgPool) {
    let (server, fake) = setup(db).await;
    let owner = owner(&server).await;
    let token = invite(
        &server,
        &owner,
        json!({ "locked_email": "ada@example.com" }),
    )
    .await;
    github_says(&fake, "Ada@Example.com", true, true);

    let started = start(&server, "github", Some(&token)).await;
    let query = &started.query;
    assert_eq!(query["client_id"], "gh-id");
    assert_eq!(query["scope"], "read:user user:email");
    assert_eq!(
        query["redirect_uri"],
        format!("{SITE}/api/auth/github/callback")
    );
    assert_eq!(query["response_type"], "code");
    assert_eq!(query["code_challenge_method"], "S256");
    assert!(!started.cookie.contains(&token), "the cookie is encrypted");

    let back = format!("code=c0de&state={}", query["state"]);
    let response = come_back(&server, "github", &started.cookie, &back).await;
    assert_eq!(location(&response), "/");
    let cleared = set_cookie(&response, "fbooks_sign_in").unwrap();
    assert!(cleared.contains("Max-Age=0"), "{cleared}");

    let user = me(&server, &cookie_from(&response)).await;
    assert_eq!(user["name"], "Ada");
    assert_eq!(user["email"], "ada@example.com");
    assert_eq!(user["role"], "member");

    let form = fake.lock().unwrap().token_request.clone();
    assert_eq!(form["code"], "c0de");
    assert_eq!(form["client_secret"], "gh-secret");
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(form["code_verifier"].as_bytes()));
    assert_eq!(challenge, query["code_challenge"]);
}

#[sqlx::test]
async fn the_owner_signs_in_with_google_without_an_invite(db: PgPool) {
    let (server, fake) = setup(db).await;
    fake.lock().unwrap().user = json!({
        "sub": "g-1", "email": OWNER_EMAIL, "email_verified": true, "name": "Olga"
    });
    let response = sign_in(&server, "google", None).await;
    assert_eq!(location(&response), "/");
    assert_eq!(me(&server, &cookie_from(&response)).await["role"], "owner");
}

#[sqlx::test]
async fn an_address_the_provider_does_not_vouch_for_counts_for_nothing(db: PgPool) {
    let (server, fake) = setup(db).await;
    for (primary, verified) in [(true, false), (false, true)] {
        github_says(&fake, OWNER_EMAIL, primary, verified);
        let response = sign_in(&server, "github", None).await;
        assert_eq!(location(&response), "/login?error=invite_required");
    }
    fake.lock().unwrap().user =
        json!({ "sub": "g-1", "email": OWNER_EMAIL, "email_verified": "true" });
    let response = sign_in(&server, "google", None).await;
    assert_eq!(location(&response), "/login?error=invite_required");
}

#[sqlx::test]
async fn only_the_browser_that_started_can_finish(db: PgPool) {
    let (server, fake) = setup(db).await;
    github_says(&fake, OWNER_EMAIL, true, true);
    let started = start(&server, "github", None).await;
    let state = &started.query["state"];
    let good = format!("code=c0de&state={state}");
    let tampered = format!("{}x", started.cookie);
    for (provider, cookie, query) in [
        ("github", "", good.as_str()),
        ("github", tampered.as_str(), good.as_str()),
        ("github", started.cookie.as_str(), "code=c0de&state=other"),
        ("github", started.cookie.as_str(), "code=c0de"),
        // The person said no at the provider.
        ("github", started.cookie.as_str(), "error=access_denied"),
        ("google", started.cookie.as_str(), good.as_str()),
    ] {
        let response = come_back(&server, provider, cookie, query).await;
        assert_eq!(location(&response), "/login?error=oauth_failed", "{query}");
        assert!(set_cookie(&response, "fbooks_session").is_none());
    }
    assert!(fake.lock().unwrap().token_request.is_empty(), "never asked");
}

#[sqlx::test]
async fn a_failing_provider_is_reported_without_its_words(db: PgPool) {
    let (server, fake) = setup(db).await;
    github_says(&fake, OWNER_EMAIL, true, true);
    for break_it in [
        (|fake: &mut Fake| fake.broken = true) as fn(&mut Fake),
        |fake| fake.refuse_code = true,
        |fake| fake.user = json!({ "message": "Bad credentials" }),
    ] {
        {
            let mut fake = fake.lock().unwrap();
            (fake.broken, fake.refuse_code) = (false, false);
            break_it(&mut fake);
        }
        let response = sign_in(&server, "github", None).await;
        assert_eq!(location(&response), "/login?error=oauth_failed");
    }
}

#[sqlx::test]
async fn a_bad_invite_is_refused_before_leaving_the_site(db: PgPool) {
    let (server, _) = setup(db).await;
    let response = get("/api/auth/github/login?invite=nope")
        .send(&server)
        .await;
    assert_eq!(location(&response), "/login?error=invalid_invite");
}

#[sqlx::test]
async fn a_provider_that_is_not_set_up_does_not_exist(db: PgPool) {
    let server = server(db, &[]);
    for path in [
        "/api/auth/github/login",
        "/api/auth/google/callback?code=a&state=b",
        "/api/auth/myspace/login",
    ] {
        let response = get(path).send(&server).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
    let providers = body_of(get("/api/auth/providers").send(&server).await).await;
    assert_eq!(providers["providers"], json!([]));
}
