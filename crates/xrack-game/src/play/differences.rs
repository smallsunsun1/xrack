//! Optional sparse diagnostics for action tapes. State fingerprints remain the
//! authority. A bounded log can explain a mismatch without storing whole worlds.
use super::*;
use crate::components::ComponentPlan;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MAX_ACTORS: usize = 256;
const MAX_CHANGES: usize = 8192;
type Values = BTreeMap<(u32, Field), u64>;
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Field {
    Present,
    Landing,
    Goal,
    Crossing,
    Blocked,
    Health,
    Mana,
    Cooldown,
    Shield,
    Power,
    Casting,
    Hurt,
    Target,
    Returning,
    AttackSlot,
    AttackTarget,
    Hit,
    QuestStage,
    QuestProgress,
    Frame,
    Yaw,
    Scale,
    X,
    Y,
    Z,
    Animation,
    AnimationTick,
    Extra(String),
}
impl Field {
    fn label(&self) -> &str {
        use Field::*;
        match self {
            Extra(name) => name,
            Present => "Placement.present",
            Landing => "TraversalAgent.landing",
            Goal => "TraversalAgent.goal",
            Crossing => "TraversalAgent.crossing",
            Blocked => "TraversalAgent.blocked",
            Health => "Vitals.health",
            Mana => "Vitals.mana",
            Cooldown => "Vitals.cooldown",
            Shield => "Vitals.shield.amount",
            Power => "Vitals.power.amount",
            Casting => "Vitals.casting",
            Hurt => "Vitals.hurt",
            Target => "Engagement.target",
            Returning => "Engagement.returning",
            AttackSlot => "Swing.slot",
            AttackTarget => "Swing.target",
            Hit => "Swing.hit",
            QuestStage => "QuestLog.stage",
            QuestProgress => "QuestLog.progress",
            Frame => "Flipbook.frame",
            Yaw => "Appearance.yaw",
            Scale => "Appearance.scale",
            X => "LocalTransform.x",
            Y => "LocalTransform.y",
            Z => "LocalTransform.z",
            Animation => "Player.node",
            AnimationTick => "Player.ticks",
        }
    }
    fn display(&self, v: Option<u64>) -> String {
        match v {
            None => "absent".into(),
            Some(bits) if matches!(self, Self::X | Self::Y | Self::Z) => {
                f64::from_bits(bits).to_string()
            }
            Some(n) if matches!(self, Self::Yaw | Self::Scale | Self::Extra(_)) => {
                (n as i64).to_string()
            }
            Some(n) => n.to_string(),
        }
    }
}
fn sample(w: &World, plan: &ComponentPlan) -> Values {
    use Field::*;
    let mut values = Values::new();
    let mut actors = BTreeMap::new();
    for (e, p) in w.query::<Placement>() {
        if actors.len() < MAX_ACTORS
            || actors
                .last_key_value()
                .is_some_and(|(&last, _)| last > p.id)
        {
            actors.insert(p.id, e);
            if actors.len() > MAX_ACTORS {
                actors.pop_last();
            }
        }
    }
    for (id, e) in actors {
        let mut add = |field, v| {
            values.insert((id, field), v);
        };
        add(Present, 1);
        plan.replay_fields(w, e, &mut |name, v| add(Extra(name.into()), v as u64));
        if let Some(a) = w.get::<crate::navigation::traversal::TraversalAgent>(e) {
            add(Landing, a.landing.into());
            add(Goal, a.goal.into());
            add(Crossing, a.crossing.into());
            add(Blocked, a.blocked.into());
        }
        if let Some(v) = w.get::<Vitals>(e) {
            for (field, value) in [
                (Health, v.health),
                (Mana, v.mana),
                (Cooldown, v.cooldown),
                (Shield, v.shield.amount),
                (Power, v.power.amount),
                (Casting, v.casting),
                (Hurt, v.hurt),
            ] {
                add(field, value.into());
            }
        }
        if let Some(a) = w.get::<Engagement>(e) {
            add(Target, a.target.into());
            add(Returning, a.returning.into());
        }
        if let Some(s) = w.get::<Swing>(e) {
            add(AttackSlot, s.slot.into());
            add(AttackTarget, s.target.into());
            add(Hit, s.hit.into());
        }
        if let Some(s) = w.get::<crate::objectives::QuestLog>(e) {
            add(QuestStage, s.stage.into());
            add(QuestProgress, s.progress.into());
        }
        if let Some(s) = w.get::<Flipbook>(e) {
            add(Frame, s.frame().into());
        }
        if let Some(s) = w.get::<Appearance>(e) {
            add(Yaw, s.yaw as u64);
            add(Scale, s.scale as u64);
        }
        if let Some(t) = w.get::<LocalTransform>(e) {
            let p = t.0.origin();
            add(X, p.x.to_bits());
            add(Y, p.y.to_bits());
            add(Z, p.z.to_bits());
        }
        if let Some(p) = w.get::<Player>(e) {
            add(Animation, p.node.into());
            add(AnimationTick, p.ticks.into());
        }
    }
    values
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Trace {
    through: u32,
    changes: Vec<(u32, u32, Field, Option<u64>)>,
}
impl Trace {
    pub fn coverage(&self) -> u32 {
        self.through
    }
    pub fn empty(&self) -> bool {
        self.through == 0
    }
    pub fn valid(&self, ticks: u32) -> bool {
        let mut last = 0;
        self.through <= ticks
            && self.changes.len() <= MAX_CHANGES
            && self.changes.iter().all(|&(at, id, ref field, _)| {
                if matches!(field,Field::Extra(name) if !crate::components::valid_probe(name)) {
                    return false;
                }
                let ok = id != 0 && at > 0 && at >= last && at <= self.through;
                last = at;
                ok
            })
    }
    fn values(&self, step: u32) -> Values {
        let mut values = Values::new();
        for (at, id, field, value) in self.changes.iter().cloned() {
            if at > step {
                break;
            }
            if let Some(v) = value {
                values.insert((id, field), v);
            } else {
                values.remove(&(id, field));
            }
        }
        values
    }
    pub fn branch(&self, tick: u32) -> Recorder {
        let mut trace = self.clone();
        trace.through = trace.through.min(tick);
        trace.changes.retain(|(t, ..)| *t <= tick);
        let last = trace.values(tick);
        Recorder { trace, last }
    }
    pub fn explain(&self, world: &World, tick: u64, plan: &ComponentPlan) -> Option<String> {
        if tick > u64::from(self.through) {
            return None;
        }
        let old = self.values(tick as u32);
        let new = sample(world, plan);
        let key = old
            .keys()
            .chain(new.keys())
            .filter(|k| old.get(k) != new.get(k))
            .min_by(|a, b| (&a.1, a.0).cmp(&(&b.1, b.0)))?;
        let (actor, field) = (key.0, &key.1);
        let name = world
            .query::<Placement>()
            .find(|(_, p)| p.id == actor)
            .map_or("", |(_, p)| p.kind.as_str());
        let mut message = format!(
            "actor #{actor} {name}, {}, expected {}, actual {}",
            field.label(),
            field.display(old.get(key).copied()),
            field.display(new.get(key).copied())
        );
        for event in world
            .current_events::<crate::combat::CombatEvent>()
            .iter()
            .rev()
        {
            if let crate::combat::CombatEvent::Cast {
                source,
                target,
                kind,
                amount,
                ..
            } = event
                && world
                    .get::<Placement>(*target)
                    .is_some_and(|p| p.id == actor)
                && let Some(from) = world.get::<Placement>(*source)
            {
                message.push_str(&format!(", observed {kind:?} {amount} from #{}", from.id));
                break;
            }
        }
        Some(message)
    }
}
#[derive(Default)]
pub(super) struct Recorder {
    pub trace: Trace,
    last: Values,
}
impl Recorder {
    pub fn push(&mut self, world: &World, tick: u64, plan: &ComponentPlan) {
        if u64::from(self.trace.through) + 1 != tick {
            return;
        }
        let now = sample(world, plan);
        let start = self.trace.changes.len();
        let changed = now
            .iter()
            .filter(|(k, v)| self.last.get(k) != Some(v))
            .map(|(k, v)| (k, Some(*v)))
            .chain(
                self.last
                    .keys()
                    .filter(|k| !now.contains_key(k))
                    .map(|k| (k, None)),
            );
        for (&(id, ref field), value) in changed {
            if self.trace.changes.len() == MAX_CHANGES {
                self.trace.changes.truncate(start);
                return;
            }
            self.trace
                .changes
                .push((tick as u32, id, field.clone(), value));
        }
        self.trace.through = tick as u32;
        self.last = now;
    }
}
