//! Asset bindings used by draw commands in the observed viewport.

use std::collections::HashMap;

use xrack_runtime::{ViewportAssetUse, ViewportMeshUse, ViewportTextureUse};

use super::resource_statistics::texture_bytes;

const MAX_ASSETS_PER_KIND: usize = 128;

#[derive(Default)]
pub(crate) struct AssetCollector {
    meshes: HashMap<(wgpu::Buffer, Option<wgpu::Buffer>), usize>,
    textures: HashMap<wgpu::Texture, usize>,
    report: ViewportAssetUse,
}

impl AssetCollector {
    pub fn mesh(
        &mut self,
        label: &'static str,
        vertices: &wgpu::Buffer,
        indices: Option<&wgpu::Buffer>,
    ) {
        let key = (vertices.clone(), indices.cloned());
        if let Some(index) = self.meshes.get(&key) {
            self.report.meshes[*index].draws += 1;
        } else if self.report.meshes.len() < MAX_ASSETS_PER_KIND {
            self.meshes.insert(key, self.report.meshes.len());
            self.report.meshes.push(ViewportMeshUse {
                label,
                vertex_bytes: vertices.size(),
                index_bytes: indices.map_or(0, wgpu::Buffer::size),
                draws: 1,
            });
        } else {
            self.report.truncated = true;
        }
    }

    pub fn textures(&mut self, textures: &[wgpu::Texture]) {
        for texture in textures {
            if let Some(index) = self.textures.get(texture) {
                self.report.textures[*index].bindings += 1;
            } else if self.report.textures.len() < MAX_ASSETS_PER_KIND {
                self.textures
                    .insert(texture.clone(), self.report.textures.len());
                let size = texture.size();
                self.report.textures.push(ViewportTextureUse {
                    format: format!("{:?}", texture.format()),
                    extent: [size.width, size.height, size.depth_or_array_layers],
                    mip_levels: texture.mip_level_count(),
                    bytes: texture_bytes(texture),
                    bindings: 1,
                });
            } else {
                self.report.truncated = true;
            }
        }
    }

    pub fn finish(self) -> ViewportAssetUse {
        self.report
    }
}
