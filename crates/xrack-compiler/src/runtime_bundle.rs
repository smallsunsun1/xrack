use crate::{
    CompilerError, MobileBindings, check_output_resources, generate_mobile_bindings,
    host_interface, modules, prepare,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const RESOURCES: &str = "XRackResources.bundle";
const OWNED: &str = ".xrack-runtime-bundle";

/// Deploy an interpreter module and its local resources without the source tree.
pub fn pack_runtime_bundle(
    input: &Path,
    source_root: Option<&Path>,
    output: &Path,
    sources: Option<&[PathBuf]>,
    assets: Option<&[PathBuf]>,
) -> Result<(), CompilerError> {
    pack_runtime_bundle_with_bindings(input, source_root, output, sources, assets, None)
}

/// Optionally include typed host sources in the same staged bundle as the module.
pub fn pack_runtime_bundle_with_bindings(
    input: &Path,
    source_root: Option<&Path>,
    output: &Path,
    sources: Option<&[PathBuf]>,
    assets: Option<&[PathBuf]>,
    bindings: Option<&MobileBindings>,
) -> Result<(), CompilerError> {
    let input = at(input, fs::canonicalize(input))?;
    let input_dir = parent(&input);
    let root = source_root.unwrap_or(input_dir);
    let root = at(root, fs::canonicalize(root))?;
    let relative_entry = within(&root, &input).map_err(CompilerError::Resources)?;
    let absolute = at(output, std::path::absolute(output))?;
    let name = absolute.file_name().ok_or_else(|| {
        CompilerError::Resources("runtime bundle output must name a directory".into())
    })?;
    let absolute_output = xrack_ir::modules::normalize_source_path(parent(&absolute)).join(name);
    if absolute_output.starts_with(&root) || root.starts_with(&absolute_output) {
        return Err(CompilerError::Resources(
            "runtime bundle output must be separate from its source tree".into(),
        ));
    }

    let filename = input
        .to_str()
        .ok_or_else(|| CompilerError::Resources("entry path must be UTF-8".into()))?;
    let source = at(&input, fs::read_to_string(&input))?;
    let (doc, _) = modules::parse_document_with_inputs(&source, filename, sources)?;
    let (module, translations) = prepare(&doc, filename, assets, &BTreeMap::new())?;
    let schema = host_interface(&module).map_err(CompilerError::Resources)?;
    let generated = bindings
        .map(|language| {
            generate_mobile_bindings(&schema, language).map(|source| (language.filename(), source))
        })
        .transpose()
        .map_err(CompilerError::Resources)?;
    let inputs = check_output_resources(&module, filename, assets)?;
    let mut files = BTreeSet::new();
    if let Some(assets) = assets {
        for path in assets {
            let path = at(path, fs::canonicalize(path))?;
            files.insert(
                within(&root, &path)
                    .map_err(CompilerError::Resources)?
                    .to_owned(),
            );
        }
    } else {
        collect_files(&root, &root, &mut files)?;
    }
    for input in inputs.iter().chain(&translations.inputs) {
        files.insert(
            within(&root, input)
                .map_err(CompilerError::Resources)?
                .to_owned(),
        );
    }
    let mut origins = BTreeSet::new();
    let module = module
        .map_file_resource_paths(|path| {
            let path = input_dir.join(path);
            let resolved = path
                .canonicalize()
                .map_err(|error| format!("{}: {error}", path.display()))?;
            let relative = within(&root, &resolved)?;
            files.insert(relative.to_owned());
            resource_path(relative)
        })
        .and_then(|module| {
            module.map_runtime_asset_source_files(|op| {
                let file = Path::new(xrack_resources::visual::asset_declaration_file(
                    op, filename,
                ));
                let path = file.canonicalize().unwrap_or_else(|_| file.to_owned());
                // SDK components bring code. Their file-free runtime lookups use the app entry.
                let relative = path.strip_prefix(&root).unwrap_or(relative_entry);
                origins.insert(parent(relative).to_owned());
                resource_path(relative)
            })
        })
        .and_then(|module| {
            // The mobile builder stages each edit in a fresh temporary root.
            // Source locations must be stable without changing UI literals.
            module.map_source_filenames(|filename| {
                Path::new(filename)
                    .strip_prefix(&root)
                    .ok()
                    .and_then(Path::to_str)
                    .map_or_else(
                        || filename.to_owned(),
                        |path| path.replace(std::path::MAIN_SEPARATOR, "/"),
                    )
            })
        })
        .map_err(CompilerError::Resources)?;

    let staging = stage(&absolute_output)?;
    let fresh = staging.join("next");
    let result = (|| {
        let resource_dir = fresh.join(RESOURCES);
        at(&resource_dir, fs::create_dir_all(&resource_dir))?;
        for path in files {
            let destination = resource_dir.join(&path);
            at(
                parent(&destination),
                fs::create_dir_all(parent(&destination)),
            )?;
            at(&destination, fs::copy(root.join(path), &destination))?;
        }
        // AssetManager omits empty directories. Preserve declaration directories
        // even when their runtime paths begin with `../` and only lead to a sibling.
        for origin in origins {
            let folder = resource_dir.join(origin);
            at(&folder, fs::create_dir_all(&folder))?;
            if at(&folder, fs::read_dir(&folder))?.next().is_none() {
                let marker = folder.join("__xrack_directory__");
                at(&marker, fs::write(&marker, []))?;
            }
        }
        for (name, data) in [
            ("ui.mlir", module.to_mlir()),
            ("ui.json", serde_json::to_string_pretty(&schema)?),
            (OWNED, String::new()),
        ] {
            let file = fresh.join(name);
            at(&file, fs::write(&file, data))?;
        }
        if let Some((name, source)) = generated {
            let file = fresh.join(name);
            at(&file, fs::write(&file, source))?;
        }
        publish(&staging, &fresh, &absolute_output)
    })();
    // Retain the previous bundle if publishing failed and the destination could not be restored.
    if result.is_ok() || !staging.join("previous").exists() {
        let _ = fs::remove_dir_all(staging);
    }
    result
}

fn collect_files(
    root: &Path,
    directory: &Path,
    files: &mut BTreeSet<PathBuf>,
) -> Result<(), CompilerError> {
    for entry in at(directory, fs::read_dir(directory))? {
        let entry = at(directory, entry)?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        let kind = at(&path, entry.file_type())?;
        if kind.is_dir() {
            collect_files(root, &path, files)?;
        } else if kind.is_file() && path.extension().is_none_or(|ext| ext != "xr") {
            files.insert(
                within(root, &path)
                    .map_err(CompilerError::Resources)?
                    .to_owned(),
            );
        }
    }
    Ok(())
}

fn stage(output: &Path) -> Result<PathBuf, CompilerError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let directory = parent(output);
    at(directory, fs::create_dir_all(directory))?;
    loop {
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = directory.join(format!(".xrack-output-{}-{serial}", std::process::id()));
        match fs::create_dir(&path) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            result => return at(&path, result).map(|()| path),
        }
    }
}

