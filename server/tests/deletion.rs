//! Deleting accounts (#15): soft, hard and deleting yourself, the download, and the purge.

mod common;

use std::{
    io::{Cursor, Read},
    path::Path,
};

use axum::{Router, body::Body, http::Response};
use common::{samples::*, *};
use fbooks::{app::App, deletion, terms};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

struct World {
    server: Router,
    /// The same server, for what runs on a timer.
    app: App,
    folder: tempfile::TempDir,
    owner: String,
    /// Admins.
    ada: String,
    oto: String,
    /// Members.
    mel: String,
    hal: String,
    /// A catalog tag.
    tag: String,
}

async fn world(db: &PgPool) -> World {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_str().unwrap();
    let app = App::new(settings(&[("FBOOKS_FILE_STORAGE_DIR", path)]), db.clone());
    let server = serve(app.clone());
    let owner = owner(&server).await;
    let ada = join(&server, &owner, "ada").await;
    let oto = join(&server, &owner, "oto").await;
    let mel = join(&server, &owner, "mel").await;
    let hal = join(&server, &owner, "hal").await;
    sqlx::query("UPDATE users SET role = 'admin' WHERE name IN ('ada', 'oto')")
        .execute(db)
        .await
        .unwrap();
    let made = post("/api/tags")
        .signed(&owner)
        .json(json!({ "scope": "catalog", "name": "Mathematics" }))
        .send(&server)
        .await;
    let tag = id_of(&body_of(made).await).to_owned();
    World {
        server,
        app,
        folder,
        owner,
        ada,
        oto,
        mel,
        hal,
        tag,
    }
}

async fn answer(response: Response<Body>) -> (u16, Value) {
    let status = response.status().as_u16();
    let bytes = bytes_of(response).await;
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn send(w: &World, cookie: &str, path: &str, body: Value) -> (u16, Value) {
    answer(post(path).signed(cookie).json(body).send(&w.server).await).await
}

async fn del(w: &World, cookie: &str, path: &str) -> (u16, Value) {
    answer(delete(path).signed(cookie).send(&w.server).await).await
}

async fn read(w: &World, cookie: &str, path: &str) -> (u16, Value) {
    answer(get(path).cookie(cookie).send(&w.server).await).await
}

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

async fn user_id(db: &PgPool, name: &'static str) -> Uuid {
    sqlx::query_scalar("SELECT id FROM users WHERE name = $1")
        .bind(name)
        .fetch_one(db)
        .await
        .unwrap()
}

async fn count(db: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(db).await.unwrap()
}

/// Soft deletes.
async fn remove(w: &World, by: &str, id: Uuid, reason: &str) -> (u16, Value) {
    let path = format!("/api/admin/members/{id}/remove");
    send(w, by, &path, json!({ "reason": reason })).await
}

async fn undo(w: &World, by: &str, id: Uuid) -> (u16, Value) {
    let path = format!("/api/admin/members/{id}/undo-removal");
    send(w, by, &path, json!({})).await
}

async fn hard_delete(w: &World, by: &str, id: Uuid) -> (u16, Value) {
    del(w, by, &format!("/api/admin/members/{id}")).await
}

async fn delete_myself(w: &World, cookie: &str) -> (u16, Value) {
    del(w, cookie, "/api/account").await
}

/// Lets the download time run out.
async fn time_passes(db: &PgPool) {
    sqlx::query(
        "UPDATE users SET purge_after = now() - interval '1 minute' WHERE purge_after IS NOT NULL",
    )
    .execute(db)
    .await
    .unwrap();
}

async fn upload_book(w: &World, cookie: &str, seed: &str) -> String {
    id_of(&added(&w.server, cookie, &pdf(seed), "a.pdf").await).to_owned()
}

async fn bookmark(w: &World, cookie: &str, book: &str) {
    let path = format!("/api/books/{book}/annotations");
    let body = json!({ "kind": "bookmark", "locator": "p3@0.250", "percent": 12.5,
                       "label": "Page 3 / 20" });
    let (status, body) = send(w, cookie, &path, body).await;
    assert_eq!(status, 201, "{body}");
}

/// Submits a personal book and returns the catalog copy's id.
async fn submit(w: &World, cookie: &str, personal: &str) -> String {
    let form = json!({
        "details": { "title": "Real Analysis", "author": "W. Rudin" },
        "tag_ids": [w.tag],
        "may_share": true,
    });
    let (status, body) = send(w, cookie, &format!("/api/books/{personal}/submit"), form).await;
    assert_eq!(status, 201, "{body}");
    id_of(&body).to_owned()
}

async fn publish(w: &World, copy: &str) {
    let path = format!("/api/admin/submissions/{copy}/approve");
    done(send(w, &w.owner, &path, json!({ "tag_ids": [w.tag] })).await);
}

async fn add(w: &World, cookie: &str, copy: &str) {
    done(send(w, cookie, &format!("/api/books/{copy}/library"), json!({})).await);
}

fn kept_files(folder: &Path) -> usize {
    let books = folder.join("books");
    std::fs::read_dir(books).map_or(0, |shards| {
        shards
            .map(|shard| std::fs::read_dir(shard.unwrap().path()).unwrap().count())
            .sum()
    })
}

/// The download, as names and contents.
async fn download(w: &World, cookie: &str) -> Vec<(String, Vec<u8>)> {
    let response = get("/api/account/download")
        .cookie(cookie)
        .header("range", "bytes=10-20")
        .send(&w.server)
        .await;
    // Always the whole zip: parts of two different builds must never be joined.
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["content-type"], "application/zip");
    assert_eq!(
        response.headers()["content-disposition"],
        "attachment; filename=\"fbooks.zip\""
    );
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes_of(response).await)).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut entry = archive.by_index(index).unwrap();
            let mut content = Vec::new();
            entry.read_to_end(&mut content).unwrap();
            (entry.name().unwrap().into_owned(), content)
        })
        .collect()
}

