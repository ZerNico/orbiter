//! The data directory: a lock so only one Orbiter uses it, the secret key, and JSON files.
//!
//! Files are only readable by the user (0600 on Unix): `accounts.json` holds game passwords in
//! plain text, which is honest about what a key stored next to it would protect.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

pub struct DataDir {
    path: PathBuf,
    /// Held open for the process's lifetime; the OS releases the lock when it exits.
    _lock: File,
}

impl DataDir {
    pub fn open(path: &Path) -> io::Result<Self> {
        fs::create_dir_all(path)?;
        let lock = File::create(path.join("orbiter.lock"))?;
        lock.try_lock().map_err(|_| {
            io::Error::other(format!(
                "another Orbiter is already using {}",
                path.display()
            ))
        })?;
        Ok(Self {
            path: path.to_owned(),
            _lock: lock,
        })
    }

    /// Where the directory is.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The 32-byte secret key, created on first use. Replacing it logs every session out.
    pub fn secret_key(&self) -> io::Result<[u8; 32]> {
        let path = self.path.join("secret.key");
        match fs::read(&path) {
            Ok(bytes) => bytes
                .try_into()
                .map_err(|_| io::Error::other(format!("{} is not 32 bytes", path.display()))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let key = random_bytes::<32>();
                write_private(&path, &key)?;
                Ok(key)
            }
            Err(e) => Err(e),
        }
    }

    /// Reads `name`, or `None` if it doesn't exist yet.
    pub fn read_json<T: DeserializeOwned>(&self, name: &str) -> io::Result<Option<T>> {
        match fs::read(self.path.join(name)) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(io::Error::other),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Reads `name` as [`Self::read_json`]; unreadable (logged) or missing, the default.
    pub fn read_or_default<T: DeserializeOwned + Default>(&self, name: &str) -> T {
        (self.read_json(name))
            .unwrap_or_else(|e| {
                tracing::warn!("reading {name}: {e}");
                None
            })
            .unwrap_or_default()
    }

    /// Writes `name` (its folder made if need be) atomically, as [`write_atomic`].
    pub fn write_json<T: Serialize>(&self, name: &str, value: &T) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
        write_atomic(&self.path.join(name), &bytes)
    }

    /// Writes `name` as [`Self::write_json`]; a failure is logged. False if it failed.
    pub fn write_or_warn<T: Serialize>(&self, name: &str, value: &T) -> bool {
        let written = self.write_json(name, value);
        if let Err(e) = &written {
            tracing::warn!("saving {name}: {e}");
        }
        written.is_ok()
    }
}

/// Writes `path` beside it first, then renames it there: a crash leaves the old file or the new
/// one, never half of one. Its folder is made if need be.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    write_private(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the OS random number generator failed");
    bytes
}

/// A short random id, e.g. `3f9a1c07be`.
pub fn random_id() -> String {
    hex(&random_bytes::<5>())
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A fresh path under the system's temp folder, removed with what's in it when dropped, so a
/// failed test leaves nothing behind either.
#[cfg(test)]
pub(crate) struct TestDir(PathBuf);

#[cfg(test)]
impl TestDir {
    pub(crate) fn new() -> Self {
        Self(std::env::temp_dir().join(format!("orbiter-test-{}", random_id())))
    }
}

#[cfg(test)]
impl std::ops::Deref for TestDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

#[cfg(test)]
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_open_of_the_same_dir_fails() {
        let dir = TestDir::new();
        let first = DataDir::open(&dir).unwrap();
        assert!(DataDir::open(&dir).is_err());
        drop(first);
        assert!(DataDir::open(&dir).is_ok());
    }

    #[test]
    fn secret_key_is_stable() {
        let dir = TestDir::new();
        let data = DataDir::open(&dir).unwrap();
        assert_eq!(data.secret_key().unwrap(), data.secret_key().unwrap());
    }
}
