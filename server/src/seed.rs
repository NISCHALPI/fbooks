//! The starting tree of catalog tags: `fbooks seed [tags.json]`.

use serde::Deserialize;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

/// Used when no file is given.
pub const DEFAULT_TAGS: &str = include_str!("../seed/tags.json");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeedTag {
    name: String,
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default)]
    children: Vec<SeedTag>,
}

pub fn parse(json: &str) -> serde_json::Result<Vec<SeedTag>> {
    serde_json::from_str(json)
}

/// Adds the tags that aren't there yet and returns how many that was. A tag with the same name
/// under the same parent, ignoring case, is left alone, so running it twice is safe. All or
/// nothing: a bad entry adds none.
pub async fn tags(db: &PgPool, tags: &[SeedTag]) -> Result<usize, sqlx::Error> {
    let mut transaction = db.begin().await?;
    let created = add(&mut transaction, tags, None).await?;
    transaction.commit().await?;
    Ok(created)
}

async fn add(
    db: &mut PgConnection,
    tags: &[SeedTag],
    parent: Option<Uuid>,
) -> Result<usize, sqlx::Error> {
    let mut created = 0;
    for tag in tags {
        let name = tag.name.trim();
        let new = sqlx::query_scalar!(
            "INSERT INTO tags (name, parent_id) VALUES ($1, $2)
             ON CONFLICT (owner_id, parent_id, lower(name)) DO NOTHING
             RETURNING id",
            name,
            parent,
        )
        .fetch_optional(&mut *db)
        .await?;
        let id = match new {
            Some(id) => {
                for alias in &tag.aliases {
                    sqlx::query!(
                        "INSERT INTO tag_aliases (tag_id, alias) VALUES ($1, $2)
                         ON CONFLICT DO NOTHING",
                        id,
                        alias.trim(),
                    )
                    .execute(&mut *db)
                    .await?;
                }
                created += 1;
                id
            }
            None => {
                sqlx::query_scalar!(
                    "SELECT id FROM tags
                     WHERE owner_id IS NULL AND parent_id IS NOT DISTINCT FROM $2
                       AND lower(name) = lower($1)",
                    name,
                    parent,
                )
                .fetch_one(&mut *db)
                .await?
            }
        };
        created += Box::pin(add(db, &tag.children, Some(id))).await?;
    }
    Ok(created)
}
