use block2::RcBlock;
use objc2::{rc::Retained, rc::autoreleasepool, runtime::Bool};
use objc2_foundation::{
    NSData, NSFileCoordinator, NSFileCoordinatorReadingOptions, NSFileCoordinatorWritingOptions,
    NSFileManager, NSSearchPathDirectory, NSSearchPathDomainMask, NSString, NSURL,
    NSURLBookmarkCreationOptions, NSURLBookmarkResolutionOptions,
};
use std::{
    cell::{Cell, RefCell},
    fs::File,
    io::{self, Write},
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    path::{Component, Path, PathBuf},
    ptr::NonNull,
};
use tempfile::NamedTempFile;

pub(crate) fn application_data_dir() -> Result<PathBuf, String> {
    application_directory(
        NSSearchPathDirectory::NSApplicationSupportDirectory,
        "iOS application storage is unavailable",
    )
}

pub(crate) fn application_cache_dir() -> Result<PathBuf, String> {
    application_directory(
        NSSearchPathDirectory::NSCachesDirectory,
        "iOS application cache is unavailable",
    )
}

fn application_directory(directory: NSSearchPathDirectory, error: &str) -> Result<PathBuf, String> {
    autoreleasepool(|_| {
        // SAFETY: Foundation returns file URLs in the application's local sandbox.
        let directories = unsafe {
            NSFileManager::defaultManager()
                .URLsForDirectory_inDomains(directory, NSSearchPathDomainMask::NSUserDomainMask)
        };
        directories
            .first()
            .and_then(|directory| unsafe { directory.path() })
            .map(|path| PathBuf::from(path.to_string()))
            .ok_or_else(|| error.into())
    })
}

/// A directory granted by the iOS Files picker.
#[derive(Clone)]
pub struct IosDirectory {
    url: Retained<NSURL>,
    writable: bool,
}

