//! Transaction preparation for inventory and loot. The application still
//! chooses the active recipe and decides whether to commit an exchange.
use super::game::GameRandom;
use crate::world::*;
use std::collections::{HashMap, HashSet};

fn scaled(mut rows: Vec<InventoryStack>, batches: i64) -> Option<Vec<InventoryStack>> {
    for row in &mut rows {
        if row.id.is_empty() || row.count <= 0 {
            return None;
        }
        row.count = row.count.checked_mul(batches)?;
    }
    Some(rows)
}

pub fn stage(recipe: CraftRecipe, batches: i64) -> CraftDraft {
    fn prepare(recipe: CraftRecipe, batches: i64) -> Option<CraftDraft> {
        if recipe.products.is_empty() || batches <= 0 {
            return None;
        }
        let mut seen = HashSet::new();
        if !recipe.tools.iter().all(|t| seen.insert(&t.id)) {
            return None;
        }
        Some(CraftDraft {
            valid: true,
            costs: scaled(recipe.ingredients, batches)?,
            tools: scaled(recipe.tools, 1)?,
            rewards: scaled(recipe.products, batches)?,
        })
    }
    prepare(recipe, batches).unwrap_or_default()
}

fn draw(
    entries: &[LootEntry],
    mode: LootDrawMode,
    draws: i64,
    rng: &mut GameRandom,
) -> Result<LootRoll, LootResult> {
    use LootResult::*;
    const MAX: i64 = 1 << 31;
    let mut total = 0;
    let mut pool = Vec::new();
    for entry in entries {
        if !(0..=MAX - total).contains(&entry.weight) {
            return Err(InvalidTable);
        }
        if let LootOutcome::Item(id, lo, hi) = &entry.outcome
            && (id.is_empty() || *lo <= 0 || lo > hi || hi - lo >= MAX)
        {
            return Err(InvalidTable);
        }
        if entry.weight > 0 {
            total += entry.weight;
            pool.push((total, entry));
        }
    }
    if total == 0 {
        return Err(InvalidTable);
    }
    let remove = mode == LootDrawMode::WithoutReplacement;
    if !(1..=256).contains(&draws) || (remove && draws as usize > pool.len()) {
        return Err(InvalidDraws);
    }
    let mut rewards = Vec::<InventoryStack>::new();
    let mut first = HashMap::new();
    let mut empty = 0;
    for _ in 0..draws {
        let pick = rng.index(total).ok_or(InvalidTable)?;
        let index = pool.partition_point(|(end, _)| *end <= pick);
        let &(_, entry) = pool.get(index).ok_or(InvalidTable)?;
        match &entry.outcome {
            LootOutcome::Nothing => empty += 1,
            LootOutcome::Item(id, lo, hi) => {
                let extra = if hi == lo {
                    0
                } else {
                    rng.index(hi - lo + 1).ok_or(InvalidTable)?
                };
                let slot = *first.entry(id).or_insert_with(|| {
                    rewards.push(InventoryStack {
                        id: id.clone(),
                        count: 0,
                    });
                    rewards.len() - 1
                });
                rewards[slot].count = rewards[slot]
                    .count
                    .checked_add(lo + extra)
                    .ok_or(Overflow)?;
            }
        }
        if remove {
            // Preserve authored order: swapping with the tail would change
            // subsequent draws for the same saved seed.
            pool.remove(index);
            total -= entry.weight;
            for (end, _) in &mut pool[index..] {
                *end -= entry.weight
            }
        }
    }
    Ok(LootRoll {
        result: Rolled,
        rewards,
        draws,
        empty,
    })
}

pub fn roll(input: LootRequest) -> LootUpdate {
    let mut rng = GameRandom::default();
    if !rng.restore(input.state) {
        return LootUpdate {
            state: input.state,
            ..Default::default()
        };
    }
    match draw(&input.entries, input.mode, input.draws, &mut rng) {
        Ok(roll) => LootUpdate {
            state: rng.snapshot(),
            roll,
        },
        Err(result) => LootUpdate {
            state: input.state,
            roll: LootRoll {
                result,
                ..Default::default()
            },
        },
    }
}
