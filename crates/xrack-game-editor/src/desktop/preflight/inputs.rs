//! Report the complete input dependency set before cooking. Only the user
//! can choose the game host or the output path, never a project preset.
use super::{PreflightReport, invalid};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct ReleasePreset {
    pub target: Option<String>,
    pub ticks: Option<u32>,
    pub render: bool,
    pub require_clean: bool,
    pub max_input_bytes: Option<u64>,
}
impl ReleasePreset {
    pub fn read(file: &Path) -> io::Result<Self> {
        use io::Read;
        let f = fs::File::open(file)?;
        if !f.metadata()?.is_file() {
            return Err(invalid("Expected a release preset file"));
        }
        let mut raw = Vec::new();
        f.take(65537).read_to_end(&mut raw)?;
        if raw.len() > 65536 {
            return Err(invalid("Release preset exceeds 64 KiB"));
        }
        Ok(serde_json::from_slice(&raw)?)
    }
}
#[derive(Serialize)]
pub(super) struct Input {
    file: PathBuf,
    assets: Vec<String>,
    bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}
impl PreflightReport {
    pub(super) fn inspect_inputs(
        &mut self,
        root: &Path,
        interface: &crate::interface::ProjectInterface,
    ) -> io::Result<()> {
        let db = super::project::read_manifest(root)?;
        let mut users = BTreeMap::<PathBuf, Vec<String>>::new();
        for (key, _) in interface.documents() {
            users
                .entry(key.into())
                .or_default()
                .push("project-ui".to_owned());
        }
        for (key, asset) in db.iter() {
            for file in &asset.inputs {
                users.entry(file.clone()).or_default().push(key.to_owned());
            }
        }
        let mut portable = BTreeMap::new();
        let mut errors = 0;
        for (file, assets) in users {
            let check = || -> io::Result<u64> {
                let full = root.join(&file).canonicalize()?;
                if !full.starts_with(root) || !full.is_file() {
                    return Err(invalid("Expected a file inside the project"));
                }
                let info = full.metadata()?;
                // Sound inputs are decoded incrementally. Count their full
                // bytes in the release budget without applying the limit for
                // whole-file importers to a streamed source.
                if info.len() > xrack_assets::MAX_ASSET_BYTES
                    && !assets.iter().all(|key| crate::assets::sound_key(key))
                {
                    return Err(invalid("Asset input exceeds the import limit"));
                }
                Ok(info.len())
            };
            let mut result = check();
            let key = file.to_string_lossy().to_lowercase();
            if let Some(first) = portable.insert(key, file.clone()) {
                result = Err(io::Error::other(format!(
                    "Path differs only by case from {}",
                    first.display()
                )));
            }
            match &result {
                Ok(len) => {
                    self.input_bytes = self
                        .input_bytes
                        .checked_add(*len)
                        .ok_or_else(|| invalid("Asset byte total overflow"))?
                }
                Err(_) => errors += 1,
            }
            self.inputs.push(Input {
                file,
                assets,
                bytes: result.as_ref().ok().copied(),
                error: result.err().map(|e| e.to_string()),
            });
        }
        if errors != 0 {
            return Err(io::Error::other(format!(
                "{errors} invalid asset inputs. See inputs for affected assets"
            )));
        }
        if let Some(limit) = self.preset.max_input_bytes
            && self.input_bytes > limit
        {
            return Err(io::Error::other(format!(
                "Asset source budget exceeded: {} bytes, limit {limit}",
                self.input_bytes
            )));
        }
        Ok(())
    }
}
