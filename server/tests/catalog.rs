//! The shared catalog: submitting, review, libraries, removal, take-down, and members' titles.

mod common;

use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use axum::{Router, body::Body, extract::Query, http::StatusCode, routing::get as serve_get};
use common::{samples::*, *};
use fbooks::{app::App, lookup::LookupEndpoints};
use serde_json::{Value, json};
use sqlx::PgPool;

struct World {
    server: Router,
    folder: tempfile::TempDir,
    owner: String,
    admin: String,
    mel: String,
    hal: String,
    /// A catalog tag.
    tag: String,
}

async fn world(db: &PgPool) -> World {
    let (server, folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let admin = join(&server, &owner, "ada").await;
    let mel = join(&server, &owner, "mel").await;
    let hal = join(&server, &owner, "hal").await;
    sqlx::query("UPDATE users SET role = 'admin' WHERE name = 'ada'")
        .execute(db)
        .await
        .unwrap();
    let tag = new_tag(&server, &owner, "Mathematics", None).await;
    World {
        server,
        folder,
        owner,
        admin,
        mel,
        hal,
        tag,
    }
}

async fn new_tag(server: &Router, cookie: &str, name: &str, parent: Option<&str>) -> String {
    let made = post("/api/tags")
        .signed(cookie)
        .json(json!({ "scope": "catalog", "name": name, "parent_id": parent }))
        .send(server)
        .await;
    assert_eq!(made.status(), StatusCode::CREATED);
    id_of(&body_of(made).await).to_owned()
}

async fn read(server: &Router, cookie: &str, path: &str) -> Value {
    let response = get(path).cookie(cookie).send(server).await;
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    body_of(response).await
}

async fn status(server: &Router, cookie: &str, path: &str) -> u16 {
    get(path)
        .cookie(cookie)
        .send(server)
        .await
        .status()
        .as_u16()
}

async fn send(server: &Router, cookie: &str, path: &str, body: Value) -> (u16, Value) {
    let response = post(path).signed(cookie).json(body).send(server).await;
    answer(response).await
}

async fn remove(server: &Router, cookie: &str, path: &str) -> (u16, Value) {
    answer(delete(path).signed(cookie).send(server).await).await
}

async fn answer(response: axum::http::Response<Body>) -> (u16, Value) {
    let status = response.status().as_u16();
    let bytes = bytes_of(response).await;
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// Succeeds with no content.
#[track_caller]
fn done(result: (u16, Value)) {
    assert_eq!(result.0, 204, "{}", result.1);
}

#[track_caller]
fn refused(result: (u16, Value), status: u16, code: &str) {
    assert_eq!(
        (result.0, result.1["code"].as_str().unwrap_or_default()),
        (status, code),
        "{}",
        result.1
    );
}

fn form(tag: &str) -> Value {
    json!({
        "details": { "title": "Real Analysis", "author": "W. Rudin", "isbn": "9780070542358" },
        "tag_ids": [tag],
        "may_share": true,
    })
}

/// Uploads and submits. Returns the personal book's id and the catalog copy's.
async fn submitted(world: &World, cookie: &str, seed: &str) -> (String, String) {
    let book = added(&world.server, cookie, &pdf(seed), "a.pdf").await;
    let personal = id_of(&book).to_owned();
    let (status, body) = send(
        &world.server,
        cookie,
        &format!("/api/books/{personal}/submit"),
        form(&world.tag),
    )
    .await;
    assert_eq!(status, 201, "{body}");
    (personal, id_of(&body).to_owned())
}

async fn published(world: &World, cookie: &str, seed: &str) -> (String, String) {
    let (personal, copy) = submitted(world, cookie, seed).await;
    done(approve(world, &copy).await);
    (personal, copy)
}

async fn approve(world: &World, copy: &str) -> (u16, Value) {
    send(
        &world.server,
        &world.admin,
        &format!("/api/admin/submissions/{copy}/approve"),
        json!({ "tag_ids": [world.tag] }),
    )
    .await
}

async fn add(world: &World, cookie: &str, copy: &str) -> (u16, Value) {
    send(
        &world.server,
        cookie,
        &format!("/api/books/{copy}/library"),
        json!({}),
    )
    .await
}

async fn leave(world: &World, cookie: &str, copy: &str) -> (u16, Value) {
    remove(&world.server, cookie, &format!("/api/books/{copy}/library")).await
}

/// An admin does something to a catalog book.
async fn act(world: &World, copy: &str, what: &str, body: Value) -> (u16, Value) {
    send(
        &world.server,
        &world.admin,
        &format!("/api/admin/books/{copy}/{what}"),
        body,
    )
    .await
}

async fn notices(world: &World, cookie: &str) -> Vec<String> {
    read(&world.server, cookie, "/api/notices").await["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|notice| notice["kind"].as_str().unwrap().to_owned())
        .collect()
}

async fn events(db: &PgPool) -> Vec<String> {
    sqlx::query_scalar("SELECT event FROM history ORDER BY id")
        .fetch_all(db)
        .await
        .unwrap()
}

async fn library_size(world: &World, cookie: &str) -> i64 {
    read(&world.server, cookie, "/api/books").await["total"]
        .as_i64()
        .unwrap()
}

async fn sharing(world: &World, cookie: &str, personal: &str) -> Value {
    read(&world.server, cookie, &format!("/api/books/{personal}")).await["sharing"].clone()
}

async fn catalog_rows(db: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM books WHERE owner_id IS NULL")
        .fetch_one(db)
        .await
        .unwrap()
}

fn kept_files(folder: &Path) -> usize {
    std::fs::read_dir(folder.join("books"))
        .map(|shards| {
            shards
                .map(|shard| std::fs::read_dir(shard.unwrap().path()).unwrap().count())
                .sum()
        })
        .unwrap_or(0)
}

// Submitting and review --------------------------------------------------------------------------

#[sqlx::test]
async fn submitting_makes_a_separate_copy_that_waits(db: PgPool) {
    let w = world(&db).await;
    let book = added(&w.server, &w.mel, &pdf("s"), "a.pdf").await;
    let personal = id_of(&book);
    let path = format!("/api/books/{personal}/submit");

    for (change, code) in [
        (("/details/title", json!("  ")), "title_required"),
        (("/details/author", json!(null)), "author_required"),
        (("/may_share", json!(false)), "may_share_required"),
        (("/tag_ids", json!([])), "tag_required"),
    ] {
        let mut body = form(&w.tag);
        *body.pointer_mut(change.0).unwrap() = change.1;
        refused(send(&w.server, &w.mel, &path, body).await, 422, code);
    }
    // Nobody else can submit your book.
    for cookie in [&w.hal, &w.admin, &w.owner] {
        refused(
            send(&w.server, cookie, &path, form(&w.tag)).await,
            404,
            "not_found",
        );
    }
    assert_eq!(catalog_rows(&db).await, 0);

    let (code, body) = send(&w.server, &w.mel, &path, form(&w.tag)).await;
    assert_eq!(code, 201, "{body}");
    let copy = id_of(&body);
    assert_ne!(copy, personal);
    let file = format!("/api/books/{copy}/file");
    assert_eq!(status(&w.server, &w.admin, &file).await, 200);
    assert_eq!(status(&w.server, &w.hal, &file).await, 404);
    assert_eq!(status(&w.server, &w.mel, &file).await, 404, "a copy");
    assert_eq!(sharing(&w, &w.mel, personal).await["state"], "pending");
    assert_eq!(library_size(&w, &w.mel).await, 1);
    refused(add(&w, &w.admin, copy).await, 404, "not_found");

    // Editing your own book leaves what was sent as it was.
    let edited = put(&format!("/api/books/{personal}"))
        .signed(&w.mel)
        .json(json!({ "title": "My notes copy" }))
        .send(&w.server)
        .await;
    assert_eq!(edited.status(), StatusCode::OK);
    let queue = read(&w.server, &w.admin, "/api/admin/submissions").await;
    assert_eq!(queue[0]["book"]["title"], "Real Analysis");
    assert_eq!(queue[0]["book"]["isbn"], "9780070542358");
    assert_eq!(queue[0]["submitted_by"], "mel");
    assert_eq!(queue[0]["tag_ids"], json!([w.tag]));

    // The same file again, from the same person or another.
    refused(
        send(&w.server, &w.mel, &path, form(&w.tag)).await,
        409,
        "already_in_catalog",
    );
    let theirs = added(&w.server, &w.hal, &pdf("s"), "b.pdf").await;
    let again = send(
        &w.server,
        &w.hal,
        &format!("/api/books/{}/submit", id_of(&theirs)),
        form(&w.tag),
    )
    .await;
    assert!(again.1.get("book_id").is_none(), "it isn't published");
    refused(again, 409, "already_in_catalog");
    assert_eq!(
        sharing(&w, &w.hal, id_of(&theirs)).await["state"],
        "already_in_catalog"
    );

    assert_eq!(events(&db).await, ["submitted"]);
    let ticked: bool = sqlx::query_scalar("SELECT confirmed_may_share FROM history")
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(ticked);
}

#[sqlx::test]
async fn approving_publishes_with_a_suggested_tag(db: PgPool) {
    let w = world(&db).await;
    let book = added(&w.server, &w.mel, &pdf("t"), "a.pdf").await;
    let mut body = form(&w.tag);
    body["tag_ids"] = json!([]);
    body["suggested_tag"] = json!({ "name": "Measure Theory", "parent_id": w.tag });
    let (code, body) = send(
        &w.server,
        &w.mel,
        &format!("/api/books/{}/submit", id_of(&book)),
        body,
    )
    .await;
    assert_eq!(code, 201, "{body}");
    let copy = id_of(&body);
    let queue = read(&w.server, &w.admin, "/api/admin/submissions").await;
    assert_eq!(queue[0]["suggested_tag"]["name"], "Measure Theory");

    // Only admins review.
    for path in [
        "/api/admin/submissions",
        "/api/admin/history",
        "/api/admin/reports",
        "/api/admin/removed-books",
    ] {
        assert_eq!(status(&w.server, &w.mel, path).await, 403, "{path}");
    }
    let approval = format!("/api/admin/submissions/{copy}/approve");
    refused(
        send(&w.server, &w.mel, &approval, json!({})).await,
        403,
        "forbidden",
    );
    refused(
        send(&w.server, &w.admin, &approval, json!({ "tag_ids": [] })).await,
        422,
        "tag_required",
    );
    done(
        send(
            &w.server,
            &w.admin,
            &approval,
            json!({ "new_tag": { "name": "Measure theory", "parent_id": w.tag } }),
        )
        .await,
    );
    refused(
        send(
            &w.server,
            &w.admin,
            &approval,
            json!({ "tag_ids": [w.tag] }),
        )
        .await,
        409,
        "wrong_state",
    );

    let seen = read(&w.server, &w.hal, &format!("/api/books/{copy}")).await;
    assert_eq!(seen["book"]["catalog_status"], "published");
    assert_eq!(seen["catalog"]["tags"].as_array().unwrap().len(), 1);
    assert_eq!(seen["catalog"]["shared_by"], Value::Null, "members");
    let by_admin = read(&w.server, &w.admin, &format!("/api/books/{copy}")).await;
    assert_eq!(by_admin["catalog"]["shared_by"], "mel");
    assert_eq!(notices(&w, &w.mel).await, ["submission_approved"]);
    // The submitter sees their own book, not both.
    assert_eq!(library_size(&w, &w.mel).await, 1);
    assert_eq!(
        sharing(&w, &w.mel, id_of(&book)).await["state"],
        "published"
    );
    assert_eq!(events(&db).await, ["submitted", "approved"]);
}

#[sqlx::test]
async fn rejecting_deletes_the_copy_and_says_why(db: PgPool) {
    let w = world(&db).await;
    let (personal, copy) = submitted(&w, &w.mel, "r").await;
    let path = format!("/api/admin/submissions/{copy}/reject");
    refused(
        send(&w.server, &w.admin, &path, json!({ "reason": " " })).await,
        422,
        "reason_required",
    );
    done(
        send(
            &w.server,
            &w.admin,
            &path,
            json!({ "reason": "Wrong title" }),
        )
        .await,
    );
    assert_eq!(catalog_rows(&db).await, 0);
    assert_eq!(kept_files(w.folder.path()), 1, "the personal book has it");
    let state = sharing(&w, &w.mel, &personal).await;
    assert_eq!(
        (&state["state"], &state["reason"]),
        (&json!("rejected"), &json!("Wrong title"))
    );
    let told = read(&w.server, &w.mel, "/api/notices").await;
    assert_eq!(told["items"][0]["reason"], "Wrong title");
    assert_eq!(told["unread"], 1);
    let read_it = json!({ "ids": [id_of(&told["items"][0])] });
    done(send(&w.server, &w.hal, "/api/notices/read", read_it.clone()).await);
    assert_eq!(
        read(&w.server, &w.mel, "/api/notices").await["unread"],
        1,
        "only your own"
    );
    done(send(&w.server, &w.mel, "/api/notices/read", read_it).await);
    assert_eq!(read(&w.server, &w.mel, "/api/notices").await["unread"], 0);

    // It can be sent again, and if the personal book is gone by then, rejecting frees the file.
    let (code, body) = send(
        &w.server,
        &w.mel,
        &format!("/api/books/{personal}/submit"),
        form(&w.tag),
    )
    .await;
    assert_eq!(code, 201, "{body}");
    assert_eq!(sharing(&w, &w.mel, &personal).await["state"], "pending");
    let gone = remove(&w.server, &w.mel, &format!("/api/books/{personal}")).await;
    done(gone);
    assert_eq!(kept_files(w.folder.path()), 1, "the copy has it");
    let path = format!("/api/admin/submissions/{}/reject", id_of(&body));
    done(send(&w.server, &w.admin, &path, json!({ "reason": "No" })).await);
    assert_eq!(kept_files(w.folder.path()), 0);
}

#[sqlx::test]
async fn only_the_submitter_withdraws_while_it_waits(db: PgPool) {
    let w = world(&db).await;
    let (personal, copy) = submitted(&w, &w.mel, "w").await;
    let path = format!("/api/submissions/{copy}/withdraw");
    for cookie in [&w.hal, &w.admin] {
        refused(
            send(&w.server, cookie, &path, json!({})).await,
            404,
            "not_found",
        );
    }
    let mine = read(&w.server, &w.mel, "/api/submissions").await;
    assert_eq!(mine[0]["id"], copy.as_str());
    assert_eq!(mine[0]["status"], "pending");
    done(send(&w.server, &w.mel, &path, json!({})).await);
    assert_eq!(catalog_rows(&db).await, 0);
    assert_eq!(
        sharing(&w, &w.mel, &personal).await["state"],
        "not_submitted"
    );
    assert_eq!(events(&db).await, ["submitted", "withdrawn"]);

    let (_, copy) = published(&w, &w.mel, "w2").await;
    let path = format!("/api/submissions/{copy}/withdraw");
    refused(
        send(&w.server, &w.mel, &path, json!({})).await,
        409,
        "wrong_state",
    );
}

#[sqlx::test]
async fn two_at_once_cannot_both_win(db: PgPool) {
    let w = world(&db).await;
    for round in 0..8 {
        // Two members submit the same file.
        let seed = format!("race{round}");
        let one = added(&w.server, &w.mel, &pdf(&seed), "a.pdf").await;
        let two = added(&w.server, &w.hal, &pdf(&seed), "b.pdf").await;
        let paths = [&one, &two].map(|book| format!("/api/books/{}/submit", id_of(book)));
        let (a, b) = tokio::join!(
            send(&w.server, &w.mel, &paths[0], form(&w.tag)),
            send(&w.server, &w.hal, &paths[1], form(&w.tag)),
        );
        let mut codes = [a.0, b.0];
        codes.sort();
        assert_eq!(codes, [201, 409], "{} {}", a.1, b.1);

        // The submitter withdraws as the admin approves.
        let (cookie, copy) = if a.0 == 201 {
            (&w.mel, id_of(&a.1))
        } else {
            (&w.hal, id_of(&b.1))
        };
        let withdraw = format!("/api/submissions/{copy}/withdraw");
        let (approved, withdrawn) = tokio::join!(
            approve(&w, copy),
            send(&w.server, cookie, &withdraw, json!({})),
        );
        let wins = [approved.0, withdrawn.0]
            .into_iter()
            .filter(|&code| code == 204)
            .count();
        assert_eq!(wins, 1, "{approved:?} {withdrawn:?}");
    }
}

// Libraries, removal and take-down ---------------------------------------------------------------

#[sqlx::test]
async fn adding_and_removing_catalog_books(db: PgPool) {
    let w = world(&db).await;
    let (personal, copy) = published(&w, &w.mel, "l").await;

    done(add(&w, &w.hal, &copy).await);
    done(add(&w, &w.hal, &copy).await);
    assert_eq!(library_size(&w, &w.hal).await, 1);
    let listed = read(&w.server, &w.hal, "/api/books").await;
    assert_eq!(listed["items"][0]["is_catalog"], true);
    done(leave(&w, &w.hal, &copy).await);
    refused(leave(&w, &w.hal, &copy).await, 404, "not_found");
    refused(leave(&w, &w.mel, &personal).await, 409, "delete_instead");

    // Someone with their own copy is told, and chooses.
    let again = add(&w, &w.mel, &copy).await;
    assert_eq!(again.1["book_id"], personal.as_str());
    refused(again, 409, "already_yours");
    // Reading it doesn't put it next to their own.
    let progress = put(&format!("/api/books/{copy}/progress"))
        .signed(&w.mel)
        .json(json!({ "locator": "1", "percent": 10.0, "base_revision": 0 }))
        .send(&w.server)
        .await;
    assert_eq!(progress.status(), StatusCode::OK);
    assert_eq!(library_size(&w, &w.mel).await, 1);
    done(
        send(
            &w.server,
            &w.mel,
            &format!("/api/books/{copy}/library?anyway=true"),
            json!({}),
        )
        .await,
    );
    assert_eq!(library_size(&w, &w.mel).await, 2);

    // Starting to read adds it for anyone else.
    let progress = put(&format!("/api/books/{copy}/progress"))
        .signed(&w.hal)
        .json(json!({ "locator": "1", "percent": 10.0, "base_revision": 0 }))
        .send(&w.server)
        .await;
    assert_eq!(progress.status(), StatusCode::OK);
    assert_eq!(library_size(&w, &w.hal).await, 1);
}

#[sqlx::test]
async fn removal_keeps_it_for_those_who_have_it(db: PgPool) {
    let w = world(&db).await;
    let (personal, copy) = published(&w, &w.mel, "k").await;
    done(add(&w, &w.hal, &copy).await);
    let path = format!("/api/books/{copy}/file");

    refused(
        send(
            &w.server,
            &w.mel,
            &format!("/api/admin/books/{copy}/remove"),
            json!({}),
        )
        .await,
        403,
        "forbidden",
    );
    done(act(&w, &copy, "remove", json!({ "note": "Old scan" })).await);
    assert_eq!(status(&w.server, &w.hal, &path).await, 200);
    assert_eq!(status(&w.server, &w.admin, &path).await, 200);
    assert_eq!(status(&w.server, &w.mel, &path).await, 404);
    refused(add(&w, &w.mel, &copy).await, 404, "not_found");
    assert_eq!(notices(&w, &w.mel).await[0], "catalog_book_removed");
    let list = read(&w.server, &w.admin, "/api/admin/removed-books").await;
    assert_eq!(list[0]["readers"], 1);
    assert_eq!(read(&w.server, &w.hal, "/api/catalog").await["total"], 0);

    done(act(&w, &copy, "restore", json!({})).await);
    assert_eq!(status(&w.server, &w.mel, &path).await, 200);
    done(act(&w, &copy, "remove", json!({})).await);

    // The last to let go deletes it; the submitter's own book keeps the file.
    done(leave(&w, &w.hal, &copy).await);
    assert_eq!(catalog_rows(&db).await, 0);
    assert_eq!(status(&w.server, &w.admin, &path).await, 404);
    assert_eq!(kept_files(w.folder.path()), 1);
    assert_eq!(
        status(&w.server, &w.mel, &format!("/api/books/{personal}")).await,
        200
    );
    assert_eq!(
        events(&db).await,
        ["submitted", "approved", "removed", "restored", "removed"]
    );
}

#[sqlx::test]
async fn a_removed_book_nobody_has_goes_at_once(db: PgPool) {
    let w = world(&db).await;
    let (personal, copy) = published(&w, &w.mel, "n").await;
    done(remove(&w.server, &w.mel, &format!("/api/books/{personal}")).await);
    done(act(&w, &copy, "remove", json!({})).await);
    assert_eq!(catalog_rows(&db).await, 0);
    assert_eq!(kept_files(w.folder.path()), 0);
}

#[sqlx::test]
async fn the_last_two_readers_leaving_at_once_still_delete_it(db: PgPool) {
    let w = world(&db).await;
    for round in 0..8 {
        let (_, copy) = published(&w, &w.mel, &format!("two{round}")).await;
        done(add(&w, &w.hal, &copy).await);
        done(add(&w, &w.admin, &copy).await);
        done(act(&w, &copy, "remove", json!({})).await);
        let (a, b) = tokio::join!(leave(&w, &w.hal, &copy), leave(&w, &w.admin, &copy));
        done(a);
        done(b);
        assert_eq!(catalog_rows(&db).await, 0, "round {round}");
    }
}

#[sqlx::test]
async fn a_removed_book_is_not_restored_beside_another_copy(db: PgPool) {
    let w = world(&db).await;
    let (personal, old) = published(&w, &w.mel, "x").await;
    done(add(&w, &w.hal, &old).await);
    done(act(&w, &old, "remove", json!({})).await);
    let (code, body) = send(
        &w.server,
        &w.mel,
        &format!("/api/books/{personal}/submit"),
        form(&w.tag),
    )
    .await;
    assert_eq!(code, 201, "{body}");
    refused(
        act(&w, &old, "restore", json!({})).await,
        409,
        "already_in_catalog",
    );
}

#[sqlx::test]
async fn the_submitter_asks_and_an_admin_decides(db: PgPool) {
    let w = world(&db).await;
    let (_, copy) = published(&w, &w.mel, "q").await;
    done(add(&w, &w.hal, &copy).await);
    let path = format!("/api/submissions/{copy}/removal-request");
    refused(
        send(&w.server, &w.hal, &path, json!({ "reason": "mine" })).await,
        404,
        "not_found",
    );
    refused(
        send(&w.server, &w.mel, &path, json!({ "reason": "" })).await,
        422,
        "reason_required",
    );
    done(
        send(
            &w.server,
            &w.mel,
            &path,
            json!({ "reason": "A better scan exists" }),
        )
        .await,
    );
    done(send(&w.server, &w.mel, &path, json!({ "reason": "Again" })).await);
    let open = read(&w.server, &w.admin, "/api/admin/removal-requests").await;
    assert_eq!(open.as_array().unwrap().len(), 1);
    assert_eq!(open[0]["by"], "mel");
    let seen = read(&w.server, &w.mel, &format!("/api/books/{copy}")).await;
    assert_eq!(seen["catalog"]["removal_requested"], true);

    let refuse = format!("/api/admin/removal-requests/{}/refuse", id_of(&open[0]));
    done(send(&w.server, &w.admin, &refuse, json!({ "note": "Not yet" })).await);
    refused(
        send(&w.server, &w.admin, &refuse, json!({})).await,
        409,
        "wrong_state",
    );
    assert_eq!(notices(&w, &w.mel).await[0], "removal_refused");

    done(send(&w.server, &w.mel, &path, json!({ "reason": "Please" })).await);
    let open = read(&w.server, &w.admin, "/api/admin/removal-requests").await;
    let approve = format!("/api/admin/removal-requests/{}/approve", id_of(&open[0]));
    done(send(&w.server, &w.admin, &approve, json!({})).await);
    assert_eq!(notices(&w, &w.mel).await[0], "removal_approved");
    assert_eq!(
        status(&w.server, &w.hal, &format!("/api/books/{copy}/file")).await,
        200,
        "members keep it"
    );
    assert_eq!(
        events(&db).await[2..],
        [
            "removal_requested",
            "removal_refused",
            "removal_requested",
            "removal_approved"
        ]
    );
}

#[sqlx::test]
async fn taking_down_removes_it_from_everyone_and_blocks_the_file(db: PgPool) {
    let w = world(&db).await;
    let (personal, copy) = published(&w, &w.mel, "d").await;
    done(add(&w, &w.hal, &copy).await);
    let report = format!("/api/books/{copy}/report");
    done(send(&w.server, &w.hal, &report, json!({ "reason": "Not ours" })).await);

    refused(
        act(&w, &copy, "takedown", json!({ "reason": "" })).await,
        422,
        "reason_required",
    );
    done(act(&w, &copy, "takedown", json!({ "reason": "Copyright" })).await);
    // Final: there is nothing left to restore.
    refused(act(&w, &copy, "restore", json!({})).await, 404, "not_found");
    assert_eq!(catalog_rows(&db).await, 0);
    assert_eq!(library_size(&w, &w.hal).await, 0);
    assert_eq!(library_size(&w, &w.mel).await, 1, "their own copy stays");
    assert_eq!(kept_files(w.folder.path()), 1);
    assert_eq!(notices(&w, &w.hal).await, ["catalog_book_taken_down"]);
    assert_eq!(notices(&w, &w.mel).await[0], "catalog_book_taken_down");
    assert_eq!(
        read(&w.server, &w.admin, "/api/admin/reports").await,
        json!([])
    );

    let state = sharing(&w, &w.mel, &personal).await;
    assert_eq!(
        (&state["state"], &state["reason"]),
        (&json!("blocked"), &json!("Copyright"))
    );
    refused(
        send(
            &w.server,
            &w.mel,
            &format!("/api/books/{personal}/submit"),
            form(&w.tag),
        )
        .await,
        409,
        "file_blocked",
    );
    assert_eq!(events(&db).await, ["submitted", "approved", "taken_down"]);
}

#[sqlx::test]
async fn any_admin_manages_any_catalog_book_whoever_submitted_it(db: PgPool) {
    let w = world(&db).await;
    // The owner's, then an admin's own: approved and removed by an admin all the same.
    for (submitter, seed) in [(&w.owner, "by-owner"), (&w.admin, "by-admin")] {
        let (_, copy) = published(&w, submitter, seed).await;
        done(act(&w, &copy, "remove", json!({})).await);
    }
}

#[sqlx::test]
async fn a_waiting_book_is_rejected_not_taken_down(db: PgPool) {
    let w = world(&db).await;
    let (_, copy) = submitted(&w, &w.mel, "p").await;
    refused(
        act(&w, &copy, "takedown", json!({ "reason": "x" })).await,
        409,
        "wrong_state",
    );
}

#[sqlx::test]
async fn adding_during_a_take_down_leaves_nothing_behind(db: PgPool) {
    let w = world(&db).await;
    for round in 0..8 {
        let (_, copy) = published(&w, &w.mel, &format!("td{round}")).await;
        let (added, taken) = tokio::join!(
            add(&w, &w.hal, &copy),
            act(&w, &copy, "takedown", json!({ "reason": "x" })),
        );
        done(taken);
        assert!([204, 404].contains(&added.0), "{added:?}");
        assert_eq!(library_size(&w, &w.hal).await, 0, "round {round}");
    }
}

#[sqlx::test]
async fn reports_are_one_each_and_can_be_dismissed(db: PgPool) {
    let w = world(&db).await;
    let (_, copy) = published(&w, &w.mel, "rep").await;
    let path = format!("/api/books/{copy}/report");
    done(send(&w.server, &w.hal, &path, json!({ "reason": "Blurry" })).await);
    done(
        send(
            &w.server,
            &w.hal,
            &path,
            json!({ "reason": "Still blurry" }),
        )
        .await,
    );
    let open = read(&w.server, &w.admin, "/api/admin/reports").await;
    assert_eq!(open.as_array().unwrap().len(), 1);
    assert_eq!(open[0]["by"], "hal");
    let dismiss = format!("/api/admin/reports/{}/dismiss", id_of(&open[0]));
    done(send(&w.server, &w.admin, &dismiss, json!({})).await);
    assert_eq!(
        read(&w.server, &w.admin, "/api/admin/reports").await,
        json!([])
    );
}

/// The file of a book with downloads off, as asked for.
async fn file_status(world: &World, cookie: &str, copy: &str, query: &str, mode: &str) -> u16 {
    get(&format!("/api/books/{copy}/file{query}"))
        .cookie(cookie)
        .header("sec-fetch-mode", mode)
        .send(&world.server)
        .await
        .status()
        .as_u16()
}

#[sqlx::test]
async fn an_admin_makes_a_catalog_book_read_only(db: PgPool) {
    let w = world(&db).await;
    let (personal, copy) = published(&w, &w.mel, "ro").await;
    done(add(&w, &w.hal, &copy).await);
    let allowed = |seen: Value| seen["book"]["downloads_allowed"].clone();
    let book = format!("/api/books/{copy}");
    assert_eq!(allowed(read(&w.server, &w.hal, &book).await), true);

    // Only admins may change it, and only on a catalog book.
    let off = json!({ "allowed": false });
    let path = format!("/api/admin/books/{copy}/downloads");
    let by_member = put(&path)
        .signed(&w.hal)
        .json(off.clone())
        .send(&w.server)
        .await;
    assert_eq!(by_member.status(), StatusCode::FORBIDDEN);
    let on_personal = put(&format!("/api/admin/books/{personal}/downloads"))
        .signed(&w.admin)
        .json(off.clone())
        .send(&w.server)
        .await;
    assert_eq!(on_personal.status(), StatusCode::NOT_FOUND);
    for _ in 0..2 {
        let response = put(&path)
            .signed(&w.admin)
            .json(off.clone())
            .send(&w.server)
            .await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }
    assert_eq!(allowed(read(&w.server, &w.hal, &book).await), false);

    // The reader still gets it; saving it, or opening it in a tab, does not. For everyone.
    for cookie in [&w.hal, &w.admin, &w.owner] {
        assert_eq!(file_status(&w, cookie, &copy, "", "cors").await, 200);
        assert_eq!(
            file_status(&w, cookie, &copy, "?download=true", "cors").await,
            403
        );
        assert_eq!(file_status(&w, cookie, &copy, "", "navigate").await, 403);
    }
    // So the browser keeps the reader's copy apart from one opened in a tab.
    let read = get(&format!("/api/books/{copy}/file"))
        .cookie(&w.hal)
        .send(&w.server)
        .await;
    assert_eq!(read.headers()["vary"], "Sec-Fetch-Mode");
    // The submitter's own copy is theirs, and stays theirs to save.
    let own = file_status(&w, &w.mel, &personal, "?download=true", "navigate").await;
    assert_eq!(own, 200);

    let on = put(&path)
        .signed(&w.owner)
        .json(json!({ "allowed": true }))
        .send(&w.server)
        .await;
    assert_eq!(on.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        file_status(&w, &w.hal, &copy, "?download=true", "navigate").await,
        200
    );
    let toggles: Vec<String> = events(&db)
        .await
        .into_iter()
        .filter(|event| event.starts_with("downloads_"))
        .collect();
    assert_eq!(toggles, ["downloads_turned_off", "downloads_turned_on"]);
}

// Browsing ---------------------------------------------------------------------------------------

#[sqlx::test]
async fn the_catalog_is_searched_by_words_and_tags(db: PgPool) {
    let w = world(&db).await;
    let analysis = new_tag(&w.server, &w.owner, "Analysis", Some(&w.tag)).await;
    let history = new_tag(&w.server, &w.owner, "History", None).await;
    let named = patch(&format!("/api/tags/{analysis}"))
        .signed(&w.owner)
        .json(json!({ "aliases": ["calculus"] }))
        .send(&w.server)
        .await;
    assert_eq!(named.status(), StatusCode::NO_CONTENT);
    let (_, first) = published(&w, &w.mel, "b1").await;
    let (_, second) = published(&w, &w.mel, "b2").await;
    done(act(&w, &second, "editions", json!({ "other_id": first })).await);
    let retagged = put(&format!("/api/admin/books/{first}/tags"))
        .signed(&w.admin)
        .json(json!({ "tag_ids": [analysis] }))
        .send(&w.server)
        .await;
    assert_eq!(retagged.status(), StatusCode::NO_CONTENT);
    done(add(&w, &w.hal, &first).await);

    let ids = |page: &Value| -> Vec<String> {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| id_of(&item["book"]).to_owned())
            .collect()
    };
    let find =
        async |query: String| ids(&read(&w.server, &w.hal, &format!("/api/catalog?{query}")).await);
    assert_eq!(find("".into()).await, [second.clone(), first.clone()]);
    assert_eq!(find("sort=popular".into()).await[0], first);
    assert_eq!(find("q=rudi".into()).await.len(), 2);
    assert_eq!(find("q=9780070542358".into()).await.len(), 2);
    assert_eq!(find("q=calcul".into()).await, std::slice::from_ref(&first));
    assert_eq!(find("q=zzz".into()).await.len(), 0);
    // A tag finds what is under it.
    assert_eq!(find(format!("tag={}", w.tag)).await.len(), 2);
    assert_eq!(
        find(format!("tag={analysis}")).await,
        std::slice::from_ref(&first)
    );
    assert_eq!(find(format!("tag={history}")).await.len(), 0);
    assert_eq!(find("format=epub".into()).await.len(), 0);
    assert_eq!(find("format=pdf".into()).await.len(), 2);

    let page = read(&w.server, &w.hal, "/api/catalog?sort=popular").await;
    assert_eq!(page["items"][0]["readers"], 1);
    assert_eq!(page["items"][0]["book"]["in_library"], true);
    let shelves = read(&w.server, &w.hal, "/api/catalog/shelves").await;
    assert_eq!(shelves[0]["name"], "Mathematics");
    assert_eq!(shelves[0]["total"], 2);
    assert_eq!(shelves.as_array().unwrap().len(), 1);

    let seen = read(&w.server, &w.hal, &format!("/api/books/{second}")).await;
    assert_eq!(seen["catalog"]["editions"][0]["id"], first.as_str());
    done(
        remove(
            &w.server,
            &w.admin,
            &format!("/api/admin/books/{second}/editions"),
        )
        .await,
    );
    let seen = read(&w.server, &w.hal, &format!("/api/books/{first}")).await;
    assert_eq!(seen["catalog"]["editions"], json!([]));
}

// Members' titles ---------------------------------------------------------------------------

#[sqlx::test]
async fn admins_see_titles_of_members_books_and_remove_them_with_a_reason(db: PgPool) {
    let w = world(&db).await;
    let members = read(&w.server, &w.owner, "/api/admin/members").await;
    let id_named = |name: &str| {
        members
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == name)
            .map(|m| id_of(m).to_owned())
            .unwrap()
    };
    let [owner, ada, mel] = ["owner", "ada", "mel"].map(id_named);
    let mels = added(&w.server, &w.mel, &pdf("m"), "a.pdf").await;
    let adas = added(&w.server, &w.admin, &pdf("a"), "a.pdf").await;
    added(&w.server, &w.owner, &pdf("o"), "a.pdf").await;
    let titles = |id: &str| format!("/api/admin/members/{id}/books");

    let seen = read(&w.server, &w.admin, &titles(&mel)).await;
    assert_eq!(
        seen,
        json!([{ "id": id_of(&mels), "title": "Real Analysis" }]),
        "titles and nothing else"
    );
    for (cookie, whose, expected) in [
        (&w.hal, &mel, 403),
        (&w.admin, &ada, 403),
        (&w.admin, &owner, 403),
        (&w.owner, &ada, 200),
        (&w.owner, &owner, 403),
    ] {
        assert_eq!(status(&w.server, cookie, &titles(whose)).await, expected);
    }
    let take = |who: &str, book: &Value| format!("{}/{}", titles(who), id_of(book));
    let delete_with = async |cookie: &str, path: String, reason: &str| {
        let response = delete(&path)
            .signed(cookie)
            .json(json!({ "reason": reason }))
            .send(&w.server)
            .await;
        answer(response).await
    };
    refused(
        delete_with(&w.admin, take(&mel, &mels), " ").await,
        422,
        "reason_required",
    );
    refused(
        delete_with(&w.admin, take(&ada, &adas), "x").await,
        403,
        "forbidden",
    );
    // A book named under someone else is not found.
    refused(
        delete_with(&w.admin, take(&mel, &adas), "x").await,
        404,
        "not_found",
    );
    done(delete_with(&w.admin, take(&mel, &mels), "Not allowed here").await);
    done(delete_with(&w.owner, take(&ada, &adas), "Too big").await);
    assert_eq!(library_size(&w, &w.mel).await, 0);
    assert_eq!(kept_files(w.folder.path()), 1, "only the owner's is left");
    let told = read(&w.server, &w.mel, "/api/notices").await;
    assert_eq!(told["items"][0]["kind"], "personal_book_removed");
    assert_eq!(told["items"][0]["reason"], "Not allowed here");

    // Another admin doesn't learn the titles of admins' books from the history.
    let by_owner = read(&w.server, &w.owner, "/api/admin/history").await;
    assert_eq!(by_owner["entries"].as_array().unwrap().len(), 2);
    let oto = join(&w.server, &w.owner, "oto").await;
    sqlx::query("UPDATE users SET role = 'admin' WHERE name = 'oto'")
        .execute(&db)
        .await
        .unwrap();
    let by_other = read(&w.server, &oto, "/api/admin/history").await;
    assert_eq!(by_other["entries"].as_array().unwrap().len(), 1);
    assert_eq!(by_other["entries"][0]["subject_name"], "mel");
}

// Fetch details ----------------------------------------------------------------------------------

type Asked = Arc<Mutex<Vec<(&'static str, Vec<(String, String)>)>>>;

/// Open Library and Crossref, answering what they are told to and noting what they are asked.
async fn stand_in(open_library: Value, crossref: Value) -> (LookupEndpoints, Asked) {
    let asked = Asked::default();
    let note = |name: &'static str, answer: Value, asked: Asked| {
        serve_get(
            move |Query(query): Query<Vec<(String, String)>>| async move {
                asked.lock().unwrap().push((name, query));
                match answer {
                    Value::Null => Err(StatusCode::SERVICE_UNAVAILABLE),
                    answer => Ok(axum::Json(answer)),
                }
            },
        )
    };
    let routes = Router::new()
        .route("/ol", note("ol", open_library, asked.clone()))
        .route("/crossref", note("crossref", crossref, asked.clone()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
    let endpoints = LookupEndpoints {
        open_library: format!("http://{address}/ol"),
        crossref: format!("http://{address}/crossref"),
    };
    (endpoints, asked)
}

async fn looking(
    db: PgPool,
    endpoints: LookupEndpoints,
    extra: &[(&str, &str)],
) -> (Router, String) {
    let mut app = App::new(settings(extra), db);
    app.lookup = Arc::new(endpoints);
    let server = serve(app);
    let cookie = owner(&server).await;
    (server, cookie)
}

const LOOKUP: &str = "/api/book-details/lookup";

#[sqlx::test]
async fn details_come_from_open_library_and_only_the_isbn_is_sent(db: PgPool) {
    let found = json!({ "docs": [{
        "title": "Principles of Mathematical Analysis",
        "author_name": ["Walter Rudin"],
        "first_publish_year": 1953,
        "editions": { "docs": [{
            "title": "Principles of mathematical analysis",
            "publisher": ["McGraw-Hill"],
            "publish_date": ["June 1976"],
            "language": ["eng"],
        }] },
    }] });
    let (endpoints, asked) = stand_in(found, Value::Null).await;
    let (server, cookie) = looking(db, endpoints, &[]).await;
    let (code, body) = send(
        &server,
        &cookie,
        LOOKUP,
        json!({ "isbn": "978-0-07-054235-8", "title": "private notes" }),
    )
    .await;
    assert_eq!(code, 200, "{body}");
    assert_eq!(
        body["results"],
        json!([{
            "title": "Principles of mathematical analysis",
            "author": "Walter Rudin",
            "publisher": "McGraw-Hill",
            "published_year": 1976,
            "isbn": "9780070542358",
            "language": "en",
        }])
    );
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1);
    assert!(
        asked[0]
            .1
            .contains(&("q".into(), "isbn:9780070542358".into()))
    );
    assert!(!format!("{:?}", asked[0]).contains("private"));
}

#[sqlx::test]
async fn crossref_is_asked_when_open_library_has_nothing(db: PgPool) {
    let second = json!({ "message": { "items": [{
        "title": ["Topology"],
        "subtitle": ["A First Course"],
        "editor": [{ "given": "James", "family": "Munkres" }],
        "publisher": "Prentice Hall",
        "published": { "date-parts": [[2000, 1]] },
        "ISBN": ["978-0-13-181629-9"],
    }] } });
    let (endpoints, asked) = stand_in(json!({ "docs": [] }), second).await;
    let (server, cookie) = looking(db, endpoints, &[]).await;
    let (code, body) = send(&server, &cookie, LOOKUP, json!({ "title": "Topology" })).await;
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["results"][0]["title"], "Topology: A First Course");
    assert_eq!(body["results"][0]["author"], "James Munkres");
    assert_eq!(body["results"][0]["published_year"], 2000);
    assert_eq!(body["results"][0]["isbn"], "9780131816299");
    let names: Vec<_> = asked.lock().unwrap().iter().map(|a| a.0).collect();
    assert_eq!(names, ["ol", "crossref"]);
}

#[sqlx::test]
async fn lookups_fail_plainly_and_are_limited(db: PgPool) {
    let (endpoints, asked) = stand_in(Value::Null, Value::Null).await;
    let limit = [("FBOOKS_MAX_DETAIL_LOOKUPS_PER_HOUR", "1")];
    let (server, cookie) = looking(db, endpoints, &limit).await;
    refused(
        send(&server, &cookie, LOOKUP, json!({ "isbn": "12" })).await,
        422,
        "invalid_isbn",
    );
    refused(
        send(&server, &cookie, LOOKUP, json!({})).await,
        422,
        "title_required",
    );
    assert_eq!(asked.lock().unwrap().len(), 0);
    refused(
        send(&server, &cookie, LOOKUP, json!({ "title": "x" })).await,
        502,
        "lookup_unavailable",
    );
    let (code, _) = send(&server, &cookie, LOOKUP, json!({ "title": "x" })).await;
    assert_eq!(code, 429);
}

#[sqlx::test]
async fn the_catalog_keeps_the_type_a_book_is_submitted_with(db: PgPool) {
    let world = world(&db).await;
    let book = added(&world.server, &world.mel, &pdf("typed"), "a.pdf").await;
    let mut form = form(&world.tag);
    form["details"]["document_type"] = json!("textbook");
    let path = format!("/api/books/{}/submit", id_of(&book));
    let (status, copy) = send(&world.server, &world.mel, &path, form).await;
    assert_eq!(status, 201, "{copy}");
    done(approve(&world, id_of(&copy)).await);
    published(&world, &world.hal, "untyped").await;

    let page = async |query: &str| {
        let path = format!("/api/catalog?{query}");
        let page = read(&world.server, &world.hal, &path).await;
        let types: Vec<Value> = page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["book"]["document_type"].clone())
            .collect();
        (types, page["total"].as_i64().unwrap())
    };
    assert_eq!(
        page("document_type=textbook").await,
        (vec![json!("textbook")], 1)
    );
    assert_eq!(page("document_type=textbook&offset=9").await, (vec![], 1));
    assert_eq!(page("untyped=true").await, (vec![Value::Null], 1));
    assert_eq!(page("document_type=paper").await, (vec![], 0));

    let counts = read(&world.server, &world.hal, "/api/catalog/types").await;
    let mut counts: Vec<String> = counts
        .as_array()
        .unwrap()
        .iter()
        .map(|row| format!("{} {}", row["document_type"], row["count"]))
        .collect();
    counts.sort();
    assert_eq!(counts, ["\"textbook\" 1", "null 1"]);
}
