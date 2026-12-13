use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

mod writer;
pub use writer::{ApplicationStateWriter, StateWriteOutcome};

/// Stores explicit application snapshots in private, durable storage.
#[derive(Clone, Debug)]
pub struct ApplicationStateStore {
    directory: PathBuf,
}

impl ApplicationStateStore {
    /// Use a dedicated subdirectory of the application's data directory.
    pub fn new(application_data_directory: impl AsRef<Path>) -> Self {
        Self {
            directory: application_data_directory.as_ref().join("xrack-state"),
        }
    }

    fn path(&self, key: &str) -> io::Result<PathBuf> {
        if key.is_empty() || key.len() > 96 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "an XRack state key must contain 1 to 96 UTF-8 bytes",
            ));
        }
        // Encoding keeps keys distinct on case-insensitive filesystems and
        // prevents user-supplied separators from referring to other files.
        let digits = b"0123456789abcdef";
        let mut name = String::with_capacity(key.len() * 2 + 6);
        for byte in key.bytes() {
            name.push(char::from(digits[usize::from(byte >> 4)]));
            name.push(char::from(digits[usize::from(byte & 15)]));
        }
        name.push_str(".state");
        Ok(self.directory.join(name))
    }

    /// Load the last complete snapshot for this key.
    pub fn load(&self, key: &str) -> io::Result<Option<Vec<u8>>> {
        match fs::read(self.path(key)?) {
            Ok(state) => Ok(Some(state)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Read a complete snapshot on a background thread without a Tokio runtime.
    /// Await any outstanding write first if this read must see its result.
    pub async fn load_async(&self, key: &str) -> io::Result<Option<Vec<u8>>> {
        self.path(key)?;
        let store = self.clone();
        let key = key.to_owned();
        let (send, receive) = tokio::sync::oneshot::channel();
        std::thread::Builder::new()
            .name("xrack-state-reader".into())
            .spawn(move || {
                let _ = send.send(store.load(&key));
            })?;
        receive.await.map_err(io::Error::other)?
    }

    /// Atomically replace a snapshot. Concurrent readers see one whole version.
    pub fn save(&self, key: &str, state: &[u8]) -> io::Result<()> {
        let path = self.path(key)?;
        fs::create_dir_all(&self.directory)?;
        let mut staged = tempfile::NamedTempFile::new_in(&self.directory)?;
        staged.write_all(state)?;
        staged.as_file().sync_all()?;
        staged.persist(path).map_err(|error| error.error)?;
        Ok(())
    }

    /// Remove a saved snapshot. A missing key returns false.
    pub fn remove(&self, key: &str) -> io::Result<bool> {
        match fs::remove_file(self.path(key)?) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn async_load_distinguishes_missing_empty_and_invalid_state() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let store = ApplicationStateStore::new(root.path());
        let read = |key| pollster::block_on(store.load_async(key));
        assert_eq!(read("name")?, None);
        store.save("name", b"")?;
        assert_eq!(read("name")?, Some(Vec::new()));
        store.save("name", "乔".as_bytes())?;
        assert_eq!(read("name")?, Some("乔".as_bytes().to_vec()));
        assert_eq!(read("").unwrap_err().kind(), io::ErrorKind::InvalidInput);
        fs::remove_file(store.path("name")?)?;
        fs::create_dir(store.path("name")?)?;
        assert!(read("name").is_err());
        Ok(())
    }

    #[test]
    fn a_new_store_reads_saved_bytes_and_deletion_is_idempotent() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let store = ApplicationStateStore::new(root.path());
        let key = "../界面";
        assert_eq!(store.load(key)?, None);
        store.save(key, &[0, 32, 255])?;

        let restored = ApplicationStateStore::new(root.path());
        assert_eq!(restored.load(key)?, Some(vec![0, 32, 255]));
        assert!(restored.remove(key)?);
        assert!(!store.remove(key)?);
        assert_eq!(store.load(key)?, None);
        assert_eq!(
            store.save("", b"bad").unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(fs::read_dir(root.path())?.count(), 1);
        Ok(())
    }

    #[test]
    fn replacing_state_never_exposes_a_partial_snapshot() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let store = ApplicationStateStore::new(root.path());
        let old = vec![1; 4096];
        let new = vec![2; 8192];
        store.save("settings", &old)?;

        std::thread::scope(|threads| -> io::Result<()> {
            let worker = threads.spawn(|| -> io::Result<()> {
                for _ in 0..8 {
                    store.save("settings", &new)?;
                    store.save("settings", &old)?;
                }
                Ok(())
            });
            for _ in 0..64 {
                let state = store.load("settings")?;
                assert!(state.as_ref() == Some(&old) || state.as_ref() == Some(&new));
            }
            worker.join().unwrap()
        })
    }
}
