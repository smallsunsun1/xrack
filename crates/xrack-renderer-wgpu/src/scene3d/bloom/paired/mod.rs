//! Share the HDR footprint across two different highlight functions. The
//! original filters still own all arithmetic, including odd-size sampling.
use super::*;
use crate::rdg::{FragmentGraph, FusedFragment};
use crate::scene3d::screen_lighting::Released;
use crate::specialization::{Family, Stage};
use std::sync::OnceLock;
mod layout;
use layout::{Key, Layout, Mode, Op};

pub(super) fn description() -> Result<FragmentGraph, String> {
    let mut g = FragmentGraph::default();
    let enabled = g.call("highlight_active", &[])?;
    let coords = [g.position(), g.uv()];
    for name in ["bloom_color", "flare_color"] {
        let samples = g.call("highlight_samples", &coords)?;
        let color = g.call(name, &[samples])?;
        g.output(enabled, color)?;
    }
    Ok(g)
}

fn generate() -> Result<FusedFragment, String> {
    let library = concat!(
        include_str!("../../bloom.wgsl"),
        r#"
@group(0) @binding(3) var<uniform> flare_options: HighlightOptions;
fn highlight_active() -> bool { return true; }
fn flare_color(s: HighlightSamples) -> vec4f {
    return highlight_average(s, flare_options);
}
"#
    );
    let g = description()?;
    let mut main = g.compile(library, "extract_pair", 2)?;
    main.source
        .push_str("\n@group(0) @binding(4) var flare_source: texture_2d<f32>;\n");
    for op in Op::ALL {
        let pair = FragmentGraph::pair_filter(
            &main.source,
            op.paired(),
            &format!("{}_filter", op.entry()),
            ["source", "flare_source"],
        )?;
        main.source = pair.source;
        main.interface = pair.interface;
        main.used_mlir &= pair.used_mlir;
    }
    Ok(main)
}

fn shader() -> Option<&'static FusedFragment> {
    static MODULE: OnceLock<Option<FusedFragment>> = OnceLock::new();
    MODULE
        .get_or_init(|| match generate() {
            Ok(v) => Some(v),
            Err(error) => {
                tracing::debug!(%error, "unable to fuse bloom and flare samples");
                None
            }
        })
        .as_ref()
}

/// Only layout facts belong to the lighting key. Changes to thresholds
/// update uniforms and do not rebuild the graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::scene3d) struct HighlightPair {
    masks: [u8; 2],
    high: [bool; 2],
}
impl HighlightPair {
    pub fn new(settings: [HighlightSettings; 2]) -> Self {
        Self {
            masks: settings.map(|v| v.mask),
            high: settings.map(|v| v.quality),
        }
    }
    fn key(self, size: [u32; 2]) -> Key {
        Key {
            size,
            masks: self.masks,
            high: self.high,
        }
    }
    pub fn prepare(
        self,
        size: [u32; 2],
        retained: bool,
        graph: &crate::rdg::FrameGraph,
        plan: &crate::rdg::Plan,
        output: crate::rdg::Resource,
    ) -> Option<HighlightPlans> {
        let key = self.key(size);
        let depth = key.max_pairs(extra_budget());
        let module = shader()?;
        let mut modes = alternatives(depth).to_vec();
        modes.dedup();
        #[cfg(test)]
        {
            let forced = Mode::paired(super::TEST_PAIRS.get().min(depth));
            if !modes.contains(&forced) {
                modes.push(forced);
            }
        }
        // Do not open a timing ticket or compile a GPU pipeline here.
        // The existing controller selects a prepared alternative at execution.
        let mut variants = Vec::new();
        for mode in modes {
            let Ok(layout) = Layout::build(&module.interface, key, mode) else {
                continue;
            };
            match layout.connect((graph, plan), output, retained) {
                Ok(link) => variants.push((layout, link)),
                Err(error) => tracing::debug!(%error,"keeping separate highlight allocations"),
            }
        }
        (!variants.is_empty()).then_some(HighlightPlans { retained, variants })
    }
}

