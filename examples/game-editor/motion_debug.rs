//! Observe real fixed-step transitions. Inspecting an older transition
//! changes only the graph selection and never rewinds the running world.
use super::{Editor, Studio, invalid, play};
use std::{collections::BTreeSet, io};
use xrack_game::{
    animation::{Animator, MotionTransition, Player},
    graph::MotionGraph,
    map::Placement,
};

#[derive(Default)]
pub(super) struct Monitor {
    stops: BTreeSet<(usize, u32, u32)>,
    pub cursor: Option<u64>,
}
#[derive(Clone, Copy)]
pub(super) struct Entry {
    pub tick: u64,
    pub id: u32,
    pub event: MotionTransition,
}

impl Monitor {
    pub(super) fn collect(
        &mut self,
        session: &mut play::Session,
        level: usize,
    ) -> Option<(u32, u32)> {
        let tick = session.runtime.app.time().tick;
        let world = &session.runtime.app.world;
        let mut hit = None;
        for &event in world.current_events::<MotionTransition>() {
            let Some(p) = world.get::<Placement>(event.entity) else {
                continue;
            };
            let id = p.id;
            session.transitions.push_back(Entry { tick, id, event });
            if session.transitions.len() > 256 {
                session.transitions.pop_front();
            }
            if self.stops.contains(&(level, id, event.to)) && hit.is_none() {
                hit = Some((id, event.to));
            }
        }
        if hit.is_some() {
            session.runtime.app.pause(true);
            self.cursor = None;
        }
        hit
    }
    pub(super) fn publish(
        &self,
        ui: &mut Studio,
        session: Option<&play::Session>,
        level: usize,
        id: u32,
        node: u32,
    ) {
        ui.set_motion_stop(self.stops.contains(&(level, id, node)));
        ui.set_motion_history(self.cursor.is_some());
        let Some(session) = session else {
            ui.set_motion_trace(format!(
                "状态 #{node}    ·    选中节点设置进入断点，试玩后可回看最近的状态切换"
            ));
            ui.set_motion_progress(0.);
            return;
        };
        let world = &session.runtime.app.world;
        let Some(e) = session.entity(id) else {
            return;
        };
        let Some(player) = world.get::<Player>(e) else {
            ui.set_motion_trace("对象没有 Animator".into());
            ui.set_motion_progress(0.);
            return;
        };
        let last = session.transition(id, self.cursor);
        let status = if let Some(a) = world.get::<Animator>(e) {
            let s = player.sample_graph(
                a,
                world.get::<MotionGraph>(e),
                session.runtime.app.time().delta,
            );
            ui.set_motion_progress(if s.target.is_empty() { 1. } else { s.blend });
            if s.target.is_empty() {
                format!("{} · {} 帧", s.source, player.ticks)
            } else {
                format!("{} → {}  {:.0}%", s.source, s.target, s.blend * 100.)
            }
        } else {
            String::new()
        };
        let history = last.map_or_else(
            || "等待进入状态".to_owned(),
            |row| {
                let v = row.event;
                if v.guard.is_none() {
                    return format!(
                        "F{}  入口 #{}    ·    输入 {:?}",
                        row.tick, v.to, v.requested
                    );
                }
                format!(
                    "F{}  #{} → #{}  {:?} · {}  停留 {} 帧  混合 {} 帧",
                    row.tick,
                    v.from,
                    v.to,
                    v.requested,
                    v.guard.map_or_else(|| "入口".into(), |g| format!("{g:?}")),
                    v.elapsed,
                    v.blend
                )
            },
        );
        ui.set_motion_trace(format!("{history}     /     实时 {status}"));
    }
}
impl play::Session {
    pub(super) fn transition(&self, id: u32, cursor: Option<u64>) -> Option<Entry> {
        self.transitions
            .iter()
            .rev()
            .find(|row| {
                row.id == id
                    && cursor.is_none_or(|n| n == row.tick)
                    && self.entity(id) == Some(row.event.entity)
            })
            .copied()
    }
}
impl Editor {
    pub(super) fn debug_motion(&mut self, action: &str) -> io::Result<&'static str> {
        let id = self.selected.ok_or_else(|| invalid("请选择动画对象"))?;
        let node = self.panels.graph.node;
        if self.panels.mode != 6
            || !self
                .doc
                .current()
                .scene
                .components(id)
                .is_some_and(|m| m.contains_key("MotionGraph"))
        {
            return Err(invalid("请先启用动画状态图"));
        }
        if action == "motion-break" {
            let key = (self.levels.index, id, node);
            if !self.motion_monitor.stops.remove(&key) {
                self.motion_monitor.stops.insert(key);
                return Ok("进入该状态时将在固定帧结束后暂停");
            }
            return Ok("已移除状态断点");
        }
        let s = self.session.as_ref().ok_or_else(|| invalid("请先试玩"))?;
        let cursor = self.motion_monitor.cursor;
        let current = s.transition(id, cursor);
        let entry = match action {
            "motion-older" => s
                .transitions
                .iter()
                .rev()
                .find(|r| {
                    r.id == id
                        && s.entity(id) == Some(r.event.entity)
                        && current.is_none_or(|c| r.tick < c.tick)
                })
                .copied(),
            "motion-newer" => s
                .transitions
                .iter()
                .find(|r| {
                    r.id == id
                        && s.entity(id) == Some(r.event.entity)
                        && current.is_some_and(|c| r.tick > c.tick)
                })
                .copied(),
            "motion-follow" => s.transition(id, None),
            _ => return Err(invalid("无效动画调试命令")),
        }
        .ok_or_else(|| invalid("没有更多状态切换记录"))?;
        self.motion_monitor.cursor = (action != "motion-follow").then_some(entry.tick);
        self.panels.graph.node = entry.event.to;
        self.panels.graph.wire = None;
        Ok("已定位实际过渡，模拟世界保持当前时间")
    }
}
