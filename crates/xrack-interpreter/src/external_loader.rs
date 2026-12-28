use crate::Program;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use xrack_mlir::OperationKind;
use xrack_resources::{EmbeddedTranslations, ResolvedAssets, ResourceImages};
use xrack_runtime::{ExternalFactory, ExternalSource, LoadedExternal};
use xrack_syntax::builtins::ItemKind;

/// Enable file and HTTP(S) sources for Loaders in the current process.
pub fn install_external_loader() {
    xrack_runtime::register_external_loader(prepare);
}

fn check_current(cancelled: &AtomicBool) -> Result<(), String> {
    if cancelled.load(Ordering::Relaxed) {
        return Err("external Loader request was cancelled".into());
    }
    Ok(())
}

// Local paths have already been decoded. A question mark in a Windows
// verbatim prefix (or a Unix filename) is part of the path. Only remote
// locations have a URL query to strip before choosing the loader.
fn resource_path(source: &ExternalSource) -> &Path {
    source.path.as_deref().unwrap_or_else(|| {
        let location = source.location.as_str();
        Path::new(location.split_once('?').map_or(location, |(path, _)| path))
    })
}

fn prepare(source: ExternalSource, cancelled: &AtomicBool) -> Result<ExternalFactory, String> {
    // Reading a source can run in parallel with compilation. Limit the
    // expensive preparation stage to one request to bound native memory.
    static COMPILER: Mutex<()> = Mutex::new(());
    let _compiler = COMPILER
        .lock()
        .map_err(|_| "external Loader preparation failed")?;
    check_current(cancelled)?;
    let filename = source
        .path
        .as_deref()
        .unwrap_or_else(|| Path::new(&source.location));
    let resource = resource_path(&source);
    let packaged = resource
        .file_name()
        .is_some_and(|name| name == "xrack-module.json");
    let package_ir;
    let mut package_inputs = None;
    let filename = if packaged {
        let path = source
            .path
            .as_deref()
            .ok_or("module packages require a local manifest")?;
        let manifest = xrack_ir::modules::read_package_manifest(path)?;
        let root = path.parent().ok_or("module package has no directory")?;
        package_ir = xrack_syntax::module_manifest::ModuleManifest::resolve(root, &manifest.mlir)?;
        package_inputs = Some(
            manifest
                .inputs
                .iter()
                .map(|input| xrack_syntax::module_manifest::ModuleManifest::resolve(root, input))
                .collect::<Result<Vec<_>, _>>()?,
        );
        package_ir.as_path()
    } else {
        filename
    };
    let module = if packaged {
        let text = std::fs::read_to_string(filename).map_err(|error| error.to_string())?;
        xrack_mlir::Module::parse(&text)?
    } else if resource.extension().is_some_and(|ext| ext == "mlir") {
        xrack_mlir::Module::parse(&source.text)?
    } else if resource.extension().is_some_and(|ext| ext == "xr") {
        let document = xrack_parser::parse(&source.text).map_err(|diagnostics| {
            diagnostics
                .into_iter()
                .map(|diagnostic| diagnostic.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        })?;
        let document = if let Some(path) = source.path.as_deref() {
            xrack_ir::modules::resolve_document(
                document,
                path,
                None,
                &BTreeMap::new(),
                &mut BTreeMap::new(),
                None,
            )
            .map_err(|error| match error {
                xrack_ir::modules::ModuleError::Diagnostics { diagnostics, .. } => diagnostics
                    .into_iter()
                    .map(|diagnostic| diagnostic.to_string())
                    .collect::<Vec<_>>()
                    .join("\n"),
                xrack_ir::modules::ModuleError::Io { path, source } => {
                    format!("{}: {source}", path.display())
                }
            })?
        } else {
            if !document.imports.is_empty() {
                return Err("HTTP(S) Loader sources must be standalone".into());
            }
            document
        };
        xrack_mlir::lower_module(&document, &filename.to_string_lossy()).map_err(|diagnostics| {
            diagnostics
                .into_iter()
                .map(|diagnostic| diagnostic.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        })?
    } else {
        return Err("external Loader source must be .xr, .mlir or xrack-module.json".into());
    };

    check_current(cancelled)?;
    let selected = match source.component {
        Some(name) => name,
        None => {
            let mut entries = module.operations().filter_map(|op| {
                (op.kind() == OperationKind::Component
                    && op.attribute("exported") == Some("true")
                    && op.attribute("global") != Some("true"))
                .then(|| op.attribute("sym_name"))
                .flatten()
            });
            let name = entries
                .next()
                .ok_or("external Loader source has no exported component")?;
            if entries.next().is_some() {
                return Err(
                    "external Loader source has multiple exports; specify #ComponentName".into(),
                );
            }
            name.to_owned()
        }
    };
    let root = module
        .operations()
        .find(|op| {
            op.kind() == OperationKind::Component
                && op.attribute("sym_name") == Some(selected.as_str())
                && op.attribute("exported") == Some("true")
                && op.attribute("global") != Some("true")
        })
        .and_then(|component| {
            component
                .children()
                .find(|op| op.kind() == OperationKind::Element)
        })
        .ok_or_else(|| format!("external Loader source does not export {selected}"))?;
    if matches!(
        root.item_kind(),
        Some(ItemKind::Window | ItemKind::ApplicationWindow | ItemKind::SecondaryWindow)
    ) {
        return Err("external Loader requires an embeddable component".into());
    }
    let (module, filename, translations, assets) = if source.path.is_some() {
        let declared = package_inputs.as_deref();
        let (module, translations) =
            xrack_resources::prepare_module(module, filename, declared, &BTreeMap::new())
                .map_err(|error| error.to_string())?;
        check_current(cancelled)?;
        let assets = Program::resolve_file_resources(
            &module,
            filename,
            translations.catalog.as_ref(),
            declared,
        )
        .map_err(|error| error.to_string())?;
        (module, filename.to_path_buf(), translations.catalog, assets)
    } else {
        let module = module.optimize()?;
        check_current(cancelled)?;
        let mut assets = ResolvedAssets::default();
        xrack_resources::validate_module_resources(
            &module,
            ResourceImages::Embedded(&assets.images),
            std::iter::empty(),
            None::<std::iter::Empty<(&str, &str, bool)>>,
            true,
        )?;
        assets.paths = xrack_resources::collect_vector_paths(&module)?;
        (module, PathBuf::new(), None::<EmbeddedTranslations>, assets)
    };
    xrack_resources::require_scene_assets(&module, &assets.scene)?;
    check_current(cancelled)?;
    let module = module.prepare_transfer()?;
    Ok(Box::new(move || {
        let module = module.open()?;
        let (program, _) =
            Program::load_resolved_resources(&module, &filename, translations, assets, None, None)
                .map_err(|error| error.to_string())?;
        let instance = program
            .create(&selected)
            .map_err(|error| error.to_string())?;
        let weak = instance.as_weak();
        Ok(LoadedExternal::new(instance, weak))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    #[test]
    fn loader_keeps_local_paths_and_ignores_only_remote_query_strings() {
        let mut source = ExternalSource {
            location: "https://example.invalid/scene.mlir?name=file.xr".into(),
            path: None,
            component: None,
            text: String::new(),
        };
        assert_eq!(resource_path(&source).extension().unwrap(), "mlir");
        let path = PathBuf::from(r"\\?\C:\场景 1\scene.xr");
        source.location = path.to_string_lossy().into_owned();
        source.path = Some(path.clone());
        assert_eq!(resource_path(&source), path);
        assert_eq!(resource_path(&source).extension().unwrap(), "xr");
    }

    #[test]
    fn external_handoff_keeps_resolved_imports_and_file_assets() {
        struct TestDirectory(PathBuf);
        impl Drop for TestDirectory {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "xrack-external-resources-{}-{id}",
            std::process::id()
        ));
        std::fs::create_dir(&path).unwrap();
        let directory = TestDirectory(path);
        let panel = directory.0.join("panel.xr");
        let tile = directory.0.join("tile.svg");
        std::fs::write(
            &panel,
            r#"export component Panel inherits Rectangle { Image { source <- @image-url("tile.svg"); } }"#,
        )
        .unwrap();
        std::fs::write(
            &tile,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="5" height="7"><rect width="5" height="7" fill="#7755ee"/></svg>"##,
        )
        .unwrap();
        let entry = directory.0.join("entry.xr");
        let text = r#"
            import { Panel } from "panel.xr";
            export component Body inherits Rectangle { Panel {} }
        "#;
        std::fs::write(&entry, text).unwrap();
        let entry = entry.canonicalize().unwrap();
        let source = ExternalSource {
            location: entry.to_string_lossy().into_owned(),
            path: Some(entry),
            component: None,
            text: text.into(),
        };
        let handoff = std::thread::spawn(move || prepare(source, &AtomicBool::new(false)))
            .join()
            .unwrap()
            .unwrap();

        std::fs::remove_file(panel).unwrap();
        std::fs::remove_file(tile).unwrap();
        // Instance creation validates the complete definition, including the
        // imported component's resolved image. The input files are gone.
        drop(handoff().unwrap());
    }
}
