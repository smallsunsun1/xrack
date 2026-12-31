//! Material source paths stay alongside authoring documents. Players
//! consume only the cooked external atlas and its referenced pages.
use super::{art::sibling, blob, folder, read};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
use xrack_game::art2d::{Image, Material, Result, SurfaceMaps};
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Surface {
    pub normal: Option<String>,
    pub opacity: Option<String>,
    pub packed: Option<String>,
    pub emission: Option<String>,
    pub settings: Material,
    pub silhouette: Vec<xrack_game::art2d::Contour>,
}
impl Surface {
    pub fn write(&self, base: &Path, file: &Path) -> Result<()> {
        let mut spec = self.clone();
        spec.relocate(base, folder(file))?;
        super::publish(
            file,
            &serde_json::to_vec_pretty(&spec).map_err(|e| e.to_string())?,
        )
    }
    pub fn open(doc: &Path, file: &str) -> Result<Self> {
        serde_json::from_slice(&read(&sibling(doc, file)?, 1 << 20)?).map_err(|e| e.to_string())
    }
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        [&self.normal, &self.opacity, &self.packed, &self.emission]
            .into_iter()
            .filter_map(|v| v.as_deref())
    }
    pub fn resolve(&self, base: &Path, size: [u32; 2]) -> Result<SurfaceMaps> {
        let mut maps = SurfaceMaps {
            material: self.settings,
            silhouette: self.silhouette.clone(),
            ..Default::default()
        };
        for (i, name) in [&self.normal, &self.opacity, &self.packed, &self.emission]
            .into_iter()
            .enumerate()
        {
            if let Some(name) = name {
                let png = read(&sibling(base, name)?, 80 << 20)?;
                let pixels = xrack_assets::decode_png(&png)?;
                if pixels.size != size {
                    return Err(format!(
                        "Expected {size:?} for material texture '{name}', got {:?}",
                        pixels.size
                    ));
                }
                maps.channels[i] = Some(Image::new(size, pixels.rgba)?);
            }
        }
        Ok(maps)
    }
    pub(super) fn relocate(&mut self, from: &Path, dir: &Path) -> Result<()> {
        let same = folder(from).canonicalize().ok() == dir.canonicalize().ok();
        for name in [
            &mut self.normal,
            &mut self.opacity,
            &mut self.packed,
            &mut self.emission,
        ]
        .into_iter()
        .flatten()
        {
            let bytes = read(&sibling(from, name)?, 80 << 20)?;
            if !same {
                *name = blob(dir, "png", &bytes)?;
            }
        }
        Ok(())
    }
}
impl super::art::Project {
    pub fn material_files(&self) -> Result<BTreeSet<PathBuf>> {
        let mut files = BTreeSet::new();
        for layer in self.recipe.layers.values() {
            let paint = layer.surface(&self.base)?;
            if let Some(path) = &layer.material_file {
                files.insert(sibling(&self.base, path)?);
            }
            for key in paint
                .into_iter()
                .flat_map(|v| v.paths().map(str::to_owned).collect::<Vec<_>>())
            {
                files.insert(sibling(&self.base, &key)?);
            }
        }
        Ok(files)
    }
}
impl super::art::Override {
    pub fn surface(&self, base: &Path) -> Result<Option<Surface>> {
        if let Some(file) = &self.material_file {
            if self.material.is_some() {
                return Err("Choose either a material asset or an editable local material".into());
            }
            Ok(Some(Surface::open(base, file)?))
        } else {
            Ok(self.material.clone())
        }
    }
}
