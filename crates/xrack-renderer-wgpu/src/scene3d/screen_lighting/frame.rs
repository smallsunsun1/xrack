//! Resource versions for opaque lighting. Reflection builds the read set
//! and the bind group from the same entry point. The compiled plan owns the
//! pass order and transient slots, including reuse after denoising.
use super::super::display_graph::{Display, Placement};
use super::*;
use crate::rdg::{FrameGraph, Kind, Plan, Resource, ShaderInterface};
use std::collections::VecDeque;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Key {
    pub size: [u32; 2],
    pub ssr: Option<[u32; 2]>,
    pub gi: Option<[u32; 2]>,
    pub layout: IndirectLayout,
    pub samples: SampleCount,
    pub format: wgpu::TextureFormat,
    pub depth: wgpu::TextureFormat,
    pub bounce: bool,
    pub combined: bool,
    pub diffuse_first: bool,
    pub composite: &'static str,
    pub resolve: bool,
}

struct Draw {
    id: crate::rdg::PassId,
    entry: &'static str,
    // A missing slot is an imported view or buffer.
    inputs: Vec<(u32, Option<usize>)>,
    outputs: Vec<usize>,
}
pub(super) struct Layout {
    key: Key,
    forward: Option<Resource>,
    #[cfg(not(target_family = "wasm"))]
    prefix: crate::rdg::FrozenScene,
    request: Option<Display>,
    highlights: Option<super::super::bloom::HighlightPlans>,
    plan: Plan,
    draws: Vec<Draw>,
    lighting_slots: usize,
    display: Option<Placement>,
}
struct Builder<'a> {
    graph: FrameGraph,
    start: usize,
    interface: &'a ShaderInterface,
    imports: [Option<Resource>; 12],
    passes: Vec<(&'static str, Vec<(u32, Resource)>, Vec<Resource>)>,
}
impl Builder<'_> {
    fn add(
        &mut self,
        entry: &'static str,
        inputs: &[(usize, Resource)],
        targets: &[Resource],
        load: bool,
    ) -> Result<(), String> {
        let shader = self.interface.entry(entry)?;
        let mut ids = self.imports;
        for &(binding, r) in inputs {
            ids[binding] = Some(r);
        }
        let mut reads = Vec::new();
        let colors = targets.iter().map(|&id| (id, load)).collect::<Vec<_>>();
        let index = self.graph.reflected(
            entry,
            shader,
            |b| {
                if b.group != 0 {
                    return None;
                }
                let id = ids.get(b.binding as usize).copied().flatten()?;
                reads.push((b.binding, id));
                Some(id)
            },
            &colors,
            false,
        )?;
        assert_eq!(index, self.start + self.passes.len());
        self.passes.push((entry, reads, targets.to_vec()));
        Ok(())
    }
}

fn trace(g: &mut FrameGraph, size: [u32; 2], name: &str) -> [Resource; 2] {
    let kind = Kind::Image {
        size,
        format: HDR_FORMAT,
        layers: 1,
        mips: 1,
    };
    [
        g.resource(name, kind, false),
        g.resource(format!("{name} guide"), kind, false),
    ]
}

