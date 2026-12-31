use super::*;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Quality {
    Low,
    Medium,
    #[default]
    High,
    Ultra,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub particles: u32,
    pub events: u32,
    pub trails: usize,
    pub volume_cells: usize,
    pub quality: Quality,
    /// A distance in effect space used for explicit near and far LOD cuts.
    pub distance: f32,
    pub compute: bool,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            particles: MAX_PARTICLES,
            events: MAX_EVENTS,
            trails: MAX_TRAIL_POINTS,
            volume_cells: 2_097_152,
            quality: Quality::High,
            distance: 0.,
            compute: true,
        }
    }
}
impl Limits {
    pub fn mobile(compute: bool) -> Self {
        Self {
            particles: if compute { 65536 } else { 4096 },
            events: 512,
            trails: 65536,
            volume_cells: if compute { 65536 } else { 8192 },
            quality: Quality::Medium,
            distance: 0.,
            compute,
        }
    }
    pub fn desktop() -> Self {
        Self {
            particles: 262144,
            events: 4096,
            trails: 1048576,
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Operand {
    Constant(V4),
    Uniform(usize),
    Lane(usize),
    Temp(usize),
    Time,
    Random(u32),
}
#[derive(Clone, Debug)]
pub struct Instruction {
    pub id: u32,
    pub group: Option<String>,
    pub op: Operation,
    pub input: [Operand; 3],
    pub kernel_args: Vec<Operand>,
    /// Resolved lane, channel bit, or vector field index.
    pub address: usize,
}
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub operations: Vec<Instruction>,
}
#[derive(Clone, Debug)]
pub struct Route {
    pub from: Option<u32>,
    pub mask: u32,
    pub count: u32,
    pub velocity: f32,
    pub normal_speed: f32,
    pub tint: bool,
    pub inherit: u32,
}
#[derive(Clone, Debug)]
pub struct CompiledEmitter {
    pub layer: Layer,
    pub start: u32,
    pub count: u32,
    pub trail_base: usize,
    pub trail_count: usize,
    pub links: Vec<Route>,
    pub stages: [Plan; 4],
}
#[derive(Clone, Debug)]
pub struct Compiled {
    pub types: BTreeMap<String, FieldType>,
    pub kernels: Vec<Formula>,
    pub tables: Vec<Table>,
    pub table_names: Vec<String>,
    /// Canonical authoring input for portable simulation recordings.
    pub specification: Arc<[u8]>,
    pub signature: u64,
    pub source_key: u64,
    pub space: Space,
    pub frequency: u32,
    pub seed: u32,
    pub capacities: Limits,
    pub requested: u64,
    pub count: u32,
    pub event_capacity: u32,
    pub trail_points: usize,
    pub channels: Vec<String>,
    pub payloads: BTreeMap<String, Channel>,
    pub attributes: Vec<String>,
    pub parameters: Vec<(String, V4)>,
    pub fields: Vec<(String, VectorField)>,
    pub scene: Scene,
    pub flow: Option<FlowPlan>,
    pub emitters: Vec<CompiledEmitter>,
}
impl Compiled {
    pub fn check_parameter(&self, name: &str, v: V4) -> Result<(), String> {
        check(
            self.parameter(name).is_some() && v.iter().copied().all(finite),
            "Invalid effect parameter",
        )?;
        if let Some(kind) = self.types.get(name) {
            kind.read(v)?;
        }
        Ok(())
    }
    pub fn typed(&self, key: &str, v: Datum) -> Result<V4, String> {
        check(
            self.types.get(key) == Some(&v.kind()),
            "Effect parameter type mismatch",
        )?;
        let value = v.values();
        self.check_parameter(key, value)?;
        Ok(value)
    }
    pub fn signal(&self, signal: &Signal) -> Option<u32> {
        mask(&self.channels, signal)
    }
    /// Report payload fields with no compiled consumer on any receiving
    /// emitter. Follow inherited fields through child emitters as well.
    pub fn unread_fields(&self, channel: &str) -> Vec<String> {
        let Some(schema) = self.payloads.get(channel) else {
            return Vec::new();
        };
        let Some(mask) = self.signal(&Signal::Channel(channel.into())) else {
            return schema.keys().cloned().collect();
        };
        let unused = |key: &str| {
            let Some(lane) = self.attribute(key) else {
                return true;
            };
            let bit = 1u32 << (lane - EXTRA);
            let mut visited = BTreeSet::new();
            let mut sources = vec![None];
            while let Some(source) = sources.pop() {
                for (i, emitter) in self.emitters.iter().enumerate() {
                    if visited.contains(&i)
                        || !emitter.links.iter().any(|link| {
                            link.from == source
                                && link.inherit & bit != 0
                                && (source.is_some() || link.mask & mask != 0)
                        })
                    {
                        continue;
                    }
                    if emitter.stages.iter().flat_map(|s| &s.operations).any(|op| {
                        op.input.contains(&Operand::Lane(lane))
                            || op.kernel_args.contains(&Operand::Lane(lane))
                    }) {
                        return false;
                    }
                    visited.insert(i);
                    sources.push(Some(i as u32));
                }
            }
            true
        };
        schema.keys().filter(|k| unused(k)).cloned().collect()
    }
    pub fn attribute(&self, name: &str) -> Option<usize> {
        self.attributes
            .iter()
            .position(|s| s == name)
            .map(|i| EXTRA + i)
    }
    pub fn parameter(&self, name: &str) -> Option<usize> {
        self.parameters.iter().position(|(s, _)| s == name)
    }
    pub fn emitter(&self, name: &str) -> Option<usize> {
        self.emitters.iter().position(|e| e.layer.name == name)
    }
    pub fn uniforms(&self) -> Vec<V4> {
        self.parameters.iter().map(|v| v.1).collect()
    }
    pub fn instance(self: &Arc<Self>) -> Instance {
        Instance::new(self.clone())
    }
    pub fn step(&self) -> f32 {
        1. / self.frequency as f32
    }
}

fn mask(names: &[String], sig: &Signal) -> Option<u32> {
    Some(match sig {
        Signal::Birth => SPAWN,
        Signal::Death => EXPIRE,
        Signal::Collision => IMPACT,
        Signal::Channel(name) => 1u32
            .checked_shl(FIRST_USER + u32::try_from(names.iter().position(|n| n == name)?).ok()?)?,
    })
}
fn name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
}
fn symbols<'a>(
    names: impl IntoIterator<Item = &'a String>,
    max: usize,
    kind: &str,
) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for n in names {
        if !name(n) || !seen.insert(n) || seen.len() > max {
            return Err(format!("Invalid or duplicate {kind} '{n}' (limit {max})"));
        }
    }
    Ok(())
}
fn resolve(attrs: &[String], field: &Attribute) -> Result<usize, String> {
    Ok(match field {
        Attribute::Position => POS,
        Attribute::Velocity => VEL,
        Attribute::Color => COLOR,
        Attribute::Style => STYLE,
        Attribute::Hit => HIT,
        Attribute::Previous => PREVIOUS,
        Attribute::Contact => CONTACT,
        Attribute::Custom(n) => {
            EXTRA
                + attrs
                    .iter()
                    .position(|v| v == n)
                    .ok_or_else(|| format!("Undeclared particle attribute '{n}'"))?
        }
    })
}
struct Exports {
    primary: usize,
    ports: BTreeMap<String, usize>,
}
struct Lower<'a> {
    iteration: V4,
    graph: &'a EffectGraph,
    plan: Plan,
    stack: Vec<&'a str>,
    arguments: Vec<Operand>,
    exports: HashMap<usize, BTreeMap<String, usize>>,
    signal_mask: u32,
    groups: usize,
}
impl<'a> Lower<'a> {
    fn plan(graph: &'a EffectGraph, src: &'a Graph) -> Result<Plan, String> {
        Self::pipeline(graph, src, vec![])
    }
    fn pipeline(
        graph: &'a EffectGraph,
        src: &'a Graph,
        steps: Vec<&'a SimulationPass>,
    ) -> Result<Plan, String> {
        let mut l = Self {
            iteration: [0., 1., 0., 0.],
            graph,
            plan: Plan::default(),
            exports: HashMap::new(),
            stack: vec![],
            arguments: vec![Operand::Constant([0.; 4]); src.arguments.len().min(MAX_ARGUMENTS)],
            signal_mask: 0,
            groups: 0,
        };
        l.graph(src)?;
        for pass in steps {
            let code = graph
                .subgraphs
                .get(&pass.group)
                .ok_or_else(|| format!("Missing pass module '{}'", pass.group))?;
            check(
                code.result.is_none() && code.arguments.is_empty(),
                "A simulation pass must be an effect block",
            )?;
            l.stack.push(&pass.group);
            for i in 0..pass.iterations {
                let n = pass.iterations as f32;
                l.iteration = [i as f32, n, i as f32 / (n - 1.).max(1.), 1. / n];
                l.graph(code)
                    .map_err(|e| format!("Pass '{}': {e}", pass.name))?;
            }
            l.stack.pop();
        }
        Ok(l.plan)
    }
    fn graph(&mut self, g: &'a Graph) -> Result<Option<Exports>, String> {
        symbols(g.arguments.iter(), MAX_ARGUMENTS, "subgraph argument")?;
        symbols(g.outputs.keys(), MAX_OUTPUTS - 1, "subgraph output")?;
        check(
            g.outputs.is_empty() || g.result.is_some(),
            "Named ports require a primary result",
        )?;

        if g.result.is_some() {
            check(
                g.nodes.iter().all(|n| !n.kind.writes()),
                "Value subgraphs cannot write particle state",
            )?;
        } else {
            check(
                g.arguments.is_empty(),
                "Arguments require a subgraph output",
            )?;
        }
        self.groups += 1;
        check(
            self.stack.len() <= 16 && self.groups <= MAX_NODES && g.nodes.len() <= MAX_NODES,
            "Effect graph exceeds the expansion limit",
        )?;
        let mut nodes = HashMap::new();
        for (index, n) in g.nodes.iter().enumerate() {
            check(
                n.id > 0 && nodes.insert(n.id, index).is_none(),
                "Effect node IDs must be unique and nonzero",
            )?;
        }
        let mut state = vec![None; g.nodes.len()];
        for i in 0..g.nodes.len() {
            self.lower(g, i, &nodes, &mut state)
                .map_err(|e| format!("Node {}: {e}", g.nodes[i].id))?;
        }

        let Some(primary) = g.result else {
            return Ok(None);
        };
        let position = |k: &u32| -> Result<usize, String> {
            let idx = *nodes
                .get(k)
                .ok_or_else(|| format!("Missing subgraph result node {k}"))?;
            state[idx].ok_or("Subgraph has no value".into())
        };
        let mut ports = BTreeMap::new();
        for (label, id) in &g.outputs {
            ports.insert(label.clone(), position(id)?);
        }
        Ok(Some(Exports {
            primary: position(&primary)?,
            ports,
        }))
    }
    // Follow resolved operands across nested calls, including identities
    // inserted for group results. Grouping cannot bypass a kernel signature.
    fn check_type(&self, mut operand: Operand, kind: FieldType) -> Result<(), String> {
        let input = loop {
            match operand {
                Operand::Constant(v) => {
                    kind.read(v)?;
                    break None;
                }
                Operand::Uniform(i) => {
                    break self
                        .graph
                        .parameters
                        .keys()
                        .nth(i)
                        .and_then(|name| self.graph.types.get(name))
                        .copied();
                }
                Operand::Temp(i) => {
                    let inst = self
                        .plan
                        .operations
                        .get(i)
                        .ok_or("Missing operand producer")?;
                    match &inst.op {
                        Operation::Kernel { function, .. } => {
                            break self.graph.kernels.get(function).map(|op| op.output);
                        }
                        Operation::Pass => operand = inst.input[0],
                        _ => break None,
                    }
                }
                _ => break None,
            }
        };
        check(
            input.is_none_or(|ty| ty == kind || kind == FieldType::Vector),
            "Incompatible extension socket type",
        )
    }
    fn lower(
        &mut self,
        g: &'a Graph,
        i: usize,
        index: &HashMap<u32, usize>,
        state: &mut [Option<usize>],
    ) -> Result<usize, String> {
        if let Some(pos) = state[i] {
            check(pos != usize::MAX, "Cycle in effect data links")?;
            return Ok(pos);
        }
        state[i] = Some(usize::MAX);
        let n = &g.nodes[i];
        let call = matches!(n.kind, Operation::Call { .. });
        let kernel = matches!(n.kind, Operation::Kernel { .. });
        let limit = if call || kernel { MAX_ARGUMENTS } else { 3 };
        check(
            n.kind.arity() == n.inputs.len() && n.inputs.len() <= limit,
            "Wrong effect socket count",
        )?;
        let mut args = [Operand::Constant([0.; 4]); 3];
        let mut pins = Vec::new();
        let slots = if call || kernel {
            pins.resize(n.inputs.len(), Operand::Constant([0.; 4]));
            pins.as_mut_slice()
        } else {
            &mut args[..]
        };
        for (dest, src) in slots.iter_mut().zip(&n.inputs) {
            *dest = match src {
                Input::Attribute(a) => Operand::Lane(resolve(&self.graph.attributes, a)?),
                Input::Value(v) => {
                    check(
                        v.iter().copied().all(finite),
                        "Non-finite or excessive effect value",
                    )?;
                    Operand::Constant(*v)
                }
                Input::Time => Operand::Time,
                Input::Iteration => Operand::Constant(self.iteration),
                Input::Argument(name) => {
                    let i = g
                        .arguments
                        .iter()
                        .position(|key| key == name)
                        .ok_or_else(|| format!("Unknown argument '{name}'"))?;
                    self.arguments[i]
                }
                Input::Random(salt) => Operand::Random(*salt),
                Input::Parameter(k) => Operand::Uniform(
                    self.graph
                        .parameters
                        .keys()
                        .position(|s| s == k)
                        .ok_or_else(|| format!("Unknown parameter '{k}'"))?,
                ),

                Input::Output { call, port } => {
                    let j = *index
                        .get(call)
                        .ok_or_else(|| format!("Missing call {call}"))?;
                    check(
                        matches!(g.nodes[j].kind, Operation::Call { .. }),
                        "Named outputs require a group call",
                    )?;
                    let p = self.lower(g, j, index, state)?;
                    let slot = self
                        .exports
                        .get(&p)
                        .and_then(|ports| ports.get(port))
                        .ok_or_else(|| format!("Call {call} has no output '{port}'"))?;
                    Operand::Temp(*slot)
                }
                Input::Socket(id) => {
                    let j = *index
                        .get(id)
                        .ok_or_else(|| format!("Missing input node {id}"))?;
                    check(
                        !g.nodes[j].kind.writes(),
                        "A side effect has no output socket",
                    )?;
                    Operand::Temp(self.lower(g, j, index, state)?)
                }
            };
        }
        let mut op = n.kind.clone();
        let addr = match &n.kind {
            Operation::Lookup(name) => self
                .graph
                .tables
                .keys()
                .position(|v| v == name)
                .ok_or("Unknown sampling table")?,
            Operation::Kernel { function, .. } => {
                let graph = self.graph;
                let kernel = graph
                    .kernels
                    .get(function)
                    .ok_or("Unknown arithmetic extension")?;
                check(
                    n.inputs.len() == kernel.inputs.len(),
                    "Extension signature changed",
                )?;
                for (&kind, &operand) in kernel.inputs.iter().zip(&pins) {
                    self.check_type(operand, kind)?;
                }
                graph
                    .kernels
                    .keys()
                    .position(|v| v == function)
                    .ok_or("Unresolved extension")?
            }
            Operation::Include(label) | Operation::Call { group: label, .. } => {
                check(
                    !self.stack.contains(&label.as_str()),
                    "Recursive effect subgraph",
                )?;
                let child = self
                    .graph
                    .subgraphs
                    .get(label)
                    .ok_or_else(|| format!("Unknown subgraph '{label}'"))?;
                check(
                    child.arguments.len() == n.inputs.len() && call == child.result.is_some(),
                    "Subgraph interface mismatch",
                )?;
                self.stack.push(label.as_str());
                let saved = std::mem::replace(&mut self.arguments, std::mem::take(&mut pins));
                let output = self.graph(child)?;
                self.arguments = saved;
                self.stack.pop();
                if let Some(result) = output {
                    if !result.ports.is_empty() {
                        self.exports
                            .insert(self.plan.operations.len(), result.ports);
                    }
                    let pos = result.primary;
                    op = Operation::Pass;
                    args = [
                        Operand::Temp(pos),
                        Operand::Constant([0.; 4]),
                        Operand::Constant([0.; 4]),
                    ];
                    0
                } else {
                    state[i] = Some(self.plan.operations.len());
                    return Ok(self.plan.operations.len());
                }
            }
            Operation::Store(target) => {
                let i = resolve(&self.graph.attributes, target)?;
                check(
                    i != HIT && i != PREVIOUS && i != CONTACT,
                    "Contact and previous position are read-only",
                )?;
                i
            }
            Operation::Signal(s) => {
                let bit = mask(&self.graph.channels, &Signal::Channel(s.clone()))
                    .ok_or_else(|| format!("Unknown channel '{s}'"))?;
                check(
                    (self.signal_mask & bit) == 0,
                    "A stage may write a signal only once",
                )?;
                self.signal_mask |= bit;
                bit as usize
            }
            Operation::Swizzle(idx) => {
                check(idx.iter().all(|&v| v < 4), "Invalid swizzle")?;
                0
            }
            Operation::Field(field) => self
                .graph
                .fields
                .keys()
                .position(|v| v == field)
                .ok_or_else(|| format!("Unknown vector field '{field}'"))?,
            Operation::Curve(keys) => {
                check(
                    (1..=64).contains(&keys.len())
                        && keys.windows(2).all(|w| w[1].time - w[0].time >= 1e-7)
                        && keys.iter().all(|k| {
                            finite(k.time)
                                && k.value
                                    .into_iter()
                                    .chain(k.incoming.into_iter().flatten())
                                    .chain(k.outgoing.into_iter().flatten())
                                    .all(finite)
                        }),
                    "Curve keys must be finite and strictly ordered",
                )?;
                0
            }
            _ => 0,
        };
        let pos = self.plan.operations.len();
        check(pos < MAX_NODES, "Too many instructions after inlining")?;
        self.plan.operations.push(Instruction {
            id: n.id,
            group: self.stack.last().map(|v| (*v).to_owned()),
            op,
            input: args,
            kernel_args: pins,
            address: addr,
        });
        state[i] = Some(pos);
        Ok(pos)
    }
}