/// `event`, actor's name, subject's name, reason: account events only.
async fn account_history(db: &PgPool) -> Vec<(String, String, String, Option<String>)> {
    sqlx::query_as(
        "SELECT event, actor_name, subject_name, reason FROM history
         WHERE event LIKE 'account%' ORDER BY id",
    )
    .fetch_all(db)
    .await
    .unwrap()
}

fn event(
    event: &str,
    actor: &str,
    subject: &str,
    reason: Option<&str>,
) -> (String, String, String, Option<String>) {
    (
        event.into(),
        actor.into(),
        subject.into(),
        reason.map(str::to_owned),
    )
}

async fn sign_in_again(w: &World, name: &str) -> Response<Body> {
    test_sign_in(
        &w.server,
        json!({ "identity": name, "email": format!("{name}@example.com") }),
    )
    .await
}

/// Tries to join again with an invite made by `by`.
async fn rejoin(w: &World, by: &str, name: &str) -> (u16, Value) {
    let token = invite(&w.server, by, json!({})).await;
    let body = json!({ "identity": name, "email": format!("{name}@example.com"), "invite": token });
    answer(test_sign_in(&w.server, body).await).await
}

// Soft delete ------------------------------------------------------------------------------------

#[sqlx::test]
async fn someone_removed_can_only_download(db: PgPool) {
    let w = world(&db).await;
    let mel = user_id(&db, "mel").await;
    let book = upload_book(&w, &w.mel, "mel-1").await;
    bookmark(&w, &w.mel, &book).await;

    refused(remove(&w, &w.ada, mel, "  ").await, 422, "reason_required");
    done(remove(&w, &w.ada, mel, "Shared the link around").await);
    refused(remove(&w, &w.ada, mel, "Again").await, 409, "wrong_state");

    // The reason is shown to them, with how long they have.
    let seen = me(&w.server, &w.mel).await;
    assert_eq!(seen["leaving"]["reason"], "Shared the link around");
    let seven_days: bool = sqlx::query_scalar(
        "SELECT purge_after = deleted_at + interval '7 days' FROM users WHERE id = $1",
    )
    .bind(mel)
    .fetch_one(&db)
    .await
    .unwrap();
    assert!(seven_days);

    refused(read(&w, &w.mel, "/api/books").await, 403, "account_leaving");
    refused(
        read(&w, &w.mel, &format!("/api/books/{book}/file")).await,
        403,
        "account_leaving",
    );
    refused(delete_myself(&w, &w.mel).await, 403, "account_leaving");

    // Signing in still works, for the download alone.
    let again = sign_in_again(&w, "mel").await;
    assert_eq!(again.status(), 204);
    let files = download(&w, &cookie_from(&again)).await;
    assert_eq!(
        files
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["books/Real Analysis.pdf", "notes.md"]
    );
    assert_eq!(files[0].1, pdf("mel-1"));
    let notes = String::from_utf8(files[1].1.clone()).unwrap();
    assert!(notes.contains("## Bookmark, Page 3 / 20"), "{notes}");

    // Nobody on the way out is made an admin.
    let path = format!("/api/admin/members/{mel}/role");
    let promoted = put(&path)
        .signed(&w.owner)
        .json(json!({ "role": "admin" }))
        .send(&w.server)
        .await;
    assert_eq!(promoted.status(), 409);
}

