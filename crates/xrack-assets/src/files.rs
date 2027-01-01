//! Bounded local file reads shared by resource loaders.

pub const MAX_ASSET_BYTES: u64 = 16 * 1024 * 1024;
use std::{
    collections::BTreeSet,
    fs::File,
    io::Read,
    path::{Component, Path, PathBuf},
};

pub fn local_path(url: &str) -> Result<&Path, String> {
    let relative = Path::new(url);
    if url.is_empty() || relative.is_absolute() || url.contains(':') {
        return Err("expected a local path relative to the .xr file".into());
    }
    Ok(relative)
}

pub fn asset_path(
    base: &Path,
    relative: &Path,
    declared: Option<&BTreeSet<PathBuf>>,
    kind: &str,
) -> Result<PathBuf, String> {
    let requested = base.join(relative);
    let path = requested
        .canonicalize()
        .or_else(|error| {
            // A split Bazel action may have no directory for the original
            // .xr entry. Preserve real symlink semantics when the path exists.
            if declared.is_none() || error.kind() != std::io::ErrorKind::NotFound {
                return Err(error);
            }
            let mut normalized = PathBuf::new();
            for part in requested.components() {
                if part == Component::ParentDir
                    && matches!(
                        normalized.components().next_back(),
                        Some(Component::Normal(_))
                    )
                {
                    normalized.pop();
                } else {
                    normalized.push(part);
                }
            }
            // The resolved file must still match the declared input below.
            if normalized == requested {
                return Err(error);
            }
            normalized.canonicalize()
        })
        .map_err(|error| {
            if declared.is_some() {
                format!("{error}; list the {kind} in xr_ui_library(assets = [...])")
            } else {
                error.to_string()
            }
        })?;
    if declared.is_some_and(|inputs| !inputs.contains(&path)) {
        return Err("not declared in xr_ui_library(assets = [...])".into());
    }
    Ok(path)
}

pub fn read_asset(path: &Path, kind: &str) -> Result<Vec<u8>, String> {
    if !std::fs::metadata(path)
        .map_err(|error| error.to_string())?
        .is_file()
    {
        return Err(format!("{kind} must be a regular file"));
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|error| error.to_string())?
        .take(MAX_ASSET_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_ASSET_BYTES {
        return Err(format!("{kind} file exceeds 16 MiB"));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declared_input_survives_an_absent_mesh_plan_directory()
    -> Result<(), Box<dyn std::error::Error>> {
        // The cook sandbox contains the declared input but no .xr source.
        let input = std::env::current_exe()?.canonicalize()?;
        let base = input.parent().unwrap().join("absent-xrack-source/scene3d");
        assert!(!base.exists());
        let relative = Path::new("../../").join(input.file_name().unwrap());
        let declared = BTreeSet::from([input.clone()]);
        assert_eq!(
            asset_path(&base, &relative, Some(&declared), "mesh")?,
            input
        );
        let error = asset_path(&base, &relative, Some(&BTreeSet::new()), "mesh").unwrap_err();
        assert!(error.contains("not declared"), "{error}");
        #[cfg(unix)]
        assert!(asset_path(&base, &relative, None, "mesh").is_err());
        Ok(())
    }
}
