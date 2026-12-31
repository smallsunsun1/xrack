//! Rig tool state stays in the editor. Clips, constraints and event tracks
//! are serialized by the game library and run in exported players.
use super::*;
use art::{Constraint, Cue, CueKind, MotionState, Point, Skin, Solver};
use panel::{Diagram, MINT, PLUM};

#[derive(Default)]
pub(super) struct Work {
    pub start: Option<Point>,
    pub end: Option<Point>,
    pub replay: art::MotionReplay,
    pub active: String,
    pub elapsed: u64,
    pub state: usize,
    pub point: usize,
    pub moving: Option<usize>,
    spring: art::ChainSpring,
    previous: Option<u64>,
    solved: Option<art::Pose>,
    pub last_cue: String,
}
pub(super) fn json<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap_or_default()
}
pub(super) fn goal(s: &mut Skin, index: usize, p: Point) -> Result<()> {
    if let Some(existing) = s
        .motion
        .constraints
        .iter_mut()
        .find(|c| c.end as usize == index)
    {
        existing.target = p;
        return Ok(());
    }
    let joint = s.joints.get(index).ok_or("Select a joint first")?;
    let parent = joint.parent.ok_or("Choose a child joint to pose a limb")?;
    let origin = s.pose(&s.rest())?.world[parent as usize].offset;
    let [x, y] = difference(p, origin);
    let pole = translate(origin, [-y, x]);
    s.motion.constraints.push(Constraint {
        name: format!("Target {}", joint.name),
        end: index as u16,
        count: 2,
        iterations: 24,
        weight: 1.,
        solver: Solver::Limb,
        target: p,
        pole,
    });
    s.validate()
}
pub(super) fn toggle_spring(s: &mut Skin, j: usize) {
    if let Some(i) = s.motion.springs.iter().position(|k| k.joint as usize == j) {
        s.motion.springs.remove(i);
    } else {
        s.motion.springs.push(art::Spring {
            joint: j as u16,
            frequency: 2.5,
            damping: 0.48,
            limit: 0.8,
            gravity: [0., 12.],
        });
    }
}
pub(super) fn create_graph(s: &mut Skin) -> Result<()> {
    let active = s
        .motion
        .active
        .clone()
        .ok_or("Create a motion clip first")?;
    for name in s.motion.clips.keys() {
        s.motion
            .graph
            .states
            .entry(name.clone())
            .or_insert_with(|| MotionState::single(name));
    }
    if s.motion.graph.entry.is_empty() {
        s.motion.graph.entry = active;
    }
    s.validate()
}
fn as_json<T: serde::de::DeserializeOwned>(v: &str) -> Result<T> {
    serde_json::from_str(v).map_err(err)
}
pub(super) fn edit(
    s: &mut Skin,
    j: usize,
    state: usize,
    tick: u64,
    key: &str,
    value: &str,
) -> Result<()> {
    let m = &mut s.motion;
    let graph = &mut m.graph;
    let selected = graph.states.keys().nth(state).cloned().unwrap_or_default();
    match key {
        "chain-goals" => m.constraints = as_json(value)?,
        "chain-springs" => m.springs = as_json(value)?,
        "chain-solver" | "chain-count" | "chain-weight" | "chain-pole" | "chain-at" => {
            let constraint = m
                .constraints
                .iter_mut()
                .find(|t| t.end as usize == j)
                .ok_or("Place an IK goal first")?;
            match key {
                "chain-count" => constraint.count = value.parse().map_err(err)?,
                "chain-weight" => constraint.weight = fields::number(value, 0., 1.)?,
                "chain-pole" => constraint.pole = as_json(value)?,
                "chain-at" => constraint.target = as_json(value)?,
                _ => {
                    constraint.solver = match value.to_ascii_lowercase().as_str() {
                        "limb" => Solver::Limb,
                        "fabrik" => Solver::Fabrik,
                        "ccd" => Solver::Ccd,
                        _ => return Err("Choose Limb, Fabrik or Ccd".into()),
                    }
                }
            }
        }
        "states-start" => graph.entry = value.into(),
        "states-name" => {
            if graph.states.contains_key(value) {
                return Err("State already exists".into());
            }
            let item = graph.states.remove(&selected).ok_or("Missing state")?;
            graph.states.insert(value.into(), item);
            if graph.entry == selected {
                graph.entry = value.into();
            }
            for layer in &mut graph.overlays {
                for k in &mut layer.states {
                    if k == &selected {
                        *k = value.into();
                    }
                }
            }
            for t in &mut graph.transitions {
                if t.from == selected {
                    t.from = value.into();
                }
                if t.to == selected {
                    t.to = value.into();
                }
            }
        }
        "states-axis" | "states-sync" => {
            let state = graph.states.get_mut(&selected).ok_or("Choose a state")?;
            if key == "states-axis" {
                state.vertical = value.trim().into();
            } else {
                state.sync = (!value.is_empty()).then(|| value.into())
            }
        }
        "states-overlays" => graph.overlays = as_json(value)?,
        "states-layer" => {
            graph.overlays.retain(|o| o.root != j as u16);
            if !value.is_empty() {
                graph.overlays.push(art::MotionOverlay {
                    root: j as u16,
                    clip: value.into(),
                    parameter: "attack".into(),
                    mode: art::MixMode::Override,
                    synchronized: false,
                    states: vec![selected.clone()],
                });
            }
        }
        "states-transition-priority"
        | "states-transition-mode"
        | "states-transition-ms"
        | "states-transition-ease"
        | "states-condition" => {
            let t = graph
                .transitions
                .iter_mut()
                .find(|t| t.from == selected)
                .ok_or("Choose a transition destination first")?;
            match key {
                "states-transition-priority" => t.priority = value.parse().map_err(err)?,
                "states-transition-ms" => t.fade_ms = value.parse().map_err(err)?,
                "states-condition" => t.gate = as_json(value)?,
                "states-transition-mode" => {
                    t.interrupt = match value.to_lowercase().as_str() {
                        "open" => art::Interrupt::Open,
                        "higherpriority" => art::Interrupt::HigherPriority,
                        "locked" => art::Interrupt::Locked,
                        _ => return Err("Choose Open, HigherPriority or Locked".into()),
                    }
                }
                _ => {
                    t.curve = match value.to_lowercase().as_str() {
                        "linear" => art::Ease::Linear,
                        "smooth" => art::Ease::Smooth,
                        "hold" => art::Ease::Hold,
                        _ => return Err("Choose Linear, Smooth or Hold".into()),
                    }
                }
            }
        }
        "states-line" => {
            graph
                .states
                .get_mut(&selected)
                .ok_or("Choose a state")?
                .points = as_json(value)?
        }
        "states-key" => {
            graph
                .states
                .get_mut(&selected)
                .ok_or("Choose a state")?
                .parameter = value.into()
        }
        "states-route" => {
            // A simple destination edit creates a reusable triggered transition.
            if let Some(i) = graph.transitions.iter().position(|t| t.from == selected) {
                if value.is_empty() {
                    graph.transitions.remove(i);
                } else {
                    graph.transitions[i].to = value.to_string();
                }
                return s.validate();
            }
            if !value.is_empty() {
                graph.transitions.push(art::Transition {
                    from: selected,
                    to: value.into(),
                    gate: art::Gate::Above("trigger".into(), 0.5),
                    fade_ms: 120,
                    minimum_ms: 0,
                    priority: 0,
                    interrupt: art::Interrupt::Open,
                    curve: art::Ease::Linear,
                });
            }
        }
        "states-links" => graph.transitions = as_json(value)?,
        "states-data" => *graph = as_json(value)?,
        "cue-sound" | "cue-effect" | "cue-hit" | "cue-foot" | "cue-signal" | "cue-all" => {
            let name = m.active.clone().ok_or("Select a motion clip")?;
            let clip = m.clips.get_mut(&name).ok_or("Missing clip")?;
            if key == "cue-all" {
                clip.cues = as_json(value)?;
            } else {
                let at_ms = motion::cursor(clip, tick).min(clip.duration_ms - 1);
                let kind = match key {
                    "cue-sound" => CueKind::Sound,
                    "cue-effect" => CueKind::Effect,
                    "cue-hit" => CueKind::Hit,
                    "cue-foot" => CueKind::Foot,
                    _ => CueKind::Signal,
                };
                let joint = Some(j as u16);
                clip.cues
                    .retain(|e| e.at_ms != at_ms || e.joint != joint || e.kind != kind);
                if !value.trim().is_empty() {
                    clip.cues.push(Cue {
                        at_ms,
                        kind,
                        joint,
                        name: value.into(),
                    });
                    clip.cues.sort_by_key(|e| e.at_ms);
                }
            }
        }
        _ => return Err("Unknown control".into()),
    }
    s.validate()
}
pub(super) fn fields_for(
    rig: &Skin,
    j: usize,
    tick: u64,
    tool: usize,
    work: &Work,
) -> Vec<FormValue> {
    let m = &rig.motion;
    let mut rows = vec![];
    if tool == 20 {
        let g = &m.graph;
        let Some((name, state)) = g.states.iter().nth(work.state) else {
            return vec![];
        };
        rows.extend([
            field("states-name", "State", name),
            field("states-start", "Entry state", &g.entry),
            field("states-key", "Blend parameter", &state.parameter),
            field("states-axis", "Vertical axis", &state.vertical),
            field(
                "states-sync",
                "Timing source",
                state.sync.as_deref().unwrap_or(""),
            ),
            field(
                "states-clip",
                "Selected sample",
                state.points.get(work.point).map_or("", |p| p.clip.as_str()),
            ),
            field("states-line", "Blend points", json(&state.points)),
            field(
                "states-route",
                "Trigger destination",
                g.transitions
                    .iter()
                    .find(|t| &t.from == name)
                    .map(|t| t.to.as_str())
                    .unwrap_or(""),
            ),
            field(
                "states-parameters",
                "Preview values",
                json(work.replay.values()),
            ),
            field(
                "states-layer",
                "Masked action on this joint",
                g.overlays
                    .iter()
                    .find(|o| o.root == j as u16)
                    .map_or("", |o| o.clip.as_str()),
            ),
            field("states-overlays", "Masked layers", json(&g.overlays)),
            field("states-links", "Transitions", json(&g.transitions)),
            field("states-data", "Controller", json(g)),
        ]);
        if let Some(t) = g.transitions.iter().find(|t| &t.from == name) {
            rows.splice(
                8..8,
                [
                    field("states-transition-priority", "Priority", t.priority),
                    field("states-transition-ms", "Fade / ms", t.fade_ms),
                    field(
                        "states-transition-ease",
                        "Fade curve",
                        format!("{:?}", t.curve),
                    ),
                    field(
                        "states-transition-mode",
                        "Allow interruption",
                        format!("{:?}", t.interrupt),
                    ),
                    field("states-condition", "Conditions", json(&t.gate)),
                ],
            );
        }
    } else if tool == 21 {
        if let Some(c) = m.current() {
            let at = motion::cursor(c, tick).min(c.duration_ms - 1);
            for (kind, key) in [
                (CueKind::Sound, "cue-sound"),
                (CueKind::Effect, "cue-effect"),
                (CueKind::Hit, "cue-hit"),
                (CueKind::Foot, "cue-foot"),
                (CueKind::Signal, "cue-signal"),
            ] {
                let name = c
                    .cues
                    .iter()
                    .find(|x| x.at_ms == at && x.joint == Some(j as u16) && x.kind == kind)
                    .map(|v| v.name.as_str())
                    .unwrap_or("");
                rows.push(field(key, key, name));
            }
            rows.push(field("cue-all", "All events", json(&c.cues)));
        }
    } else {
        if let Some(c) = m.constraints.iter().find(|v| v.end as usize == j) {
            rows.extend([
                field("chain-solver", "Solver", format!("{:?}", c.solver)),
                field("chain-count", "Chain length", c.count),
                field("chain-weight", "Influence", c.weight),
                field("chain-at", "Target", json(&c.target)),
                field("chain-pole", "Pole", json(&c.pole)),
            ]);
        }
        rows.extend([
            field("chain-goals", "All constraints", json(&m.constraints)),
            field("chain-springs", "Secondary motion", json(&m.springs)),
            field("chain-transfer", "Motion source", ""),
        ]);
    }
    rows
}
impl Work {
    pub fn reset(&mut self) {
        self.replay.rewind();
        self.active.clear();
        self.elapsed = 0;
        self.last_cue.clear();
        self.spring.reset();
        self.solved = None;
        self.previous = None;
        self.start = None;
        self.end = None;
    }
    pub fn record(&mut self, tick: u64, values: BTreeMap<String, f32>) -> Result<()> {
        self.replay.record(tick, values)?;
        if self.previous.is_some_and(|n| n >= tick) {
            self.spring.reset();
            self.previous = None;
            self.solved = None;
        }
        Ok(())
    }
    pub fn controller(&mut self, rig: &Skin, tick: u64) -> Result<art::RigPlayback> {
        let sample = self.replay.sample(&rig.motion, tick, 60)?;
        self.active = sample.state;
        self.elapsed = sample.elapsed;
        self.last_cue = self
            .replay
            .last_cue()
            .map(|v| v.cue.name.clone())
            .unwrap_or_default();
        Ok(sample.play)
    }
    pub fn constrain(
        &mut self,
        style: &mut view::Appearance,
        rig: &Skin,
        tick: u64,
        controller: bool,
    ) -> Result<()> {
        if rig.motion.springs.is_empty() || !style.motion.enabled {
            self.previous = None;
            self.solved = None;
            self.spring.reset();
            return Ok(());
        }
        if self.previous.is_some_and(|last| last > tick) {
            self.spring.reset();
            self.previous = None;
            self.solved = None;
        }
        let start = self.previous.map_or(0, |n| n + 1);
        // Integrate every skipped fixed step. A long seek cannot be
        // approximated by stepping the final pose for a single display frame.
        for step in start..=tick {
            let ms = step * 1000 / 60;
            let playback = if controller {
                self.replay.sample(&rig.motion, step, 60)?.play
            } else {
                style.motion.clone()
            };
            let mut local = rig.rest();
            let anim = rig.animate(&playback, ms)?;
            for ((l, a), j) in local.iter_mut().zip(anim.deltas).zip(&rig.joints) {
                *l = a.transform().then(*l);
                if let Some(delta) = style.joints.get(&j.name) {
                    *l = delta.then(*l);
                }
            }
            self.solved =
                Some(
                    self.spring
                        .constrained_pose(rig, &local, &style.targets, &[], 1. / 60.)?,
                );
            self.previous = Some(step);
        }
        style.solved = self.solved.clone();
        Ok(())
    }
    pub fn plot(&self, graph: &art::MotionGraph, ui: &mut AtelierDesk) {
        let Some(state) = graph.states.values().nth(self.state) else {
            return;
        };
        let mut points = Vec::new();
        let mut wire = String::from("M10 108 L206 108 M108 10 L108 206");
        let position = |p: &art::BlendPoint| {
            [
                108. + p.at.clamp(-1., 1.) * 92.,
                108. - p.y.clamp(-1., 1.) * 92.,
            ]
        };
        if !state.vertical.is_empty()
            && let Ok(p) = state.grid()
            && let Ok(mesh) = xrack::game::animation::Triangulation::build(&p)
        {
            for &[a, b, c] in mesh.triangles() {
                for (i, j) in [(a, b), (b, c), (c, a)] {
                    line(
                        &mut wire,
                        position(&state.points[i]),
                        position(&state.points[j]),
                    );
                }
            }
        }
        for (i, p) in state.points.iter().enumerate() {
            let [x, y] = position(p);
            points.push(StrokeDot {
                x: x.into(),
                y: y.into(),
                radius: if self.point == i { 6. } else { 4. },
                tone: Color(if self.point == i { MINT } else { PLUM }),
            });
        }
        let v = |name: &str| {
            f64::from(
                self.replay
                    .values()
                    .get(name)
                    .copied()
                    .unwrap_or_default()
                    .clamp(-1., 1.),
            )
        };
        points.push(StrokeDot {
            x: 108. + v(&state.parameter) * 92.,
            y: 108. - v(&state.vertical) * 92.,
            radius: 3.,
            tone: Color(panel::WARM),
        });
        ui.set_blend_wires(wire);
        ui.set_blend_points(points);
        ui.set_blend_name(
            state
                .points
                .get(self.point)
                .map(|p| p.clip.clone())
                .unwrap_or_default(),
        );
    }
    pub fn diagram(&self, graph: &art::MotionGraph, out: &mut Diagram) {
        let mut ids = BTreeMap::new();
        for (i, (name, s)) in graph.states.iter().enumerate() {
            ids.insert(name, i);
            let label = s
                .points
                .iter()
                .map(|v| v.clip.as_str())
                .collect::<Vec<_>>()
                .join(" / ");
            out.block(
                i,
                name,
                &label,
                [252. + (i / 2) as f32 * 200., 26. + (i % 2) as f32 * 90.],
                i == self.state,
                if name == &self.active { MINT } else { PLUM },
            );
        }
        for t in &graph.transitions {
            if let (Some(&from), Some(&to)) = (ids.get(&t.from), ids.get(&t.to)) {
                out.link(from, to);
            }
        }
    }
}