#[sqlx::test]
async fn removing_an_admin_cancels_their_invites(db: PgPool) {
    let w = world(&db).await;
    let ada = user_id(&db, "ada").await;
    let link = invite(&w.server, &w.ada, json!({})).await;
    done(remove(&w, &w.owner, ada, "Stepping down").await);
    let body = json!({ "identity": "new", "email": "new@example.com", "invite": link });
    let joined = answer(test_sign_in(&w.server, body).await).await;
    refused(joined, 403, "invalid_invite");
    // No powers left while they download.
    refused(
        read(&w, &w.ada, "/api/admin/members").await,
        403,
        "account_leaving",
    );
}

#[sqlx::test]
async fn who_may_delete_whom(db: PgPool) {
    let w = world(&db).await;
    let (ada, oto, mel) = (
        user_id(&db, "ada").await,
        user_id(&db, "oto").await,
        user_id(&db, "mel").await,
    );
    let owner = user_id(&db, "owner").await;

    // Admins soft delete members, and nothing more.
    refused(remove(&w, &w.ada, oto, "x").await, 403, "forbidden");
    refused(remove(&w, &w.ada, ada, "x").await, 403, "forbidden");
    refused(remove(&w, &w.ada, owner, "x").await, 403, "forbidden");
    refused(hard_delete(&w, &w.ada, mel).await, 403, "forbidden");
    // Nobody deletes an owner, themselves included.
    refused(remove(&w, &w.owner, owner, "x").await, 403, "forbidden");
    refused(hard_delete(&w, &w.owner, owner).await, 403, "forbidden");
    refused(delete_myself(&w, &w.owner).await, 403, "forbidden");
    // Members delete only themselves.
    refused(hard_delete(&w, &w.hal, mel).await, 403, "forbidden");

    // What the member list offers matches.
    let (_, members) = read(&w, &w.ada, "/api/admin/members").await;
    let offered = |name: &str| {
        let member = members
            .as_array()
            .unwrap()
            .iter()
            .find(|member| member["name"] == name)
            .unwrap();
        (
            member["can_remove"].as_bool().unwrap(),
            member["can_delete_now"].as_bool().unwrap(),
        )
    };
    assert_eq!(offered("mel"), (true, false));
    assert_eq!(offered("oto"), (false, false));
    assert_eq!(offered("owner"), (false, false));

    done(remove(&w, &w.owner, oto, "x").await);
    done(hard_delete(&w, &w.owner, ada).await);
    done(hard_delete(&w, &w.owner, mel).await);
    refused(hard_delete(&w, &w.owner, mel).await, 404, "not_found");
}