impl IosDirectory {
    pub(crate) fn new(url: Retained<NSURL>) -> Result<Self, &'static str> {
        Self::with_mode(url, false)
    }

    pub(crate) fn with_mode(url: Retained<NSURL>, writable: bool) -> Result<Self, &'static str> {
        // SAFETY: UIKit supplied an immutable URL for the selected directory.
        if unsafe { url.isFileURL() } {
            Ok(Self { url, writable })
        } else {
            Err("The picker returned an invalid directory URL.")
        }
    }

    pub fn is_writable(&self) -> bool {
        self.writable
    }

    /// Create an opaque iOS bookmark that the application can keep in private storage.
    /// Call from a worker thread. The bookmark may require renewed authorization later.
    pub fn bookmark_data(&self) -> io::Result<Vec<u8>> {
        autoreleasepool(|_| {
            let _scope = self.require_access()?;
            bookmark_data(&self.url)
        })
    }

    /// Restore a directory from bytes created by [`Self::bookmark_data`].
    /// Call from a worker thread. Resolution does not display a chooser. A stale
    /// bookmark or unavailable directory requires the user to choose the folder again.
    pub fn from_bookmark(data: &[u8]) -> io::Result<Self> {
        Self::restore(data, false)
    }

    /// Restore a directory for writing from an app-private bookmark on a worker thread.
    pub fn from_writable_bookmark(data: &[u8]) -> io::Result<Self> {
        Self::restore(data, true)
    }

    fn restore(data: &[u8], writable: bool) -> io::Result<Self> {
        autoreleasepool(|_| {
            let url = resolve_bookmark(data, "The folder bookmark is stale")?;
            let directory = Self::with_mode(url, writable)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            directory.with_read_access("", |path| {
                if !path.metadata()?.is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "The bookmark does not refer to a directory",
                    ));
                }
                if writable {
                    let path = NSString::from_str(
                        path.to_str()
                            .ok_or_else(|| io::Error::other("The folder path is not UTF-8"))?,
                    );
                    // SAFETY: The path is borrowed only for the query, under the active security scope.
                    if !unsafe { NSFileManager::defaultManager().isWritableFileAtPath(&path) } {
                        return Err(io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            "Files does not grant write access to this folder",
                        ));
                    }
                }
                Ok(())
            })?;
            Ok(directory)
        })
    }

    /// Coordinate a read of the directory or a relative item inside it.
    ///
    /// Pass an empty path to enumerate the selected directory. Finish all filesystem
    /// I/O in the callback, while the system grant and coordinated path are valid.
    /// Call from a worker thread because a document provider may block the read.
    pub fn with_read_access<T>(
        &self,
        relative: impl AsRef<Path>,
        read: impl FnOnce(&Path) -> io::Result<T>,
    ) -> io::Result<T> {
        self.coordinate_item(relative.as_ref(), Coordination::Read, read)
    }

    /// Create a directory at a relative path with an existing parent. Call on a worker thread.
    pub fn create_directory(&self, relative: impl AsRef<Path>) -> io::Result<()> {
        self.create_item(relative.as_ref(), |path| std::fs::create_dir(path))
    }

    /// Save a new file in the selected directory without overwriting an existing item.
    /// Call from a worker thread while the document provider performs the I/O.
    pub fn create_file(&self, relative: impl AsRef<Path>, contents: &[u8]) -> io::Result<()> {
        self.create_item(relative.as_ref(), |path| {
            let parent = path
                .parent()
                .ok_or_else(|| io::Error::other("The file has no parent directory"))?;
            let mut staged = tempfile::Builder::new()
                .prefix(".xrack-save-")
                .tempfile_in(parent)?;
            staged.write_all(contents)?;
            staged.as_file().sync_all()?;
            staged
                .persist_noclobber(path)
                .map_err(|error| error.error)?;
            Ok(())
        })
    }

    fn create_item(
        &self,
        relative: &Path,
        create: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<()> {
        if !self.writable {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "The folder has no write grant.",
            ));
        }
        let name = relative
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.trim().is_empty() && !name.contains(['\\', '\0']))
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "Specify a file or folder name")
            })?;
        let parent = relative.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Expected a relative directory item",
            )
        })?;
        self.coordinate_item(parent, Coordination::Write, |path| {
            let root = local_path(&self.url)?.canonicalize()?;
            let directory = path.canonicalize()?;
            if !directory.starts_with(&root) || !directory.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "The destination is outside the selected directory",
                ));
            }
            create(&directory.join(name))
        })
    }

    fn coordinate_item<T>(
        &self,
        relative: &Path,
        coordination: Coordination,
        access: impl FnOnce(&Path) -> io::Result<T>,
    ) -> io::Result<T> {
        autoreleasepool(|_| {
            let mut url = self.url.clone();
            for part in relative.components() {
                let part = match part {
                    Component::CurDir => continue,
                    Component::Normal(part) => part.to_str(),
                    _ => None,
                }
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Expected a relative UTF-8 directory item",
                    )
                })?;
                // SAFETY: Append a validated component to the retained URL.
                url = unsafe { url.URLByAppendingPathComponent(&NSString::from_str(part)) }
                    .ok_or_else(|| io::Error::other("Could not resolve the directory item"))?;
            }

            let _scope = self.require_access()?;
            coordinated_access(&url, coordination, |url| access(&local_path(url)?))
        })
    }

    fn require_access(&self) -> io::Result<SecurityScope<'_>> {
        SecurityScope::start(&self.url).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Files did not grant access to the selected directory",
            )
        })
    }

    pub(crate) fn import_copy(&self, staging: &Path) -> io::Result<PathBuf> {
        self.with_read_access("", |source| {
            if !source.symlink_metadata()?.is_dir() {
                return Err(io::Error::other("Files did not return a directory"));
            }
            let name = source
                .file_name()
                .ok_or_else(|| io::Error::other("The selected directory has no name"))?;
            let destination = staging.join(name);
            let path = |path: &Path| {
                path.to_str()
                    .map(NSString::from_str)
                    .ok_or_else(|| io::Error::other("The folder path is not UTF-8"))
            };
            let original = path(source)?;
            let target = path(&destination)?;
            // SAFETY: The source is coordinated and security-scoped for the duration of the copy.
            unsafe {
                NSFileManager::defaultManager().copyItemAtPath_toPath_error(&original, &target)
            }
            .map_err(|error| io::Error::other(error.localizedDescription().to_string()))?;
            Ok(destination)
        })
    }

    pub(crate) fn copy_files(&self, sources: &[PathBuf]) -> io::Result<()> {
        autoreleasepool(|_| {
            // A picker URL may already be writable inside the app's sandbox.
            let _scope = SecurityScope::start(&self.url);
            coordinated_access(&self.url, Coordination::Write, |url| {
                // SAFETY: The coordinator borrows the URL for this synchronous accessor.
                let path = unsafe { url.path() }
                    .ok_or_else(|| io::Error::other("Files supplied no local directory path"))?;
                let directory = PathBuf::from(path.to_string());
                // Stage all copies before publishing any filenames in the selected directory.
                let copies = sources
                    .iter()
                    .map(|source| {
                        let mut input = File::open(source)?;
                        if !input.metadata()?.is_file() {
                            return Err(io::Error::other("The source must be a file"));
                        }
                        let mut copy = tempfile::Builder::new()
                            .prefix(".xrack-export-")
                            .tempfile_in(&directory)?;
                        io::copy(&mut input, copy.as_file_mut())?;
                        copy.as_file().sync_all()?;
                        Ok((source, copy))
                    })
                    .collect::<io::Result<Vec<_>>>()?;
                for (saved, (source, copy)) in copies.into_iter().enumerate() {
                    publish_copy(&directory, source, copy).map_err(|error| {
                        io::Error::new(
                            error.kind(),
                            format!("Saved {saved} of {} files. {error}", sources.len()),
                        )
                    })?;
                }
                Ok(())
            })
        })
    }
}

