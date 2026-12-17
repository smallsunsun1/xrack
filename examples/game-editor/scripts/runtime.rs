//! The same driver runs in the editor and the packaged player. Breakpoints
//! are supplied by the editor, never by a loaded project.
use crate::{WorldMap, invalid, play::Appearance};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io,
};
use xrack_ecs::{Entity, Registry, World};
use xrack_game::{
    combat::CombatEvent,
    map::Placement,
    rules::flow::{Events, Op, Program, Script, State},
};

pub(super) const OUTPUTS: [&str; 5] = [
    "Appearance.yaw",
    "Appearance.spin",
    "Appearance.scale",
    "Appearance.pitch",
    "Appearance.roll",
];
pub(super) const INPUTS: [&str; 8] = [
    "Tick",
    "Health",
    "Mana",
    "Appearance.yaw",
    "Appearance.spin",
    "Appearance.scale",
    "Appearance.pitch",
    "Appearance.roll",
];

pub(crate) fn compile(script: &Script, reg: &Registry) -> io::Result<Program> {
    for n in &script.nodes {
        match &n.op {
            Op::Write { field, .. } if !OUTPUTS.contains(&field.as_str()) => {
                return Err(invalid("不可写入这个组件字段"));
            }
            Op::Read { field, .. } if !INPUTS.contains(&field.as_str()) => {
                return Err(invalid("不可读取这个组件字段"));
            }
            _ => {}
        }
    }
    script.compile(reg).map_err(invalid_owned)
}
fn invalid_owned(message: String) -> io::Error {
    invalid(&message)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Drive {
    Continue,
    Into,
    Over,
    Out,
}
#[derive(Clone, Copy)]
pub(crate) struct Stop {
    pub actor: u32,
    pub node: u32,
    pub depth: usize,
}
#[derive(Default)]
pub(crate) struct Runner {
    programs: BTreeMap<u32, (Entity, Program)>,
    pub breaks: BTreeSet<(u32, u32)>,
    pub stopped: Option<Stop>,
    pub last: BTreeMap<u32, u32>,
    pub trace: VecDeque<(u32, String)>,
    pub pending: bool,
    pub executed: usize,
}

impl Runner {
    pub fn build(world: &mut World, reg: &Registry) -> io::Result<Self> {
        let mut run = Self::default();
        let owners: Vec<_> = world.query::<Script>().map(|(id, _)| id).collect();
        for id in owners {
            run.attach(world, reg, id)?;
        }
        Ok(run)
    }
    pub fn attach(&mut self, world: &mut World, reg: &Registry, entity: Entity) -> io::Result<()> {
        let Some(script) = world.get::<Script>(entity) else {
            return Ok(());
        };
        let id = world
            .get::<Placement>(entity)
            .ok_or_else(|| invalid("脚本缺少场景对象"))?
            .id;
        let program = compile(script, reg)?;
        if let Some(s) = world.get::<State>(entity) {
            program.validate(s).map_err(invalid_owned)?;
            self.pending |= s.next().is_some();
        } else {
            world
                .insert(entity, program.state())
                .map_err(|_| invalid("脚本状态初始化失败"))?;
        }
        self.programs.insert(id, (entity, program));
        Ok(())
    }
    pub fn replacement(
        &self,
        world: &World,
        id: u32,
        script: &Script,
        registry: &Registry,
    ) -> io::Result<Program> {
        let (entity, _) = self
            .programs
            .get(&id)
            .ok_or_else(|| invalid("脚本对象未挂载"))?;
        let old = world
            .get::<Script>(*entity)
            .ok_or_else(|| invalid("缺少原始脚本"))?;
        if !old
            .variables
            .iter()
            .map(|v| &v.name)
            .eq(script.variables.iter().map(|v| &v.name))
        {
            return Err(invalid("变量布局已改变，停止试玩后再加载"));
        }
        let state = world
            .get::<State>(*entity)
            .ok_or_else(|| invalid("缺少脚本状态"))?;
        if state.next().is_some() || state.waiting().next().is_some() {
            return Err(invalid("脚本仍暂停或等待中，请先完成当前事件"));
        }
        compile(script, registry)
    }
    pub fn replace(&mut self, id: u32, next: Program) {
        if let Some((_, program)) = self.programs.get_mut(&id) {
            *program = next;
            self.last.remove(&id);
            self.trace.retain(|(key, _)| *key != id);
        }
    }

    pub fn remove(&mut self, id: u32) {
        self.programs.remove(&id);
        self.last.remove(&id);
        self.breaks.retain(|&(actor, _)| actor != id);
        if self.stopped.is_some_and(|s| s.actor == id) {
            self.stopped = None;
        }
    }
    pub fn state<'a>(&self, world: &'a World, id: u32) -> Option<&'a State> {
        world.get(self.programs.get(&id)?.0)
    }
    pub fn schedule(&mut self, world: &mut World, tick: u64) -> Result<(), String> {
        if self.programs.is_empty() {
            return Ok(());
        }
        if self.pending {
            return Err("上次脚本事件还未完成".into());
        }
        self.executed = 0;
        let mut events = BTreeMap::<u32, Events>::new();
        for event in world.current_events::<CombatEvent>() {
            if let CombatEvent::Cast {
                source,
                target,
                kind,
                amount,
                ..
            } = *event
            {
                if let Some(p) = world.get::<Placement>(source) {
                    events.entry(p.id).or_default().cast = true;
                }
                if kind == xrack_game::combat::SkillKind::Damage
                    && amount > 0
                    && let Some(p) = world.get::<Placement>(target)
                {
                    events.entry(p.id).or_default().hit = true;
                }
            }
        }
        for (&id, (e, p)) in &self.programs {
            let state = world.get_mut::<State>(*e).ok_or("脚本状态不存在")?;
            p.schedule(state, tick, events.get(&id).copied().unwrap_or_default())?;
            self.pending |= state.next().is_some();
        }
        Ok(())
    }
    pub fn trigger(&mut self, world: &mut World, id: u32) -> Result<(), String> {
        if self.pending {
            return Err("请先完成暂停的脚本".into());
        }
        let (e, p) = self.programs.get(&id).ok_or("对象没有脚本")?;
        p.trigger(world.get_mut(*e).ok_or("脚本状态不存在")?)?;
        self.executed = 0;
        self.pending = true;
        Ok(())
    }
    pub fn drive(
        &mut self,
        world: &mut World,
        reg: &Registry,
        scene: &mut WorldMap,
        tick: u64,
        mode: Drive,
    ) -> Result<(), String> {
        let resume = self.stopped.take();
        let mut ran = false;
        for (&actor, (entity, program)) in &self.programs {
            let id = *entity;
            let mut state = world.get::<State>(id).ok_or("脚本状态不存在")?.clone();
            if state.next().is_none() {
                continue;
            }
            let mut dirty = false;
            let outcome = (|| {
                while let Some(node) = state.next() {
                    let depth = state.calls().len();
                    let here = Stop { actor, node, depth };
                    let step_stop = ran
                        && match mode {
                            Drive::Continue => false,
                            Drive::Into => true,
                            Drive::Over => {
                                resume.is_none_or(|p| p.actor != actor || depth <= p.depth)
                            }
                            Drive::Out => {
                                resume.is_none_or(|p| p.actor != actor || depth < p.depth)
                            }
                        };
                    let skip = !ran && resume.is_some_and(|p| p.actor == actor && p.node == node);
                    if step_stop || (!skip && self.breaks.contains(&(actor, node))) {
                        self.stopped = Some(here);
                        break;
                    }
                    if self.executed >= 32768 {
                        self.stopped = Some(here);
                        return Err("已达到单帧脚本执行预算".to_owned());
                    }
                    let effect = program
                        .step(&mut state, reg, world, id, tick)
                        .map_err(|e| {
                            self.stopped = Some(here);
                            format!("对象 #{actor} · 节点 #{node} · {e}")
                        })?
                        .ok_or("脚本没有可执行节点")?;
                    dirty |= effect.written.is_some();
                    self.last.insert(actor, node);
                    let label = effect.text.unwrap_or_else(|| {
                        program
                            .node(node)
                            .map_or_else(String::new, |n| super::title(&n.op).to_owned())
                    });
                    self.trace
                        .push_front((actor, format!("{tick}   #{node}   {label}")));
                    self.trace.truncate(64);
                    self.executed += 1;
                    ran = true;
                }
                Ok::<_, String>(())
            })();
            // A stopped frame can be checkpointed before the next game tick.
            world.insert(id, state).map_err(|_| "无法保存脚本状态")?;
            if dirty {
                let value = world.get::<Appearance>(id).ok_or("外观组件不存在")?;
                let mut fields = scene.scene.components(actor).cloned().unwrap_or_default();
                fields.insert(
                    "Appearance".into(),
                    xrack_ecs::Inspection::collect(value).stored,
                );
                scene
                    .set_components(actor, fields)
                    .map_err(|e| e.to_string())?;
            }
            outcome?;
            if self.stopped.is_some() {
                return Ok(());
            }
        }
        self.pending = false;
        Ok(())
    }
}
