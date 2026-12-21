//! An upload, from the first byte to a book in the library.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{body::Body, http::StatusCode};
use http_body_util::BodyExt;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use super::{lock_file, release_file, used_bytes};
use crate::{
    app::App,
    error::ApiError,
    extract::{self, Extracted, Format, MAX_TITLE, Refused},
    storage::Room,
};

/// A sender that goes quiet for this long has given up.
const IDLE_LIMIT: Duration = Duration::from_secs(60);

/// Counts who is doing something heavy right now, so no one member can do it many times over.
#[derive(Clone)]
pub struct Slots {
    taken: Arc<Mutex<HashMap<Uuid, u32>>>,
    max_each: u32,
    /// The error code when someone has all of theirs.
    full: &'static str,
}

pub struct Slot {
    slots: Slots,
    user: Uuid,
}

impl Slots {
    pub fn new(max_each: u32, full: &'static str) -> Self {
        Self {
            taken: Arc::default(),
            max_each,
            full,
        }
    }

    pub fn take(&self, user: Uuid) -> Result<Slot, ApiError> {
        let mut taken = self
            .taken
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let count = taken.entry(user).or_default();
        if *count >= self.max_each {
            return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, self.full));
        }
        *count += 1;
        Ok(Slot {
            slots: self.clone(),
            user,
        })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut taken = self
            .slots
            .taken
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(count) = taken.get_mut(&self.user) {
            *count -= 1;
            if *count == 0 {
                taken.remove(&self.user);
            }
        }
    }
}

/// A file that has arrived but is not yet a book.
pub struct Arrived {
    file: NamedTempFile,
    pub sha256: [u8; 32],
    pub size_bytes: i64,
}

pub fn too_large(max_bytes: u64) -> ApiError {
    ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "file_too_large").with("max_bytes", max_bytes)
}

pub fn over_limit(limit_bytes: i64) -> ApiError {
    ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "quota_exceeded").with("limit_bytes", limit_bytes)
}

/// Reads what is left of a refused upload and throws it away, so that the refusal arrives. No
/// further than the proxy lets through, one MiB past the file limit, and not from a silent sender.
pub async fn discard(body: &mut Body, max_bytes: u64) {
    let mut left = max_bytes.saturating_add(1024 * 1024);
    while let Ok(Some(Ok(frame))) = tokio::time::timeout(IDLE_LIMIT, body.frame()).await {
        let size = frame.data_ref().map_or(0, |data| data.len() as u64);
        let Some(rest) = left.checked_sub(size) else {
            break;
        };
        left = rest;
    }
}

/// Streams the body to disk, counting what actually arrives (a declared length can lie, or be
/// missing). The half-written file removes itself if this fails or is abandoned.
pub async fn receive(
    app: &App,
    mut body: Body,
    max_bytes: u64,
    mut room: Room,
) -> Result<Arrived, ApiError> {
    let file = app.storage.new_file()?;
    let mut out = tokio::fs::File::from_std(file.reopen()?);
    let mut hash = Sha256::new();
    let mut size: u64 = 0;
    let interrupted = || ApiError::new(StatusCode::BAD_REQUEST, "upload_interrupted");
    loop {
        let frame = tokio::time::timeout(IDLE_LIMIT, body.frame())
            .await
            .map_err(|_| interrupted())?;
        let Some(frame) = frame else { break };
        let Ok(data) = frame.map_err(|_| interrupted())?.into_data() else {
            continue;
        };
        size += data.len() as u64;
        if size > max_bytes {
            discard(&mut body, max_bytes.saturating_sub(size)).await;
            return Err(too_large(max_bytes));
        }
        hash.update(&data);
        out.write_all(&data).await?;
        room.used(data.len() as u64);
    }
    out.flush().await?;
    if size == 0 {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "empty_upload"));
    }
    Ok(Arrived {
        file,
        sha256: hash.finalize().into(),
        size_bytes: i64::try_from(size).map_err(|_| too_large(max_bytes))?,
    })
}