pub(in crate::scene3d) struct HighlightPlans {
    retained: bool,
    variants: Vec<(Layout, crate::rdg::Handoff)>,
}
impl HighlightPlans {
    pub fn len(&self) -> usize {
        self.variants.len()
    }
    fn find(&self, key: Key, mode: Mode, retained: bool) -> Option<&(Layout, crate::rdg::Handoff)> {
        if self.retained != retained {
            return None;
        }
        self.variants
            .iter()
            .find(|(layout, _)| layout.key == key && layout.mode == mode)
    }
}

struct Inputs {
    source: wgpu::TextureView,
    settings: [[[f32; 4]; 2]; 2],
    shared: wgpu::BindGroup,
    separate: [wgpu::BindGroup; 2],
}

struct Image {
    borrowed: bool,
    view: wgpu::TextureView,
    bindings: [Option<wgpu::BindGroup>; 4],
    paired: [Option<(wgpu::TextureView, wgpu::BindGroup)>; 4],
}

#[derive(Default)]
struct Pool {
    images: Vec<Image>,
    idle: u8,
    // A display may still own last frame's two half-resolution images.
    spare: [Option<Image>; 2],
}
impl Pool {
    fn prepare(
        &mut self,
        device: &wgpu::Device,
        layout: &Layout,
        leases: &DisplayLeases,
        linked: Option<(&Released<'_>, &crate::rdg::Handoff)>,
        retained: bool,
    ) -> [u64; 2] {
        let mut allocations = [0; 2];
        // Buffered display frames retain heads; scratch levels can still
        // reuse private storage released by the preceding screen composite.
        let mut shared: [Option<&wgpu::TextureView>; 2 * MAX_LEVELS] = [None; 2 * MAX_LEVELS];
        if let Some((previous, link)) = linked {
            crate::rdg::observe("view resources", &link.plan);
            for (i, slot) in shared.iter_mut().enumerate().take(layout.slots.len()) {
                *slot = link.previous_slot(i).and_then(|j| previous.texture(j));
            }
        }
        let mut changed = false;
        // During calibration the same mips move between slots. Reorder
        // the existing views, keeping alternatives warm for a few draws.
        if self.images.len() > layout.slots.len() {
            self.idle += 1;
        } else {
            self.idle = 0;
        }
        for (i, &(size, branch)) in layout.slots.iter().enumerate() {
            let head = layout.heads[branch] == i;
            if let Some(view) = shared[i].filter(|v| !leases.contains(v) && (!head || !retained)) {
                if self.images.get(i).is_some_and(|v| v.view == *view) {
                    continue;
                }
                let image = Image {
                    borrowed: true,
                    view: view.clone(),
                    bindings: Default::default(),
                    paired: Default::default(),
                };
                if let Some(slot) = self.images.get_mut(i) {
                    *slot = image;
                } else {
                    self.images.push(image);
                }
                changed = true;
                continue;
            }
            let available = |img: &Image| {
                let t = img.view.texture();
                !img.borrowed && size == [t.width(), t.height()] && !leases.contains(&img.view)
            };
            if self.images.get(i).is_some_and(available) {
                continue;
            }
            if i < self.images.len()
                && let Some(j) = self.images[i + 1..].iter().position(available)
            {
                self.images.swap(i, i + 1 + j);
                continue;
            }
            let image = if head && self.spare[branch].as_ref().is_some_and(available) {
                self.spare[branch].take()
            } else {
                None
            }
            .unwrap_or_else(|| {
                allocations[branch] += 1;
                Image {
                    borrowed: false,
                    view: attachment_view(
                        device,
                        size,
                        HDR_FORMAT,
                        1,
                        wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                        "XRack bloom graph",
                    ),
                    bindings: Default::default(),
                    paired: Default::default(),
                }
            });
            if let Some(current) = self.images.get_mut(i) {
                let old = std::mem::replace(current, image);
                if head && leases.contains(&old.view) {
                    self.spare[branch] = Some(old);
                }
            } else {
                self.images.push(image);
            }
        }
        if self.idle >= 8 || allocations != [0, 0] || changed {
            self.images.truncate(layout.slots.len());
            self.idle = 0;
            for image in &mut self.images {
                image.paired = Default::default();
            }
        }
        allocations
    }
}

pub(super) struct Program {
    extract: Filter,
    module: wgpu::ShaderModule,
    paired: [Option<Filter>; 4],
    #[cfg(all(xrg_bindings, not(target_arch = "wasm32")))]
    warm: [crate::scene3d::xrs_compile::Slot<Filter>; 4],
    inputs: Option<Inputs>,
    layouts: VecDeque<Layout>,
    pool: Pool,
}

impl Program {
    fn new(device: &wgpu::Device, module: &FusedFragment) -> Self {
        let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("XRack bloom + flare samples"),
            source: wgpu::ShaderSource::Wgsl(module.source.as_str().into()),
        });
        Self {
            extract: Filter::pipeline(
                device,
                &shader,
                "extract_pair",
                false,
                "XRack bloom + flare extraction",
                2,
            ),
            module: shader,
            paired: Default::default(),
            #[cfg(all(xrg_bindings, not(target_arch = "wasm32")))]
            warm: Default::default(),
            inputs: None,
            layouts: VecDeque::new(),
            pool: Pool::default(),
        }
    }

    #[cfg(all(xrg_bindings, not(target_arch = "wasm32")))]
    fn prepare_mips(&mut self, device: &wgpu::Device, key: Key) -> bool {
        let levels = key.max_pairs(extra_budget());
        if levels == 0 || !crate::scene3d::xrs_compile::prewarm() {
            return true;
        }
        let mut ready = true;
        let load_mask = (1u8 << levels) - 1;
        for op in Op::ALL {
            let required = match op {
                Op::Reduce => !key.high[0],
                Op::High => key.high[0],
                Op::Blend => key.masks[0] & load_mask != 0,
                Op::Replace => key.masks[0] & load_mask != load_mask,
            };
            if !required || self.paired[op as usize].is_some() {
                continue;
            }
            let slot = &self.warm[op as usize];
            let value = slot.request(true, || {
                let d = device.clone();
                let module = self.module.clone();
                move || {
                    Ok(Filter::pipeline(
                        &d,
                        &module,
                        op.paired(),
                        op == Op::Blend,
                        "XRack bloom + flare filter",
                        2,
                    ))
                }
            });
            if let Some(f) = value {
                self.paired[op as usize] = Some(f.clone());
                crate::rdg::event(
                    || serde_json::json!({"type":"prewarm","program":op.paired(),"state":"ready"}),
                );
            } else {
                ready = false;
                crate::rdg::event(
                    || serde_json::json!({"type":"prewarm","program":op.paired(),"state":if slot.get().is_some(){"failed"}else{"pending"}}),
                );
            }
        }
        ready
    }

    fn inputs(
        &mut self,
        device: &wgpu::Device,
        source: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        split: &Filter,
        settings: [[[f32; 4]; 2]; 2],
    ) {
        if self
            .inputs
            .as_ref()
            .is_some_and(|v| v.source == *source && v.settings == settings)
        {
            return;
        }
        let buffers = settings.map(|rows| {
            let mut bytes = Vec::with_capacity(32);
            for row in rows {
                append_floats(&mut bytes, row);
            }
            buffer(
                device,
                "XRack highlight parameters",
                &bytes,
                wgpu::BufferUsages::UNIFORM,
            )
        });
        self.inputs = Some(Inputs {
            source: source.clone(),
            settings,
            shared: self
                .extract
                .bind_inputs(device, source, sampler, &buffers.each_ref()),
            separate: buffers
                .each_ref()
                .map(|v| split.bind(device, source, sampler, Some(v))),
        });
    }
}

