//! Versioned project asset. Workspace layouts are only a fallback for older
//! projects and standalone maps. No shader source is read from this file.
use super::MaterialGraph;
use crate::{Editor, invalid};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::Path,
};
use xrack_ecs::{Fields, Reflect};

pub(crate) const FILE: &str = "materials.json";
const LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Library {
    pub(super) material_functions: BTreeMap<String, Fields>,
    pub(super) function_versions: BTreeMap<String, Vec<Fields>>,
    #[serde(skip)]
    original: Option<Vec<u8>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    library: Library,
}

fn read(path: &Path, limit: u64) -> io::Result<Option<Vec<u8>>> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() && meta.len() <= limit => fs::read(path).map(Some),
        Ok(_) => Err(invalid(
            "Material library must be a regular file within the size limit",
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

impl Library {
    pub(crate) fn load(root: &Path) -> io::Result<Self> {
        if let Some(bytes) = read(&root.join(FILE), LIMIT)? {
            let file: File = serde_json::from_slice(&bytes)?;
            if file.version != 1 {
                return Err(invalid("Unsupported material library version"));
            }
            let mut result = file.library;
            result.validate()?;
            result.original = Some(bytes);
            return Ok(result);
        }
        // Legacy layouts contain unrelated private data. Never copy it to
        // the shared project catalog. Malformed layouts are handled by Studio.
        let path = root.join(".xrack-recovery.layout");
        if let Ok(Some(data)) = read(&path, 256 * 1024)
            && let Ok(legacy) = serde_json::from_slice::<crate::preferences::Preferences>(&data)
        {
            let library = Self {
                material_functions: legacy.material_functions,
                function_versions: legacy.function_versions,
                original: None,
            };
            if library.validate().is_ok() {
                return Ok(library);
            }
        }
        Ok(Self::default())
    }
    fn validate(&self) -> io::Result<()> {
        if self
            .function_versions
            .keys()
            .any(|k| !self.material_functions.contains_key(k))
        {
            return Err(invalid("A historical version has no function definition"));
        }
        for (name, body) in &self.material_functions {
            if name.trim() != name
                || name.is_empty()
                || name.chars().count() > 36
                || name.chars().any(char::is_control)
            {
                return Err(invalid("Invalid material function name"));
            }
            for fields in
                std::iter::once(body).chain(self.function_versions.get(name).into_iter().flatten())
            {
                let graph = MaterialGraph::from_fields(fields).map_err(io::Error::other)?;
                let reachable = graph.function(graph.graph.entry).map_err(invalid)?;
                if reachable != graph {
                    return Err(invalid("Material function contains unreachable nodes"));
                }
            }
        }
        Ok(())
    }
    fn bytes(&self) -> io::Result<Vec<u8>> {
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(&File {
            version: 1,
            library: self.clone(),
        })?;
        if bytes.len() as u64 > LIMIT {
            return Err(invalid("Material library exceeds 8 MiB"));
        }
        Ok(bytes)
    }
    pub(crate) fn export(&self, root: &Path) -> io::Result<()> {
        if !self.material_functions.is_empty() {
            fs::File::create_new(root.join(FILE))?.write_all(&self.bytes()?)?;
        }
        Ok(())
    }
    pub(crate) fn migrate(&mut self, root: &Path) -> io::Result<()> {
        if self.original.is_none() && !self.material_functions.is_empty() {
            self.save(root)?;
        }
        Ok(())
    }
    fn save(&mut self, root: &Path) -> io::Result<()> {
        let path = root.join(FILE);
        let bytes = self.bytes()?;
        if read(&path, LIMIT)? != self.original {
            return Err(invalid(
                "Material library changed in another window. Reopen the project",
            ));
        }
        if self.original.as_deref() == Some(bytes.as_slice()) {
            return Ok(());
        }
        let mut tmp = tempfile::NamedTempFile::new_in(root)?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        if self.original.is_some() {
            if read(&path, LIMIT)? != self.original {
                return Err(invalid("Library changed while saving"));
            }
            tmp.persist(&path).map_err(|e| e.error)?;
        } else {
            tmp.persist_noclobber(&path).map_err(|e| e.error)?;
        }
        self.original = Some(bytes);
        Ok(())
    }
}

impl Editor {
    pub(super) fn store_library(&mut self, mut next: Library) -> io::Result<()> {
        if let Some(root) = &self.levels.directory {
            next.save(root)?;
        } else {
            let mut prefs = self.prefs.clone();
            prefs.function_versions = next.function_versions.clone();
            prefs.material_functions = next.material_functions.clone();
            self.persist(prefs)?;
        }
        self.levels.materials = next;
        Ok(())
    }
    pub(crate) fn restore_local_functions(&mut self) {
        if self.levels.directory.is_none() {
            self.levels.materials.material_functions = self.prefs.material_functions.clone();
            self.levels.materials.function_versions = self.prefs.function_versions.clone();
        }
    }
}

impl Editor {
    pub(super) fn exchange_function(
        &mut self,
        ui: &mut crate::Studio,
        export: bool,
    ) -> io::Result<&'static str> {
        let path = std::path::PathBuf::from(ui.get_function_path());
        if path.extension().and_then(|x| x.to_str()) != Some("json") {
            return Err(invalid("Select JSON Material function file"));
        }
        if export {
            let name = ui.get_function_name();
            let lib = &self.levels.materials;
            let current = lib
                .material_functions
                .get(&name)
                .ok_or_else(|| invalid("Select a function first"))?;
            let mut out = Library::default();
            out.material_functions.insert(name.clone(), current.clone());
            if let Some(history) = lib.function_versions.get(&name) {
                out.function_versions.insert(name, history.clone());
            }
            let bytes = out.bytes()?;
            let dir = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
            tmp.write_all(&bytes)?;
            tmp.as_file().sync_all()?;
            tmp.persist_noclobber(&path).map_err(|e| e.error)?;
            return Ok("Function and versions exported, Import linked textures separately");
        }
        let file: File = serde_json::from_slice(
            &read(&path, LIMIT)?.ok_or_else(|| invalid("Function file not found"))?,
        )?;
        if file.version != 1 || file.library.material_functions.is_empty() {
            return Err(invalid("Empty or incompatible function library"));
        }
        file.library.validate()?;
        let mut next = self.levels.materials.clone();
        let mut first = None;
        for (name, body) in &file.library.material_functions {
            if next.material_functions.contains_key(name) {
                return Err(invalid(&format!(
                    "Function exists {name}. No functions imported"
                )));
            }
            for fields in std::iter::once(body).chain(
                file.library
                    .function_versions
                    .get(name)
                    .into_iter()
                    .flatten(),
            ) {
                let g = MaterialGraph::from_fields(fields).map_err(io::Error::other)?;
                let program = g.surface_program().map_err(invalid)?;
                xrack_resources::prepare_material_shader(&program.source)
                    .map_err(|err| io::Error::other(err.to_string()))?;
                if let Some(missing) = program
                    .textures
                    .iter()
                    .find(|k| !self.images.contains_key(k.as_str()))
                {
                    return Err(invalid(&format!(
                        "Import function textures first {missing}"
                    )));
                }
            }
            first.get_or_insert_with(|| name.clone());
        }
        next.material_functions
            .extend(file.library.material_functions);
        next.function_versions
            .extend(file.library.function_versions);
        self.store_library(next)?;
        ui.set_function_name(first.unwrap_or_default());
        ui.set_function_a(0);
        ui.set_function_b(0);
        ui.set_function_revision(0);
        Ok("Functions and history imported")
    }
}
