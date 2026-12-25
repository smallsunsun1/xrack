//! Deterministic game primitives shared by Rust and XR.
pub fn seed(seed: i64, stream: i64) -> i64 {
    (seed as u32)
        .wrapping_add((stream as u32).wrapping_mul(747_796_405))
        .into()
}
pub fn random_next(state: i64) -> i64 {
    (state as u32)
        .wrapping_mul(1_664_525)
        .wrapping_add(1_013_904_223)
        .into()
}
pub fn random_index(state: i64, count: i64) -> i64 {
    if !(1..=1 << 31).contains(&count) {
        return -1;
    }
    ((state as u32 as u64 * count as u64) >> 32) as i64
}
pub fn clock_scale(scale: f64) -> f64 {
    crate::TimerConfig::quantized_scale(scale)
}

use crate::world::*;
use std::collections::HashSet;

/// A stream can be stored directly alongside a replay checkpoint.
#[derive(Clone, Copy, Debug, Default)]
pub struct GameRandom(u32);
impl GameRandom {
    pub fn new(initial: i64, stream: i64) -> Self {
        Self(seed(initial, stream) as u32)
    }
    pub fn snapshot(self) -> i64 {
        self.0.into()
    }
    pub fn restore(&mut self, state: i64) -> bool {
        let Ok(state) = u32::try_from(state) else {
            return false;
        };
        self.0 = state;
        true
    }
    pub fn next_word(&mut self) -> i64 {
        self.0 = random_next(self.snapshot()) as u32;
        self.snapshot()
    }
    pub fn unit(&mut self) -> f64 {
        self.next_word() as f64 / 4294967296.0
    }
    pub fn index(&mut self, count: i64) -> Option<i64> {
        if !(1..=1 << 31).contains(&count) {
            return None;
        }
        Some(random_index(self.next_word(), count))
    }
}

pub fn lease(sequence: i64, tick: i64, reason: String, scale: f64, ticks: i64) -> GameTimeLease {
    if reason.is_empty()
        || !(0.0..=64.).contains(&scale)
        || ticks < 0
        || tick < 0
        || tick.checked_add(ticks).is_none()
        || sequence == i64::MAX
    {
        return GameTimeLease::default();
    }
    GameTimeLease {
        ticket: (sequence + 1).to_string(),
        reason,
        max_scale: clock_scale(scale),
        expires_at: if ticks == 0 { 0 } else { tick + ticks },
    }
}
pub fn expire(active: TimeLeases, tick: i64) -> TimeExpiry {
    let mut result = TimeExpiry::default();
    for (i, lease) in active.leases.into_iter().enumerate() {
        if lease.expires_at > 0 && lease.expires_at <= tick {
            result.removed.push(i as i64);
            result.expired.push(lease);
        }
    }
    result.removed.reverse();
    result
}

pub fn spawn_health(health: i64, shield: i64) -> GameHealthState {
    let (health, shield) = (health.max(1), shield.max(0));
    GameHealthState {
        health,
        max_health: health,
        shield,
        max_shield: shield,
        protection: 0.,
    }
}
/// Resolution shared by the DSL health service and ECS combat.
/// Returns health and shield loss, capped at the current balances.
pub fn split_damage(health: i64, shield: i64, amount: i64) -> (i64, i64) {
    let amount = amount.max(0);
    let absorbed = amount.min(shield.max(0));
    ((amount - absorbed).min(health.max(0)), absorbed)
}
pub fn game_ticks(ms: i64, hz: i64) -> i64 {
    match (u32::try_from(ms), u32::try_from(hz)) {
        (Ok(ms), Ok(rate)) if rate > 0 => i64::from(super::game_catalog::Millis(ms).ticks(rate)),
        _ => 0,
    }
}

pub fn damage(
    mut before: GameHealthState,
    amount: i64,
    mode: DamageMode,
    source: String,
    protection: f64,
) -> DamageReport {
    use DamageOutcome::*;
    let mut shield_lost = 0;
    let mut health_lost = 0;
    let outcome = if amount <= 0 {
        Invalid
    } else if before.health <= 0 {
        AlreadyDefeated
    } else if before.protection > 0. {
        Invulnerable
    } else {
        let available = if mode == DamageMode::ShieldFirst {
            before.shield
        } else {
            0
        };
        (health_lost, shield_lost) = split_damage(before.health, available, amount);
        before.health -= health_lost;
        before.shield -= shield_lost;
        before.protection = if before.health != 0 && protection.is_finite() {
            protection.max(0.)
        } else {
            0.
        };
        if before.health == 0 { Defeated } else { Hit }
    };
    DamageReport {
        outcome,
        source,
        health_lost,
        shield_lost,
        remaining: before,
    }
}
pub fn restore_health(mut state: GameHealthState, health: i64, shield: i64) -> GameHealthState {
    if state.health > 0 && health >= 0 && shield >= 0 {
        state.health = state.health.saturating_add(health).min(state.max_health);
        state.shield = state.shield.saturating_add(shield).min(state.max_shield);
    }
    state
}
pub fn advance_health(mut state: GameHealthState, seconds: f64) -> GameHealthState {
    state.protection = (state.protection - seconds).max(0.);
    state
}

