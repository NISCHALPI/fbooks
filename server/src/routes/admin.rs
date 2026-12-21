//! For admins and the owner. The sign-in check refuses members every route under `/api/admin/`.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    accounts::revoke_invites_of,
    app::App,
    deletion,
    error::{ApiError, ErrorBody},
    roles::{Action, allowed},
    security::{hash_token, new_token},
    session::{CurrentUser, Role},
};

// Invites ----------------------------------------------------------------------------------------

const MAX_INVITE_USES: i32 = 100;
const MAX_INVITE_DAYS: u32 = 90;

#[derive(Deserialize, ToSchema)]
pub struct NewInvite {
    /// Only this address can use the link.
    locked_email: Option<String>,
    /// From 1 to 100.
    max_uses: Option<i32>,
    /// From 1 to 90.
    expires_in_days: Option<u32>,
}

#[derive(Serialize, ToSchema)]
pub struct CreatedInvite {
    id: Uuid,
    /// Shown this once: only its hash is kept.
    url: String,
}

#[utoipa::path(
    post,
    path = "/api/admin/invites",
    tag = "admin",
    request_body = NewInvite,
    responses((status = CREATED, body = CreatedInvite), (status = UNPROCESSABLE_ENTITY, body = ErrorBody)),
)]
pub async fn create_invite(
    State(app): State<App>,
    user: CurrentUser,
    Json(body): Json<NewInvite>,
) -> Result<(StatusCode, Json<CreatedInvite>), ApiError> {
    let invalid = || ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request");
    let locked_email = body
        .locked_email
        .map(|email| email.trim().to_lowercase())
        .filter(|email| !email.is_empty());
    if locked_email
        .as_deref()
        .is_some_and(|email| !email.contains('@') || email.len() > 320)
    {
        return Err(invalid());
    }
    let max_uses = body.max_uses.unwrap_or(1);
    let days = body
        .expires_in_days
        .unwrap_or(app.settings.invite_valid_days);
    let asked_days_ok = body
        .expires_in_days
        .is_none_or(|days| (1..=MAX_INVITE_DAYS).contains(&days));
    if !(1..=MAX_INVITE_USES).contains(&max_uses) || !asked_days_ok {
        return Err(invalid());
    }
    let token = new_token();
    let id = sqlx::query_scalar!(
        "INSERT INTO invites (token_hash, created_by, created_by_name, made_by_owner, locked_email,
                              max_uses, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
        hash_token(&token),
        user.id,
        user.name,
        user.role == Role::Owner,
        locked_email,
        max_uses,
        OffsetDateTime::now_utc() + time::Duration::days(days.into()),
    )
    .fetch_one(&app.db)
    .await?;
    let site = app.settings.public_url.origin().ascii_serialization();
    let url = format!("{site}/invite/{token}");
    Ok((StatusCode::CREATED, Json(CreatedInvite { id, url })))
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum InviteState {
    Active,
    Used,
    Expired,
    Revoked,
}

#[derive(Serialize, ToSchema)]
pub struct Invite {
    id: Uuid,
    locked_email: Option<String>,
    max_uses: i32,
    uses: i32,
    #[serde(with = "time::serde::rfc3339")]
    expires_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    state: InviteState,
    created_by: String,
    /// Names of the people who joined with it.
    joined: Vec<String>,
    /// Whether the person asking may revoke it: owners any, admins their own.
    can_revoke: bool,
}

#[utoipa::path(get, path = "/api/admin/invites", tag = "admin", responses((status = OK, body = Vec<Invite>)))]
pub async fn list_invites(
    State(app): State<App>,
    user: CurrentUser,
) -> Result<Json<Vec<Invite>>, ApiError> {
    let rows = sqlx::query!(
        r#"SELECT i.id, i.locked_email, i.max_uses, i.uses, i.expires_at, i.created_at,
                  i.revoked_at IS NOT NULL AS "revoked!", i.created_by AS maker,
                  coalesce(u.name, i.created_by_name) AS "created_by!",
                  ARRAY(SELECT j.name FROM invite_redemptions r JOIN users j ON j.id = r.user_id
                        WHERE r.invite_id = i.id ORDER BY r.redeemed_at) AS "joined!"
           FROM invites i LEFT JOIN users u ON u.id = i.created_by
           ORDER BY i.created_at DESC"#,
    )
    .fetch_all(&app.db)
    .await?;
    let now = OffsetDateTime::now_utc();
    let invites = rows
        .into_iter()
        .map(|row| Invite {
            state: if row.revoked {
                InviteState::Revoked
            } else if row.uses >= row.max_uses {
                InviteState::Used
            } else if row.expires_at <= now {
                InviteState::Expired
            } else {
                InviteState::Active
            },
            id: row.id,
            locked_email: row.locked_email,
            max_uses: row.max_uses,
            uses: row.uses,
            expires_at: row.expires_at,
            created_at: row.created_at,
            created_by: row.created_by,
            joined: row.joined,
            can_revoke: may_revoke(&user, row.maker),
        })
        .collect();
    Ok(Json(invites))
}

#[utoipa::path(
    post,
    path = "/api/admin/invites/{id}/revoke",
    tag = "admin",
    params(("id" = Uuid, Path)),
    responses(
        (status = NO_CONTENT),
        (status = FORBIDDEN, body = ErrorBody),
        (status = NOT_FOUND, body = ErrorBody),
    ),
)]
pub async fn revoke_invite(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let maker = sqlx::query_scalar!("SELECT created_by FROM invites WHERE id = $1", id)
        .fetch_optional(&app.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if !may_revoke(&user, maker) {
        return Err(ApiError::forbidden());
    }
    sqlx::query!(
        "UPDATE invites SET revoked_at = coalesce(revoked_at, now()) WHERE id = $1",
        id,
    )
    .execute(&app.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Owners may revoke any invite; admins only their own, since an owner's is the one that lets a
/// removed person back in.
fn may_revoke(user: &CurrentUser, maker: Option<Uuid>) -> bool {
    user.role == Role::Owner || maker == Some(user.id)
}

// Members ----------------------------------------------------------------------------------------

#[derive(Serialize, ToSchema)]
pub struct Member {
    id: Uuid,
    name: String,
    email: Option<String>,
    role: Role,
    suspended: bool,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    invited_by: Option<String>,
    /// Whether the person asking may suspend or unsuspend them.
    can_suspend: bool,
    /// Whether the person asking may make them an admin or a member again.
    can_change_role: bool,
    /// What their personal books take up.
    used_bytes: i64,
    /// Their own limit, if they have one.
    upload_limit_bytes: Option<i64>,
    /// The limit that applies: their own, or the default.
    limit_bytes: i64,
    /// Whether the person asking may change it.
    can_set_limit: bool,
    /// Whether the person asking may see the titles of their personal books, and remove them.
    can_see_titles: bool,
    /// Set while they are removed and can only download.
    leaving: Option<MemberLeaving>,
    /// Whether the person asking may soft delete them.
    can_remove: bool,
    /// Whether the person asking may take that back.
    can_undo_removal: bool,
    /// Whether the person asking may delete them at once.
    can_delete_now: bool,
}

#[derive(Serialize, ToSchema)]
pub struct MemberLeaving {
    reason: String,
    /// The account is deleted for good from this moment.
    #[serde(with = "time::serde::rfc3339")]
    purge_after: OffsetDateTime,
    removed_by: Option<String>,
}

fn role_of(app: &App, email: Option<&str>, stored: &str) -> Role {
    match stored {
        _ if email.is_some_and(|email| app.settings.is_owner_email(email)) => Role::Owner,
        "admin" => Role::Admin,
        _ => Role::Member,
    }
}

#[utoipa::path(get, path = "/api/admin/members", tag = "admin", responses((status = OK, body = Vec<Member>)))]
pub async fn list_members(
    State(app): State<App>,
    user: CurrentUser,
) -> Result<Json<Vec<Member>>, ApiError> {
    let rows = sqlx::query!(
        r#"SELECT u.id, u.name, u.email, u.role, u.suspended_at IS NOT NULL AS "suspended!",
                  u.created_at, i.name AS "invited_by?", u.upload_limit_bytes,
                  u.purge_after, u.deletion_reason, u.deleted_by, d.name AS "removed_by?",
                  coalesce(u.upload_limit_bytes, s.default_upload_limit_bytes) AS "limit!",
                  (SELECT coalesce(sum(f.size_bytes), 0)::bigint FROM books b
                   JOIN files f ON f.sha256 = b.file_sha256
                   WHERE b.owner_id = u.id) AS "used!"
           FROM users u LEFT JOIN users i ON i.id = u.invited_by
           LEFT JOIN users d ON d.id = u.deleted_by CROSS JOIN app_settings s
           ORDER BY u.created_at"#,
    )
    .fetch_all(&app.db)
    .await?;
    let actor = (user.id, user.role);
    let now = OffsetDateTime::now_utc();
    let members =
        rows.into_iter()
            .map(|row| {
                let role = role_of(&app, row.email.as_deref(), &row.role);
                Member {
                    can_suspend: allowed(actor, (row.id, role), Action::Suspend),
                    can_change_role: allowed(actor, (row.id, role), Action::MakeAdmin),
                    can_set_limit: allowed(actor, (row.id, role), Action::SetUploadLimit),
                    can_see_titles: allowed(actor, (row.id, role), Action::ModerateBooks),
                    can_remove: row.purge_after.is_none()
                        && allowed(actor, (row.id, role), Action::Remove),
                    can_undo_removal: row.purge_after.is_some_and(|end| now < end)
                        && allowed(actor, (row.id, role), Action::Remove)
                        && (user.role == Role::Owner || row.deleted_by == Some(user.id)),
                    can_delete_now: allowed(actor, (row.id, role), Action::DeleteNow),
                    leaving: row.purge_after.zip(row.deletion_reason).map(
                        |(purge_after, reason)| MemberLeaving {
                            reason,
                            purge_after,
                            removed_by: row.removed_by,
                        },
                    ),
                    used_bytes: row.used,
                    upload_limit_bytes: row.upload_limit_bytes,
                    limit_bytes: row.limit,
                    id: row.id,
                    name: row.name,
                    email: row.email,
                    role,
                    suspended: row.suspended,
                    created_at: row.created_at,
                    invited_by: row.invited_by,
                }
            })
            .collect();
    Ok(Json(members))
}

/// Checks that the person asking may do this, and returns the target's stored role. Changes name
/// that role, so one made in the meantime (a promotion, say) makes them do nothing.
pub(super) async fn may(
    app: &App,
    user: &CurrentUser,
    id: Uuid,
    action: Action,
) -> Result<String, ApiError> {
    let target = sqlx::query!("SELECT email, role FROM users WHERE id = $1", id)
        .fetch_optional(&app.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let role = role_of(app, target.email.as_deref(), &target.role);
    if !allowed((user.id, user.role), (id, role), action) {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "forbidden"));
    }
    Ok(target.role)
}

pub(super) fn changed_meanwhile() -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "changed_meanwhile")
}

