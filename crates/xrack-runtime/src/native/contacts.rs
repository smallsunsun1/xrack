//! Contact batches are built in observation order. Never use hash iteration
//! to decide the order in which application callbacks are delivered.
use crate::{PhysicsContact3D, PhysicsWorld3D, world::*};
use std::collections::{HashMap, HashSet};
use std::hash::Hash;

fn difference<K: Eq + Hash>(previous: &[K], current: &[K]) -> (Vec<usize>, Vec<usize>) {
    let old: HashSet<_> = previous.iter().collect();
    let new: HashSet<_> = current.iter().collect();
    let missing = |rows: &[K], set: &HashSet<&K>| {
        rows.iter()
            .enumerate()
            .filter_map(|(i, v)| (!set.contains(v)).then_some(i))
            .collect()
    };
    (missing(previous, &new), missing(current, &old))
}

#[derive(Default)]
pub struct StageTracker {
    last: Vec<StageObjectEvent>,
}
pub fn reset_stage(tracker: &mut StageTracker) -> bool {
    tracker.last.clear();
    true
}
fn key(event: &StageObjectEvent) -> (&str, &str, u8, &str) {
    let m = &event.marker;
    let (kind, tag) = match m.kind {
        TileMarkerKind::Trigger => (0, m.tag.as_str()),
        TileMarkerKind::Switch => (1, ""),
        _ => (2, ""),
    };
    (&event.actor, &m.id, kind, tag)
}
pub fn stage(tracker: &mut StageTracker, input: StageScan) -> StageBatch {
    use StageObjectEventKind::*;
    use TileMarkerKind as M;
    let mut by_cell = HashMap::new();
    for a in input.actors {
        by_cell.entry(a.cell).or_insert_with(Vec::new).push(a.id);
    }
    let mut batch = StageBatch::default();
    let mut current = Vec::new();
    for m in input.markers {
        let kind = match m.kind {
            M::Trigger => Entered,
            M::Switch => SwitchReached,
            M::Checkpoint => CheckpointReached,
            M::Pickup => PickedUp,
            _ => continue,
        };
        let Some(actors) = by_cell.get(&m.cell) else {
            continue;
        };
        for actor in actors {
            let event = StageObjectEvent {
                actor: actor.clone(),
                marker: m.clone(),
                kind,
            };
            if kind == PickedUp {
                batch.pickups.push(event)
            } else {
                if kind == Entered {
                    batch.inside += 1;
                }
                current.push(event)
            }
        }
    }
    let (gone, new) = difference(
        &tracker.last.iter().map(key).collect::<Vec<_>>(),
        &current.iter().map(key).collect::<Vec<_>>(),
    );
    for i in gone {
        if tracker.last[i].kind == Entered {
            batch.triggers.push(StageObjectEvent {
                kind: Exited,
                ..tracker.last[i].clone()
            });
        }
    }
    for i in new {
        let e = &current[i];
        if e.kind == Entered {
            batch.triggers.push(e.clone())
        } else {
            batch.activations.push(e.clone())
        }
    }
    tracker.last = current;
    batch
}

