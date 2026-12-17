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
/// A static tint expression. Edges point from the output to its dependencies.
/// Missing inputs inherit the object's authored tint.
#[derive(Clone, Debug, Component, Reflect, PartialEq, Eq)]
pub struct MaterialGraph {
    pub graph: Graph,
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
impl MaterialGraph {
    pub fn tint(&self, base: [u8; 3]) -> Result<[u8; 3], &'static str> {
        let plan = self.graph.compile(Domain::Material)?;
        let mut values = [base; 64];
        for &i in plan.order.iter().rev() {
            values[i] = match plan.nodes[i].kind {
                NodeKind::Color(rgb) => rgb,
                NodeKind::Mix(weight) => {
                    let w = u32::from(weight);
                    let arg = |k: usize| plan.next[i].get(k).map_or(base, |&n| values[n]);
                    let a = arg(0);
                    let b = arg(1);
                    std::array::from_fn(|c| {
                        ((u32::from(a[c]) * (255 - w) + u32::from(b[c]) * w + 127) / 255) as u8
                    })
                }
                _ => return Err("材质节点无效"),
            };
        }
        Ok(values[plan.root])
    }
}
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
            let expected = match n.kind {
                NodeKind::State { .. } => Domain::Motion,
                NodeKind::Color(_) | NodeKind::Mix(_) => Domain::Material,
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
        let mut next = vec![Vec::new(); self.nodes.len()];
        let mut degree = vec![0usize; self.nodes.len()];
        let mut pairs = BTreeSet::new();
        for w in &self.wires {
            let a = *slots.get(&w.from).ok_or("找不到起点")?;
            let b = *slots.get(&w.to).ok_or("找不到终点")?;
            if a == b || !pairs.insert((a, b)) {
                return Err("禁止自连或重复连线");
            }
            if matches!(self.nodes[a].kind, NodeKind::Color(_)) {
                return Err("常量颜色不接受依赖");
            }
            if matches!(self.nodes[a].kind, NodeKind::Mix(_)) && next[a].len() >= 2 {
                return Err("混合节点最多两个输入");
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
        self.wires.iter().filter(|w| w.from == from).find(|w| {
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