#[sqlx::test]
async fn a_removal_is_undone_by_whoever_did_it_or_an_owner(db: PgPool) {
    let w = world(&db).await;
    let mel = user_id(&db, "mel").await;
    refused(undo(&w, &w.ada, mel).await, 409, "wrong_state");

    done(remove(&w, &w.ada, mel, "Mistake").await);
    refused(undo(&w, &w.oto, mel).await, 403, "forbidden");
    let (_, seen) = read(&w, &w.oto, "/api/admin/members").await;
    let listed = seen
        .as_array()
        .unwrap()
        .iter()
        .find(|member| member["name"] == "mel")
        .unwrap();
    assert_eq!(listed["leaving"]["removed_by"], "ada");
    assert_eq!(listed["can_undo_removal"], false);
    done(undo(&w, &w.ada, mel).await);
    assert_eq!(me(&w.server, &w.mel).await["leaving"], Value::Null);
    assert_eq!(read(&w, &w.mel, "/api/books").await.0, 200);

    done(remove(&w, &w.ada, mel, "Mistake").await);
    done(undo(&w, &w.owner, mel).await);
    assert_eq!(count(&db, "SELECT count(*) FROM blocked_people").await, 0);

    // Once the time is up it is too late.
    done(remove(&w, &w.ada, mel, "For good").await);
    time_passes(&db).await;
    refused(undo(&w, &w.owner, mel).await, 409, "wrong_state");

    assert_eq!(
        account_history(&db).await[..3],
        [
            event("account_soft_deleted", "ada", "mel", Some("Mistake")),
            event("account_deletion_undone", "ada", "mel", None),
            event("account_soft_deleted", "ada", "mel", Some("Mistake")),
        ]
    );
}

#[sqlx::test]
async fn a_suspended_person_who_is_removed_can_still_download(db: PgPool) {
    let w = world(&db).await;
    let mel = user_id(&db, "mel").await;
    upload_book(&w, &w.mel, "s").await;
    let path = format!("/api/admin/members/{mel}/suspend");
    done(send(&w, &w.ada, &path, json!({})).await);
    assert_eq!(sign_in_again(&w, "mel").await.status(), 403);

    done(remove(&w, &w.ada, mel, "Gone").await);
    let again = sign_in_again(&w, "mel").await;
    assert_eq!(again.status(), 204);
    assert_eq!(download(&w, &cookie_from(&again)).await.len(), 1);
    // Undoing the removal leaves the suspension in place.
    done(undo(&w, &w.ada, mel).await);
    assert_eq!(sign_in_again(&w, "mel").await.status(), 403);
}

// Q19, Q25
#[sqlx::test]
async fn after_seven_days_the_account_goes(db: PgPool) {
    let w = world(&db).await;
    let mel = user_id(&db, "mel").await;
    let own = upload_book(&w, &w.mel, "own").await;
    bookmark(&w, &w.mel, &own).await;
    let accepted = {
        let personal = upload_book(&w, &w.mel, "accepted").await;
        submit(&w, &w.mel, &personal).await
    };
    publish(&w, &accepted).await;
    add(&w, &w.hal, &accepted).await;
    let personal = upload_book(&w, &w.mel, "waiting").await;
    submit(&w, &w.mel, &personal).await;
    done(remove(&w, &w.ada, mel, "Left the group").await);

    assert_eq!(deletion::purge_due(&w.app).await.unwrap(), 0, "not due yet");

    time_passes(&db).await;
    // Nothing is open any more, even before the purge has run.
    refused(read(&w, &w.mel, "/api/auth/me").await, 401, "not_signed_in");
    refused(answer(sign_in_again(&w, "mel").await).await, 403, "removed");

    assert_eq!(deletion::purge_due(&w.app).await.unwrap(), 1);
    assert_eq!(deletion::purge_due(&w.app).await.unwrap(), 0);
    assert_eq!(
        count(&db, "SELECT count(*) FROM users WHERE name = 'mel'").await,
        0
    );
    // Only the accepted catalog book is left, and its file (Q19).
    assert_eq!(count(&db, "SELECT count(*) FROM books").await, 1);
    assert_eq!(count(&db, "SELECT count(*) FROM annotations").await, 0);
    assert_eq!(count(&db, "SELECT count(*) FROM files").await, 1);
    assert_eq!(kept_files(w.folder.path()), 1);
    assert_eq!(
        read(&w, &w.hal, &format!("/api/books/{accepted}/file"))
            .await
            .0,
        200
    );
    assert_eq!(
        account_history(&db).await,
        [
            event("account_soft_deleted", "ada", "mel", Some("Left the group")),
            event("account_purged", "fbooks", "mel", Some("Left the group")),
        ]
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM history WHERE event = 'withdrawn'"
        )
        .await,
        1
    );

    // Only an owner can invite them back (Q25).
    refused(rejoin(&w, &w.ada, "mel").await, 403, "removed");
    assert_eq!(rejoin(&w, &w.owner, "mel").await.0, 204);
}

