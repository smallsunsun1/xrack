//! Observe one actual execution, never replay game code to discover the path.
//! A frame's records become visible only after the ECS batch commits.
use super::{ActorSource, Binding, Frame, NAME, Projection, Registry, Trace, Value, WorldMap};
use crate::logic::{
    SceneMarks,
    marks::{Rule, Watch},
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, VecDeque},
    io,
    rc::Rc,
};
use xrack_ecs::Entity;

const HISTORY: usize = 120;
#[derive(Default, Clone)]
pub struct Plan {
    pub focus: Option<u32>,
    pub stops: BTreeMap<u32, BTreeSet<String>>,
    watches: BTreeMap<u32, Vec<Watch>>,
    rules: BTreeMap<u32, BTreeMap<String, Rule>>,
}
impl Plan {
    pub fn new(marks: Option<&SceneMarks>, focus: Option<u32>) -> Self {
        let stops = marks
            .into_iter()
            .flatten()
            .filter(|(_, m)| !m.stops.is_empty())
            .map(|(&id, m)| (id, m.stops.clone()))
            .collect();
        let watches = marks
            .into_iter()
            .flatten()
            .filter(|(_, m)| !m.watches.is_empty())
            .map(|(&id, m)| (id, m.watches.clone()))
            .collect();
        Self {
            rules: marks
                .into_iter()
                .flatten()
                .filter(|(_, m)| !m.rules.is_empty())
                .map(|(&id, m)| (id, m.rules.clone()))
                .collect(),
            focus,
            stops,
            watches,
        }
    }
    pub fn temporary(&mut self, marks: &SceneMarks) {
        let extra = Self::new(Some(marks), None);
        self.rules.extend(extra.rules);
        self.stops.extend(extra.stops);
        self.watches.extend(extra.watches);
    }
}

pub struct Sample {
    pub tick: u64,
    pub watches: Vec<String>,
    pub args: String,
    pub trace: Trace,
    pub hit: Option<usize>,
    pub keys: Vec<usize>,
}
#[derive(Clone)]
pub struct Hit {
    pub actor: u32,
    pub key: usize,
    pub sample: Rc<Sample>,
}
pub struct Program {
    doc: Projection,
    pub(super) binding: Binding,
    log: Rc<RefCell<Trace>>,
}
impl Program {
    fn new(doc: Projection, registry: &Registry) -> io::Result<Self> {
        let log = Rc::new(RefCell::new(Trace::default()));
        let binding = Binding::new(&doc, registry, Some(log.clone()))?;
        Ok(Self { doc, binding, log })
    }
}
pub struct Track {
    pub program: Rc<Program>,
    stops: BTreeSet<usize>,
    filters: BTreeMap<usize, (Rule, u64, Option<f64>)>,
    history: VecDeque<Rc<Sample>>,
    watches: Vec<Watch>,
}

impl Track {
    pub fn begin(&self, frame: &mut Frame) {
        self.program.log.take();
        frame.record();
    }
    pub fn capture(&self, tick: u64, name: &str, args: &[Value]) -> Sample {
        let doc = &self.program.doc;
        let mut trace = self.program.log.take();
        let entry = (name != "tick").then_some(name);
        let entry_key = doc
            .nodes
            .iter()
            .position(|n| n.parent.is_none() && n.port.as_deref() == entry)
            .unwrap_or(0);
        let root = &doc.nodes[entry_key];
        let args = root
            .outputs
            .iter()
            .zip(args)
            .filter_map(|(n, v)| super::fields::display(v).map(|s| format!("{n} = {s}")))
            .collect::<Vec<_>>()
            .join("    ");
        let mut keys = vec![entry_key];
        trace.entry = entry.map(str::to_string);
        trace.steps.retain(|s| {
            if let Some(key) = doc
                .nodes
                .iter()
                .position(|n| n.parent.is_some() && s.matches(n))
                .or_else(|| {
                    s.callers.iter().find_map(|&loc| {
                        doc.nodes
                            .iter()
                            .position(|n| n.parent.is_some() && (n.span.line, n.span.column) == loc)
                    })
                })
            {
                keys.push(key);
                true
            } else {
                false
            }
        });
        // An empty entry is still a useful breakpoint, even with no MLIR statements.
        trace.steps.insert(
            0,
            super::Stop {
                line: root.span.line,
                column: root.span.column,
                frames: vec![name.to_owned()],
                callers: vec![],
                locals: vec![],
            },
        );
        trace.fields = self.program.binding.fields.borrow_mut().take_log();
        trace.output = self.program.binding.signals.get();

        Sample {
            tick,
            watches: Vec::new(),
            args,
            trace,
            hit: None,
            keys,
        }
    }
}

