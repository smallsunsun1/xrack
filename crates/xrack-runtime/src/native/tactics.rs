//! Weighted movement and saved board validation share the runtime tile planner.
use crate::{TileCells, VecModel, find_tile_path_with_costs, parse_int, world::*};

pub fn plan(map: TurnMap, tiles: VecModel<i64>, costs: VecModel<i64>) -> GridTurnPlan {
    use GridTurnPlanKind::*;
    let mut best = GridTurnPlan {
        destination: map.start,
        ..Default::default()
    };
    if map.start < 0 || map.points < 0 {
        return best;
    }
    let mut previous = i64::MAX;
    let costs = costs.snapshot_field();
    for goal in map.goals {
        if goal.id.is_empty()
            || goal.arrival_cost < 0
            || best.kind != Wait && goal.priority < best.goal.priority
        {
            continue;
        }
        let mut path = find_tile_path_with_costs(
            TileCells::Model(&tiles),
            map.columns,
            map.start,
            goal.cell,
            TileCells::Slice(&map.blocking),
            false,
            TileCells::Slice(&costs),
        )
        .into_snapshot();
        if path.is_empty() {
            continue;
        }
        let (mut total, mut spent, mut length) = (0_i64, 0_i64, 1);
        for (i, &cell) in path.iter().enumerate().skip(1) {
            let cost = costs.get(cell as usize).copied().unwrap_or(1);
            total = total.saturating_add(cost);
            if length == i && cost <= map.points - spent {
                spent += cost;
                length += 1;
            }
        }
        path.truncate(length);
        let Some(&destination) = path.last() else {
            continue;
        };
        let at = map.start == goal.cell;
        if (!at && destination == map.start)
            || (best.kind != Wait && goal.priority == best.goal.priority && total >= previous)
        {
            continue;
        }
        previous = total;
        best = GridTurnPlan {
            kind: if at { AtGoal } else { Move },
            destination,
            path,
            movement_cost: spent,
            ready_to_act: destination == goal.cell && goal.arrival_cost <= map.points - spent,
            goal,
        };
    }
    best
}
pub fn different(a: GridTurnStage, b: GridTurnStage) -> bool {
    a.columns != b.columns
        || a.rows != b.rows
        || a.tiles != b.tiles
        || a.costs != b.costs
        || a.pilot != b.pilot
        || a.scout != b.scout
        || a.signal != b.signal
        || a.gate != b.gate
        || a.switch_cell != b.switch_cell
}
pub fn can_step(
    actor: String,
    active: String,
    winner: String,
    vacant: bool,
    points: i64,
    cost: i64,
) -> bool {
    winner.is_empty() && actor == active && vacant && points >= cost
}
pub fn read(tokens: Vec<String>, stage: GridTurnStage) -> SavedBoard {
    fn parse(tokens: &[String], s: &GridTurnStage) -> Option<SavedBoard> {
        let [version, a, b, winner, fog, view, last, rest @ ..] = tokens else {
            return None;
        };
        let gate = match (version.as_str(), rest) {
            ("turn-relay-1", []) => "0",
            ("turn-relay-2", [flag]) => flag.as_str(),
            _ => return None,
        };
        let flag = |t: &str| match t {
            "0" => Some(false),
            "1" => Some(true),
            _ => None,
        };
        let (pilot, scout, last, open) =
            (parse_int(a)?, parse_int(b)?, parse_int(last)?, flag(gate)?);
        let free = |i: i64, unlocked: bool| {
            i >= 0
                && if i == s.gate {
                    unlocked
                } else {
                    usize::try_from(i).ok().and_then(|n| s.tiles.get(n)) == Some(&0)
                }
        };
        if open && s.gate < 0
            || !free(pilot, open)
            || !free(scout, open)
            || pilot == scout
            || last != -1 && (!free(last, true) || last == pilot)
            || !winner.is_empty()
                && !(winner == "Pilot" && pilot == s.signal
                    || winner == "Scout" && scout == s.signal)
        {
            return None;
        }
        Some(SavedBoard {
            valid: true,
            pilot,
            scout,
            last,
            winner: winner.clone(),
            fog: flag(fog)?,
            view: flag(view)?,
            open,
        })
    }
    parse(&tokens, &stage).unwrap_or_default()
}
