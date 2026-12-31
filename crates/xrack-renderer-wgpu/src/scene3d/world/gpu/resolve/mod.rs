//! Optional directional shadows and indirect light for proxies and triangle surfaces.
//! Inputs may be written directly by a G-buffer pass. No CPU visibility or
//! history readback. Each view owns a separate table and temporal history.
use super::{Buffer, Compute, Device, Use, buffer, floats, words};
use xrack_painter::renderer::programs::DevicePrograms as _;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Config {
    pub source: [u32; 2],
    pub output: [u32; 2],
    pub origin: [f32; 2],
    pub span: f32,
    pub pages_per_axis: u32,
    pub edge: u32,
    pub slots: u32,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Proxy {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub emission: [f32; 3],
}
#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub sun: [f32; 3],
    pub bias: f32,
    pub bounce: f32,
    pub reflection: f32,
    pub history: f32,
    pub jitter: [f32; 2],
    pub cut: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            sun: [1.; 3],
            bias: 0.001,
            bounce: 0.,
            reflection: 0.,
            history: 0.9,
            jitter: [0.; 2],
            cut: false,
        }
    }
}
/// Packed inputs are four vec4 per source pixel. Camera direction is
/// normalize(vec3(eye_slope, 1)), motion is previous UV minus current UV.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pixel {
    pub world: [f32; 3],
    pub depth: f32,
    pub normal: [f32; 3],
    pub roughness: f32,
    pub albedo: [f32; 3],
    pub reactive: f32,
    pub motion: [f32; 2],
    pub eye_slope: [f32; 2],
}
impl Pixel {
    pub fn encode(&self, out: &mut Vec<u8>) {
        for (v, w) in [
            (self.world, self.depth),
            (self.normal, self.roughness),
            (self.albedo, self.reactive),
        ] {
            floats(out, v);
            floats(out, [w]);
        }
        floats(out, self.motion);
        floats(out, self.eye_slope);
    }
}
mod surface;
mod tree;
pub use surface::Triangle;
const MAX_BOXES: usize = 128;
pub struct View {
    device: Device,
    cfg: Config,
    source: [u32; 2],
    input: Buffer,
    params: Buffer,
    obstacles: Buffer,
    atlas: Buffer,
    color: Buffer,
    cache: Option<surface::Cache>,
    table: Buffer,
    output: [Buffer; 2],
    request: Compute,
    assign: Compute,
    raster: Compute,
    light: Compute,
    temporal: Compute,
    previous: Option<Vec<Proxy>>,
    head: usize,
}
impl View {
    pub fn new(d: &Device, cfg: Config) -> Result<Self, String> {
        let l = d.limits();
        if !(1..=64).contains(&cfg.pages_per_axis)
            || !(1..=256).contains(&cfg.slots)
            || !(4..=128).contains(&cfg.edge)
            || !cfg.origin.into_iter().all(f32::is_finite)
            || !(0.001..=1e8).contains(&cfg.span)
            || l.max_storage_buffers_per_shader_stage < 5
            || l.max_compute_invocations_per_workgroup < 64
            || l.max_compute_workgroup_size_x < 8
            || l.max_compute_workgroup_size_y < 8
            || cfg.slots > l.max_compute_workgroups_per_dimension
        {
            return Err("invalid shadow grid or unsupported device".into());
        }
        let pixels = |[w, h]: [u32; 2]| -> Result<u64, String> {
            if w == 0
                || h == 0
                || w.max(h) > 16384
                || w.max(h).div_ceil(8) > l.max_compute_workgroups_per_dimension
            {
                return Err("invalid image extent".into());
            }
            Ok(u64::from(w) * u64::from(h))
        };
        let src = pixels(cfg.source)?;
        let dst = pixels(cfg.output)?;
        let pages = cfg.pages_per_axis.pow(2);
        let atlas_bytes = u64::from(cfg.slots * cfg.edge.pow(2)) * 4;
        let largest = atlas_bytes.max(src * 64).max(dst * 16);
        if largest > l.max_storage_buffer_binding_size.min(l.max_buffer_size) {
            return Err("image exceeds storage binding limit".into());
        }
        let alloc = |label: &'static str, size, usage| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let storage = Use::STORAGE | Use::COPY_SRC | Use::COPY_DST;
        let params = alloc("World resolve uniforms", 96, Use::UNIFORM | Use::COPY_DST);
        let input = alloc("Current geometry samples", src * 64, storage);
        let obstacles = alloc("Light proxies", MAX_BOXES as u64 * 48, storage);
        let table = alloc(
            "Directional shadow mappings",
            16 + u64::from(2 * pages + 2 * cfg.slots) * 4,
            storage,
        );
        let atlas = alloc("Directional shadow pages", atlas_bytes, storage);
        let color = alloc("Shaded samples", src * 16, storage);
        let output = std::array::from_fn(|_| alloc("Temporal output", dst * 16, storage));
        let module = crate::rdg::ComputeModule::new(
            d,
            wgpu::ShaderModuleDescriptor {
                label: Some("XRack world lighting"),
                source: wgpu::ShaderSource::Wgsl(
                    concat!(
                        "fn mesh_surface(p:vec3f)->vec4f{return vec4f(0.,0.,0.,1.e30);}\n",
                        "fn mesh_height(p:vec2f)->f32{return -1.e20;}\n",
                        include_str!("../../resolve.wgsl")
                    )
                    .into(),
                ),
            },
        );
        let request = Compute::new(
            d,
            &module,
            "request_pages",
            &[&[(0, &params), (1, &input), (3, &table)]],
        );
        let assign = Compute::new(d, &module, "map_pages", &[&[(0, &params), (3, &table)]]);
        let raster = Compute::new(
            d,
            &module,
            "raster_pages",
            &[&[(0, &params), (2, &obstacles), (3, &table), (4, &atlas)]],
        );
        let light = Compute::new(
            d,
            &module,
            "shade_surfaces",
            &[&[
                (0, &params),
                (1, &input),
                (2, &obstacles),
                (3, &table),
                (4, &atlas),
                (5, &color),
            ]],
        );
        let frames = |i: usize| {
            [
                (0, &params),
                (1, &input),
                (5, &color),
                (6, &output[1 - i]),
                (7, &output[i]),
            ]
        };
        let temporal = Compute::new(d, &module, "reconstruct", &[&frames(0), &frames(1)]);
        Ok(Self {
            device: d.clone(),
            source: cfg.source,
            cfg,
            input,
            params,
            obstacles,
            atlas,
            color,
            cache: None,
            table,
            output,
            request,
            assign,
            raster,
            light,
            temporal,
            previous: None,
            head: 0,
        })
    }
    /// Resize the producer within its original allocation. Write this many
    /// pixels tightly packed at the start of input(). History stays in the
    /// output coordinate system. Use Settings::cut for camera changes.
    pub fn set_scale(&mut self, scale: f32) -> Result<[u32; 2], String> {
        if !(0.125..=1.).contains(&scale) {
            return Err("resolution scale outside 1/8..1".into());
        }
        self.source = self
            .cfg
            .source
            .map(|side| ((side as f32 * scale).ceil() as u32).max(1));
        Ok(self.source)
    }
    pub fn source_extent(&self) -> [u32; 2] {
        self.source
    }
    pub fn input(&self) -> &Buffer {
        &self.input
    }
    /// Four u32 at offset zero. Rendered pages, missing pages, resident count, reserved.
    pub fn counters(&self) -> &Buffer {
        &self.table
    }
    /// Discard CPU history if a recorded frame will never be submitted.
    pub fn reset(&mut self) {
        if let Some(cache) = &mut self.cache {
            cache.dirty = true;
            cache.rebuild = true;
        }
        self.previous = None;
    }
    /// Return the HDR RGB + linear depth buffer for downstream GPU consumers.
    /// Record in submission order. Consume before the second subsequent frame.
    pub fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        boxes: &[Proxy],
        settings: Settings,
    ) -> Result<&Buffer, String> {
        let s = settings;
        if boxes.len() > MAX_BOXES
            || boxes.iter().any(|p| {
                (0..3).any(|i| {
                    !p.min[i].is_finite()
                        || !p.max[i].is_finite()
                        || p.min[i] > p.max[i]
                        || !(0.0..=65504.).contains(&p.emission[i])
                })
            })
            || !s
                .sun
                .into_iter()
                .chain([s.bounce, s.reflection, s.bias])
                .all(|v| (0.0..=65504.).contains(&v))
            || !(0.0..=1.).contains(&s.history)
            || s.jitter.into_iter().any(|j| !(-0.5..=0.5).contains(&j))
        {
            return Err("invalid world lighting inputs".into());
        }
        let prev = self.previous.as_deref().unwrap_or_default();
        let mut dirty = [f32::MAX, f32::MAX, -f32::MAX, -f32::MAX];
        for i in 0..prev.len().max(boxes.len()) {
            if prev.get(i) == boxes.get(i) {
                continue;
            }
            for b in prev.get(i).into_iter().chain(boxes.get(i)) {
                for (k, a) in [0, 2].into_iter().enumerate() {
                    dirty[k] = dirty[k].min(b.min[a]);
                    dirty[k + 2] = dirty[k + 2].max(b.max[a]);
                }
            }
        }
        let changed = self.cache.as_ref().is_some_and(|c| c.dirty);
        if let Some(cache) = &self.cache {
            cache.expand_shadow_damage(&mut dirty);
        }
        let c = Config {
            source: self.source,
            ..self.cfg
        };
        let mut data = Vec::with_capacity(96 + 48 * boxes.len());
        words(&mut data, c.source);
        words(&mut data, c.output);
        words(
            &mut data,
            [c.pages_per_axis, c.edge, c.slots, boxes.len() as u32],
        );
        floats(&mut data, c.origin);
        floats(&mut data, [c.span, s.bias]);
        floats(&mut data, s.sun);
        floats(
            &mut data,
            [if s.cut || changed || self.previous.is_none() {
                0.
            } else {
                s.history
            }],
        );
        floats(&mut data, s.jitter);
        floats(&mut data, [s.bounce, s.reflection]);
        floats(&mut data, dirty);
        for p in boxes {
            for v in [p.min, p.max, p.emission] {
                floats(&mut data, v);
                floats(&mut data, [0.]);
            }
        }
        let upload = buffer(&self.device, "World resolve upload", &data, Use::COPY_SRC);
        encoder.copy_buffer_to_buffer(&upload, 0, &self.params, 0, 96);
        if !boxes.is_empty() {
            encoder.copy_buffer_to_buffer(&upload, 96, &self.obstacles, 0, 48 * boxes.len() as u64);
        }
        if self.previous.is_none() {
            encoder.clear_buffer(&self.table, 0, None);
        }
        let groups = |[x, y]: [u32; 2]| [x.div_ceil(8), y.div_ceil(8), 1];
        self.request.dispatch(encoder, 0, groups(c.source));
        self.assign.dispatch(encoder, 0, [1, 1, 1]);
        let (raster, light) = if let Some(cache) = &mut self.cache {
            cache.prepare(&self.device, encoder);
            (&cache.raster, &cache.light)
        } else {
            (&self.raster, &self.light)
        };
        raster.dispatch(
            encoder,
            0,
            [c.edge.div_ceil(8), c.edge.div_ceil(8), c.slots],
        );
        light.dispatch(encoder, 0, groups(c.source));
        self.temporal.dispatch(encoder, self.head, groups(c.output));
        let image = &self.output[self.head];
        self.head = 1 - self.head;
        self.previous = Some(boxes.to_vec());
        Ok(image)
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    #[test]
    fn virtual_sun_repairs_pages_and_temporal_history_is_rejected_on_cuts()
    -> Result<(), Box<dyn std::error::Error>> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
        let cfg = Config {
            source: [2, 1],
            output: [4, 1],
            origin: [0.; 2],
            span: 2.,
            pages_per_axis: 2,
            slots: 1,
            edge: 8,
        };
        let mut view = View::new(&device, cfg)?;
        let roof = Proxy {
            min: [0., 0.1, 0.],
            max: [0.95, 1., 0.95],
            emission: [1., 0., 0.],
        };
        let render = |view: &mut View,
                      boxes: &[Proxy],
                      settings: Settings,
                      depth: f32,
                      reactive: f32|
         -> Result<([u32; 3], [f32; 4]), Box<dyn std::error::Error>> {
            let mut surface = vec![];
            for x in [0.5, 1.5] {
                Pixel {
                    world: [x, 0., 0.5],
                    depth,
                    normal: [0., 1., 0.],
                    albedo: [1.; 3],
                    reactive,
                    ..Default::default()
                }
                .encode(&mut surface);
            }
            queue.write_buffer(view.input(), 0, &surface);
            let mut encoder = device.create_command_encoder(&Default::default());
            let result = view.encode(&mut encoder, boxes, settings)?;
            let read = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 80,
                usage: Use::COPY_DST | Use::MAP_READ,
                mapped_at_creation: false,
            });
            encoder.copy_buffer_to_buffer(result, 0, &read, 16, 64);
            encoder.copy_buffer_to_buffer(view.counters(), 0, &read, 0, 16);
            queue.submit([encoder.finish()]);
            let (tx, rx) = std::sync::mpsc::channel();
            read.slice(..)
                .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
            device.poll(wgpu::PollType::wait_indefinitely())?;
            rx.recv()??;
            let bytes = read.slice(..).get_mapped_range()?;
            let word = |n: usize| u32::from_le_bytes(bytes[n..n + 4].try_into().unwrap());
            Ok((
                std::array::from_fn(|i| word(i * 4)),
                std::array::from_fn(|i| f32::from_bits(word(16 + i * 16))),
            ))
        };
        let settings = Settings::default();
        let (first, color) = render(&mut view, &[roof], settings, 1., 0.)?;
        assert_eq!(first, [1, 1, 1]);
        assert_eq!(color, [0., 0.25, 0.75, 1.]);
        let (clean, _) = render(&mut view, &[roof], settings, 1., 0.)?;
        assert_eq!(clean, [0, 1, 1]);
        let shifted = Proxy {
            min: [1., 0.1, 0.],
            max: [2., 1., 1.],
            ..roof
        };
        let (changed, history) = render(&mut view, &[shifted], settings, 1., 0.)?;
        assert_eq!(changed, [1, 1, 1]);
        assert!(history[1] < 0.4, "{history:?}");
        let (_, cut) = render(
            &mut view,
            &[shifted],
            Settings {
                cut: true,
                ..settings
            },
            1.,
            0.,
        )?;
        assert_eq!(cut, [1., 0.75, 0.25, 0.]);
        let (_, rejected) = render(&mut view, &[roof], settings, 3., 0.)?;
        assert_eq!(rejected, color);
        let (_, reactive) = render(&mut view, &[shifted], settings, 3., 1.)?;
        assert_eq!(reactive, cut);
        let (_, gi) = render(
            &mut view,
            &[roof],
            Settings {
                bounce: 1.,
                reflection: 1.,
                cut: true,
                ..settings
            },
            1.,
            0.,
        )?;
        assert!(gi[0] > 0.5);
        view.reset();
        let (_, open) = render(&mut view, &[], settings, 1., 0.)?;
        assert_eq!(open, [1.; 4]);
        assert!(view.set_scale(0.).is_err());
        assert_eq!(view.set_scale(0.5)?, [1, 1]);
        let (_, half) = render(
            &mut view,
            &[roof],
            Settings {
                cut: true,
                ..settings
            },
            1.,
            0.,
        )?;
        assert_eq!(half, [0.; 4]);
        assert_eq!(view.set_scale(1.)?, [2, 1]);
        let (_, full) = render(
            &mut view,
            &[roof],
            Settings {
                cut: true,
                ..settings
            },
            1.,
            0.,
        )?;
        assert_eq!(full, color);

        // One triangle spans more than eight shadow texels and the other
        // fits into a single compute workgroup. They cover disjoint probes.
        let large = Triangle {
            points: [[0., 0.4, 0.], [1.3, 0.4, 0.], [0., 0.4, 1.5]],
            emission: [1., 0., 0.],
        };
        let tiny = Triangle {
            points: [[1.25, 0.4, 0.25], [1.95, 0.4, 0.25], [1.6, 0.4, 0.95]],
            emission: [1., 0., 0.],
        };
        assert!(view.set_surface_mesh(0., 0, &[large]).is_err());
        assert!(view.set_surface_mesh(1., 16, &[tiny]).is_err());
        view.set_surface_mesh(0., 16, &[large])?;
        let (_, left) = render(&mut view, &[], settings, 1., 0.)?;
        assert_eq!(left, color);
        view.set_surface_mesh(0., 16, &[tiny])?;
        let (_, right) = render(&mut view, &[], settings, 1., 0.)?;
        assert_eq!(right, cut);
        view.set_surface_mesh(0., 16, &[large, tiny])?;
        let (_, both) = render(&mut view, &[], settings, 1., 0.)?;
        assert_eq!(both, [0.; 4]);
        view.set_surface_mesh(0., 16, &[large, tiny])?;
        assert!(!view.cache.as_ref().unwrap().dirty);
        let (stats, lit) = render(
            &mut view,
            &[],
            Settings {
                sun: [0.; 3],
                bounce: 1.,
                cut: true,
                ..settings
            },
            1.,
            0.,
        )?;
        assert_eq!(stats[0], 0);
        assert!(
            lit[0] > 0.2 && lit[3] > 0.2,
            "missing surface bounce {lit:?}"
        );
        let read_cells = |v: &View| -> Result<(u32, Vec<u8>), Box<dyn std::error::Error>> {
            let cells = &v.cache.as_ref().unwrap().cells;
            let read = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: cells.size() + 8,
                usage: Use::COPY_DST | Use::MAP_READ,
                mapped_at_creation: false,
            });
            let mut enc = device.create_command_encoder(&Default::default());
            enc.copy_buffer_to_buffer(v.surface_counters().unwrap(), 0, &read, 0, 8);
            enc.copy_buffer_to_buffer(cells, 0, &read, 8, cells.size());
            queue.submit([enc.finish()]);
            let (tx, rx) = std::sync::mpsc::channel();
            read.slice(..)
                .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
            device.poll(wgpu::PollType::wait_indefinitely())?;
            rx.recv()??;
            let data = read.slice(..).get_mapped_range()?;
            Ok((
                u32::from_ne_bytes(data[..4].try_into().unwrap()),
                data[8..].to_vec(),
            ))
        };
        assert_eq!(read_cells(&view)?.0, 0);
        let dim = Triangle {
            emission: [0.15, 0.6, 0.9],
            ..tiny
        };
        view.set_surface_mesh(0., 16, &[large, dim])?;
        let (shadow, _) = render(&mut view, &[], settings, 1., 0.)?;
        assert_eq!(
            shadow[0], 0,
            "emission-only edits should preserve shadow pages"
        );
        let (dirty, partial) = read_cells(&view)?;
        assert!(dirty > 0 && dirty < 4096);
        view.reset();
        render(&mut view, &[], settings, 1., 0.)?;
        let (total, fresh) = read_cells(&view)?;
        assert_eq!(total, 4096);
        assert!(partial == fresh);
        let moved = Triangle {
            points: dim.points.map(|[x, y, z]| [x - 0.1, y + 0.7, z]),
            ..dim
        };
        view.set_surface_mesh(0., 16, &[large, moved])?;
        render(&mut view, &[], settings, 1., 0.)?;
        let (touched, repaired) = read_cells(&view)?;
        assert!(touched > 0 && touched < total);
        view.reset();
        render(&mut view, &[], settings, 1., 0.)?;
        assert!(
            repaired == read_cells(&view)?.1,
            "moved surface diverged from a fresh field"
        );
        let wide: Vec<_> = (0..5000)
            .map(|i| {
                let p = [(i % 100) as f32 * 0.019, 0.4, (i / 100) as f32 * 0.039];
                Triangle {
                    points: [p, [p[0] + 0.01, p[1], p[2]], [p[0], p[1], p[2] + 0.01]],
                    emission: [1.; 3],
                }
            })
            .collect();
        view.set_surface_mesh(0., 16, &wide)?;
        render(&mut view, &[], settings, 1., 0.)?;
        assert_eq!(read_cells(&view)?.0, 4096);
        view.reset();
        assert!(view.cache.as_ref().unwrap().dirty);
        view.set_surface_mesh(0., 16, &[])?;
        let (_, empty) = render(&mut view, &[], settings, 1., 0.)?;
        assert_eq!(empty, [1.; 4]);
        Ok(())
    }
}