/// Reads the file's details and makes it a personal book of `user`. Returns the book's id.
pub async fn add(app: App, user: Uuid, arrived: Arrived, name: String) -> Result<Uuid, ApiError> {
    let found = {
        let _turn = app
            .extraction
            .acquire()
            .await
            .map_err(|_| ApiError::internal())?;
        let work = app.storage.new_folder()?;
        extract::extract(arrived.file.path(), work.path()).await
    };
    let (format, found) = found.map_err(|refused| match refused {
        Refused::Unsupported => {
            ApiError::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_format")
        }
        Refused::Damaged => ApiError::invalid("invalid_file"),
        Refused::Io(error) => error.into(),
    })?;

    let sha256 = arrived.sha256;
    let stored = store(&app, user, arrived, format, found, &name).await;
    if stored.is_err() {
        // The file may already be in place with no book pointing at it.
        if let Err(error) = release_file(&app.db, &app.storage, &sha256).await {
            tracing::warn!("could not clean up after a failed upload: {error:?}");
        }
    }
    stored
}

async fn store(
    app: &App,
    user: Uuid,
    arrived: Arrived,
    format: Format,
    found: Extracted,
    name: &str,
) -> Result<Uuid, ApiError> {
    let Arrived {
        file,
        sha256,
        size_bytes,
    } = arrived;
    let sha256 = sha256.as_slice();
    let mut transaction = app.db.begin().await?;
    // Locking the member's row makes their uploads take turns, so two can't both squeeze under
    // the limit.
    let limit = sqlx::query_scalar!(
        r#"SELECT coalesce(u.upload_limit_bytes, s.default_upload_limit_bytes) AS "limit!"
           FROM users u, app_settings s WHERE u.id = $1 FOR UPDATE OF u"#,
        user,
    )
    .fetch_optional(&mut *transaction)
    .await?
    // Deleted while the file was arriving.
    .ok_or_else(ApiError::not_signed_in)?;
    lock_file(&mut transaction, sha256).await?;

    let already = sqlx::query_scalar!(
        "SELECT id FROM books WHERE owner_id = $1 AND file_sha256 = $2",
        user,
        sha256,
    )
    .fetch_optional(&mut *transaction)
    .await?;
    if let Some(id) = already {
        return Err(
            ApiError::new(StatusCode::CONFLICT, "duplicate").with("book_id", id.to_string())
        );
    }
    if used_bytes(&mut transaction, user)
        .await?
        .saturating_add(size_bytes)
        > limit
    {
        return Err(over_limit(limit));
    }

    sqlx::query!(
        "INSERT INTO files (sha256, format, size_bytes, has_text_layer, has_cover)
         VALUES ($1, $2, $3, $4, $5) ON CONFLICT (sha256) DO NOTHING",
        sha256,
        format.as_str(),
        size_bytes,
        found.has_text_layer,
        found.cover_webp.is_some(),
    )
    .execute(&mut *transaction)
    .await?;

    let storage = app.storage.clone();
    let book_path = storage.book(sha256, format);
    let cover_path = storage.cover(sha256);
    let cover = found.cover_webp;
    tokio::task::spawn_blocking(move || {
        storage.keep(file, &book_path)?;
        match cover {
            Some(picture) => storage.keep_bytes(&picture, &cover_path),
            None => Ok(()),
        }
    })
    .await
    .map_err(|_| ApiError::internal())??;

    let title = found
        .title
        .or_else(|| title_from(name))
        .unwrap_or_else(|| "Untitled".to_owned());
    let id = sqlx::query_scalar!(
        "INSERT INTO books (owner_id, file_sha256, title, author, description, language)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
        user,
        sha256,
        title,
        found.author,
        found.description,
        found.language,
    )
    .fetch_one(&mut *transaction)
    .await?;
    sqlx::query!(
        "INSERT INTO library_items (user_id, book_id, book_scope) VALUES ($1, $2, $1)",
        user,
        id,
    )
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(id)
}

/// When the file doesn't say what it is called, its name is the best guess.
fn title_from(file_name: &str) -> Option<String> {
    let stem = file_name
        .rsplit_once('.')
        .map_or(file_name, |(stem, _)| stem);
    extract::clean(&stem.replace(['_', '-', '.'], " "), MAX_TITLE, false)
}
