//! Physical pass construction for typed, single-queue work. A compute pass
//! retains a dispatch boundary for every kernel. A render pass can continue
//! only on the same attachments with a load, with no storage write or alias
//! handoff anywhere inside it. Opaque callbacks still use Arena::encode.
use super::*;
use crate::viewport_gpu_timing as timing;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub struct Dispatch<'a> {
    pub pipeline: &'a wgpu::ComputePipeline,
    /// One binding set per group, in group-index order.
    pub groups: &'a [wgpu::BindGroup],
    pub grid: [u32; 3],
}

pub struct ColorTarget<'a> {
    pub view: &'a wgpu::TextureView,
    pub resolve: Option<&'a wgpu::TextureView>,
    /// None loads the preceding contents. The last draw determines store intent.
    pub clear: Option<wgpu::Color>,
}

#[derive(Clone, Copy)]
pub struct DepthTarget<'a> {
    pub view: &'a wgpu::TextureView,
    /// None for loaded or read-only depth, as declared by the graph.
    pub clear: Option<f32>,
}

pub struct Draw<'a> {
    pub depth: Option<DepthTarget<'a>>,
    pub pipeline: &'a wgpu::RenderPipeline,
    pub groups: &'a [wgpu::BindGroup],
    pub targets: &'a [ColorTarget<'a>],
    pub vertices: Range<u32>,
    pub instances: Range<u32>,
}