#[utoipa::path(
    post,
    path = "/api/admin/members/{id}/suspend",
    tag = "admin",
    params(("id" = Uuid, Path)),
    responses((status = NO_CONTENT), (status = FORBIDDEN, body = ErrorBody)),
)]
pub async fn suspend(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let stored = may(&app, &user, id, Action::Suspend).await?;
    let mut transaction = app.db.begin().await?;
    let done = sqlx::query!(
        "UPDATE users SET suspended_at = coalesce(suspended_at, now()) WHERE id = $1 AND role = $2",
        id,
        stored,
    )
    .execute(&mut *transaction)
    .await?;
    if done.rows_affected() == 0 {
        return Err(changed_meanwhile());
    }
    sqlx::query!("DELETE FROM sessions WHERE user_id = $1", id)
        .execute(&mut *transaction)
        .await?;
    revoke_invites_of(&mut transaction, id).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/api/admin/members/{id}/unsuspend",
    tag = "admin",
    params(("id" = Uuid, Path)),
    responses((status = NO_CONTENT), (status = FORBIDDEN, body = ErrorBody)),
)]
pub async fn unsuspend(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let stored = may(&app, &user, id, Action::Unsuspend).await?;
    let done = sqlx::query!(
        "UPDATE users SET suspended_at = NULL WHERE id = $1 AND role = $2",
        id,
        stored,
    )
    .execute(&app.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(changed_meanwhile());
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AssignableRole {
    Admin,
    Member,
}

#[derive(Deserialize, ToSchema)]
pub struct NewRole {
    role: AssignableRole,
}

#[utoipa::path(
    put,
    path = "/api/admin/members/{id}/role",
    tag = "admin",
    params(("id" = Uuid, Path)),
    request_body = NewRole,
    responses((status = NO_CONTENT), (status = FORBIDDEN, body = ErrorBody)),
)]
pub async fn set_role(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<NewRole>,
) -> Result<StatusCode, ApiError> {
    let (action, role) = match body.role {
        AssignableRole::Admin => (Action::MakeAdmin, "admin"),
        AssignableRole::Member => (Action::MakeMember, "member"),
    };
    let stored = may(&app, &user, id, action).await?;
    let mut transaction = app.db.begin().await?;
    let done = sqlx::query!(
        "UPDATE users SET role = $3 WHERE id = $1 AND role = $2 AND deleted_at IS NULL",
        id,
        stored,
        role,
    )
    .execute(&mut *transaction)
    .await?;
    if done.rows_affected() == 0 {
        return Err(changed_meanwhile());
    }
    // Only admins make invites.
    if body.role == AssignableRole::Member {
        revoke_invites_of(&mut transaction, id).await?;
    }
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// Deleting accounts -------------------------------------------------------------------------

#[derive(Deserialize, ToSchema)]
pub struct Removal {
    /// The person is shown it.
    reason: String,
}

/// A soft delete: locked out of everything but downloading, then deleted after seven days.
#[utoipa::path(
    post,
    path = "/api/admin/members/{id}/remove",
    tag = "admin",
    params(("id" = Uuid, Path)),
    request_body = Removal,
    responses(
        (status = NO_CONTENT),
        (status = FORBIDDEN, body = ErrorBody),
        (status = CONFLICT, body = ErrorBody),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody),
    ),
)]
pub async fn remove_member(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<Removal>,
) -> Result<StatusCode, ApiError> {
    let stored = may(&app, &user, id, Action::Remove).await?;
    deletion::soft_delete(&app, &user, id, &stored, &body.reason).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Takes a soft delete back: whoever did it, or an owner.
#[utoipa::path(
    post,
    path = "/api/admin/members/{id}/undo-removal",
    tag = "admin",
    params(("id" = Uuid, Path)),
    responses(
        (status = NO_CONTENT),
        (status = FORBIDDEN, body = ErrorBody),
        (status = CONFLICT, body = ErrorBody),
    ),
)]
pub async fn undo_removal(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let stored = may(&app, &user, id, Action::Remove).await?;
    deletion::undo(&app, &user, id, &stored).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A hard delete: the account and everything personal in it goes at once.
#[utoipa::path(
    delete,
    path = "/api/admin/members/{id}",
    tag = "admin",
    params(("id" = Uuid, Path)),
    responses(
        (status = NO_CONTENT),
        (status = FORBIDDEN, body = ErrorBody),
        (status = NOT_FOUND, body = ErrorBody),
        (status = CONFLICT, body = ErrorBody),
    ),
)]
pub async fn delete_member(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let stored = may(&app, &user, id, Action::DeleteNow).await?;
    let how = deletion::How::Hard {
        by: &user,
        role: &stored,
    };
    deletion::delete(&app, id, how).await?;
    Ok(StatusCode::NO_CONTENT)
}

