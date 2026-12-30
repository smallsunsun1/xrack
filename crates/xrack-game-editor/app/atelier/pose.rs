//! Rig tool state stays in the editor. Clips, constraints and event tracks
//! are serialized by the game library and run in exported players.
use super::*;
use art::{Constraint, Cue, CueKind, MotionState, Point, Skin, Solver};
use panel::{Diagram, MINT, PLUM};

#[derive(Default)]
pub(super) struct Work {
    pub start: Option<Point>,
    pub end: Option<Point>,
    pub parameters: BTreeMap<String, f32>,
    pub active: String,
    pub state: usize,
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
            for t in &mut graph.transitions {
                if t.from == selected {
                    t.from = value.into();
                }
                if t.to == selected {
                    t.to = value.into();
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
            graph.transitions.retain(|t| t.from != selected);
            if !value.is_empty() {
                graph.transitions.push(art::Transition {
                    from: selected,
                    to: value.into(),
                    gate: art::Gate::Above("trigger".into(), 0.5),
                    fade_ms: 120,
                    minimum_ms: 0,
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
                json(&work.parameters),
            ),
            field("states-links", "Transitions", json(&g.transitions)),
            field("states-data", "Controller", json(g)),
        ]);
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
        self.spring.reset();
        self.solved = None;
        self.previous = None;
        self.start = None;
        self.end = None;
    }
    pub fn controller(&mut self, rig: &Skin, ms: u64) -> Result<art::RigPlayback> {
        let mut player = art::Animator::default();
        player.parameters = self.parameters.clone();
        let sample = player.advance(&rig.motion, u32::try_from(ms).map_err(err)?)?;
        self.active = sample.state;
        self.last_cue = sample
            .events
            .last()
            .map(|c| c.cue.name.clone())
            .unwrap_or_default();
        Ok(sample.play)
    }
    pub fn constrain(&mut self, style: &mut view::Appearance, rig: &Skin, ms: u64) -> Result<()> {
        if rig.motion.springs.is_empty() || !style.motion.enabled {
            return Ok(());
        }
        if self.previous != Some(ms) {
            let mut local = rig.rest();
            let anim = rig.animate(&style.motion, ms)?;
            for ((l, a), j) in local.iter_mut().zip(anim.deltas).zip(&rig.joints) {
                *l = a.transform().then(*l);
                if let Some(delta) = style.joints.get(&j.name) {
                    *l = delta.then(*l);
                }
            }
            let mut dt = ms.saturating_sub(self.previous.unwrap_or(ms));
            if dt == 0 || dt > 250 {
                self.spring.reset();
                dt = 16;
            }
            self.solved = Some(self.spring.constrained_pose(
                rig,
                &local,
                &style.targets,
                &[],
                dt as f32 * 0.001,
            )?);
            self.previous = Some(ms);
        }
        style.solved = self.solved.clone();
        Ok(())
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
                [18. + (i / 2) as f32 * 200., 26. + (i % 2) as f32 * 90.],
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
