//! Window composition is scheduled while the display and layer packets
//! still have their inputs and before the window worker opens any pass.
//! A view carries a list of sealed pass bodies. Verified contiguous
//! regions can move. Raw encoder boundaries remain fixed.
use super::*;
#[cfg(not(target_family = "wasm"))]
use crate::frame::composition::{Op, Pass, RecordedDisplay};
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct FrozenScene {
    graph: Arc<FrameGraph>,
    output: Resource,
    lighting_end: usize,
    late: Vec<(usize, Option<SceneSlot>)>,
    packet_passes: Vec<(usize, usize)>,
    placed: Vec<Resource>,
    pending: usize,
    bloom: Option<Resource>,
}
impl PartialEq for FrozenScene {
    fn eq(&self, rhs: &Self) -> bool {
        Arc::ptr_eq(&self.graph, &rhs.graph)
            && self.output == rhs.output
            && self.bloom == rhs.bloom
            && self.pending == rhs.pending
            && self.late == rhs.late
            && self.packet_passes == rhs.packet_passes
            && self.placed == rhs.placed
    }
}
impl Eq for FrozenScene {}
impl FrozenScene {
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn new(
        mut graph: FrameGraph,
        output: Resource,
        count: usize,
        bloom: Option<(usize, Resource)>,
    ) -> Self {
        graph.tasks.truncate(bloom.map_or(count, |v| v.0));
        // The suffix is supplied by actual window jobs. It may have
        // retained or borrowed targets which were not part of this prefix.
        let last = graph
            .tasks
            .iter()
            .flat_map(|t| &t.uses)
            .map(|u| u.resource.0)
            .max()
            .unwrap_or(output.0);
        graph.resources.truncate(last.max(output.0) + 1);
        for desc in &mut graph.resources {
            desc.exported = false
        }
        for i in 0..graph.tasks.len() {
            graph.recorded(i);
        }
        Self {
            graph: Arc::new(graph),
            output,
            lighting_end: count,
            late: Vec::new(),
            packet_passes: Vec::new(),
            placed: Vec::new(),
            pending: 0,
            bloom: bloom.map(|v| v.1),
        }
    }
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn forward(
        mut graph: FrameGraph,
        color: Kind,
        depth: Kind,
        multisample: Option<Kind>,
        load: bool,
    ) -> Result<Self, String> {
        let target = graph.resource("forward output", color, true);
        let z = graph.resource("forward depth", depth, true);
        let attachment = multisample
            .map(|k| graph.resource("forward multisample", k, true))
            .unwrap_or(target);
        let count = graph.tasks.len();
        let task = graph.tasks.last_mut().ok_or("missing forward stage")?;
        if task.pipe != Pipe::Graphics
            || task.kind != PassKind::View(xrack_runtime::scene3d::forward_view::Pass::Forward)
        {
            return Err("unexpected forward stage".into());
        }
        task.uses.push(attachment.all(if load {
            Access::ColorLoad
        } else {
            Access::Color
        }));
        task.uses.push(z.all(Access::DepthLoad));
        if target != attachment {
            graph.resolve_color(count - 1, attachment, target)?;
        }
        graph.compile(false)?;
        Ok(Self::new(graph, target, count, None))
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn for_display(
        &self,
        read_glow: bool,
        filters: &[crate::scene3d::BloomDraw],
    ) -> Self {
        let mut result = Self {
            bloom: self.bloom.filter(|_| read_glow),
            pending: 0,
            ..self.clone()
        };
        if result.bloom.is_some() && !filters.is_empty() && self.matches_filters(filters) {
            result.pending = filters.len();
        }
        result
    }
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn recorded(&self) -> Self {
        Self {
            pending: 0,
            ..self.clone()
        }
    }
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn bind_packets(
        &mut self,
        offset: usize,
        packets: &[crate::viewport_gpu_timing::deferred::Packet],
    ) {
        let tasks = &self.graph.tasks[..self.lighting_end];
        self.placed = packets
            .iter()
            .flat_map(|p| p.placed().iter().copied())
            .collect();
        let mut late = BTreeMap::new();
        let mut links = BTreeSet::new();
        for (index, packet) in packets.iter().enumerate() {
            let stage = packet.phase;
            if let Some([start, n]) = stage.resident {
                if let Some(group) = tasks.get(start..start + n)
                    && group.iter().all(|t| t.kind == PassKind::Resident)
                {
                    for local in start..start + n {
                        late.insert(local, None);
                        links.insert((offset + index, local));
                    }
                }
                continue;
            }
            for kind in std::iter::once(stage.kind).chain(stage.rest.iter().copied()) {
                if kind == PassKind::Custom {
                    continue;
                }
                let mut matches = tasks.iter().enumerate().filter(|(_, t)| t.kind == kind);
                if let Some((i, _)) = matches.next()
                    && matches.next().is_none()
                {
                    late.insert(i, None);
                    links.insert((offset + index, i));
                }
            }
            if !stage.movable {
                continue;
            }
            let Some([0, n]) = stage.region else { continue };
            // A partially observed block may contain a probe, foreign
            // encoder commands or a raw pass escape. Pin the whole block.
            let Some(first) = tasks.len().checked_sub(n) else {
                continue;
            };
            let Some(group) = packets.get(index..index + n) else {
                continue;
            };
            if n > 1
                && group.iter().enumerate().all(|(j, p)| {
                    p.phase.movable
                        && (j == 0 || p.follows())
                        && p.phase.region == Some([j, n])
                        && p.phase.kind == tasks[first + j].kind
                        && p.phase.kind != PassKind::Custom
                })
            {
                for j in 0..n {
                    links.insert((offset + index + j, first + j));
                    late.insert(
                        first + j,
                        Some(SceneSlot {
                            region: offset + index,
                            index: offset + index + j,
                        }),
                    );
                }
                break;
            }
        }
        Self::bind_producers(tasks, offset, packets, &links, &mut late);
        if self.bloom.is_some() {
            // The display command already owns the verified raster suffix.
            // Match only the preceding logical filters, including multiple
            // reductions covered by one tile dispatch. A query resolve can
            // split the encoders, so none of these packets is movable.
            let end = self.graph.tasks.len() - self.pending;
            let filters = packets
                .iter()
                .enumerate()
                .filter(|(_, p)| p.phase.kind.is_filter())
                .flat_map(|(i, p)| {
                    std::iter::once(p.phase.kind)
                        .chain(p.phase.rest.iter().copied())
                        .map(move |kind| (offset + i, kind))
                });
            let expected = self.graph.tasks[self.lighting_end..end]
                .iter()
                .map(|t| t.kind);
            if filters.clone().map(|(_, kind)| kind).eq(expected) {
                for (local, (packet, _)) in (self.lighting_end..end).zip(filters) {
                    late.insert(local, None);
                    links.insert((packet, local));
                }
            }
        }
        self.late = late.into_iter().collect();
        self.packet_passes = links.into_iter().collect();
    }

    #[cfg(not(target_family = "wasm"))]
    fn bind_producers(
        tasks: &[Task],
        offset: usize,
        packets: &[crate::viewport_gpu_timing::deferred::Packet],
        links: &BTreeSet<(usize, usize)>,
        late: &mut BTreeMap<usize, Option<SceneSlot>>,
    ) {
        use crate::viewport_gpu_timing::deferred::Producer;
        let mut owners = vec![0; tasks.len()];
        for &(_, id) in links {
            owners[id] += 1;
        }
        // Each run is contiguous in both declaration and command space.
        // The first encoder stays in place. A later encoder starts a new
        // run even when the surrounding resource IDs happen to match.
        let mut run = None;
        for (i, packet) in packets.iter().enumerate() {
            let index = offset + i;
            let Some(stage) = packet.producer() else {
                run = None;
                continue;
            };
            let (key, rest) = stage.keys();
            let Some(&(_, first)) = links.range((index, 0)..=(index, usize::MAX)).next() else {
                run = None;
                continue;
            };
            let end = first + 1 + rest.len();
            if end > tasks.len()
                || !std::iter::once(key)
                    .chain(rest.iter().copied())
                    .enumerate()
                    .all(|(j, kind)| {
                        let id = first + j;
                        owners[id] == 1 && tasks[id].kind == kind && links.contains(&(index, id))
                    })
                || stage == Producer::Forward
                || (stage == Producer::Shadow
                    && tasks[first]
                        .uses
                        .iter()
                        .filter(|u| u.access == Access::DepthWrite || u.access == Access::DepthLoad)
                        .count()
                        != 1)
            {
                run = None;
                continue;
            }
            let region = match run {
                Some((region, prior))
                    if packet.follows()
                        && tasks.get(prior..first).is_some_and(|gap| {
                            gap.iter().all(|t| {
                                // A cached shadow contributes only a completion
                                // token. It owns no command or atlas write.
                                t.kind
                                    == PassKind::View(
                                        xrack_runtime::scene3d::forward_view::Pass::Shadow,
                                    )
                                    && t.uses.len() == 1
                                    && t.uses[0].access == Access::Write
                            })
                        }) =>
                {
                    region
                }
                _ => index,
            };
            for id in first..end {
                late.insert(id, Some(SceneSlot { region, index }));
            }
            run = Some((region, end));
        }
    }
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn pending_filters(&self) -> usize {
        self.pending
    }
    #[cfg(not(target_family = "wasm"))]
    fn matches_filters(&self, filters: &[crate::scene3d::BloomDraw]) -> bool {
        let Some(start) = self
            .graph
            .tasks
            .len()
            .checked_sub(filters.len())
            .filter(|i| *i >= self.lighting_end)
        else {
            return false;
        };
        let mut bound = BTreeMap::new();
        for (task, filter) in self.graph.tasks[start..].iter().zip(filters) {
            let [source, target] = task.uses.as_slice() else {
                return false;
            };
            let (read, write, load) = filter.images();
            if task.pipe != Pipe::Graphics
                || source.access != Access::Sample
                || target.access
                    != if load {
                        Access::ColorLoad
                    } else {
                        Access::Color
                    }
                || read == write
            {
                return false;
            }
            for (u, texture) in [(source, read), (target, write)] {
                let kind = self.graph.resources[u.resource.0].kind;
                let (size, format) = match kind {
                    Kind::Attachment {
                        size,
                        format,
                        samples: 1,
                    }
                    | Kind::Image {
                        size,
                        format,
                        mips: 1,
                        layers: 1,
                    } => (size, format),
                    _ => return false,
                };
                if size != [texture.width(), texture.height()]
                    || format != texture.format()
                    || texture.sample_count() != 1
                    || texture.mip_level_count() != 1
                    || texture.depth_or_array_layers() != 1
                    || bound
                        .insert(u.resource, texture)
                        .is_some_and(|prior| prior != texture)
                {
                    return false;
                }
            }
        }
        self.bloom
            .is_some_and(|id| bound.get(&id).copied() == filters.last().map(|p| p.images().1))
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Operand {
    slot: usize,
    range: Range<u64>,
    access: Access,
}
#[derive(Clone, PartialEq, Eq)]
struct Job {
    label: &'static str,
    table: Option<[u32; 2]>,
    operands: Vec<Operand>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct SceneSlot {
    pub region: usize,
    pub index: usize,
}
pub(super) struct WindowJob {
    pub scene: Option<SceneSlot>,
    pub pass: usize,
    pub movable: bool,
    table: Option<Resource>,
}

/// Project XRG's logical ordering onto indivisible encoder operations.
/// Preserve the first dispatch's rank inside each verified run and the
/// original order inside a command. An intervening fixed command, native
/// prefix or view boundary always starts a different run.
pub(super) fn packet_order(
    declared: &[usize],
    proposed: &[usize],
    jobs: &[WindowJob],
    edges: &[BTreeSet<usize>],
) -> Result<Vec<usize>, String> {
    let mut rank = vec![usize::MAX; edges.len()];
    for (pos, &id) in proposed.iter().enumerate() {
        let at = rank.get_mut(id).ok_or("unknown scheduled task")?;
        if *at != usize::MAX {
            return Err("duplicate scheduled task".into());
        }
        *at = pos;
    }
    if declared.len() != proposed.len()
        || declared
            .iter()
            .any(|&id| rank.get(id).is_none_or(|&i| i == usize::MAX))
        || jobs.windows(2).any(|w| w[0].pass >= w[1].pass)
    {
        return Err("incomplete scheduled task map".into());
    }
    let mut order = declared.to_vec();
    for run in jobs.chunk_by(|a, b| {
        a.movable
            && b.movable
            && b.pass == a.pass + 1
            && a.scene.map(|s| s.region) == b.scene.map(|s| s.region)
    }) {
        if run.len() < 2 {
            continue;
        }
        let first = run[0].pass;
        let begin = declared.partition_point(|&id| id < first);
        let end = declared.partition_point(|&id| id <= run[run.len() - 1].pass);
        if run[0].scene.is_some() {
            if end - begin != run.len() {
                return Err("culled member of a deferred scene packet".into());
            }
            for pair in run.windows(2) {
                if pair[0].scene == pair[1].scene {
                    rank[pair[1].pass] = rank[pair[0].pass];
                }
            }
        }
        order[begin..end].sort_unstable_by_key(|&id| (rank[id], id));
    }
    // Moving an early consumer of one dispatch can invalidate a later
    // dispatch in its packet. Keep the verified declaration in this case.
    // Placement is recomputed for any changed permutation by the caller.
    rank.fill(usize::MAX);
    for (pos, &id) in order.iter().enumerate() {
        if edges[id].iter().any(|&prior| rank[prior] >= pos) {
            return Ok(declared.to_vec());
        }
        rank[id] = pos;
    }
    Ok(order)
}

type Producer = Option<(FrozenScene, usize, Option<usize>)>;

#[test]
fn rdg_packet_order_keeps_compound_work_and_prefixes_intact() -> Result<(), String> {
    let jobs = [(0, 0), (0, 1), (0, 1), (0, 2), (3, 3), (3, 4)]
        .into_iter()
        .enumerate()
        .map(|(pass, (region, index))| WindowJob {
            pass,
            scene: Some(SceneSlot { region, index }),
            table: None,
            movable: true,
        })
        .collect::<Vec<_>>();
    let all = [0, 1, 2, 3, 4, 5];
    let mut edges = vec![BTreeSet::new(); all.len()];
    edges[2].insert(1);
    // Two regions, each with independent work. Dispatch 2 travels with 1,
    // and a new prefix before 4 remains after the first three commands.
    assert_eq!(
        packet_order(&all, &[5, 1, 0, 4, 3, 2], &jobs, &edges)?,
        [1, 2, 0, 3, 5, 4]
    );
    // Pass 2 needs 0. Original physical order is the valid witness.
    edges[2].insert(0);
    assert_eq!(packet_order(&all, &[1, 0, 2, 3, 4, 5], &jobs, &edges)?, all);
    assert!(packet_order(&all, &[0, 1, 1, 3, 4, 5], &jobs, &edges).is_err());
    assert!(packet_order(&all, &[0, 1, 2, 3, 4], &jobs, &edges).is_err());
    assert!(packet_order(&[0, 1, 3, 4, 5], &[1, 0, 3, 4, 5], &jobs, &edges).is_err());
    Ok(())
}
#[derive(Clone, PartialEq, Eq)]
struct CanvasGroup {
    samples: Vec<usize>,
    target: usize,
    upload: bool,
}
#[derive(Clone, PartialEq, Eq)]
struct Packet {
    stage: Stage,
    groups: Vec<CanvasGroup>,
    external: usize,
}
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct WindowShape {
    pub(super) scene_count: usize,
    resources: Vec<(&'static str, Kind)>,
    jobs: Vec<Job>,
    canvas: usize,
    display: Option<usize>,
    producer: Producer,
    recorded: Vec<(Option<Job>, Producer, Option<usize>)>,
    packets: Vec<Packet>,
    atlases: [Option<usize>; 2],
    readback: Option<(usize, u64)>,
}

#[cfg(not(target_family = "wasm"))]
struct TextureEntry {
    slot: usize,
    upload: Option<Stage>,
}
#[cfg(not(target_family = "wasm"))]
#[derive(Default)]
struct Catalog<'a> {
    textures: std::collections::HashMap<&'a wgpu::Texture, TextureEntry>,
    buffers: std::collections::HashMap<&'a wgpu::Buffer, usize>,
    desc: Vec<(&'static str, Kind)>,
}
#[cfg(not(target_family = "wasm"))]
impl<'a> Catalog<'a> {
    fn display(
        &mut self,
        target: &'a wgpu::Texture,
        inputs: &'a [wgpu::Texture],
        prefix: Option<&FrozenScene>,
    ) -> (usize, Job, Producer) {
        let mut producer = None;
        let slot = self.texture(target, "deferred display");
        let mut operands = Vec::new();
        for image in inputs {
            self.sample(&mut operands, image);
        }
        if let Some(prefix) = prefix
            && let Some(source) = operands.first()
            && prefix.graph.binding_kind(prefix.output).ok() == Some(self.desc[source.slot].1)
        {
            let glow = prefix.bloom.and_then(|id| {
                let Kind::Image {
                    size,
                    format,
                    mips: 1,
                    layers: 1,
                } = prefix.graph.binding_kind(id).ok()?
                else {
                    return None;
                };
                let slot = operands.get(1)?.slot;
                (self.desc[slot].1
                    == Kind::Attachment {
                        size,
                        format,
                        samples: 1,
                    })
                .then_some(slot)
            });
            producer = Some((prefix.clone(), source.slot, glow));
        }
        operands.push(Operand {
            slot,
            range: 0..u64::MAX,
            access: Access::Color,
        });
        let job = Job {
            label: "display transform",
            table: None,
            operands,
        };
        (slot, job, producer)
    }
    fn texture(&mut self, t: &'a wgpu::Texture, role: &'static str) -> usize {
        self.entry(t, role).slot
    }
    /// A packet starts with its uploads. This collapses writes to the
    /// same atlas within that packet while keeping later stage versions.
    fn painter_target(
        &mut self,
        target: &'a wgpu::Texture,
        stage: Stage,
        upload: bool,
    ) -> Option<usize> {
        let entry = self.entry(target, "painter attachment");
        if upload && entry.upload.replace(stage) == Some(stage) {
            return None;
        }
        Some(entry.slot)
    }
    fn entry(&mut self, t: &'a wgpu::Texture, role: &'static str) -> &mut TextureEntry {
        self.textures.entry(t).or_insert_with(|| {
            let i = self.desc.len();
            let kind = if t.dimension() != wgpu::TextureDimension::D2 {
                // Immutable 3D LUTs carry a read edge only.
                Kind::Token
            } else if t.mip_level_count() == 1 && t.depth_or_array_layers() == 1 {
                Kind::attachment(t)
            } else {
                Kind::Image {
                    size: [t.width(), t.height()],
                    format: t.format(),
                    mips: t.mip_level_count(),
                    layers: t.depth_or_array_layers(),
                }
            };
            self.desc.push((role, kind));
            TextureEntry {
                slot: i,
                upload: None,
            }
        })
    }
    fn sample(&mut self, reads: &mut Vec<Operand>, image: &'a wgpu::Texture) {
        let id = self.texture(image, "window source");
        if !reads.iter().any(|u| u.slot == id) {
            reads.push(Operand {
                slot: id,
                range: 0..u64::MAX,
                access: if self.desc[id].1 == Kind::Token {
                    Access::Read
                } else {
                    Access::Sample
                },
            });
        }
    }
    fn vertices(&mut self, reads: &mut Vec<Operand>, b: &'a wgpu::Buffer, range: Range<u64>) {
        let slot = *self.buffers.entry(b).or_insert_with(|| {
            let id = self.desc.len();
            self.desc
                .push(("composition vertices", Kind::Buffer { bytes: b.size() }));
            id
        });
        if !range.is_empty() {
            reads.push(Operand {
                slot,
                range,
                access: Access::Vertex,
            });
        }
    }
    fn image(
        &mut self,
        reads: &mut Vec<Operand>,
        image: &'a crate::frame::layer_compositor::ImageDraw,
    ) {
        let (source, buffer, range) = image.resources();
        self.sample(reads, source);
        self.vertices(reads, buffer, range);
    }
}

impl WindowShape {
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn with_packets(mut self, count: usize) -> Self {
        self.scene_count = count;
        self
    }
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn describe<'a>(
        target: &'a wgpu::Texture,
        display: Option<&'a crate::scene3d::DisplayDraw>,
        recorded: &'a [RecordedDisplay],
        passes: &'a [Pass],
        packets: [Option<xrack_painter::renderer::CanvasAttachments<'a>>; 3],
        atlases: [Option<&'a wgpu::Texture>; 2],
        readback: Option<&'a wgpu::Texture>,
    ) -> Option<Self> {
        if display.is_none()
            && passes.is_empty()
            && recorded.is_empty()
            && readback.is_none()
            && !capturing()
            && atlases.iter().all(Option::is_none)
            && packets[0].is_none()
            && packets[1].is_none()
        {
            return None;
        }
        let mut catalog = Catalog::default();
        let mut jobs = Vec::with_capacity(passes.len() + usize::from(display.is_some()));
        let canvas = catalog.texture(target, "window target");
        let recorded = recorded
            .iter()
            .map(|d| {
                if d.direct {
                    let slot = catalog.texture(&d.output, "forward output");
                    return (
                        None,
                        d.producer.clone().map(|prefix| (prefix, slot, None)),
                        None,
                    );
                }
                let (_, mut job, producer) =
                    catalog.display(&d.output, &d.inputs, d.producer.as_ref());
                if d.packet.is_none() {
                    job.label = "recorded display";
                }
                (Some(job), producer, d.packet)
            })
            .collect();
        let mut producer = None;
        let output = display.map(|d| {
            let (slot, job, prefix) = catalog.display(d.output(), d.inputs(), d.prefix());
            jobs.push(job);
            producer = prefix;
            slot
        });
        for pass in passes {
            let mut operands = Vec::new();
            let (name, dst) = match pass {
                Pass::Shader(s) => {
                    let (dst, inputs) = s.resources();
                    for v in inputs {
                        catalog.sample(&mut operands, v)
                    }
                    ("2D shader", dst)
                }
                Pass::Images(target, _, image) => {
                    catalog.image(&mut operands, image);
                    ("window images", target)
                }
                Pass::Layers { target, ops, .. } => {
                    for op in ops {
                        match op {
                            Op::Image(image) => catalog.image(&mut operands, image),
                            Op::Vertices(buffer, _, range) => {
                                catalog.vertices(&mut operands, buffer, range.clone())
                            }
                            Op::Bind(_, _, image) => catalog.sample(&mut operands, image),
                            _ => {}
                        }
                    }
                    ("cached layers", target)
                }
            };
            let slot = catalog.texture(dst, "composition output");
            operands.push(Operand {
                slot,
                range: 0..u64::MAX,
                access: Access::Color,
            });
            jobs.push(Job {
                label: name,
                table: if let Pass::Shader(draw) = pass {
                    draw.table_size()
                } else {
                    None
                },
                operands,
            });
        }
        let atlases = atlases.map(|t| t.map(|image| catalog.texture(image, "mask atlas")));
        let mut paint = Vec::new();
        for (stage, packet) in [Stage::Rounded, Stage::Opacity, Stage::Canvas]
            .into_iter()
            .zip(packets)
        {
            let Some(packet) = packet else { continue };
            let mut groups = Vec::new();
            let external = packet.visit_attachments(|target, kind, reads| {
                let upload = kind == wgpu::TextureUses::COPY_DST;
                let Some(target) = catalog.painter_target(target, stage, upload) else {
                    return;
                };
                let mut samples = reads
                    .iter()
                    .map(|t| catalog.texture(t, "painter input"))
                    .filter(|&v| v != target)
                    .collect::<Vec<_>>();
                samples.sort_unstable();
                samples.dedup();
                groups.push(CanvasGroup {
                    target,
                    samples,
                    upload,
                });
            });
            paint.push(Packet {
                stage,
                groups,
                external,
            });
        }
        let readback = readback.map(|t| {
            let (_, bytes) = crate::PixelReadback::layout(t);
            (catalog.texture(t, "readback source"), bytes)
        });
        Some(Self {
            scene_count: 0,
            readback,
            resources: catalog.desc,
            atlases,
            packets: paint,
            jobs,
            canvas,
            display: output,
            recorded,
            producer,
        })
    }
    fn pending_filters(&self) -> usize {
        self.producer
            .as_ref()
            .filter(|(_, _, glow)| glow.is_some())
            .map_or(0, |(prefix, _, _)| prefix.pending)
    }
    pub(super) fn len(&self) -> usize {
        self.jobs.len() + self.pending_filters()
    }

    fn link_producer(
        graph: &mut FrameGraph,
        ids: &mut [Resource],
        producer: &Producer,
        scope: &str,
        mut fence: Vec<usize>,
        jobs: &mut Vec<WindowJob>,
        links: &mut Vec<(usize, usize)>,
    ) -> Result<Vec<usize>, String> {
        if let Some((prefix, source, glow)) = producer {
            let mut abbreviated;
            let child = if glow.is_none() && prefix.lighting_end < prefix.graph.tasks.len() {
                abbreviated = (*prefix.graph).clone();
                abbreviated.tasks.truncate(prefix.lighting_end);
                &abbreviated
            } else {
                prefix.graph.as_ref()
            };
            let linked = graph.link(scope, child, &[(prefix.output, ids[*source])])?;
            for &id in &prefix.placed {
                // The driver already assigned a physical range to this
                // view. Another view must not count the same reuse twice.
                graph.dedicate(linked.resource(id)?)?;
            }
            for &(packet, local) in &prefix.packet_passes {
                if local < child.tasks.len() {
                    links.push((packet, linked.pass(local)?));
                }
            }
            for &(local, scene) in &prefix.late {
                if local >= child.tasks.len() {
                    continue;
                }
                let pass = linked.pass(local)?;
                graph.tasks[pass].recorded = false;
                if scene.is_some() {
                    jobs.push(WindowJob {
                        pass,
                        scene,
                        movable: true,
                        table: None,
                    });
                }
            }
            if let (Some(id), Some(index)) = (prefix.bloom, glow) {
                for local in child.tasks.len() - prefix.pending..child.tasks.len() {
                    graph.tasks[linked.pass(local)?].recorded = false;
                }
                ids[*index] = linked.resource(id)?;
            }
            let versions = child.versions()?;
            let mut exit = vec![true; child.tasks.len()];
            for (local, parents) in versions.edges.iter().enumerate() {
                if parents.is_empty() {
                    for &prior in &fence {
                        graph.depends_on(linked.pass(local)?, prior)?;
                    }
                }
                for &prior in parents {
                    exit[prior] = false;
                }
            }
            if !exit.is_empty() {
                fence = exit
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, tail)| tail.then(|| linked.pass(i)))
                    .collect::<Result<_, _>>()?;
            }
        }

        Ok(fence)
    }

    /// All painter packets, display transforms, clips and atlas draws share
    /// the same physical identity map, even when image IDs differ.
    pub(super) fn resources(
        &self,
        graph: &mut FrameGraph,
        stages: &BTreeMap<Stage, Vec<Use>>,
    ) -> Result<Vec<Resource>, String> {
        let target = |stage| {
            stages
                .get(&stage)
                .and_then(|uses| {
                    uses.iter()
                        .find(|u| matches!(u.access, Access::Color | Access::ColorLoad))
                })
                .map(|u| u.resource)
        };
        let mut existing = BTreeMap::new();
        let mut map = |slot, stage| {
            if let Some(slot) = slot
                && let Some(id) = target(stage)
            {
                existing.insert(slot, id);
            }
        };
        map(Some(self.canvas), Stage::Canvas);
        map(self.display, Stage::Scene);
        map(self.atlases[0], Stage::OpacitySource);
        map(self.atlases[1], Stage::Coverage);
        let mut ids = Vec::with_capacity(self.resources.len());
        for (i, &(name, kind)) in self.resources.iter().enumerate() {
            let id = existing
                .get(&i)
                .copied()
                .unwrap_or_else(|| graph.resource(name, kind, true));
            if graph.binding_kind(id)? != kind {
                return Err("window target description changed".into());
            }
            ids.push(id);
        }
        Ok(ids)
    }

    pub(super) fn paint(
        &self,
        graph: &mut FrameGraph,
        stage: Stage,
        ids: &[Resource],
        uses: &mut Vec<Use>,
    ) -> Result<Vec<usize>, String> {
        if stage == Stage::Readback
            && let Some((slot, bytes)) = self.readback
        {
            let dest = graph.resource("snapshot pixels", Kind::Buffer { bytes }, true);
            uses.push(ids[slot].all(Access::CopySrc));
            uses.push(dest.all(Access::CopyDst));
        }
        let Some(packet) = self.packets.iter().find(|p| p.stage == stage) else {
            return Ok(Vec::new());
        };
        let mut steps = Vec::new();
        if packet.external > 0 {
            let other = graph.resource(format!("{stage:?} external images"), Kind::Token, true);
            uses.push(other.all(Access::Read));
        }
        for (i, group) in packet.groups.iter().enumerate() {
            let dst = ids[group.target];
            let access = if group.upload {
                Access::CopyDst
            } else {
                Access::ColorLoad
            };
            let mut binding = group
                .samples
                .iter()
                .map(|&slot| {
                    let access = if self.resources[slot].1 == Kind::Token {
                        Access::Read
                    } else {
                        Access::Sample
                    };
                    ids[slot].all(access)
                })
                .collect::<Vec<_>>();
            if self.resources[group.target].1 == Kind::Token {
                return Err("unexpected non-2D painter output".into());
            }
            binding.push(dst.all(access));
            // The final draw belongs to the ordinary stage marker. Earlier
            // groups retain their own inputs and produce their own versions.
            if !group.upload && i + 1 == packet.groups.len() {
                for u in binding {
                    if !uses.iter().any(|v| v.resource == u.resource) {
                        uses.push(u);
                    }
                }
            } else {
                binding.extend(uses.iter().filter(|u| u.access == Access::Read).cloned());
                let (pipe, role) = if group.upload {
                    (Pipe::Copy, "upload")
                } else {
                    (Pipe::Graphics, "target")
                };
                let id = graph.pass(format!("{stage:?}/{role} {i}"), pipe, binding, true);
                steps.push(id);
            }
        }
        Ok(steps)
    }

    /// Only these unrecorded, full-target draws are pure. Each clear starts
    /// a new version and all final versions escape to the window or its caches.
    /// XRG decides which intermediate versions have readers. The original
    /// declaration order still protects physical read/write hazards.
    fn retained_draws(&self) -> Result<Option<Vec<bool>>, String> {
        if self.jobs.len() < 2
            || crate::RenderOptimizer::configured() == crate::RenderOptimizer::Native
        {
            return Ok(None);
        }
        let mut written = vec![false; self.resources.len()];
        let mut overwrite = false;
        for job in &self.jobs {
            let Some((output, reads)) = job.operands.split_last() else {
                return Ok(None);
            };
            if output.access != Access::Color
                || output.range != (0..u64::MAX)
                || !matches!(self.resources[output.slot].1, Kind::Attachment { .. })
                || reads
                    .iter()
                    .any(|u| u.access.writes() || u.slot == output.slot)
            {
                // Array views and partial writes have no whole-image kill.
                return Ok(None);
            }
            overwrite |= std::mem::replace(&mut written[output.slot], true);
        }
        if !overwrite {
            return Ok(None);
        }
        #[cfg(not(xrg_live))]
        return self.retained_versions(written).map(Some);
        #[cfg(xrg_live)]
        {
            let selected = self.compiled_versions()?;
            #[cfg(test)]
            assert_eq!(selected, self.retained_versions(written)?);
            Ok(Some(selected))
        }
    }

    /// All final versions escape, including cached targets outside the
    /// canvas. Only reads of retained draws can keep earlier versions live.
    #[cfg(any(test, not(xrg_live)))]
    fn retained_versions(&self, mut needed: Vec<bool>) -> Result<Vec<bool>, String> {
        let mut selected = vec![false; self.jobs.len()];
        for (i, job) in self.jobs.iter().enumerate().rev() {
            let (output, reads) = job
                .operands
                .split_last()
                .ok_or("window draw has no output")?;
            if std::mem::take(&mut needed[output.slot]) {
                selected[i] = true;
                for input in reads {
                    needed[input.slot] = true;
                }
            }
        }
        Ok(selected)
    }

    #[cfg(xrg_live)]
    fn compiled_versions(&self) -> Result<Vec<bool>, String> {
        use xrg_plans::graph::{Op, RenderGraph};
        let mut versions = vec![None; self.resources.len()];
        let mut graph = RenderGraph::default();
        for (i, job) in self.jobs.iter().enumerate() {
            let (output, reads) = job
                .operands
                .split_last()
                .ok_or("window draw has no output")?;
            let inputs = reads
                .iter()
                .filter_map(|u| versions[u.slot])
                .collect::<Vec<_>>();
            let id = graph.add(format!("window{i}"), Op::Task, &inputs)?;
            versions[output.slot] = Some(id);
        }
        for id in versions.into_iter().flatten() {
            graph.output(id)?;
        }
        let (compiled, _) = graph.compile(false)?;
        let mut selected = vec![false; self.jobs.len()];
        for id in compiled.order {
            selected[id.index()] = true;
        }
        Ok(selected)
    }

    pub(super) fn append(
        &self,
        graph: &mut FrameGraph,
        stage: &mut Vec<Use>,
        ids: &mut [Resource],
        links: &mut Vec<(usize, usize)>,
    ) -> Result<Vec<WindowJob>, String> {
        if let Some(slot) = self.display {
            let index = stage
                .iter()
                .position(|u| u.access == Access::Color && u.resource == ids[slot])
                .ok_or("missing display output")?;
            stage.remove(index);
        }
        let anchor = graph.pass("scene inputs", Pipe::Graphics, stage.clone(), true);
        let mut jobs = Vec::with_capacity(self.len());
        let mut fence = vec![anchor];
        for (index, (job, prefix, packet)) in self.recorded.iter().enumerate() {
            let scope = format!("view {}", index + 1);
            fence = Self::link_producer(graph, ids, prefix, &scope, fence, &mut jobs, links)?;
            let Some(job) = job else { continue };
            let uses = job
                .operands
                .iter()
                .map(|u| ids[u.slot].at(u.range.clone(), u.access));
            let pass = graph.pass(format!("{scope}/{}", job.label), Pipe::Graphics, uses, true);
            if let Some(packet) = *packet {
                // Earlier view transforms own their full pending Bloom suffix.
                let count = prefix
                    .as_ref()
                    .filter(|(_, _, glow)| glow.is_some())
                    .map_or(0, |(prefix, _, _)| prefix.pending);
                links.extend((pass - count..=pass).map(|id| (packet, id)));
            } else {
                graph.recorded(pass);
            }
            for &prior in &fence {
                graph.depends_on(pass, prior)?;
            }
            fence = vec![pass];
        }
        fence = Self::link_producer(graph, ids, &self.producer, "view", fence, &mut jobs, links)?;
        if !self.recorded.is_empty() && self.jobs.is_empty() {
            for &last in &fence {
                let edge = graph.resource("recorded scene", Kind::Token, false);
                graph.tasks[last].uses.push(edge.all(Access::Write));
                stage.push(edge.all(Access::Read));
            }
        }
        let retained = self.retained_draws()?;
        let start = graph
            .tasks
            .len()
            .checked_sub(self.pending_filters())
            .ok_or("unmatched display filters")?;
        for pass in start..graph.tasks.len() {
            // These suffix draws have immutable bind groups but have not
            // opened a render pass yet. Preserve the reduction/expand order.
            graph.tasks[pass].recorded = false;
            jobs.push(WindowJob {
                scene: None,
                pass,
                table: None,
                movable: false,
            });
        }
        for (index, job) in self.jobs.iter().enumerate() {
            if retained.as_ref().is_some_and(|keep| !keep[index]) {
                // Preserve declaration IDs for worker payloads and the inspector.
                // An erased draw has no physical uses or external side effects.
                jobs.push(WindowJob {
                    scene: None,
                    pass: graph.pass(job.label, Pipe::Graphics, [], false),
                    table: None,
                    movable: false,
                });
                continue;
            }
            let mut uses = job
                .operands
                .iter()
                .map(|u| ids[u.slot].at(u.range.clone(), u.access))
                .collect::<Vec<_>>();
            // A table copy and the consuming draw travel in one worker job.
            // Erased draws create neither an upload nor a virtual texture.
            let table = if let Some(size) = job.table {
                let kind = Kind::Image {
                    size,
                    format: wgpu::TextureFormat::Rgba32Float,
                    mips: 1,
                    layers: 1,
                };
                let image = graph.resource("2D light table", kind, false);
                let rows = graph.resource(
                    "2D light rows",
                    Kind::Buffer {
                        bytes: kind.bytes(),
                    },
                    true,
                );
                let copy = graph.pass(
                    "upload 2D light table",
                    Pipe::Copy,
                    [rows.all(Access::CopySrc), image.all(Access::CopyDst)],
                    false,
                );
                for &prior in &fence {
                    graph.depends_on(copy, prior)?;
                }
                uses.push(image.all(Access::Sample));
                Some(image)
            } else {
                None
            };
            let pass = graph.pass(job.label, Pipe::Graphics, uses, true);
            if table.is_none() {
                for &prior in &fence {
                    graph.depends_on(pass, prior)?;
                }
            }
            let movable = table.is_none()
                && (self.display.is_none() || index != 0)
                && job.operands.split_last().is_some_and(|(target, reads)| {
                    target.access == Access::Color
                        && target.range == (0..u64::MAX)
                        && matches!(self.resources[target.slot].1, Kind::Attachment { .. })
                        && reads.iter().all(|u| {
                            u.slot != target.slot
                                && !u.access.writes()
                                && self.resources[u.slot].1 != Kind::Token
                        })
                });
            jobs.push(WindowJob {
                scene: None,
                pass,
                table,
                movable,
            });
        }
        Ok(jobs)
    }
}

#[cfg(not(target_family = "wasm"))]
pub(super) struct WindowOrder {
    pub(super) scene: Option<super::scene::Order>,
    declared: usize,
    passes: Vec<usize>,
    order: Vec<usize>,
    costs: workers::Costs,
    table_indices: Vec<Option<usize>>,
    resident: Vec<Option<std::sync::OnceLock<wgpu::TextureView>>>,
}

#[cfg(not(target_family = "wasm"))]
impl WindowOrder {
    pub fn new(
        plan: &Plan,
        jobs: &[WindowJob],
        count: usize,
        links: Vec<(usize, usize)>,
    ) -> Result<Option<Self>, String> {
        let n = jobs.partition_point(|j| j.scene.is_some());
        let (scene, jobs) = jobs.split_at(n);
        let scene = super::scene::Order::new(plan, scene, count, links)?;
        if jobs.is_empty() && scene.is_none() {
            return Ok(None);
        }
        let order = plan
            .passes
            .iter()
            .filter_map(|p| jobs.binary_search_by_key(&p.index, |job| job.pass).ok())
            .collect::<Vec<_>>();
        let mut check = order.clone();
        check.extend(
            plan.culled
                .iter()
                .filter_map(|(i, _)| jobs.binary_search_by_key(i, |job| job.pass).ok()),
        );
        check.sort_unstable();
        if (!jobs.is_empty() && order.is_empty()) || check.into_iter().ne(0..jobs.len()) {
            return Err("incomplete scene schedule".into());
        }
        // All uses are ordered inside the primary submission. Only the
        // destination view is shared. Upload buffers belong to one encoding.
        // Limit retained tables to 2 MiB per cached window shape.
        let mut room = 2u64 << 20;
        let mut slots = BTreeMap::new();
        let mut resident = Vec::new();
        let mut table_indices = Vec::new();
        if jobs.iter().any(|job| job.table.is_some()) {
            for &job in &order {
                let Some(id) = jobs[job].table else {
                    table_indices.push(None);
                    continue;
                };
                let life = plan.lifetime(id).ok_or("missing window table lifetime")?;
                let slot = life.slot.ok_or("missing window table slot")?;
                let index = *slots.entry(slot).or_insert_with(|| {
                    let retain = life.bytes <= room;
                    if retain {
                        room -= life.bytes;
                    }
                    resident.push(retain.then(std::sync::OnceLock::new));
                    resident.len() - 1
                });
                table_indices.push(Some(index));
            }
        }
        Ok(Some(Self {
            scene,
            table_indices,
            resident,
            declared: jobs.len(),
            passes: order.iter().map(|&i| jobs[i].pass).collect(),
            costs: workers::Costs::new(order.len()),
            order,
        }))
    }
}

#[cfg(not(target_family = "wasm"))]
enum Work {
    Bloom(crate::scene3d::BloomDraw),
    Display(crate::scene3d::DisplayDraw),
    Draw(Pass),
}
#[cfg(not(target_family = "wasm"))]
impl Work {
    fn encode(
        self,
        d: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        table: Option<&std::sync::OnceLock<wgpu::TextureView>>,
    ) {
        match self {
            Self::Bloom(v) => v.encode(encoder),
            Self::Display(v) => v.encode(encoder),
            Self::Draw(Pass::Shader(draw)) => draw.encode_with_table(d, encoder, table),
            Self::Draw(v) => v.encode(d, encoder),
        }
    }
}
#[cfg(not(target_family = "wasm"))]
impl PreparedSubmission {
    pub(crate) fn record_window(
        &self,
        device: &wgpu::Device,
        mut scene: Option<wgpu::CommandEncoder>,
        mut display: Option<crate::scene3d::DisplayDraw>,
        passes: Vec<Pass>,
    ) -> (Option<wgpu::CommandBuffer>, Vec<wgpu::CommandBuffer>) {
        use std::time::Instant;
        use xrack_painter::renderer::timing;
        let filters = display.as_mut().map_or_else(Vec::new, |d| d.take_filters());
        let count = filters.len() + passes.len() + usize::from(display.is_some());
        let tasks = filters
            .into_iter()
            .map(Work::Bloom)
            .chain(display.into_iter().map(Work::Display))
            .chain(passes.into_iter().map(Work::Draw));
        let Some(plan) = self
            .window_order()
            .filter(|p| (count > 1 || !p.resident.is_empty()) && p.declared == count)
        else {
            for task in tasks {
                task.encode(
                    device,
                    scene.get_or_insert_with(|| device.create_command_encoder(&Default::default())),
                    None,
                );
            }
            return (scene.map(wgpu::CommandEncoder::finish), Vec::new());
        };
        let width = match std::env::var("XRACK_RDG_PARALLEL").as_deref() {
            Ok("0") => 1,
            Ok("1") => 2,
            _ if adaptive() => 0,
            _ => 1,
        };
        let start = Instant::now();
        let schedule = plan.costs.schedule(width);
        let trace = workers::Timeline::new(start, schedule.ranges.len());
        let scratch = plan
            .resident
            .iter()
            .map(|slot| slot.is_none().then(std::sync::OnceLock::new))
            .collect::<Vec<_>>();
        let mut payload = tasks.map(Some).collect::<Vec<_>>();
        let mut chunks = schedule
            .ranges
            .iter()
            .enumerate()
            .map(|(i, range)| {
                let work = range
                    .clone()
                    .filter_map(|i| payload[plan.order[i]].take())
                    .collect::<Vec<_>>();
                // The existing encoder belongs to the first range only.
                (range.start, work, scene.take(), None, i)
            })
            .collect::<Vec<_>>();
        let draw = |chunk: &mut (
            usize,
            Vec<Work>,
            Option<wgpu::CommandEncoder>,
            Option<wgpu::CommandBuffer>,
            usize,
        )| {
            let _span = trace.as_ref().map(|t| t.begin(chunk.4));
            let mut encoder = chunk
                .2
                .take()
                .unwrap_or_else(|| device.create_command_encoder(&Default::default()));
            for (i, op) in chunk.1.drain(..).enumerate() {
                let t = Instant::now();
                let table = plan
                    .table_indices
                    .get(chunk.0 + i)
                    .copied()
                    .flatten()
                    .and_then(|slot| plan.resident[slot].as_ref().or(scratch[slot].as_ref()));
                op.encode(device, &mut encoder, table);
                plan.costs
                    .observe(chunk.0 + i, t.elapsed().as_nanos() as u64);
            }
            chunk.3 = Some(encoder.finish());
        };
        if chunks.len() > 1
            && let Some(pool) = workers::pool()
            && let Some((first, rest)) = chunks.split_first_mut()
        {
            let snapshot = timing::snapshot();
            pool.in_place_scope(|scope| {
                for task in rest {
                    let time = snapshot.clone();
                    let work = &draw;
                    scope.spawn(move |_| {
                        let _scope = time.enter();
                        work(task);
                    });
                }
                draw(first);
            });
        } else {
            for job in &mut chunks {
                draw(job);
            }
        }
        let elapsed = start.elapsed().as_nanos() as u64;
        plan.costs.finish(&schedule, elapsed);
        if let Some(trace) = trace
            && let Some(graph) = self.planned()
        {
            trace
                .bind(graph, |i| plan.passes[schedule.ranges[i].clone()].to_vec())
                .report(
                    "recording",
                    "window composition",
                    |i| [schedule.ranges[i].start, schedule.ranges[i].end],
                    &[],
                );
        }
        let mut commands = chunks.into_iter().filter_map(|v| v.3);
        (commands.next(), commands.collect())
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
#[ignore = "requires GPU window recording"]
fn rdg_window_graph_records_complete_composition_chunks_in_order() -> Result<(), String> {
    use crate::render_graph::{Stage, Submission};
    let renderer = crate::rdg::tests::renderer()?;
    let d = &renderer.device;
    let make = || {
        d.create_texture(&wgpu::TextureDescriptor {
            label: Some("window packet"),
            size: wgpu::Extent3d {
                width: 64,
                height: 48,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    };
    let target = make();
    let side = make();
    let same = target.clone();
    let mut catalog = Catalog::default();
    let slot = catalog.texture(&target, "window target");
    assert_eq!(
        catalog.painter_target(&target, Stage::Rounded, true),
        Some(slot)
    );
    assert_eq!(catalog.painter_target(&side, Stage::Rounded, true), Some(1));
    assert_eq!(catalog.painter_target(&same, Stage::Rounded, true), None);
    assert_eq!(
        catalog.painter_target(&same, Stage::Canvas, true),
        Some(slot)
    );
    assert_eq!(
        catalog.painter_target(&target, Stage::Canvas, false),
        Some(slot)
    );
    assert_eq!(catalog.desc.len(), 2);
    let passes = [
        (&target, 0xff0000ff),
        (&side, 0x0000ffff),
        (&target, 0x00ff00ff),
    ]
    .map(|(target, color)| Pass::Layers {
        target: target.clone(),
        view: target.create_view(&Default::default()),
        background: xrack_runtime::Color(color),
        ops: vec![],
    })
    .into_iter()
    .collect::<Vec<_>>();
    let shape = WindowShape::describe(&target, None, &[], &passes, [None; 3], [None; 2], None)
        .ok_or("missing window jobs")?;
    let mut cache = Submissions::default();
    let stages = [(Stage::Scene, true), (Stage::Canvas, true)];
    let layout = Attachments {
        canvas: Some(Kind::attachment(&target)),
        ..Default::default()
    };
    let (plan, report) = capture(|| cache.prepare(&stages, layout, true, Some(shape.clone())));
    report.save_test("window-versions")?;
    let second = cache.prepare(&stages, layout, true, Some(shape));
    let a = plan.planned().ok_or("no window graph")?;
    assert!(std::ptr::eq(a, second.planned().ok_or("no cached plan")?));
    let jobs = a
        .passes
        .iter()
        .filter(|p| p.name == "cached layers")
        .collect::<Vec<_>>();
    let optimized = crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native;
    assert_eq!(jobs.len(), if optimized { 2 } else { 3 });
    let order = plan.window_order().ok_or("no recording order")?;
    if optimized {
        assert_eq!(order.order, [1, 2]);
        assert_eq!(
            a.culled
                .iter()
                .filter(|(_, name)| name == "cached layers")
                .count(),
            1
        );
    } else {
        assert_eq!(order.order, [0, 1, 2]);
        assert!(jobs[2].dependencies.contains(&jobs[0].index));
    }
    let canvas = a
        .passes
        .iter()
        .find(|p| p.name == "Canvas")
        .ok_or("missing canvas")?;
    assert!(
        canvas
            .dependencies
            .contains(&jobs.last().ok_or("missing output")?.index)
    );
    let (first, later) = plan.record_window(d, None, None, passes);
    println!(
        "window graph {} stages, {} command buffers",
        a.passes.len(),
        1 + later.len()
    );
    if std::env::var("XRACK_RDG_PARALLEL").as_deref() == Ok("1") && workers::pool().is_some() {
        assert_eq!(later.len(), 1);
    }
    let batch = Submission::default()
        .set(Stage::Scene, first)
        .append(Stage::Scene, later);
    let order = plan.order(batch.mask());
    batch.submit_planned(&renderer.queue, order);
    let frame = crate::PixelReadback::begin(d, &renderer.queue, &target)
        .wait(d)
        .map_err(|e| e.to_string())?;
    assert!(frame.chunks_exact(4).all(|v| v == [0, 255, 0, 255]));
    let other = crate::PixelReadback::begin(d, &renderer.queue, &side)
        .wait(d)
        .map_err(|e| e.to_string())?;
    assert!(other.chunks_exact(4).all(|v| v == [0, 0, 255, 255]));
    Ok(())
}

#[test]
fn rdg_window_culling_preserves_intermediate_readers_and_partial_views() -> Result<(), String> {
    use wgpu::TextureFormat::Rgba8Unorm;
    let kind = Kind::Attachment {
        size: [80, 60],
        format: Rgba8Unorm,
        samples: 1,
    };
    let draw = |src: Option<usize>, dst| Job {
        label: "window",
        table: None,
        operands: src
            .into_iter()
            .map(|slot| Operand {
                slot,
                access: Access::Sample,
                range: 0..u64::MAX,
            })
            .chain([Operand {
                slot: dst,
                access: Access::Color,
                range: 0..u64::MAX,
            }])
            .collect(),
    };
    let mut shape = WindowShape {
        scene_count: 0,
        resources: vec![("a", kind), ("b", kind), ("c", kind)],
        jobs: vec![
            draw(None, 0),
            draw(Some(0), 1),
            draw(Some(1), 2),
            draw(None, 0),
            draw(None, 1),
        ],
        canvas: 2,
        display: None,
        producer: None,
        recorded: vec![],
        packets: vec![],
        atlases: [None; 2],
        readback: None,
    };
    if crate::RenderOptimizer::configured() == crate::RenderOptimizer::Native {
        assert!(shape.retained_draws()?.is_none());
        return Ok(());
    }
    // A0 and B0 reach C0, which remains observable at the handoff.
    assert_eq!(shape.retained_draws()?, Some(vec![true; 5]));
    shape.jobs.push(draw(None, 2));
    assert_eq!(
        shape.retained_draws()?,
        Some(vec![false, false, false, true, true, true])
    );
    shape.jobs[5].operands[0].access = Access::ColorLoad;
    assert!(shape.retained_draws()?.is_none());
    shape.jobs[5] = draw(None, 2);
    shape.resources[0].1 = Kind::Image {
        size: [80, 60],
        format: Rgba8Unorm,
        mips: 2,
        layers: 1,
    };
    assert!(shape.retained_draws()?.is_none());
    Ok(())
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn rdg_linked_prefix_keeps_real_branches_and_frontier() -> Result<(), String> {
    let kind = Kind::Attachment {
        size: [32, 32],
        format: wgpu::TextureFormat::Rgba8Unorm,
        samples: 1,
    };
    let mut child = FrameGraph::default();
    let ao = child.resource("AO", Kind::Buffer { bytes: 4 }, true);
    let output = child.resource("output", kind, true);
    let depth = child.resource("depth", kind, true);
    child.pass(
        "independent",
        Pipe::Compute,
        [ao.all(Access::StorageWrite)],
        false,
    );
    child.pass("depth", Pipe::Graphics, [depth.all(Access::Color)], false);
    child.pass(
        "draw",
        Pipe::Graphics,
        [depth.all(Access::Sample), output.all(Access::Color)],
        true,
    );
    let prefix = FrozenScene::new(child, output, 3, None);
    let mut g = FrameGraph::default();
    let anchor = g.pass("uploads", Pipe::Copy, [], true);
    let mut ids = [g.resource("surface", kind, true)];
    let tails = WindowShape::link_producer(
        &mut g,
        &mut ids,
        &Some((prefix, 0, None)),
        "view",
        vec![anchor],
        &mut Vec::new(),
        &mut Vec::new(),
    )?;
    assert_eq!(tails, [1, 3]);
    let display = g.pass(
        "display",
        Pipe::Graphics,
        [ids[0].all(Access::Sample)],
        true,
    );
    for id in tails {
        g.depends_on(display, id)?;
    }
    let plan = g.compile(true)?;
    assert_eq!(plan.passes[2].dependencies, [anchor]);
    assert_eq!(plan.passes[1].wave, plan.passes[2].wave);
    assert!(
        plan.passes[1..4]
            .iter()
            .all(|p| p.recorded && !p.on_compute)
    );
    assert!(!plan.passes[4].recorded);
    assert_eq!(plan.passes[4].dependencies, [1, 3]);
    Ok(())
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn rdg_window_light_table_lifetimes_follow_actual_draws() -> Result<(), String> {
    let kind = Kind::Attachment {
        size: [64, 64],
        format: wgpu::TextureFormat::Rgba8Unorm,
        samples: 1,
    };
    let jobs = [1, 1, 2, 1024]
        .into_iter()
        .enumerate()
        .map(|(slot, height)| Job {
            label: "2D shader",
            table: Some([256, height]),
            operands: vec![Operand {
                slot,
                range: 0..u64::MAX,
                access: Access::Color,
            }],
        })
        .collect();
    let shape = WindowShape {
        scene_count: 0,
        resources: vec![("color", kind); 4],
        canvas: 0,
        display: None,
        producer: None,
        jobs,
        recorded: vec![],
        packets: vec![],
        atlases: [None; 2],
        readback: None,
    };
    let mut g = FrameGraph::default();
    let mut ids = shape.resources(&mut g, &BTreeMap::new())?;
    let jobs = shape.append(&mut g, &mut Vec::new(), &mut ids, &mut Vec::new())?;
    let plan = g.compile(false)?;
    let order = WindowOrder::new(&plan, &jobs, 0, Vec::new())?.ok_or("missing shader work")?;
    assert_eq!(order.table_indices, [Some(0), Some(0), Some(1), Some(2)]);
    assert!(order.resident[0].is_some() && order.resident[2].is_none());
    assert_eq!(plan.logical_bytes - plan.allocated_bytes, 4096);
    assert_eq!(
        plan.passes.iter().filter(|p| p.pipe == Pipe::Copy).count(),
        4
    );
    for job in jobs {
        let table = job.table.ok_or("missing table")?;
        let life = plan.lifetime(table).ok_or("missing light table layout")?;
        assert_eq!(life.last, life.first + 1);
        assert!(
            plan.passes[life.last]
                .dependencies
                .contains(&plan.passes[life.first].index)
        );
    }
    Ok(())
}