impl Layout {
    fn build(
        key: Key,
        interface: &ShaderInterface,
        display: Option<Display>,
        prefix: Option<&super::forward::Producers>,
    ) -> Result<Self, String> {
        let mut graph = prefix.map(|p| p.graph.clone()).unwrap_or_default();
        let start = prefix.map_or(0, |p| p.plan.passes.len());
        let forward = prefix.and_then(|p| p.attachments);
        let size = key.size;
        let samples = key.samples.get();
        let mut imports = [None; 12];
        imports[0] = Some(graph.resource(
            "screen parameters",
            Kind::Buffer {
                bytes: (screen_depth::UNIFORM_BYTES + 80) as u64,
            },
            true,
        ));
        let image = |format, samples| Kind::Attachment {
            size,
            format,
            samples,
        };
        if let Some(attachments) = forward {
            for (slot, id) in imports[1..=5].iter_mut().zip(attachments) {
                *slot = Some(id);
            }
        } else {
            imports[1] = Some(graph.resource("opaque radiance", image(HDR_FORMAT, 1), true));
            imports[2] = Some(graph.resource("opaque depth", image(key.depth, samples), true));
            let formats = surface_formats(samples > 1, key.layout);
            for (i, name) in ["surface", "factors", "probe"].into_iter().enumerate() {
                imports[i + 3] = Some(graph.resource(name, image(formats[i + 1], samples), true));
            }
        }
        if samples > 1 {
            imports[7] = Some(graph.resource(
                "depth snapshot",
                Kind::Buffer {
                    bytes: u64::from(size[0]) * u64::from(size[1]) * 4,
                },
                true,
            ));
        }
        let mut b = Builder {
            start,
            graph,
            interface,
            imports,
            passes: Vec::new(),
        };
        let reflected = key.ssr.map(|size| trace(&mut b.graph, size, "SSR"));
        let indirect = key.gi.map(|size| trace(&mut b.graph, size, "GI"));
        if key.combined {
            let [a, c] = reflected.ok_or("missing specular trace")?;
            let [x, y] = indirect.ok_or("missing GI trace")?;
            if key.ssr != key.gi || key.layout != IndirectLayout::Full {
                return Err("incompatible receiver grids".into());
            }
            b.add("trace_shared", &[], &[a, c, x, y], false)?;
        } else if !key.diffuse_first
            && let Some(pair) = reflected
        {
            b.add("trace", &[], &pair, false)?;
        }
        let mut final_inputs = Vec::new();
        if let Some([raw, guide]) = indirect {
            if !key.combined {
                b.add("trace_indirect", &[], &[raw, guide], false)?;
            }
            let kind = Kind::Image {
                size: key.gi.ok_or("GI trace has no extent")?,
                format: HDR_FORMAT,
                mips: 1,
                layers: 1,
            };
            let filtered = b.graph.resource("GI filtered", kind, false);
            b.add(
                "denoise_indirect",
                &[(9, raw), (10, guide)],
                &[filtered],
                false,
            )?;
            let second = if key.bounce {
                let out = b.graph.resource("GI second bounce", kind, false);
                b.add(
                    "simulate_bounce",
                    &[(9, filtered), (10, guide)],
                    &[out],
                    false,
                )?;
                out
            } else {
                filtered
            };
            final_inputs.extend([(9, filtered), (10, guide), (11, second)]);
            if reflected.is_none() {
                final_inputs.extend([(6, filtered), (8, guide)]);
            }
        }
        if let Some([light, guide]) = reflected {
            if !key.combined && key.diffuse_first {
                b.add("trace", &[], &[light, guide], false)?;
            }
            final_inputs.extend([(6, light), (8, guide)]);
        }
        let target = b
            .graph
            .resource("lit viewport", image(key.format, samples), true);
        b.add(key.composite, &final_inputs, &[target], samples > 1)?;
        let output = if key.resolve {
            let resolved = b
                .graph
                .resource("lighting resolve", image(key.format, 1), true);
            b.graph
                .resolve_color(start + b.passes.len() - 1, target, resolved)?;
            resolved
        } else {
            target
        };
        // Declare all consumers while every attachment is still virtual.
        let request = display;
        let radiance = b.imports[1].ok_or("missing opaque radiance")?;
        let targets = display
            .filter(|d| d.pair.is_none())
            .map(|d| d.append(&mut b.graph, output, radiance, key.size))
            .transpose()?;
        let mut plan = b
            .graph
            .compile_recording("screen lighting and display", &[])?;
        let mut draws = Vec::new();
        let mut lighting_slots = 0;
        for p in plan
            .passes
            .iter()
            .filter(|p| (start..start + b.passes.len()).contains(&p.index))
        {
            let (entry, reads, targets) = &b.passes[p.index - start];
            let slot = |id| plan.lifetime(id).and_then(|r| r.slot);
            let inputs = reads.iter().map(|&(n, r)| (n, slot(r))).collect();
            let outputs: Vec<_> = targets.iter().filter_map(|&id| slot(id)).collect();
            for &index in &outputs {
                lighting_slots = lighting_slots.max(index + 1);
            }
            draws.push(Draw {
                id: b.graph.screen_pass(p.index),
                entry,
                inputs,
                outputs,
            });
        }
        if draws.last().is_none_or(|v| v.entry != key.composite) {
            return Err("missing composite".into());
        }
        #[cfg(not(target_family = "wasm"))]
        let bloom = targets.as_ref().and_then(|v| v.bloom_output());
        let display = targets
            .map(|targets| targets.place(&plan, lighting_slots))
            .transpose()?;
        if let Some(layout) = &display {
            plan.baseline_bytes = plan
                .allocated_bytes
                .checked_add(layout.saved)
                .ok_or("display allocation overflow")?;
        }
        let highlights = request.and_then(|d| {
            d.pair?
                .prepare(key.size, d.retained, &b.graph, &plan, output)
        });
        #[cfg(not(target_family = "wasm"))]
        b.graph.preserve_aliases(&plan)?;
        Ok(Self {
            key,
            forward: forward.map(|ids| ids[0]),
            #[cfg(not(target_family = "wasm"))]
            prefix: crate::rdg::FrozenScene::new(b.graph, output, start + b.passes.len(), bloom),
            display,
            request,
            lighting_slots,
            highlights,
            plan,
            draws,
        })
    }
}

