//! Resource inventories belong to the host executable. A project being
//! edited cannot name extra files for the host to export.
use super::{archive::verify_member, bad};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inventory {
    version: u32,
    files: Vec<String>,
}

fn manifest(player: &Path) -> io::Result<PathBuf> {
    let name = player
        .file_name()
        .ok_or_else(|| bad("missing player name"))?;
    let stem = if player
        .extension()
        .is_some_and(|v| v.eq_ignore_ascii_case("exe"))
    {
        player
            .file_stem()
            .ok_or_else(|| bad("missing player name"))?
    } else {
        name
    };
    Ok(player.with_file_name(stem).with_added_extension("xrassets"))
}

fn regular(path: &Path) -> io::Result<bool> {
    let info = match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        result => result?,
    };
    if !info.is_file() {
        return Err(bad(format!("invalid native asset {}", path.display())));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if info.file_attributes() & 0x400 != 0 {
            return Err(bad("linked native resource"));
        }
    }
    Ok(true)
}

/// Copy a declared player's assets into an unpublished, empty staging
/// directory. A missing inventory leaves legacy self-contained players alone.
/// The caller owns the staging directory and publishes it after validation.
pub fn stage_player_assets(source: &Path, destination: &Path) -> io::Result<usize> {
    let marker = manifest(source)?;
    if !regular(&marker)? {
        return Ok(0);
    }
    let mut data = Vec::new();
    const MAX_BYTES: usize = 16 << 20;
    fs::File::open(&marker)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut data)?;
    if data.len() > MAX_BYTES {
        return Err(bad("native asset inventory exceeds 16 MiB"));
    }
    let inventory: Inventory = serde_json::from_slice(&data)?;
    if inventory.version != 1 || inventory.files.is_empty() {
        return Err(bad("invalid native asset inventory"));
    }
    let mut unique = BTreeSet::new();
    let mut files = BTreeSet::new();
    for name in &inventory.files {
        if !super::archive::portable(name) || !unique.insert(name.to_lowercase()) {
            return Err(bad("invalid or duplicate native asset name"));
        }
        files.insert(name.as_str());
    }
    let parent = source
        .parent()
        .ok_or_else(|| bad("missing player directory"))?;
    let input = if regular(&parent.join(&inventory.files[0]))? {
        parent.to_owned()
    } else {
        let folder = parent.join("content");
        if !folder.symlink_metadata()?.is_dir()
            || folder.canonicalize()?.parent() != Some(parent.canonicalize()?.as_path())
        {
            return Err(bad("expected local player content"));
        }
        folder
    };
    let out = destination.with_file_name("content");
    fs::create_dir(&out)?;
    for &name in &files {
        let path = input.join(name);
        if !regular(&path)? {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("missing native asset {name}"),
            ));
        }
        let target = out.join(name);
        let mut incoming = fs::File::open(&path)?;
        let mut dest = fs::File::create_new(&target)?;
        if io::copy(&mut incoming, &mut dest)? != incoming.metadata()?.len() {
            return Err(bad("incomplete native asset copy"));
        }
        drop(dest);
        verify_member(&target, &files)?;
    }
    use io::Write;
    fs::File::create_new(manifest(destination)?)?.write_all(&data)?;
    Ok(files.len())
}
