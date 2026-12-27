use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

mod writer;
pub use writer::{ApplicationStateWriter, StateWriteConflict, StateWriteOutcome};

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
        self.run_async(key, |store, key| store.load(key)).await
    }

    async fn run_async<T: Send + 'static>(
        &self,
        key: &str,
        work: impl FnOnce(&Self, &str) -> io::Result<T> + Send + 'static,
    ) -> io::Result<T> {
        self.path(key)?;
        let store = self.clone();
        let key = key.to_owned();
        let (send, receive) = tokio::sync::oneshot::channel();
        std::thread::Builder::new()
            .name("xrack-state-io".into())
            .spawn(move || {
                let _ = send.send(work(&store, &key));
            })?;
        receive.await.map_err(io::Error::other)?
    }

    // Rename replaces the snapshot's inode. Lock a stable file shared by
    // every store instance, including other processes using the same folder.
    // Drop the handle after publication, before calling any completion.
    fn lock_commits(&self) -> io::Result<File> {
        fs::create_dir_all(&self.directory)?;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.directory.join(".commit.lock"))?;
        lock.lock()?;
        Ok(lock)
    }

    fn stage(&self, state: &[u8]) -> io::Result<tempfile::NamedTempFile> {
        fs::create_dir_all(&self.directory)?;
        let mut staged = tempfile::NamedTempFile::new_in(&self.directory)?;
        staged.write_all(state)?;
        staged.as_file().sync_all()?;
        Ok(staged)
    }

    fn publish(staged: tempfile::NamedTempFile, path: &Path) -> io::Result<()> {
        // Windows can deny replacement while a reader holds the previous
        // snapshot open. Keep the commit lock and retry the same atomic move.
        #[cfg(windows)]
        let staged = {
            let mut pending = staged;
            for delay in [1, 2, 4, 8] {
                match pending.persist(path) {
                    Ok(_) => return Ok(()),
                    Err(e) if matches!(e.error.raw_os_error(), Some(5 | 32)) => {
                        pending = e.file;
                        std::thread::sleep(std::time::Duration::from_millis(delay));
                    }
                    Err(e) => return Err(e.error),
                }
            }
            pending
        };
        staged.persist(path).map_err(|e| e.error)?;
        Ok(())
    }

    /// Atomically replace a snapshot. Concurrent readers see one whole version.
    pub fn save(&self, key: &str, state: &[u8]) -> io::Result<()> {
        let path = self.path(key)?;
        let staged = self.stage(state)?;
        let _lock = self.lock_commits()?;
        Self::publish(staged, &path)
    }

    /// Publish only if the stored bytes still match the caller's last read.
    /// `None` means absent, distinct from a present, zero-length snapshot.
    /// Pass `None` as the replacement to delete. A mismatch returns `Ok(false)`
    /// without changing the file. Equal bytes match even after intervening edits.
    pub fn compare_exchange(
        &self,
        key: &str,
        expected: Option<&[u8]>,
        replacement: Option<&[u8]>,
    ) -> io::Result<bool> {
        let path = self.path(key)?;
        let _lock = self.lock_commits()?;
        if self.load(key)?.as_deref() != expected {
            return Ok(false);
        }
        if replacement != expected {
            match replacement {
                Some(bytes) => {
                    Self::publish(self.stage(bytes)?, &path)?;
                }
                None => fs::remove_file(path)?,
            }
        }
        Ok(true)
    }

    /// Run a conditional update off the UI thread. Once started, dropping
    /// the future stops observation but does not cancel a file commit.
    pub async fn compare_exchange_async(
        &self,
        key: &str,
        expected: Option<Vec<u8>>,
        replacement: Option<Vec<u8>>,
    ) -> io::Result<bool> {
        self.run_async(key, move |store, key| {
            store.compare_exchange(key, expected.as_deref(), replacement.as_deref())
        })
        .await
    }

    /// Remove a saved snapshot. A missing key returns false.
    pub fn remove(&self, key: &str) -> io::Result<bool> {
        let path = self.path(key)?;
        if !self.directory.try_exists()? {
            return Ok(false);
        }
        let _lock = self.lock_commits()?;
        match fs::remove_file(path) {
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
    fn conditional_commits_distinguish_delete_empty_conflict_and_io_failure() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let first = ApplicationStateStore::new(root.path());
        let other = ApplicationStateStore::new(root.path());
        let key = "settings/preferences";
        assert!(first.compare_exchange(key, None, None)?);
        assert!(first.compare_exchange(key, None, Some(b""))?);
        assert!(!other.compare_exchange(key, None, Some(b"overwrite"))?);
        assert_eq!(other.load(key)?, Some(vec![]));
        assert!(pollster::block_on(other.compare_exchange_async(
            key,
            Some(vec![]),
            Some(vec![0, 255]),
        ))?);
        assert!(!first.compare_exchange(key, Some(b""), None)?);
        assert!(!pollster::block_on(
            first.compare_exchange_async(key, None, None)
        )?);
        assert_eq!(other.load(key)?, Some(vec![0, 255]));
        let writer = other.writer(key, std::time::Duration::ZERO)?;
        assert_eq!(
            pollster::block_on(writer.stage(Some(vec![1])))?,
            StateWriteOutcome::Applied
        );
        assert!(!first.compare_exchange(key, Some(&[0, 255]), None)?);
        assert!(other.compare_exchange(key, Some(&[1]), None)?);
        assert_eq!(first.load(key)?, None);
        assert_eq!(
            first.compare_exchange("", None, None).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        fs::create_dir(first.path(key)?)?;
        assert!(first.compare_exchange(key, None, Some(b"bad")).is_err());
        assert!(first.path(key)?.is_dir());
        Ok(())
    }

    #[test]
    fn only_one_independent_process_can_replace_the_same_base() -> io::Result<()> {
        use std::process::Command;
        use std::time::{Duration, Instant};
        const ROOT: &str = "TEST_XRACK_STATE_RACE";
        const KEY: &str = "shared";
        if let Some(directory) = std::env::var_os(ROOT) {
            let root = PathBuf::from(directory);
            let store = ApplicationStateStore::new(&root);
            let id = std::process::id().to_string();
            let base = store.load(KEY)?;
            assert_eq!(base.as_deref(), Some(b"start".as_slice()));
            fs::write(root.join(format!("ready-{id}")), [])?;
            if store.compare_exchange(KEY, base.as_deref(), Some(id.as_bytes()))? {
                fs::write(root.join(format!("won-{id}")), [])?;
            }
            return Ok(());
        }
        let root = tempfile::tempdir()?;
        let store = ApplicationStateStore::new(root.path());
        store.save(KEY, b"start")?;
        // Hold the same commit lock so every process reads the same base first.
        let gate = store.lock_commits()?;
        let mut children = Vec::new();
        for _ in 0..4 {
            children.push(
                Command::new(std::env::current_exe()?)
                    .arg("only_one_independent_process_can_replace_the_same_base")
                    .env(ROOT, root.path())
                    .spawn()?,
            );
        }
        let deadline = Instant::now() + Duration::from_secs(15);
        let ready = || {
            children
                .iter()
                .all(|child| root.path().join(format!("ready-{}", child.id())).exists())
        };
        while !ready() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let synchronized = ready();
        drop(gate);
        let mut winners = Vec::new();
        for mut child in children {
            assert!(child.wait()?.success());
            let id = child.id().to_string();
            if root.path().join(format!("won-{id}")).exists() {
                winners.push(id);
            }
        }
        assert!(synchronized);
        assert_eq!(winners.len(), 1);
        assert_eq!(store.load(KEY)?.as_deref(), Some(winners[0].as_bytes()));
        Ok(())
    }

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