#[derive(Default)]
pub struct ZoneTracker {
    last: Vec<Visit>,
    sensor: i64,
    step: i64,
}
struct Visit {
    occupant: TriggerZoneOccupant,
    entered: i64,
    due: i64,
    repeat: i64,
    pulse: bool,
}
fn identity(v: &Visit) -> (&str, i64) {
    (&v.occupant.target.id, v.occupant.target.body)
}
pub fn reset_zone(t: &mut ZoneTracker) -> bool {
    *t = Default::default();
    true
}
pub fn zone(t: &mut ZoneTracker, world: PhysicsWorld3D, input: ZoneScan) -> ZoneBatch {
    t.sample(input, |a, b| world.trigger_overlaps(a, b))
}
impl ZoneTracker {
    pub fn sample(&mut self, scan: ZoneScan, overlap: impl Fn(i64, i64) -> bool) -> ZoneBatch {
        use TriggerZoneEventKind::*;
        let ZoneScan {
            sensor,
            step,
            delay,
            repeat,
            same,
            enabled,
            targets,
        } = scan;
        let same = same && self.sensor == sensor;
        if sensor <= 0
            || step <= 0
            || same && self.step == step
            || enabled && (delay < 0 || repeat < 0)
        {
            return Default::default();
        }
        let mut ids = HashSet::new();
        let mut bodies = HashSet::new();
        if enabled
            && targets.iter().any(|t| {
                t.id.is_empty() || t.body <= 0 || !ids.insert(&t.id) || !bodies.insert(t.body)
            })
        {
            return Default::default();
        }
        let continuous = same && self.step.checked_add(1) == Some(step);
        let prior: HashMap<_, _> = self.last.iter().map(|v| (identity(v), v)).collect();
        let mut current = Vec::new();
        if enabled {
            for target in targets {
                if !overlap(sensor, target.body) {
                    continue;
                }
                let prev = prior
                    .get(&(target.id.as_str(), target.body))
                    .filter(|_| continuous);
                let (entered, due, repeat) = prev.map_or((step, delay, repeat), |v| {
                    (
                        v.entered,
                        if v.due > 0 { v.due - 1 } else { v.due },
                        v.repeat,
                    )
                });
                current.push(Visit {
                    occupant: TriggerZoneOccupant {
                        target,
                        dwell_ticks: step - entered,
                    },
                    entered,
                    due: if due == 0 {
                        if repeat > 0 { repeat } else { -1 }
                    } else {
                        due
                    },
                    repeat,
                    pulse: due == 0,
                });
            }
        }
        let (gone, arrived) = if continuous {
            difference(
                &self.last.iter().map(identity).collect::<Vec<_>>(),
                &current.iter().map(identity).collect::<Vec<_>>(),
            )
        } else {
            ((0..self.last.len()).collect(), (0..current.len()).collect())
        };
        let mut events = Vec::new();
        let exit_step = if same && step > self.step {
            step
        } else {
            self.step
        };
        for i in gone {
            events.push(TriggerZoneEvent {
                sensor: self.sensor,
                step: exit_step,
                kind: Exited,
                occupant: self.last[i].occupant.clone(),
            });
        }
        for i in arrived {
            events.push(TriggerZoneEvent {
                sensor,
                step,
                kind: Entered,
                occupant: current[i].occupant.clone(),
            });
        }
        for v in &current {
            if v.pulse {
                events.push(TriggerZoneEvent {
                    sensor,
                    step,
                    kind: Pulse,
                    occupant: v.occupant.clone(),
                });
            }
        }
        let occupants = current.iter().map(|v| v.occupant.clone()).collect();
        self.last = current;
        self.sensor = sensor;
        self.step = step;
        ZoneBatch {
            valid: true,
            events,
            occupants,
        }
    }
}

#[derive(Default)]
pub struct ImpactTracker {
    latches: HashMap<i64, i64>,
    receiver: i64,
}
pub fn reset_impacts(t: &mut ImpactTracker) -> bool {
    *t = Default::default();
    true
}
pub fn valid(contact: PhysicsContact3D, receiver: i64) -> bool {
    let p = contact.position;
    let n = contact.normal;
    contact.body > 0
        && contact.body != receiver
        && contact.normal_impulse > 0.
        && [contact.normal_impulse, p.x, p.y, p.z, n.x, n.y, n.z]
            .iter()
            .all(|x| x.is_finite())
}
pub fn impacts(t: &mut ImpactTracker, input: ImpactInput) -> ImpactBatch {
    if t.receiver != input.receiver {
        reset_impacts(t);
        t.receiver = input.receiver;
    }
    let mut peaks = Vec::<PhysicsContact3D>::new();
    let mut rows = HashMap::<i64, usize>::new();
    for event in input.accepted {
        let contact = event.contact;
        if !valid(contact, input.receiver) {
            continue;
        }
        let i = *rows.entry(contact.body).or_insert_with(|| {
            peaks.push(contact);
            peaks.len() - 1
        });
        if contact.normal_impulse > peaks[i].normal_impulse {
            peaks[i] = contact;
        }
    }
    t.latches.retain(|id, age| {
        *age = if rows
            .get(id)
            .is_some_and(|&i| peaks[i].normal_impulse > input.release)
        {
            0
        } else {
            age.saturating_add(1)
        };
        *age < input.quiet
    });
    let mut events = Vec::new();
    for c in peaks {
        if c.normal_impulse >= input.threshold && !t.latches.contains_key(&c.body) {
            t.latches.insert(c.body, 0);
            events.push(ImpactEvent {
                receiver: input.receiver,
                step: input.step,
                contact: c,
            });
        }
    }
    ImpactBatch {
        latched: t.latches.len() as i64,
        events,
    }
}