fn order(action: &GameScheduledAction) -> (i64, i64) {
    (action.due, action.ticket)
}
fn insert(state: &mut GameScheduleState, action: GameScheduledAction) {
    let at = state.actions.partition_point(|a| order(a) < order(&action));
    state.actions.insert(at, action);
}
pub fn check_schedule(state: GameScheduleState, capacity: i64) -> bool {
    let mut tickets = HashSet::new();
    state.tick >= 0
        && state.sequence >= 0
        && state.actions.len() <= capacity.clamp(0, 4096) as usize
        && state
            .actions
            .windows(2)
            .all(|pair| order(&pair[0]) < order(&pair[1]))
        && state.actions.iter().all(|a| {
            (1..=state.sequence).contains(&a.ticket)
                && a.due > state.tick
                && a.interval >= 0
                && !a.command.name.is_empty()
                && tickets.insert(a.ticket)
        })
}
pub fn copy_schedule(state: GameScheduleState) -> GameScheduleState {
    state
}
pub fn schedule(
    mut state: GameScheduleState,
    capacity: i64,
    command: GameCommand,
    delay: i64,
    interval: i64,
) -> ScheduleUpdate {
    let Some(due) = state.tick.checked_add(delay) else {
        return ScheduleUpdate {
            state,
            ..Default::default()
        };
    };
    if delay <= 0
        || interval < 0
        || command.name.is_empty()
        || state.sequence == i64::MAX
        || state.actions.len() >= capacity.clamp(0, 4096) as usize
    {
        return ScheduleUpdate {
            state,
            ..Default::default()
        };
    }
    state.sequence += 1;
    let ticket = state.sequence;
    insert(
        &mut state,
        GameScheduledAction {
            ticket,
            due,
            interval,
            command,
        },
    );
    ScheduleUpdate {
        ok: true,
        state,
        ticket,
        ..Default::default()
    }
}
pub fn cancel(mut state: GameScheduleState, ticket: i64) -> ScheduleUpdate {
    let count = state.actions.len();
    state.actions.retain(|a| a.ticket != ticket);
    ScheduleUpdate {
        ok: count != state.actions.len(),
        state,
        ..Default::default()
    }
}
pub fn advance_schedule(mut state: GameScheduleState, tick: i64) -> ScheduleUpdate {
    if state.tick.checked_add(1) != Some(tick) {
        return ScheduleUpdate {
            state,
            ..Default::default()
        };
    }
    state.tick = tick;
    let count = state.actions.partition_point(|a| a.due == tick);
    let fired = state.actions.drain(..count).collect::<Vec<_>>();
    for a in &fired {
        if a.interval > 0
            && let Some(due) = tick.checked_add(a.interval)
        {
            insert(&mut state, GameScheduledAction { due, ..a.clone() });
        }
    }
    ScheduleUpdate {
        ok: true,
        state,
        fired,
        ..Default::default()
    }
}

use std::collections::HashMap;

fn exchange_checked(request: InventoryExchange) -> Result<InventoryContents, InventoryResult> {
    use InventoryResult::*;
    let mut catalog = HashMap::new();
    for rule in &request.catalog {
        if rule.id.is_empty()
            || rule.stack_limit <= 0
            || catalog.insert(rule.id.as_str(), rule.stack_limit).is_some()
        {
            return Err(Invalid);
        }
    }
    // The order of surviving stacks is observable. Remove an exhausted
    // stack before adding rewards, even when the reward uses the same ID.
    let mut stacks = request.before;
    let valid = |entry: &InventoryStack| entry.count > 0 && catalog.contains_key(entry.id.as_str());
    for cost in request.costs {
        if !valid(&cost) {
            return Err(Invalid);
        }
        let i = stacks
            .iter()
            .position(|s| s.id == cost.id)
            .ok_or(MissingItems)?;
        if stacks[i].count < cost.count {
            return Err(MissingItems);
        }
        stacks[i].count -= cost.count;
        if stacks[i].count == 0 {
            stacks.remove(i);
        }
    }
    let mut needed = HashSet::new();
    for tool in &request.tools {
        if !valid(tool) || !needed.insert(&tool.id) {
            return Err(Invalid);
        }
        if !stacks
            .iter()
            .any(|s| s.id == tool.id && s.count >= tool.count)
        {
            return Err(MissingItems);
        }
    }
    for reward in request.rewards {
        if !valid(&reward) {
            return Err(Invalid);
        }
        if let Some(s) = stacks.iter_mut().find(|s| s.id == reward.id) {
            if request.unique {
                return Err(Invalid);
            }
            s.count = s.count.checked_add(reward.count).ok_or(Invalid)?;
        } else {
            stacks.push(reward);
        }
    }
    let mut slots = 0;
    for entry in &stacks {
        let limit = catalog.get(entry.id.as_str()).ok_or(Invalid)?;
        if entry.count <= 0 {
            return Err(Invalid);
        }
        let count = 1 + (entry.count - 1) / limit;
        if count > request.capacity.max(0) - slots {
            return Err(NoSpace);
        }
        slots += count;
    }
    Ok(InventoryContents { stacks, slots })
}
pub fn exchange(request: InventoryExchange) -> InventoryDraft {
    match exchange_checked(request) {
        Ok(contents) => InventoryDraft {
            result: InventoryResult::Applied,
            contents,
        },
        Err(result) => InventoryDraft {
            result,
            ..Default::default()
        },
    }
}

