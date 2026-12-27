//! Speculative pipeline setup for the first opaque viewport. No scene nodes,
//! render passes or GPU encoder borrows leave the UI thread.
use super::material::MaterialProgram;
use super::{ColorOutput, Deformation, MeshCache, MeshColorDraws, Pipelines, mesh_color_surface};
use std::sync::Arc;
use xrack_assets::AssetPool;
use xrack_runtime::{SceneScope, scene_effect::ShaderTextureKinds};

// Material program references belong to the draw stack. Retain only their
// immutable shader source, texture interface and device-local layout.
#[derive(PartialEq)]
struct OwnedProgram {
    source: Arc<str>,
    slots: usize,
    kinds: ShaderTextureKinds,
    layout: Option<wgpu::BindGroupLayout>,
}

impl OwnedProgram {
    fn new(p: MaterialProgram<'_>) -> Self {
        Self {
            source: p.source.clone(),
            slots: p.slots,
            kinds: p.kinds,
            layout: p.layout.cloned(),
        }
    }
    fn program(&self) -> MaterialProgram<'_> {
        MaterialProgram {
            source: &self.source,
            slots: self.slots,
            kinds: self.kinds,
            layout: self.layout.as_ref(),
        }
    }
}

fn warm_variant(reflections: bool, indirect: super::screen_lighting::IndirectLayout) -> u8 {
    if cfg!(target_os = "windows") {
        1 << (2 * indirect as u8 + u8::from(reflections))
    } else {
        1
    }
}

const LIMIT: usize = 4;
// Keep iOS at one job per worker. Desktop levels often contain several
// variants per worker, with many sharing a layout and shader module.
const WARM_KEYS: usize = if cfg!(target_os = "windows") {
    4 * LIMIT
} else {
    LIMIT
};

fn distribute<T>(keys: Vec<T>) -> [Vec<T>; LIMIT] {
    let mut lanes = std::array::from_fn(|_| Vec::new());
    for (index, key) in keys.into_iter().skip(1).enumerate() {
        lanes[index % LIMIT].push(key);
    }
    lanes
}

pub(crate) struct Batch {
    scope: SceneScope,
    pool: AssetPool<usize, ()>,
    // An offscreen mirror can compile most of the scene before the
    // primary color pass. Keep one opportunity for each distinct target.
    attempted: [u8; 2],
}
impl Default for Batch {
    fn default() -> Self {
        Self {
            scope: SceneScope::new(),
            pool: AssetPool::new(2 * LIMIT, LIMIT),
            attempted: [0; 2],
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
        offscreen: bool,
    ) -> bool {
        let target = usize::from(offscreen);
        // New lighting combinations have different fragment entry points
        // and MRT formats. Warm each once, even if a simpler view came first.
        let variant = warm_variant(output.screen_reflections, output.screen_indirect_light);
        if self.attempted[target] & variant != 0
            || output.attachment_blends.is_some()
            || output.capture_geometry.is_some()
            || draws.material_override.is_some()
            || output.linked_transparency
            || !output.draws_geometry()
        {
            return false;
        }
        // Completed jobs free their worker slots even when the main view
        // reuses the same material list as the mirror.
        let _ = self.pool.poll();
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
                {
                    continue;
                }
                let program = part.material.program(false);
                if program.is_some() && !cfg!(target_os = "windows") {
                    continue;
                }
                let surface = mesh_color_surface(mesh, part.surface, mode, output);
                let key = (
                    surface,
                    mode,
                    output.reverse_winding ^ obj.is_reflected(),
                    program.map(OwnedProgram::new),
                );
                if !keys.contains(&key) {
                    keys.push(key);
                }
                if keys.len() == WARM_KEYS + 1 {
                    break;
                }
            }
            if keys.len() == WARM_KEYS + 1 {
                break;
            }
        }
        self.attempted[target] |= variant;
        // Leave the first draw to the encoder thread. The device cache joins
        // identical requests, and cold misses retain normal on-demand creation.
        let mut launched = false;
        let out: ColorOutput<'static> = ColorOutput {
            attachment_blends: None,
            ..output
        };
        for (slot, lane) in distribute(keys).into_iter().enumerate() {
            if lane.is_empty() {
                continue;
            }
            let device = device.clone();
            let key = (usize::from(variant) * 2 + target) * LIMIT + slot;
            if self
                .pool
                .preload(key, 1, self.scope.token(), move |owner| {
                    let mut local = Pipelines::new(&device);
                    for (surface, mode, reverse_winding, program) in lane {
                        if !owner.is_alive() {
                            break;
                        }
                        let _ = local.get(
                            &device,
                            surface,
                            ColorOutput {
                                reverse_winding,
                                ..out
                            },
                            mode,
                            program.as_ref().map(OwnedProgram::program),
                        );
                    }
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

#[test]
fn preparation_keeps_distinct_material_texture_interfaces() {
    let source: Arc<str> = "fn surface() {}".into();
    let program = MaterialProgram {
        source: &source,
        slots: 2,
        kinds: ShaderTextureKinds {
            cubemaps: 1,
            volumes: 2,
        },
        layout: None,
    };
    let owned = OwnedProgram::new(program);
    let restored = owned.program();
    assert!(Arc::ptr_eq(restored.source, &source));
    assert_eq!(restored.kinds, program.kinds);
    assert_eq!(restored.slots, 2);
    assert!(owned == OwnedProgram::new(restored));
    assert!(
        owned
            != OwnedProgram::new(MaterialProgram {
                kinds: ShaderTextureKinds::PLANAR,
                ..program
            })
    );
    assert!(
        owned
            != OwnedProgram::new(MaterialProgram {
                slots: 1,
                ..program
            })
    );
}

#[cfg(all(test, target_os = "windows"))]
#[test]
fn prewarm_distinguishes_opaque_lighting_variants() {
    use super::screen_lighting::IndirectLayout::*;
    let mut mask = 0;
    for (reflection, layout) in [
        (false, Off),
        (true, Off),
        (false, Full),
        (true, Full),
        (false, Diffuse),
    ] {
        let variant = warm_variant(reflection, layout);
        assert_eq!(mask & variant, 0);
        mask |= variant;
    }
}

#[test]
fn prewarm_distributes_in_first_use_order_without_repeating_the_first_draw() {
    let lanes = distribute((0..12).collect());
    assert_eq!(
        lanes,
        [vec![1, 5, 9], vec![2, 6, 10], vec![3, 7, 11], vec![4, 8]]
    );
    assert!(distribute(vec![0]).iter().all(Vec::is_empty));
}
