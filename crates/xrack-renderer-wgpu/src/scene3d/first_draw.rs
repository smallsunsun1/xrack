//! Speculative Metal setup for the first opaque viewport. No scene nodes,
//! render passes or GPU encoder borrows leave the UI thread.
use super::{ColorOutput, Deformation, MeshCache, MeshColorDraws, Pipelines, mesh_color_surface};
use xrack_assets::AssetPool;
use xrack_runtime::SceneScope;

const LIMIT: usize = 4;
pub(crate) struct Batch {
    scope: SceneScope,
    pool: AssetPool<usize, ()>,
    attempted: bool,
}
impl Default for Batch {
    fn default() -> Self {
        Self {
            scope: SceneScope::new(),
            pool: AssetPool::new(LIMIT, LIMIT),
            attempted: false,
        }
    }
}
impl Batch {
    pub(super) fn launch(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        meshes: &mut MeshCache,
        draws: &MeshColorDraws<'_>,
        output: ColorOutput<'_>,
    ) -> bool {
        if self.attempted
            || output.attachment_blends.is_some()
            || output.capture_geometry.is_some()
            || !output.draws_geometry()
        {
            return false;
        }
        self.attempted = true;
        let mut keys = Vec::new();
        for draw in draws.set.color_draws(draws.plan, draws.visibility).take(96) {
            let obj = &draws.objects[draw.source as usize];
            if !obj.mesh.has_opaque_parts() {
                continue;
            }
            let mode = draws
                .geometry
                .deformation_for(draw.source, output.raster)
                .map_or(Deformation::Rigid, |b| b.mode);
            let mesh = meshes.get_for_raster(device, queue, &obj.mesh, output.raster);
            for part in &mesh.parts {
                if !part.visible
                    || part.vertices.is_empty()
                    || part.surface.transmission
                    || part.surface.blend
                    || part.material.program(false).is_some()
                {
                    continue;
                }
                let surface = mesh_color_surface(mesh, part.surface, mode, output);
                let key = (surface, mode, output.reverse_winding ^ obj.is_reflected());
                if !keys.contains(&key) {
                    keys.push(key);
                }
                if keys.len() == LIMIT + 1 {
                    break;
                }
            }
            if keys.len() == LIMIT + 1 {
                break;
            }
        }
        // Leave the first draw to the encoder thread. The device cache joins
        // identical requests, and cold misses retain normal on-demand creation.
        let mut launched = false;
        for (slot, (surface, mode, reverse_winding)) in keys.into_iter().skip(1).enumerate() {
            let device = device.clone();
            let out: ColorOutput<'static> = ColorOutput {
                attachment_blends: None,
                reverse_winding,
                ..output
            };
            if self
                .pool
                .preload(slot, 1, self.scope.token(), move |_| {
                    let mut local = Pipelines::new(&device);
                    let _ = local.get(&device, surface, out, mode, None);
                    Ok(())
                })
                .is_ok()
            {
                launched = true;
            }
        }
        launched
    }
}