#[sqlx::test]
async fn an_owner_is_never_purged(db: PgPool) {
    let w = world(&db).await;
    let mel = user_id(&db, "mel").await;
    done(remove(&w, &w.ada, mel, "x").await);
    time_passes(&db).await;

    // Put on the owner list, which takes a restart.
    let both = "owner@example.com,mel@example.com";
    let settings = settings(&[("FBOOKS_OWNER_EMAILS", both)]);
    let app = App::new(settings.clone(), db.clone());
    assert_eq!(deletion::purge_due(&app).await.unwrap(), 0);
    fbooks::accounts::apply_owner_list(&db, &settings)
        .await
        .unwrap();
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM users WHERE purge_after IS NOT NULL"
        )
        .await,
        0
    );
    assert_eq!(
        account_history(&db).await.last(),
        Some(&event("account_deletion_undone", "fbooks", "mel", None))
    );
}

// At once ----------------------------------------------------------------------------------------

#[sqlx::test]
async fn a_hard_delete_takes_everything_personal_at_once(db: PgPool) {
    let w = world(&db).await;
    let (mel, ada) = (user_id(&db, "mel").await, user_id(&db, "ada").await);
    upload_book(&w, &w.mel, "own").await;
    // Hal has the same file, which therefore stays.
    upload_book(&w, &w.mel, "shared").await;
    upload_book(&w, &w.hal, "shared").await;

    // Two books removed from the catalog: one that only mel has, one that hal has too.
    let mut copies = Vec::new();
    for seed in ["only-mel", "both"] {
        let personal = upload_book(&w, &w.hal, seed).await;
        let copy = submit(&w, &w.hal, &personal).await;
        publish(&w, &copy).await;
        add(&w, &w.mel, &copy).await;
        done(del(&w, &w.hal, &format!("/api/books/{personal}")).await);
        copies.push(copy);
    }
    add(&w, &w.hal, &copies[1]).await;
    for copy in &copies {
        done(
            send(
                &w,
                &w.ada,
                &format!("/api/admin/books/{copy}/remove"),
                json!({}),
            )
            .await,
        );
    }
    assert_eq!(kept_files(w.folder.path()), 4);

    done(hard_delete(&w, &w.owner, mel).await);
    refused(read(&w, &w.mel, "/api/auth/me").await, 401, "not_signed_in");
    // Mel's own file and the removed book only mel had are gone.
    assert_eq!(kept_files(w.folder.path()), 2);
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM books WHERE catalog_status = 'removed'"
        )
        .await,
        1
    );
    assert_eq!(
        account_history(&db).await,
        [event("account_hard_deleted", "owner", "mel", None)]
    );
    refused(rejoin(&w, &w.ada, "mel").await, 403, "removed");

    // An admin goes the same way, and a removed person's reason is carried along.
    done(remove(&w, &w.owner, ada, "Trouble").await);
    done(hard_delete(&w, &w.owner, ada).await);
    assert_eq!(
        account_history(&db).await.last(),
        Some(&event(
            "account_hard_deleted",
            "owner",
            "ada",
            Some("Trouble")
        ))
    );
}

