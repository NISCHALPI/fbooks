//! Tag trees: one of catalog tags, kept by admins, and one for each person's own.
//!
//! A tree is small, so a change loads all of it and checks here. Every change first takes its
//! tree's lock: otherwise two moves at once could each pass the check and together make a cycle.

use std::collections::{HashMap, HashSet};

use axum::http::StatusCode;
use sqlx::{PgConnection, PgExecutor};
use uuid::Uuid;

use crate::error::ApiError;

const MAX_DEPTH: usize = 4;
const MAX_TAGS_PER_TREE: usize = 2000;

/// Whose tree. `None` is the catalog's.
pub type Owner = Option<Uuid>;

#[derive(Clone)]
pub struct Tag {
    pub id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: String,
}

pub struct Tree {
    /// In the order they are listed.
    pub tags: Vec<Tag>,
    parents: HashMap<Uuid, Option<Uuid>>,
}

fn refuse(code: &'static str) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, code)
}

pub fn name_taken(names: Vec<String>) -> ApiError {
    refuse("name_taken").with("names", names)
}

pub fn no_such_tag() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "tag_not_found")
}

fn too_deep() -> ApiError {
    refuse("too_deep").with("max", MAX_DEPTH)
}

impl Tree {
    fn new(tags: Vec<Tag>) -> Self {
        let parents = tags.iter().map(|tag| (tag.id, tag.parent_id)).collect();
        Self { tags, parents }
    }

    pub fn has(&self, id: Uuid) -> bool {
        self.parents.contains_key(&id)
    }

    fn get(&self, id: Uuid) -> Result<&Tag, ApiError> {
        self.tags
            .iter()
            .find(|tag| tag.id == id)
            .ok_or_else(no_such_tag)
    }

    fn children(&self, of: Option<Uuid>) -> impl Iterator<Item = &Tag> {
        self.tags.iter().filter(move |tag| tag.parent_id == of)
    }

    /// The tag and everything above it, nearest first.
    pub fn and_above(&self, id: Uuid) -> impl Iterator<Item = Uuid> {
        std::iter::successors(Some(id), |id| self.parents.get(id).copied().flatten())
            // The server never makes a cycle; this keeps one made by hand from looping.
            .take(MAX_DEPTH + 1)
    }

    /// The tag and everything below it.
    pub fn and_below(&self, id: Uuid) -> HashSet<Uuid> {
        self.tags
            .iter()
            .filter(|tag| self.and_above(tag.id).any(|above| above == id))
            .map(|tag| tag.id)
            .collect()
    }

    /// 1 for a top tag, 0 for none.
    fn depth(&self, id: Option<Uuid>) -> usize {
        id.map_or(0, |id| self.and_above(id).count())
    }

    /// Levels from this tag down to its deepest.
    fn height(&self, id: Uuid) -> usize {
        let own = self.depth(Some(id));
        let deepest = self
            .and_below(id)
            .into_iter()
            .map(|t| self.depth(Some(t)))
            .max();
        deepest.unwrap_or(own) - own + 1
    }

    fn check_name_free(
        &self,
        name: &str,
        parent: Option<Uuid>,
        but: Option<Uuid>,
    ) -> Result<(), ApiError> {
        let lower = name.to_lowercase();
        match self
            .children(parent)
            .find(|tag| Some(tag.id) != but && tag.name.to_lowercase() == lower)
        {
            Some(tag) => Err(name_taken(vec![tag.name.clone()])),
            None => Ok(()),
        }
    }
}

pub async fn load(db: impl PgExecutor<'_>, owner: Owner) -> Result<Tree, sqlx::Error> {
    let tags = sqlx::query_as!(
        Tag,
        "SELECT id, parent_id, name FROM tags WHERE owner_id IS NOT DISTINCT FROM $1
         ORDER BY sort_order, lower(name)",
        owner,
    )
    .fetch_all(db)
    .await?;
    Ok(Tree::new(tags))
}

/// Loads the tree and holds its lock until the transaction ends.
pub async fn locked(db: &mut PgConnection, owner: Owner) -> Result<Tree, sqlx::Error> {
    let key = owner.map_or_else(|| "tags:catalog".to_owned(), |id| format!("tags:{id}"));
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 1))")
        .bind(key)
        .execute(&mut *db)
        .await?;
    load(db, owner).await
}

pub async fn create(
    db: &mut PgConnection,
    owner: Owner,
    name: &str,
    parent: Option<Uuid>,
) -> Result<Uuid, ApiError> {
    let tree = locked(db, owner).await?;
    if tree.tags.len() >= MAX_TAGS_PER_TREE {
        return Err(refuse("too_many_tags"));
    }
    if let Some(parent) = parent {
        tree.get(parent)?;
    }
    if tree.depth(parent) + 1 > MAX_DEPTH {
        return Err(too_deep());
    }
    tree.check_name_free(name, parent, None)?;
    Ok(sqlx::query_scalar!(
        "INSERT INTO tags (owner_id, parent_id, name) VALUES ($1, $2, $3) RETURNING id",
        owner,
        parent,
        name,
    )
    .fetch_one(db)
    .await?)
}

pub struct Change {
    pub name: Option<String>,
    /// `Some(None)` moves it to the top.
    pub parent_id: Option<Option<Uuid>>,
    pub aliases: Option<Vec<String>>,
}

