//! Stable node IDs, ordered outgoing wires and checked execution plans.
//! Behavior graphs are acyclic. Animation graphs can loop, taking at most
//! one transition per tick.
use crate::{
    animation::{Animator, Pose},
    brain::{Brain, Condition, Task},
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use xrack_ecs::{Component, Reflect};

#[derive(Clone, Debug, Default, Reflect, PartialEq, Eq)]
pub enum NodeKind {
    #[default]
    #[inspect(label = "Selector")]
    Select,
    #[inspect(label = "Sequence")]
    Sequence,
    #[inspect(label = "Condition")]
    Check(Condition),
    #[inspect(label = "Action")]
    Act(Task),
    #[inspect(label = "Constant color")]
    Color(#[inspect(label = "RGB")] [u8; 3]),
    #[inspect(label = "Mix colors")]
    Mix(#[inspect(label = "Weight")] u8),
    #[inspect(label = "Texture sample")]
    Texture {
        #[inspect(label = "Image")]
        image: xrack_ecs::AssetRef,
        #[inspect(label = "U tiling", min = 1, max = 32)]
        u: u8,
        #[inspect(label = "V tiling", min = 1, max = 32)]
        v: u8,
        #[inspect(label = "Rotation", max = 3)]
        turn: u8,
    },
    #[inspect(label = "Normal map")]
    NormalMap {
        #[inspect(label = "Image")]
        image: xrack_ecs::AssetRef,
        #[inspect(label = "Normal strength")]
        strength: u8,
    },
    #[inspect(label = "Multiply")]
    Multiply,
    #[inspect(label = "Add")]
    Add,
    #[inspect(label = "Checkerboard")]
    Checker(#[inspect(label = "Density", min = 1)] u8),
    #[inspect(label = "Stripes")]
    Stripes(#[inspect(label = "Density", min = 1)] u8),
    #[inspect(label = "Occlusion · Roughness · Metallic")]
    PackedOrm,
    #[inspect(label = "Emission color")]
    Emission,
    #[inspect(label = "Fresnel")]
    Fresnel,
    #[inspect(label = "Invert color")]
    Invert,
    #[inspect(label = "Surface output")]
    Finish {
        #[inspect(label = "Roughness", step = 5)]
        roughness: u8,
        #[inspect(label = "Metallic", step = 5)]
        metal: u8,
        #[inspect(label = "Emission", step = 5)]
        glow: u8,
    },
    #[inspect(label = "State")]
    State {
        #[inspect(label = "State")]
        pose: Pose,
        #[inspect(label = "Clip")]
        clip: String,
        #[inspect(label = "Loop")]
        repeat: bool,
    },
}
#[derive(Clone, Default, Debug, Reflect, PartialEq, Eq)]
pub struct Node {
    #[inspect(label = "Node ID")]
    pub id: u32,
    #[inspect(label = "X", max = 3980)]
    pub x: u32,
    #[inspect(label = "Y", max = 4040)]
    pub y: u32,
    #[inspect(label = "Type")]
    pub kind: NodeKind,
}
#[derive(
    Clone, Copy, Default, Debug, Reflect, PartialEq, Eq, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Guard {
    #[default]
    #[inspect(label = "Match target")]
    Match,
    #[inspect(label = "Input")]
    On(Pose),
    #[inspect(label = "Hold frames")]
    After(#[inspect(label = "Frames", max = 60000)] u32),
}
/// Controls which motion selectors may use a transition. A disabled wire
/// stays in the document so changing its mode never discards its settings.
#[derive(
    Clone, Copy, Default, Debug, Reflect, PartialEq, Eq, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum AdvanceMode {
    #[default]
    #[inspect(label = "Automatic")]
    Auto,
    #[inspect(label = "Travel only")]
    Travel,
    #[inspect(label = "Disabled")]
    Disabled,
}

#[derive(Clone, Debug, Reflect, PartialEq, Eq)]
pub struct Wire {
    #[inspect(label = "Source")]
    pub from: u32,
    #[inspect(label = "Target")]
    pub to: u32,
    #[inspect(label = "Trigger")]
    pub guard: Guard,
    #[inspect(label = "Transition frames", max = 500)]
    pub blend: u32,
    #[inspect(label = "Advance")]
    pub advance: AdvanceMode,
    /// Lower numbers win automatic selection and cost less when travelling.
    #[inspect(label = "Priority", min = 1, max = 999)]
    pub priority: u16,
}
impl Default for Wire {
    fn default() -> Self {
        Self {
            from: 0,
            to: 0,
            guard: Guard::Match,
            blend: 0,
            advance: AdvanceMode::Auto,
            priority: 1,
        }
    }
}

#[derive(Clone, Default, Debug, Reflect, PartialEq, Eq)]
pub struct Graph {
    #[inspect(label = "Entry")]
    pub entry: u32,
    #[inspect(label = "Node", max_items = 256)]
    pub nodes: Vec<Node>,
    #[inspect(label = "Link", max_items = 1024)]
    pub wires: Vec<Wire>,
}
#[derive(Clone, Debug, Component, Reflect, PartialEq, Eq)]
pub struct DecisionGraph {
    pub graph: Graph,
}
#[derive(Clone, Debug, Component, Reflect, PartialEq, Eq)]
pub struct MotionGraph {
    pub graph: Graph,
}
/// A surface expression compiled to a GPU material hook. Edges point from the output to its dependencies.
/// Missing inputs inherit the object's authored tint.
#[derive(Clone, Debug, Component, Reflect, PartialEq, Eq)]
pub struct MaterialGraph {
    pub graph: Graph,
}
/// Stable node IDs keep an override attached across graph layout edits.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Reflect)]
pub enum MaterialChannel {
    #[default]
    Red,
    Green,
    Blue,
    Mix,
    Density,
    Texture,
    ScaleU,
    ScaleV,
    QuarterTurns,
    NormalStrength,
}
#[derive(Default, Clone, Debug, PartialEq, Eq, Reflect)]
pub struct MaterialOverride {
    pub node: u32,
    pub channel: MaterialChannel,
    #[inspect(min = 0, max = 255)]
    pub value: u8,
    pub image: xrack_ecs::AssetRef,
}
impl MaterialOverride {
    fn apply(&self, graph: &mut MaterialGraph) -> Result<(), &'static str> {
        use MaterialChannel::*;
        let node = graph
            .graph
            .nodes
            .iter_mut()
            .find(|n| n.id == self.node)
            .ok_or("Overridden node removed from the parent material")?;
        let v = self.value;
        match (&mut node.kind, self.channel) {
            (NodeKind::Color(rgb), Red) => rgb[0] = v,
            (NodeKind::Color(rgb), Green) => rgb[1] = v,
            (NodeKind::Color(rgb), Blue) => rgb[2] = v,
            (NodeKind::Mix(k), Mix) => *k = v,
            (NodeKind::Checker(k) | NodeKind::Stripes(k), Density) if v > 0 => *k = v,
            (NodeKind::Texture { image, .. } | NodeKind::NormalMap { image, .. }, Texture)
                if self.image.key().is_some() =>
            {
                *image = self.image.clone()
            }
            (NodeKind::Texture { u, .. }, ScaleU) if (1..=32).contains(&v) => *u = v,
            (NodeKind::Texture { v: tile, .. }, ScaleV) if (1..=32).contains(&v) => *tile = v,
            (NodeKind::Texture { turn, .. }, QuarterTurns) if v <= 3 => *turn = v,
            (NodeKind::NormalMap { strength, .. }, NormalStrength) => *strength = v,
            _ => {
                return Err(
                    "Material parameter is out of range or incompatible with the parent type",
                );
            }
        }
        Ok(())
    }
}
/// A local reference to an authored output. -1 keeps the parent's value.
/// Instances cannot chain, so resolving a shared graph never recurses.
#[derive(Clone, Debug, Component, Reflect, PartialEq, Eq)]
pub struct MaterialInstance {
    #[inspect(label = "Parent material object")]
    pub source: xrack_ecs::EntityRef,
    #[inspect(label="Roughness",min=-1,max=255)]
    pub roughness: i32,
    #[inspect(label="Metallic",min=-1,max=255)]
    pub metal: i32,
    #[inspect(label="Emission",min=-1,max=255)]
    pub glow: i32,
    #[inspect(label = "Node parameters")]
    pub overrides: Vec<MaterialOverride>,
}
impl Default for MaterialInstance {
    fn default() -> Self {
        Self {
            source: Default::default(),
            roughness: -1,
            metal: -1,
            glow: -1,
            overrides: Vec::new(),
        }
    }
}
impl MaterialInstance {
    pub fn resolve(&self, mut graph: MaterialGraph) -> Result<MaterialGraph, &'static str> {
        let id = graph.graph.entry;
        let Some(Node {
            kind:
                NodeKind::Finish {
                    roughness,
                    metal,
                    glow,
                },
            ..
        }) = graph.graph.nodes.iter_mut().find(|n| n.id == id)
        else {
            return Err("Parent material requires a surface output");
        };
        for (field, value) in [
            (roughness, self.roughness),
            (metal, self.metal),
            (glow, self.glow),
        ] {
            if value != -1 {
                *field = u8::try_from(value).map_err(|_| "Invalid material instance parameter")?
            }
        }
        let mut keys = BTreeSet::new();
        for entry in &self.overrides {
            if !keys.insert((entry.node, entry.channel)) {
                return Err("Duplicate material parameter");
            }
            entry.apply(&mut graph)?;
        }
        Ok(graph)
    }
}
impl Default for MaterialGraph {
    fn default() -> Self {
        Self {
            graph: Graph {
                entry: 1,
                nodes: vec![Node {
                    id: 1,
                    x: 20,
                    y: 120,
                    kind: NodeKind::Mix(128),
                }],
                wires: vec![],
            },
        }
    }
}
mod cache;
pub mod motion;
pub(crate) use cache::CompiledGraphs;
mod material;
pub use material::{MaterialCall, SurfaceProgram};

impl Default for DecisionGraph {
    fn default() -> Self {
        Self {
            graph: Graph::from_rules(&Brain::default()),
        }
    }
}
impl Default for MotionGraph {
    fn default() -> Self {
        Self {
            graph: Graph::from_animator(&Animator::default()),
        }
    }
}
/// A validation failure in the graph's own reflected coordinate system.
/// Stable IDs belong to the graph. A field path locates the authored row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphError {
    pub path: String,
    pub reason: &'static str,
}
impl GraphError {
    fn at(path: impl Into<String>, reason: &'static str) -> Self {
        Self {
            path: path.into(),
            reason,
        }
    }
}
impl std::fmt::Display for GraphError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path, self.reason)
    }
}
impl std::error::Error for GraphError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Domain {
    Material,
    Behavior,
    Motion,
}

