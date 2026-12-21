//! Uploaded files and their covers on disk, named by the hash of their content, so the same file
//! is kept once however many books are made from it. Whoever adds or removes one holds the
//! database's lock for that hash (see `library::lock_file`).

use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

use tempfile::{NamedTempFile, TempDir};

use crate::{error::ApiError, extract::Format};

#[derive(Clone, Debug)]
pub struct Storage {
    root: PathBuf,
    /// Never used up by files: the database is usually on the same disk, and stops without room.
    pub min_free_bytes: u64,
    /// Bytes promised to files that are still being written.
    promised: Arc<Mutex<u64>>,
}

/// Room on the disk set aside for a file being written. What is left of it is given back when this
/// is dropped.
pub struct Room {
    promised: Arc<Mutex<u64>>,
    left: u64,
}

impl Room {
    /// These bytes are on the disk now, so they no longer need to be set aside.
    pub fn used(&mut self, bytes: u64) {
        let bytes = bytes.min(self.left);
        self.left -= bytes;
        *lock(&self.promised) -= bytes;
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.used(self.left);
    }
}

fn lock(promised: &Mutex<u64>) -> MutexGuard<'_, u64> {
    promised
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Storage {
    pub fn new(root: PathBuf, min_free_bytes: u64) -> Self {
        Self {
            root,
            min_free_bytes,
            promised: Arc::default(),
        }
    }

    /// Sets aside room for a file of this size, or refuses if that would leave the disk too full.
    pub fn room_for(&self, bytes: u64) -> Result<Room, ApiError> {
        let mut promised = lock(&self.promised);
        let (_, free) = self.disk_space()?;
        let needed = bytes
            .saturating_add(*promised)
            .saturating_add(self.min_free_bytes);
        if needed > free {
            tracing::warn!("refused a file of {bytes} bytes: only {free} bytes free on the disk");
            return Err(ApiError::server_full());
        }
        *promised += bytes;
        Ok(Room {
            promised: self.promised.clone(),
            left: bytes,
        })
    }

    pub fn book(&self, sha256: &[u8], format: Format) -> PathBuf {
        self.named("books", sha256, format.as_str())
    }

    pub fn cover(&self, sha256: &[u8]) -> PathBuf {
        self.named("covers", sha256, "webp")
    }

    fn named(&self, kind: &str, sha256: &[u8], extension: &str) -> PathBuf {
        let name = hex(sha256);
        let mut path = self.root.join(kind);
        path.push(name.get(..2).unwrap_or("00"));
        path.push(format!("{name}.{extension}"));
        path
    }

    /// The folder for files still arriving. On the same disk as the rest, so keeping one is a
    /// rename.
    fn temporary(&self) -> PathBuf {
        self.root.join("tmp")
    }

    /// Makes the folders and removes what an earlier run left half done. Called once, at start.
    pub fn prepare(&self) -> io::Result<()> {
        match std::fs::remove_dir_all(self.temporary()) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        std::fs::create_dir_all(self.temporary())
    }

    /// An empty file that removes itself unless it is kept.
    pub fn new_file(&self) -> io::Result<NamedTempFile> {
        std::fs::create_dir_all(self.temporary())?;
        NamedTempFile::new_in(self.temporary())
    }

    /// An empty folder that removes itself.
    pub fn new_folder(&self) -> io::Result<TempDir> {
        std::fs::create_dir_all(self.temporary())?;
        TempDir::new_in(self.temporary())
    }

    /// Moves a finished file into place. If the same content is already there, it stays.
    pub fn keep(&self, file: NamedTempFile, at: &Path) -> io::Result<()> {
        if at.is_file() {
            return Ok(());
        }
        if let Some(folder) = at.parent() {
            std::fs::create_dir_all(folder)?;
        }
        file.as_file().sync_all()?;
        file.persist(at).map_err(|error| error.error)?;
        Ok(())
    }

    pub fn keep_bytes(&self, data: &[u8], at: &Path) -> io::Result<()> {
        let mut file = self.new_file()?;
        file.write_all(data)?;
        self.keep(file, at)
    }

    /// Everything kept for this content. What is already gone is no error.
    pub fn remove(&self, sha256: &[u8]) -> io::Result<()> {
        let paths = [
            self.book(sha256, Format::Pdf),
            self.book(sha256, Format::Epub),
            self.cover(sha256),
        ];
        for path in paths {
            match std::fs::remove_file(path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }

    /// Bytes on the disk that holds the files: (all of it, free for us).
    pub fn disk_space(&self) -> io::Result<(u64, u64)> {
        // Before the first upload the folder may not be there yet.
        std::fs::create_dir_all(&self.root)?;
        let disk = rustix::fs::statvfs(&self.root)?;
        Ok((
            disk.f_blocks.saturating_mul(disk.f_frsize),
            disk.f_bavail.saturating_mul(disk.f_frsize),
        ))
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_is_promised_once() {
        let folder = tempfile::tempdir().unwrap();
        let storage = Storage::new(folder.path().to_owned(), 0);
        let (_, free) = storage.disk_space().unwrap();
        // More than half, so that there is never room for two, whatever else uses the disk.
        let most = free / 10 * 6;
        let mut first = storage.room_for(most).unwrap();
        assert!(storage.room_for(most).is_err());
        first.used(most);
        drop(storage.room_for(most).unwrap());
        drop(first);
        assert_eq!(*lock(&storage.promised), 0);

        let careful = Storage::new(folder.path().to_owned(), most);
        assert!(careful.room_for(most).is_err());
        assert!(careful.room_for(1).is_ok());
    }
}