pub async fn change(
    db: &mut PgConnection,
    owner: Owner,
    id: Uuid,
    change: Change,
) -> Result<(), ApiError> {
    let tree = locked(db, owner).await?;
    let tag = tree.get(id)?;
    let name = change.name.unwrap_or_else(|| tag.name.clone());
    let parent = change.parent_id.unwrap_or(tag.parent_id);
    if parent != tag.parent_id
        && let Some(parent) = parent
    {
        tree.get(parent)?;
        if tree.and_below(id).contains(&parent) {
            return Err(refuse("cycle"));
        }
        if tree.depth(Some(parent)) + tree.height(id) > MAX_DEPTH {
            return Err(too_deep());
        }
    }
    tree.check_name_free(&name, parent, Some(id))?;
    sqlx::query!(
        "UPDATE tags SET name = $2, parent_id = $3 WHERE id = $1",
        id,
        name,
        parent,
    )
    .execute(&mut *db)
    .await?;
    if let Some(aliases) = change.aliases {
        sqlx::query!("DELETE FROM tag_aliases WHERE tag_id = $1", id)
            .execute(&mut *db)
            .await?;
        add_aliases(db, id, &aliases).await?;
    }
    Ok(())
}

async fn add_aliases(
    db: &mut PgConnection,
    id: Uuid,
    aliases: &[String],
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO tag_aliases (tag_id, alias) SELECT $1, unnest($2::text[])
         ON CONFLICT DO NOTHING",
        id,
        aliases,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Puts everything tagged `from` under `to` as well.
async fn move_uses(db: &mut PgConnection, from: Uuid, to: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO book_tags (book_id, tag_id)
         SELECT book_id, $2 FROM book_tags WHERE tag_id = $1 ON CONFLICT DO NOTHING",
        from,
        to,
    )
    .execute(&mut *db)
    .await?;
    sqlx::query!(
        "INSERT INTO library_item_tags (user_id, book_id, tag_id)
         SELECT user_id, book_id, $2 FROM library_item_tags WHERE tag_id = $1
         ON CONFLICT DO NOTHING",
        from,
        to,
    )
    .execute(db)
    .await?;
    Ok(())
}

async fn delete_keeping_children(
    db: &mut PgConnection,
    id: Uuid,
    new_parent: Option<Uuid>,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE tags SET parent_id = $2 WHERE parent_id = $1",
        id,
        new_parent,
    )
    .execute(&mut *db)
    .await?;
    sqlx::query!("DELETE FROM tags WHERE id = $1", id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn merge(
    db: &mut PgConnection,
    owner: Owner,
    id: Uuid,
    into: Uuid,
) -> Result<(), ApiError> {
    let tree = locked(db, owner).await?;
    let tag = tree.get(id)?;
    tree.get(into)?;
    if tree.and_below(id).contains(&into) {
        return Err(refuse("cycle"));
    }
    let taken: HashSet<String> = tree
        .children(Some(into))
        .map(|tag| tag.name.to_lowercase())
        .collect();
    let clashes: Vec<String> = tree
        .children(Some(id))
        .filter(|child| taken.contains(&child.name.to_lowercase()))
        .map(|child| child.name.clone())
        .collect();
    if !clashes.is_empty() {
        return Err(name_taken(clashes));
    }
    if tree.depth(Some(into)) + tree.height(id) - 1 > MAX_DEPTH {
        return Err(too_deep());
    }
    move_uses(db, id, into).await?;
    // The old name still finds it.
    let mut aliases = sqlx::query_scalar!("SELECT alias FROM tag_aliases WHERE tag_id = $1", id)
        .fetch_all(&mut *db)
        .await?;
    aliases.push(tag.name.clone());
    add_aliases(db, into, &aliases).await?;
    delete_keeping_children(db, id, Some(into)).await?;
    Ok(())
}

pub async fn remove(db: &mut PgConnection, owner: Owner, id: Uuid) -> Result<(), ApiError> {
    let tree = locked(db, owner).await?;
    let tag = tree.get(id)?;
    let parent = tag.parent_id;
    // Its children move up beside its siblings, so their names must be free there.
    let mut siblings: HashSet<String> = tree
        .children(parent)
        .filter(|sibling| sibling.id != id)
        .map(|sibling| sibling.name.to_lowercase())
        .collect();
    siblings.insert(tag.name.to_lowercase());
    let clashes: Vec<String> = tree
        .children(Some(id))
        .filter(|child| siblings.contains(&child.name.to_lowercase()))
        .map(|child| child.name.clone())
        .collect();
    if !clashes.is_empty() {
        return Err(name_taken(clashes));
    }
    match (parent, owner) {
        (Some(parent), _) => move_uses(db, id, parent).await?,
        // A catalog book must not lose its last tag by accident.
        (None, None) => {
            let used = sqlx::query_scalar!(
                r#"SELECT count(*) AS "used!" FROM book_tags WHERE tag_id = $1"#,
                id,
            )
            .fetch_one(&mut *db)
            .await?;
            if used > 0 {
                return Err(refuse("tag_in_use").with("books", used));
            }
        }
        (None, Some(_)) => {}
    }
    delete_keeping_children(db, id, parent).await?;
    Ok(())
}
