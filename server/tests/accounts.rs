//! Invites, roles, suspension and the terms.

mod common;

use axum::{
    Router,
    http::{Method, StatusCode},
};
use common::*;
use fbooks::{
    accounts::{apply_owner_list, identity_hash},
    app,
    session::{ALLOWED_BEFORE_TERMS, ALLOWED_WHEN_LEAVING, PUBLIC_ROUTES},
    terms,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

async fn count(db: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(db).await.unwrap()
}

async fn users(db: &PgPool) -> i64 {
    count(db, "SELECT count(*) FROM users").await
}

/// Signing in as `identity` with that address and, maybe, an invite: the status and error code.
async fn attempt(server: &Router, identity: &str, invite: Option<&str>) -> (u16, String) {
    let email = format!("{identity}@example.com");
    let response = test_sign_in(
        server,
        json!({ "identity": identity, "email": email, "invite": invite }),
    )
    .await;
    let status = response.status().as_u16();
    let code = match status {
        204 => String::new(),
        _ => body_of(response).await["code"].as_str().unwrap().to_owned(),
    };
    (status, code)
}

fn refused(code: &str) -> (u16, String) {
    (403, code.to_owned())
}

fn joined() -> (u16, String) {
    (204, String::new())
}

async fn id_of(server: &Router, cookie: &str) -> Uuid {
    me(server, cookie).await["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap()
}

async fn change(server: &Router, by: &str, id: Uuid, what: &str) -> StatusCode {
    post(&format!("/api/admin/members/{id}/{what}"))
        .signed(by)
        .send(server)
        .await
        .status()
}

async fn set_role(server: &Router, by: &str, id: Uuid, role: &str) -> StatusCode {
    request(Method::PUT, &format!("/api/admin/members/{id}/role"))
        .signed(by)
        .json(json!({ "role": role }))
        .send(server)
        .await
        .status()
}

async fn list(server: &Router, by: &str, path: &str) -> Vec<Value> {
    let response = get(path).cookie(by).send(server).await;
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    body_of(response).await.as_array().unwrap().clone()
}

async fn valid(server: &Router, token: &str) -> Value {
    let response = get(&format!("/api/invites/{token}")).send(server).await;
    body_of(response).await["valid"].clone()
}

#[sqlx::test]
async fn a_stranger_needs_an_invite_and_an_owner_does_not(db: PgPool) {
    let server = server(db.clone(), &[]);
    assert_eq!(
        attempt(&server, "stranger", None).await,
        refused("invite_required")
    );
    assert_eq!(
        attempt(&server, "stranger", Some("made-up")).await,
        refused("invalid_invite")
    );
    assert_eq!(users(&db).await, 0);
    owner(&server).await;
    assert_eq!(users(&db).await, 1);
}

#[sqlx::test]
async fn an_invite_works_once_and_only_its_hash_is_kept(db: PgPool) {
    let server = server(db.clone(), &[]);
    let owner = owner(&server).await;
    let token = invite(&server, &owner, json!({})).await;
    let stored: Vec<u8> = sqlx::query_scalar("SELECT token_hash FROM invites")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(stored.len(), 32);
    assert_ne!(stored, token.as_bytes());

    assert_eq!(valid(&server, &token).await, true);
    assert_eq!(attempt(&server, "alice", Some(&token)).await, joined());
    assert_eq!(valid(&server, &token).await, false);
    assert_eq!(
        attempt(&server, "bob", Some(&token)).await,
        refused("invalid_invite")
    );
    // Signing in again needs no invite.
    assert_eq!(attempt(&server, "alice", None).await, joined());

    let invites = list(&server, &owner, "/api/admin/invites").await;
    assert_eq!(invites[0]["state"], "used");
    assert_eq!(invites[0]["joined"], json!(["alice"]));
    assert_eq!(invites[0]["created_by"], "owner");
}

#[sqlx::test]
async fn expired_and_revoked_invites_are_refused(db: PgPool) {
    let server = server(db.clone(), &[]);
    let owner = owner(&server).await;

    let revoked = invite(&server, &owner, json!({})).await;
    let id = list(&server, &owner, "/api/admin/invites").await[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let revoke = format!("/api/admin/invites/{id}/revoke");
    let response = post(&revoke).signed(&owner).send(&server).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let expired = invite(&server, &owner, json!({})).await;
    sqlx::query(
        "UPDATE invites SET expires_at = now() - interval '1 second' WHERE revoked_at IS NULL",
    )
    .execute(&db)
    .await
    .unwrap();

    for token in [&revoked, &expired] {
        assert_eq!(valid(&server, token).await, false);
        assert_eq!(
            attempt(&server, "late", Some(token)).await,
            refused("invalid_invite")
        );
    }
    let states: Vec<Value> = list(&server, &owner, "/api/admin/invites")
        .await
        .iter()
        .map(|i| i["state"].clone())
        .collect();
    assert_eq!(states, ["expired", "revoked"]);
}

#[sqlx::test]
async fn a_locked_invite_takes_only_its_address_and_a_wrong_try_does_not_use_it(db: PgPool) {
    let server = server(db.clone(), &[]);
    let owner = owner(&server).await;
    let token = invite(
        &server,
        &owner,
        json!({ "locked_email": " Carol@Example.com " }),
    )
    .await;
    assert_eq!(
        attempt(&server, "mallory", Some(&token)).await,
        refused("invalid_invite")
    );
    let without_email = test_sign_in(&server, json!({ "identity": "c0", "invite": token })).await;
    assert_eq!(without_email.status(), StatusCode::FORBIDDEN);
    assert_eq!(count(&db, "SELECT sum(uses) FROM invites").await, 0);
    assert_eq!(attempt(&server, "carol", Some(&token)).await, joined());
}

#[sqlx::test]
async fn an_invite_for_two_takes_two(db: PgPool) {
    let server = server(db, &[]);
    let owner = owner(&server).await;
    let token = invite(&server, &owner, json!({ "max_uses": 2 })).await;
    assert_eq!(attempt(&server, "one", Some(&token)).await, joined());
    assert_eq!(attempt(&server, "two", Some(&token)).await, joined());
    assert_eq!(
        attempt(&server, "three", Some(&token)).await,
        refused("invalid_invite")
    );
}

#[sqlx::test]
async fn racing_for_a_single_use_invite_has_one_winner(db: PgPool) {
    let server = server(db.clone(), &[]);
    let owner = owner(&server).await;
    let token = invite(&server, &owner, json!({})).await;
    let racer = |name: &'static str| {
        let (server, token) = (server.clone(), token.clone());
        tokio::spawn(async move { attempt(&server, name, Some(&token)).await.0 })
    };
    let racers = ["r0", "r1", "r2", "r3", "r4", "r5"].map(racer);
    let mut statuses = Vec::new();
    for racer in racers {
        statuses.push(racer.await.unwrap());
    }
    statuses.sort_unstable();
    assert_eq!(statuses, [204, 403, 403, 403, 403, 403]);
    assert_eq!(users(&db).await, 2, "the owner and one winner");
}

#[sqlx::test]
async fn invites_are_checked_when_made(db: PgPool) {
    let server = server(db.clone(), &[("FBOOKS_INVITE_VALID_DAYS", "3")]);
    let owner = owner(&server).await;
    for bad in [
        json!({ "max_uses": 0 }),
        json!({ "max_uses": 101 }),
        json!({ "expires_in_days": 0 }),
        json!({ "expires_in_days": 91 }),
        json!({ "locked_email": "not-an-address" }),
    ] {
        let response = post("/api/admin/invites")
            .signed(&owner)
            .json(bad.clone())
            .send(&server)
            .await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
    invite(&server, &owner, json!({})).await;
    let days: i64 = count(
        &db,
        "SELECT round(extract(epoch FROM expires_at - created_at) / 86400)::bigint FROM invites",
    )
    .await;
    assert_eq!(days, 3);
    assert_eq!(
        count(&db, "SELECT count(*) FROM invites WHERE made_by_owner").await,
        1
    );
}

#[sqlx::test]
async fn a_second_identity_with_the_same_address_opens_the_same_account(db: PgPool) {
    let server = server(db.clone(), &[]);
    let first = owner(&server).await;
    let second = test_sign_in(
        &server,
        json!({ "identity": "another", "email": "OWNER@example.com" }),
    )
    .await;
    assert_eq!(
        id_of(&server, &cookie_from(&second)).await,
        id_of(&server, &first).await
    );
    assert_eq!(users(&db).await, 1);
}

#[sqlx::test]
async fn suspension_is_immediate_reversible_and_cancels_invites(db: PgPool) {
    let server = server(db.clone(), &[]);
    let owner = owner(&server).await;
    let dave = join(&server, &owner, "dave").await;
    let id = id_of(&server, &dave).await;
    assert_eq!(set_role(&server, &owner, id, "admin").await, 204);
    let link = invite(&server, &dave, json!({ "max_uses": 5 })).await;

    assert_eq!(change(&server, &owner, id, "suspend").await, 204);
    let after = get("/api/auth/me").cookie(&dave).send(&server).await;
    assert_eq!(after.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(attempt(&server, "dave", None).await, refused("suspended"));
    // Nor by way of a second identity with the same address.
    let other = test_sign_in(
        &server,
        json!({ "identity": "dave-again", "email": "dave@example.com" }),
    )
    .await;
    assert_eq!(body_of(other).await["code"], "suspended");
    // Nor by way of a link he made, under another name.
    assert_eq!(
        attempt(&server, "dave2", Some(&link)).await,
        refused("invalid_invite")
    );

    assert_eq!(change(&server, &owner, id, "unsuspend").await, 204);
    assert_eq!(attempt(&server, "dave", None).await, joined());
}

#[sqlx::test]
async fn only_the_owner_chooses_admins_and_admins_act_on_members_only(db: PgPool) {
    let server = server(db, &[]);
    let owner = owner(&server).await;
    let ada = join(&server, &owner, "ada").await;
    let bea = join(&server, &owner, "bea").await;
    let cy = join(&server, &owner, "cy").await;
    let (owner_id, ada_id, bea_id, cy_id) = (
        id_of(&server, &owner).await,
        id_of(&server, &ada).await,
        id_of(&server, &bea).await,
        id_of(&server, &cy).await,
    );
    assert_eq!(set_role(&server, &owner, ada_id, "admin").await, 204);
    assert_eq!(set_role(&server, &owner, bea_id, "admin").await, 204);
    assert_eq!(me(&server, &ada).await["role"], "admin");

    for (id, what) in [
        (owner_id, "suspend"),
        (bea_id, "suspend"),
        (ada_id, "suspend"),
    ] {
        assert_eq!(change(&server, &ada, id, what).await, 403, "{what} {id}");
    }
    assert_eq!(set_role(&server, &ada, cy_id, "admin").await, 403);
    assert_eq!(set_role(&server, &ada, bea_id, "member").await, 403);
    assert_eq!(set_role(&server, &owner, owner_id, "member").await, 403);
    assert_eq!(
        change(&server, &owner, Uuid::from_u128(9), "suspend").await,
        404
    );

    // What the list offers matches what is allowed.
    let members = list(&server, &ada, "/api/admin/members").await;
    let offered: Vec<(&str, bool, bool)> = members
        .iter()
        .map(|m| {
            (
                m["name"].as_str().unwrap(),
                m["can_suspend"].as_bool().unwrap(),
                m["can_change_role"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        offered,
        [
            ("owner", false, false),
            ("ada", false, false),
            ("bea", false, false),
            ("cy", true, false),
        ]
    );
    assert_eq!(members[3]["invited_by"], "owner");

    assert_eq!(change(&server, &ada, cy_id, "suspend").await, 204);
    assert_eq!(set_role(&server, &owner, ada_id, "member").await, 204);
    let gone = get("/api/admin/members").cookie(&ada).send(&server).await;
    assert_eq!(gone.status(), StatusCode::FORBIDDEN);
}

#[sqlx::test]
async fn demoting_an_admin_cancels_their_invites(db: PgPool) {
    let server = server(db, &[]);
    let owner = owner(&server).await;
    let ada = join(&server, &owner, "ada").await;
    let id = id_of(&server, &ada).await;
    set_role(&server, &owner, id, "admin").await;
    let link = invite(&server, &ada, json!({})).await;
    set_role(&server, &owner, id, "member").await;
    assert_eq!(valid(&server, &link).await, false);
}

#[sqlx::test]
async fn nobody_locks_an_owner_out(db: PgPool) {
    let server = server(db.clone(), &[]);
    let owner = owner(&server).await;
    // Suspended earlier, then added to the owner list.
    sqlx::query("UPDATE users SET suspended_at = now()")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(me(&server, &owner).await["role"], "owner");
    assert_eq!(attempt(&server, "owner", None).await, joined());
}

#[sqlx::test]
async fn a_removed_person_comes_back_only_through_the_owners_invite(db: PgPool) {
    let server = server(db.clone(), &[]);
    let owner = owner(&server).await;
    let ada = join(&server, &owner, "ada").await;
    set_role(&server, &owner, id_of(&server, &ada).await, "admin").await;
    let person = Uuid::from_u128(7);
    for (kind, value) in [("email", "eve@example.com"), ("test", "eve")] {
        sqlx::query("INSERT INTO blocked_people (identity_hash, person_id) VALUES ($1, $2)")
            .bind(identity_hash(kind, value))
            .bind(person)
            .execute(&db)
            .await
            .unwrap();
    }

    let admins = invite(&server, &ada, json!({})).await;
    assert_eq!(
        attempt(&server, "eve", Some(&admins)).await,
        refused("removed")
    );
    // Recognised by either identity on its own.
    let new_address = test_sign_in(
        &server,
        json!({ "identity": "eve", "email": "new@example.com", "invite": admins }),
    )
    .await;
    assert_eq!(body_of(new_address).await["code"], "removed");
    assert_eq!(valid(&server, &admins).await, true, "not used up");

    let owners = invite(&server, &owner, json!({})).await;
    assert_eq!(attempt(&server, "eve", Some(&owners)).await, joined());
    assert_eq!(count(&db, "SELECT count(*) FROM blocked_people").await, 0);
}

#[sqlx::test]
async fn owners_cannot_act_on_each_other_and_leaving_the_list_makes_a_member(db: PgPool) {
    const BOTH: &str = "owner@example.com,second@example.com";
    let two_owners = [("FBOOKS_OWNER_EMAILS", BOTH)];
    let server_with_two = server(db.clone(), &two_owners);
    let first = owner(&server_with_two).await;
    let signed_in = test_sign_in(
        &server_with_two,
        json!({ "identity": "second", "email": "second@example.com" }),
    )
    .await;
    let second = cookie_from(&signed_in);
    accept_terms(&server_with_two, &second).await;
    let second_id = id_of(&server_with_two, &second).await;
    assert_eq!(me(&server_with_two, &second).await["role"], "owner");
    assert_eq!(
        change(&server_with_two, &first, second_id, "suspend").await,
        403
    );
    assert_eq!(
        set_role(&server_with_two, &first, second_id, "member").await,
        403
    );

    // The server restarts with the second one taken off the list.
    let link = invite(&server_with_two, &second, json!({})).await;
    let one = settings(&[]);
    apply_owner_list(&db, &one).await.unwrap();
    let server_with_one = server(db.clone(), &[]);
    assert_eq!(me(&server_with_one, &second).await["role"], "member");
    assert_eq!(valid(&server_with_one, &link).await, false);

    // An admin who spends a while on the list also comes off it as a member.
    let cy = join(&server_with_one, &first, "cy").await;
    let cy_id = id_of(&server_with_one, &cy).await;
    set_role(&server_with_one, &first, cy_id, "admin").await;
    let with_cy = settings(&[("FBOOKS_OWNER_EMAILS", "owner@example.com,cy@example.com")]);
    apply_owner_list(&db, &with_cy).await.unwrap();
    apply_owner_list(&db, &one).await.unwrap();
    assert_eq!(me(&server_with_one, &cy).await["role"], "member");
}

#[sqlx::test]
async fn an_owner_who_changes_address_stays_the_owner(db: PgPool) {
    const NEW: &str = "new@example.com";
    let sign_in = async |server: &Router, identity: &str, email: &str| {
        let body = json!({ "identity": identity, "email": email });
        cookie_from(&test_sign_in(server, body).await)
    };
    let before = server(db.clone(), &[]);
    let first = sign_in(&before, "olga", OWNER_EMAIL).await;
    accept_terms(&before, &first).await;
    let id = id_of(&before, &first).await;
    let ada = join(&before, &first, "ada").await;
    let ada_id = id_of(&before, &ada).await;

    // An address that isn't on the list changes nothing.
    let same = sign_in(&before, "olga", NEW).await;
    assert_eq!(me(&before, &same).await["email"], OWNER_EMAIL);
    let still_ada = sign_in(&before, "ada", "other@example.com").await;
    assert_eq!(me(&before, &still_ada).await["email"], "ada@example.com");

    // The server restarts with the new address on the list instead of the old one.
    let list = [("FBOOKS_OWNER_EMAILS", NEW)];
    apply_owner_list(&db, &settings(&list)).await.unwrap();
    let after = server(db.clone(), &list);
    assert_eq!(me(&after, &first).await["role"], "member");
    let back = sign_in(&after, "olga", "New@Example.com").await;
    let olga = me(&after, &back).await;
    assert_eq!(olga["role"], "owner");
    assert_eq!(olga["email"], NEW);
    assert_eq!(id_of(&after, &back).await, id);

    // An address another account has stays with that account.
    let ada_again = sign_in(&after, "ada", NEW).await;
    assert_eq!(id_of(&after, &ada_again).await, ada_id);
    assert_eq!(me(&after, &ada_again).await["role"], "member");
    assert_eq!(users(&db).await, 2);
}

#[sqlx::test]
async fn starting_up_leaves_admins_and_their_invites_alone(db: PgPool) {
    let server = server(db.clone(), &[]);
    let owner = owner(&server).await;
    let ada = join(&server, &owner, "ada").await;
    set_role(&server, &owner, id_of(&server, &ada).await, "admin").await;
    let owners = invite(&server, &owner, json!({})).await;
    let admins = invite(&server, &ada, json!({})).await;
    apply_owner_list(&db, &settings(&[])).await.unwrap();
    assert_eq!(me(&server, &ada).await["role"], "admin");
    assert_eq!(valid(&server, &owners).await, true);
    assert_eq!(valid(&server, &admins).await, true);
}

/// Every path and method in the API description, with something in place of each parameter.
fn all_routes() -> Vec<(Method, String, String)> {
    let description = serde_json::to_value(app::openapi()).unwrap();
    let mut routes = Vec::new();
    for (path, operations) in description["paths"].as_object().unwrap() {
        for method in operations.as_object().unwrap().keys() {
            let method = Method::from_bytes(method.to_uppercase().as_bytes()).unwrap();
            routes.push((method, path.clone(), path.replace(['{', '}'], "")));
        }
    }
    routes
}

#[sqlx::test]
async fn members_are_refused_every_admin_route(db: PgPool) {
    let server = server(db, &[]);
    let owner = owner(&server).await;
    let member = join(&server, &owner, "ada").await;
    let mut checked = 0;
    for (method, path, address) in all_routes() {
        if path.starts_with("/api/admin/") {
            let response = request(method.clone(), &address)
                .signed(&member)
                .send(&server)
                .await;
            assert_eq!(response.status(), StatusCode::FORBIDDEN, "{method} {path}");
            assert_eq!(body_of(response).await["code"], "forbidden");
            checked += 1;
        }
    }
    assert!(checked >= 7, "{checked}");
}

#[sqlx::test]
async fn someone_being_removed_is_refused_every_route_but_the_download(db: PgPool) {
    let server = server(db.clone(), &[]);
    let owner = owner(&server).await;
    let ada = join(&server, &owner, "ada").await;
    let id = id_of(&server, &ada).await;
    let removal = post(&format!("/api/admin/members/{id}/remove"))
        .signed(&owner)
        .json(json!({ "reason": "Leaving" }))
        .send(&server)
        .await;
    assert_eq!(removal.status(), StatusCode::NO_CONTENT);

    let mut checked = 0;
    for (method, path, address) in all_routes() {
        let entry = (method.clone(), path.as_str());
        if PUBLIC_ROUTES.contains(&entry) || ALLOWED_WHEN_LEAVING.contains(&entry) {
            continue;
        }
        let response = request(method.clone(), &address)
            .signed(&ada)
            .send(&server)
            .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{method} {path}");
        assert_eq!(body_of(response).await["code"], "account_leaving");
        checked += 1;
    }
    assert!(checked >= 40, "{checked}");
}

#[sqlx::test]
async fn nothing_works_before_the_terms_are_accepted(db: PgPool) {
    let server = server(db.clone(), &[]);
    let response = test_sign_in(
        &server,
        json!({ "identity": "owner", "email": OWNER_EMAIL }),
    )
    .await;
    let cookie = cookie_from(&response);
    assert_eq!(me(&server, &cookie).await["terms_accepted"], false);

    let mut checked = 0;
    for (method, path, address) in all_routes() {
        let entry = (method.clone(), path.as_str());
        if PUBLIC_ROUTES.contains(&entry) || ALLOWED_BEFORE_TERMS.contains(&entry) {
            continue;
        }
        let response = request(method.clone(), &address)
            .signed(&cookie)
            .send(&server)
            .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{method} {path}");
        assert_eq!(body_of(response).await["code"], "terms_not_accepted");
        checked += 1;
    }
    assert!(checked >= 7, "{checked}");

    // The text is readable, and only the version that was shown can be agreed to.
    let shown = body_of(get("/api/terms").send(&server).await).await;
    assert_eq!(shown["version"], terms::VERSION);
    assert!(
        shown["text"]
            .as_str()
            .unwrap()
            .contains("personal books are private")
    );
    let stale = post("/api/auth/accept-terms")
        .signed(&cookie)
        .json(json!({ "version": terms::VERSION - 1 }))
        .send(&server)
        .await;
    assert_eq!(stale.status(), StatusCode::CONFLICT);
    assert_eq!(me(&server, &cookie).await["terms_accepted"], false);

    accept_terms(&server, &cookie).await;
    assert_eq!(me(&server, &cookie).await["terms_accepted"], true);
    list(&server, &cookie, "/api/admin/members").await;

    // A newer version is asked for again.
    sqlx::query("UPDATE users SET terms_version = $1")
        .bind(terms::VERSION - 1)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(me(&server, &cookie).await["terms_accepted"], false);
}

#[sqlx::test]
async fn admins_revoke_only_their_own_invites_and_owners_any(db: PgPool) {
    let server = server(db.clone(), &[]);
    let owner = owner(&server).await;
    let ada = join(&server, &owner, "ada").await;
    let bo = join(&server, &owner, "bo").await;
    for admin in [&ada, &bo] {
        set_role(&server, &owner, id_of(&server, admin).await, "admin").await;
    }
    invite(&server, &owner, json!({})).await;
    invite(&server, &bo, json!({})).await;
    invite(&server, &ada, json!({})).await;

    // The three still open, newest first: Ada's, Bo's, the owner's.
    let open = |all: Vec<Value>| -> Vec<Value> {
        all.into_iter().filter(|i| i["state"] == "active").collect()
    };
    let seen_by_ada = open(list(&server, &ada, "/api/admin/invites").await);
    let makers: Vec<&Value> = seen_by_ada.iter().map(|i| &i["created_by"]).collect();
    assert_eq!(makers, ["ada", "bo", "owner"]);
    let can: Vec<&Value> = seen_by_ada.iter().map(|i| &i["can_revoke"]).collect();
    assert_eq!(can, [true, false, false]);
    let revoke = |i: &Value| format!("/api/admin/invites/{}/revoke", i["id"].as_str().unwrap());

    for other in &seen_by_ada[1..] {
        let response = post(&revoke(other)).signed(&ada).send(&server).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
    let own = post(&revoke(&seen_by_ada[0]))
        .signed(&ada)
        .send(&server)
        .await;
    assert_eq!(own.status(), StatusCode::NO_CONTENT);

    let seen_by_owner = list(&server, &owner, "/api/admin/invites").await;
    assert!(seen_by_owner.iter().all(|i| i["can_revoke"] == true));
    let bos = post(&revoke(&seen_by_ada[1]))
        .signed(&owner)
        .send(&server)
        .await;
    assert_eq!(bos.status(), StatusCode::NO_CONTENT);
    let still_open = open(list(&server, &owner, "/api/admin/invites").await);
    assert_eq!(still_open.len(), 1);
    assert_eq!(still_open[0]["created_by"], "owner");
}

#[sqlx::test]
async fn a_deleted_admins_invites_stay_listed_but_let_nobody_in(db: PgPool) {
    let server = server(db.clone(), &[]);
    let owner = owner(&server).await;
    let ada = join(&server, &owner, "ada").await;
    let ada_id = id_of(&server, &ada).await;
    set_role(&server, &owner, ada_id, "admin").await;
    let used = invite(&server, &ada, json!({})).await;
    assert_eq!(attempt(&server, "cy", Some(&used)).await, joined());
    let unused = invite(&server, &ada, json!({})).await;

    let deleted = delete(&format!("/api/admin/members/{ada_id}"))
        .signed(&owner)
        .send(&server)
        .await;
    assert_eq!(deleted.status(), StatusCode::NO_CONTENT);

    // Kept, not deleted with her, and still under her name. Newest first.
    let hers: Vec<Value> = list(&server, &owner, "/api/admin/invites")
        .await
        .into_iter()
        .filter(|i| i["created_by"] == "ada")
        .collect();
    assert_eq!(hers.len(), 2);
    assert_eq!(hers[0]["state"], "revoked");
    assert_eq!(hers[1]["joined"], json!(["cy"]));
    assert_eq!(valid(&server, &unused).await, false);
    assert_eq!(
        attempt(&server, "dee", Some(&unused)).await,
        refused("invalid_invite")
    );
}