pub enum Command<'a> {
    Compute(Dispatch<'a>),
    Color(Draw<'a>),
    Copy {
        src: &'a wgpu::Buffer,
        from: u64,
        dst: &'a wgpu::Buffer,
        to: u64,
        bytes: u64,
    },
    /// A placeholder at the declaration index of a dead task.
    Culled,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatchStats {
    pub logical: usize,
    pub compute: usize,
    pub raster: usize,
    pub copies: usize,
}
impl BatchStats {
    pub fn physical(self) -> usize {
        self.compute + self.raster + self.copies
    }
}

#[derive(PartialEq)]
struct Target {
    resource: Resource,
    range: Range<u64>,
    load: bool,
    discard: bool,
    read_only: bool,
    resolve: bool,
    kind: Kind,
}
impl Target {
    fn continues(&self, previous: &Self) -> bool {
        self.load
            && !previous.discard
            && !previous.resolve
            && self.read_only == previous.read_only
            && self.resource == previous.resource
            && self.range == previous.range
    }
    fn matches(&self, v: &wgpu::TextureView) -> bool {
        let t = v.texture();
        match self.kind {
            Kind::Attachment {
                size,
                format,
                samples,
            } => {
                size == [t.width(), t.height()]
                    && format == t.format()
                    && samples == t.sample_count()
            }
            Kind::Image {
                size,
                format,
                layers,
                mips,
            } => {
                size == [t.width(), t.height()]
                    && format == t.format()
                    && t.sample_count() == 1
                    && t.depth_or_array_layers() == layers
                    && t.mip_level_count() == mips
            }
            _ => false,
        }
    }
    fn store(&self) -> wgpu::StoreOp {
        if self.discard {
            wgpu::StoreOp::Discard
        } else {
            wgpu::StoreOp::Store
        }
    }
}
struct Step {
    index: usize,
    name: String,
    pipe: Pipe,
    targets: Vec<Target>,
    depth: Option<Target>,
    may_continue: bool,
    mergeable: bool,
}
impl Step {
    fn build(plan: &Plan, p: &Scheduled, previous: Option<&Self>) -> Result<Self, String> {
        let mut depth = None;
        let mut targets = Vec::new();
        let mut mergeable = p.pipe != Pipe::Copy;
        for u in &p.uses {
            let desc = plan.lifetime(u.resource).ok_or("foreign pass resource")?;
            if p.resolves.iter().any(|&(_, dst)| dst == u.resource) {
                continue;
            }
            if matches!(
                u.access,
                Access::Color
                    | Access::ColorLoad
                    | Access::DepthRead
                    | Access::DepthLoad
                    | Access::DepthWrite
            ) {
                let end = u.range.end.min(desc.kind.units());
                if end != u.range.start + 1 {
                    return Err("raster commands require single views".into());
                }
                let target = Target {
                    resource: u.resource,
                    range: u.range.start..end,
                    kind: desc.kind,
                    load: matches!(
                        u.access,
                        Access::ColorLoad | Access::DepthLoad | Access::DepthRead
                    ),
                    discard: p.discard.contains(&u.resource),
                    read_only: u.access == Access::DepthRead,
                    resolve: p.resolves.iter().any(|&(src, _)| src == u.resource),
                };
                if matches!(u.access, Access::Color | Access::ColorLoad) {
                    targets.push(target);
                } else if depth.replace(target).is_some() {
                    return Err("multiple depth targets".into());
                }
            } else if p.pipe == Pipe::Graphics && u.access.writes() {
                mergeable = false;
            }
        }
        if p.pipe == Pipe::Graphics
            && ((targets.is_empty() && depth.is_none()) || targets.len() > 8)
        {
            return Err("invalid raster attachment count".into());
        }
        let may_continue = mergeable
            && p.barriers
                .iter()
                .all(|b| b.alias.is_none() && !(b.to == Access::Color && b.from.is_some()))
            && previous.is_some_and(|previous| {
                previous.mergeable
                    && p.pipe == previous.pipe
                    && targets.len() == previous.targets.len()
                    && targets
                        .iter()
                        .zip(&previous.targets)
                        .all(|(b, a)| b.continues(a))
                    && match (&depth, &previous.depth) {
                        (Some(b), Some(a)) => b.continues(a),
                        (None, None) => true,
                        _ => false,
                    }
            });
        Ok(Self {
            index: p.index,
            name: p.name.clone(),
            pipe: p.pipe,
            targets,
            depth,
            may_continue,
            mergeable,
        })
    }
}

/// A resolve attachment belongs to the entire physical render pass. Reserve
/// it at the earliest possible start before choosing native heap offsets.
/// A later barrier or explicit timing cut can only shorten that lifetime.
pub(super) fn raster_starts(plan: &Plan) -> Vec<usize> {
    let mut starts = Vec::with_capacity(plan.passes.len());
    let mut previous = None;
    let mut start = 0;
    for (i, p) in plan.passes.iter().enumerate() {
        let current = if p.pipe == Pipe::Graphics && !p.on_compute {
            Step::build(plan, p, previous.as_ref()).ok()
        } else {
            None
        };
        if !current.as_ref().is_some_and(|step| step.may_continue) || !p.waits.is_empty() {
            start = i;
        }
        starts.push(start);
        previous = current;
    }
    starts
}

/// The sealed executor owns each view, so equal IDs and ranges refer to
/// the same attachment. A whole-array clear is never a single raster step.
pub(super) fn joined_draws(
    plan: &Plan,
    epochs: &BTreeSet<usize>,
    cuts: &BTreeSet<usize>,
) -> BTreeSet<usize> {
    let mut defer = BTreeSet::new();
    let mut previous: Option<Step> = None;
    for (position, pass) in plan.passes.iter().enumerate() {
        if epochs.contains(&position) || cuts.contains(&pass.index) {
            previous = None;
        }
        let current = if pass.pipe == Pipe::Graphics {
            Step::build(plan, pass, previous.as_ref())
                .ok()
                .filter(|s| s.targets.len() == 1)
        } else {
            None
        };
        if let Some(prior) = &previous
            && current.as_ref().is_some_and(|s| s.may_continue)
        {
            defer.insert(prior.index);
        }
        previous = current;
    }
    defer
}

/// A native queue transfer, physical alias or opaque callback is a hard
/// boundary. The same attachment checks apply to every MRT configuration.
pub(super) fn joined_programs(arena: &Arena, cuts: &BTreeSet<usize>) -> BTreeSet<usize> {
    let plan = arena.plan();
    let mut defer = BTreeSet::new();
    let mut previous: Option<Step> = None;
    for (pos, p) in plan.passes.iter().enumerate() {
        if !p.waits.is_empty() || cuts.contains(&pos) {
            previous = None
        }
        let current =
            if matches!(arena.tasks[p.index].program, Some(Program::Shader(_))) && !p.on_compute {
                Step::build(plan, p, previous.as_ref()).ok()
            } else {
                None
            };
        if let Some(prior) = &previous
            && current.as_ref().is_some_and(|s| s.may_continue)
        {
            defer.insert(prior.index);
        }
        previous = current;
    }
    defer
}

/// Count potential command groups using the encoder's attachment, resolve
/// and alias rules. A host callback with no typed targets is a hard break.
pub(super) fn groups(plan: &Plan) -> usize {
    let mut previous = None;
    let mut count = 0;
    for pass in &plan.passes {
        let step = Step::build(plan, pass, previous.as_ref()).ok();
        if step.as_ref().is_none_or(|s| !s.may_continue) {
            count += 1;
        }
        previous = step;
    }
    count
}

impl FrameGraph {
    /// A load identifies a possible continuation even when unrelated work
    /// separates two producers. Rank the chain by its first writer, then
    /// rebuild the exact resource layout and verify all attachments. No
    /// candidate can cross an import write or opaque side effect.
    pub(super) fn continuation_order(
        &self,
        live: &[usize],
        edges: &[BTreeSet<usize>],
    ) -> Option<Vec<usize>> {
        use std::cmp::Reverse;
        if !live.iter().any(|&i| {
            let task = &self.tasks[i];
            task.pipe == Pipe::Graphics
                && task
                    .uses
                    .iter()
                    .any(|u| matches!(u.access, Access::ColorLoad | Access::DepthLoad))
        }) {
            return None;
        }
        let mut writers = BTreeMap::new();
        let mut head = vec![0; self.tasks.len()];
        let mut separated = false;
        for (pos, &i) in live.iter().enumerate() {
            head[i] = pos;
            let task = &self.tasks[i];
            if task.pipe != Pipe::Graphics {
                continue;
            }
            let Some(target) = task.uses.iter().find(|u| {
                matches!(
                    u.access,
                    Access::Color | Access::ColorLoad | Access::DepthLoad | Access::DepthWrite
                ) && !task.resolves.iter().any(|&(_, dst)| dst == u.resource)
            }) else {
                continue;
            };
            let range = target
                .range
                .end
                .min(self.resources[target.resource.0].kind.units());
            let key = (target.resource, target.range.start, range);
            if let Some((first, last)) = writers.get(&key).copied()
                && matches!(target.access, Access::ColorLoad | Access::DepthLoad)
            {
                head[i] = first;
                separated |= pos > last + 1;
            }
            writers.insert(key, (head[i], pos));
        }
        if !separated {
            return None;
        }
        self.ready_order(live, edges, |i| Reverse(head[i]))
            .filter(|order| order != live)
    }
}

pub struct BatchPlan {
    steps: Vec<Step>,
    count: usize,
}

impl FrameGraph {
    /// Compile pass boundaries once per validated schedule. Use cuts for
    /// timestamps, explicit barriers, debug isolation and host-visible effects.
    pub fn recording_plan(&self, plan: &Plan, cuts: &[usize]) -> Result<BatchPlan, String> {
        let cuts: BTreeSet<_> = cuts.iter().copied().collect();
        if cuts.iter().any(|&cut| cut >= self.tasks.len()) {
            return Err("unknown pass cut".into());
        }
        let mut steps: Vec<Step> = Vec::with_capacity(plan.passes.len());
        let mut seen = BTreeSet::new();
        for p in &plan.passes {
            let task = self.tasks.get(p.index).ok_or("unknown scheduled pass")?;
            if !seen.insert(p.index)
                || task.pipe != p.pipe
                || task.name != p.name
                || task.uses != p.uses
                || task.resolves != p.resolves
                || task.discard != p.discard
                || !p.waits.is_empty()
                || task.uses.iter().any(|u| {
                    self.resources
                        .get(u.resource.0)
                        .is_none_or(|desc| desc.id != u.resource)
                })
                || p.dependencies.iter().any(|id| !seen.contains(id))
            {
                return Err(format!("invalid single-queue schedule for {}", p.name));
            }
            let prior = steps.last().filter(|_| !cuts.contains(&p.index));
            steps.push(Step::build(plan, p, prior)?);
        }
        Ok(BatchPlan {
            steps,
            count: self.tasks.len(),
        })
    }
}

impl BatchPlan {
    pub fn physical_count(&self) -> usize {
        self.steps.iter().filter(|s| !s.may_continue).count()
    }

    /// Commands are indexed by declaration. Validate the entire packet before
    /// opening a pass. No push constants, timestamps or stateful callbacks can
    /// leak across a merged boundary in this API.
    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        commands: &[Command<'_>],
        merge: bool,
    ) -> Result<BatchStats, String> {
        if commands.len() != self.count {
            return Err("incomplete recording packet".into());
        }
        for step in &self.steps {
            let valid = match (&commands[step.index], step.pipe) {
                (Command::Compute(_), Pipe::Compute) => true,
                (Command::Color(draw), Pipe::Graphics) => {
                    draw.targets.len() == step.targets.len()
                        && draw.targets.iter().zip(&step.targets).all(|(v, t)| {
                            v.clear.is_none() == t.load
                                && t.matches(v.view)
                                && v.resolve.is_some() == t.resolve
                                && v.resolve.is_none_or(|r| {
                                    r.texture().sample_count() == 1
                                        && r.texture().format() == v.view.texture().format()
                                        && r.texture().size() == v.view.texture().size()
                                })
                        })
                        && match (&step.depth, draw.depth) {
                            (Some(t), Some(d)) => t.matches(d.view) && d.clear.is_none() == t.load,
                            (None, None) => true,
                            _ => false,
                        }
                }
                (
                    Command::Copy {
                        src,
                        from,
                        dst,
                        to,
                        bytes,
                    },
                    Pipe::Copy,
                ) => {
                    src != dst
                        && *bytes > 0
                        && [from, to, bytes].iter().all(|v| v.is_multiple_of(4))
                        && from.checked_add(*bytes).is_some_and(|v| v <= src.size())
                        && to.checked_add(*bytes).is_some_and(|v| v <= dst.size())
                }
                _ => false,
            };
            if !valid {
                return Err(format!("incompatible command for {}", step.name));
            }
        }
        let mut stats = BatchStats {
            logical: self.steps.len(),
            ..Default::default()
        };
        let mut remaining = &self.steps[..];
        while let Some(first) = remaining.first() {
            let cmd = &commands[first.index];
            let mut end = 1;
            if merge {
                while let Some(next) = remaining.get(end).filter(|s| s.may_continue) {
                    if let (Command::Color(a), Command::Color(b)) = (cmd, &commands[next.index])
                        && (a
                            .targets
                            .iter()
                            .zip(b.targets)
                            .any(|(a, b)| a.view != b.view)
                            || a.depth.map(|v| v.view) != b.depth.map(|v| v.view))
                    {
                        break;
                    }
                    end += 1;
                }
            }
            let group = &remaining[..end];
            match cmd {
                Command::Compute(_) => {
                    dispatches(
                        encoder,
                        &first.name,
                        group.iter().map(|s| match commands[s.index] {
                            Command::Compute(c) => c,
                            _ => unreachable!("validated dispatch sequence"),
                        }),
                    );
                    stats.compute += 1;
                }
                Command::Color(draw) => {
                    let mut colors = [const { None }; 8];
                    let last = &group[end - 1];
                    let Command::Color(finish) = &commands[last.index] else {
                        unreachable!("validated raster group")
                    };
                    for (i, (out, target)) in colors.iter_mut().zip(draw.targets).enumerate() {
                        *out = Some(wgpu::RenderPassColorAttachment {
                            view: target.view,
                            depth_slice: None,
                            resolve_target: finish.targets[i].resolve,
                            ops: wgpu::Operations {
                                load: target.clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                                store: last.targets[i].store(),
                            },
                        });
                    }
                    let mut pass = timing::render_pass(
                        encoder,
                        &wgpu::RenderPassDescriptor {
                            label: Some(&first.name),
                            color_attachments: &colors[..draw.targets.len()],
                            depth_stencil_attachment: draw.depth.zip(last.depth.as_ref()).map(
                                |(d, state)| wgpu::RenderPassDepthStencilAttachment {
                                    view: d.view,
                                    stencil_ops: None,
                                    depth_ops: (!state.read_only).then_some(wgpu::Operations {
                                        load: d
                                            .clear
                                            .map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                                        store: state.store(),
                                    }),
                                },
                            ),
                            ..Default::default()
                        },
                    );
                    for step in group {
                        let Command::Color(draw) = &commands[step.index] else {
                            unreachable!("validated color sequence")
                        };
                        pass.set_pipeline(draw.pipeline);
                        for (i, bg) in draw.groups.iter().enumerate() {
                            pass.set_bind_group(i as u32, bg, &[]);
                        }
                        pass.draw(draw.vertices.clone(), draw.instances.clone());
                    }
                    stats.raster += 1;
                }
                Command::Copy {
                    src,
                    from,
                    dst,
                    to,
                    bytes,
                } => {
                    encoder.copy_buffer_to_buffer(src, *from, dst, *to, *bytes);
                    stats.copies += 1;
                }
                Command::Culled => unreachable!("live operations were validated"),
            }
            remaining = &remaining[end..];
        }
        event(|| {
            serde_json::json!({"type":"batch","logical":stats.logical,"physical":stats.physical(),
            "compute":stats.compute,"raster":stats.raster,"copies":stats.copies,
            "passes":self.steps.iter().map(|s|s.name.as_str()).collect::<Vec<_>>() })
        });
        Ok(stats)
    }

    /// Allocation-free variant for a compiled, compute-only region.
    pub fn encode_compute<'a>(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        label: &str,
        merge: bool,
        command: impl Fn(usize) -> Dispatch<'a>,
    ) -> Result<usize, String> {
        if self.steps.iter().any(|s| s.pipe != Pipe::Compute) {
            return Err("expected a compute-only schedule".into());
        }
        let mut groups = 0;
        let mut rest = &self.steps[..];
        while let Some(first) = rest.first() {
            let end = if merge {
                1 + rest[1..].iter().take_while(|s| s.may_continue).count()
            } else {
                1
            };
            dispatches(
                encoder,
                if end > 1 { label } else { &first.name },
                rest[..end].iter().map(|p| command(p.index)),
            );
            groups += 1;
            rest = &rest[end..];
        }
        event(|| {
            serde_json::json!({"type":"batch","logical":self.steps.len(),"physical":groups,"compute":groups,
            "passes":self.steps.iter().map(|s|s.name.as_str()).collect::<Vec<_>>() })
        });
        Ok(groups)
    }
}

/// Record an already validated, contiguous group without host operations.
pub(crate) fn dispatches<'a>(
    encoder: &mut wgpu::CommandEncoder,
    label: &str,
    steps: impl IntoIterator<Item = Dispatch<'a>>,
) {
    let mut pass = timing::compute_pass(
        encoder,
        &wgpu::ComputePassDescriptor {
            label: Some(label),
            timestamp_writes: None,
        },
    );
    for op in steps {
        pass.set_pipeline(op.pipeline);
        for (i, bg) in op.groups.iter().enumerate() {
            pass.set_bind_group(i as u32, bg, &[]);
        }
        let [x, y, z] = op.grid;
        pass.dispatch_workgroups(x, y, z);
    }
}