fn cache_key<T: Serialize>(value: &T) -> Result<u64, String> {
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    Ok(identity(&bytes))
}
fn identity(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325u64, |v, &b| {
        (v ^ u64::from(b)).wrapping_mul(0x100000001b3)
    })
}
impl EffectGraph {
    pub fn source_key(&self) -> Result<u64, String> {
        cache_key(self)
    }
    pub fn compile(&self, limit: Limits) -> Result<Arc<Compiled>, String> {
        check(
            self.imports.is_empty(),
            "Resolve shared VFX modules before compilation",
        )?;
        symbols(self.kernels.keys(), 64, "formula")?;
        symbols(self.tables.keys(), 64, "data table")?;
        let kernels = self
            .kernels
            .iter()
            .map(|(name, k)| k.compile().map_err(|e| format!("Kernel {name}: {e}")))
            .collect::<Result<Vec<_>, _>>()?;
        for t in self.tables.values() {
            t.validate()?;
        }
        for (name, kind) in &self.types {
            let value = self
                .parameters
                .get(name)
                .ok_or("Type refers to missing parameter")?;
            kind.read(*value)?;
        }

        check(
            (1..=240).contains(&self.frequency) && (1..=MAX_EVENTS).contains(&self.event_capacity),
            "Invalid effect clock or event capacity",
        )?;
        check(
            finite(limit.distance)
                && limit.distance >= 0.
                && limit.events > 0
                && limit.particles > 0,
            "Invalid effect budget",
        )?;
        check(
            (!self.emitters.is_empty() || self.medium.is_some()) && self.links.len() <= 1024,
            "An effect requires an emitter or a medium and at most 1024 links",
        )?;
        symbols(self.emitters.iter().map(|e| &e.name), MAX_LAYERS, "emitter")?;
        symbols(&self.channels, MAX_CHANNELS, "channel")?;
        symbols(&self.attributes, CUSTOM, "attribute")?;
        for (channel, fields) in &self.payloads {
            check(
                self.channels.contains(channel)
                    && fields.keys().all(|k| self.attributes.contains(k)),
                "Unknown payload channel or lane",
            )?;
        }
        symbols(self.parameters.keys(), 128, "parameter")?;
        symbols(self.subgraphs.keys(), 64, "subgraph")?;
        symbols(self.fields.keys(), 32, "field")?;
        check(
            self.parameters.values().flatten().copied().all(finite),
            "Invalid parameter default",
        )?;
        for f in self.fields.values() {
            f.validate()?;
        }
        for (name, g) in &self.subgraphs {
            Lower::plan(self, g).map_err(|e| format!("Subgraph '{name}': {e}"))?;
        }
        let scene = Scene::new(self.colliders.clone())?;
        let mut remaining = limit.particles.min(MAX_PARTICLES);
        let mut count = vec![0; self.emitters.len()];
        let mut order: Vec<usize> = (0..count.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(self.emitters[i].priority));
        let mut trail_budget = limit.trails.min(MAX_TRAIL_POINTS);
        let mut trails = vec![0; count.len()];
        let mut requested = 0;
        for i in order {
            let e = &self.emitters[i];
            let samples = self
                .validate_layer(e)
                .map_err(|msg| format!("Emitter '{}': {msg}", e.name))?;
            if !e.enabled {
                continue;
            }
            requested += u64::from(e.capacity);
            if e.minimum_quality > limit.quality
                || limit.distance < e.near
                || (e.far > 0. && limit.distance > e.far)
            {
                continue;
            }
            count[i] = e.capacity.min(remaining);
            remaining -= count[i];
            if samples > 0 && count[i] > 0 {
                let span = samples.min(trail_budget / count[i] as usize);
                if span >= 2 {
                    trails[i] = span;
                    trail_budget -= span * count[i] as usize;
                }
            }
        }
        let mut emitters = vec![];
        let mut start = 0;
        let mut trail_base = 0;
        for (i, e) in self.emitters.iter().enumerate() {
            let stage = |s| {
                let stage = e.stage(s);
                check(
                    stage.arguments.is_empty() && stage.result.is_none(),
                    "An emitter stage has no external sockets",
                )?;
                Lower::pipeline(self, stage, e.schedule(s)?)
                    .map_err(|err| format!("{} {s:?}: {err}", e.name))
            };
            let stages = [
                stage(Stage::Spawn)?,
                stage(Stage::Update)?,
                stage(Stage::Impact)?,
                stage(Stage::Death)?,
            ];
            let mut written = 0;
            for op in stages.iter().flat_map(|s| &s.operations) {
                if let Operation::Signal(_) = op.op {
                    let bit = op.address as u32;
                    check(
                        written & bit == 0,
                        "Each channel needs a unique writer within an emitter",
                    )?;
                    written |= bit;
                }
            }
            emitters.push(CompiledEmitter {
                layer: e.clone(),
                start,
                count: count[i],
                trail_base,
                trail_count: trails[i],
                stages,
                links: vec![],
            });
            start += count[i];
            trail_base += count[i] as usize * trails[i];
        }
        for link in &self.links {
            let find = |s: &String| {
                self.emitters
                    .iter()
                    .position(|e| &e.name == s)
                    .ok_or_else(|| format!("Unknown emitter '{s}'"))
            };
            let to = find(&link.target)?;
            let from = link
                .source
                .as_ref()
                .map(find)
                .transpose()?
                .map(|i| i as u32);
            let mask = mask(&self.channels, &link.signal)
                .ok_or_else(|| format!("Unknown signal {:?}", link.signal))?;
            check(
                (1..=4096).contains(&link.count)
                    && finite(link.velocity)
                    && finite(link.normal_speed),
                "Invalid child emission",
            )?;
            let mut inherit = 0;
            for n in &link.inherit {
                let a = resolve(&self.attributes, &Attribute::Custom(n.clone()))?;
                inherit |= 1u32 << (a - EXTRA);
            }
            emitters[to].links.push(Route {
                from,
                mask,
                count: link.count,
                velocity: link.velocity,
                normal_speed: link.normal_speed,
                tint: link.tint,
                inherit,
            });
        }
        let flow = self
            .medium
            .as_ref()
            .map(|m| m.prepare(self, limit))
            .transpose()?;
        let layout = emitters
            .iter()
            .map(|e| (e.count, e.trail_count))
            .collect::<Vec<_>>();
        let shape = flow.as_ref().map(|f| (&f.medium.grid, f.medium.iterations));
        let specification = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        check(
            specification.len() <= 32 << 20,
            "Compiled effect specification exceeds 32 MiB",
        )?;
        let source_key = identity(&specification);
        let signature = cache_key(&(
            source_key,
            layout,
            shape,
            self.event_capacity.min(limit.events),
        ))?;
        Ok(Arc::new(Compiled {
            kernels,
            types: self.types.clone(),
            tables: self.tables.values().cloned().collect(),
            table_names: self.tables.keys().cloned().collect(),
            specification: specification.into(),
            source_key,
            signature,
            flow,
            seed: self.seed,
            space: self.space,
            frequency: self.frequency,
            count: start,
            requested,
            trail_points: trail_base,
            event_capacity: self.event_capacity.min(limit.events),
            capacities: limit,
            emitters,
            scene,
            channels: self.channels.clone(),
            payloads: self.payloads.clone(),
            attributes: self.attributes.clone(),
            fields: self
                .fields
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            parameters: self
                .parameters
                .iter()
                .map(|(k, v)| (k.clone(), *v))
                .collect(),
        }))
    }
    fn validate_layer(&self, e: &Layer) -> Result<usize, String> {
        e.canvas.validate()?;
        if let Some(light) = e.illumination {
            light.validate()?;
        }
        check(
            e.shading.len() <= 12 && e.soft_depth.is_none_or(|z| (0.0..=1.).contains(&z)),
            "Invalid stage material or depth fade",
        )?;
        for op in &e.shading {
            op.validate()?;
        }
        check(
            e.capacity <= MAX_PARTICLES
                && e.rate <= 1_000_000
                && e.burst <= MAX_PARTICLES
                && e.outputs.len() <= 12
                && e.position
                    .into_iter()
                    .chain(e.velocity)
                    .chain(e.gravity)
                    .chain(e.spread)
                    .chain(e.color)
                    .chain([e.size, e.lifetime, e.near, e.far])
                    .all(finite)
                && e.size >= 0.
                && e.lifetime > 0.
                && e.near >= 0.
                && (e.far == 0. || e.far >= e.near),
            "Invalid bounds, output count or birth values",
        )?;
        if let Some(c) = e.collision {
            c.validate()?
        }
        let mut trail = 0;
        for output in &e.outputs {
            let valid = match output {
                Output::Sprite {
                    sheet: Some(sh), ..
                } => {
                    !sh.image.is_empty()
                        && sh.columns > 0
                        && sh.rows > 0
                        && sh.columns <= 4096
                        && sh.rows <= 4096
                        && finite(sh.fps)
                        && sh.fps >= 0.
                }
                Output::Sprite { sheet: None, .. } => true,
                Output::Mesh { asset } => !asset.is_empty() && asset.len() <= 1024,
                Output::Ribbon {
                    samples,
                    width,
                    taper,
                } => {
                    trail = trail.max(*samples as usize);
                    (2..=MAX_TRAIL as u32).contains(samples)
                        && finite(*width)
                        && *width > 0.
                        && (0.0..=1.).contains(taper)
                }
                Output::Beam {
                    target,
                    steps,
                    branches,
                    jitter,
                } => {
                    self.attributes.contains(target)
                        && (1..=128).contains(steps)
                        && *branches <= 24
                        && finite(*jitter)
                        && *jitter >= 0.
                }
                Output::Light { range, intensity } => {
                    finite(*range) && finite(*intensity) && *range > 0. && *intensity >= 0.
                }
                Output::Volume { density } => finite(*density) && *density >= 0.,
            };
            check(valid, "Invalid effect output")?;
        }
        Ok(trail)
    }
}
