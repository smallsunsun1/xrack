use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
};

pub(crate) const MAX_SAVE_BYTES: usize = 1024 * 1024;

fn too_large() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "checkpoint save is larger than 1 MiB",
    )
}

pub(crate) fn read(path: &Path) -> io::Result<Vec<String>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut data = Vec::new();
    file.take(MAX_SAVE_BYTES as u64 + 1)
        .read_to_end(&mut data)?;
    if data.len() > MAX_SAVE_BYTES {
        return Err(too_large());
    }
    serde_json::from_slice(&data).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub(crate) fn write(path: &Path, state: &[String]) -> io::Result<()> {
    let data = serde_json::to_vec(state).map_err(io::Error::other)?;
    if data.len() > MAX_SAVE_BYTES {
        return Err(too_large());
    }
    let directory = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(directory)?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    temporary.write_all(&data)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path)?;
    Ok(())
}
