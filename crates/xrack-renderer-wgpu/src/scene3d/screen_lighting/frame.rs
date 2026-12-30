//! Resource versions for opaque lighting. Reflection builds the read set
//! and the bind group from the same entry point. The compiled plan owns the
//! pass order and transient slots, including reuse after denoising.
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
    entry: &'static str,
    // A missing slot is an imported view or buffer.
    inputs: Vec<(u32, Option<usize>)>,
    outputs: Vec<usize>,
}
pub(super) struct Layout {
    key: Key,
    graph: FrameGraph,
    output: Resource,
    plan: Plan,
    draws: Vec<Draw>,
}
struct Builder<'a> {
    graph: FrameGraph,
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
        assert_eq!(index, self.passes.len());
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
    fn build(key: Key, interface: &ShaderInterface) -> Result<Self, String> {
        let mut graph = FrameGraph::default();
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
        imports[1] = Some(graph.resource("opaque radiance", image(HDR_FORMAT, 1), true));
        imports[2] = Some(graph.resource("opaque depth", image(key.depth, samples), true));
        let formats = surface_formats(samples > 1, key.layout);
        for (i, name) in ["surface", "factors", "probe"].into_iter().enumerate() {
            imports[i + 3] = Some(graph.resource(name, image(formats[i + 1], samples), true));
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
                .resolve_color(b.passes.len() - 1, target, resolved)?;
            resolved
        } else {
            target
        };
        let plan = b.graph.compile(false)?;
        let mut draws = Vec::new();
        for p in &plan.passes {
            let (entry, reads, targets) = &b.passes[p.index];
            let slot = |id| plan.lifetime(id).and_then(|r| r.slot);
            let inputs = reads.iter().map(|&(n, r)| (n, slot(r))).collect();
            let outputs = targets.iter().filter_map(|&id| slot(id)).collect();
            draws.push(Draw {
                entry,
                inputs,
                outputs,
            });
        }
        if draws.last().is_none_or(|v| v.entry != key.composite) {
            return Err("missing composite".into());
        }
        Ok(Self {
            key,
            graph: b.graph,
            output,
            plan,
            draws,
        })
    }
}

#[derive(Default)]
pub(super) struct Frames {
    plans: VecDeque<Layout>,
    textures: Vec<Option<Attachment>>,
    single_bloom: bool,
    finished: Option<(usize, wgpu::TextureView)>,
}

/// Only the final consumer in the same view can take these private slots.
/// Externally owned G-buffer inputs and the lit output are never borrowed.
pub(in crate::scene3d) struct Released<'a> {
    pub graph: &'a FrameGraph,
    pub plan: &'a Plan,
    pub output: Resource,
    pub view: wgpu::TextureView,
    slots: &'a [Option<Attachment>],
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
            graph: &layout.graph,
            plan: &layout.plan,
            output: layout.output,
            view,
            slots: &self.frames.textures,
        })
    }
    pub(in crate::scene3d) fn begin_view(&mut self, single_bloom: bool) {
        self.frames.finished = None;
        #[cfg(test)]
        let single_bloom = single_bloom && !super::super::bloom::TEST_DISJOINT.get();
        self.frames.single_bloom = single_bloom && crate::rdg::adaptive();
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
        let index = if let Some(i) = self.plans.iter().position(|v| v.key == key) {
            i
        } else {
            let plan = Layout::build(key, &program.reflected)?;
            self.plans.truncate(15);
            self.plans.push_front(plan);
            0
        };
        let layout = &self.plans[index];
        crate::rdg::observe("screen lighting", &layout.plan);
        self.textures.resize_with(layout.plan.slots.len(), || None);
        use wgpu::TextureUsages as T;
        let storage = cfg!(xrg_experiment)
            && self.single_bloom
            && key.format == HDR_FORMAT
            && HDR_FORMAT
                .guaranteed_format_features(d.features())
                .allowed_usages
                .contains(T::STORAGE_BINDING);
        for (i, (slot, kind)) in self.textures.iter_mut().zip(&layout.plan.slots).enumerate() {
            let Kind::Image { size, format, .. } = *kind else {
                return Err("invalid lighting slot".into());
            };
            // A single pyramid needs only the first released slot at each
            // matching extent. Other lighting targets keep their normal usage.
            let mut usage = T::RENDER_ATTACHMENT | T::TEXTURE_BINDING;
            if storage
                && format == HDR_FORMAT
                && !layout.plan.slots[..i].contains(kind)
                && (1..=4).any(|level| key.size.map(|n| n.div_ceil(1 << level)) == size)
            {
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
            self.textures
                .get(i)
                .and_then(Option::as_ref)
                .map(|image| &image.view)
                .ok_or("unallocated screen-lighting image")
        };
        let mut entries = Vec::with_capacity(12);
        let target = attachment.resolve_target.unwrap_or(attachment.view).clone();
        let mut output = Some(attachment);
        for draw in &layout.draws {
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
        self.finished = Some((index, target));
        Ok(())
    }
}
