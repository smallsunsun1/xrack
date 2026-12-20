//! Effective limits on the created device. These describe compatibility,
//! never measured throughput. The query has no effect on rendering policy.
use super::{lighting, material};
use crate::{RenderDevice, Renderer};

#[derive(Clone, Copy, Debug)]
pub struct SceneCapabilities {
    pub max_side: u32,
    pub vertex_attributes: u32,
    pub varying_slots: u32,
    pub sampled_textures: u32,
    pub shader_textures: usize,
    pub coated_shader_textures: usize,
    pub gpu_light_grid: bool,
    pub timestamps: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct SceneRequirements {
    pub extent: [u32; 2],
    pub clearcoat: bool,
    pub shader_textures: usize,
    pub require_gpu_light_grid: bool,
}
impl SceneCapabilities {
    pub(crate) fn read(device: &wgpu::Device) -> Self {
        let limits = device.limits();
        Self {
            max_side: limits.max_texture_dimension_2d,
            vertex_attributes: limits.max_vertex_attributes,
            varying_slots: limits.max_inter_stage_shader_variables,
            sampled_textures: limits.max_sampled_textures_per_shader_stage,
            shader_textures: material::shader_texture_slots(device, false),
            coated_shader_textures: material::shader_texture_slots(device, true),
            gpu_light_grid: lighting::supports_gpu_grid(&limits),
            timestamps: device.features().contains(wgpu::Features::TIMESTAMP_QUERY),
        }
    }
    /// The scene vertex input uses location 15. Its fragment inputs end at
    /// location 13. They are independent limits on mobile adapters.
    pub fn check(self, request: SceneRequirements) -> Vec<String> {
        let mut issues = Vec::new();
        let [width, height] = request.extent;
        if width == 0 || height == 0 || width.max(height) > self.max_side {
            issues.push(format!(
                "Requested {width}x{height} exceeds valid texture extents 1..={}",
                self.max_side
            ));
        }
        for (name, available, needed) in [
            ("vertex attributes", self.vertex_attributes, 16),
            ("inter-stage variables", self.varying_slots, 14),
            (
                "sampled textures",
                self.sampled_textures,
                material::BASE_MATERIAL_TEXTURES
                    + u32::from(request.clearcoat) * material::CLEARCOAT_TEXTURES,
            ),
        ] {
            if available < needed {
                issues.push(format!("Need {needed} {name}, device enables {available}"));
            }
        }
        let slots = if request.clearcoat {
            self.coated_shader_textures
        } else {
            self.shader_textures
        };
        if request.shader_textures > slots {
            issues.push(format!(
                "Material needs {} custom texture slots, device enables {slots}",
                request.shader_textures
            ));
        }
        if request.require_gpu_light_grid && !self.gpu_light_grid {
            issues.push("GPU light grid exceeds compute or storage limits".into());
        }
        issues
    }
}
impl RenderDevice {
    pub fn scene_capabilities(&self) -> SceneCapabilities {
        SceneCapabilities::read(&self.device)
    }
}
impl Renderer {
    pub fn scene_capabilities(&self) -> SceneCapabilities {
        SceneCapabilities::read(&self.device)
    }
}
