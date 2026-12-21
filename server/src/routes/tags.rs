//! Your own tags, and the catalog's (changed by admins only).

use std::collections::{HashMap, HashSet};

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use axum_extra::extract::Query;
use serde::{Deserialize, Deserializer, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    app::App,
    error::{ApiError, ErrorBody},
    extract,
    library::is_admin,
    rate_limit::Limit,
    session::CurrentUser,
    tags::{self, Owner},
};

const MAX_NAME: usize = 100;
const MAX_ALIASES: usize = 50;
const MAX_TAGS_ON_A_BOOK: usize = 30;

#[derive(Deserialize, ToSchema, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Catalog,
    Personal,
}

#[derive(Serialize, ToSchema)]
pub struct Tag {
    id: Uuid,
    parent_id: Option<Uuid>,
    name: String,
    aliases: Vec<String>,
    /// Different books under this tag or below it: published ones for catalog tags, those in your
    /// library for yours.
    count: usize,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct WhichTags {
    #[param(inline)]
    scope: Scope,
}

#[utoipa::path(get, operation_id = "list_tags", path = "/api/tags", tag = "tags", params(WhichTags), responses((status = OK, body = Vec<Tag>)))]
pub async fn list(
    State(app): State<App>,
    user: CurrentUser,
    Query(which): Query<WhichTags>,
) -> Result<Json<Vec<Tag>>, ApiError> {
    let owner = (which.scope == Scope::Personal).then_some(user.id);
    let tree = tags::load(&app.db, owner).await?;
    let uses: Vec<(Uuid, Uuid)> = match owner {
        None => sqlx::query!(
            "SELECT t.tag_id, t.book_id FROM book_tags t JOIN books b ON b.id = t.book_id
             WHERE b.catalog_status = 'published'",
        )
        .fetch_all(&app.db)
        .await?
        .into_iter()
        .map(|row| (row.tag_id, row.book_id))
        .collect(),
        Some(user) => sqlx::query!(
            "SELECT tag_id, book_id FROM library_item_tags WHERE user_id = $1",
            user,
        )
        .fetch_all(&app.db)
        .await?
        .into_iter()
        .map(|row| (row.tag_id, row.book_id))
        .collect(),
    };
    let mut books: HashMap<Uuid, HashSet<Uuid>> = HashMap::new();
    for (tag, book) in uses {
        for above in tree.and_above(tag) {
            books.entry(above).or_default().insert(book);
        }
    }
    let ids: Vec<Uuid> = tree.tags.iter().map(|tag| tag.id).collect();
    let mut aliases: HashMap<Uuid, Vec<String>> = HashMap::new();
    let rows = sqlx::query!(
        "SELECT tag_id, alias FROM tag_aliases WHERE tag_id = ANY($1) ORDER BY alias",
        &ids,
    )
    .fetch_all(&app.db)
    .await?;
    for row in rows {
        aliases.entry(row.tag_id).or_default().push(row.alias);
    }
    Ok(Json(
        tree.tags
            .into_iter()
            .map(|tag| Tag {
                id: tag.id,
                parent_id: tag.parent_id,
                aliases: aliases.remove(&tag.id).unwrap_or_default(),
                count: books.get(&tag.id).map_or(0, HashSet::len),
                name: tag.name,
            })
            .collect(),
    ))
}

fn name(text: &str) -> Result<String, ApiError> {
    extract::clean(text, MAX_NAME + 1, false)
        .filter(|name| name.chars().count() <= MAX_NAME)
        .ok_or_else(|| ApiError::invalid("invalid_request"))
}

fn admins_only() -> ApiError {
    ApiError::new(StatusCode::FORBIDDEN, "admins_only")
}

/// Whose tree a tag is in, if this person may change it. Someone else's tag does not exist.
async fn owner_of(app: &App, user: &CurrentUser, id: Uuid) -> Result<Owner, ApiError> {
    let owner = sqlx::query_scalar!("SELECT owner_id FROM tags WHERE id = $1", id)
        .fetch_optional(&app.db)
        .await?
        .ok_or_else(tags::no_such_tag)?;
    match owner {
        Some(owner) if owner != user.id => Err(tags::no_such_tag()),
        None if !is_admin(user) => Err(admins_only()),
        owner => Ok(owner),
    }
}

#[derive(Deserialize, ToSchema)]
pub struct NewTag {
    scope: Scope,
    name: String,
    parent_id: Option<Uuid>,
}

#[derive(Serialize, ToSchema)]
pub struct CreatedTag {
    id: Uuid,
}

#[utoipa::path(
    post,
    operation_id = "create_tag",
    path = "/api/tags",
    tag = "tags",
    request_body = NewTag,
    responses((status = CREATED, body = CreatedTag), (status = CONFLICT, body = ErrorBody)),
)]
pub async fn create(
    State(app): State<App>,
    user: CurrentUser,
    Json(new): Json<NewTag>,
) -> Result<(StatusCode, Json<CreatedTag>), ApiError> {
    if new.scope == Scope::Catalog && !is_admin(&user) {
        return Err(admins_only());
    }
    app.limiter
        .check(&app.settings, Limit::NewTags, &user.id.to_string())?;
    let owner = (new.scope == Scope::Personal).then_some(user.id);
    let name = name(&new.name)?;
    let mut transaction = app.db.begin().await?;
    let id = tags::create(&mut transaction, owner, &name, new.parent_id).await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(CreatedTag { id })))
}

