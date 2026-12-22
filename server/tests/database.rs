//! What the database itself refuses, and what deletions leave behind (PLAN.md, phase 2).
//!
//! Each refusal starts from rows that are fine, changes one thing and checks which rule said no.

use fbooks::seed;
use sqlx::{PgPool, postgres::PgQueryResult};
use uuid::Uuid;

/// The scope of everything in the shared catalog.
const CATALOG: Uuid = Uuid::nil();

#[track_caller]
fn refused<T: std::fmt::Debug>(result: Result<T, sqlx::Error>, rule: &str) {
    let error = result.expect_err(rule);
    let by = error.as_database_error().and_then(|e| e.constraint());
    assert_eq!(by, Some(rule), "{error}");
}

async fn run(db: &PgPool, sql: &'static str, id: Uuid) -> Result<PgQueryResult, sqlx::Error> {
    sqlx::query(sql).bind(id).execute(db).await
}

async fn count(db: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(db).await.unwrap()
}

async fn user(db: &PgPool, name: &str) -> Uuid {
    sqlx::query_scalar("INSERT INTO users (name) VALUES ($1) RETURNING id")
        .bind(name)
        .fetch_one(db)
        .await
        .unwrap()
}

async fn file(db: &PgPool, number: u8) -> Vec<u8> {
    sqlx::query_scalar(
        "INSERT INTO files (sha256, format, size_bytes) VALUES ($1, 'pdf', 10) RETURNING sha256",
    )
    .bind(vec![number; 32])
    .fetch_one(db)
    .await
    .unwrap()
}

async fn personal_book(db: &PgPool, owner: Uuid, file: &[u8]) -> Result<Uuid, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO books (owner_id, file_sha256, title, author)
         VALUES ($1, $2, 'Algebra', 'Lang') RETURNING id",
    )
    .bind(owner)
    .bind(file)
    .fetch_one(db)
    .await
}

/// `status` is pending, published or removed.
async fn catalog_book(
    db: &PgPool,
    submitter: Uuid,
    file: &[u8],
    status: &str,
) -> Result<Uuid, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO books (file_sha256, title, author, catalog_status, submitted_by,
                            submitted_at, published_at, removed_at)
         VALUES ($1, 'Algebra', 'Lang', $2, $3, now(),
                 CASE WHEN $2 <> 'pending' THEN now() END,
                 CASE WHEN $2 = 'removed' THEN now() END)
         RETURNING id",
    )
    .bind(file)
    .bind(status)
    .bind(submitter)
    .fetch_one(db)
    .await
}

async fn tag(
    db: &PgPool,
    owner: Option<Uuid>,
    parent: Option<Uuid>,
    name: &str,
) -> Result<Uuid, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO tags (owner_id, parent_id, name) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(owner)
    .bind(parent)
    .bind(name)
    .fetch_one(db)
    .await
}

async fn add_to_library(
    db: &PgPool,
    user: Uuid,
    book: Uuid,
    scope: Uuid,
) -> Result<PgQueryResult, sqlx::Error> {
    sqlx::query("INSERT INTO library_items (user_id, book_id, book_scope) VALUES ($1, $2, $3)")
        .bind(user)
        .bind(book)
        .bind(scope)
        .execute(db)
        .await
}

/// Progress, a note and reading time on one book.
async fn read_a_little(db: &PgPool, user: Uuid, book: Uuid) {
    for sql in [
        "INSERT INTO reading_progress (user_id, book_id, locator, percent) VALUES ($1, $2, '3', 10)",
        "INSERT INTO annotations (user_id, book_id, kind, locator, percent, note)
         VALUES ($1, $2, 'note', '3', 10, 'nice proof')",
        "INSERT INTO reading_sessions (user_id, book_id, seconds) VALUES ($1, $2, 60)",
    ] {
        sqlx::query(sql)
            .bind(user)
            .bind(book)
            .execute(db)
            .await
            .unwrap();
    }
}