#[derive(Default)]
pub(super) struct Frames {
    pub(super) forward: super::forward::Cache,
    plans: VecDeque<Layout>,
    textures: Vec<Option<Attachment>>,
    #[cfg(not(target_family = "wasm"))]
    placed: Option<crate::rdg::ViewImages>,
    display: Option<Display>,
    finished: Option<(usize, wgpu::TextureView)>,
}

/// Only the final consumer in the same view can take these private slots.
/// The renderer owns the opaque radiance view. External attachments and
/// the lit output are never borrowed.
pub(in crate::scene3d) struct Released<'a> {
    #[cfg(not(target_family = "wasm"))]
    pub prefix: &'a crate::rdg::FrozenScene,
    pub highlights: Option<&'a super::super::bloom::HighlightPlans>,
    pub view: wgpu::TextureView,
    pub radiance: Option<&'a wgpu::TextureView>,
    pub display: Option<&'a Placement>,
    slots: &'a [Option<Attachment>],
    #[cfg(not(target_family = "wasm"))]
    pub placed: Option<&'a crate::rdg::ViewImages>,
}

impl Released<'_> {
    pub fn texture(&self, index: usize) -> Option<&wgpu::TextureView> {
        Some(&self.slots.get(index)?.as_ref()?.view)
    }
}

impl ScreenLighting {
    pub(in crate::scene3d) fn take_finished(&mut self) -> Option<Released<'_>> {
        let (i, view) = self.frames.finished.take()?;
        let layout = &self.frames.plans[i];
        Some(Released {
            #[cfg(not(target_family = "wasm"))]
            prefix: &layout.prefix,
            highlights: layout.highlights.as_ref(),
            radiance: self.radiance.as_ref().map(|a| &a.view),
            display: layout.display.as_ref(),
            view,
            slots: &self.frames.textures,
            #[cfg(not(target_family = "wasm"))]
            placed: self.frames.placed.as_ref(),
        })
    }
    pub(in crate::scene3d) fn begin_view(&mut self, display: Option<Display>) {
        self.frames.finished = None;
        #[cfg(not(target_family = "wasm"))]
        {
            self.frames.placed = None;
        }
        self.frames.forward.clear();
        #[cfg(test)]
        let display = display.filter(|_| !super::super::bloom::TEST_DISJOINT.get());
        self.frames.display = display
            .filter(|_| crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native);
    }
    pub(in crate::scene3d) fn clear_finished(&mut self) {
        self.frames.finished = None;
    }
}