fn graph_valid(graph: &[ObjectiveDefinition]) -> bool {
    let index: HashMap<_, _> = graph
        .iter()
        .enumerate()
        .map(|(i, g)| (g.id.as_str(), i))
        .collect();
    if index.len() != graph.len() {
        return false;
    }
    let mut edges = vec![Vec::new(); graph.len()];
    let mut incoming = Vec::with_capacity(graph.len());
    let mut ready = vec![];
    for (i, g) in graph.iter().enumerate() {
        if g.id.is_empty() || g.target <= 0 {
            return false;
        }
        incoming.push(g.requires.len());
        if g.requires.is_empty() {
            ready.push(i);
        }
        for dep in &g.requires {
            let Some(&j) = index.get(dep.as_str()) else {
                return false;
            };
            edges[j].push(i);
        }
    }
    let mut seen = 0;
    while let Some(node) = ready.pop() {
        seen += 1;
        for &i in &edges[node] {
            incoming[i] -= 1;
            if incoming[i] == 0 {
                ready.push(i);
            }
        }
    }
    seen == graph.len()
}
fn credit(state: &mut ObjectiveInput, event: ObjectiveEvent) -> ObjectiveResult {
    use ObjectiveResult::*;
    let Some(i) = state.rows.iter().position(|r| r.id == event.id) else {
        return Invalid;
    };
    if event.key.is_empty() || event.amount <= 0 || state.rows.len() != state.graph.len() {
        return Invalid;
    }
    if state.events.iter().any(|e| e.key == event.key) {
        return Duplicate;
    }
    let row = &mut state.rows[i];
    match row.state {
        ObjectiveState::Locked => return Locked,
        ObjectiveState::Complete => return Complete,
        ObjectiveState::Missing => return Invalid,
        ObjectiveState::Active => {}
    }
    row.count = row.count.saturating_add(event.amount).min(row.target);
    if row.count == row.target {
        row.state = ObjectiveState::Complete;
        let complete = state
            .rows
            .iter()
            .filter(|r| r.state == ObjectiveState::Complete)
            .map(|r| r.id.clone())
            .collect::<HashSet<_>>();
        for (r, g) in state.rows.iter_mut().zip(&state.graph) {
            if r.state == ObjectiveState::Locked && g.requires.iter().all(|k| complete.contains(k))
            {
                r.state = ObjectiveState::Active;
            }
        }
    }
    state.events.push(event);
    Recorded
}
fn report(state: ObjectiveInput, result: ObjectiveResult) -> ObjectiveUpdate {
    let completed = state
        .rows
        .iter()
        .filter(|r| r.state == ObjectiveState::Complete)
        .count() as i64;
    ObjectiveUpdate {
        result,
        state,
        completed,
    }
}
pub fn objective_replay(mut input: ObjectiveInput) -> ObjectiveUpdate {
    if !graph_valid(&input.graph) {
        return report(Default::default(), ObjectiveResult::Invalid);
    }
    input.rows = input
        .graph
        .iter()
        .map(|g| ObjectiveProgress {
            id: g.id.clone(),
            title: g.title.clone(),
            target: g.target,
            count: 0,
            state: if g.requires.is_empty() {
                ObjectiveState::Active
            } else {
                ObjectiveState::Locked
            },
        })
        .collect();
    for event in std::mem::take(&mut input.events) {
        let result = credit(&mut input, event);
        if result != ObjectiveResult::Recorded {
            return report(Default::default(), result);
        }
    }
    report(input, ObjectiveResult::Recorded)
}
pub fn objective_record(mut input: ObjectiveInput, event: ObjectiveEvent) -> ObjectiveUpdate {
    let result = credit(&mut input, event);
    report(input, result)
}