#[sqlx::test]
async fn a_book_is_either_someones_or_in_the_catalog(db: PgPool) {
    let ada = user(&db, "Ada").await;
    let mine = personal_book(&db, ada, &file(&db, 1).await).await.unwrap();
    let shared = catalog_book(&db, ada, &file(&db, 2).await, "published")
        .await
        .unwrap();

    refused(
        sqlx::query("UPDATE books SET owner_id = $2 WHERE id = $1")
            .bind(shared)
            .bind(ada)
            .execute(&db)
            .await,
        "books_owned_or_in_catalog",
    );
    for (sql, id, rule) in [
        (
            "UPDATE books SET catalog_status = 'published' WHERE id = $1",
            mine,
            "books_owned_or_in_catalog",
        ),
        (
            "UPDATE books SET catalog_status = NULL WHERE id = $1",
            shared,
            "books_owned_or_in_catalog",
        ),
        (
            "UPDATE books SET submitted_at = now() WHERE id = $1",
            mine,
            "books_personal_has_no_submission",
        ),
        (
            "UPDATE books SET edition_group = gen_random_uuid() WHERE id = $1",
            mine,
            "books_personal_has_no_submission",
        ),
        (
            "UPDATE books SET submitted_at = NULL WHERE id = $1",
            shared,
            "books_catalog_was_submitted",
        ),
        (
            "UPDATE books SET published_at = now() WHERE id = $1",
            mine,
            "books_published_at",
        ),
        (
            "UPDATE books SET published_at = NULL WHERE id = $1",
            shared,
            "books_published_at",
        ),
        (
            "UPDATE books SET catalog_status = 'removed' WHERE id = $1",
            shared,
            "books_removed_at",
        ),
        (
            "UPDATE books SET author = NULL WHERE id = $1",
            shared,
            "books_catalog_has_author",
        ),
        (
            "UPDATE books SET author = '  ' WHERE id = $1",
            shared,
            "books_catalog_has_author",
        ),
        (
            "UPDATE books SET title = ' ' WHERE id = $1",
            mine,
            "books_title_not_blank",
        ),
    ] {
        refused(run(&db, sql, id).await, rule);
    }
    // A personal book needs no author.
    run(&db, "UPDATE books SET author = NULL WHERE id = $1", mine)
        .await
        .unwrap();
}

#[sqlx::test]
async fn one_copy_of_a_file_per_member_and_one_in_the_catalog(db: PgPool) {
    let (ada, bob) = (user(&db, "Ada").await, user(&db, "Bob").await);
    let file = file(&db, 1).await;
    personal_book(&db, ada, &file).await.unwrap();
    personal_book(&db, bob, &file).await.unwrap();
    refused(
        personal_book(&db, ada, &file).await,
        "books_one_personal_copy",
    );

    let first = catalog_book(&db, ada, &file, "pending").await.unwrap();
    for status in ["pending", "published"] {
        refused(
            catalog_book(&db, bob, &file, status).await,
            "books_one_catalog_copy",
        );
    }
    // A removed one doesn't stop the file being submitted again.
    run(
        &db,
        "UPDATE books SET catalog_status = 'removed', published_at = now(), removed_at = now()
         WHERE id = $1",
        first,
    )
    .await
    .unwrap();
    catalog_book(&db, bob, &file, "pending").await.unwrap();
}

#[sqlx::test]
async fn a_file_in_use_cannot_be_deleted(db: PgPool) {
    let ada = user(&db, "Ada").await;
    let file = file(&db, 1).await;
    let book = personal_book(&db, ada, &file).await.unwrap();
    let delete = || sqlx::query("DELETE FROM files WHERE sha256 = $1").bind(&file);
    refused(delete().execute(&db).await, "books_file_exists");
    run(&db, "DELETE FROM books WHERE id = $1", book)
        .await
        .unwrap();
    delete().execute(&db).await.unwrap();
}

