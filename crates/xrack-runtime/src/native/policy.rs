//! Batched game decisions. XR publishes the returned deltas and signals in
//! the original order, retaining identity for rows that did not change.
use crate::{parse_int, world::*};
use std::collections::{HashMap, HashSet};

pub fn turn(input: TurnSchedule) -> TurnNext {
    let mut round = input.round;
    let mut entries = input.entries;
    let mut result = TurnNext {
        row: -1,
        round,
        ..Default::default()
    };
    if input.sequence == i64::MAX || entries.is_empty() {
        return result;
    }
    let choose = |round: i64| {
        entries
            .iter()
            .enumerate()
            .filter(|(_, p)| p.next_round <= round)
            .max_by_key(|(row, p)| (p.participant.initiative, std::cmp::Reverse(*row)))
            .map(|(i, _)| i)
    };
    let row = choose(round).or_else(|| {
        round = round.saturating_add(1);
        choose(round)
    });
    result.round = round;
    if let Some(row) = row
        && round < i64::MAX
    {
        let mut entry = entries.swap_remove(row);
        let mut budget = entry.participant.action_points;
        entry.effects.retain_mut(|effect| {
            budget = budget.saturating_add(effect.adjustment).max(0);
            if effect.turns <= 1 {
                return false;
            }
            effect.turns -= 1;
            true
        });
        entry.next_round = round + 1;
        result.turn = GameTurn {
            participant: entry.participant.clone(),
            ticket: input.sequence + 1,
            budget,
            remaining: budget,
        };
        result.entry = entry;
        result.row = row as i64;
    }
    result
}

#[derive(Default)]
pub struct SelectionIndex {
    enabled: HashSet<String>,
}
pub fn selection(index: &mut SelectionIndex, mut request: SelectionRequest) -> SelectionChange {
    if request.sync {
        let mut seen = HashSet::new();
        if request
            .roster
            .iter()
            .any(|row| row.id.is_empty() || !seen.insert(&row.id))
        {
            return Default::default();
        }
        index.enabled = request
            .roster
            .iter()
            .filter(|s| s.enabled)
            .map(|s| s.id.clone())
            .collect();
        for group in &mut request.groups {
            group.members.retain(|m| index.enabled.contains(&m.id));
        }
    }
    let mut seen = HashSet::new();
    let selected = request
        .ids
        .into_iter()
        .filter(|id| index.enabled.contains(id) && seen.insert(id.clone()))
        .map(|id| SelectedUnit { id })
        .collect();
    SelectionChange {
        valid: true,
        selected,
        groups: request.groups,
        roster: request.roster,
    }
}

pub fn chunks(input: ChunkWindow) -> ChunkChanges {
    let mut result = ChunkChanges::default();
    if input.radius < 0 || input.radius > input.retain || input.retain > 6 {
        return result;
    }
    let c = input.center;
    let mut seen = HashSet::new();
    for (items, limit, removed) in [
        (&input.pending, input.radius, &mut result.cancel),
        (&input.loaded, input.retain, &mut result.evict),
    ] {
        for (i, row) in items.iter().enumerate().rev() {
            let p = &row.coordinate;
            if p.column.abs_diff(c.column).max(p.row.abs_diff(c.row)) > limit as u64 {
                removed.push(i as i64);
            } else {
                seen.insert((p.column, p.row));
            }
        }
    }
    result.budget = input
        .budget
        .min(
            input
                .maximum
                .saturating_sub((input.pending.len() - result.cancel.len()) as i64),
        )
        .max(0);
    if result.budget == 0 {
        return result;
    }
    // Approval is a caller callback. Return candidates in deterministic order
    // so a rejected request doesn't consume budget or issue a ticket.
    for r in 0..=input.radius {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs().max(dy.abs()) != r {
                    continue;
                }
                if let (Some(column), Some(row)) = (c.column.checked_add(dx), c.row.checked_add(dy))
                    && !seen.contains(&(column, row))
                {
                    result.candidates.push(ChunkCoordinate { column, row });
                }
            }
        }
    }
    result
}

pub fn goals(input: TrafficGoals) -> OrderedGoals {
    if input.actors.is_empty() || input.goals.len() != input.actors.len() {
        return Default::default();
    }
    let mut map = HashMap::new();
    let mut occupied = HashSet::new();
    for target in input.goals {
        if target.id.is_empty()
            || !occupied.insert(target.goal)
            || map.insert(target.id, target.goal).is_some()
        {
            return Default::default();
        }
    }
    let mut goals = Vec::with_capacity(input.actors.len());
    for actor in input.actors {
        let Some(goal) = map.remove(&actor.id) else {
            return Default::default();
        };
        goals.push(GridTrafficGoal { id: actor.id, goal });
    }
    OrderedGoals { valid: true, goals }
}

