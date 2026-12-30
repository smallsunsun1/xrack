//! A flipbook depends on the decoded visual inputs, even when their paths
//! stay the same. Simulation checkpoints depend only on simulation state.
use super::{Assets, fx};
use std::collections::{BTreeMap, BTreeSet};

/// A deterministic cache identity with explicit byte order. The packaged
/// files have their own independent integrity checks.
fn combine(seed: u64, bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes
        .into_iter()
        .fold(seed, |v, b| (v ^ u64::from(b)).wrapping_mul(0x100000001b3))
}
const BASIS: u64 = 0xcbf29ce484222325;

#[derive(Default)]
pub(super) struct RasterKeys {
    images: BTreeMap<String, u64>,
    meshes: BTreeMap<String, u64>,
}
impl RasterKeys {
    pub fn new(assets: &Assets) -> Self {
        let mut keys = Self::default();
        for (k, source) in &assets.sheets {
            let shape = combine(BASIS, source.size.into_iter().flat_map(u32::to_le_bytes));
            keys.images
                .insert(k.clone(), combine(shape, source.rgba.iter().copied()));
        }
        for (k, mesh) in &assets.meshes {
            let bytes = mesh
                .iter()
                .flat_map(|v| v.position.into_iter().chain(v.normal).chain(v.uv))
                .flat_map(f32::to_le_bytes);
            keys.meshes.insert(k.clone(), combine(BASIS, bytes));
        }
        keys
    }
    pub fn key<'a>(
        &self,
        mut source: u64,
        layers: impl IntoIterator<Item = &'a fx::Layer>,
    ) -> Result<u64, String> {
        let mut included = BTreeSet::new();
        for output in layers.into_iter().flat_map(|layer| &layer.outputs) {
            let (kind, name, table) = match output {
                fx::Output::Sprite {
                    sheet: Some(image), ..
                } => (0u8, &image.image, &self.images),
                fx::Output::Mesh { asset } => (1u8, asset, &self.meshes),
                _ => continue,
            };
            if included.insert((kind, name)) {
                let hash = table
                    .get(name)
                    .ok_or_else(|| format!("Missing flipbook input '{name}'"))?;
                source = combine(source, [kind].into_iter().chain(hash.to_le_bytes()));
            }
        }
        Ok(source)
    }
}