#[sqlx::test]
async fn a_library_holds_only_your_own_books_and_catalog_books(db: PgPool) {
    let (ada, bob) = (user(&db, "Ada").await, user(&db, "Bob").await);
    let file = file(&db, 1).await;
    let bobs = personal_book(&db, bob, &file).await.unwrap();
    let shared = catalog_book(&db, bob, &file, "published").await.unwrap();

    add_to_library(&db, bob, bobs, bob).await.unwrap();
    add_to_library(&db, ada, shared, CATALOG).await.unwrap();
    // Told truthfully whose it is, or not.
    refused(
        add_to_library(&db, ada, bobs, bob).await,
        "library_items_own_or_catalog",
    );
    refused(
        add_to_library(&db, ada, bobs, CATALOG).await,
        "library_items_book",
    );
    refused(
        add_to_library(&db, ada, bobs, ada).await,
        "library_items_book",
    );
}

#[sqlx::test]
async fn tags_stay_in_their_own_tree(db: PgPool) {
    let (ada, bob) = (user(&db, "Ada").await, user(&db, "Bob").await);
    let file = file(&db, 1).await;
    let mine = personal_book(&db, ada, &file).await.unwrap();
    let shared = catalog_book(&db, ada, &file, "published").await.unwrap();
    let science = tag(&db, None, None, "Science").await.unwrap();
    let adas = tag(&db, Some(ada), None, "To read").await.unwrap();
    let bobs = tag(&db, Some(bob), None, "To read").await.unwrap();

    // Sibling names are unique ignoring case; different owners and parents don't clash.
    refused(
        tag(&db, None, None, "science").await,
        "tags_name_unique_among_siblings",
    );
    tag(&db, None, Some(science), "Science").await.unwrap();
    for (owner, parent) in [(Some(ada), science), (Some(ada), bobs), (None, adas)] {
        refused(
            tag(&db, owner, Some(parent), "Nested").await,
            "tags_parent_in_same_tree",
        );
    }
    refused(
        run(&db, "UPDATE tags SET parent_id = id WHERE id = $1", science).await,
        "tags_not_its_own_parent",
    );

    let on_book = |book: Uuid, book_scope: Uuid, tag: Uuid, tag_scope: Uuid| {
        sqlx::query(
            "INSERT INTO book_tags (book_id, book_scope, tag_id, tag_scope) VALUES ($1, $2, $3, $4)",
        )
        .bind(book)
        .bind(book_scope)
        .bind(tag)
        .bind(tag_scope)
        .execute(&db)
    };
    on_book(shared, CATALOG, science, CATALOG).await.unwrap();
    refused(
        on_book(mine, CATALOG, science, CATALOG).await,
        "book_tags_book",
    );
    refused(
        on_book(mine, ada, science, CATALOG).await,
        "book_tags_catalog_book_only",
    );
    refused(
        on_book(shared, CATALOG, adas, CATALOG).await,
        "book_tags_tag",
    );
    refused(
        on_book(shared, CATALOG, adas, ada).await,
        "book_tags_catalog_tag_only",
    );

    add_to_library(&db, ada, mine, ada).await.unwrap();
    let on_item = |tag: Uuid| {
        sqlx::query("INSERT INTO library_item_tags (user_id, book_id, tag_id) VALUES ($1, $2, $3)")
            .bind(ada)
            .bind(mine)
            .bind(tag)
            .execute(&db)
    };
    on_item(adas).await.unwrap();
    refused(on_item(bobs).await, "library_item_tags_own_tag");
    refused(on_item(science).await, "library_item_tags_own_tag");
    // A member's own tags work on catalog books in their library too.
    add_to_library(&db, ada, shared, CATALOG).await.unwrap();
    sqlx::query("INSERT INTO library_item_tags (user_id, book_id, tag_id) VALUES ($1, $2, $3)")
        .bind(ada)
        .bind(shared)
        .bind(adas)
        .execute(&db)
        .await
        .unwrap();
}

