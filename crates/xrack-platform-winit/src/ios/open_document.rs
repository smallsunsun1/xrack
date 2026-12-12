use objc2::rc::{Retained, autoreleasepool};
use objc2_foundation::{NSData, NSDataWritingOptions, NSFileManager, NSURL};
use std::{
    fs::File,
    io::{self, Read},
};

use super::directory::{self, Coordination, SecurityScope, coordinated_access, local_path};

/// A security-scoped file selected for in-place access from iOS Files.
/// Read, write and bookmark operations may block on the file provider.
#[derive(Clone)]
pub struct MobileDocument {
    url: Retained<NSURL>,
    name: String,
    writable: bool,
}

impl MobileDocument {
    pub(crate) fn selected(url: Retained<NSURL>, writable: bool) -> io::Result<Self> {
        // SAFETY: The picker or bookmark resolution provided an immutable NSURL.
        let name = unsafe { url.lastPathComponent() }
            .filter(|_| unsafe { url.isFileURL() })
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Choose a file URL"))?
            .to_string();
        Ok(Self {
            url,
            name,
            writable,
        })
    }

    pub(crate) fn restore(data: &[u8], writable: bool) -> io::Result<Self> {
        autoreleasepool(|_| {
            let document = Self::selected(
                directory::resolve_bookmark(
                    data,
                    "The document bookmark is stale. Open the document again.",
                )?,
                writable,
            )?;
            document.validate_access()?;
            Ok(document)
        })
    }

    pub(crate) fn validate_access(&self) -> io::Result<()> {
        self.access(Coordination::Read, |url| {
            File::open(local_path(url)?)?;
            if self.writable {
                // SAFETY: The coordinated URL and its scope stay valid during the query.
                let writable = unsafe {
                    url.path().is_some_and(|path| {
                        NSFileManager::defaultManager().isWritableFileAtPath(&path)
                    })
                };
                if !writable {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "Files only permits reading this document.",
                    ));
                }
            }
            Ok(())
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn is_writable(&self) -> bool {
        self.writable
    }

    /// Read the document under its security scope and enforce the byte limit.
    pub fn read(&self, max_bytes: usize) -> Result<Vec<u8>, String> {
        if max_bytes == 0 {
            return Err("The document read limit must be positive.".into());
        }
        self.access(Coordination::Read, |url| {
            let file = File::open(local_path(url)?)?;
            let mut bytes = Vec::new();
            file.take((max_bytes as u64).saturating_add(1))
                .read_to_end(&mut bytes)?;
            if bytes.len() > max_bytes {
                return Err(io::Error::other(
                    "The document exceeds the requested byte limit.",
                ));
            }
            Ok(bytes)
        })
        .map_err(|error| error.to_string())
    }

    /// Coordinate a replacement of the complete document using Foundation's atomic write.
    pub fn replace(&self, contents: &[u8]) -> Result<(), String> {
        if !self.writable {
            return Err("This handle was opened for reading.".into());
        }
        self.access(Coordination::Replace, |url| {
            // SAFETY: The coordinator borrows the destination URL for this synchronous write.
            unsafe {
                NSData::with_bytes(contents)
                    .writeToURL_options_error(url, NSDataWritingOptions::NSDataWritingAtomic)
            }
            .map_err(|error| io::Error::other(error.localizedDescription().to_string()))
        })
        .map_err(|error| error.to_string())
    }

    /// Create an opaque bookmark for storage in private app data.
    pub fn bookmark_data(&self) -> Result<Vec<u8>, String> {
        self.access(Coordination::Read, directory::bookmark_data)
            .map_err(|error| error.to_string())
    }

    fn access<T>(
        &self,
        mode: Coordination,
        use_file: impl FnOnce(&NSURL) -> io::Result<T>,
    ) -> io::Result<T> {
        autoreleasepool(|_| {
            let _scope = SecurityScope::start(&self.url);
            coordinated_access(&self.url, mode, |url| {
                let metadata = local_path(url)?.symlink_metadata()?;
                if !metadata.is_file() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "The selected item is not a regular file.",
                    ));
                }
                use_file(url)
            })
        })
    }
}
