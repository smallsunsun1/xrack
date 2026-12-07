use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

pub const MAX_SAVE_BYTES: usize = 1024 * 1024;

fn too_large() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "checkpoint save is larger than 1 MiB",
    )
}

fn read_bytes(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut data = Vec::new();
    file.take(MAX_SAVE_BYTES as u64 + 1)
        .read_to_end(&mut data)?;
    if data.len() > MAX_SAVE_BYTES {
        return Err(too_large());
    }
    Ok(Some(data))
}

fn write_bytes(path: &Path, data: &[u8]) -> io::Result<()> {
    if data.len() > MAX_SAVE_BYTES {
        return Err(too_large());
    }
    let directory = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(directory)?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    temporary.write_all(data)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path)?;
    Ok(())
}

pub fn read(path: &Path) -> io::Result<Vec<String>> {
    let Some(data) = read_bytes(path)? else {
        return Ok(Vec::new());
    };
    serde_json::from_slice(&data).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub fn write(path: &Path, state: &[String]) -> io::Result<()> {
    write_bytes(path, &serde_json::to_vec(state).map_err(io::Error::other)?)
}

pub fn read_text(path: &Path) -> io::Result<String> {
    String::from_utf8(read_bytes(path)?.unwrap_or_default())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub fn write_text(path: &Path, text: &str) -> io::Result<()> {
    write_bytes(path, text.as_bytes())
}

pub fn command_line_path(program: &str, option: &str) -> Result<Option<PathBuf>, String> {
    let mut arguments = std::env::args_os().skip(1);
    let Some(flag) = arguments.next() else {
        return Ok(None);
    };
    if flag == option
        && let Some(path) = arguments.next().filter(|path| !path.is_empty())
        && arguments.next().is_none()
    {
        let path = PathBuf::from(path);
        return Ok(Some(match std::env::var_os("BUILD_WORKING_DIRECTORY") {
            Some(directory) if path.is_relative() => PathBuf::from(directory).join(path),
            _ => path,
        }));
    }
    Err(format!("usage: {program} [{option} PATH]"))
}
