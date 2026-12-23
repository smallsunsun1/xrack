//! Observe real fixed-step transitions. Inspecting an older transition
//! changes only the graph selection and never rewinds the running world.
use super::{Editor, Studio, invalid, play};
use std::{collections::BTreeSet, io};
use xrack_game::{
    animation::{Animator, MotionCause, MotionPlayback, MotionTransition, PlaybackMode, Player},
    graph::MotionGraph,
    map::Placement,
};

#[derive(Default)]
pub(super) struct Monitor {
    stops: BTreeSet<(usize, u32, u32)>,
    pub cursor: Option<u64>,
    inspecting: bool,
    reveal: bool,
    pub(super) regions: super::motion_regions::Browser,
}
use crate::studio_ui::MotionReadout;
use play::Entry;
impl Monitor {
    pub(super) fn follow(&mut self) {
        self.cursor = None;
        self.inspecting = false;
        self.reveal = true;
    }
    pub(super) fn inspect(&mut self) {
        self.cursor = None;
        self.inspecting = true;
        self.reveal = true;
    }
    pub(super) fn focus(
        &mut self,
        session: Option<&play::Session>,
        id: u32,
        selection: &mut super::nodes::Selection,
    ) {
        if self.inspecting || self.cursor.is_some() {
            return;
        }
        let Some(live) = session
            .and_then(|s| s.runtime.app.world.get::<Player>(s.entity(id)?))
            .map(|p| p.node)
            .filter(|&n| n != 0)
        else {
            return;
        };
        if selection.object != Some(id) || selection.node != live {
            *selection = super::nodes::Selection {
                object: Some(id),
                node: live,
                ..Default::default()
            };
            self.reveal = true;
        }
    }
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
            session.pause(true);
            self.follow();
        }
        hit
    }
    pub(super) fn publish(
        &mut self,
        ui: &mut Studio,
        session: Option<&play::Session>,
        level: usize,
        id: u32,
        node: u32,
    ) {
        ui.set_motion_stop(self.stops.contains(&(level, id, node)));
        ui.set_motion_history(self.cursor.is_some());
        ui.set_motion_following(!self.inspecting && self.cursor.is_none());
        if std::mem::take(&mut self.reveal)
            && let Some(row) = ui
                .get_graph_nodes()
                .iter()
                .find(|r| r.key == i64::from(node))
        {
            ui.invoke_reveal_motion_node(row.x, row.y);
        }
        let goal = session
            .and_then(|s| s.runtime.app.world.get::<MotionPlayback>(s.entity(id)?))
            .filter(|control| control.mode != PlaybackMode::Automatic)
            .map_or(0, |control| i64::from(control.target));
        ui.set_motion_goal(goal);
        let mut report = MotionReadout {
            state: node.into(),
            ..Default::default()
        };
        let Some(session) = session else {
            ui.set_motion_readout(report);
            ui.set_motion_progress(0.);
            return;
        };
        let world = &session.runtime.app.world;
        let Some((entity, player, animator)) = session
            .entity(id)
            .and_then(|e| Some((e, world.get::<Player>(e)?, world.get::<Animator>(e)?)))
        else {
            report.cause = "missing".into();
            ui.set_motion_readout(report);
            ui.set_motion_progress(0.);
            return;
        };
        let sample = player.sample_graph(
            animator,
            world.get::<MotionGraph>(entity),
            session.runtime.app.time().delta,
        );
        ui.set_motion_progress(if sample.target.is_empty() {
            1.
        } else {
            sample.blend
        });
        report.source = sample.source.into();
        report.target = sample.target.into();
        report.frame = player.ticks.into();
        report.weight = (sample.blend * 100.).round() as i64;
        if let Some(row) = session.transition(id, self.cursor) {
            let v = row.event;
            report.tick = row.tick as i64;
            report.elapsed = v.elapsed.into();
            report.blend = v.blend.into();
            report.path = if v.guard.is_none() && v.cause == MotionCause::Automatic {
                format!("#{}", v.to)
            } else {
                format!("#{} → #{}", v.from, v.to)
            };
            report.input_pose = format!("{:?}", v.requested);
            report.guard = v.guard.map(|g| format!("{g:?}")).unwrap_or_default();
            report.cause = match v.cause {
                MotionCause::Automatic if v.guard.is_none() => "entry",
                MotionCause::Automatic => "auto",
                MotionCause::Start => "start",
                MotionCause::Travel => "travel",
                MotionCause::Teleport => "teleport",
            }
            .into();
        } else {
            report.cause = "waiting".into();
        }
        ui.set_motion_readout(report);
    }
}
impl Editor {
    pub(super) fn debug_motion(&mut self, ui: &Studio, action: &str) -> io::Result<&'static str> {
        let id = self
            .selected
            .ok_or_else(|| invalid("Select an animated object"))?;
        let node = self.panels.graph.node;
        if self.panels.mode != 6
            || !self
                .session
                .as_ref()
                .map_or_else(|| self.doc.current(), |s| &s.scene)
                .scene
                .components(id)
                .is_some_and(|m| m.contains_key("MotionGraph"))
        {
            return Err(invalid("Enable animation graph first"));
        }
        if action == "motion-find" {
            let map = self
                .session
                .as_ref()
                .map_or_else(|| self.doc.current(), |s| &s.scene);
            let motion = play::read::<MotionGraph>(map, id, "MotionGraph")
                .ok_or_else(|| invalid("Missing motion graph"))?;
            let query = ui.get_motion_query().trim().to_lowercase();
            let numeric = query
                .strip_prefix('#')
                .unwrap_or(&query)
                .parse::<u32>()
                .ok();
            let nodes = &motion.graph.nodes;
            let start = nodes.iter().position(|n| n.id == node).map_or(0, |i| i + 1);
            let found=nodes[start..].iter().chain(&nodes[..start]).find(|n|{
                if let Some(id)=numeric {return n.id==id;}
                matches!(&n.kind, xrack_game::graph::NodeKind::State{clip,pose,..}
                    if clip.to_lowercase().contains(&query) || format!("{pose:?}").to_lowercase().contains(&query))
            }).ok_or_else(||invalid("No matching state ID, clip or pose"))?;
            self.graph_action("graph-node", [found.id.into(), 0.], [0.; 2])?;
            return Ok("");
        }
        if matches!(action, "motion-travel" | "motion-release") {
            let session = self
                .session
                .as_mut()
                .ok_or_else(|| invalid("Start play first"))?;
            if action == "motion-travel" {
                session.travel_motion(id, node, true)?;
            } else {
                session.release_motion(id)?;
            }
            self.motion_monitor.follow();
            return Ok("");
        }
        if action == "motion-break" {
            let key = (self.levels.index, id, node);
            if !self.motion_monitor.stops.remove(&key) {
                self.motion_monitor.stops.insert(key);
                return Ok("Pause after the tick in which this state is entered");
            }
            return Ok("State breakpoint removed");
        }
        let s = self
            .session
            .as_ref()
            .ok_or_else(|| invalid("Start play first"))?;
        if action == "motion-follow" {
            self.motion_monitor.follow();
            return Ok("");
        }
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
            _ => return Err(invalid("Invalid animation debug command")),
        }
        .ok_or_else(|| invalid("No more state transitions"))?;
        self.motion_monitor.inspect();
        self.motion_monitor.cursor = Some(entry.tick);
        self.panels.graph.node = entry.event.to;
        self.panels.graph.wire = None;
        Ok("Actual transition located, Simulation time unchanged")
    }
}

