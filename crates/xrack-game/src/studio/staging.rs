//! Raw, tightly packed frame slots for backends without a compatible native
//! texture import. A slot is immutable from Rendered until its lease expires.
use super::{FrameSize, MAX_FRAME_BYTES, SLOTS, invalid};
#[cfg(not(unix))]
use std::io::{Read, Seek, SeekFrom, Write};
use std::{fs::File, io};

pub const CAPACITY: u64 = (MAX_FRAME_BYTES * SLOTS) as u64;
fn position(file: &File, slot: usize, raster: FrameSize) -> io::Result<usize> {
    let meta = file.metadata()?;
    let [w, h] = raster.dimensions();
    let size = w as usize * h as usize * 4;
    if !meta.is_file() || meta.len() != CAPACITY || slot >= SLOTS || size > MAX_FRAME_BYTES {
        return Err(invalid("Invalid frame store or slot"));
    }

    Ok(size)
}
pub fn publish(file: &File, slot: usize, raster: FrameSize, bytes: &[u8]) -> io::Result<()> {
    if position(file, slot, raster)? != bytes.len() {
        return Err(invalid("Invalid RGBA frame size"));
    }
    let offset = (slot * MAX_FRAME_BYTES) as u64;
    #[cfg(unix)]
    std::os::unix::fs::FileExt::write_all_at(file, bytes, offset)?;
    #[cfg(not(unix))]
    {
        let mut stream = file;
        stream.seek(SeekFrom::Start(offset))?;
        stream.write_all(bytes)?;
    }
    Ok(())
}
pub fn read(file: &File, slot: usize, raster: FrameSize) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; position(file, slot, raster)?];
    let offset = (slot * MAX_FRAME_BYTES) as u64;
    #[cfg(unix)]
    std::os::unix::fs::FileExt::read_exact_at(file, &mut bytes, offset)?;
    #[cfg(not(unix))]
    {
        let mut stream = file;
        stream.seek(SeekFrom::Start(offset))?;
        stream.read_exact(&mut bytes)?;
    }
    Ok(bytes)
}