#[derive(Clone, Debug)]
pub struct Plan {
    root: usize,
    next: Vec<Vec<usize>>,
    order: Vec<usize>,
    nodes: Vec<Node>,
}
#[derive(Clone, Copy)]
enum ResultNode {
    Pass,
    Fail,
    Action(u32, Task),
}
impl Plan {
    /// Follow only the chosen edges, in authoring order. Shared subtrees
    /// are evaluated at most once per decision. Both predicates must be pure.
    pub fn choose(
        &self,
        check: impl Fn(Condition) -> bool,
        available: impl Fn(Task) -> bool,
    ) -> Option<(u32, Task)> {
        use ResultNode::*;
        // Only behavior plans can produce an action. A motion plan can
        // have a root index larger than the fixed behavior stack.
        if self.nodes.len() > 64 {
            return None;
        }
        fn visit(
            plan: &Plan,
            i: usize,
            results: &mut [Option<ResultNode>; 64],
            check: &impl Fn(Condition) -> bool,
            available: &impl Fn(Task) -> bool,
        ) -> ResultNode {
            if let Some(result) = results[i] {
                return result;
            }
            let node = &plan.nodes[i];
            let children = &plan.next[i];
            let mut child = |&to: &usize| visit(plan, to, results, check, available);
            let result = match node.kind {
                NodeKind::Check(condition) => {
                    let yes = check(condition);
                    children
                        .get(usize::from(!yes))
                        .map(&mut child)
                        .unwrap_or(if yes { Pass } else { Fail })
                }
                NodeKind::Act(task) if available(task) => Action(node.id, task),
                NodeKind::Select => children
                    .iter()
                    .map(child)
                    .find(|r| !matches!(r, Fail))
                    .unwrap_or(Fail),
                NodeKind::Sequence => children
                    .iter()
                    .map(child)
                    .find(|r| !matches!(r, Pass))
                    .unwrap_or(Pass),
                _ => Fail,
            };
            results[i] = Some(result);
            result
        }
        match visit(self, self.root, &mut [None; 64], &check, &available) {
            Action(id, t) => Some((id, t)),
            _ => None,
        }
    }
}
impl Graph {
    pub fn node(&self, id: u32) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }
    /// Lay out by breadth from the entry, preserving edge priority and
    /// visiting cycles once. Disconnected nodes occupy subsequent columns.
    pub fn arrange(&mut self) {
        let mut columns = std::collections::BTreeMap::new();
        let mut pending = std::collections::VecDeque::from([(self.entry, 0usize)]);
        let mut slots = std::collections::BTreeMap::new();
        while let Some((id, depth)) = pending.pop_front() {
            if slots.contains_key(&id) {
                continue;
            }
            let row = columns.entry(depth).or_insert(0usize);
            slots.insert(id, (depth, *row));
            *row += 1;
            for edge in self.wires.iter().filter(|w| w.from == id) {
                pending.push_back((edge.to, depth + 1));
            }
        }
        let mut detached = 0;
        let start = columns.len();
        // Wrap long chains and broad layers without putting two cards in a slot.
        let mut used = std::collections::BTreeSet::new();
        for node in &mut self.nodes {
            let (depth, row) = slots.get(&node.id).copied().unwrap_or_else(|| {
                let r = detached;
                detached += 1;
                (start, r)
            });
            let preferred = (depth % 24) * 55 + row % 55;
            let mut slot = preferred;
            while !used.insert(slot) {
                slot += 1;
                if slot == 24 * 55 && used.len() < 24 * 55 {
                    slot = 0;
                }
            }
            node.x = 16 + 160 * (slot / 55) as u32;
            node.y = 14 + 72 * (slot % 55) as u32;
        }
    }
    pub fn add(&mut self, kind: NodeKind, x: u32, y: u32) -> Result<u32, &'static str> {
        if matches!(kind, NodeKind::State { .. }) {
            if self.nodes.len() >= motion::MAX_STATES {
                return Err("Too many motion states");
            }
        } else if self.nodes.len() >= 64 {
            return Err("Up to 64 nodes");
        }
        let id = self
            .nodes
            .iter()
            .map(|n| n.id)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or("Node ID space exhausted")?;
        self.nodes.push(Node {
            id,
            x: x.min(3980),
            y: y.min(4040),
            kind,
        });
        if self.nodes.len() == 1 {
            self.entry = id;
        }
        Ok(id)
    }
    pub fn remove(&mut self, id: u32) -> Result<(), &'static str> {
        if self.nodes.len() < 2 || self.node(id).is_none() {
            return Err("The entry node is required");
        }
        self.nodes.retain(|n| n.id != id);
        self.wires.retain(|e| e.from != id && e.to != id);
        if self.entry == id {
            self.entry = self.nodes[0].id;
        }
        Ok(())
    }
    pub fn connect(&mut self, domain: Domain, wire: Wire) -> Result<(), &'static str> {
        self.wires.push(wire);
        if let Err(error) = self.validate(domain) {
            self.wires.pop();
            return Err(error);
        }
        Ok(())
    }
    pub fn validate(&self, domain: Domain) -> Result<(), &'static str> {
        self.compile(domain).map(|_| ())
    }
    pub fn compile(&self, domain: Domain) -> Result<Plan, &'static str> {
        self.compile_detailed(domain).map_err(|err| err.reason)
    }
    pub fn validate_detailed(&self, domain: Domain) -> Result<(), GraphError> {
        self.compile_detailed(domain).map(drop)
    }
    fn compile_detailed(&self, domain: Domain) -> Result<Plan, GraphError> {
        let (nodes, wires) = if domain == Domain::Motion {
            (motion::MAX_STATES, motion::MAX_TRANSITIONS)
        } else {
            (64, 64)
        };
        if self.nodes.len() > nodes {
            return Err(GraphError::at("nodes.len", "Too many nodes or links"));
        }
        if self.wires.len() > wires {
            return Err(GraphError::at("wires.len", "Too many nodes or links"));
        }
        let mut slots = BTreeMap::new();
        for (i, n) in self.nodes.iter().enumerate() {
            if n.id == 0 || slots.insert(n.id, i).is_some() {
                return Err(GraphError::at(
                    format!("nodes[{i}].id"),
                    "Node IDs must be nonzero and unique",
                ));
            }
            let expected = match &n.kind {
                NodeKind::State { .. } => Domain::Motion,
                kind if kind.material_inputs().is_some() => Domain::Material,
                _ => Domain::Behavior,
            };
            if domain != expected {
                return Err(GraphError::at(
                    format!("nodes[{i}].kind"),
                    "Node type does not match graph",
                ));
            }
            if let NodeKind::State { clip, .. } = &n.kind
                && (clip.trim().is_empty() || clip.len() > 256)
            {
                return Err(GraphError::at(
                    format!("nodes[{i}].kind.State.clip"),
                    "Expected a nonempty animation clip name up to 256 bytes",
                ));
            }
        }
        let root = *slots
            .get(&self.entry)
            .ok_or_else(|| GraphError::at("entry", "Entry node not found"))?;
        if matches!(
            self.nodes[root].kind,
            NodeKind::PackedOrm | NodeKind::Emission
        ) {
            return Err(GraphError::at(
                "entry",
                "Connect the channel to the surface output",
            ));
        }
        if matches!(self.nodes[root].kind, NodeKind::NormalMap { .. }) {
            return Err(GraphError::at(
                "entry",
                "A normal map cannot be the material output",
            ));
        }
        let mut next = vec![Vec::<usize>::new(); self.nodes.len()];
        let mut degree = vec![0usize; self.nodes.len()];
        let mut pairs = BTreeSet::new();
        for (i, w) in self.wires.iter().enumerate() {
            let wire_error = |field: &str, reason: &'static str| {
                GraphError::at(format!("wires[{i}].{field}"), reason)
            };
            if domain == Domain::Motion && w.blend > 500 {
                return Err(wire_error("blend", "Invalid motion transition timing"));
            }
            if domain == Domain::Motion && matches!(w.guard, Guard::After(t) if t > 60000) {
                return Err(wire_error(
                    "guard.After.0",
                    "Invalid motion transition timing",
                ));
            }
            if domain == Domain::Motion && !(1..=999).contains(&w.priority) {
                return Err(wire_error(
                    "priority",
                    "Motion priority must be between 1 and 999",
                ));
            }
            let a = *slots
                .get(&w.from)
                .ok_or_else(|| wire_error("from", "Start point not found"))?;
            let b = *slots
                .get(&w.to)
                .ok_or_else(|| wire_error("to", "End point not found"))?;
            if a == b || !pairs.insert((a, b)) {
                return Err(wire_error(
                    "to",
                    "Self-links and duplicate links are invalid",
                ));
            }
            if let Some(inputs) = self.nodes[a].kind.material_inputs() {
                if next[a].len() >= inputs {
                    return Err(wire_error("from", "All material inputs are connected"));
                }
                let channel = |i: usize| match self.nodes[i].kind {
                    NodeKind::NormalMap { .. } => 1,
                    NodeKind::PackedOrm => 2,
                    NodeKind::Emission => 3,
                    _ => 0,
                };
                if matches!(self.nodes[a].kind, NodeKind::Finish { .. }) {
                    if next[a].iter().any(|&other| channel(other) == channel(b)) {
                        return Err(wire_error(
                            "to",
                            "Surface color, normal, ORM and emission accept one input each",
                        ));
                    }
                } else if channel(b) != 0 {
                    return Err(wire_error(
                        "to",
                        "Dedicated channels can only connect to the surface output",
                    ));
                }
                if matches!(self.nodes[b].kind, NodeKind::Finish { .. }) {
                    return Err(wire_error("to", "A surface output cannot supply a color"));
                }
            }
            if matches!(self.nodes[a].kind, NodeKind::Act(_)) {
                return Err(wire_error("from", "Action nodes have no outputs"));
            }
            if matches!(self.nodes[a].kind, NodeKind::Check(_)) && next[a].len() >= 2 {
                return Err(wire_error(
                    "from",
                    "Condition nodes support at most two outputs",
                ));
            }
            if domain != Domain::Motion && w.guard != Guard::Match {
                return Err(wire_error(
                    "guard",
                    "Behavior links cannot use animation triggers",
                ));
            }
            next[a].push(b);
            degree[b] += 1;
        }
        let mut queue: VecDeque<_> = (0..degree.len()).filter(|&i| degree[i] == 0).collect();
        let mut order = Vec::new();
        while let Some(i) = queue.pop_front() {
            order.push(i);
            for &v in &next[i] {
                degree[v] -= 1;
                if degree[v] == 0 {
                    queue.push_back(v);
                }
            }
        }
        if domain != Domain::Motion && order.len() != self.nodes.len() {
            return Err(GraphError::at(
                "wires",
                "Behavior and material graphs cannot contain cycles",
            ));
        }
        if domain == Domain::Material {
            let mut live = BTreeSet::from([root]);
            let mut textures = BTreeSet::new();
            for &i in &order {
                if !live.contains(&i) {
                    continue;
                }
                live.extend(next[i].iter().copied());
                if let NodeKind::Texture { image, .. } = &self.nodes[i].kind
                    && let Some(name) = image.key()
                {
                    textures.insert(name);
                }
            }
            if textures.len() > xrack_runtime::material_shader::MAX_TEXTURES {
                return Err(GraphError::at(
                    "nodes",
                    "Too many color textures for this shader",
                ));
            }
        }
        Ok(Plan {
            root,
            next,
            order,
            nodes: self.nodes.clone(),
        })
    }
    pub fn from_rules(brain: &Brain) -> Self {
        let mut graph = Self {
            entry: 1,
            nodes: vec![Node {
                id: 1,
                x: 16,
                y: 120,
                kind: NodeKind::Select,
            }],
            wires: vec![],
        };
        for (i, r) in brain.rules.iter().enumerate().filter(|(_, r)| r.enabled) {
            let i = i as u32;
            let gate = 2 + i * 2;
            let task = gate + 1;
            let y = (i * 82 + 22).min(4040);
            graph.nodes.push(Node {
                id: gate,
                x: 227,
                y,
                kind: NodeKind::Check(r.condition),
            });
            graph.nodes.push(Node {
                id: task,
                x: 465,
                y,
                kind: NodeKind::Act(r.task),
            });
            graph.wires.push(Wire {
                from: 1,
                to: gate,
                ..Default::default()
            });
            graph.wires.push(Wire {
                from: gate,
                to: task,
                ..Default::default()
            });
        }
        graph
    }
    pub fn from_animator(anim: &Animator) -> Self {
        let poses = [
            Pose::Idle,
            Pose::Travel,
            Pose::Cast,
            Pose::Hurt,
            Pose::Fallen,
        ];
        let mut graph = Graph {
            entry: 1,
            ..Default::default()
        };
        for (i, (&pose, (x, y))) in poses
            .iter()
            .zip([(26, 40), (268, 35), (495, 40), (430, 221), (102, 221)])
            .enumerate()
        {
            graph.nodes.push(Node {
                id: i as u32 + 1,
                x,
                y,
                kind: NodeKind::State {
                    pose,
                    clip: anim.clip(pose).to_owned(),
                    repeat: matches!(pose, Pose::Idle | Pose::Travel),
                },
            });
        }
        for from in 1..=5 {
            for to in 1..=5 {
                if from != to {
                    graph.wires.push(Wire {
                        from,
                        to,
                        guard: Guard::Match,
                        blend: anim.blend_ticks,
                        ..Default::default()
                    });
                }
            }
        }
        graph
    }
    pub fn transition(&self, from: u32, input: Pose, elapsed: u32) -> Option<&Wire> {
        self.eligible(from, input, elapsed)
            .min_by_key(|w| w.priority)
    }
    /// Edges whose guards pass, in the same priority order used by the player.
    /// Editors can show shadowed edges without duplicating the runtime rules.
    pub fn matching_transitions(
        &self,
        from: u32,
        input: Pose,
        elapsed: u32,
    ) -> impl Iterator<Item = &Wire> {
        let mut matches = self.eligible(from, input, elapsed).collect::<Vec<_>>();
        matches.sort_by_key(|w| w.priority);
        matches.into_iter()
    }
    fn eligible(&self, from: u32, input: Pose, elapsed: u32) -> impl Iterator<Item = &Wire> {
        self.wires
            .iter()
            .filter(move |w| w.from == from && w.advance == AdvanceMode::Auto)
            .filter(move |w| {
                let Some(Node {
                    kind: NodeKind::State { pose, .. },
                    ..
                }) = self.node(w.to)
                else {
                    return false;
                };
                match w.guard {
                    Guard::Match => *pose == input,
                    Guard::On(p) => p == input,
                    Guard::After(n) => elapsed >= n,
                }
            })
    }
}

