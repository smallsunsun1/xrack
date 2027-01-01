//! Every binding describes the resource at this dispatch. Persistent maps
//! are imports, including maps written here and read in a later frame.
use super::*;

pub(crate) enum Input {
    Buffer(wgpu::Buffer),
    Texture(wgpu::Texture),
    Parameters(Parameters),
}

impl Input {
    fn kind(&self) -> Kind {
        match self {
            Self::Buffer(b) => Kind::Buffer { bytes: b.size() },
            Self::Texture(t) => Kind::attachment(t),
            Self::Parameters(p) => Kind::Buffer { bytes: p.size() },
        }
    }
    fn bind(&self, a: &mut OverlapArena, id: Resource) -> Result<(), String> {
        match self {
            Self::Buffer(b) => a.import_buffer(id, b),
            Self::Texture(t) => a.import_texture(id, t),
            Self::Parameters(p) => a.import_buffer(id, p.buffer()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Call {
    pub source: &'static str,
    pub entry: &'static str,
    pub bindings: Vec<(u32, usize)>,
    pub groups: [u32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Purpose {
    Occlusion,
    LightGrid,
    Geometry,
}

pub(crate) struct Request {
    pub purpose: Purpose,
    pub inputs: Vec<Input>,
    pub calls: Vec<Call>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Key {
    purpose: Purpose,
    calls: Vec<Call>,
    resources: Vec<Kind>,
    draws: usize,
    graphics: Producer,
    clear: bool,
    copy: bool,
}
pub(super) enum Slot {
    Cold,
    Rejected(String),
    Ready(Box<Program>),
}

pub(super) struct Program {
    pub arena: OverlapArena,
    pub inputs: Vec<Resource>,
    pub graphics: usize,
    pub clear: Option<usize>,
    pub tail: Option<usize>,
    pub kernels: Vec<usize>,
}

impl Key {
    pub fn minimum_bytes(&self) -> u64 {
        // All inputs of a dispatch are simultaneously live. Shared read
        // bindings only need one snapshot. Connected chains can reuse
        // scratch, so take a maximum here and verify the final layout too.
        self.calls
            .iter()
            .filter(|call| self.purpose != Purpose::Geometry || call.entry == "classify_triangles")
            .map(|call| {
                let ids = call
                    .bindings
                    .iter()
                    .map(|&(_, i)| i)
                    .collect::<BTreeSet<_>>();
                ids.into_iter()
                    .filter_map(|i| self.resources.get(i))
                    .fold(0u64, |total, k| total.saturating_add(k.bytes()))
            })
            .max()
            .unwrap_or(0)
    }
    pub fn compile(&self, lane: &ComputeLane, budget: GraphBudget) -> Result<Program, String> {
        let mut g = FrameGraph::default();
        let inputs = self
            .resources
            .iter()
            .enumerate()
            .map(|(i, &k)| g.resource(format!("scene binding {i}"), k, true))
            .collect::<Vec<_>>();
        let (&target, bindings) = inputs.split_last().ok_or("missing graphics target")?;
        let clear = if !self.clear {
            None
        } else {
            match self.purpose {
                Purpose::Occlusion => None,
                Purpose::LightGrid => Some(g.pass(
                    "clear cluster masks",
                    Pipe::Copy,
                    [bindings.get(1).ok_or("missing masks")?.all(Access::CopyDst)],
                    true,
                )),
                Purpose::Geometry => {
                    let masks = self
                        .calls
                        .iter()
                        .filter(|c| c.entry == "classify_triangles")
                        .map(|c| {
                            c.bindings
                                .iter()
                                .find(|(b, _)| *b == 5)
                                .and_then(|&(_, i)| bindings.get(i))
                                .map(|v| v.all(Access::CopyDst))
                                .ok_or("missing geometry masks")
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    if masks.is_empty() {
                        return Err("empty geometry batch".into());
                    }
                    Some(g.pass("clear triangle masks", Pipe::Copy, masks, true))
                }
            }
        };
        let mut kernels = Vec::new();
        let count = if self.purpose == Purpose::Geometry {
            if self.calls.is_empty() || !self.calls.len().is_multiple_of(3) {
                return Err("incomplete visibility packet".into());
            }
            self.calls.len() / 3
        } else {
            self.calls.len()
        };
        let dispatch = |g: &mut FrameGraph, call: &Call| -> Result<usize, String> {
            let arguments = call
                .bindings
                .iter()
                .map(|&(slot, i)| {
                    Ok((
                        0,
                        slot,
                        ShaderInput::Resource(*bindings.get(i).ok_or("missing producer input")?),
                    ))
                })
                .collect::<Result<Vec<_>, String>>()?;
            let op = g.dispatch_shader(
                call.entry,
                call.source,
                call.entry,
                &arguments,
                Grid::Direct(call.groups),
            )?;
            if let Some(crate::rdg::Program::Shader(s)) = &mut g.tasks[op].program {
                Arc::make_mut(s).builtin = true;
            }
            Ok(op)
        };
        for call in &self.calls[..count] {
            kernels.push(dispatch(&mut g, call)?);
        }
        // This producer is offered only for a full dirty view. The shader
        // writes size and padding once and visits every in-bounds sample.
        // Prove the actual allocation and grid before discarding the snapshot.
        if self.purpose == Purpose::Occlusion
            && let [call] = self.calls.as_slice()
            && let [
                Kind::Attachment {
                    size: [w, h],
                    samples: 1,
                    ..
                },
                _,
                Kind::Buffer { bytes },
                _,
                _,
            ] = self.resources.as_slice()
            && *bytes == 16 + 8 * u64::from(*w) * u64::from(*h)
            && call.groups == [w.div_ceil(8), h.div_ceil(8), 1]
            && let Some(i) = g.tasks[kernels[0]]
                .uses
                .iter()
                .position(|u| u.resource == bindings[2] && u.access == Access::StorageWrite)
            && let Some(crate::rdg::Program::Shader(shader)) = &mut g.tasks[kernels[0]].program
        {
            Arc::make_mut(shader).full_store = Some(i);
        }
        let graphics = g.pass(
            self.graphics.keys().0.label(),
            Pipe::Graphics,
            [target.all(Access::DepthWrite)],
            true,
        );
        // The scan consumes all classified masks. Issue the ordered scan
        // and index writes on the primary queue after the independent draw.
        // Only the small block masks travel back across the queue boundary.
        for call in &self.calls[count..] {
            let task = dispatch(&mut g, call)?;
            g.tasks[task].async_eligible = false;
        }
        let tail = match self.purpose {
            Purpose::Occlusion => {
                let [_, settings, raw, map] = bindings else {
                    return Err("incomplete occlusion recipe".into());
                };
                Some(g.pass(
                    "Soften",
                    Pipe::Compute,
                    [
                        settings.all(Access::Uniform),
                        raw.all(Access::StorageRead),
                        map.all(Access::StorageWrite),
                    ],
                    true,
                ))
            }
            Purpose::LightGrid if self.copy => {
                let [lights, masks] = bindings else {
                    return Err("incomplete light grid".into());
                };
                let (Kind::Buffer { bytes: total }, Kind::Buffer { bytes: n }) =
                    (self.resources[0], self.resources[1])
                else {
                    return Err("invalid light mask storage".into());
                };
                let start = total
                    .checked_sub(n)
                    .ok_or("light table smaller than masks")?;
                Some(g.pass(
                    "copy cluster masks",
                    Pipe::Copy,
                    [
                        masks.all(Access::CopySrc),
                        lights.at(start..total, Access::CopyDst),
                    ],
                    true,
                ))
            }
            Purpose::LightGrid | Purpose::Geometry => None,
        };
        // The layout includes real callbacks, so it is never eligible for
        // automatic rewriting as a sealed shader-only submission.
        let mut arena = OverlapArena::compile(lane, &g, budget, None)?;
        if !arena.independent() || !arena.compute_candidates().eq(kernels.iter().copied()) {
            return Err(format!(
                "expected independent kernels {kernels:?}, eligible {:?}, selected {:?}",
                g.kernels().map(|p| p.pass).collect::<Vec<_>>(),
                arena.compute_candidates().collect::<Vec<_>>()
            ));
        }
        arena.set_workload(("viewport producers", 1u32, self));
        Ok(Program {
            arena,
            inputs,
            graphics,
            clear,
            tail,
            kernels,
        })
    }
}

impl Program {
    pub fn bind(&mut self, inputs: &[Input]) -> Result<(), String> {
        if self.inputs.len() != inputs.len() {
            return Err("scene binding count changed".into());
        }
        for (arg, &id) in inputs.iter().zip(&self.inputs) {
            arg.bind(&mut self.arena, id)?;
        }
        self.arena.check_scene_inputs()
    }
}

impl Request {
    pub fn label(&self) -> &'static str {
        match self.purpose {
            Purpose::Occlusion => "ambient occlusion",
            Purpose::LightGrid => "light clustering",
            Purpose::Geometry => "triangle visibility",
        }
    }
    pub(super) fn prepare(
        mut self,
        cx: &Context,
        graph: &Plan,
        regions: &[Option<usize>],
        links: &[(usize, usize)],
        packets: &mut [Packet],
        compute: usize,
        memory: &mut SceneMemory,
    ) -> Result<Option<Split>, String> {
        let label = self.label();
        let span = self.span(packets, compute)?;
        let Span {
            start,
            end,
            draw,
            clear,
            copy,
        } = span;
        let group = packets
            .get(start..end)
            .ok_or("missing independent graphics")?;
        let region = regions
            .get(start)
            .and_then(|r| *r)
            .ok_or("incomplete producer binding")?;
        if regions[start..end].iter().any(|r| *r != Some(region))
            || group[1..].iter().any(|p| !p.follows())
        {
            return Err("encoder or feature boundary".into());
        }
        let Some(graphics) = packets[draw].producer() else {
            return Err("missing graphics body".into());
        };
        let (target, commands) = packets[draw]
            .depth_target()
            .ok_or("graphics pass needs prior contents")?;
        if target.depth_or_array_layers() != 1 || target.mip_level_count() != 1 {
            return Err("partial graphics attachment".into());
        }
        let ids = |index: usize| {
            links
                .iter()
                .filter_map(|&(i, id)| (i == index).then_some(id))
                .collect::<Vec<_>>()
        };
        let mut producers = ids(compute);
        let mut all = producers.clone();
        if let Some(i) = clear {
            all.extend(ids(i));
        }
        if let Some(i) = copy {
            all.extend(ids(i));
        }
        let raster_ids = ids(draw);
        let [raster] = raster_ids.as_slice() else {
            return Err("ambiguous graphics owner".into());
        };
        let raster = *raster;
        if producers.is_empty() || !independent(graph, &all, raster) {
            return Err("graphics depends on compute".into());
        }
        let consumer = match self.purpose {
            Purpose::Occlusion => producers.pop(),
            Purpose::LightGrid => copy
                .or_else(|| {
                    (compute + 1..packets.len())
                        .take_while(|&i| regions.get(i) == Some(&Some(region)))
                        .find(|&i| packets[i].producer() == Some(Producer::MaskCopy))
                })
                .and_then(|i| ids(i).first().copied()),
            Purpose::Geometry => {
                let prefix = producers.get(1).copied().ok_or("missing triangle scan")?;
                producers.truncate(1);
                Some(prefix)
            }
        };
        if producers.is_empty() {
            return Err("empty compute branch".into());
        }
        let stamp = packets[compute].stamp();
        if stamp.is_some()
            && !cx
                .lane
                .device
                .features()
                .contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS)
        {
            return Err("cannot time a split submission".into());
        }
        self.inputs.push(Input::Texture(target.clone()));
        let key = Key {
            purpose: self.purpose,
            calls: self.calls,
            resources: self.inputs.iter().map(Input::kind).collect(),
            draws: commands.next_power_of_two(),
            graphics,
            clear: clear.is_some(),
            copy: copy.is_some(),
        };
        let Some(program) = cx.acquire(&key, &self.inputs, memory)? else {
            return Ok(None);
        };
        let mut bodies = Vec::new();
        for (index, p) in packets[start..end].iter_mut().enumerate() {
            let stamp = stamp.as_ref().and_then(|(q, first, last)| {
                let mark = if index == 0 {
                    *first
                } else if index + 1 == end - start {
                    *last
                } else {
                    None
                };
                mark.map(|i| (q.clone(), i))
            });
            bodies.push(p.detach(index == 0, stamp));
        }
        Ok(Some(Split {
            start,
            after: 0,
            label,
            key,
            program,
            bodies,
            graphics: draw - start,
            compute: compute - start,
            clear: clear.map(|i| i - start),
            copy: copy.map(|i| i - start),
            consumer,
            producers,
            raster,
        }))
    }
}

struct Span {
    start: usize,
    end: usize,
    draw: usize,
    clear: Option<usize>,
    copy: Option<usize>,
}
impl Request {
    fn span(&self, packets: &[Packet], at: usize) -> Result<Span, String> {
        use Producer::*;
        let role = |i: usize| packets.get(i).and_then(Packet::producer);
        if self.purpose == Purpose::Occlusion {
            if role(at) == Some(Filter) && role(at + 1) == Some(Shadow) {
                return Ok(Span {
                    start: at,
                    end: at + 2,
                    draw: at + 1,
                    clear: None,
                    copy: None,
                });
            }
            return Err("no independent shadow pass".into());
        }
        // Prefer the smallest possible fork. A clear in the preceding
        // encoder and a later copy remain at their existing positions.
        for draw in [at.checked_sub(1), Some(at + 1)].into_iter().flatten() {
            if matches!(role(draw), Some(Depth | Shadow)) {
                return Ok(Span {
                    start: draw.min(at),
                    end: draw.max(at) + 1,
                    draw,
                    clear: None,
                    copy: None,
                });
            }
        }
        let (head, count) = match self.purpose {
            Purpose::LightGrid => (MaskClear, 4),
            Purpose::Geometry => (TriangleClear, 3),
            _ => unreachable!(),
        };
        // Consider only complete, consecutive operations. The depth raster
        // may occupy any position in this independent region.
        for start in at.saturating_sub(2)..=at {
            let end = start + count;
            let Some(clear) = (start..end).find(|&i| role(i) == Some(head)) else {
                continue;
            };
            let Some(draw) = (start..end).find(|&i| matches!(role(i), Some(Depth | Shadow))) else {
                continue;
            };
            if clear >= at {
                continue;
            }
            let copy = if self.purpose == Purpose::LightGrid {
                let Some(i) = (at + 1..end).find(|&i| role(i) == Some(MaskCopy)) else {
                    continue;
                };
                Some(i)
            } else {
                None
            };
            return Ok(Span {
                start,
                end,
                draw,
                clear: Some(clear),
                copy,
            });
        }
        Err("no independent depth work".into())
    }
}

// Inspect transitive dependencies of both arms. The explicit packet
// coverage and encoder checks above still apply when the graph is disjoint.
fn independent(graph: &Plan, compute: &[usize], draw: usize) -> bool {
    let mut from_compute = BTreeSet::new();
    let mut from_draw = BTreeSet::new();
    for p in &graph.passes {
        let producer = compute.contains(&p.index);
        let after_compute = p.dependencies.iter().any(|id| from_compute.contains(id));
        let after_draw = p.dependencies.iter().any(|id| from_draw.contains(id));
        if p.index == draw && after_compute || producer && after_draw {
            return false;
        }
        if producer || after_compute {
            from_compute.insert(p.index);
        }
        if p.index == draw || after_draw {
            from_draw.insert(p.index);
        }
    }
    from_draw.contains(&draw) && compute.iter().all(|id| from_compute.contains(id))
}
