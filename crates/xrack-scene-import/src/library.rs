//! Shared mesh requests for host scenes and editor previews.
use crate::{MeshFile, MeshImportOptions, load_mesh_file};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};
use xrack_assets::{AssetPool, AssetUsage, Preload};
use xrack_runtime::SceneToken;

/// Callers advance the revision when any input in MeshFile::inputs changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeshRequest {
    pub path: PathBuf,
    pub options: MeshImportOptions,
    pub revision: u64,
}
impl MeshRequest {
    pub fn new(
        path: impl AsRef<Path>,
        options: MeshImportOptions,
        revision: u64,
    ) -> std::io::Result<Self> {
        Ok(Self {
            path: path.as_ref().canonicalize()?,
            options,
            revision,
        })
    }
}
pub struct MeshLibrary(AssetPool<MeshRequest, MeshFile>);
impl MeshLibrary {
    pub fn new(bytes: usize, workers: usize) -> Self {
        Self(AssetPool::new(bytes, workers))
    }
    pub fn usage(&self) -> AssetUsage {
        self.0.usage()
    }
    pub fn get(&mut self, key: &MeshRequest) -> Option<Rc<MeshFile>> {
        self.0.get(key)
    }
    /// The reservation covers decoded data and external textures, not just source bytes.
    pub fn request(
        &mut self,
        key: MeshRequest,
        reservation: usize,
        owner: SceneToken,
    ) -> Result<Preload<MeshFile>, String> {
        self.0.preload(key.clone(), reservation, owner, move |_| {
            load_mesh_file(key.path, key.options)
        })
    }
    pub fn poll(&mut self) -> Vec<(MeshRequest, String)> {
        self.0.poll()
    }
    pub fn trim(&mut self) {
        self.0.trim();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack_runtime::SceneScope;
    #[test]
    fn canonical_aliases_share_an_import_but_revisions_do_not() {
        let dir = std::env::temp_dir().join(format!("xrack-import-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tile.obj");
        std::fs::write(&path, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        let key = MeshRequest::new(&path, Default::default(), 0).unwrap();
        let alias = MeshRequest::new(dir.join("./tile.obj"), Default::default(), 0).unwrap();
        let mut library = MeshLibrary::new(16384, 1);
        let scene = SceneScope::new();
        library.request(key.clone(), 8192, scene.token()).unwrap();
        library.request(alias.clone(), 8192, scene.token()).unwrap();
        assert_eq!(library.usage().loading_bytes, 8192);
        let start = std::time::Instant::now();
        while library.usage().loading_bytes != 0 {
            assert!(start.elapsed().as_secs() < 10);
            assert!(library.poll().is_empty());
            std::thread::yield_now();
        }
        let file = library.get(&alias).unwrap();
        assert!(file.asset.is_loaded());
        assert!(file.inputs.contains(&key.path));
        assert!(library.get(&MeshRequest { revision: 1, ..key }).is_none());
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
