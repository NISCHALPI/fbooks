//! Progress, notes, reading time, stats and tags.

mod common;

use axum::{Router, body::Body, http::Response, http::StatusCode};
use common::{samples::*, *};
use fbooks::routes::reading::RENAMED_ZONES;
use serde_json::{Value, json};
use sqlx::PgPool;

async fn read(server: &Router, cookie: &str, path: &str) -> Value {
    let response = get(path).cookie(cookie).send(server).await;
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    body_of(response).await
}

async fn send(server: &Router, cookie: &str, call: Call, body: Value) -> Response<Body> {
    call.signed(cookie).json(body).send(server).await
}

/// An owner with one book.
async fn with_a_book(server: &Router) -> (String, String) {
    let owner = owner(server).await;
    let book = added(server, &owner, &pdf("r"), "a.pdf").await;
    let id = id_of(&book).to_owned();
    (owner, id)
}

// Progress ---------------------------------------------------------------------------------------

#[sqlx::test]
async fn progress_saves_from_the_revision_the_server_sent_back(db: PgPool) {
    let (server, _folder) = library(db, &[]);
    let (owner, id) = with_a_book(&server).await;
    let path = format!("/api/books/{id}/progress");
    let save = async |locator: &str, base: Value| {
        let body = json!({ "locator": locator, "percent": 10.5, "base_revision": base });
        send(&server, &owner, put(&path), body).await
    };
    let nothing = read(&server, &owner, &path).await;
    assert_eq!(nothing["locator"], Value::Null);
    assert_eq!(nothing["revision"], Value::Null);

    let first = body_of(save("p1", Value::Null).await).await;
    assert_eq!(first["revision"], 1);
    let second = body_of(save("p2", first["revision"].clone()).await).await;
    assert_eq!(second["revision"], 2);
    let third = save("p3", second["revision"].clone()).await;
    assert_eq!(third.status(), StatusCode::OK);

    // A device that is behind is told what is there instead of overwriting it.
    for stale in [first["revision"].clone(), Value::Null] {
        let refused = save("old", stale).await;
        assert_eq!(refused.status(), StatusCode::CONFLICT);
        let refused = body_of(refused).await;
        assert_eq!(refused["code"], "progress_conflict");
        assert_eq!(refused["current"]["locator"], "p3");
        assert_eq!(refused["current"]["revision"], 3);
    }
    assert_eq!(read(&server, &owner, &path).await["locator"], "p3");

    for bad in [
        json!({ "locator": "", "percent": 1 }),
        json!({ "locator": "x".repeat(2001), "percent": 1 }),
        json!({ "locator": "p", "percent": 101 }),
        json!({ "locator": "p", "percent": -1 }),
        json!({ "locator": "p\u{0}", "percent": 1 }),
    ] {
        let status = send(&server, &owner, put(&path), bad.clone())
            .await
            .status();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
}

#[sqlx::test]
async fn reading_a_catalog_book_keeps_it_in_your_library(db: PgPool) {
    let (server, _folder) = library(db.clone(), &[]);
    let (owner, id) = with_a_book(&server).await;
    let reader = join(&server, &owner, "rea").await;
    let shared: uuid::Uuid = sqlx::query_scalar(
        "INSERT INTO books (file_sha256, title, author, catalog_status, submitted_at, published_at)
         SELECT file_sha256, title, 'A', 'published', now(), now() FROM books WHERE id = $1::uuid
         RETURNING id",
    )
    .bind(&id)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(read(&server, &reader, "/api/books").await["total"], 0);
    let response = send(
        &server,
        &reader,
        put(&format!("/api/books/{shared}/progress")),
        json!({ "locator": "p1", "percent": 1 }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let mine = read(&server, &reader, "/api/books").await;
    assert_eq!(mine["total"], 1);
    assert_eq!(mine["items"][0]["is_catalog"], true);

    // Taken out again while a tab still has it open: its saves don't bring the book back.
    let gone = delete(&format!("/api/books/{shared}/library"))
        .signed(&reader)
        .send(&server)
        .await;
    assert_eq!(gone.status(), StatusCode::NO_CONTENT);
    let saved = send(
        &server,
        &reader,
        put(&format!("/api/books/{shared}/progress")),
        json!({ "locator": "p2", "percent": 2, "base_revision": 1 }),
    )
    .await;
    assert_eq!(saved.status(), StatusCode::OK);
    assert_eq!(read(&server, &reader, "/api/books").await["total"], 0);
    // Opening it to read does.
    let sitting = post(&format!("/api/books/{shared}/sessions"))
        .signed(&reader)
        .send(&server)
        .await;
    assert_eq!(sitting.status(), StatusCode::CREATED);
    assert_eq!(read(&server, &reader, "/api/books").await["total"], 1);
}

// Notes ------------------------------------------------------------------------------------------

fn bookmark() -> Value {
    json!({ "kind": "bookmark", "locator": "p3@0.250", "percent": 12.5, "label": "Page 3 / 20" })
}

#[sqlx::test]
async fn notes_are_made_changed_and_removed(db: PgPool) {
    let (server, _folder) = library(db, &[]);
    let (owner, id) = with_a_book(&server).await;
    let path = format!("/api/books/{id}/annotations");
    let response = send(&server, &owner, post(&path), bookmark()).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let made = body_of(response).await;
    assert_eq!(made["label"], "Page 3 / 20");
    assert_eq!(made["note"], Value::Null);
    let one = format!("{path}/{}", id_of(&made));

    let change = async |body: Value| {
        let status = send(&server, &owner, patch(&one), body).await.status();
        assert_eq!(status, StatusCode::NO_CONTENT);
        read(&server, &owner, &path).await[0].clone()
    };
    assert_eq!(
        change(json!({ "note": "come back" })).await["note"],
        "come back"
    );
    // Only what is named changes.
    let coloured = change(json!({ "color": "green" })).await;
    assert_eq!(
        (&coloured["note"], &coloured["color"]),
        (&json!("come back"), &json!("green"))
    );
    assert_eq!(change(json!({ "note": null })).await["note"], Value::Null);

    for percent in [80, 5, 40] {
        let mut more = bookmark();
        more["percent"] = json!(percent);
        send(&server, &owner, post(&path), more).await;
    }
    let order: Vec<f64> = read(&server, &owner, &path)
        .await
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["percent"].as_f64().unwrap())
        .collect();
    assert_eq!(order, [5.0, 12.5, 40.0, 80.0]);

    let gone = delete(&format!("/api/notes/{}", id_of(&made)))
        .signed(&owner)
        .send(&server)
        .await;
    assert_eq!(gone.status(), StatusCode::NO_CONTENT);
    let again = delete(&format!("/api/notes/{}", id_of(&made)))
        .signed(&owner)
        .send(&server)
        .await;
    assert_eq!(again.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn bad_notes_are_refused(db: PgPool) {
    let (server, _folder) = library(db, &[]);
    let (owner, id) = with_a_book(&server).await;
    let path = format!("/api/books/{id}/annotations");
    for (field, value) in [
        ("kind", json!("doodle")),
        ("locator", json!("")),
        ("locator", json!("x".repeat(2001))),
        ("percent", json!(101)),
        ("label", json!("x".repeat(301))),
        ("quote", json!("x".repeat(2001))),
        ("note", json!("x".repeat(10_001))),
        ("note", json!("nul \u{0} byte")),
        ("color", json!("url(https://example.com)")),
        ("user_id", json!("00000000-0000-0000-0000-000000000001")),
    ] {
        let mut body = bookmark();
        body[field] = value;
        let status = send(&server, &owner, post(&path), body).await.status();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{field}");
    }
}

#[sqlx::test]
async fn notes_are_private_even_on_a_shared_book(db: PgPool) {
    let (server, _folder) = library(db.clone(), &[]);
    let (owner, id) = with_a_book(&server).await;
    let other = join(&server, &owner, "oto").await;
    let path = format!("/api/books/{id}/annotations");
    let made = body_of(send(&server, &owner, post(&path), bookmark()).await).await;

    // Someone else's personal book can't even be asked about.
    assert_eq!(
        get(&path).cookie(&other).send(&server).await.status(),
        StatusCode::NOT_FOUND
    );
    let response = send(&server, &other, post(&path), bookmark()).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let gone = delete(&format!("/api/notes/{}", id_of(&made)))
        .signed(&other)
        .send(&server)
        .await;
    assert_eq!(gone.status(), StatusCode::NOT_FOUND);

    let shared: uuid::Uuid = sqlx::query_scalar(
        "INSERT INTO books (file_sha256, title, author, catalog_status, submitted_at, published_at)
         SELECT file_sha256, title, 'A', 'published', now(), now() FROM books WHERE id = $1::uuid
         RETURNING id",
    )
    .bind(&id)
    .fetch_one(&db)
    .await
    .unwrap();
    let shared = format!("/api/books/{shared}/annotations");
    send(&server, &other, post(&shared), bookmark()).await;
    assert_eq!(
        read(&server, &owner, &shared).await,
        json!([]),
        "not even the owner"
    );
}

#[sqlx::test]
async fn notes_and_reading_time_outlive_the_book(db: PgPool) {
    let (server, _folder) = library(db, &[]);
    let (owner, id) = with_a_book(&server).await;
    let other = join(&server, &owner, "oto").await;
    send(
        &server,
        &owner,
        post(&format!("/api/books/{id}/annotations")),
        bookmark(),
    )
    .await;
    let sessions = format!("/api/books/{id}/sessions");
    let started = post(&sessions).signed(&owner).send(&server).await;
    assert_eq!(started.status(), StatusCode::CREATED);
    let session = body_of(started).await["id"].as_i64().unwrap();
    let path = format!("{sessions}/{session}");
    let saved = body_of(send(&server, &owner, put(&path), json!({ "seconds": 45 })).await).await;
    assert_eq!(saved["seconds"], 45);
    assert_eq!(
        read(&server, &owner, "/api/notes").await,
        json!([]),
        "the book is still here"
    );

    let gone = delete(&format!("/api/books/{id}"))
        .signed(&owner)
        .send(&server)
        .await;
    assert_eq!(gone.status(), StatusCode::NO_CONTENT);

    let kept = read(&server, &owner, "/api/notes").await;
    assert_eq!(kept[0]["book_title"], "Real Analysis");
    assert_eq!(kept[0]["book_author"], "W. Rudin");
    assert_eq!(kept[0]["label"], "Page 3 / 20");
    assert_eq!(read(&server, &other, "/api/notes").await, json!([]));
    assert_eq!(
        read(&server, &owner, "/api/stats").await["total_seconds"],
        45
    );
}

// Reading time and stats -------------------------------------------------------------------------

#[sqlx::test]
async fn a_session_counts_no_more_than_the_time_that_passed(db: PgPool) {
    let (server, _folder) = library(db.clone(), &[]);
    let (owner, id) = with_a_book(&server).await;
    let sessions = format!("/api/books/{id}/sessions");
    let session = body_of(post(&sessions).signed(&owner).send(&server).await).await["id"]
        .as_i64()
        .unwrap();
    let path = format!("{sessions}/{session}");
    let save = async |seconds: i64| {
        body_of(send(&server, &owner, put(&path), json!({ "seconds": seconds })).await).await
    };
    assert_eq!(
        save(5000).await["seconds"],
        60,
        "only the allowance for clocks"
    );
    assert_eq!(save(10).await["seconds"], 60, "never goes down");
    sqlx::query("UPDATE reading_sessions SET started_at = now() - interval '2 hours'")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(save(3600).await["seconds"], 3600);
    let status = send(&server, &owner, put(&path), json!({ "seconds": -1 }))
        .await
        .status();
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    send(
        &server,
        &owner,
        put(&format!("/api/books/{id}/progress")),
        json!({ "locator": "p", "percent": 40 }),
    )
    .await;
    let stats = read(&server, &owner, "/api/stats?tz=Europe%2FParis").await;
    assert_eq!(stats["total_seconds"], 3600);
    assert_eq!(stats["week_seconds"], 3600);
    assert_eq!(stats["current_streak"], 1);
    assert_eq!(stats["days"].as_array().unwrap().len(), 30);
    assert_eq!(stats["year"].as_array().unwrap().len(), 1);
    assert_eq!(stats["continue_reading"][0]["progress_percent"], 40.0);
    assert_eq!(stats["finished"], 0);
    for (old, new) in RENAMED_ZONES {
        let known: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_timezone_names WHERE name = $1)")
                .bind(new)
                .fetch_one(&db)
                .await
                .unwrap();
        assert!(known, "{new}");
        read(&server, &owner, &format!("/api/stats?tz={old}")).await;
    }
    let bad = get("/api/stats?tz=Mars%2FOlympus")
        .cookie(&owner)
        .send(&server)
        .await;
    assert_eq!(bad.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

// Tags -------------------------------------------------------------------------------------------

async fn tag(server: &Router, cookie: &str, name: &str, parent: Option<&str>) -> String {
    let body = json!({ "scope": "personal", "name": name, "parent_id": parent });
    let response = send(server, cookie, post("/api/tags"), body).await;
    assert_eq!(response.status(), StatusCode::CREATED, "{name}");
    id_of(&body_of(response).await).to_owned()
}

async fn code_of(response: Response<Body>) -> String {
    body_of(response).await["code"].as_str().unwrap().to_owned()
}

#[sqlx::test]
async fn your_own_tags_form_a_tree_that_filters_your_library(db: PgPool) {
    let (server, _folder) = library(db, &[]);
    let (owner, id) = with_a_book(&server).await;
    let math = tag(&server, &owner, "Math", None).await;
    let analysis = tag(&server, &owner, "Analysis", Some(&math)).await;
    let physics = tag(&server, &owner, "Physics", None).await;
    let set = async |ids: Value| {
        send(
            &server,
            &owner,
            put(&format!("/api/books/{id}/personal-tags")),
            json!({ "tag_ids": ids }),
        )
        .await
    };
    assert_eq!(
        set(json!([analysis])).await.status(),
        StatusCode::NO_CONTENT
    );

    let count = async |query: String| {
        read(&server, &owner, &format!("/api/books?{query}")).await["total"].clone()
    };
    assert_eq!(
        count(format!("tag={math}")).await,
        1,
        "a tag counts what is below it"
    );
    assert_eq!(
        count(format!("tag={math}&tag={physics}")).await,
        0,
        "each must match"
    );
    let details = read(&server, &owner, &format!("/api/books/{id}")).await;
    assert_eq!(details["personal_tags"], json!([analysis]));

    let listed = read(&server, &owner, "/api/tags?scope=personal").await;
    let counts: Vec<(&str, i64)> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["name"].as_str().unwrap(), t["count"].as_i64().unwrap()))
        .collect();
    assert_eq!(counts, [("Analysis", 1), ("Math", 1), ("Physics", 0)]);

    // What a tree refuses.
    let refused =
        async |call: Call, body: Value| code_of(send(&server, &owner, call, body).await).await;
    let again = json!({ "scope": "personal", "name": "MATH" });
    assert_eq!(refused(post("/api/tags"), again).await, "name_taken");
    // The same to the database, though not to Rust.
    tag(&server, &owner, "ΑΣ", None).await;
    let greek = json!({ "scope": "personal", "name": "ασ" });
    assert_eq!(refused(post("/api/tags"), greek).await, "name_taken");
    let under_itself = json!({ "parent_id": analysis });
    assert_eq!(
        refused(patch(&format!("/api/tags/{math}")), under_itself).await,
        "cycle"
    );
    let measure = tag(&server, &owner, "Measure", Some(&analysis)).await;
    let integrals = tag(&server, &owner, "Integrals", Some(&measure)).await;
    let fifth = json!({ "scope": "personal", "name": "Fifth", "parent_id": integrals });
    assert_eq!(refused(post("/api/tags"), fifth).await, "too_deep");

    // Removing a tag moves its books and children up.
    let gone = delete(&format!("/api/tags/{analysis}"))
        .signed(&owner)
        .send(&server)
        .await;
    assert_eq!(gone.status(), StatusCode::NO_CONTENT);
    let details = read(&server, &owner, &format!("/api/books/{id}")).await;
    assert_eq!(details["personal_tags"], json!([math]));

    let merged = send(
        &server,
        &owner,
        post(&format!("/api/tags/{math}/merge")),
        json!({ "into": physics }),
    )
    .await;
    assert_eq!(merged.status(), StatusCode::NO_CONTENT);
    let listed = read(&server, &owner, "/api/tags?scope=personal").await;
    let physics_now = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Physics")
        .unwrap();
    assert_eq!(physics_now["aliases"], json!(["Math"]));
    assert_eq!(physics_now["count"], 1);
}

#[sqlx::test]
async fn tags_are_your_own_and_the_catalogs_are_for_admins(db: PgPool) {
    let (server, _folder) = library(db, &[]);
    let (owner, id) = with_a_book(&server).await;
    let member = join(&server, &owner, "mel").await;
    let mine = tag(&server, &owner, "Mine", None).await;

    assert_eq!(
        read(&server, &member, "/api/tags?scope=personal").await,
        json!([])
    );
    let rename = send(
        &server,
        &member,
        patch(&format!("/api/tags/{mine}")),
        json!({ "name": "x" }),
    )
    .await;
    assert_eq!(rename.status(), StatusCode::NOT_FOUND);
    let under = json!({ "scope": "personal", "name": "x", "parent_id": mine });
    assert_eq!(
        code_of(send(&server, &member, post("/api/tags"), under).await).await,
        "tag_not_found"
    );
    // Not on their library either: the book isn't theirs.
    let set = send(
        &server,
        &member,
        put(&format!("/api/books/{id}/personal-tags")),
        json!({ "tag_ids": [] }),
    )
    .await;
    assert_eq!(set.status(), StatusCode::NOT_FOUND);

    let new = json!({ "scope": "catalog", "name": "Shared" });
    assert_eq!(
        code_of(send(&server, &member, post("/api/tags"), new.clone()).await).await,
        "admins_only"
    );
    let made = send(&server, &owner, post("/api/tags"), new).await;
    assert_eq!(made.status(), StatusCode::CREATED);
    let shared = id_of(&body_of(made).await).to_owned();
    let gone = delete(&format!("/api/tags/{shared}"))
        .signed(&member)
        .send(&server)
        .await;
    assert_eq!(gone.status(), StatusCode::FORBIDDEN);
    // A catalog tag can't go on your own library's tag list.
    let set = send(
        &server,
        &owner,
        put(&format!("/api/books/{id}/personal-tags")),
        json!({ "tag_ids": [shared] }),
    )
    .await;
    assert_eq!(code_of(set).await, "tag_not_found");
}