pub fn encode_traffic(mut header: Vec<String>, s: TrafficCheckpoint) -> Vec<String> {
    use GridPlanStatus::*;
    if !(1..=16).contains(&s.actors.len()) {
        return vec![];
    }
    let status = match s.status {
        Ready => "ready",
        NoRoute => "blocked",
        BudgetExceeded => "limited",
        _ => return vec![],
    };
    header.extend([
        "traffic/1".into(),
        status.into(),
        s.plan_slot.to_string(),
        s.tick.to_string(),
        s.duration.to_string(),
        s.completed.to_string(),
        s.waits.to_string(),
        if s.pending { "pending" } else { "settled" }.into(),
    ]);
    for a in s.actors {
        header.push(a.id);
        header.extend([a.start, a.goal, a.current, a.next, a.requested].map(|n| n.to_string()));
    }
    header
}
pub fn decode_traffic(tokens: Vec<String>, offset: i64) -> TrafficCheckpoint {
    fn parse(t: &[String]) -> Option<TrafficCheckpoint> {
        let [
            version,
            status,
            slot,
            tick,
            duration,
            completed,
            waits,
            pending,
            data @ ..,
        ] = t
        else {
            return None;
        };
        if version != "traffic/1"
            || !(6..=96).contains(&data.len())
            || !data.len().is_multiple_of(6)
        {
            return None;
        }
        let status = match status.as_str() {
            "ready" => GridPlanStatus::Ready,
            "blocked" => GridPlanStatus::NoRoute,
            "limited" => GridPlanStatus::BudgetExceeded,
            _ => return None,
        };
        let pending = match pending.as_str() {
            "pending" => true,
            "settled" => false,
            _ => return None,
        };
        let int = |s: &str| parse_int(s).unwrap_or(-1);
        let actors = data
            .as_chunks::<6>()
            .0
            .iter()
            .map(|[id, a, b, c, d, e]| TrafficReservation {
                id: id.clone(),
                start: int(a),
                goal: int(b),
                current: int(c),
                next: int(d),
                requested: int(e),
            })
            .collect();
        Some(TrafficCheckpoint {
            status,
            pending,
            actors,
            plan_slot: int(slot),
            tick: int(tick),
            duration: int(duration),
            completed: int(completed),
            waits: int(waits),
        })
    }
    usize::try_from(offset)
        .ok()
        .and_then(|n| tokens.get(n..))
        .and_then(parse)
        .unwrap_or_else(|| TrafficCheckpoint {
            status: GridPlanStatus::Invalid,
            ..Default::default()
        })
}

const TURNS_VERSION: &str = "game-turns-1";

pub fn encode_turns(state: TurnSaveState) -> Vec<String> {
    let mut tokens = vec![
        TURNS_VERSION.into(),
        state.round.to_string(),
        state.active_id,
        state.budget.to_string(),
        state.remaining.to_string(),
        state.participants.len().to_string(),
    ];
    for seat in state.participants {
        tokens.extend([
            seat.id,
            seat.participant.initiative.to_string(),
            seat.participant.action_points.to_string(),
            seat.next_round.to_string(),
            seat.effects.len().to_string(),
        ]);
        for effect in seat.effects {
            tokens.extend([
                effect.id,
                effect.adjustment.to_string(),
                effect.turns.to_string(),
            ]);
        }
    }
    tokens
}

pub fn decode_turns(tokens: Vec<String>) -> TurnSaveState {
    fn parse(tokens: &[String]) -> Option<TurnSaveState> {
        let mut rows = tokens.iter();
        if rows.next()? != TURNS_VERSION {
            return None;
        }
        let round = parse_int(rows.next()?)?;
        let active_id = rows.next()?;
        let budget = parse_int(rows.next()?)?;
        let remaining = parse_int(rows.next()?)?;
        let count = usize::try_from(parse_int(rows.next()?)?).ok()?;
        if round < 0
            || !(0..=budget).contains(&remaining)
            || count > rows.len() / 5
            || if active_id.is_empty() {
                count != 0 || budget != 0
            } else {
                !(1..i64::MAX).contains(&round)
            }
        {
            return None;
        }
        let mut participants = Vec::with_capacity(count);
        let mut seen = HashSet::new();
        let mut active = active_id.is_empty();
        for _ in 0..count {
            let id = rows.next()?;
            let initiative = parse_int(rows.next()?)?;
            let action_points = parse_int(rows.next()?)?;
            let next_round = parse_int(rows.next()?)?;
            let size = usize::try_from(parse_int(rows.next()?)?).ok()?;
            if id.is_empty()
                || !seen.insert(id)
                || action_points < 0
                || size > rows.len() / 3
                || (next_round != round && Some(next_round) != round.checked_add(1))
            {
                return None;
            }
            if id == active_id {
                active = Some(next_round) == round.checked_add(1);
            }
            let mut effects = Vec::with_capacity(size);
            let mut distinct = HashSet::new();
            for _ in 0..size {
                let key = rows.next()?;
                let adjustment = parse_int(rows.next()?)?;
                let turns = parse_int(rows.next()?)?;
                if key.is_empty() || !distinct.insert(key) || turns <= 0 {
                    return None;
                }
                effects.push(TurnBudgetEffect {
                    id: key.clone(),
                    adjustment,
                    turns,
                });
            }
            participants.push(TurnSavedParticipant {
                id: id.clone(),
                participant: TurnParticipant {
                    id: id.clone(),
                    initiative,
                    action_points,
                },
                next_round,
                effects,
            });
        }
        (active && rows.len() == 0).then(|| TurnSaveState {
            valid: true,
            round,
            active_id: active_id.clone(),
            budget,
            remaining,
            participants,
        })
    }
    parse(&tokens).unwrap_or_default()
}