// Storage ----------------------------------------------------------------------------------------

/// A petabyte: above any real disk, and small enough to add to.
const MAX_LIMIT_BYTES: i64 = 1 << 50;

fn checked(limit: i64) -> Result<i64, ApiError> {
    (0..=MAX_LIMIT_BYTES)
        .contains(&limit)
        .then_some(limit)
        .ok_or_else(|| ApiError::invalid("invalid_request"))
}

#[derive(Deserialize, ToSchema)]
pub struct NewLimit {
    /// `null` goes back to the default.
    limit_bytes: Option<i64>,
}

/// Lowering a limit blocks new uploads and deletes nothing.
#[utoipa::path(
    put,
    path = "/api/admin/members/{id}/upload-limit",
    tag = "admin",
    params(("id" = Uuid, Path)),
    request_body = NewLimit,
    responses((status = NO_CONTENT), (status = FORBIDDEN, body = ErrorBody)),
)]
pub async fn set_upload_limit(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<NewLimit>,
) -> Result<StatusCode, ApiError> {
    let limit = body.limit_bytes.map(checked).transpose()?;
    let stored = may(&app, &user, id, Action::SetUploadLimit).await?;
    let done = sqlx::query!(
        "UPDATE users SET upload_limit_bytes = $3 WHERE id = $1 AND role = $2",
        id,
        stored,
        limit,
    )
    .execute(&app.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(changed_meanwhile());
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, ToSchema)]
pub struct ServerStorage {
    default_limit_bytes: i64,
    /// All uploaded files together, each counted once.
    books_bytes: i64,
    disk_total_bytes: u64,
    disk_free_bytes: u64,
    /// With less than this free, nothing can be uploaded.
    min_free_bytes: u64,
    /// The default applies to admins too, so only an owner changes it.
    can_change_default: bool,
}