fn extra_budget() -> u64 {
    static BUDGET: OnceLock<u64> = OnceLock::new();
    *BUDGET.get_or_init(|| {
        std::env::var("XRACK_RDG_HIGHLIGHT_EXTRA_BYTES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(8 << 20)
    })
}

fn alternatives(depth: usize) -> [Mode; 3] {
    match depth {
        0 => [Mode::paired(0), Mode::SPLIT, Mode::SPLIT],
        1 => [Mode::paired(1), Mode::paired(0), Mode::paired(0)],
        _ => [Mode::paired(depth), Mode::paired(0), Mode::paired(1)],
    }
}

fn choose(
    key: Key,
    channels: [bool; 2],
    forced: Option<bool>,
) -> (Mode, Option<crate::viewport_gpu_timing::profile::Probe>) {
    let depth = key.max_pairs(extra_budget());
    if let Some(share) = forced {
        #[cfg(test)]
        let depth = super::TEST_PAIRS.get().min(depth);
        return (
            if share {
                Mode::paired(depth)
            } else {
                Mode::SPLIT
            },
            None,
        );
    }
    let candidates = alternatives(depth);
    let name = if depth == 0 { "one MRT" } else { "paired mips" };
    let mut family = Family::new(
        "HDR sample sharing",
        3,
        (name, candidates[0]),
        (
            if depth == 0 {
                "two draws"
            } else {
                "extract only"
            },
            candidates[1],
        ),
    );
    if depth > 1 {
        family = family.with_third(("outer mip", candidates[2]));
    }
    let choice = family.measure_stage(
        Stage::Highlights,
        key.size,
        (key, channels, depth),
        candidates.map(|mode| key.count(mode)),
    );
    match choice {
        Some(selection) => (selection.value, selection.probe),
        None => (candidates[0], None),
    }
}

impl Bloom {
    pub(super) fn paired(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        size: [u32; 2],
        settings: [HighlightSettings; 2],
        leases: &DisplayLeases,
        lighting: Option<&Released<'_>>,
        retained: bool,
    ) -> Option<[BloomOutput; 2]> {
        #[cfg(test)]
        if self.force_shared == Some(false) {
            return None;
        }
        let texture = source.texture();
        if !crate::rdg::adaptive()
            || settings[0].uniforms() == settings[1].uniforms()
            || texture.format() != HDR_FORMAT
            || texture.sample_count() != 1
            || texture.mip_level_count() != 1
            || size != [texture.width(), texture.height()]
            || device.limits().max_color_attachments < 2
            || device.limits().max_color_attachment_bytes_per_sample < 16
        {
            return None;
        }
        // A caller explicitly requesting the XRS tile implementation owns
        // the prefix. Never collect a second timing ticket for its passes.
        #[cfg(xrg_bindings)]
        {
            static EXPLICIT: OnceLock<bool> = OnceLock::new();
            if *EXPLICIT.get_or_init(|| std::env::var_os("XRACK_XRG_BLOOM").is_some())
                && self
                    .tiles
                    .as_ref()
                    .is_some_and(|tiles| tiles.eligible(size))
            {
                return None;
            }
        }
        let module = shader()?;
        let key = HighlightPair::new(settings).key(size);
        let program = self
            .paired
            .get_or_insert_with(|| Program::new(device, module));
        program.inputs(
            device,
            source,
            &self.sampler,
            &self.extract,
            settings.map(HighlightSettings::uniforms),
        );
        #[cfg(test)]
        let forced = self.force_shared;
        #[cfg(not(test))]
        let forced: Option<bool> = None;
        #[cfg(all(xrg_bindings, not(target_arch = "wasm32")))]
        let ready = forced.is_some() || program.prepare_mips(device, key);
        #[cfg(not(all(xrg_bindings, not(target_arch = "wasm32"))))]
        let ready = true;
        let inputs = program.inputs.as_ref()?;
        let (mode, probe) = if ready {
            choose(key, settings.map(|v| v.per_channel), forced)
        } else {
            (Mode::paired(0), None)
        };
        let fused = mode.fused;
        let (layout, linked) = if let Some(previous) = lighting
            && let Some((layout, link)) = previous
                .highlights
                .and_then(|p| p.find(key, mode, retained))
        {
            (layout, Some((previous, link)))
        } else {
            let idx = if let Some(i) = program
                .layouts
                .iter()
                .position(|v| v.key == key && v.mode == mode)
            {
                i
            } else {
                let layout = Layout::build(&module.interface, key, mode)
                    .map_err(|error| tracing::debug!(%error,"unsupported highlight graph"))
                    .ok()?;
                program.layouts.truncate(7);
                program.layouts.push_front(layout);
                0
            };
            (&program.layouts[idx], None)
        };
        crate::rdg::observe("bloom and flare", &layout.plan);
        crate::rdg::event(|| {
            serde_json::json!({"type":"fusion","name":"HDR highlights","before":key.count(Mode::SPLIT),
            "after":layout.plan.passes.len(),"shared_levels":mode.pairs,"mlir":module.used_mlir,"removed_expressions":module.eliminated})
        });
        let allocations = program
            .pool
            .prepare(device, layout, leases, linked, retained);
        let images = &mut program.pool.images;
        let targets = layout.heads.map(|i| images[i].view.clone());
        if fused {
            crate::rdg::sample_images([source]);
            program
                .extract
                .draw_targets(encoder, targets.each_ref(), &inputs.shared);
        } else {
            for (view, binding) in targets.iter().zip(&inputs.separate) {
                crate::rdg::sample_images([source]);
                self.extract.draw(encoder, view, binding);
            }
        }
        for step in &layout.steps {
            if let Some((b, y)) = step.second {
                let filter = program.paired[step.op as usize].get_or_insert_with(|| {
                    Filter::pipeline(
                        device,
                        &program.module,
                        step.op.paired(),
                        step.op == Op::Blend,
                        "XRack bloom + flare filter",
                        2,
                    )
                });
                let Ok([left, right, first, second]) =
                    images.get_disjoint_mut([step.input, b, step.target, y])
                else {
                    unreachable!("validated MRT pass has four distinct images")
                };
                let slot = &mut left.paired[step.op as usize];
                if slot.as_ref().is_none_or(|(v, _)| v != &right.view) {
                    let entries = [
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&left.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::TextureView(&right.view),
                        },
                    ];
                    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("XRack paired mip inputs"),
                        layout: &filter.layout,
                        entries: &entries,
                    });
                    *slot = Some((right.view.clone(), group));
                }
                let Some((_, bg)) = slot else {
                    unreachable!("paired input initialized above")
                };
                crate::rdg::sample_images([&left.view, &right.view]);
                filter.draw_targets(encoder, [&first.view, &second.view], bg);
                continue;
            }
            let filter = match step.op {
                Op::Reduce => &self.reduce,
                Op::High => self.reduce_high.get_or_insert_with(|| {
                    Filter::new(
                        device,
                        &self.shader,
                        "reduce_high",
                        false,
                        "XRack 3D bloom filter",
                    )
                }),
                Op::Blend => &self.expand,
                Op::Replace => self.replace.get_or_insert_with(|| {
                    Filter::new(
                        device,
                        &self.shader,
                        "expand_only",
                        false,
                        "XRack 3D bloom filter",
                    )
                }),
            };
            let Ok([src, dst]) = images.get_disjoint_mut([step.input, step.target]) else {
                unreachable!("validated highlight pass must use distinct live slots");
            };
            let binding = src.bindings[step.op as usize]
                .get_or_insert_with(|| filter.bind(device, &src.view, &self.sampler, None));
            crate::rdg::sample_images([&src.view]);
            filter.draw(encoder, &dst.view, binding);
        }
        if let Some(probe) = probe {
            probe.finish(encoder);
        }
        let output = |i: usize, view| BloomOutput {
            view,
            shared: fused,
            passes: layout.passes[i],
            tile_savings: 0,
            pixels: layout.pixels[i],
            allocations: allocations[i],
        };
        let [glow, flare] = targets;
        Some([output(0, glow), output(1, flare)])
    }
}
