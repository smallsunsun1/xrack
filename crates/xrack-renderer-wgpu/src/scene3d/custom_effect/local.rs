//! Frame-local image expressions. The native executor and the optional
//! compiler use identical rules for finding pure passes and their inputs.
use super::*;
use crate::rdg::{Access, CommonGraph, FrameGraph, Kind, Pipe, Plan, Resource};
use std::sync::Arc;

#[derive(Hash, PartialEq, Eq)]
struct Kernel<'a> {
    source: &'a str,
    strength: u32,
    parameters: [u32; 3],
    reads_original: bool,
    // Include holes in the binding table, not just resolved image IDs.
    buffers: Vec<(BufferSampling, bool)>,
}

type Image = ([u32; 2], wgpu::TextureFormat);

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Node {
    pub kernel: u32,
    pub storage: u32,
    pub inputs: Vec<usize>,
    pub texture: Image,
}
#[derive(PartialEq, Eq)]
pub(super) struct Shape(pub Vec<Node>);

impl Shape {
    pub fn describe(list: &EffectList<'_>, size: [u32; 2], formats: OutputFormats) -> Option<Self> {
        let chain = list.chain?;
        if chain.passes().len() < 2
            || !chain.history_writers().is_empty()
            || chain.uses_effect_clock()
        {
            return None;
        }
        let mut kernels = HashMap::new();
        let mut classes = HashMap::new();
        let mut passes = Vec::with_capacity(chain.passes().len());
        for (index, p) in list.passes().enumerate() {
            if p.depth
                || p.surface
                || p.uniforms.is_some()
                || needs_effect_camera(p.source)
                || has_effect_vertex(p.source)
            {
                return None;
            }
            let route = chain.route(index);
            let input = match route.map(|r| r.input).unwrap_or(Input::Previous) {
                Input::Previous => index.checked_sub(1),
                Input::Original => None,
                Input::Named(id) => Some(id),
            };
            let mut inputs: Vec<_> = input.into_iter().collect();
            let mut buffers = Vec::new();
            if let Some(route) = route {
                for b in &route.buffers {
                    let present = match b.source.as_ref() {
                        Some(BufferSource::Current(id)) => {
                            inputs.push(*id);
                            true
                        }
                        None => false,
                        _ => return None,
                    };
                    buffers.push((b.sampling, present));
                }
            }
            if inputs.iter().any(|&i| i >= index) {
                return None;
            }
            let kernel = Kernel {
                source: p.source,
                strength: p.strength.to_bits(),
                parameters: p.parameters.map(f32::to_bits),
                reads_original: input.is_none(),
                buffers,
            };
            let texture = (effect_size(size, p.scale), formats.sampled(p.format));
            let next = u32::try_from(index + 1).ok()?;
            // Intern exact values locally, including bitwise float identity.
            // The cache only needs the partition into equivalence classes.
            passes.push(Node {
                kernel: *kernels.entry(kernel).or_insert(next),
                storage: *classes.entry(texture).or_insert(next),
                inputs,
                texture,
            });
        }
        Some(Self(passes))
    }
}

struct Layout {
    order: Vec<usize>,
    placement: Vec<Option<usize>>,
    slots: Vec<Image>,
    schedule: Plan,
}

fn image(([w, h], format): Image) -> Kind {
    Kind::Image {
        size: [w, h],
        mips: 1,
        layers: 1,
        format,
    }
}

