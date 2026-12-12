//! Read committed mobile shares from app-owned storage.

use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Shares stored in the application or Share Extension's private inbox.
#[derive(Clone, Debug)]
pub struct ShareInbox {
    root: PathBuf,
}

/// A completed share. Its paths remain in the inbox until acknowledged.
#[derive(Clone, Debug)]
pub struct ReceivedShare {
    pub id: String,
    pub text: Option<String>,
    pub files: Vec<PathBuf>,
}

impl ShareInbox {
    /// Open the same App Group configured in the application and extension entitlements.
    #[cfg(target_os = "ios")]
    pub fn new(app_group: &str) -> Result<Self, String> {
        use objc2::rc::autoreleasepool;
        use objc2_foundation::{NSFileManager, NSString};

        autoreleasepool(|_| {
            let identifier = NSString::from_str(app_group);
            // SAFETY: Foundation returns an optional file URL in the app's entitled App Group.
            let url = unsafe {
                NSFileManager::defaultManager()
                    .containerURLForSecurityApplicationGroupIdentifier(&identifier)
            }
            .ok_or("The app and Share Extension need the same App Group.")?;
            // SAFETY: The retained container URL is live through this autorelease pool.
            let path = unsafe { url.path() }.ok_or("The App Group has no readable path.")?;
            Ok(Self::in_container(Path::new(&path.to_string())))
        })
    }

    pub(crate) fn in_container(container: &Path) -> Self {
        Self {
            root: container.join("xrack-share-inbox-v1"),
        }
    }

    /// Read complete deliveries, oldest first. Import on a worker when reading large batches.
    pub fn pending(&self) -> io::Result<Vec<ReceivedShare>> {
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut completed = Vec::new();
        for entry in entries {
            let entry = entry?;
            let Some(id) = entry
                .file_name()
                .to_str()
                .filter(|id| valid_id(id))
                .map(str::to_owned)
            else {
                continue;
            };
            let metadata = match entry.metadata() {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            let created = metadata
                .created()
                .or_else(|_| metadata.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            completed.push((created, id, entry.path()));
        }
        completed.sort_unstable();
        let mut result = Vec::with_capacity(completed.len());
        for (_, id, path) in completed {
            match read_share(id, &path) {
                Ok(share) => result.push(share),
                Err(error)
                    if error.kind() == ErrorKind::NotFound
                        && matches!(path.try_exists(), Ok(false)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(result)
    }

    /// Read a complete delivery by ID.
    pub fn delivery(&self, id: &str) -> io::Result<ReceivedShare> {
        read_share(id.to_owned(), &self.delivery_path(id)?)
    }

    /// Release the saved share after the application has imported the resources it needs.
    pub fn acknowledge(&self, id: &str) -> io::Result<()> {
        let delivery = self.delivery_path(id)?;
        if !delivery.try_exists()? {
            return Ok(());
        }
        let staging = tempfile::Builder::new()
            .prefix(".acknowledged-")
            .tempdir_in(&self.root)?;
        match fs::rename(delivery, staging.path().join("share")) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        staging.close()
    }

    fn delivery_path(&self, id: &str) -> io::Result<PathBuf> {
        if !valid_id(id) {
            return Err(invalid("Invalid share identifier."));
        }
        Ok(self.root.join(id))
    }
}

fn valid_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(index, value)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                value == b'-'
            } else {
                value.is_ascii_digit() || matches!(value, b'A'..=b'F')
            }
        })
}

fn read_share(id: String, folder: &Path) -> io::Result<ReceivedShare> {
    if !fs::symlink_metadata(folder)?.is_dir() {
        return Err(invalid("Invalid share directory."));
    }
    let text_path = folder.join("text.txt");
    let text = match fs::symlink_metadata(&text_path) {
        Ok(metadata) if metadata.is_file() => Some(fs::read_to_string(&text_path)?),
        Ok(_) => return Err(invalid("Invalid share text file.")),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };

    let files_dir = folder.join("files");
    let files = match fs::symlink_metadata(&files_dir) {
        Ok(metadata) if metadata.is_dir() => read_files(&files_dir)?,
        Ok(_) => return Err(invalid("Invalid share files directory.")),
        Err(error) if error.kind() == ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error),
    };
    if text.is_none() && files.is_empty() {
        return Err(invalid("The share has no content."));
    }
    Ok(ReceivedShare { id, text, files })
}

fn read_files(directory: &Path) -> io::Result<Vec<PathBuf>> {
    let slots = fs::read_dir(directory)?.collect::<Result<Vec<_>, _>>()?;
    if slots.len() > 32 {
        return Err(invalid("The share has too many attachments."));
    }
    (0..slots.len())
        .map(|index| {
            let slot = directory.join(index.to_string());
            if !fs::symlink_metadata(&slot)?.is_dir() {
                return Err(invalid("Invalid attachment directory."));
            }
            let mut entries = fs::read_dir(slot)?;
            let file = entries
                .next()
                .transpose()?
                .ok_or_else(|| invalid("The share attachment is missing."))?;
            if entries.next().is_some() || !file.file_type()?.is_file() {
                return Err(invalid("Invalid share attachment."));
            }
            Ok(file.path())
        })
        .collect()
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_committed_batches_and_acknowledges_them_explicitly() -> io::Result<()> {
        let container = tempfile::tempdir()?;
        let inbox = ShareInbox::in_container(container.path());
        let id = "B619B549-D44C-4A95-A8A0-C84C991B8342";
        let staging = inbox.root.join(format!(".incoming-{id}"));
        fs::create_dir_all(staging.join("files/0"))?;
        fs::create_dir_all(staging.join("files/1"))?;
        fs::write(staging.join("text.txt"), "共享内容 https://example.org")?;
        fs::write(staging.join("files/0/笔记.txt"), b"first")?;
        fs::write(staging.join("files/1/笔记.txt"), b"second")?;
        assert!(inbox.pending()?.is_empty());
        fs::rename(staging, inbox.root.join(id))?;
        let shares = inbox.pending()?;
        assert_eq!(shares.len(), 1);
        assert_eq!(shares[0].id, id);
        assert_eq!(inbox.delivery(id)?.files, shares[0].files);
        assert_eq!(
            shares[0].text.as_deref(),
            Some("共享内容 https://example.org")
        );
        assert_eq!(fs::read(&shares[0].files[0])?, b"first");
        assert_eq!(fs::read(&shares[0].files[1])?, b"second");
        assert_eq!(inbox.pending()?.len(), 1);
        assert!(inbox.acknowledge("../../../").is_err());
        inbox.acknowledge(id)?;
        inbox.acknowledge(id)?;
        assert!(inbox.pending()?.is_empty());
        Ok(())
    }
}