#[sqlx::test]
async fn reports_removal_requests_and_suggestions_are_about_catalog_books(db: PgPool) {
    let ada = user(&db, "Ada").await;
    let file = file(&db, 1).await;
    let mine = personal_book(&db, ada, &file).await.unwrap();
    let shared = catalog_book(&db, ada, &file, "pending").await.unwrap();

    for (sql, rule) in [
        (
            "INSERT INTO reports (book_id, reporter_id, reason) VALUES ($1, $2, 'wrong')",
            "reports_book",
        ),
        (
            "INSERT INTO removal_requests (book_id, requester_id, reason) VALUES ($1, $2, 'oops')",
            "removal_requests_book",
        ),
        (
            "INSERT INTO tag_suggestions (book_id, name) SELECT $1, 'Topology' WHERE $2 IS NOT NULL",
            "tag_suggestions_book",
        ),
    ] {
        let insert = |book: Uuid| sqlx::query(sql).bind(book).bind(ada).execute(&db);
        refused(insert(mine).await, rule);
        insert(shared).await.unwrap();
    }

    // One open removal request per book; after a decision there can be another.
    let ask = || {
        run(
            &db,
            "INSERT INTO removal_requests (book_id, requester_id, reason)
             SELECT id, submitted_by, 'again' FROM books WHERE id = $1",
            shared,
        )
    };
    refused(ask().await, "removal_requests_one_open");
    refused(
        run(
            &db,
            "UPDATE removal_requests SET status = 'refused' WHERE book_id = $1",
            shared,
        )
        .await,
        "removal_requests_decided",
    );
    run(
        &db,
        "UPDATE removal_requests SET status = 'refused', decided_at = now() WHERE book_id = $1",
        shared,
    )
    .await
    .unwrap();
    ask().await.unwrap();
}

#[sqlx::test]
async fn accounts_invites_and_settings_are_whole(db: PgPool) {
    let ada = user(&db, "Ada").await;
    for (sql, rule) in [
        (
            "UPDATE users SET role = 'owner' WHERE id = $1",
            "users_role",
        ),
        (
            "UPDATE users SET email = 'Ada@example.com' WHERE id = $1",
            "users_email_lowercase",
        ),
        (
            "UPDATE users SET name = ' ' WHERE id = $1",
            "users_name_not_blank",
        ),
        (
            "UPDATE users SET deleted_at = now() WHERE id = $1",
            "users_soft_delete_is_complete",
        ),
        (
            "UPDATE users SET deletion_reason = 'spam' WHERE id = $1",
            "users_soft_delete_is_complete",
        ),
        (
            "UPDATE users SET deleted_by = id WHERE id = $1",
            "users_soft_delete_is_complete",
        ),
        (
            "UPDATE users SET terms_version = 1 WHERE id = $1",
            "users_terms_are_complete",
        ),
        (
            "UPDATE users SET upload_limit_bytes = -1 WHERE id = $1",
            "users_upload_limit",
        ),
        (
            "INSERT INTO invites (token_hash, created_by, created_by_name, uses, expires_at)
             VALUES ('\\x01', $1, 'Ada', 2, now())",
            "invites_uses_within_max",
        ),
        (
            "INSERT INTO app_settings (only_row, default_upload_limit_bytes)
             SELECT true, 1 WHERE $1 IS NOT NULL",
            "app_settings_pkey",
        ),
        (
            "INSERT INTO app_settings (only_row, default_upload_limit_bytes)
             SELECT false, 1 WHERE $1 IS NOT NULL",
            "app_settings_one_row",
        ),
    ] {
        refused(run(&db, sql, ada).await, rule);
    }
    run(
        &db,
        "UPDATE users SET deleted_at = now(), purge_after = now() + interval '7 days',
                          deletion_reason = 'spam', suspended_at = now()
         WHERE id = $1",
        ada,
    )
    .await
    .unwrap();
    let limit: i64 = count(&db, "SELECT default_upload_limit_bytes FROM app_settings").await;
    assert_eq!(limit, 2 * 1024 * 1024 * 1024);
}

