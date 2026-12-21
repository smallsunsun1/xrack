//! A panel owns its mutable vertex stream. No simulation data crosses back
//! to the host between integration, lighting, shadow, picking and drawing.
use super::*;

const CONTACTS: usize = 4;
const PARAM_BYTES: u64 = 80 + CONTACTS as u64 * 32;

#[derive(Clone, Copy, Debug)]
pub struct ClothGrid {
    /// Particle counts, including both edges. Up to 256 points per panel.
    pub size: [u32; 2],
    pub width: f32,
    pub length: f32,
}
#[derive(Clone, Copy, Debug)]
pub struct ClothCapsule {
    pub start: Float3,
    pub end: Float3,
    pub radius: f32,
}
#[derive(Clone, Debug)]
pub struct ClothStep {
    /// Endpoints of the pinned row, in actor space.
    pub anchors: [Float3; 2],
    pub acceleration: Float3,
    pub floor: f32,
    pub seconds: f32,
    pub contacts: Vec<ClothCapsule>,
}

fn point(p: Float3) -> bool {
    p.iter().all(|v| v.abs() <= 10000.)
}
impl ClothGrid {
    pub(in crate::scene3d::world) fn bytes(self) -> u64 {
        PARAM_BYTES + 32 * u64::from(self.size[0] * self.size[1])
    }
    fn rest(self, i: u32) -> Float3 {
        let [w, h] = self.size;
        [
            ((i % w) as f32 / (w - 1) as f32 - 0.5) * self.width,
            (0.5 - (i / w) as f32 / (h - 1) as f32) * self.length,
            0.,
        ]
    }
}
impl GpuWorld {
    /// Create a double-sided vertical sheet centered at the actor origin.
    /// Submit one actor with a conservative radius covering all future poses.
    /// Releasing the GPU resources restores the rest pose.
    pub fn register_cloth(
        name: &str,
        grid: ClothGrid,
        volume: Volume,
        texture: VirtualTexture,
        load: impl FnMut(Tile) -> Result<Option<Vec<u8>>> + 'static,
    ) -> Result<Self> {
        let [w, h] = grid.size;
        if w < 2
            || h < 2
            || w.saturating_mul(h) > 256
            || ![grid.width, grid.length]
                .iter()
                .all(|v| (0.001..=1000.).contains(v))
        {
            return Err("Invalid GPU cloth dimensions".into());
        }
        let mut vertices = Vec::with_capacity(((w - 1) * (h - 1) * 6) as usize);
        for row in 0..h - 1 {
            for col in 0..w - 1 {
                let i = row * w + col;
                for j in [i, i + w, i + 1, i + 1, i + w, i + w + 1] {
                    vertices.push(Vertex {
                        position: grid.rest(j),
                        normal: [0., 0., 1.],
                        uv: [
                            (j % w) as f32 / (w - 1) as f32,
                            (j / w) as f32 / (h - 1) as f32,
                        ],
                        bones: [0; 8],
                        weights: [1., 0., 0., 0., 0., 0., 0., 0.],
                    });
                }
            }
        }
        let batch = Batch {
            capacity: 1,
            vertices,
            volume,
            texture,
            skin: Skin::Baked {
                joints: 1,
                palette: vec![Joint::default()],
            },
        };
        let world = Self::register_scene(
            name,
            batch,
            GpuScene {
                include_view: false,
                ..Default::default()
            },
            load,
        )?;
        world.state.borrow_mut().catalog.cloth = Some(grid);
        Ok(world)
    }
    /// Schedule one integration at the next draw. Multiple physics ticks
    /// should be combined into one interval of at most 100 ms.
    pub fn step_cloth(&self, step: ClothStep) -> Result<()> {
        let mut s = self
            .state
            .try_borrow_mut()
            .map_err(|_| "Recursive cloth edit")?;
        if s.catalog.cloth.is_none() || s.changes.cloth.is_some() {
            return Err("Expected a cloth panel without an outstanding step".into());
        }
        if !(step.seconds >= 1.0e-5
            && step.seconds <= 0.1
            && step.floor.abs() <= 10000.
            && point(step.acceleration)
            && step.anchors.into_iter().all(point))
            || step.contacts.len() > CONTACTS
            || step
                .contacts
                .iter()
                .any(|c| !point(c.start) || !point(c.end) || !(0.0001..=1000.).contains(&c.radius))
        {
            return Err("Invalid GPU cloth step or capsule".into());
        }
        s.changes.cloth = Some(step);
        s.changes.geometry = true;
        s.changes.damage.invalidate();
        drop(s);
        self.registration.invalidate();
        Ok(())
    }
}
pub(super) struct Solver {
    grid: ClothGrid,
    params: Buffer,
    solve: Compute,
}
impl Solver {
    pub(super) fn new(d: &Device, grid: ClothGrid, mesh: &Buffer) -> Self {
        let mut data = Vec::new();
        for i in 0..grid.size[0] * grid.size[1] {
            xyz(&mut data, grid.rest(i), 0.);
            floats(&mut data, [0.; 4]);
        }
        let points = buffer(d, "Cloth state", &data, Use::STORAGE);
        let params = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Cloth parameters"),
            size: PARAM_BYTES,
            usage: Use::COPY_DST | Use::UNIFORM,
            mapped_at_creation: false,
        });
        let module = shader(d, "Cloth solver", include_str!("../cloth.wgsl"));
        let solve = Compute::new(
            d,
            &module,
            "solve_panel",
            &[&[(1, &params), (2, &points), (3, mesh)]],
        );
        Self {
            grid,
            params,
            solve,
        }
    }
    pub(super) fn step(&self, encoder: &mut wgpu::CommandEncoder, queue: &Queue, step: &ClothStep) {
        let mut data = Vec::with_capacity(PARAM_BYTES as usize);
        let [w, h] = self.grid.size;
        let steps = (step.seconds * 120.).ceil().max(1.) as u32;
        words(&mut data, [w, h, steps, step.contacts.len() as u32]);
        xyz(&mut data, step.anchors[0], self.grid.width / (w - 1) as f32);
        xyz(
            &mut data,
            step.anchors[1],
            self.grid.length / (h - 1) as f32,
        );
        xyz(&mut data, step.acceleration, step.seconds / steps as f32);
        floats(&mut data, [step.floor, 0., 0., 0.]);
        for c in &step.contacts {
            xyz(&mut data, c.start, c.radius);
            xyz(&mut data, c.end, 0.);
        }
        data.resize(PARAM_BYTES as usize, 0);
        queue.write_buffer(&self.params, 0, &data);
        self.solve.dispatch(encoder, 0, [1, 1, 1]);
    }
}