#[cfg(test)]
mod decision_tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn only_visit_reachable_and_unresolved_decision_nodes() {
        let kinds = [
            NodeKind::Select,
            NodeKind::Check(Condition::InRange),
            NodeKind::Check(Condition::Ready),
            NodeKind::Act(Task::Cast),
            NodeKind::Act(Task::Wait),
            NodeKind::Act(Task::Withdraw),
            NodeKind::Check(Condition::LowHealth(25)), // disconnected
        ];
        let graph = Graph {
            entry: 1,
            nodes: kinds
                .into_iter()
                .enumerate()
                .map(|(i, kind)| Node {
                    id: i as u32 + 1,
                    kind,
                    ..Default::default()
                })
                .collect(),
            wires: [(1, 2), (1, 3), (1, 5), (2, 4), (2, 6), (3, 4)]
                .into_iter()
                .map(|(from, to)| Wire {
                    from,
                    to,
                    ..Default::default()
                })
                .collect(),
        };
        let plan = graph.compile(Domain::Behavior).unwrap();
        for (in_range, cast, expected, guards, tasks) in [
            (
                false,
                true,
                (6, Task::Withdraw),
                vec![Condition::InRange],
                vec![Task::Withdraw],
            ),
            (
                true,
                true,
                (4, Task::Cast),
                vec![Condition::InRange],
                vec![Task::Cast],
            ),
            (
                true,
                false,
                (5, Task::Wait),
                vec![Condition::InRange, Condition::Ready],
                vec![Task::Cast, Task::Wait],
            ),
        ] {
            let seen = RefCell::new(Vec::new());
            let attempted = RefCell::new(Vec::new());
            let chosen = plan.choose(
                |c| {
                    seen.borrow_mut().push(c);
                    c != Condition::InRange || in_range
                },
                |t| {
                    attempted.borrow_mut().push(t);
                    t != Task::Cast || cast
                },
            );
            assert_eq!(chosen, Some(expected));
            assert_eq!(seen.into_inner(), guards);
            assert_eq!(attempted.into_inner(), tasks);
        }
    }
}
