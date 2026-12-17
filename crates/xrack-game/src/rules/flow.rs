//! Deterministic event graphs. Instructions refer to stable node IDs. A
//! saved task stores its next instruction, never a native closure or pointer.
use super::{Field, Kind};
use std::collections::{BTreeMap, BTreeSet};
use xrack_ecs::{Component, Entity, Reflect, Registry, World};

pub const MAX_NODES: usize = 48;
pub const MAX_VARIABLES: usize = 8;
const MAX_ENTRIES: usize = 8;
const MAX_DEPTH: usize = 12;
const MAX_STEPS: usize = 512;

#[derive(Debug, Clone, Default, PartialEq, Eq, Reflect)]
pub struct Variable {
    #[inspect(label = "变量名")]
    pub name: String,
    #[inspect(label = "初始值")]
    pub initial: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Reflect)]
pub enum Op {
    #[default]
    #[inspect(label = "开始")]
    Start,
    #[inspect(label = "周期")]
    Every(#[inspect(label = "间隔帧", min = 1, max = 60000)] u32),
    #[inspect(label = "施放")]
    Cast,
    #[inspect(label = "受击")]
    Hit,
    #[inspect(label = "手动事件")]
    Manual,
    #[inspect(label = "赋值")]
    Set { var: u32, value: i32 },
    #[inspect(label = "累加")]
    Add { var: u32, value: i32 },
    #[inspect(label = "乘法")]
    Multiply { var: u32, value: i32 },
    #[inspect(label = "条件")]
    IfLess { var: u32, limit: i32 },
    #[inspect(label = "函数")]
    Function(String),
    #[inspect(label = "调用")]
    Call(u32),
    #[inspect(label = "返回")]
    Return,
    #[inspect(label = "延迟")]
    Wait(#[inspect(label = "帧数", min = 1, max = 60000)] u32),
    #[inspect(label = "读取")]
    Read { var: u32, field: String },
    #[inspect(label = "写入")]
    Write { var: u32, field: String },
    #[inspect(label = "记录")]
    Trace { var: u32, label: String },
}
impl Op {
    pub fn event(&self) -> bool {
        matches!(
            self,
            Self::Start | Self::Every(_) | Self::Cast | Self::Hit | Self::Manual
        )
    }
    pub fn variable(&self) -> Option<u32> {
        match self {
            Self::Set { var, .. }
            | Self::Add { var, .. }
            | Self::Multiply { var, .. }
            | Self::IfLess { var, .. }
            | Self::Read { var, .. }
            | Self::Write { var, .. }
            | Self::Trace { var, .. } => Some(*var),
            _ => None,
        }
    }
    pub fn ports(&self) -> usize {
        match self {
            Self::Return => 0,
            Self::IfLess { .. } => 2,
            _ => 1,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Reflect)]
pub struct Node {
    pub id: u32,
    #[inspect(max = 3950)]
    pub x: u32,
    #[inspect(max = 4024)]
    pub y: u32,
    pub op: Op,
    pub next: u32,
    pub otherwise: u32,
}
#[derive(Debug, Clone, PartialEq, Eq, Component, Reflect)]
pub struct Script {
    pub variables: Vec<Variable>,
    pub nodes: Vec<Node>,
}
impl Default for Script {
    fn default() -> Self {
        Self {
            variables: vec![Variable {
                name: "Count".into(),
                initial: 0,
            }],
            nodes: vec![Node {
                id: 1,
                x: 18,
                y: 40,
                ..Default::default()
            }],
        }
    }
}

#[derive(Default, Clone, Debug, Reflect, PartialEq, Eq)]
struct Task {
    entry: u32,
    pc: u32,
    wait: u32,
    calls: Vec<u32>,
}
/// Per-entity checkpoint data. Debugger configuration belongs to the editor.
#[derive(Default, Clone, Debug, Reflect, Component, PartialEq, Eq)]
pub struct State {
    started: bool,
    values: Vec<i32>,
    tasks: Vec<Task>,
}
impl State {
    /// Replace one value without advancing the execution cursor. The host
    /// decides when a debugger may mutate a running instance.
    pub fn set_value(&mut self, slot: usize, value: i32) -> Result<(), String> {
        *self.values.get_mut(slot).ok_or("变量不存在")? = value;
        Ok(())
    }
    pub fn values(&self) -> &[i32] {
        &self.values
    }
    pub fn next(&self) -> Option<u32> {
        self.tasks.iter().find(|t| t.wait == 0).map(|t| t.pc)
    }
    pub fn calls(&self) -> &[u32] {
        self.tasks
            .iter()
            .find(|t| t.wait == 0)
            .map_or(&[], |t| t.calls.as_slice())
    }
    pub fn waiting(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.tasks
            .iter()
            .filter(|t| t.wait > 0)
            .map(|t| (t.entry, t.wait))
    }
}

#[derive(Clone, Copy, Default)]
pub struct Events {
    pub cast: bool,
    pub hit: bool,
}

pub struct Program {
    nodes: BTreeMap<u32, Node>,
    variables: Vec<Variable>,
    entries: Vec<u32>,
    fields: BTreeMap<u32, Field>,
}
pub struct Effect {
    pub executed: u32,
    pub next: u32,
    pub text: Option<String>,
    pub written: Option<String>,
}
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= 32
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
}
fn field(path: &str, writer: bool, reg: &Registry) -> Result<Field, String> {
    let Some((component, key)) = path.split_once('.') else {
        return Err("字段需要指定组件和属性".into());
    };
    let f = Field {
        component: component.to_owned(),
        path: key.to_owned(),
    };
    if f.kind(reg, writer)? != Kind::Number {
        return Err("脚本只接受数值字段".into());
    }
    Ok(f)
}

impl Script {
    pub fn node(&self, id: u32) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }
    pub fn compile(&self, reg: &Registry) -> Result<Program, String> {
        if self.nodes.is_empty()
            || self.nodes.len() > MAX_NODES
            || self.variables.is_empty()
            || self.variables.len() > MAX_VARIABLES
        {
            return Err("脚本需要 1–48 个节点和 1–8 个变量".into());
        }
        let mut names = BTreeSet::new();
        for v in &self.variables {
            if !valid_name(&v.name) || !names.insert(&v.name) {
                return Err("变量名无效或重复".into());
            }
        }
        let mut functions = BTreeSet::new();
        let mut nodes = BTreeMap::new();
        let mut entries = Vec::new();
        let mut fields = BTreeMap::new();
        for n in &self.nodes {
            if n.id == 0 || nodes.insert(n.id, n.clone()).is_some() || n.x > 3950 || n.y > 4024 {
                return Err(format!("#{} 编号或位置无效", n.id));
            }
            if n.op
                .variable()
                .is_some_and(|i| i as usize >= self.variables.len())
            {
                return Err(format!("#{} 变量不存在", n.id));
            }
            if n.op.event() {
                entries.push(n.id)
            }
            match &n.op {
                Op::Every(t) | Op::Wait(t) if !(1..=60000).contains(t) => {
                    return Err(format!("#{} 帧数需要在 1 到 60000 之间", n.id));
                }
                Op::Function(name) if !valid_name(name) || !functions.insert(name) => {
                    return Err(format!("#{} 函数名无效或重复", n.id));
                }
                Op::Trace { label, .. }
                    if label.chars().count() > 64 || label.chars().any(char::is_control) =>
                {
                    return Err(format!("#{} 日志标签过长或包含控制字符", n.id));
                }
                Op::Read { field: s, .. } if matches!(s.as_str(), "Tick" | "Health" | "Mana") => {}
                Op::Read { field: s, .. } | Op::Write { field: s, .. } => {
                    fields.insert(
                        n.id,
                        field(s, matches!(n.op, Op::Write { .. }), reg)
                            .map_err(|e| format!("#{} · {e}", n.id))?,
                    );
                }
                _ => {}
            }
        }
        if entries.is_empty() || entries.len() > MAX_ENTRIES {
            return Err("脚本需要 1–8 个事件入口".into());
        }
        for n in &self.nodes {
            for (slot, id) in [n.next, n.otherwise].into_iter().enumerate() {
                if id == 0 {
                    continue;
                }
                let target = nodes
                    .get(&id)
                    .ok_or_else(|| format!("#{} 指向不存在的节点 #{id}", n.id))?;
                if slot >= n.op.ports() || target.op.event() || matches!(target.op, Op::Function(_))
                {
                    return Err(format!("#{} 到 #{id} 的执行连线无效", n.id));
                }
            }
            if let Op::Call(id) = n.op
                && !nodes
                    .get(&id)
                    .is_some_and(|v| matches!(v.op, Op::Function(_)))
            {
                return Err(format!("#{} 引用的函数不存在", n.id));
            }
        }
        // Count the longest path through each branch and through a call
        // plus its continuation. This bounds nested fan-out before playback.
        fn visit(
            id: u32,
            nodes: &BTreeMap<u32, Node>,
            memo: &mut BTreeMap<u32, (usize, usize)>,
            active: &mut BTreeSet<u32>,
        ) -> Result<(usize, usize), String> {
            if id == 0 {
                return Ok((0, 0));
            }
            if let Some(v) = memo.get(&id) {
                return Ok(*v);
            }
            if !active.insert(id) {
                return Err(format!("#{id} 检测到执行环路或递归调用"));
            }
            let n = &nodes[&id];
            let a = visit(n.next, nodes, memo, active)?;
            let b = visit(n.otherwise, nodes, memo, active)?;
            let call = if let Op::Call(target) = n.op {
                let (cost, depth) = visit(target, nodes, memo, active)?;
                (cost, depth + 1)
            } else {
                (0, 0)
            };
            let cost = 1 + a.0.max(b.0) + call.0;
            let depth = a.1.max(b.1).max(call.1);
            if cost > MAX_STEPS || depth > MAX_DEPTH {
                return Err(format!("#{id} 超过单事件执行或调用深度上限"));
            }
            active.remove(&id);
            memo.insert(id, (cost, depth));
            Ok((cost, depth))
        }
        let mut memo = BTreeMap::new();
        for &id in nodes.keys() {
            visit(id, &nodes, &mut memo, &mut BTreeSet::new())?;
        }
        entries.sort_unstable();
        Ok(Program {
            nodes,
            variables: self.variables.clone(),
            entries,
            fields,
        })
    }
}
impl Program {
    pub fn node(&self, id: u32) -> Option<&Node> {
        self.nodes.get(&id)
    }
    pub fn state(&self) -> State {
        State {
            values: self.variables.iter().map(|v| v.initial).collect(),
            ..Default::default()
        }
    }
    pub fn validate(&self, state: &State) -> Result<(), String> {
        let mut entries = BTreeSet::new();
        if state.values.len() != self.variables.len()
            || state.tasks.len() > MAX_ENTRIES
            || state.tasks.iter().any(|t| {
                !self.entries.contains(&t.entry)
                    || !entries.insert(t.entry)
                    || !self.nodes.contains_key(&t.pc)
                    || t.wait > 60000
                    || t.calls.len() > MAX_DEPTH
                    || t.calls
                        .iter()
                        .any(|id| !self.node(*id).is_some_and(|n| matches!(n.op, Op::Call(_))))
            })
        {
            return Err("存档中的脚本状态与图不匹配".into());
        }
        Ok(())
    }
    /// One in-flight invocation per entry. Coalesce an event while its
    /// previous invocation is sleeping. Only a fixed tick ages a delay.
    pub fn schedule(&self, state: &mut State, tick: u64, events: Events) -> Result<(), String> {
        self.validate(state)?;
        for t in &mut state.tasks {
            t.wait = t.wait.saturating_sub(1);
        }
        for &entry in &self.entries {
            let fire = match self.nodes[&entry].op {
                Op::Start => !state.started,
                Op::Every(period) => tick.is_multiple_of(u64::from(period)),
                Op::Cast => events.cast,
                Op::Hit => events.hit,
                _ => false,
            };
            if fire {
                Self::enqueue(state, entry);
            }
        }
        state.started = true;
        Ok(())
    }
    pub fn trigger(&self, state: &mut State) -> Result<(), String> {
        self.validate(state)?;
        let mut any = false;
        for &id in &self.entries {
            if matches!(self.nodes[&id].op, Op::Manual) {
                any |= Self::enqueue(state, id);
            }
        }
        if !any {
            return Err("没有可触发的空闲手动事件".into());
        }
        Ok(())
    }
    fn enqueue(state: &mut State, entry: u32) -> bool {
        if state.tasks.iter().any(|t| t.entry == entry) {
            return false;
        }
        state.tasks.push(Task {
            entry,
            pc: entry,
            ..Default::default()
        });
        true
    }
    /// Execute exactly one node. Validate input and compute all fallible
    /// results before advancing the program counter or changing a variable.
    pub fn step(
        &self,
        state: &mut State,
        registry: &Registry,
        world: &mut World,
        entity: Entity,
        tick: u64,
    ) -> Result<Option<Effect>, String> {
        self.validate(state)?;
        let Some(slot) = state.tasks.iter().position(|t| t.wait == 0) else {
            return Ok(None);
        };
        if !world.contains(entity) {
            return Err("脚本对象已失效".into());
        }
        let task = &mut state.tasks[slot];
        let n = &self.nodes[&task.pc];
        let mut next = n.next;
        let mut text = None;
        let mut written = None;
        let values = &mut state.values;
        match &n.op {
            Op::Set { var, value } => values[*var as usize] = *value,
            Op::Add { var, value } => {
                let v = &mut values[*var as usize];
                *v = v.checked_add(*value).ok_or("加法溢出")?;
            }
            Op::Multiply { var, value } => {
                let v = &mut values[*var as usize];
                *v = v.checked_mul(*value).ok_or("乘法溢出")?;
            }
            Op::IfLess { var, limit } => {
                if values[*var as usize] >= *limit {
                    next = n.otherwise
                }
            }
            Op::Call(target) => {
                if task.calls.len() >= MAX_DEPTH {
                    return Err("调用栈已满".into());
                }
                task.calls.push(n.id);
                next = *target;
            }
            Op::Return => next = 0,
            Op::Wait(t) => task.wait = *t,
            Op::Trace { var, label } => {
                text = Some(format!(
                    "{label}  {} = {}",
                    self.variables[*var as usize].name, values[*var as usize]
                ))
            }
            Op::Read { var, field } => {
                let value = match field.as_str() {
                    "Tick" => i32::try_from(tick).map_err(|_| "时钟超出整数范围")?,
                    "Health" | "Mana" => {
                        let v = world
                            .get::<crate::combat::Vitals>(entity)
                            .ok_or("对象没有生命或法力数据")?;
                        i32::try_from(if field == "Health" { v.health } else { v.mana })
                            .map_err(|_| "属性超出整数范围")?
                    }
                    _ => {
                        let f = &self.fields[&n.id];
                        registry
                            .read(world, entity, &f.component, &f.path)
                            .ok_or("读取目标不存在")?
                            .parse::<i32>()
                            .map_err(|_| "需要整数属性")?
                    }
                };
                values[*var as usize] = value;
            }
            Op::Write { var, .. } => {
                let f = &self.fields[&n.id];
                registry
                    .write(
                        world,
                        entity,
                        &f.component,
                        &f.path,
                        &values[*var as usize].to_string(),
                    )
                    .map_err(|e| e.to_string())?;
                written = Some(f.component.clone());
            }
            _ => {}
        }
        while next == 0 {
            let Some(site) = task.calls.pop() else { break };
            next = self.nodes[&site].next;
        }
        task.pc = next;
        if next == 0 {
            state.tasks.remove(slot);
        }
        Ok(Some(Effect {
            executed: n.id,
            next,
            text,
            written,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Clone, Default, Component, Reflect)]
    struct Target {
        n: i32,
    }
    fn make(ops: Vec<(Op, u32, u32)>) -> Script {
        Script {
            nodes: ops
                .into_iter()
                .enumerate()
                .map(|(i, (op, next, otherwise))| Node {
                    id: i as u32 + 1,
                    op,
                    next,
                    otherwise,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }
    #[test]
    fn call_delay_restore_branch_and_reflected_write() -> Result<(), String> {
        let mut reg = Registry::default();
        reg.register::<Target>("Target").unwrap();
        let program = make(vec![
            (Op::Start, 2, 0),
            (Op::Call(5), 3, 0),
            (Op::IfLess { var: 0, limit: 4 }, 4, 8),
            (
                Op::Write {
                    var: 0,
                    field: "Target.n".into(),
                },
                0,
                0,
            ),
            (Op::Function("bump".into()), 6, 0),
            (Op::Wait(2), 7, 0),
            (Op::Add { var: 0, value: 3 }, 0, 0),
            (Op::Set { var: 0, value: 999 }, 0, 0),
        ])
        .compile(&reg)?;
        let mut w = World::new();
        let e = w.spawn((Target::default(),));
        let mut state = program.state();
        program.schedule(&mut state, 1, Events::default())?;
        let mut trace = Vec::new();
        while let Some(effect) = program.step(&mut state, &reg, &mut w, e, 1)? {
            trace.push(effect.executed);
        }
        assert_eq!(trace, [1, 2, 5, 6]);
        let fields = xrack_ecs::Inspection::collect(&state).stored;
        let mut restored = State::from_fields(&fields).unwrap();
        assert_eq!(restored, state);
        program.schedule(&mut restored, 2, Events::default())?;
        assert_eq!(restored.next(), None);
        program.schedule(&mut restored, 3, Events::default())?;
        assert_eq!(restored.calls(), [2]);
        while let Some(effect) = program.step(&mut restored, &reg, &mut w, e, 3)? {
            trace.push(effect.executed);
        }
        assert_eq!(trace, [1, 2, 5, 6, 7, 3, 4]);
        assert_eq!(w.get::<Target>(e).unwrap().n, 3);
        program.schedule(&mut restored, 4, Events::default())?;
        assert_eq!(restored.next(), None);
        Ok(())
    }
    #[test]
    fn invalid_edges_recursion_and_nonfinite_work_are_rejected() {
        let r = Registry::default();
        for graph in [
            make(vec![(Op::Start, 1, 0)]),
            make(vec![(Op::Start, 99, 0)]),
            make(vec![
                (Op::Start, 2, 0),
                (Op::Call(3), 0, 0),
                (Op::Function("f".into()), 2, 0),
            ]),
            make(vec![(Op::Every(0), 0, 0)]),
            make(vec![
                (Op::Start, 2, 0),
                (Op::Set { var: 1, value: 0 }, 0, 0),
            ]),
            make(vec![
                (Op::Start, 2, 0),
                (
                    Op::Write {
                        var: 0,
                        field: "unknown.n".into(),
                    },
                    0,
                    0,
                ),
            ]),
        ] {
            assert!(graph.compile(&r).is_err());
        }
    }
    #[test]
    fn overflow_stops_before_mutation_and_events_coalesce() -> Result<(), String> {
        let r = Registry::default();
        let mut w = World::new();
        let e = w.spawn((Target::default(),));
        let p = make(vec![
            (Op::Manual, 2, 0),
            (
                Op::Set {
                    var: 0,
                    value: i32::MAX,
                },
                3,
                0,
            ),
            (Op::Add { var: 0, value: 1 }, 0, 0),
        ])
        .compile(&r)?;
        let mut s = p.state();
        p.trigger(&mut s)?;
        assert!(p.trigger(&mut s).is_err());
        for _ in 0..2 {
            p.step(&mut s, &r, &mut w, e, 0)?;
        }
        let before = s.clone();
        assert!(p.step(&mut s, &r, &mut w, e, 0).is_err());
        assert_eq!(before, s);
        Ok(())
    }
}