impl Layout {
    fn compile(shape: &Shape) -> Result<Self, String> {
        // Imports are immutable across the chain. The key also distinguishes
        // an original color input from a missing auxiliary buffer.
        let mut pure = CommonGraph::default();
        let mut values = Vec::with_capacity(shape.0.len());
        for n in &shape.0 {
            let args = n
                .inputs
                .iter()
                .map(|&i| values.get(i).copied())
                .collect::<Option<Vec<_>>>()
                .ok_or("effect input is not an earlier image")?;
            values.push(pure.pure(n.kernel, n.storage, &args)?);
        }
        let last = *values.last().ok_or("empty image region")?;
        let shared = pure.compile(&[last])?;
        let mut graph = FrameGraph::default();
        let mut producers = BTreeMap::new();
        let mut original_indices = Vec::new();
        let mut resources: Vec<Option<Resource>> = Vec::with_capacity(values.len());
        for (i, &value) in values.iter().enumerate() {
            let Some(owner) = shared.producer(value) else {
                resources.push(None);
                continue;
            };
            if owner == value {
                let node = &shape.0[i];
                let output = graph.resource(format!("effect {i}"), image(node.texture), false);
                let mut reads = std::collections::BTreeSet::new();
                for &index in &node.inputs {
                    let source = resources
                        .get(index)
                        .copied()
                        .flatten()
                        .ok_or("missing live image input")?;
                    reads.insert(source);
                }
                graph.pass(
                    format!("effect {i}"),
                    Pipe::Graphics,
                    reads
                        .into_iter()
                        .map(|id| id.all(Access::Sample))
                        .chain([output.all(Access::Color)]),
                    false,
                );
                original_indices.push(i);
                producers.insert(value, output);
            }
            resources.push(Some(
                *producers.get(&owner).ok_or("missing common image owner")?,
            ));
        }
        let output = resources
            .last()
            .copied()
            .flatten()
            .ok_or("effect chain has no output")?;
        graph.export(output)?;
        // Dispatches share the viewport encoder. A slot may be recycled only
        // after every named and previous-color read in the chosen order.
        let schedule = graph.compile_packed(false, None)?;
        let order = schedule
            .passes
            .iter()
            .map(|p| original_indices[p.index])
            .collect();
        let placement = resources
            .iter()
            .map(|id| schedule.lifetime((*id)?).and_then(|l| l.slot))
            .collect();
        let slots = schedule
            .slots
            .iter()
            .map(|kind| match *kind {
                Kind::Image { size, format, .. } => Ok((size, format)),
                _ => Err("invalid scene effect target"),
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            order,
            placement,
            slots,
            schedule,
        })
    }
}

#[derive(Default)]
pub(super) struct Planner {
    entries: VecDeque<(Shape, Arc<Layout>)>,
    #[cfg(test)]
    pub disabled: bool,
}

impl Planner {
    fn resolve(&mut self, shape: Shape) -> Option<Arc<Layout>> {
        if let Some(index) = self.entries.iter().position(|(k, _)| *k == shape) {
            let (k, layout) = self.entries.remove(index)?;
            self.entries.push_front((k, layout.clone()));
            return Some(layout);
        }
        let layout = match Layout::compile(&shape) {
            Ok(plan) => Arc::new(plan),
            Err(error) => {
                tracing::warn!(%error,"Rejected frame-local scene effect graph");
                return None;
            }
        };
        self.entries.truncate(15);
        self.entries.push_front((shape, layout.clone()));
        Some(layout)
    }
}

pub(super) struct Frame {
    layout: Arc<Layout>,
    pub textures: Vec<Attachment>,
}
impl Frame {
    pub fn order(&self) -> &[usize] {
        &self.layout.order
    }
    pub fn image(&self, index: usize) -> Option<&Attachment> {
        self.textures.get((*self.layout.placement.get(index)?)?)
    }
}

