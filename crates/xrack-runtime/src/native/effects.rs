//! A single clock for all effects on a component. Tick deltas update existing
//! rows in place and events are delivered only after all removals commit.
use crate::world::*;
use std::collections::HashMap;

pub fn combine(previous: EffectModifier, modifier: EffectModifier, stacks: i64) -> EffectModifier {
    EffectModifier {
        stat: modifier.stat,
        add: previous.add + modifier.add * stacks as f64,
        multiplier: previous.multiplier * modifier.multiplier.powf(stacks as f64),
    }
}

#[derive(Default)]
pub struct Effects {
    active: Vec<ActiveGameEffect>,
}

fn event(entry: &ActiveGameEffect, kind: EffectEventKind) -> EffectEvent {
    EffectEvent {
        id: entry.id.clone(),
        kind,
        stacks: entry.stacks,
        amount: if kind == EffectEventKind::Pulse {
            entry.spec.pulse
        } else {
            0
        },
    }
}
fn delta(row: usize, e: &ActiveGameEffect) -> EffectRow {
    EffectRow {
        row: row as i64,
        remaining: e.remaining,
        until_pulse: e.until_pulse,
        stacks: e.stacks,
    }
}
impl Effects {
    pub fn active(&self) -> &[ActiveGameEffect] {
        &self.active
    }
    fn stats(&self) -> Vec<EffectModifier> {
        let mut sums = Vec::new();
        let mut by_id = HashMap::new();
        for effect in &self.active {
            for m in &effect.spec.modifiers {
                let i = *by_id.entry(&m.stat).or_insert_with(|| {
                    sums.push(EffectModifier {
                        multiplier: 1.,
                        ..Default::default()
                    });
                    sums.len() - 1
                });
                sums[i] = combine(std::mem::take(&mut sums[i]), m.clone(), effect.stacks);
            }
        }
        sums
    }
    fn apply(&mut self, input: EffectCommand, out: &mut EffectUpdate) -> EffectApply {
        use EffectApply::*;
        if input.id.is_empty() {
            return Invalid;
        }
        if let Some((i, entry)) = self
            .active
            .iter_mut()
            .enumerate()
            .find(|(_, e)| e.id == input.id)
        {
            let stacked = entry.spec.stacking == EffectStacking::StackAndRefresh
                && entry.stacks < entry.spec.max_stacks;
            if !stacked
                && (entry.spec.stacking == EffectStacking::Ignore
                    || entry.remaining == entry.spec.duration)
            {
                return Ignored;
            }
            if stacked {
                entry.stacks = super::gameplay::stack(entry.stacks, 1, entry.spec.max_stacks);
                out.rebuild = true;
            }
            entry.remaining = entry.spec.duration;
            out.updates.push(delta(i, entry));
            out.events.push(event(
                entry,
                if stacked {
                    EffectEventKind::Stacked
                } else {
                    EffectEventKind::Refreshed
                },
            ));
            return if stacked { Stacked } else { Refreshed };
        }
        if input.matches == 0 {
            return Unknown;
        }
        let spec = input.spec;
        if input.matches != 1
            || spec.id != input.id
            || spec.duration <= 0
            || !(0..=spec.duration).contains(&spec.interval)
            || spec.stacking == EffectStacking::StackAndRefresh && spec.max_stacks <= 0
            || spec.modifiers.iter().any(|m| {
                m.stat.is_empty()
                    || !m.add.is_finite()
                    || !m.multiplier.is_finite()
                    || m.multiplier < 0.
            })
        {
            return Invalid;
        }
        let entry = ActiveGameEffect {
            id: input.id,
            remaining: spec.duration,
            until_pulse: spec.interval,
            stacks: 1,
            spec,
        };
        out.events.push(event(&entry, EffectEventKind::Applied));
        out.added = entry.clone();
        self.active.push(entry);
        out.rebuild = true;
        Applied
    }
    fn tick(&mut self, out: &mut EffectUpdate) {
        for (i, entry) in self.active.iter_mut().enumerate() {
            entry.remaining = super::gameplay::remaining(entry.remaining, 1);
            if entry.until_pulse == 1 {
                entry.until_pulse = entry.spec.interval;
                out.events.push(event(entry, EffectEventKind::Pulse));
            } else {
                entry.until_pulse = (entry.until_pulse - 1).max(0);
            }
            if entry.remaining == 0 {
                out.events.push(event(entry, EffectEventKind::Expired));
                out.removed.push(i as i64);
            } else {
                out.updates.push(delta(i, entry));
            }
        }
        if !out.removed.is_empty() {
            self.active.retain(|e| e.remaining > 0);
            out.removed.reverse();
            out.rebuild = true;
        }
    }
}
pub fn update(engine: &mut Effects, input: EffectCommand) -> EffectUpdate {
    let mut out = EffectUpdate::default();
    match input.op {
        EffectOp::Apply => out.outcome = engine.apply(input, &mut out),
        EffectOp::Remove => {
            if let Some(i) = engine.active.iter().position(|e| e.id == input.id) {
                out.events
                    .push(event(&engine.active.remove(i), EffectEventKind::Removed));
                out.removed.push(i as i64);
                out.rebuild = true;
            }
        }
        EffectOp::Clear => {
            engine.active.clear();
            out.rebuild = true;
        }
        EffectOp::Tick => engine.tick(&mut out),
    }
    if out.rebuild {
        out.stats = engine.stats();
    }
    out
}