#[derive(Default)]
pub struct Monitor {
    pub plan: Plan,
    tracks: BTreeMap<u32, Track>,
    pub hit: Option<Hit>,
}
pub(crate) struct DebugCursor {
    hit: Option<Hit>,
    filters: Vec<(u32, usize, u64, Option<f64>)>,
}
impl Monitor {
    pub(crate) fn cursor(&self) -> DebugCursor {
        DebugCursor {
            hit: self.hit.clone(),
            filters: self
                .tracks
                .iter()
                .flat_map(|(&id, t)| {
                    t.filters
                        .iter()
                        .map(move |(&index, (_, count, prev))| (id, index, *count, *prev))
                })
                .collect(),
        }
    }
    pub(crate) fn rewind(&mut self, cursor: &DebugCursor) {
        self.hit = cursor.hit.clone();
        for &(id, index, count, previous) in &cursor.filters {
            if let Some((_, n, prev)) = self
                .tracks
                .get_mut(&id)
                .and_then(|t| t.filters.get_mut(&index))
            {
                *n = count;
                *prev = previous;
            }
        }
        if let Some(hit) = &self.hit
            && let Some(t) = self.tracks.get_mut(&hit.actor)
        {
            t.history.push_back(hit.sample.clone());
        }
    }
    pub fn configure(&mut self, plan: Plan, map: &WorldMap, reg: &Registry) -> io::Result<()> {
        let mut tracks = BTreeMap::new();
        let mut programs: BTreeMap<String, Rc<Program>> = BTreeMap::new();
        for id in plan.stops.keys().copied().chain(plan.focus) {
            if tracks.contains_key(&id) {
                continue;
            }
            let Some(asset) = crate::play::read::<ActorSource>(map, id, NAME) else {
                continue;
            };
            let old = self
                .tracks
                .get(&id)
                .filter(|old| old.program.doc.text == asset.source);
            let program = if let Some(old) = old {
                old.program.clone()
            } else if let Some(p) = programs.get(&asset.source) {
                p.clone()
            } else {
                Rc::new(Program::new(Projection::for_editor(&asset.source)?, reg)?)
            };
            let stops: BTreeSet<_> = program
                .doc
                .anchors
                .iter()
                .enumerate()
                .filter(|(_, key)| plan.stops.get(&id).is_some_and(|set| set.contains(*key)))
                .map(|(i, _)| i)
                .collect();
            if stops.is_empty() && plan.focus != Some(id) {
                continue;
            }
            programs.insert(asset.source, program.clone());
            let mut watches = Vec::new();
            if let Some(pins) = plan.watches.get(&id) {
                let catalog = super::fields::catalog(reg, map, id, None)?;
                for watch in pins.iter().take(3) {
                    if watch.owner == "signal" {
                        program.doc.validate_signal(&watch.path)?;
                        watches.push(watch.clone());
                    } else if catalog
                        .iter()
                        .any(|f| f.access.owner == watch.owner && f.access.path == watch.path)
                    {
                        watches.push(watch.clone());
                    }
                }
            }
            let mut filters = BTreeMap::new();
            for &key in &stops {
                if let Some(rule) = plan
                    .rules
                    .get(&id)
                    .and_then(|r| r.get(&program.doc.anchors[key]))
                {
                    if let Some(name) = rule.source.strip_prefix("signal.") {
                        program.doc.validate_signal(name)?;
                    }
                    let (total, previous) = old
                        .and_then(|t| t.filters.get(&key))
                        .filter(|(r, ..)| r == rule)
                        .map_or((0, None), |(_, n, last)| (*n, *last));
                    filters.insert(key, (rule.clone(), total, previous));
                }
            }
            let history = old.map(|old| old.history.clone()).unwrap_or_default();
            tracks.insert(
                id,
                Track {
                    program,
                    watches,
                    stops,
                    filters,
                    history,
                },
            );
        }
        self.plan = plan;
        self.tracks = tracks;
        self.hit = None;
        Ok(())
    }
    pub fn matched(&self, id: u32, key: usize) -> u64 {
        self.tracks
            .get(&id)
            .and_then(|t| t.filters.get(&key))
            .map_or(0, |(_, n, _)| *n)
    }
    pub fn track(&self, id: u32) -> Option<&Track> {
        self.tracks.get(&id)
    }
    pub fn history(&self, id: u32) -> Option<&VecDeque<Rc<Sample>>> {
        self.tracks.get(&id).map(|t| &t.history)
    }
    pub fn publish(
        &mut self,
        samples: Vec<(u32, Entity, Sample)>,
        world: &super::World,
        reg: &Registry,
    ) {
        self.hit = None;
        for (id, entity, mut sample) in samples {
            let Some(track) = self.tracks.get_mut(&id) else {
                continue;
            };
            let mut values = BTreeMap::new();
            for watch in &track.watches {
                let value = if watch.owner == "signal" {
                    if sample.trace.omitted > 0 {
                        "…".into()
                    } else {
                        sample
                            .trace
                            .emissions
                            .iter()
                            .filter(|(name, _)| name == &watch.path)
                            .count()
                            .to_string()
                    }
                } else {
                    reg.read(world, entity, &watch.owner, &watch.path)
                        .unwrap_or_else(|| "—".into())
                };
                values.insert(format!("{}.{}", watch.owner, watch.path), value.clone());
                sample
                    .watches
                    .push(format!("{}.{}  {}", watch.owner, watch.path, value));
            }
            // Count every matching occurrence, even when an earlier node already
            // requested a pause. Only committed ECS batches reach this point.
            for (step, &key) in sample.keys.iter().enumerate() {
                // A nested function can be shown on its caller's card, but
                // that card's condition must only run on its own statement.
                if !track.stops.contains(&key)
                    || (step != 0
                        && !sample.trace.steps[step].matches(&track.program.doc.nodes[key]))
                {
                    continue;
                }
                if let Some((rule, count, previous)) = track.filters.get_mut(&key) {
                    let value = if let Some(signal) = rule.source.strip_prefix("signal.") {
                        let hits = sample
                            .trace
                            .emissions
                            .iter()
                            .filter(|(name, _)| name == signal)
                            .count();
                        (sample.trace.omitted == 0).then_some(hits as f64)
                    } else if rule.source == "tick" {
                        Some(sample.tick as f64)
                    } else {
                        values
                            .get(&rule.source)
                            .or_else(|| {
                                sample.trace.steps[step]
                                    .locals
                                    .iter()
                                    .rev()
                                    .find(|(k, _)| k == &rule.source)
                                    .map(|(_, v)| v)
                            })
                            .and_then(|v| match v.as_str() {
                                "true" => Some(1.),
                                "false" => Some(0.),
                                _ => v.parse::<f64>().ok(),
                            })
                    };
                    let Some(value) = value.filter(|v| v.is_finite()) else {
                        continue;
                    };
                    let last = previous.replace(value);
                    if !rule.test(value, last) {
                        continue;
                    }
                    *count = count.saturating_add(1);
                    if !count.is_multiple_of(u64::from(rule.every)) {
                        continue;
                    }
                }
                sample.hit.get_or_insert(step);
            }
            let sample = Rc::new(sample);
            if let Some(step) = sample.hit
                && self.hit.is_none()
            {
                self.hit = Some(Hit {
                    actor: id,
                    key: sample.keys[step],
                    sample: sample.clone(),
                });
            }
            track.history.push_back(sample);
            if track.history.len() > HISTORY {
                track.history.pop_front();
            }
        }
    }
    pub fn forget(&mut self, id: u32) {
        self.tracks.remove(&id);
        if self.plan.focus == Some(id) {
            self.plan.focus = None
        }
    }
}