#[sqlx::test]
async fn members_and_admins_delete_themselves(db: PgPool) {
    let w = world(&db).await;
    upload_book(&w, &w.mel, "own").await;
    let personal = upload_book(&w, &w.mel, "waiting").await;
    submit(&w, &w.mel, &personal).await;

    let response = delete("/api/account").signed(&w.mel).send(&w.server).await;
    assert_eq!(response.status(), 204);
    let cleared = set_cookie(&response, "fbooks_session").unwrap();
    assert!(cleared.contains("Max-Age=0"), "{cleared}");
    refused(read(&w, &w.mel, "/api/auth/me").await, 401, "not_signed_in");
    assert_eq!(count(&db, "SELECT count(*) FROM books").await, 0);
    assert_eq!(kept_files(w.folder.path()), 0);

    done(delete_myself(&w, &w.ada).await);
    assert_eq!(
        account_history(&db).await,
        [
            event("account_self_deleted", "mel", "mel", None),
            event("account_self_deleted", "ada", "ada", None),
        ]
    );
    // They left of their own accord, so any invite brings them back.
    assert_eq!(rejoin(&w, &w.oto, "mel").await.0, 204);
}

#[sqlx::test]
async fn deleting_during_an_upload_leaves_no_file(db: PgPool) {
    let w = world(&db).await;
    for round in 0..6 {
        let name: String = format!("u{round}");
        let cookie = join(&w.server, &w.owner, &name).await;
        let data = pdf(&name);
        let (uploaded, deleted) = tokio::join!(
            upload(&w.server, &cookie, &data, "a.pdf"),
            delete_myself(&w, &cookie),
        );
        done(deleted);
        // Either it came first and was deleted with the rest, or it found nobody.
        let status = uploaded.status().as_u16();
        assert!([201, 401].contains(&status), "round {round}: {status}");
    }
    assert_eq!(count(&db, "SELECT count(*) FROM books").await, 0);
    assert_eq!(count(&db, "SELECT count(*) FROM files").await, 0);
    assert_eq!(kept_files(w.folder.path()), 0);
}

// Before the terms (Q20) -------------------------------------------------------------------------

// Q20
#[sqlx::test]
async fn someone_who_declines_new_terms_can_download_and_go(db: PgPool) {
    let w = world(&db).await;
    upload_book(&w, &w.mel, "kept").await;
    sqlx::query("UPDATE users SET terms_version = $1 WHERE name = 'mel'")
        .bind(terms::VERSION - 1)
        .execute(&db)
        .await
        .unwrap();
    refused(
        read(&w, &w.mel, "/api/books").await,
        403,
        "terms_not_accepted",
    );
    assert_eq!(download(&w, &w.mel).await.len(), 1);
    done(delete_myself(&w, &w.mel).await);
}

#[sqlx::test]
async fn a_download_holds_only_your_own_books(db: PgPool) {
    let w = world(&db).await;
    upload_book(&w, &w.mel, "m1").await;
    upload_book(&w, &w.mel, "m2").await;
    let theirs = upload_book(&w, &w.hal, "h").await;
    let copy = submit(&w, &w.hal, &theirs).await;
    publish(&w, &copy).await;
    add(&w, &w.mel, &copy).await;

    let files = download(&w, &w.mel).await;
    // Two books of the same title keep apart, and the catalog book isn't theirs to take.
    assert_eq!(
        files
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["books/Real Analysis.pdf", "books/Real Analysis (2).pdf"]
    );
    assert_eq!(download(&w, &w.oto).await, []);
    // One at a time, until it has been sent or given up.
    let ask = || get("/api/account/download").cookie(&w.mel).send(&w.server);
    let sending = ask().await;
    assert_eq!(sending.status(), 200);
    assert_eq!(ask().await.status(), 429);
    drop(sending);
    assert_eq!(ask().await.status(), 200);
}
