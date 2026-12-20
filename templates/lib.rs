//! Portable, embedded project starters shared by the CLI and native hosts.
//! No read of the checkout, compilation or child processes at creation time.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
};

#[derive(Deserialize)]
struct Bundle {
    templates: Vec<Template>,
    payload: Vec<Content>,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    Text(String),
    Binary(Vec<u8>),
}
#[derive(Deserialize, Serialize)]
pub struct Template {
    pub id: String,
    pub label: String,
    pub description: String,
    pub kind: String,
    pub entry: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(skip_serializing)]
    files: BTreeMap<String, usize>,
}
fn bundle() -> io::Result<&'static Bundle> {
    static BUNDLE: OnceLock<Result<Bundle, String>> = OnceLock::new();
    BUNDLE
        .get_or_init(|| {
            serde_json::from_slice(include_bytes!(env!("XRACK_TEMPLATE_BUNDLE")))
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(|s| io::Error::other(s.clone()))
}
pub fn catalog() -> io::Result<&'static [Template]> {
    Ok(&bundle()?.templates)
}
pub fn find(name: &str) -> io::Result<&'static Template> {
    catalog()?
        .iter()
        .find(|t| t.id == name || t.aliases.iter().any(|n| n == name))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Unknown project template '{name}'"),
            )
        })
}
/// Format the same catalog for both native launchers.
pub fn describe(json: bool) -> io::Result<String> {
    let entries = catalog()?;
    if json {
        return Ok(serde_json::to_string_pretty(entries)?);
    }
    Ok(entries
        .iter()
        .map(|t| {
            let aliases = if t.aliases.is_empty() {
                String::new()
            } else {
                format!(" ({})", t.aliases.join(", "))
            };
            format!("{:18} {:10} {}{}", t.id, t.kind, t.label, aliases)
        })
        .collect::<Vec<_>>()
        .join("\n"))
}

/// Resolve relative paths from the caller when launched through Bazel.
pub fn destination(path: PathBuf) -> PathBuf {
    match std::env::var_os("BUILD_WORKING_DIRECTORY") {
        Some(dir) => PathBuf::from(dir).join(path),
        None => path,
    }
}

/// Populate a newly reserved directory. Do not follow existing nested
/// directories or symlinks, even if another process creates them mid-copy.
pub fn populate(dir: &Path, id: &str) -> io::Result<()> {
    let template = find(id)?;
    let payload = &bundle()?.payload;
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    let result = (|| {
        for (file, &index) in &template.files {
            let mut target = dir.to_path_buf();
            let mut parts = file.split('/').peekable();
            while let Some(part) = parts.next() {
                target.push(part);
                if parts.peek().is_some() && !dirs.contains(&target) {
                    fs::create_dir(&target)?;
                    dirs.push(target.clone());
                }
            }
            let data = match payload
                .get(index)
                .ok_or_else(|| io::Error::other("Invalid template data"))?
            {
                Content::Text(text) => text.as_bytes(),
                Content::Binary(data) => data.as_slice(),
            };
            let mut output = fs::File::create_new(&target)?;
            files.push(target);
            output.write_all(data)?;
        }
        Ok(())
    })();
    if result.is_err() {
        for path in files {
            let _ = fs::remove_file(path);
        }
        for path in dirs.into_iter().rev() {
            let _ = fs::remove_dir(path);
        }
    }
    result
}

/// Reserve a new directory and publish its contents without overwriting
/// a prior project. Clean up only the directory created by this call.
pub fn create(destination: &Path, name: &str) -> io::Result<PathBuf> {
    let template = find(name)?;
    if destination.file_name().is_none() {
        return Err(io::Error::other("Expected a new project folder"));
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::create_dir(destination)?;
    if let Err(e) = populate(destination, &template.id) {
        let _ = fs::remove_dir(destination);
        return Err(e);
    }
    Ok(destination.join(&template.entry))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_failure_preserves_other_files() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        fs::create_dir(root.path().join("src"))?;
        let local = root.path().join("src/main.rs");
        fs::write(&local, b"local edits")?;
        assert!(populate(root.path(), "rust").is_err());
        assert_eq!(fs::read(local)?, b"local edits");
        assert!(!root.path().join("Cargo.toml").exists());
        Ok(())
    }

    #[test]
    fn relocates_every_entry_without_overwriting() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        for entry in catalog()? {
            let dir = root.path().join("My Games").join(&entry.id);
            let path = create(&dir, &entry.id)?;
            assert!(path.is_file());
            for name in &entry.aliases {
                assert_eq!(find(name)?.id, entry.id);
            }
            for file in entry.files.keys() {
                assert!(dir.join(file).is_file());
            }
            fs::write(&path, "local edits")?;
            assert_eq!(
                create(&dir, &entry.id).unwrap_err().kind(),
                io::ErrorKind::AlreadyExists
            );
            assert_eq!(fs::read(&path)?, b"local edits");
        }
        let missing = root.path().join("uncreated/dir");
        assert!(create(&missing, "../switchyard").is_err());
        assert!(!missing.exists());
        Ok(())
    }
}