pub(super) fn bookmark_data(url: &NSURL) -> io::Result<Vec<u8>> {
    // SAFETY: The caller holds the security scope for this file URL.
    unsafe {
        url.bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
            NSURLBookmarkCreationOptions::NSURLBookmarkCreationMinimalBookmark,
            None,
            None,
        )
    }
    .map(|data| data.bytes().to_vec())
    .map_err(|error| io::Error::other(error.localizedDescription().to_string()))
}

pub(super) fn resolve_bookmark(data: &[u8], stale_message: &str) -> io::Result<Retained<NSURL>> {
    let data = NSData::with_bytes(data);
    let mut stale = Bool::NO;
    let options = NSURLBookmarkResolutionOptions::NSURLBookmarkResolutionWithoutUI
        | NSURLBookmarkResolutionOptions::NSURLBookmarkResolutionWithoutImplicitStartAccessing;
    // SAFETY: The immutable data and out parameter stay valid for this call.
    let url = unsafe {
        NSURL::URLByResolvingBookmarkData_options_relativeToURL_bookmarkDataIsStale_error(
            &data, options, None, &mut stale,
        )
    }
    .map_err(|error| io::Error::other(error.localizedDescription().to_string()))?;
    if stale.as_bool() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, stale_message));
    }
    Ok(url)
}

pub(super) fn local_path(url: &NSURL) -> io::Result<PathBuf> {
    // SAFETY: The retained or coordinator-borrowed URL is valid for this synchronous query.
    unsafe { url.path() }
        .map(|path| PathBuf::from(path.to_string()))
        .ok_or_else(|| io::Error::other("Files supplied no local path"))
}