#[sqlx::test]
async fn history_is_only_added_to_and_is_complete(db: PgPool) {
    let ada = user(&db, "Ada").await;
    let record = |columns: (&'static str, Option<&'static str>, Option<bool>)| {
        let (event, reason, confirmed) = columns;
        sqlx::query(
            "INSERT INTO history (event, actor_id, actor_name, subject_name, book_title, reason,
                                  confirmed_may_share)
             VALUES ($1, $2, 'Ada', 'Bob', 'Algebra', $3, $4)",
        )
        .bind(event)
        .bind(ada)
        .bind(reason)
        .bind(confirmed)
        .execute(&db)
    };
    refused(
        record(("submitted", None, None)).await,
        "history_submission_was_confirmed",
    );
    refused(
        record(("submitted", None, Some(false))).await,
        "history_submission_was_confirmed",
    );
    for event in [
        "rejected",
        "removal_requested",
        "personal_book_removed",
        "account_soft_deleted",
    ] {
        refused(record((event, None, None)).await, "history_reason_required");
        refused(
            record((event, Some("  "), None)).await,
            "history_reason_required",
        );
    }
    record(("submitted", None, Some(true))).await.unwrap();
    record(("account_hard_deleted", None, None)).await.unwrap();
    refused(record(("joined", None, None)).await, "history_event");
    for (sql, rule) in [
        (
            "INSERT INTO history (event, actor_id, actor_name) VALUES ('approved', $1, 'Ada')",
            "history_book_events_name_the_book",
        ),
        (
            "INSERT INTO history (event, actor_id, actor_name)
             VALUES ('account_self_deleted', $1, 'Ada')",
            "history_account_events_name_the_person",
        ),
        (
            "UPDATE history SET actor_name = 'Eve' WHERE actor_id = $1",
            "history_is_append_only",
        ),
        (
            "DELETE FROM history WHERE actor_id = $1",
            "history_is_append_only",
        ),
    ] {
        refused(run(&db, sql, ada).await, rule);
    }
}

#[sqlx::test]
async fn notes_progress_and_reading_time_outlive_their_book(db: PgPool) {
    let ada = user(&db, "Ada").await;
    let shared = catalog_book(&db, ada, &file(&db, 1).await, "published")
        .await
        .unwrap();
    add_to_library(&db, ada, shared, CATALOG).await.unwrap();
    read_a_little(&db, ada, shared).await;
    // The title kept is the one it had at the end.
    run(
        &db,
        "UPDATE books SET title = 'Algebra, 3rd' WHERE id = $1",
        shared,
    )
    .await
    .unwrap();

    run(&db, "DELETE FROM books WHERE id = $1", shared)
        .await
        .unwrap();

    for sql in [
        "SELECT count(*) FROM reading_progress
         WHERE book_id IS NULL AND book_title = 'Algebra, 3rd' AND book_author = 'Lang'",
        "SELECT count(*) FROM annotations
         WHERE book_id IS NULL AND book_title = 'Algebra, 3rd' AND note = 'nice proof'",
        "SELECT count(*) FROM reading_sessions
         WHERE book_id IS NULL AND book_title = 'Algebra, 3rd' AND seconds = 60",
    ] {
        assert_eq!(count(&db, sql).await, 1, "{sql}");
    }
    assert_eq!(count(&db, "SELECT count(*) FROM library_items").await, 0);
}