#[utoipa::path(get, path = "/api/admin/storage", tag = "admin", responses((status = OK, body = ServerStorage)))]
pub async fn storage(
    State(app): State<App>,
    user: CurrentUser,
) -> Result<Json<ServerStorage>, ApiError> {
    let row = sqlx::query!(
        r#"SELECT default_upload_limit_bytes,
                  (SELECT coalesce(sum(size_bytes), 0)::bigint FROM files) AS "books!"
           FROM app_settings"#,
    )
    .fetch_one(&app.db)
    .await?;
    let (disk_total_bytes, disk_free_bytes) = app.storage.disk_space()?;
    Ok(Json(ServerStorage {
        default_limit_bytes: row.default_upload_limit_bytes,
        books_bytes: row.books,
        disk_total_bytes,
        disk_free_bytes,
        min_free_bytes: app.storage.min_free_bytes,
        can_change_default: user.role == Role::Owner,
    }))
}

#[derive(Deserialize, ToSchema)]
pub struct NewDefaultLimit {
    default_limit_bytes: i64,
}

#[utoipa::path(
    put,
    path = "/api/admin/storage",
    tag = "admin",
    request_body = NewDefaultLimit,
    responses((status = NO_CONTENT), (status = FORBIDDEN, body = ErrorBody)),
)]
pub async fn set_default_limit(
    State(app): State<App>,
    user: CurrentUser,
    Json(body): Json<NewDefaultLimit>,
) -> Result<StatusCode, ApiError> {
    if user.role != Role::Owner {
        return Err(ApiError::forbidden());
    }
    let limit = checked(body.default_limit_bytes)?;
    sqlx::query!(
        "UPDATE app_settings SET default_upload_limit_bytes = $1",
        limit
    )
    .execute(&app.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