/// Tells a field that was sent as `null` from one that wasn't sent.
fn sent<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Option<Uuid>>, D::Error> {
    Option::deserialize(from).map(Some)
}

#[derive(Deserialize, ToSchema)]
pub struct TagChange {
    name: Option<String>,
    /// `null` moves it to the top; left out, it stays where it is.
    #[serde(default, deserialize_with = "sent")]
    #[schema(value_type = Option<Uuid>)]
    parent_id: Option<Option<Uuid>>,
    aliases: Option<Vec<String>>,
}

#[utoipa::path(
    patch,
    operation_id = "change_tag",
    path = "/api/tags/{id}",
    tag = "tags",
    params(("id" = Uuid, Path)),
    request_body = TagChange,
    responses((status = NO_CONTENT), (status = CONFLICT, body = ErrorBody)),
)]
pub async fn change(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(new): Json<TagChange>,
) -> Result<StatusCode, ApiError> {
    let owner = owner_of(&app, &user, id).await?;
    if new
        .aliases
        .as_ref()
        .is_some_and(|all| all.len() > MAX_ALIASES)
    {
        return Err(ApiError::invalid("invalid_request"));
    }
    let change = tags::Change {
        name: new.name.as_deref().map(name).transpose()?,
        parent_id: new.parent_id,
        aliases: new
            .aliases
            .map(|all| {
                all.iter()
                    .map(|alias| name(alias))
                    .collect::<Result<_, _>>()
            })
            .transpose()?,
    };
    let mut transaction = app.db.begin().await?;
    tags::change(&mut transaction, owner, id, change).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema)]
pub struct MergeInto {
    into: Uuid,
}

#[utoipa::path(
    post,
    operation_id = "merge_tag",
    path = "/api/tags/{id}/merge",
    tag = "tags",
    params(("id" = Uuid, Path)),
    request_body = MergeInto,
    responses((status = NO_CONTENT), (status = CONFLICT, body = ErrorBody)),
)]
pub async fn merge(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<MergeInto>,
) -> Result<StatusCode, ApiError> {
    let owner = owner_of(&app, &user, id).await?;
    let mut transaction = app.db.begin().await?;
    tags::merge(&mut transaction, owner, id, body.into).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete,
    operation_id = "delete_tag",
    path = "/api/tags/{id}",
    tag = "tags",
    params(("id" = Uuid, Path)),
    responses((status = NO_CONTENT), (status = CONFLICT, body = ErrorBody)),
)]
pub async fn delete(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let owner = owner_of(&app, &user, id).await?;
    let mut transaction = app.db.begin().await?;
    tags::remove(&mut transaction, owner, id).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema)]
pub struct PersonalTags {
    tag_ids: Vec<Uuid>,
}

/// Replaces your own tags on a book in your library.
#[utoipa::path(
    put,
    operation_id = "set_personal_tags",
    path = "/api/books/{id}/personal-tags",
    tag = "tags",
    params(("id" = Uuid, Path)),
    request_body = PersonalTags,
    responses((status = NO_CONTENT), (status = NOT_FOUND, body = ErrorBody)),
)]
pub async fn set_on_book(
    State(app): State<App>,
    user: CurrentUser,
    Path(book): Path<Uuid>,
    Json(body): Json<PersonalTags>,
) -> Result<StatusCode, ApiError> {
    if body.tag_ids.len() > MAX_TAGS_ON_A_BOOK {
        return Err(ApiError::invalid("invalid_request"));
    }
    let mut transaction = app.db.begin().await?;
    let tree = tags::locked(&mut transaction, Some(user.id)).await?;
    sqlx::query_scalar!(
        "SELECT book_id FROM library_items WHERE user_id = $1 AND book_id = $2 FOR SHARE",
        user.id,
        book,
    )
    .fetch_optional(&mut *transaction)
    .await?
    .ok_or_else(ApiError::not_found)?;
    if !body.tag_ids.iter().all(|&tag| tree.has(tag)) {
        return Err(tags::no_such_tag());
    }
    sqlx::query!(
        "DELETE FROM library_item_tags WHERE user_id = $1 AND book_id = $2",
        user.id,
        book,
    )
    .execute(&mut *transaction)
    .await?;
    sqlx::query!(
        "INSERT INTO library_item_tags (user_id, book_id, tag_id)
         SELECT $1, $2, unnest($3::uuid[]) ON CONFLICT DO NOTHING",
        user.id,
        book,
        &body.tag_ids,
    )
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
