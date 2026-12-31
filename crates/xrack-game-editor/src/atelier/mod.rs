//! Desktop-independent authoring commands. Interactive tools and build jobs
//! consume identical checked documents and emit the same runtime assets.
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};
use xrack_game::content::digest;

pub mod art;
pub mod batch;
pub mod catalog;
mod composition;
pub mod dependencies;
pub mod graph;
pub mod history;
#[cfg(not(feature = "bazel_headless"))]
pub mod library;
pub mod material;
pub mod presets;
#[cfg(not(feature = "bazel_headless"))]
pub mod production;
#[cfg(not(feature = "bazel_headless"))]
pub mod publish_stage;
pub mod tiled;
pub mod timeline;

pub type Result<T> = std::result::Result<T, String>;
pub fn read(file: &Path, max: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(file)
        .and_then(|f| f.take(max as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("{}: {e}", file.display()))?;
    if bytes.len() > max {
        return Err(format!("{} exceeds the import size limit", file.display()));
    }
    Ok(bytes)
}
fn folder(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}
/// Publish manifests last so a failed cook cannot invalidate a running player.
pub fn publish(file: &Path, bytes: &[u8]) -> Result<()> {
    let dir = folder(file);
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    tmp.write_all(bytes)
        .and_then(|_| tmp.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    tmp.persist(file)
        .map_err(|e| format!("Cannot publish {}: {e}", file.display()))?;
    Ok(())
}
pub fn blob(dir: &Path, kind: &str, bytes: &[u8]) -> Result<String> {
    let name = format!("{}.{kind}", digest(bytes));
    let file = dir.join(&name);
    if !file.exists() || !read(&file, bytes.len()).is_ok_and(|v| v == bytes) {
        publish(&file, bytes)?;
    }
    Ok(name)
}

#[cfg(test)]
mod tests;

// Coordinate stage saves and project maintenance, including headless jobs.
fn lock_directory(dir: &Path) -> Result<fs::File> {
    let root = std::env::temp_dir().join("xrack-stage-writers");
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let dir = dir.canonicalize().map_err(|e| e.to_string())?;
    let name = digest(dir.to_string_lossy().to_lowercase().as_bytes());
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(name))
        .map_err(|e| e.to_string())?;
    file.try_lock()
        .map_err(|_| format!("Another writer is updating {}", dir.display()))?;
    Ok(file)
}