fn publish(staging: &Path, fresh: &Path, output: &Path) -> Result<(), CompilerError> {
    let previous = staging.join("previous");
    match fs::symlink_metadata(output) {
        Ok(entry) => {
            let generated = entry.is_dir()
                && (output.join(OWNED).is_file()
                    || at(output, fs::read_dir(output))?.next().is_none());
            if !generated {
                return Err(CompilerError::Resources(format!(
                    "{} is not an XRack runtime bundle output",
                    output.display()
                )));
            }
            at(output, fs::rename(output, &previous))?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        result => {
            at(output, result)?;
        }
    }
    if let Err(error) = fs::rename(fresh, output) {
        if previous.exists() {
            at(&previous, fs::rename(&previous, output))?;
        }
        return at(output, Err(error));
    }
    Ok(())
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn within<'a>(root: &Path, path: &'a Path) -> Result<&'a Path, String> {
    path.strip_prefix(root).map_err(|_| {
        format!(
            "{} is outside the XRack bundle root {}",
            path.display(),
            root.display()
        )
    })
}

fn resource_path(relative: &Path) -> Result<String, String> {
    let path = relative
        .to_str()
        .ok_or_else(|| format!("resource path {} must be UTF-8", relative.display()))?;
    Ok(format!(
        "{RESOURCES}/{}",
        path.replace(std::path::MAIN_SEPARATOR, "/")
    ))
}

fn at<T>(path: &Path, result: io::Result<T>) -> Result<T, CompilerError> {
    result.map_err(|source| CompilerError::Io {
        path: path.into(),
        source,
    })
}
