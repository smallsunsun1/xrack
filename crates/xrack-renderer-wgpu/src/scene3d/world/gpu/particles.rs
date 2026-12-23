//! Ordered compaction without CPU readback. Small emitters avoid the cost
//! of extra dispatches. Larger emitters use one pair of u32s per 32 seeds.
use super::{Buffer, Compute, Device, Use};

const PARALLEL_MIN: u32 = 16384;

pub(super) struct Compaction {
    pack: Compute,
    parallel: Option<(Compute, Compute)>,
}

impl Compaction {
    pub fn new(
        device: &Device,
        module: &wgpu::ShaderModule,
        count: u32,
        [uniforms, state, alive, args, summary]: [&Buffer; 5],
    ) -> Self {
        let kernel =
            |entry, bindings: &[(u32, &Buffer)]| Compute::new(device, module, entry, &[bindings]);
        if count < PARALLEL_MIN {
            return Self {
                pack: kernel(
                    "pack_particles",
                    &[
                        (0, uniforms),
                        (1, state),
                        (4, alive),
                        (5, args),
                        (6, summary),
                    ],
                ),
                parallel: None,
            };
        }
        let masks = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Particle masks and offsets"),
            size: u64::from(count.div_ceil(32)) * 8,
            usage: Use::STORAGE,
            mapped_at_creation: false,
        });
        let mark = kernel("particle_masks", &[(0, uniforms), (1, state), (10, &masks)]);
        let prefix = kernel(
            "particle_offsets",
            &[(0, uniforms), (5, args), (6, summary), (10, &masks)],
        );
        Self {
            pack: kernel(
                "scatter_particles",
                &[(0, uniforms), (4, alive), (10, &masks)],
            ),
            parallel: Some((mark, prefix)),
        }
    }

    pub fn dispatch(&self, enc: &mut wgpu::CommandEncoder, count: u32) -> bool {
        if let Some((mark, prefix)) = &self.parallel {
            mark.dispatch(enc, 0, [count.div_ceil(32 * 64), 1, 1]);
            prefix.dispatch(enc, 0, [1; 3]);
            self.pack.dispatch(enc, 0, [count.div_ceil(64), 1, 1]);
            true
        } else {
            self.pack.dispatch(enc, 0, [1; 3]);
            false
        }
    }
}
