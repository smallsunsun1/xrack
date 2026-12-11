//! Read the file URLs delivered to the UIKit scene while their grants are valid.

use crate::open_documents::{self, OpenedDocuments};
use objc2::rc::{Retained, autoreleasepool};
use objc2_foundation::NSURL;
use std::{
    fs::File,
    io::{self, Read},
    path::PathBuf,
};

pub(crate) fn copy(urls: Vec<Retained<NSURL>>, limit: u64) -> Result<OpenedDocuments, String> {
    autoreleasepool(|_| {
        if urls.is_empty() || urls.len() > 32 {
            return Err("Open between one and 32 documents per request.".into());
        }
        let cache = super::directory::application_cache_dir()?;
        let directory = open_documents::staging(&cache)?;
        let mut paths = Vec::with_capacity(urls.len());
        let mut remaining = limit;
        for url in urls {
            let subdirectory = directory.path().join(paths.len().to_string());
            std::fs::create_dir(&subdirectory).map_err(|error| error.to_string())?;
            let (path, length) = super::directory::with_coordinated_file_url(&url, |source| {
                // SAFETY: The coordinator supplies its file URL for this accessor.
                let source = unsafe { source.path() }
                    .map(|path| PathBuf::from(path.to_string()))
                    .ok_or_else(|| io::Error::other("The received document has no local path."))?;
                if !source.symlink_metadata()?.is_file() {
                    return Err(io::Error::other(
                        "The received document is not a regular file.",
                    ));
                }
                let name = source
                    .file_name()
                    .ok_or_else(|| io::Error::other("The received document has no file name."))?;
                let path = subdirectory.join(name);
                let mut input = File::open(&source)?.take(remaining.saturating_add(1));
                let mut output = File::create_new(&path)?;
                let length = io::copy(&mut input, &mut output)?;
                if length > remaining {
                    return Err(io::Error::other(
                        "The received documents exceed the requested byte limit.",
                    ));
                }
                Ok((path, length))
            })
            .map_err(|error| error.to_string())?;
            remaining -= length;
            paths.push(path);
        }
        Ok(OpenedDocuments::new(directory, paths, None))
    })
}

/// Copy an array of caller-owned UIKit file URLs.
///
/// # Safety
/// Each pointer must designate a live immutable NSURL for this call.
#[doc(hidden)]
pub unsafe fn copy_native(
    urls: &[*const std::ffi::c_void],
    limit: u64,
) -> Result<OpenedDocuments, String> {
    if limit == 0 || urls.is_empty() || urls.len() > 32 {
        return Err("A document batch needs a positive byte limit and one to 32 file URLs.".into());
    }
    let urls = urls
        .iter()
        .map(|&url| {
            // SAFETY: The caller supplies a live Foundation URL. Retain it for the worker.
            unsafe { Retained::retain(url.cast::<NSURL>().cast_mut()) }
                .ok_or_else(|| "Expected a file URL.".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    copy(urls, limit)
}
