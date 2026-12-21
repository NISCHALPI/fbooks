use std::{str::FromStr, time::Duration};

use anyhow::{Context, bail};
use sqlx::{
    AssertSqlSafe, Connection, PgConnection, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};

/// Connects and brings the tables up to date.
pub async fn connect(url: &str) -> anyhow::Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(20)
        .acquire_timeout(Duration::from_secs(10))
        .connect(url)
        .await
        .context("cannot connect to the database")?;
    sqlx::migrate!()
        .run(&pool)
        .await
        .context("cannot set up the database tables")?;
    Ok(pool)
}

/// Deletes a test database and makes it again. Refuses any database that isn't named as one.
pub async fn recreate_test_database(url: &str) -> anyhow::Result<String> {
    let options = PgConnectOptions::from_str(url).context("FBOOKS_DATABASE_URL is not valid")?;
    let name = options.get_database().unwrap_or_default().to_owned();
    if !is_test_database_name(&name) {
        bail!(
            "refusing to delete database {name:?}: only names of letters, digits and _ ending in \
             _e2e or _test are treated as test databases"
        );
    }
    let mut server = PgConnection::connect_with(&options.clone().database("postgres")).await?;
    // The name has only letters, digits and underscores, checked above.
    sqlx::raw_sql(AssertSqlSafe(format!(
        "DROP DATABASE IF EXISTS {name} WITH (FORCE)"
    )))
    .execute(&mut server)
    .await?;
    sqlx::raw_sql(AssertSqlSafe(format!("CREATE DATABASE {name}")))
        .execute(&mut server)
        .await?;
    server.close().await?;
    connect(url).await?.close().await;
    Ok(name)
}

fn is_test_database_name(name: &str) -> bool {
    (name.ends_with("_e2e") || name.ends_with("_test"))
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_test_databases_can_be_deleted() {
        assert!(is_test_database_name("fbooks_e2e"));
        assert!(is_test_database_name("fbooks_test"));
        for name in ["fbooks", "", "postgres", "x_test; drop", "Fbooks_test"] {
            assert!(!is_test_database_name(name), "{name}");
        }
    }
}
