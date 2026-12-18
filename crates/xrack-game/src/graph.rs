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
    #[inspect(label = "优先选择")]
    Select,
    #[inspect(label = "顺序")]
    Sequence,
    #[inspect(label = "条件")]
    Check(Condition),
    #[inspect(label = "行动")]
    Act(Task),
    #[inspect(label = "常量颜色")]
    Color(#[inspect(label = "RGB")] [u8; 3]),
    #[inspect(label = "颜色混合")]
    Mix(#[inspect(label = "权重")] u8),
    #[inspect(label = "纹理采样")]
    Texture {
        #[inspect(label = "图像")]
        image: xrack_ecs::AssetRef,
        #[inspect(label = "U 平铺", min = 1, max = 32)]
        u: u8,
        #[inspect(label = "V 平铺", min = 1, max = 32)]
        v: u8,
        #[inspect(label = "旋转", max = 3)]
        turn: u8,
    },
    #[inspect(label = "法线贴图")]
    NormalMap {
        #[inspect(label = "图像")]
        image: xrack_ecs::AssetRef,
        #[inspect(label = "法线强度")]
        strength: u8,
    },
    #[inspect(label = "正片叠底")]
    Multiply,
    #[inspect(label = "相加")]
    Add,
    #[inspect(label = "棋盘")]
    Checker(#[inspect(label = "密度", min = 1)] u8),
    #[inspect(label = "条纹")]
    Stripes(#[inspect(label = "密度", min = 1)] u8),
    #[inspect(label = "遮蔽 · 粗糙度 · 金属度")]
    PackedOrm,
    #[inspect(label = "发光颜色")]
    Emission,
    #[inspect(label = "边缘反射")]
    Fresnel,
    #[inspect(label = "颜色反相")]
    Invert,
    #[inspect(label = "表面输出")]
    Finish {
        #[inspect(label = "粗糙度", step = 5)]
        roughness: u8,
        #[inspect(label = "金属度", step = 5)]
        metal: u8,
        #[inspect(label = "自发光", step = 5)]
        glow: u8,
    },
    #[inspect(label = "状态")]
    State {
        #[inspect(label = "状态")]
        pose: Pose,
        #[inspect(label = "片段")]
        clip: String,
        #[inspect(label = "循环")]
        repeat: bool,
    },
}
#[derive(Clone, Default, Debug, Reflect, PartialEq, Eq)]
pub struct Node {
    #[inspect(label = "节点 ID")]
    pub id: u32,
    #[inspect(label = "横坐标", max = 3980)]
    pub x: u32,
    #[inspect(label = "纵坐标", max = 4040)]
    pub y: u32,
    #[inspect(label = "种类")]
    pub kind: NodeKind,
}
#[derive(Clone, Copy, Default, Debug, Reflect, PartialEq, Eq)]
pub enum Guard {
    #[default]
    #[inspect(label = "匹配目标")]
    Match,
    #[inspect(label = "输入")]
    On(Pose),
    #[inspect(label = "停留帧")]
    After(#[inspect(label = "帧数", max = 60000)] u32),
}
#[derive(Clone, Default, Debug, Reflect, PartialEq, Eq)]
pub struct Wire {
    #[inspect(label = "来源")]
    pub from: u32,
    #[inspect(label = "目标")]
    pub to: u32,
    #[inspect(label = "触发")]
    pub guard: Guard,
    #[inspect(label = "过渡帧", max = 500)]
    pub blend: u32,
}
#[derive(Clone, Default, Debug, Reflect, PartialEq, Eq)]
pub struct Graph {
    #[inspect(label = "入口")]
    pub entry: u32,
    #[inspect(label = "节点")]
    pub nodes: Vec<Node>,
    #[inspect(label = "连线")]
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
            .ok_or("父材质已移除被覆盖的节点")?;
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
            _ => return Err("材质参数超出范围或与父节点类型不匹配"),
        }
        Ok(())
    }
}
/// A local reference to an authored output. -1 keeps the parent's value.
/// Instances cannot chain, so resolving a shared graph never recurses.
#[derive(Clone, Debug, Component, Reflect, PartialEq, Eq)]
pub struct MaterialInstance {
    #[inspect(label = "父材质对象")]
    pub source: xrack_ecs::EntityRef,
    #[inspect(label="粗糙度",min=-1,max=255)]
    pub roughness: i32,
    #[inspect(label="金属度",min=-1,max=255)]
    pub metal: i32,
    #[inspect(label="自发光",min=-1,max=255)]
    pub glow: i32,
    #[inspect(label = "节点参数")]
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
            return Err("父材质需要表面输出节点");
        };
        for (field, value) in [
            (roughness, self.roughness),
            (metal, self.metal),
            (glow, self.glow),
        ] {
            if value != -1 {
                *field = u8::try_from(value).map_err(|_| "材质实例参数无效")?
            }
        }
        let mut keys = BTreeSet::new();
        for entry in &self.overrides {
            if !keys.insert((entry.node, entry.channel)) {
                return Err("材质参数重复");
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
    /// Each shared subtree is evaluated once. Conditions must be pure.
    pub fn choose(
        &self,
        check: impl Fn(Condition) -> bool,
        available: impl Fn(Task) -> bool,
    ) -> Option<(u32, Task)> {
        use ResultNode::*;
        let mut results = [Fail; 64];
        for &i in self.order.iter().rev() {
            let node = &self.nodes[i];
            let children = &self.next[i];
            results[i] = match node.kind {
                NodeKind::Check(c) => {
                    let yes = check(c);
                    if let Some(&to) = children.get(usize::from(!yes)) {
                        results[to]
                    } else if yes {
                        Pass
                    } else {
                        Fail
                    }
                }
                NodeKind::Act(t) if available(t) => Action(node.id, t),
                NodeKind::Select => children
                    .iter()
                    .map(|&to| results[to])
                    .find(|r| !matches!(r, Fail))
                    .unwrap_or(Fail),
                NodeKind::Sequence => children
                    .iter()
                    .map(|&to| results[to])
                    .find(|r| !matches!(r, Pass))
                    .unwrap_or(Pass),
                _ => Fail,
            };
        }
        match results[self.root] {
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
                slot += 1
            }
            node.x = 16 + 160 * (slot / 55) as u32;
            node.y = 14 + 72 * (slot % 55) as u32;
        }
    }
    pub fn add(&mut self, kind: NodeKind, x: u32, y: u32) -> Result<u32, &'static str> {
        if self.nodes.len() >= 64 {
            return Err("最多 64 个节点");
        }
        let id = self
            .nodes
            .iter()
            .map(|n| n.id)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or("节点 ID 用尽")?;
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
            return Err("必须保留入口节点");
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
        if self.nodes.len() > 64 || self.wires.len() > 64 {
            return Err("节点或连线超过上限");
        }
        let mut slots = BTreeMap::new();
        for (i, n) in self.nodes.iter().enumerate() {
            if n.id == 0 || slots.insert(n.id, i).is_some() {
                return Err("节点 ID 为零或重复");
            }
            let expected = match &n.kind {
                NodeKind::State { .. } => Domain::Motion,
                kind if kind.material_inputs().is_some() => Domain::Material,
                _ => Domain::Behavior,
            };
            if domain != expected {
                return Err("节点种类与图不匹配");
            }
            if let NodeKind::State { clip, .. } = &n.kind
                && clip.trim().is_empty()
            {
                return Err("动画片段不能为空");
            }
        }
        let root = *slots.get(&self.entry).ok_or("找不到入口节点")?;
        if matches!(
            self.nodes[root].kind,
            NodeKind::PackedOrm | NodeKind::Emission
        ) {
            return Err("通道需要连接到表面输出");
        }
        if matches!(self.nodes[root].kind, NodeKind::NormalMap { .. }) {
            return Err("法线贴图不能作为材质输出");
        }
        let mut next = vec![Vec::<usize>::new(); self.nodes.len()];
        let mut degree = vec![0usize; self.nodes.len()];
        let mut pairs = BTreeSet::new();
        for w in &self.wires {
            let a = *slots.get(&w.from).ok_or("找不到起点")?;
            let b = *slots.get(&w.to).ok_or("找不到终点")?;
            if a == b || !pairs.insert((a, b)) {
                return Err("禁止自连或重复连线");
            }
            if let Some(inputs) = self.nodes[a].kind.material_inputs() {
                if next[a].len() >= inputs {
                    return Err("材质节点的输入已满");
                }
                let channel = |i: usize| match self.nodes[i].kind {
                    NodeKind::NormalMap { .. } => 1,
                    NodeKind::PackedOrm => 2,
                    NodeKind::Emission => 3,
                    _ => 0,
                };
                if matches!(self.nodes[a].kind, NodeKind::Finish { .. }) {
                    if next[a].iter().any(|&other| channel(other) == channel(b)) {
                        return Err("表面的颜色、法线、ORM 和自发光各允许一个输入");
                    }
                } else if channel(b) != 0 {
                    return Err("专用通道只能连接到表面输出");
                }
                if matches!(self.nodes[b].kind, NodeKind::Finish { .. }) {
                    return Err("表面输出不能作为颜色输入");
                }
            }
            if matches!(self.nodes[a].kind, NodeKind::Act(_)) {
                return Err("行动节点没有输出");
            }
            if matches!(self.nodes[a].kind, NodeKind::Check(_)) && next[a].len() >= 2 {
                return Err("条件节点最多两条输出");
            }
            if domain != Domain::Motion && w.guard != Guard::Match {
                return Err("行为连线不能使用动画触发器");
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
            return Err("行为图和材质图不能形成回路");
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
                return Err("颜色纹理超过着色器上限");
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
                    });
                }
            }
        }
        graph
    }
    pub fn transition(&self, from: u32, input: Pose, elapsed: u32) -> Option<&Wire> {
        self.matching_transitions(from, input, elapsed).next()
    }
    /// Edges whose guards pass, in the same priority order used by the player.
    /// Editors can show shadowed edges without duplicating the runtime rules.
    pub fn matching_transitions(
        &self,
        from: u32,
        input: Pose,
        elapsed: u32,
    ) -> impl Iterator<Item = &Wire> {
        self.wires
            .iter()
            .filter(move |w| w.from == from)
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