impl Frames {
    pub fn encode(
        &mut self,
        d: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        key: Key,
        program: &mut ScreenProgram,
        params: &wgpu::Buffer,
        surfaces: &OpaqueSurfaces,
        depth: &wgpu::TextureView,
        snapshot: Option<&wgpu::Buffer>,
        attachment: wgpu::RenderPassColorAttachment<'_>,
        mut probe: Option<crate::viewport_gpu_timing::profile::Probe>,
        projection: screen_depth::Mode,
        clip: bool,
        stats: &mut crate::rdg::PipelineCoverage,
    ) -> Result<(), String> {
        self.finished = None;
        let display = self.display.filter(|desc| {
            key.format == HDR_FORMAT
                && (key.samples.get() == 1 || key.resolve)
                && (desc.pair.is_none()
                    || (d.limits().max_color_attachments >= 2
                        && d.limits().max_color_attachment_bytes_per_sample >= 16))
        });
        let prefix = self.forward.current();
        let forward = prefix.and_then(|p| p.attachments).map(|ids| ids[0]);
        let hit = self
            .plans
            .iter()
            .position(|v| v.key == key && v.request == display && v.forward == forward);
        let index = if let Some(i) = hit {
            i
        } else {
            let plan = Layout::build(key, &program.reflected, display, prefix)?;
            self.plans.truncate(15);
            self.plans.push_front(plan);
            0
        };
        let layout = &self.plans[index];
        if let Some(variants) = &layout.highlights {
            crate::rdg::event(
                || serde_json::json!({"type":"highlight_plans","variants":variants.len(),"cached":hit.is_some()}),
            );
        }
        let scope = match display {
            Some(Display { pair: Some(_), .. }) => "screen lighting",
            Some(Display { mask: 0, .. }) => "lighting and FXAA",
            Some(_) => "lighting and Bloom",
            None => "screen lighting",
        };
        crate::rdg::observe(scope, &layout.plan);
        if let Some(placement) = &layout.display {
            crate::rdg::event(|| {
                serde_json::json!({"type":"display_plan","name":scope,
                "cached":hit.is_some(),"bytes":placement.saved,"lighting_draws":layout.draws.len(),
                "forward_passes":prefix.map_or(0, |p|p.plan.passes.len()),
                "display_passes":layout.plan.passes.len() - layout.draws.len() - prefix.map_or(0,|p| p.plan.passes.len())})
            });
        }
        self.textures.resize_with(layout.lighting_slots, || None);
        use wgpu::TextureUsages as T;
        let storage = cfg!(xrg_bindings)
            && layout.display.is_some()
            && HDR_FORMAT
                .guaranteed_format_features(d.features())
                .allowed_usages
                .contains(T::STORAGE_BINDING);
        #[cfg(not(target_family = "wasm"))]
        {
            use crate::viewport_gpu_timing::deferred;
            self.placed = None;
            if let Some(placement) = &layout.display
                && placement.display.pair.is_none()
                && placement.display.mask != 0
                && let Some(allocator) = deferred::allocator(enc)
            {
                match allocator.plan(
                    d,
                    &layout.plan,
                    layout.lighting_slots,
                    &placement.slots,
                    storage,
                ) {
                    Ok(Some(mut images)) => {
                        deferred::activate(
                            enc,
                            images
                                .begin
                                .take()
                                .ok_or("missing screen heap activation")?,
                        )?;
                        self.placed = Some(images);
                    }
                    Ok(None) => {}
                    Err(reason) => crate::rdg::event(
                        || serde_json::json!({"type":"heap_rejected","reason":reason}),
                    ),
                }
            }
        }
        for (i, (slot, kind)) in self.textures.iter_mut().zip(&layout.plan.slots).enumerate() {
            #[cfg(not(target_family = "wasm"))]
            if self.placed.as_ref().and_then(|p| p.get(i)).is_some() {
                *slot = None;
                continue;
            }
            let Kind::Image { size, format, .. } = *kind else {
                return Err("invalid lighting slot".into());
            };
            let mut usage = T::RENDER_ATTACHMENT | T::TEXTURE_BINDING;
            if storage && layout.display.as_ref().is_some_and(|v| v.storage(i)) {
                usage |= T::STORAGE_BINDING;
            }
            if slot.as_ref().is_none_or(|existing| {
                let t = existing.view.texture();
                existing.size != size || t.format() != format || !t.usage().contains(usage)
            }) {
                *slot = Some(Attachment {
                    size,
                    view: super::super::attachment_view(
                        d,
                        size,
                        format,
                        1,
                        usage,
                        "XRack screen lighting scratch",
                    ),
                });
            }
        }
        let view = |i: usize| {
            #[cfg(not(target_family = "wasm"))]
            if let Some(v) = self.placed.as_ref().and_then(|p| p.get(i)) {
                return Ok(v);
            }
            self.textures
                .get(i)
                .and_then(Option::as_ref)
                .map(|image| &image.view)
                .ok_or("unallocated screen-lighting image")
        };
        let mut entries = Vec::with_capacity(12);
        let target = attachment.resolve_target.unwrap_or(attachment.view).clone();
        let mut output = Some(attachment);
        let uninterrupted = probe.is_none();
        for (i, draw) in layout.draws.iter().enumerate() {
            let _stage = crate::viewport_gpu_timing::deferred::screen(
                draw.entry,
                draw.id,
                uninterrupted.then_some([i, layout.draws.len()]),
            );
            let pass = program.pipeline(d, draw.entry, key, projection, clip, stats)?;
            entries.clear();
            for &(binding, slot) in &draw.inputs {
                use wgpu::BindingResource::TextureView as Texture;
                let resource = match (slot, binding) {
                    (Some(i), _) => Texture(view(i)?),
                    (_, 0) => params.as_entire_binding(),
                    (_, 1) => Texture(&surfaces.radiance),
                    (_, 2) => Texture(depth),
                    (_, 3..=5) => Texture(&surfaces.data[binding as usize - 3]),
                    (_, 7) => snapshot
                        .ok_or("missing depth snapshot")?
                        .as_entire_binding(),
                    _ => return Err("unbound screen input".into()),
                };
                entries.push(wgpu::BindGroupEntry { binding, resource });
            }
            if draw.entry == key.composite {
                pass.draw(d, enc, &entries, &[output.take()]);
            } else {
                let mut colors = [const { None }; 4];
                for (dst, &i) in colors.iter_mut().zip(&draw.outputs) {
                    *dst = Some(color_attachment(view(i)?, wgpu::Color::TRANSPARENT));
                }
                let outputs = colors
                    .get(..draw.outputs.len())
                    .ok_or("too many screen-lighting targets")?;
                pass.draw(d, enc, &entries, outputs);
            }
            if matches!(draw.entry, "trace_shared" | "trace_indirect")
                && let Some(p) = probe.take()
            {
                p.finish(enc);
            }
        }
        #[cfg(not(target_family = "wasm"))]
        if let Some(images) = self.placed.as_mut() {
            crate::viewport_gpu_timing::deferred::activate(
                enc,
                images.end.take().ok_or("missing pyramid heap activation")?,
            )?;
        }
        self.finished = Some((index, target));
        Ok(())
    }
}
