//! Read-only byte ranges supplied by the platform. Keep the complete
//! archive outside the program and copy only the record being decoded.
use super::format::bad;
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    sync::{Arc, Mutex},
};

type ReadRange = dyn Fn(u64, usize) -> io::Result<Vec<u8>> + Send + Sync;

/// One immutable resource archive. All offsets are relative to this
/// archive, even where the underlying file is a larger application package.
#[derive(Clone)]
pub struct Source {
    len: u64,
    read: Arc<ReadRange>,
}

impl Source {
    /// The callback must return the exact range from the same installation
    /// for the lifetime of the source. It need not retain earlier ranges.
    pub fn new(
        len: u64,
        read: impl Fn(u64, usize) -> io::Result<Vec<u8>> + Send + Sync + 'static,
    ) -> Self {
        Self {
            len,
            read: Arc::new(read),
        }
    }

    pub fn file(file: File) -> io::Result<Self> {
        let len = file.metadata()?.len();
        let file = Mutex::new(file);
        Ok(Self::new(len, move |offset, n| {
            let mut handle = file.lock().map_err(|_| bad("native asset file locked"))?;
            read_range(&mut *handle, offset, n)
        }))
    }

    /// Reopen a platform reader for each request. Handles such as Android
    /// AAsset must not move to another thread. The opener must be thread safe.
    pub fn reopen<R: Read + Seek>(
        len: u64,
        open: impl Fn() -> io::Result<R> + Send + Sync + 'static,
    ) -> Self {
        Self::new(len, move |offset, n| read_range(&mut open()?, offset, n))
    }

    pub(super) fn length(&self) -> u64 {
        self.len
    }

    pub(super) fn read(&self, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        if offset > self.len || len > self.len - offset {
            return Err(bad("invalid native resource range"));
        }
        let n =
            usize::try_from(len).map_err(|_| bad("resource too large for this address space"))?;
        let data = (self.read)(offset, n)?;
        if data.len() != n {
            return Err(bad("short native asset read"));
        }
        Ok(data)
    }
}

fn read_range(file: &mut (impl Read + Seek), offset: u64, n: usize) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    data.try_reserve_exact(n)
        .map_err(|_| bad("not enough memory for resource"))?;
    file.seek(SeekFrom::Start(offset))?;
    file.take(n as u64).read_to_end(&mut data)?;
    Ok(data)
}
