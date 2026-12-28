//! Stable mesh requests for Bazel, and last-generation reuse for live UI.
use crate::assets::{declared_paths, read_asset};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, hash_map::DefaultHasher},
    hash::Hasher,
    path::{Path, PathBuf},
};
use xrack_runtime::scene3d::{MeshAsset, MeshImportOptions, mesh_resource_key};
use xrack_scene_import::{MeshSource, generate_mesh_lod};

/// No spans, absolute sandbox paths or UI expressions enter the action key.
/// The entry file establishes the base directory and is not read by the importer.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshPlan {
    pub(crate) entry: PathBuf,
    pub(crate) requests: BTreeMap<String, MeshRequest>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) textures: BTreeMap<String, String>,
    #[serde(skip)]
    pub(crate) separate_meshes: bool,
    #[serde(skip)]
    pub(crate) separate_files: BTreeSet<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MeshRequest {
    pub url: String,
    pub automatic_lod: bool,
    pub lightmap_uv: bool,
}
impl MeshPlan {
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.requests.keys().chain(self.textures.keys())
    }
    pub fn import(
        &self,
        declared_assets: &[PathBuf],
    ) -> Result<BTreeMap<String, MeshAsset>, String> {
        let declared = declared_paths(Some(declared_assets))?;
        let base = self.entry.parent().unwrap_or(Path::new("."));
        let mut imports = ImportSession::new(None);
        let mut output = BTreeMap::new();
        let mut inputs = BTreeSet::new();
        for (key, request) in &self.requests {
            let options = MeshImportOptions {
                automatic_lod: request.automatic_lod,
                lightmap_uv: request.lightmap_uv,
            };
            if mesh_resource_key(&request.url, options) != *key {
                return Err(format!("invalid mesh key {key:?} for {:?}", request.url));
            }
            let mesh = MeshSource::resolve(base, &request.url, declared.as_ref())
                .and_then(|resolved| {
                    imports.import(resolved, options, declared.as_ref(), &mut inputs)
                })
                .map_err(|err| {
                    format!("{}: mesh {:?}: {err}", self.entry.display(), request.url)
                })?;
            output.insert(key.clone(), mesh);
        }
        Ok(output)
    }
}

type Source = (PathBuf, MeshSource);

#[derive(Clone)]
struct MeshEntry {
    asset: MeshAsset,
    chart: Option<MeshAsset>,
    lod: [Option<MeshAsset>; 2],
    inputs: BTreeSet<PathBuf>,
    stamps: BTreeMap<PathBuf, u64>,
}
impl MeshEntry {
    fn get(&mut self, kind: MeshSource, options: MeshImportOptions) -> Result<MeshAsset, String> {
        let base = if options.lightmap_uv {
            if self.chart.is_none() {
                self.chart = Some(
                    self.asset
                        .clone()
                        .map_material_variants(|mesh| kind.generate_lightmap_uv(mesh))?,
                );
            }
            self.chart.as_ref().ok_or("missing lightmap UVs")?
        } else {
            &self.asset
        };
        if !options.automatic_lod {
            return Ok(base.clone());
        }
        Ok(self.lod[usize::from(options.lightmap_uv)]
            .get_or_insert_with(|| {
                base.clone()
                    .map_material_variants(|mesh| Ok(generate_mesh_lod(mesh)))
                    .unwrap_or_else(|never: std::convert::Infallible| match never {})
            })
            .clone())
    }
}

/// Per-document cache. Only the last successful set of imports stays resident.
/// File content, including external buffers and textures, determines reuse.
#[derive(Default)]
pub struct ImportCache {
    meshes: BTreeMap<Source, MeshEntry>,
    hits: usize,
    image_sizes: BTreeMap<PathBuf, (u64, [u32; 2])>,
    image_hits: usize,
}
impl ImportCache {
    pub fn reused_images(&self) -> usize {
        self.image_hits
    }
    pub fn reused_meshes(&self) -> usize {
        self.hits
    }
}

// A process-local fingerprint, never serialized or used as an integrity check.
fn stamp(path: &Path) -> Result<u64, String> {
    Ok(fingerprint(&read_asset(path, "mesh dependency")?))
}

fn fingerprint(bytes: &[u8]) -> u64 {
    let mut hash = DefaultHasher::new();
    hash.write(bytes);
    hash.finish()
}

pub(crate) struct ImportSession<'a> {
    previous: Option<&'a mut ImportCache>,
    current: ImportCache,
    stamps: BTreeMap<PathBuf, u64>,
}
impl<'a> ImportSession<'a> {
    pub(crate) fn new(previous: Option<&'a mut ImportCache>) -> Self {
        Self {
            previous,
            current: ImportCache::default(),
            stamps: BTreeMap::new(),
        }
    }

    pub(crate) fn image_size(
        &mut self,
        path: &Path,
        bytes: &[u8],
        inspect: impl FnOnce() -> Result<[u32; 2], String>,
    ) -> Result<[u32; 2], String> {
        let Some(previous) = &self.previous else {
            return inspect();
        };
        let hash = fingerprint(bytes);
        let size = if let Some(&(old, size)) = previous.image_sizes.get(path)
            && old == hash
        {
            self.current.image_hits += 1;
            size
        } else {
            inspect()?
        };
        self.current
            .image_sizes
            .insert(path.to_owned(), (hash, size));
        Ok(size)
    }

    fn stamps(&mut self, inputs: &BTreeSet<PathBuf>) -> Result<BTreeMap<PathBuf, u64>, String> {
        let mut stamps = BTreeMap::new();
        for path in inputs {
            if !self.stamps.contains_key(path) {
                self.stamps.insert(path.clone(), stamp(path)?);
            }
            stamps.insert(path.clone(), self.stamps[path]);
        }
        Ok(stamps)
    }
    pub(crate) fn import(
        &mut self,
        source: Source,
        options: MeshImportOptions,
        declared: Option<&BTreeSet<PathBuf>>,
        inputs: &mut BTreeSet<PathBuf>,
    ) -> Result<MeshAsset, String> {
        let kind = source.1;
        if !self.current.meshes.contains_key(&source) {
            let previous = self
                .previous
                .as_ref()
                .and_then(|c| c.meshes.get(&source))
                .cloned();
            let entry = if let Some(old) = previous
                && self.stamps(&old.inputs).is_ok_and(|s| s == old.stamps)
            {
                self.current.hits += 1;
                old
            } else {
                let (asset, mut paths) = kind.load(&source.0, declared)?;
                paths.insert(source.0.clone());
                let stamps = if self.previous.is_some() {
                    self.stamps(&paths)?
                } else {
                    BTreeMap::new()
                };
                MeshEntry {
                    asset,
                    chart: None,
                    lod: [None, None],
                    inputs: paths,
                    stamps,
                }
            };
            inputs.extend(entry.inputs.iter().cloned());
            self.current.meshes.insert(source.clone(), entry);
        }
        self.current
            .meshes
            .get_mut(&source)
            .ok_or("mesh import failed")?
            .get(kind, options)
    }

    pub(crate) fn finish(self) {
        if let Some(cache) = self.previous {
            *cache = self.current;
        }
    }
}