impl Editor {
    pub(super) fn motion_library_action(
        &mut self,
        ui: &Studio,
        action: &str,
    ) -> io::Result<&'static str> {
        use crate::motion::library;
        use std::path::PathBuf;
        if self.session.is_some() || self.peer.is_some() || self.pending_import.is_some() {
            return Err(invalid(
                "Stop Play and finish pending edits before changing an animation library",
            ));
        }
        let actor = self.selected.ok_or_else(|| invalid("Select an actor"))?;
        let targets = self.targets(actor);
        let path = PathBuf::from(ui.get_motion_file());
        match action {
            "motion-library-export" => {
                let key = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .ok_or_else(|| invalid("Select a .xrmotion destination"))?;
                let asset = library::export(self.doc.current(), actor, key.to_owned())?;
                super::motion_regions::write(&path, &asset)?;
                Ok("")
            }
            "motion-library-import" => {
                let source = super::motion_regions::read(&path)?;
                self.doc.transaction("Link animation library", |map| {
                    library::apply(map, &targets, source, self.inspector.registry())?;
                    super::workbench::motion::validate(map, &self.assets)?;
                    self.inspector.validate(map)?;
                    Ok::<_, io::Error>(())
                })?;
                Ok("")
            }
            "motion-library-detach" => {
                self.doc.transaction("Detach animation library", |map| {
                    for key in targets {
                        library::detach(map, key)?;
                    }
                    Ok::<_, io::Error>(())
                })?;
                Ok("")
            }
            _ => Err(invalid("Unknown animation library command")),
        }
    }
}