fn publish_copy(directory: &Path, source: &Path, mut copy: NamedTempFile) -> io::Result<()> {
    let name = source
        .file_name()
        .ok_or_else(|| io::Error::other("The source has no filename"))?;
    let mut target = directory.join(name);
    let mut suffix = 2;
    loop {
        match copy.persist_noclobber(&target) {
            Ok(_) => return Ok(()),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                copy = error.file;
                let mut name = source.file_stem().unwrap_or(name).to_os_string();
                name.push(format!(" ({suffix})"));
                if let Some(extension) = source.extension() {
                    name.push(".");
                    name.push(extension);
                }
                target.set_file_name(name);
                suffix += 1;
            }
            Err(error) => return Err(error.error),
        }
    }
}

pub(crate) fn with_file_url_access<T>(
    url: &NSURL,
    read: impl FnOnce(&NSURL) -> Option<T>,
) -> Option<T> {
    with_coordinated_file_url(url, |url| {
        read(url).ok_or_else(|| io::Error::other("Could not read the dropped file"))
    })
    .ok()
}

pub(crate) fn with_coordinated_file_url<T>(
    url: &NSURL,
    read: impl FnOnce(&NSURL) -> io::Result<T>,
) -> io::Result<T> {
    // SAFETY: The file provider keeps the immutable URL valid for this call.
    if !unsafe { url.isFileURL() } {
        return Err(io::Error::other("Expected a file URL."));
    }
    // A provider may already supply a readable URL in the app's own sandbox.
    let _scope = SecurityScope::start(url);
    coordinated_access(url, Coordination::Read, read)
}

pub(super) enum Coordination {
    Read,
    Write,
    Replace,
}

pub(super) fn coordinated_access<T>(
    url: &NSURL,
    coordination: Coordination,
    access: impl FnOnce(&NSURL) -> io::Result<T>,
) -> io::Result<T> {
    let access = Cell::new(Some(access));
    let result = RefCell::new(None);
    let accessor = RcBlock::new(|url: NonNull<NSURL>| {
        if let Some(access) = access.take() {
            // SAFETY: The coordinator borrows the file URL for this callback.
            let url = unsafe { url.as_ref() };
            result.replace(Some(catch_unwind(AssertUnwindSafe(|| access(url)))));
        }
    });
    let mut error = None;
    // SAFETY: The coordinator calls the accessor synchronously. The closure
    // and security scope stay alive until the call returns.
    unsafe {
        let coordinator = NSFileCoordinator::new();
        match coordination {
            Coordination::Read => coordinator.coordinateReadingItemAtURL_options_error_byAccessor(
                url,
                NSFileCoordinatorReadingOptions::empty(),
                Some(&mut error),
                &accessor,
            ),
            Coordination::Write => coordinator.coordinateWritingItemAtURL_options_error_byAccessor(
                url,
                NSFileCoordinatorWritingOptions::empty(),
                Some(&mut error),
                &accessor,
            ),
            Coordination::Replace => coordinator
                .coordinateWritingItemAtURL_options_error_byAccessor(
                    url,
                    NSFileCoordinatorWritingOptions::NSFileCoordinatorWritingForReplacing,
                    Some(&mut error),
                    &accessor,
                ),
        }
    }
    drop(accessor);
    match result.into_inner() {
        Some(Ok(value)) => value,
        Some(Err(panic)) => resume_unwind(panic),
        None => Err(io::Error::other(error.map_or_else(
            || "Files did not provide access to the selected item".to_owned(),
            |error| error.localizedDescription().to_string(),
        ))),
    }
}

pub(super) struct SecurityScope<'a>(&'a NSURL);

impl<'a> SecurityScope<'a> {
    pub(super) fn start(url: &'a NSURL) -> Option<Self> {
        // SAFETY: The guard balances each successful acquisition on the same URL.
        unsafe { url.startAccessingSecurityScopedResource() }.then(|| Self(url))
    }
}

impl Drop for SecurityScope<'_> {
    fn drop(&mut self) {
        // SAFETY: This guard exists only after starting access on the same URL.
        unsafe { self.0.stopAccessingSecurityScopedResource() };
    }
}