impl Effects {
    pub(super) fn local_frame(
        &mut self,
        ctx: &GpuPaintContext<'_>,
        list: &EffectList<'_>,
        original: &wgpu::TextureView,
        leases: &DisplayLeases,
        capacity: usize,
        stats: &mut EffectStats,
    ) -> Option<Frame> {
        #[cfg(test)]
        if self.local.disabled {
            return None;
        }
        if !crate::rdg::adaptive() || list.compiled.is_some() {
            return None;
        }
        let chain = list.chain?;
        // A linear chain already uses two alternating render targets.
        // Only explicit branches can introduce named fan-out or dead work.
        if !(1..chain.passes().len()).any(|i| {
            chain
                .route(i)
                .is_some_and(|r| r.input != Input::Previous || !r.buffers.is_empty())
        }) {
            return None;
        }
        let shape = Shape::describe(list, ctx.size, self.formats)?;
        let layout = self.local.resolve(shape)?;
        // Validate all live pipelines before taking a single scratch resource.
        // If an authored shader is invalid, sequential evaluation can still
        // skip that pass and give its successor the actual previous color.
        for &index in &layout.order {
            let p = &chain.passes()[index];
            effect_program(
                &mut self.pipelines,
                ctx.device,
                ShaderInput::Authored(&p.source),
                (DepthInput::None, false),
                (
                    chain.route(index).map_or(0, |r| r.buffers.len()),
                    0,
                    ShaderTextureKinds::PLANAR,
                ),
                self.formats.sampled(p.format),
                capacity,
                stats,
            )?;
        }
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let textures = layout
            .slots
            .iter()
            .map(|&(size, format)| {
                let free = self.outputs.iter().position(|item| {
                    let tex = item.view.texture();
                    item.size == size
                        && tex.format() == format
                        && tex.usage().contains(usage)
                        && tex != original.texture()
                        && tex != ctx.target.texture()
                        && !leases.contains(&item.view)
                });
                free.and_then(|i| self.outputs.remove(i))
                    .unwrap_or_else(|| {
                        stats.allocations += 1;
                        stats.allocated_bytes += texture_bytes(size, format);
                        Attachment {
                            size,
                            view: attachment_view(
                                ctx.device,
                                size,
                                format,
                                1,
                                usage,
                                "Local effect slot",
                            ),
                        }
                    })
            })
            .collect();
        crate::rdg::observe("local scene effects", &layout.schedule);
        stats.route = "frame graph";
        Some(Frame { layout, textures })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::super::test_support::*;
    use super::*;

    fn schedule(steps: &Chain) -> Option<Layout> {
        let key = Shape::describe(
            &EffectList::from_chain(steps),
            [137, 77],
            OutputFormats::default(),
        )?;
        Layout::compile(&key).ok()
    }

    #[test]
    fn graph_keeps_reads_live_and_distinguishes_parameters_and_sizes() {
        let same = fork(0.6, 0.6, false);
        let p = schedule(&same).unwrap();
        assert_eq!(p.order.len(), 5);
        assert_eq!(p.placement[2], None);
        assert_eq!(p.placement[0], p.placement[3]);
        assert_eq!(p.placement[1], p.placement[4]);
        assert_ne!(p.placement[1], p.placement[5]);
        assert_eq!(schedule(&fork(0.7, 0.9, false)).unwrap().order.len(), 7);
        let mut split = same.passes().to_vec();
        split[3].scale = 0.75;
        assert_eq!(schedule(&chain(split)).unwrap().order.len(), 7);
        for option in 0..3 {
            let mut steps = same.passes().to_vec();
            let p = &mut steps[0];
            match option {
                0 => p.depth = true,
                1 => *p = p.clone().with_history(true),
                _ => {
                    p.source = Arc::from(format!(
                        "{}\n{FILTER}",
                        xrack_runtime::scene_effect::EFFECT_CLOCK_HEADER
                    ))
                }
            }
            assert!(schedule(&chain(steps)).is_none());
        }
        let p = schedule(&tree(false)).unwrap();
        assert_eq!(p.order.len(), 15);
        assert!(p.slots.len() < 9);
        assert!(p.schedule.passes.iter().all(|p| p.waits.is_empty()));
    }

    #[test]
    fn same_frame_branches_and_recycled_targets_match_sequential_pixels() -> TestResult {
        let mut rig = Rig::new(false)?;
        let mut reference = Effects::default();
        reference.local.disabled = true;
        let mut planned = Effects::default();
        for (size, scene, live) in [
            ([137, 77], fork(0.9, 0.9, false), 5),
            ([137, 77], fork(0.8, 0.8, false), 5),
            ([137, 77], fork(0.9, 0.6, false), 7),
            ([77, 51], tree(false), 15),
            ([1, 17], fork(0.7, 0.7, false), 5),
        ] {
            let src = rig.source(size);
            let (expected, _, ..) = rig.draw(&mut reference, &scene, &src, false)?;
            let (actual, stats, ..) = rig.draw(&mut planned, &scene, &src, false)?;
            if crate::rdg::adaptive() {
                assert_eq!(stats.route, "frame graph");
                assert_eq!(stats.passes, live);
            }
            assert!(rig.pixels(&expected)? == rig.pixels(&actual)?);
        }
        let mut invalid = fork(1., 1., false).passes().to_vec();
        invalid[4].source = "invalid shader".into();
        let scene = chain(invalid);
        let src = rig.source([119, 75]);
        let (expected, _, ..) = rig.draw(&mut reference, &scene, &src, false)?;
        let (actual, stats, ..) = rig.draw(&mut planned, &scene, &src, false)?;
        assert_ne!(stats.route, "frame graph");
        assert!(rig.pixels(&expected)? == rig.pixels(&actual)?);
        Ok(())
    }
}
