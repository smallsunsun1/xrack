//! Optional planning for the downsample prefix. All decisions and GPU state
//! belong to this device. The renderer owns the reconstruction attachments.
use super::{HighlightSettings, Level, Pyramid, append_floats, buffer};
use crate::specialization::timing::{Candidate, Decision, Selector};
use crate::viewport_gpu_timing::profile::{Meter, Probe};
#[cfg(xrg_live)]
use std::sync::OnceLock;
use std::{collections::BTreeMap, sync::Arc};
use xrg_plans::graph::{
    bloom::{Estimate, Path, Pyramid as Plan},
    tiles::{Chain, Program},
};

mod cache;
use crate::scene3d::xrs_compile::{self as compile, Slot};
use cache::{Cache, Hint};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
enum Shape {
    Wide,
    Square,
    Large,
}
impl Candidate for Shape {
    const ALL: [Self; 3] = [Self::Wide, Self::Square, Self::Large];
    fn index(self) -> usize {
        self as usize
    }
}
impl Shape {
    fn lanes(self) -> u32 {
        [128, 64, 192][self.index()]
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Auto,
    Profile,
    Tune,
    Split,
    Fused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Key {
    size: [u32; 2],
    high: bool,
    keep: bool,
    per_channel: bool,
}

pub(super) struct Prefix {
    pub compute: usize,
    pub depth: usize,
    pub blend_mask: u8,
    pub probe: Option<Probe>,
}

pub(super) struct Tiles {
    mode: Mode,
    device_profile: xrg_plans::graph::cost::Device,
    prepared: Option<(
        (Key, usize, u8),
        Path,
        crate::specialization::Prepared<Path>,
    )>,
    background: bool,
    lanes: u32,
    bytes: u32,
    max_groups: u32,
    period: Option<f32>,
    trace: bool,
    schedules: BTreeMap<(usize, u8), Slot<Plan>>,
    programs: [Slot<Arc<Program>>; 12],
    kernels: [Slot<Kernel>; 18],
    #[cfg(xrg_live)]
    cascades: [Slot<Kernel>; 8],
    cache: Option<Cache>,
    tuning: bool,
    shapes: Selector<Key, Shape>,
    selector: Selector<Key>,
    meter: Meter,
    #[cfg(test)]
    reports: Vec<crate::specialization::timing::Report<Key>>,
}

struct Kernel {
    group: [u32; 2],
    stages: Vec<(wgpu::ComputePipeline, u32)>,
}

pub(super) struct Bindings {
    source: wgpu::TextureView,
    uniforms: [[f32; 4]; 2],
    slot: usize,
    groups: Vec<wgpu::BindGroup>,
}

impl Tiles {
    pub fn selected(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        let mode = match crate::optimization::setting("XRACK_XRG_BLOOM").as_deref() {
            Ok("auto") => Mode::Auto,
            Ok("profile") => Mode::Profile,
            Ok("tune") => Mode::Tune,
            Ok("split") => Mode::Split,
            Ok("tile") => Mode::Fused,
            _ => return None,
        };
        let mut tiles = Self::new(device, queue, mode)?;
        tiles.background = compile::prewarm();
        if tiles.period.is_some()
            && let Some(dir) = std::env::var_os("XRACK_XRG_PROFILE_CACHE")
        {
            tiles.cache = Cache::open(dir.into(), device, tiles.tuning);
        }
        Some(tiles)
    }

    fn new(device: &wgpu::Device, queue: &wgpu::Queue, mode: Mode) -> Option<Self> {
        let limits = device.limits();
        if !xrg_plans::graph::live_available()
            || limits.max_compute_workgroup_size_x < 16
            || limits.max_compute_workgroup_size_y < 8
            || limits.max_compute_invocations_per_workgroup < 16
            || limits.max_storage_textures_per_shader_stage < 2
            || !super::HDR_FORMAT
                .guaranteed_format_features(device.features())
                .allowed_usages
                .contains(wgpu::TextureUsages::STORAGE_BINDING)
        {
            return None;
        }
        let period = (matches!(mode, Mode::Profile | Mode::Tune)
            && device.features().contains(wgpu::Features::TIMESTAMP_QUERY))
        .then(|| queue.get_timestamp_period())
        .filter(|p| p.is_finite() && *p > 0.);
        Some(Self {
            mode,
            prepared: None,
            device_profile: crate::scene3d::xrg_view::profile(device),
            period,
            background: false,
            lanes: limits.max_compute_invocations_per_workgroup.min(192),
            bytes: limits.max_compute_workgroup_storage_size,
            max_groups: limits.max_compute_workgroups_per_dimension,
            trace: std::env::var_os("XRACK_XRG_TRACE").is_some(),
            schedules: BTreeMap::new(),
            programs: std::array::from_fn(|_| Slot::default()),
            kernels: std::array::from_fn(|_| Slot::default()),
            #[cfg(xrg_live)]
            cascades: std::array::from_fn(|_| Slot::default()),
            tuning: mode == Mode::Tune
                && period.is_some()
                && limits.max_compute_invocations_per_workgroup >= 192
                && limits.max_compute_workgroup_size_y >= 12
                && limits.max_compute_workgroup_storage_size >= 34 * 26 * 16,
            cache: None,
            shapes: Selector::default(),
            selector: Selector::default(),
            meter: Meter::default(),
            #[cfg(test)]
            reports: Vec::new(),
        })
    }

    pub fn eligible(&self, size: [u32; 2]) -> bool {
        Chain::bloom(false, true).extents(size).is_some()
    }

    fn remember(&mut self, key: Key) {
        let Some(cache) = &mut self.cache else {
            return;
        };
        let Some((path, baseline)) = self.selector.stable(key) else {
            return;
        };
        let Some(program) = self.programs[usize::from(key.high) * 2 + usize::from(key.keep)]
            .get()
            .and_then(Option::as_ref)
        else {
            return;
        };
        let (shape, shape_ns) = self.shapes.stable(key).unwrap_or((Shape::Wide, 0));
        cache.remember(
            key,
            program.fingerprint,
            Hint {
                path,
                baseline,
                shape,
                shape_ns,
            },
        );
    }

    fn poll(&mut self, device: &wgpu::Device) {
        // Each meter ticket carries its selector in bit zero. A measurement
        // belongs to exactly one contest, even with several frames in flight.
        let mut finished = Vec::new();
        self.meter.poll(device, |ticket, ns| {
            let id = ticket >> 1;
            if ticket & 1 == 1 {
                if let Some(report) = self.shapes.complete(id, ns) {
                    if self.trace {
                        eprintln!("xrs-shape {report:?}");
                    }
                    finished.push(report.key);
                }
            } else {
                if self.trace {
                    eprintln!("xrs-sample ticket={id} ns={ns:?}");
                }
                if let Some(report) = self.selector.complete(id, ns) {
                    if self.trace {
                        eprintln!("xrs-profile {report:?}");
                    }
                    finished.push(report.key);
                    #[cfg(test)]
                    self.reports.push(report);
                }
            }
        });
        for key in finished {
            self.remember(key);
        }
    }

    #[cfg(xrg_live)]
    fn library() -> Result<&'static wgpu::naga::Module, String> {
        const LIBRARY: &str = include_str!("../../bloom.wgsl");
        static BASE: OnceLock<Result<wgpu::naga::Module, String>> = OnceLock::new();
        let library = BASE
            .get_or_init(|| {
                wgpu::naga::front::wgsl::parse_str(LIBRARY).map_err(|e| e.emit_to_string(LIBRARY))
            })
            .as_ref()
            .map_err(Clone::clone)?;
        Ok(library)
    }

    pub fn needs_storage(&self, size: [u32; 2], level: usize) -> bool {
        self.eligible(size)
            && (level < 2
                || (level == 2
                    && self.mode == Mode::Fused
                    && size.iter().all(|v| v.is_multiple_of(8)))
                || ((2..=3).contains(&level)
                    && self.mode == Mode::Tune
                    && self.period.is_some()
                    && size.iter().all(|v| v.is_multiple_of(2 << level))))
    }

    fn program(chain: Chain, lanes: u32, bytes: u32) -> Result<Arc<Program>, String> {
        #[cfg(not(xrg_live))]
        {
            let _ = (chain, lanes, bytes);
            Err("XRS Bloom requires a live MLIR build".into())
        }
        #[cfg(xrg_live)]
        {
            xrg_plans::graph::naga_ir::tiles(chain, lanes, bytes, Self::library()?, false)
                .map(Arc::new)
        }
    }

    fn build(
        device: &wgpu::Device,
        shader: &wgpu::naga::Module,
        group: [u32; 2],
        entries: &[(&str, u32)],
    ) -> Kernel {
        let module = crate::rdg::ComputeModule::new(
            device,
            wgpu::ShaderModuleDescriptor {
                label: Some("XRS bloom"),
                source: wgpu::ShaderSource::Naga(std::borrow::Cow::Owned(shader.clone())),
            },
        );
        let info = device.adapter_info();
        let constants =
            xrg_plans::graph::tiles::half_constants(info.backend.to_str(), &info.driver);
        let mut stages = Vec::new();
        for &(entry, mask) in entries {
            let pipeline = module.specialize(
                device,
                entry,
                wgpu::PipelineCompilationOptions {
                    constants: &constants,
                    zero_initialize_workgroup_memory: false,
                    ..Default::default()
                },
            );
            stages.push((pipeline, mask));
        }
        Kernel { group, stages }
    }

    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        settings: HighlightSettings,
        pyramid: &mut Pyramid,
    ) -> Option<Prefix> {
        if self.period.is_some() {
            self.poll(device);
        }
        let size = pyramid.size;
        if !self.eligible(size)
            || settings.levels() < 2
            || source.texture().format() != super::HDR_FORMAT
            || [source.texture().width(), source.texture().height()] != size
            || source.texture().mip_level_count() != 1
            || source.texture().sample_count() != 1
        {
            return None;
        }
        let levels = pyramid.levels.len().min(settings.levels());
        let mask = settings.mask;
        let plan = *self
            .schedules
            .entry((levels, mask))
            .or_default()
            .request(self.background, || move || Plan::schedule(levels, mask))?;
        let chain = plan.filters(settings.quality);
        let key = Key {
            size,
            high: settings.quality,
            keep: plan.keep_first,
            per_channel: settings.per_channel,
        };
        let variant = usize::from(key.high) * 2 + usize::from(key.keep);
        let (lanes, bytes, background) = (self.lanes, self.bytes, self.background);
        let compile = |shape: Shape| move || Self::program(chain, lanes.min(shape.lanes()), bytes);
        let base = self.programs[variant].request(background, || compile(Shape::Wide))?;
        if base
            .dispatch(pyramid.levels[0].size)
            .iter()
            .any(|&n| n > self.max_groups)
        {
            return None;
        }
        // Each Tiles instance has one device and compiler library.
        let identity = (key, levels, mask);
        #[cfg(test)]
        if crate::specialization::previous() {
            self.prepared = None;
        }
        if self
            .prepared
            .as_ref()
            .is_none_or(|(id, _, _)| *id != identity)
        {
            let mut estimate = Estimate::prefix(chain, base, size)?;
            estimate.scores = self
                .device_profile
                .bloom_scores(estimate.scores, base.shared_bytes);
            let seed = estimate.best();
            let mut paths = Path::ALL;
            paths.swap(0, seed as usize);
            let label = |p: Path| (["raster", "split", "tile"][p as usize], p);
            let family = crate::specialization::Family::new(
                "Bloom prefix",
                1,
                label(paths[0]),
                label(paths[1]),
            )
            .with_third(label(paths[2]))
            .prepare(size, (key, base.fingerprint, levels, mask));
            self.prepared = Some((identity, seed, family));
        }
        let (_, seed, family) = self.prepared?;
        let available = self.period.is_some() && self.meter.available();
        let adaptive = matches!(self.mode, Mode::Profile | Mode::Tune);
        let mut waiting = false;
        let mut managed = if adaptive && self.period.is_some() {
            family.propose()
        } else {
            None
        };
        let limit = if self.mode == Mode::Tune && managed.is_some() {
            plan.fusion_depth(size)
        } else {
            2
        };
        #[cfg(test)]
        let limit = if crate::specialization::previous() {
            2
        } else {
            limit
        };
        #[cfg(xrg_live)]
        if limit == 2 {
            managed =
                managed.map(|p| p.participate(crate::specialization::joint::Stage::Highlights));
        }
        if managed.is_none()
            && adaptive
            && self.selector.winner(key).is_none()
            && let Some(cache) = &mut self.cache
        {
            waiting = !cache.ready();
            if !waiting && let Some(hint) = cache.hint(key, base.fingerprint) {
                if self.trace {
                    eprintln!(
                        "xrs-restore {key:?} path={:?} group={:?}",
                        hint.path, hint.shape
                    );
                }
                self.selector.restore(key, hint.path, hint.baseline);
                if self.tuning && hint.shape_ns != 0 {
                    self.shapes.restore(key, hint.shape, hint.shape_ns);
                }
            }
        }
        let decision = match self.mode {
            _ if managed.is_some() => Decision {
                path: managed.as_ref()?.value,
                ticket: None,
            },
            Mode::Profile | Mode::Tune if !waiting => {
                // While the tile size varies, those timings are not comparable
                // to the settled path. Resume its drift probes after the
                // workgroup trial, including independent confirmation.
                let shaping = self.tuning
                    && matches!(self.selector.stable(key), Some((Path::Tile, _)))
                    && self.shapes.stable(key).is_none();
                self.selector.choose(key, seed, available && !shaping)
            }
            mode => Decision {
                path: match mode {
                    Mode::Fused => Path::Tile,
                    Mode::Split => Path::Split,
                    _ => seed,
                },
                ticket: None,
            },
        };
        // Compare exactly the same first N output levels on each arm.
        // Allow a cascade to challenge raster or split even if a two-level
        // tile lost: fusing a longer chain can eliminate additional stores.
        #[cfg(xrg_live)]
        let mut rewrite = if limit >= 3 && managed.as_ref().is_some_and(|p| p.stable()) {
            let mut group = crate::specialization::Family::new(
                "Bloom graph",
                1,
                ("prefix + reductions", 2usize),
                ("fuse 3", 3usize),
            );
            if limit >= 4 {
                group = group.with_third(("fuse 4", 4));
            }
            group
                .propose(
                    size,
                    (key, levels, mask, base.fingerprint, decision.path as usize),
                    false,
                )
                .map(|p| p.participate(crate::specialization::joint::Stage::Highlights))
        } else {
            None
        };
        #[cfg(xrg_live)]
        let requested = if self.mode == Mode::Fused && plan.fusion_depth(size) >= 3 {
            3
        } else {
            rewrite.as_ref().map_or(2, |p| p.value)
        };
        #[cfg(not(xrg_live))]
        let requested = 2;
        let fused = requested > 2 || decision.path == Path::Tile;
        let mut choice = Shape::Wide;
        let mut ticket = decision.ticket.map(|id| id << 1);
        let mut shape_decision = None;
        let mut launch = None;
        if self.tuning
            && requested == 2
            && limit == 2
            && fused
            && managed
                .as_ref()
                .is_some_and(|p| p.stable() && p.incumbent == p.value)
        {
            // The compiler tests actual halo sizes under the device budget.
            // Each chosen shape is independently re-lowered before use.
            if let Some(large) =
                self.programs[8 + variant].request(background, || compile(Shape::Large))
            {
                launch = crate::specialization::Family::generated(
                    "Bloom workgroup",
                    1,
                    large.candidates,
                    Shape::Wide,
                    |group| {
                        if size
                            .into_iter()
                            .zip(group)
                            .any(|(n, k)| (n / 4).div_ceil(k) > self.max_groups)
                        {
                            return None;
                        }
                        match group {
                            [16, 12] => Some(("16x12", Shape::Large)),
                            [16, 8] => Some(("16x8", Shape::Wide)),
                            [8, 8] => Some(("8x8", Shape::Square)),
                            _ => None,
                        }
                    },
                )
                .and_then(|f| f.propose(size, (key, large.fingerprint, levels, mask), false));
                if let Some(p) = &launch {
                    choice = p.value;
                }
            }
        } else if self.tuning && fused && managed.is_none() {
            choice = self.shapes.winner(key).unwrap_or(Shape::Wide);
            if ticket.is_none() && self.selector.stable(key).is_some() {
                let next = self.shapes.choose(key, choice, available);
                ticket = next.ticket.map(|id| (id << 1) | 1);
                choice = next.path;
                shape_decision = Some(next);
            }
        }
        let defer = |selector: &mut Selector<Key>, shapes: &mut Selector<Key, Shape>| {
            if available
                && adaptive
                && !waiting
                && (decision.ticket.is_some() || shape_decision.is_some())
            {
                if let Some(next) = shape_decision {
                    shapes.defer(key, next);
                } else {
                    selector.defer(key, decision);
                }
            }
        };
        let program = if choice == Shape::Wide {
            base
        } else {
            let target = &self.programs[4 * choice.index() + variant];
            let alternative = target.request(background, || compile(choice));
            if alternative.is_none() && !matches!(target.get(), Some(None)) {
                if let Some(p) = launch.take() {
                    p.unavailable(false);
                }
                defer(&mut self.selector, &mut self.shapes);
                return None;
            }
            if let Some(p) = alternative.filter(|p| {
                p.dispatch(pyramid.levels[1].size)
                    .iter()
                    .all(|&n| n <= self.max_groups)
            }) {
                p
            } else {
                if let Some(t) = ticket.take() {
                    if t & 1 == 1 {
                        self.shapes.complete(t >> 1, None);
                    } else {
                        self.selector.complete(t >> 1, None);
                    }
                }
                if let Some(p) = launch.take() {
                    p.unavailable(true);
                }
                choice = Shape::Wide;
                base
            }
        };
        // Split always writes the intermediate. Only fused kernels differ by
        // keep. The previous single-strategy key would alias these pipelines.
        let slot = choice.index() * 6
            + usize::from(settings.quality) * 3
            + if fused { 1 + usize::from(key.keep) } else { 0 };
        // XRG determines the longest legal chain and first-image writeback.
        // Each depth has its own shader and binding layout.
        let mut depth = 2;
        let mut binding_slot = slot;
        let kernel = if requested == 2 && decision.path == Path::Raster {
            None
        } else {
            #[cfg(xrg_live)]
            let cascade = if requested > 2 {
                let target = &self.cascades[(requested - 3) * 4 + variant];
                let cascade = target.request(background, || {
                    let device = device.clone();
                    move || {
                        let mut filters = [chain.second; 4];
                        filters[0] = chain.first;
                        let c = xrg_plans::graph::naga_ir::cascade_with_output(
                            &filters[..requested],
                            key.keep,
                            lanes.min(128),
                            bytes,
                            Self::library()?,
                            false,
                        )?;
                        Ok(Self::build(
                            &device,
                            &c.shader,
                            c.group,
                            &[("xrs_fused", c.bindings)],
                        ))
                    }
                });
                let valid = cascade.filter(|k| {
                    pyramid.levels[requested - 1]
                        .size
                        .iter()
                        .enumerate()
                        .all(|(i, n)| n.div_ceil(k.group[i]) <= self.max_groups)
                });
                if valid.is_none() {
                    if let Some(proposal) = rewrite.take() {
                        proposal.unavailable(target.get().is_some());
                        return None;
                    }
                    if target.get().is_none() {
                        return None;
                    }
                }
                valid
            } else {
                None
            };
            #[cfg(not(xrg_live))]
            let cascade: Option<&Kernel> = None;
            if let Some(k) = cascade {
                depth = requested;
                binding_slot = self.kernels.len() + (requested - 3) * 4 + variant;
                Some(k)
            } else {
                let target = &self.kernels[slot];
                let kernel = target.request(background, || {
                    let device = device.clone();
                    let program = Arc::clone(program);
                    move || {
                        let [a, b, tile] = program.bindings;
                        let split = [("xrs_first", a), ("xrs_second", b)];
                        let joined = [("xrs_fused", tile)];
                        Ok(Self::build(
                            &device,
                            &program.shader,
                            program.group,
                            if fused { &joined } else { &split },
                        ))
                    }
                });
                if kernel.is_none() {
                    let failed = matches!(target.get(), Some(None));
                    if let Some(p) = launch.take() {
                        p.unavailable(failed);
                    } else if let Some(p) = managed.take() {
                        p.unavailable(failed);
                    }
                    if !matches!(target.get(), Some(None)) {
                        defer(&mut self.selector, &mut self.shapes);
                    } else if let Some(t) = ticket {
                        if t & 1 == 1 {
                            self.shapes.complete(t >> 1, None);
                        } else {
                            self.selector.complete(t >> 1, None);
                        }
                    }
                    return None;
                }
                kernel
            }
        };
        // Never start a timestamp interval while waiting for a compiled artifact.
        if self.trace
            && let Some(t) = ticket
        {
            let id = t >> 1;
            if t & 1 == 1 {
                eprintln!(
                    "xrs-shape-measure ticket={id} key={key:?} group={:?}",
                    program.group
                );
            } else {
                eprintln!(
                    "xrs-measure ticket={id} key={key:?} seed={seed:?} path={:?}",
                    decision.path
                );
            }
        }
        #[cfg(xrg_live)]
        let graph_probe = rewrite.and_then(|p| {
            let count = if depth > 2 {
                1 + limit - depth
            } else {
                decision.path.passes() + limit - 2
            };
            p.arm(count)
        });
        #[cfg(not(xrg_live))]
        let graph_probe: Option<Probe> = None;
        let probe = if graph_probe.is_some() {
            graph_probe
        } else if let Some(p) = launch {
            p.arm(1)
        } else if let Some(p) = managed {
            p.arm(decision.path.passes())
        } else {
            ticket.and_then(|t| {
                let probe = self
                    .meter
                    .begin(device, self.period?, t, decision.path.passes());
                if probe.is_none() {
                    if t & 1 == 1 {
                        self.shapes.complete(t >> 1, None);
                    } else {
                        self.selector.complete(t >> 1, None);
                    }
                }
                probe
            })
        };
        let mut prefix = Prefix {
            compute: 0,
            depth: 1,
            blend_mask: plan.blend_mask,
            probe,
        };
        if depth == 2 && decision.path == Path::Raster {
            return Some(prefix);
        }
        let kernel = kernel?;
        let slot = binding_slot;
        prefix.depth = depth;
        let levels = &pyramid.levels[..prefix.depth];
        let groups = |level: &Level| -> [u32; 2] {
            std::array::from_fn(|i| level.size[i].div_ceil(kernel.group[i]))
        };
        let binding = &mut pyramid.tile_bindings[usize::from(fused)];

        let uniforms = settings.uniforms();
        if binding
            .as_ref()
            .is_none_or(|b| b.slot != slot || b.source != *source || b.uniforms != uniforms)
        {
            let mut bytes = Vec::with_capacity(32);
            for row in uniforms {
                append_floats(&mut bytes, row);
            }
            let options = buffer(
                device,
                "XRS highlights",
                &bytes,
                wgpu::BufferUsages::UNIFORM,
            );
            let groups = kernel
                .stages
                .iter()
                .enumerate()
                .map(|(i, (pipeline, mask))| {
                    let entries: Vec<_> = (0..5)
                        .filter(|bit| mask & (1u32 << bit) != 0)
                        .map(|binding| {
                            use wgpu::BindingResource::{Sampler, TextureView};
                            let resource = match binding {
                                0 => TextureView(if i == 0 { source } else { &levels[0].view }),
                                1 => Sampler(sampler),
                                2 => options.as_entire_binding(),
                                3 => TextureView(&levels[0].view),
                                _ => TextureView(&levels[prefix.depth - 1].view),
                            };
                            wgpu::BindGroupEntry { binding, resource }
                        })
                        .collect();
                    device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("XRS bloom inputs"),
                        layout: &pipeline.get_bind_group_layout(0),
                        entries: &entries,
                    })
                })
                .collect();
            *binding = Some(Bindings {
                source: source.clone(),
                uniforms,
                slot,
                groups,
            });
        }
        let bindings = binding.as_ref()?;
        for (i, (pipeline, _)) in kernel.stages.iter().enumerate() {
            let [x, y] = groups(&levels[if fused { prefix.depth - 1 } else { i }]);
            // A fused dispatch owns the extract and all reductions it
            // replaces. Reserve the original timestamps before deferral.
            const REDUCTIONS: [crate::rdg::PassKind; super::MAX_LEVELS - 1] =
                [crate::rdg::PassKind::BloomReduce; super::MAX_LEVELS - 1];
            let _stage = crate::viewport_gpu_timing::deferred::group(
                if i == 0 {
                    crate::rdg::PassKind::BloomExtract
                } else {
                    crate::rdg::PassKind::BloomReduce
                },
                if fused {
                    &REDUCTIONS[..prefix.depth - 1]
                } else {
                    &[]
                },
            );
            let mut pass = crate::viewport_gpu_timing::compute_pass(
                encoder,
                &wgpu::ComputePassDescriptor {
                    label: Some("XRS bloom"),
                    timestamp_writes: None,
                },
            );
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bindings.groups[i], &[]);
            pass.dispatch_workgroups(x, y, 1);
        }
        prefix.compute = kernel.stages.len();
        Some(prefix)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Bloom, DisplayLeases, HDR_FORMAT, attachment_view};
    use super::*;

    #[test]
    fn bloom_pyramid_uses_eligible_prefix_only() -> Result<(), Box<dyn std::error::Error>> {
        if !xrg_plans::graph::live_available() {
            return Ok(());
        }
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
        let (device, queue) =
            crate::rdg::ComputeModule::test_device(&adapter, wgpu::Features::empty())?;
        let leases = DisplayLeases::default();
        for mode in [Mode::Fused, Mode::Split, Mode::Auto, Mode::Profile] {
            let mut bloom = Bloom::new(&device, &queue);
            bloom.tiles = Tiles::new(&device, &queue, mode);
            assert!(bloom.tiles.as_ref().unwrap().period.is_none());
            for size in [[68, 36], [67, 35], [1920, 1080]] {
                let src = attachment_view(
                    &device,
                    size,
                    HDR_FORMAT,
                    1,
                    wgpu::TextureUsages::TEXTURE_BINDING,
                    "bloom test source",
                );
                let eligible = bloom.tiles.as_ref().is_some_and(|t| t.eligible(size));
                for (i, (mask, quality)) in [
                    (7, false),
                    (7, false),
                    (6, true),
                    (7, true),
                    (4, false),
                    (4, true),
                    (5, true),
                    (5, false),
                    (7, true),
                    (1, false),
                ]
                .into_iter()
                .enumerate()
                {
                    let mut settings = HighlightSettings::new(1., 3);
                    settings.mask = mask;
                    settings.quality = quality;
                    let mut enc = device.create_command_encoder(&Default::default());
                    let result = bloom
                        .render(&device, &mut enc, &src, size, settings, (&leases, None))
                        .unwrap();
                    let fused = eligible
                        && if matches!(mode, Mode::Auto | Mode::Profile) {
                            let key = Key {
                                size,
                                high: quality,
                                keep: mask & 1 != 0,
                                per_channel: false,
                            };
                            if mask == 1 {
                                false
                            } else {
                                let prof = bloom.tiles.as_ref().unwrap();
                                let p = prof.programs
                                    [usize::from(quality) * 2 + usize::from(key.keep)]
                                .get()
                                .unwrap()
                                .as_ref()
                                .unwrap();
                                let mut estimate =
                                    Estimate::prefix(Chain::bloom(quality, key.keep), p, size)
                                        .unwrap();
                                estimate.scores = prof
                                    .device_profile
                                    .bloom_scores(estimate.scores, p.shared_bytes);
                                estimate.best() == Path::Tile
                            }
                        } else {
                            mode == Mode::Fused
                        };
                    let expected = if mask == 1 {
                        1
                    } else if mode == Mode::Fused && matches!(mask, 4 | 5) && size == [1920, 1080] {
                        assert_eq!(
                            result.pixels,
                            240 * 135
                                + 480 * 270
                                + 960 * 540
                                + if mask == 5 { 960 * 540 } else { 0 }
                        );
                        3
                    } else if fused {
                        4
                    } else {
                        5
                    };
                    assert_eq!(result.passes, expected);
                    assert_eq!(
                        result.passes + result.tile_savings,
                        if mask == 1 { 1 } else { 5 }
                    );
                    assert_eq!(result.allocations, if i == 0 { 3 } else { 0 });
                    if mask != 1 && matches!(mode, Mode::Fused | Mode::Split) {
                        assert_eq!(
                            bloom
                                .pyramids
                                .front()
                                .unwrap()
                                .tile_bindings
                                .iter()
                                .any(Option::is_some),
                            eligible
                        );
                    }
                    queue.submit([enc.finish()]);
                }
            }
        }
        device.poll(wgpu::PollType::wait_indefinitely())?;
        Ok(())
    }

    #[cfg(all(xrg_live, not(target_arch = "wasm32")))]
    #[test]
    fn background_bloom_switches_only_when_ready() -> Result<(), Box<dyn std::error::Error>> {
        use std::time::{Duration, Instant};
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
        let (device, queue) =
            crate::rdg::ComputeModule::test_device(&adapter, wgpu::Features::empty())?;
        let size = [256, 128];
        let src = attachment_view(
            &device,
            size,
            HDR_FORMAT,
            1,
            wgpu::TextureUsages::TEXTURE_BINDING,
            "async source",
        );
        let leases = DisplayLeases::default();
        let reverse = std::env::var_os("XRACK_TEST_ASYNC_FIRST").is_some();
        for background in [reverse, !reverse] {
            let mut bloom = Bloom::new(&device, &queue);
            let mut tiles = Tiles::new(&device, &queue, Mode::Fused).ok_or("missing XRS")?;
            tiles.background = background;
            bloom.tiles = Some(tiles);
            let mut settings = HighlightSettings::new(1., 3);
            settings.mask = 5; // keep the first output, eliminate the second
            // Warm just the renderer attachments and ordinary raster pipelines.
            let mut enc = device.create_command_encoder(&Default::default());
            // Non-HDR input uses raster while still allocating storage-capable levels.
            let warm = attachment_view(
                &device,
                size,
                wgpu::TextureFormat::Rgba8Unorm,
                1,
                wgpu::TextureUsages::TEXTURE_BINDING,
                "warm raster",
            );
            assert_eq!(
                bloom
                    .render(&device, &mut enc, &warm, size, settings, (&leases, None))
                    .unwrap()
                    .passes,
                5
            );
            queue.submit([enc.finish()]);
            device.poll(wgpu::PollType::wait_indefinitely())?;
            let mut first = 0;
            let mut fallback = 0;
            let mut cached = Vec::new();
            let start = Instant::now();
            let mut ready = None;
            while cached.len() < 12 {
                assert!(
                    start.elapsed() < Duration::from_secs(20),
                    "compilation timed out"
                );
                let mut encoder = device.create_command_encoder(&Default::default());
                let begin = Instant::now();
                let result = bloom
                    .render(&device, &mut encoder, &src, size, settings, (&leases, None))
                    .unwrap();
                let cost = begin.elapsed().as_nanos();
                if first == 0 {
                    first = cost;
                }
                if ready.is_some() {
                    assert_eq!(result.allocations, 0);
                    assert_eq!(result.passes, 3);
                    cached.push(cost);
                } else if result.passes == 5 {
                    assert!(background);
                    fallback += 1;
                } else {
                    assert_eq!(result.passes, 3);
                    ready = Some(start.elapsed());
                    assert_eq!(result.pixels, 128 * 64 * 2 + 64 * 32 + 32 * 16);
                }
                queue.submit([encoder.finish()]);
                device.poll(wgpu::PollType::wait_indefinitely())?;
            }
            cached.sort_unstable();
            let tiles = bloom.tiles.as_ref().unwrap();
            assert_eq!(tiles.schedules.len(), 1);
            assert_eq!(
                tiles.cascades.iter().filter(|c| c.get().is_some()).count(),
                1
            );
            assert!(tiles.kernels.iter().all(|c| c.get().is_none()));
            println!(
                "background={background} first_ns={first} fallback_calls={fallback} ready_ns={} cached_ns={}",
                ready.unwrap().as_nanos(),
                (cached[5] + cached[6]) / 2
            );
        }
        Ok(())
    }

    #[test]
    fn adaptive_bloom_records_real_passes_without_extra_draws()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::frame::{
            viewport_commands::ViewportCommands, viewport_gpu_timing::ViewportGpuTimer,
        };
        if !xrg_plans::graph::live_available() {
            return Ok(());
        }
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
        if !adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return Ok(());
        }
        let (device, queue) =
            crate::rdg::ComputeModule::test_device(&adapter, wgpu::Features::TIMESTAMP_QUERY)?;
        let leases = DisplayLeases::default();
        let mut timer = ViewportGpuTimer::default();
        let commands = ViewportCommands::new(false);
        let mut bloom = Bloom::new(&device, &queue);
        bloom.tiles = Tiles::new(&device, &queue, Mode::Profile);
        if std::env::var("XRACK_XRG_COMPILE").as_deref() == Ok("async") {
            bloom.tiles.as_mut().unwrap().background = true;
        }
        let workloads: &[([u32; 2], bool)] =
            if std::env::var_os("XRACK_XRG_PROFILE_BENCH").is_some() {
                &[
                    ([256, 128], false),
                    ([1920, 1080], false),
                    ([1920, 1080], true),
                    ([3840, 2160], false),
                    ([3840, 2160], true),
                ]
            } else {
                &[([256, 128], false), ([512, 256], true)]
            };
        let mut qualities = [false; 2];
        for (i, &(size, high)) in workloads.iter().enumerate() {
            let use_viewport = i % 2 == 1;
            qualities[usize::from(high)] = true;
            let src = attachment_view(
                &device,
                size,
                HDR_FORMAT,
                1,
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                "adaptive HDR",
            );
            let mut data = Vec::with_capacity((size[0] * size[1] * 8) as usize);
            for n in 0..size[0] * size[1] {
                let v = n.wrapping_mul(2654435761);
                for bits in [v, v >> 8, v >> 16] {
                    data.extend((0x3000 + ((bits as u16) & 0x17ff)).to_le_bytes());
                }
                data.extend(0x3c00u16.to_le_bytes());
            }
            queue.write_texture(
                src.texture().as_image_copy(),
                &data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(size[0] * 8),
                    rows_per_image: Some(size[1]),
                },
                src.texture().size(),
            );
            let mut settings = HighlightSettings::new(1., 3);
            settings.quality = high;
            let key = Key {
                size,
                high: settings.quality,
                keep: true,
                per_channel: false,
            };
            let mut seen = [false; 2];
            let mut stable = 0;
            let started = std::time::Instant::now();
            let mut calibration_frames = 0;
            let mut fallback_frames = 0;
            for frame in 0u64.. {
                assert!(
                    started.elapsed() < std::time::Duration::from_secs(30),
                    "timed out waiting for adaptive bloom"
                );
                let known = bloom
                    .tiles
                    .as_ref()
                    .unwrap()
                    .reports
                    .iter()
                    .find(|r| r.key == key)
                    .map(|r| r.selected);
                let mut encoder = device.create_command_encoder(&Default::default());
                let viewport = if use_viewport {
                    timer.start_frame(Some(frame));
                    Some(timer.enter(&device, &[0], None, &[], &commands))
                } else {
                    None
                };
                let output = bloom
                    .render(&device, &mut encoder, &src, size, settings, (&leases, None))
                    .unwrap();
                drop(viewport);
                assert!(matches!(output.passes, 4 | 5));
                assert_eq!(output.passes + output.tile_savings, 5);
                seen[usize::from(output.passes == 4)] = true;
                let mut encoder = Some(encoder);
                timer.finish(&device, &mut encoder);
                queue.submit([encoder.unwrap().finish()]);
                // Simulate several submissions in flight. Waiting is confined to
                // this test harness, never the renderer or the adaptive chooser.
                if frame % 3 == 2 {
                    device.poll(wgpu::PollType::wait_indefinitely())?;
                }
                let _ = timer.poll(&device, &queue);
                let tiles = bloom.tiles.as_mut().unwrap();
                tiles.poll(&device);
                // A cold driver can spend hundreds of submissions compiling.
                // Count the same 128-call budget only after publication.
                if tiles.schedules.values().any(Slot::pending)
                    || tiles.programs.iter().any(Slot::pending)
                    || tiles.kernels.iter().any(Slot::pending)
                {
                    assert_eq!(output.passes, 5);
                    fallback_frames += 1;
                    continue;
                }
                calibration_frames += 1;
                assert!(calibration_frames <= 128, "calibration did not converge");
                if let Some(winner) = known {
                    // A following unmeasured frame must actually execute the
                    // winning schedule, with no extra draws or allocations.
                    assert_eq!(output.passes, if winner == Path::Tile { 4 } else { 5 });
                    assert_eq!(output.allocations, 0);
                    stable += 1;
                    if stable == 4 {
                        break;
                    }
                    continue;
                }
                if let Some(r) = tiles.reports.iter().find(|r| r.key == key) {
                    assert!(r.medians_ns.iter().all(|&t| t > 0));
                    assert_eq!(tiles.selector.winner(key), Some(r.selected));
                    println!(
                        "profile device={} viewport={} completed_at={} fallback={fallback_frames} {r:?}",
                        device.adapter_info().name,
                        use_viewport,
                        frame
                    );
                }
            }
            assert_eq!(stable, 4);
            assert!(seen.into_iter().all(|v| v));
            let tiles = bloom.tiles.as_ref().unwrap();
            assert!(tiles.reports.iter().any(|r| r.key == key));
            assert_eq!(tiles.schedules.len(), 1);
            #[cfg(xrg_live)]
            for program in tiles
                .programs
                .iter()
                .filter_map(|slot| slot.get().and_then(Option::as_ref))
            {
                assert_eq!(program.shader.entry_points.len(), 3);
            }
            assert_eq!(
                tiles.kernels.iter().filter(|k| k.get().is_some()).count(),
                2 * qualities.iter().filter(|v| **v).count()
            );

            if std::env::var_os("XRACK_XRG_PROFILE_BENCH").is_some() {
                // Fresh samples, excluded from selection. Alternate the order
                // of the static and calibrated policies on identical inputs.
                let report = *tiles.reports.iter().find(|r| r.key == key).unwrap();
                let mut check = Meter::default();
                let mut times = [[0u64; 2]; 12];
                for (round, pair) in times.iter_mut().enumerate() {
                    for which in [round % 2, 1 - round % 2] {
                        let (mode, path) = if which == 0 {
                            (Mode::Auto, report.previous)
                        } else {
                            (Mode::Profile, report.selected)
                        };
                        bloom.tiles.as_mut().unwrap().mode = mode;
                        let mut enc = device.create_command_encoder(&Default::default());
                        let probe = check
                            .begin(
                                &device,
                                queue.get_timestamp_period(),
                                which as u64,
                                path.passes(),
                            )
                            .unwrap();
                        let output = bloom
                            .render(&device, &mut enc, &src, size, settings, (&leases, None))
                            .unwrap();
                        assert_eq!(output.passes, if path == Path::Tile { 4 } else { 5 });
                        probe.finish(&mut enc);
                        queue.submit([enc.finish()]);
                        device.poll(wgpu::PollType::wait_indefinitely())?;
                        check.poll(&device, |id, ns| {
                            assert_eq!(id, which as u64);
                            pair[which] = ns.unwrap();
                        });
                    }
                    assert!(pair.iter().all(|v| *v > 0));
                    println!(
                        "holdout,{},{},{high},{round},{:?},{:?},{},{}",
                        size[0], size[1], report.previous, report.selected, pair[0], pair[1]
                    );
                }
                bloom.tiles.as_mut().unwrap().mode = Mode::Profile;
                assert_eq!(
                    bloom.tiles.as_ref().unwrap().selector.winner(key),
                    Some(report.selected)
                );
            }
        }
        device.poll(wgpu::PollType::wait_indefinitely())?;
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn tune_and_restore_workgroups() -> Result<(), Box<dyn std::error::Error>> {
        if !xrg_plans::graph::live_available() {
            return Ok(());
        }
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
        if !adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return Ok(());
        }
        let (device, queue) =
            crate::rdg::ComputeModule::test_device(&adapter, wgpu::Features::TIMESTAMP_QUERY)?;
        let tmp = tempfile::tempdir()?;
        let dir = std::env::var_os("XRACK_TEST_PROFILE_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| tmp.path().to_owned());
        let natural = std::env::var_os("XRACK_TEST_TUNE_NATURAL").is_some();
        let phases: &[bool] = match std::env::var("XRACK_TEST_PROFILE_PHASE").as_deref() {
            Ok("write") => &[false],
            Ok("read") => &[true],
            _ => &[false, true],
        };
        let size = [256, 128];
        let key = Key {
            size,
            high: true,
            keep: true,
            per_channel: false,
        };
        let mut settings = HighlightSettings::new(1., 3);
        settings.quality = true;
        let leases = DisplayLeases::default();
        let src = attachment_view(
            &device,
            size,
            HDR_FORMAT,
            1,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            "tuning source",
        );
        let data: Vec<_> = (0..size[0] * size[1])
            .flat_map(|i| {
                let pixel = i.wrapping_mul(2654435761);
                [0, 7, 15, 19]
                    .map(|shift| 0x3000u16 + (((pixel >> shift) & 0x17ffu32) as u16))
                    .into_iter()
                    .flat_map(u16::to_le_bytes)
            })
            .collect();
        queue.write_texture(
            src.texture().as_image_copy(),
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size[0] * 8),
                rows_per_image: Some(size[1]),
            },
            src.texture().size(),
        );
        let mut measured = None;
        for &restore in phases {
            let mut bloom = Bloom::new(&device, &queue);
            let mut tiles = Tiles::new(&device, &queue, Mode::Tune).unwrap();
            if !tiles.tuning {
                return Ok(());
            }
            tiles.cache = Cache::open(dir.clone(), &device, true);
            cache::drain();
            assert!(tiles.cache.as_mut().unwrap().ready());
            // Isolate group search from the path race on a device whose
            // fastest path might otherwise be raster or split.
            if !restore && !natural {
                assert!(tiles.selector.restore(key, Path::Tile, 1_000_000_000));
            }
            bloom.tiles = Some(tiles);
            let mut done = false;
            for frame in 0..72 {
                let mut enc = device.create_command_encoder(&Default::default());
                let output = bloom
                    .render(&device, &mut enc, &src, size, settings, (&leases, None))
                    .unwrap();
                if !natural {
                    assert_eq!(output.passes, 4);
                }
                queue.submit([enc.finish()]);
                device.poll(wgpu::PollType::wait_indefinitely())?;
                let tiles = bloom.tiles.as_mut().unwrap();
                tiles.poll(&device);
                if natural
                    && let Some((path, ns)) = tiles.selector.stable(key)
                    && path != Path::Tile
                {
                    println!("path restore={restore} frame={frame} winner={path:?} time_ns={ns}");
                    if restore {
                        assert_eq!(frame, 0);
                    }
                    done = true;
                    break;
                }
                if let Some((shape, ns)) = tiles.shapes.stable(key) {
                    let variants = tiles.kernels.iter().filter(|p| p.get().is_some()).count();
                    println!(
                        "workgroup restore={restore} frame={frame} winner={shape:?} time_ns={ns} variants={variants}"
                    );
                    assert_eq!(
                        variants,
                        if restore {
                            1
                        } else if natural {
                            4
                        } else {
                            3
                        }
                    );
                    if restore {
                        assert_eq!(frame, 0);
                        if let Some(expected) = measured {
                            assert_eq!(expected, (shape, ns));
                        }
                    } else {
                        measured = Some((shape, ns));
                    }
                    assert_eq!(tiles.selector.winner(key), Some(Path::Tile));
                    done = true;
                    break;
                }
                assert!(
                    !restore,
                    "a verified cached choice should be available immediately"
                );
            }
            assert!(done);
            cache::drain();
        }
        Ok(())
    }
}
