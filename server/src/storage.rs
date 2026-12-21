//! Uploaded files and their covers on disk, named by the hash of their content, so the same file
//! is kept once however many books are made from it. Whoever adds or removes one holds the
//! database's lock for that hash (see `library::lock_file`).

use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

use tempfile::{NamedTempFile, TempDir};

use crate::extract::Format;

#[derive(Clone, Debug)]
pub struct Storage {
    root: PathBuf,
}

impl Storage {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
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