#[sqlx::test]
async fn deleting_a_member(db: PgPool) {
    let (ada, bob) = (user(&db, "Ada").await, user(&db, "Bob").await);
    let file = file(&db, 1).await;

    // Ada has a personal book with everything hanging off it, and a tree of her own tags.
    let mine = personal_book(&db, ada, &file).await.unwrap();
    add_to_library(&db, ada, mine, ada).await.unwrap();
    let parent = tag(&db, Some(ada), None, "Maths").await.unwrap();
    let child = tag(&db, Some(ada), Some(parent), "Algebra").await.unwrap();
    sqlx::query("INSERT INTO library_item_tags (user_id, book_id, tag_id) VALUES ($1, $2, $3)")
        .bind(ada)
        .bind(mine)
        .bind(child)
        .execute(&db)
        .await
        .unwrap();
    read_a_little(&db, ada, mine).await;

    // She submitted one that was accepted, which Bob reads, and one still waiting.
    let accepted = catalog_book(&db, ada, &file, "published").await.unwrap();
    add_to_library(&db, bob, accepted, CATALOG).await.unwrap();
    read_a_little(&db, bob, accepted).await;
    let waiting = catalog_book(&db, ada, &self::file(&db, 2).await, "pending")
        .await
        .unwrap();
    run(
        &db,
        "INSERT INTO history (event, actor_id, actor_name, book_title, confirmed_may_share)
         VALUES ('submitted', $1, 'Ada', 'Algebra', true)",
        ada,
    )
    .await
    .unwrap();

    let delete = || run(&db, "DELETE FROM users WHERE id = $1", ada);
    // The waiting submission has to be withdrawn first.
    refused(delete().await, "books_pending_has_submitter");
    run(&db, "DELETE FROM books WHERE id = $1", waiting)
        .await
        .unwrap();
    delete().await.unwrap();

    assert_eq!(count(&db, "SELECT count(*) FROM books").await, 1);
    assert_eq!(
        count(&db, "SELECT count(*) FROM books WHERE submitted_by IS NULL").await,
        1
    );
    for sql in [
        "SELECT count(*) FROM reading_progress",
        "SELECT count(*) FROM annotations",
        "SELECT count(*) FROM reading_sessions",
        "SELECT count(*) FROM library_items",
    ] {
        assert_eq!(count(&db, sql).await, 1, "only Bob's remains: {sql}");
    }
    assert_eq!(count(&db, "SELECT count(*) FROM tags").await, 0);
    assert_eq!(
        count(&db, "SELECT count(*) FROM history WHERE actor_name = 'Ada'").await,
        1
    );
}

#[sqlx::test]
async fn seeding_adds_the_starting_tags_once(db: PgPool) {
    let tags = seed::parse(seed::DEFAULT_TAGS).unwrap();
    let count_tags = || count(&db, "SELECT count(*) FROM tags");
    assert_eq!(seed::tags(&db, &tags).await.unwrap(), 12);
    assert_eq!(seed::tags(&db, &tags).await.unwrap(), 0);
    assert_eq!(count_tags().await, 12);
    assert_eq!(
        count(&db, "SELECT count(*) FROM tag_aliases WHERE alias = 'ML'").await,
        1
    );
}

#[sqlx::test]
async fn seeding_leaves_existing_tags_alone(db: PgPool) {
    let existing = tag(&db, None, None, "SCIENCE").await.unwrap();
    let tags = seed::parse(seed::DEFAULT_TAGS).unwrap();
    assert_eq!(seed::tags(&db, &tags).await.unwrap(), 11);
    let below: i64 = sqlx::query_scalar("SELECT count(*) FROM tags WHERE parent_id = $1")
        .bind(existing)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(below, 3, "the children went under the existing tag");
}

#[sqlx::test]
async fn a_bad_tag_file_adds_nothing(db: PgPool) {
    let tags = seed::parse(r#"[{"name": "Fine"}, {"name": " "}]"#).unwrap();
    refused(seed::tags(&db, &tags).await, "tags_name_not_blank");
    assert_eq!(count(&db, "SELECT count(*) FROM tags").await, 0);
    assert!(seed::parse(r#"[{"nme": "typo"}]"#).is_err());
}

#[sqlx::test]
async fn a_document_type_is_one_of_the_list_or_unknown(db: PgPool) {
    let owner = user(&db, "Ann").await;
    let file = file(&db, 1).await;
    let book = personal_book(&db, owner, &file).await.unwrap();
    // Every type the server knows is one the database takes.
    use fbooks::library::DocumentType;
    for kind in DocumentType::ALL {
        assert_eq!(DocumentType::from_stored(kind.as_str()), Some(kind));
        sqlx::query("UPDATE books SET document_type = $2 WHERE id = $1")
            .bind(book)
            .bind(kind.as_str())
            .execute(&db)
            .await
            .unwrap();
    }
    run(
        &db,
        "UPDATE books SET document_type = NULL WHERE id = $1",
        book,
    )
    .await
    .unwrap();
    refused(
        run(
            &db,
            "UPDATE books SET document_type = 'poster' WHERE id = $1",
            book,
        )
        .await,
        "books_document_type",
    );
}
