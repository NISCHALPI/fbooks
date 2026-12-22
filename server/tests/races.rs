//! Two people acting at once. Each pair runs many rounds, since a lock-order problem only shows when
//! the timing lines up. None may end in a server error, and the outcome must make sense.

mod common;

use axum::{Router, body::Body};
use common::{samples::*, *};
use serde_json::{Value, json};
use sqlx::PgPool;

const ROUNDS: usize = 30;

async fn answer(response: axum::http::Response<Body>) -> (u16, Value) {
    let status = response.status().as_u16();
    let bytes = bytes_of(response).await;
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn send(server: &Router, cookie: &str, path: &str, body: Value) -> (u16, Value) {
    answer(post(path).signed(cookie).json(body).send(server).await).await
}

async fn tag(server: &Router, cookie: &str, name: &str, parent: Option<&str>) -> String {
    let (status, body) = send(
        server,
        cookie,
        "/api/tags",
        json!({ "scope": "catalog", "name": name, "parent_id": parent }),
    )
    .await;
    assert_eq!(status, 201, "{body}");
    id_of(&body).to_owned()
}

fn form(tags: &[&str]) -> Value {
    json!({
        "details": { "title": "Real Analysis", "author": "W. Rudin" },
        "tag_ids": tags,
        "may_share": true,
    })
}

async fn submit(server: &Router, cookie: &str, seed: &str, tags: &[&str]) -> String {
    let book = added(server, cookie, &pdf(seed), "a.pdf").await;
    let path = format!("/api/books/{}/submit", id_of(&book));
    let (status, body) = send(server, cookie, &path, form(tags)).await;
    assert_eq!(status, 201, "{body}");
    id_of(&body).to_owned()
}

#[track_caller]
fn no_server_error(results: &[&(u16, Value)]) {
    for (status, body) in results {
        assert!(*status < 500, "server error: {status} {body}");
    }
}

/// A member deletes their account while submitting a book.
#[sqlx::test]
async fn deleting_yourself_while_submitting(db: PgPool) {
    let (server, _folder) = library(db, &[]);
    let owner = owner(&server).await;
    let parent = tag(&server, &owner, "Mathematics", None).await;
    for round in 0..ROUNDS {
        let member = join(&server, &owner, &format!("m{round}")).await;
        let book = added(&server, &member, &pdf(&format!("s{round}")), "a.pdf").await;
        let path = format!("/api/books/{}/submit", id_of(&book));
        let (submitted, deleted) =
            tokio::join!(send(&server, &member, &path, form(&[&parent])), async {
                answer(delete("/api/account").signed(&member).send(&server).await).await
            },);
        no_server_error(&[&submitted, &deleted]);
    }
}

/// An admin approves a book while another merges or deletes a tag it carries.
#[sqlx::test]
async fn approving_while_tags_change(db: PgPool) {
    let (server, _folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let admin = join(&server, &owner, "ada").await;
    sqlx::query("UPDATE users SET role = 'admin' WHERE name = 'ada'")
        .execute(&db)
        .await
        .unwrap();
    let member = join(&server, &owner, "mel").await;
    let top = tag(&server, &owner, "Mathematics", None).await;
    for round in 0..ROUNDS {
        let child = tag(&server, &owner, &format!("Child {round}"), Some(&top)).await;
        let other = tag(&server, &owner, &format!("Other {round}"), Some(&top)).await;
        let copy = submit(&server, &member, &format!("t{round}"), &[&child]).await;
        let approve = format!("/api/admin/submissions/{copy}/approve");
        let (approved, changed) = if round % 2 == 0 {
            let merge = format!("/api/tags/{child}/merge");
            tokio::join!(
                send(&server, &admin, &approve, json!({ "tag_ids": [child] })),
                send(&server, &owner, &merge, json!({ "into": other })),
            )
        } else {
            let gone = format!("/api/tags/{child}");
            tokio::join!(
                send(&server, &admin, &approve, json!({ "tag_ids": [child] })),
                async { answer(delete(&gone).signed(&owner).send(&server).await).await },
            )
        };
        no_server_error(&[&approved, &changed]);
    }
}

/// Two admins answer the same removal request, one yes and one no.
#[sqlx::test]
async fn approving_and_refusing_one_request(db: PgPool) {
    let (server, _folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let admin = join(&server, &owner, "ada").await;
    sqlx::query("UPDATE users SET role = 'admin' WHERE name = 'ada'")
        .execute(&db)
        .await
        .unwrap();
    let member = join(&server, &owner, "mel").await;
    let top = tag(&server, &owner, "Mathematics", None).await;
    for round in 0..ROUNDS {
        let copy = submit(&server, &member, &format!("r{round}"), &[&top]).await;
        let approve = format!("/api/admin/submissions/{copy}/approve");
        assert_eq!(
            send(&server, &admin, &approve, json!({ "tag_ids": [top] }))
                .await
                .0,
            204
        );
        let ask = format!("/api/submissions/{copy}/removal-request");
        assert_eq!(
            send(&server, &member, &ask, json!({ "reason": "wrong file" }))
                .await
                .0,
            204
        );
        let open = answer(
            get("/api/admin/removal-requests")
                .cookie(&admin)
                .send(&server)
                .await,
        )
        .await
        .1;
        let request = open[0]["id"].as_str().unwrap().to_owned();
        let yes_path = format!("/api/admin/removal-requests/{request}/approve");
        let no_path = format!("/api/admin/removal-requests/{request}/refuse");
        let (yes, no) = tokio::join!(
            send(&server, &admin, &yes_path, json!({})),
            send(&server, &owner, &no_path, json!({ "note": "keep it" })),
        );
        no_server_error(&[&yes, &no]);
        assert_eq!(
            [yes.0, no.0].iter().filter(|&&s| s == 204).count(),
            1,
            "exactly one answer wins: {yes:?} {no:?}"
        );
        let status: String =
            sqlx::query_scalar("SELECT catalog_status FROM books WHERE id = $1::uuid")
                .bind(&copy)
                .fetch_optional(&db)
                .await
                .unwrap()
                .unwrap_or_else(|| "gone".into());
        if no.0 == 204 {
            assert_eq!(status, "published", "refused, yet removed (round {round})");
        } else {
            assert_ne!(status, "published", "approved, yet still there");
        }
    }
}

/// The same member reports a book twice at once.
#[sqlx::test]
async fn reporting_twice_at_once(db: PgPool) {
    let (server, _folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let member = join(&server, &owner, "mel").await;
    let reader = join(&server, &owner, "hal").await;
    let top = tag(&server, &owner, "Mathematics", None).await;
    let mut doubled = 0;
    for round in 0..ROUNDS {
        let copy = submit(&server, &member, &format!("p{round}"), &[&top]).await;
        let approve = format!("/api/admin/submissions/{copy}/approve");
        assert_eq!(
            send(&server, &owner, &approve, json!({ "tag_ids": [top] }))
                .await
                .0,
            204
        );
        let path = format!("/api/books/{copy}/report");
        let reason = json!({ "reason": "spam" });
        let (a, b) = tokio::join!(
            send(&server, &reader, &path, reason.clone()),
            send(&server, &reader, &path, reason.clone()),
        );
        no_server_error(&[&a, &b]);
        let open: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM reports WHERE book_id = $1::uuid AND status = 'open'",
        )
        .bind(&copy)
        .fetch_one(&db)
        .await
        .unwrap();
        if open > 1 {
            doubled += 1;
        }
    }
    assert_eq!(doubled, 0, "rounds with two open reports from one person");
}

/// The reader saves progress, a note and reading time while the book is deleted in another tab.
#[sqlx::test]
async fn reading_a_book_as_it_is_deleted(db: PgPool) {
    let (server, _folder) = library(db, &[]);
    let owner = owner(&server).await;
    let member = join(&server, &owner, "mel").await;
    for round in 0..ROUNDS {
        let book = added(&server, &member, &pdf(&format!("d{round}")), "a.pdf").await;
        let id = id_of(&book).to_owned();
        let progress = format!("/api/books/{id}/progress");
        let notes = format!("/api/books/{id}/annotations");
        let gone = format!("/api/books/{id}");
        let (saved, noted, deleted) = tokio::join!(
            async {
                let call = put(&progress).signed(&member);
                let call = call.json(json!({ "locator": "3", "percent": 10.0 }));
                answer(call.send(&server).await).await
            },
            send(
                &server,
                &member,
                &notes,
                json!({ "kind": "bookmark", "locator": "3", "percent": 10.0 }),
            ),
            async { answer(delete(&gone).signed(&member).send(&server).await).await },
        );
        no_server_error(&[&saved, &noted, &deleted]);
    }
}

/// An admin removes a member's personal book while the member deletes their account.
#[sqlx::test]
async fn removing_a_book_of_someone_leaving(db: PgPool) {
    let (server, _folder) = library(db, &[]);
    let owner = owner(&server).await;
    for round in 0..ROUNDS {
        let member = join(&server, &owner, &format!("m{round}")).await;
        let book = added(&server, &member, &pdf(&format!("x{round}")), "a.pdf").await;
        let id = me(&server, &member).await["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let path = format!("/api/admin/members/{id}/books/{}", id_of(&book));
        let (removed, deleted) = tokio::join!(
            async {
                let call = delete(&path)
                    .signed(&owner)
                    .json(json!({ "reason": "not allowed" }));
                answer(call.send(&server).await).await
            },
            async { answer(delete("/api/account").signed(&member).send(&server).await).await },
        );
        no_server_error(&[&removed, &deleted]);
    }
}

/// Two admins each take a book out of one group of three editions at the same moment. The third
/// must not be left in a group of its own.
#[sqlx::test]
async fn unlinking_two_editions_at_once(db: PgPool) {
    let (server, _folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let admin = join(&server, &owner, "ada").await;
    sqlx::query("UPDATE users SET role = 'admin' WHERE name = 'ada'")
        .execute(&db)
        .await
        .unwrap();
    let top = tag(&server, &owner, "Mathematics", None).await;
    for round in 0..ROUNDS {
        let mut books = Vec::new();
        for n in 0..3 {
            let copy = submit(&server, &owner, &format!("e{round}-{n}"), &[&top]).await;
            let approve = format!("/api/admin/submissions/{copy}/approve");
            let (status, _) = send(&server, &owner, &approve, json!({ "tag_ids": [top] })).await;
            assert_eq!(status, 204);
            books.push(copy);
        }
        for other in &books[1..] {
            let link = format!("/api/admin/books/{}/editions", books[0]);
            let (status, _) = send(&server, &owner, &link, json!({ "other_id": other })).await;
            assert_eq!(status, 204);
        }
        let unlink = |id: &str| format!("/api/admin/books/{id}/editions");
        let (first, second) = tokio::join!(
            async {
                answer(
                    delete(&unlink(&books[0]))
                        .signed(&owner)
                        .send(&server)
                        .await,
                )
                .await
            },
            async {
                answer(
                    delete(&unlink(&books[1]))
                        .signed(&admin)
                        .send(&server)
                        .await,
                )
                .await
            },
        );
        no_server_error(&[&first, &second]);
        let left: i64 =
            sqlx::query_scalar("SELECT count(*) FROM books WHERE edition_group IS NOT NULL")
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!(left, 0, "round {round}");
    }
}

/// One admin takes a file down while another links one of its two copies to a different book. Which
/// copy has the lower id is up to chance, so over the rounds both orders come up.
#[sqlx::test]
async fn taking_down_while_linking_editions(db: PgPool) {
    let (server, _folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let top = tag(&server, &owner, "Mathematics", None).await;
    let publish = async |seed: String| {
        let copy = submit(&server, &owner, &seed, &[&top]).await;
        let approve = format!("/api/admin/submissions/{copy}/approve");
        let (status, _) = send(&server, &owner, &approve, json!({ "tag_ids": [top] })).await;
        assert_eq!(status, 204);
        copy
    };
    let other = publish("other".into()).await;
    for round in 0..ROUNDS {
        let copy = publish(format!("t{round}")).await;
        // An older copy of the same file, removed but still in a library.
        let old: uuid::Uuid = sqlx::query_scalar(
            "WITH old AS (
                 INSERT INTO books (file_sha256, title, author, catalog_status, submitted_at,
                                    published_at, removed_at)
                 SELECT file_sha256, title, author, 'removed', now(), now(), now()
                 FROM books WHERE id = $1::uuid RETURNING id, scope_id
             )
             INSERT INTO library_items (user_id, book_id, book_scope)
             SELECT u.id, old.id, old.scope_id FROM old, users u RETURNING book_id",
        )
        .bind(&copy)
        .fetch_one(&db)
        .await
        .unwrap();
        let takedown = format!("/api/admin/books/{copy}/takedown");
        let link = format!("/api/admin/books/{old}/editions");
        let (down, linked, both) = tokio::join!(
            send(&server, &owner, &takedown, json!({ "reason": "Not ours" })),
            send(&server, &owner, &link, json!({ "other_id": other })),
            send(&server, &owner, &link, json!({ "other_id": copy })),
        );
        no_server_error(&[&down, &linked, &both]);
        assert_eq!(down.0, 204);
    }
}
