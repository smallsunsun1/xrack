//! A stack is keyed by a game-owned numeric item ID. Slot zero means a
//! consumable. Equipment contributes once, independently of stack count.
use crate::{FixedTime, map::Placement};
use std::collections::BTreeSet;
use xrack_ecs::{Component, Entity, Reflect, World};

#[derive(Reflect, Clone, Debug, PartialEq, Eq)]
pub struct Item {
    #[inspect(min = 1)]
    pub id: u32,
    #[inspect(min = 1)]
    pub limit: u32,
    pub slot: u32,
    pub power: u32,
    pub armor: u32,
}
impl Default for Item {
    fn default() -> Self {
        Self {
            id: 1,
            limit: 1,
            slot: 0,
            power: 0,
            armor: 0,
        }
    }
}
#[derive(Clone, Debug, Reflect, PartialEq, Eq)]
pub struct Stack {
    pub item: Item,
    #[inspect(min = 1)]
    pub count: u32,
    pub equipped: bool,
}
impl Default for Stack {
    fn default() -> Self {
        Self {
            item: Item::default(),
            count: 1,
            equipped: false,
        }
    }
}

#[derive(Clone, Component, Debug, Reflect, PartialEq, Eq)]
pub struct Inventory {
    #[inspect(min = 1, max = 1024)]
    pub capacity: u32,
    pub stacks: Vec<Stack>,
}
impl Default for Inventory {
    fn default() -> Self {
        Self {
            capacity: 16,
            stacks: Vec::new(),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemError {
    Invalid,
    Conflict,
    Full,
    Missing,
    Equipped,
}
impl Inventory {
    pub fn validate(&self) -> Result<(), ItemError> {
        let mut slots = BTreeSet::new();
        let mut keys = BTreeSet::new();
        if !(1..=1024).contains(&self.capacity)
            || self.stacks.len() > self.capacity as usize
            || self.stacks.iter().any(|s| {
                s.item.id == 0
                    || !keys.insert(s.item.id)
                    || !(1..=s.item.limit).contains(&s.count)
                    || (s.equipped && (s.item.slot == 0 || !slots.insert(s.item.slot)))
            })
        {
            return Err(ItemError::Invalid);
        }
        Ok(())
    }
    pub fn count(&self, id: u32) -> u32 {
        self.stacks
            .iter()
            .find(|s| s.item.id == id)
            .map_or(0, |s| s.count)
    }
    pub fn grant(&mut self, item: Item, count: u32) -> Result<(), ItemError> {
        self.validate()?;
        if item.id == 0 || !(1..=item.limit).contains(&count) {
            return Err(ItemError::Invalid);
        }
        if let Some(stack) = self.stacks.iter_mut().find(|s| s.item.id == item.id) {
            if stack.item != item {
                return Err(ItemError::Conflict);
            }
            stack.count = stack
                .count
                .checked_add(count)
                .filter(|&n| n <= item.limit)
                .ok_or(ItemError::Full)?;
        } else {
            if self.stacks.len() >= self.capacity as usize {
                return Err(ItemError::Full);
            }
            self.stacks.push(Stack {
                item,
                count,
                equipped: false,
            });
        }
        Ok(())
    }
    pub fn equip(&mut self, id: u32, enabled: bool) -> Result<(), ItemError> {
        self.validate()?;
        let slot = self
            .stacks
            .iter()
            .find(|s| s.item.id == id)
            .ok_or(ItemError::Missing)?
            .item
            .slot;
        if slot == 0 {
            return Err(ItemError::Invalid);
        }
        for s in &mut self.stacks {
            if s.item.id == id {
                s.equipped = enabled;
            } else if enabled && s.item.slot == slot {
                s.equipped = false;
            }
        }
        Ok(())
    }
    pub fn take(&mut self, id: u32, count: u32) -> Result<Item, ItemError> {
        self.validate()?;
        let index = self
            .stacks
            .iter()
            .position(|s| s.item.id == id)
            .ok_or(ItemError::Missing)?;
        let stack = &mut self.stacks[index];
        if count == 0 || stack.count < count {
            return Err(ItemError::Invalid);
        }
        if count == stack.count && stack.equipped {
            return Err(ItemError::Equipped);
        }
        let item = stack.item.clone();
        stack.count -= count;
        if stack.count == 0 {
            self.stacks.remove(index);
        }
        Ok(item)
    }
    pub fn transfer(&mut self, to: &mut Self, id: u32, count: u32) -> Result<(), ItemError> {
        let mut draft = self.clone();
        let item = draft.take(id, count)?;
        to.grant(item, count)?;
        *self = draft;
        Ok(())
    }
    pub fn bonuses(&self) -> (u32, u32) {
        self.stacks
            .iter()
            .filter(|s| s.equipped)
            .fold((0u32, 0u32), |(p, a), s| {
                (
                    p.saturating_add(s.item.power),
                    a.saturating_add(s.item.armor),
                )
            })
    }
}
#[derive(Clone, Debug, Reflect)]
pub struct DropEntry {
    pub item: Item,
    #[inspect(min = 1)]
    pub count: u32,
    #[inspect(min = 1)]
    pub weight: u32,
}
impl Default for DropEntry {
    fn default() -> Self {
        Self {
            item: Item::default(),
            count: 1,
            weight: 1,
        }
    }
}
#[derive(Component, Reflect, Clone, Default, Debug)]
pub struct LootTable {
    pub seed: u32,
    pub entries: Vec<DropEntry>,
}
impl LootTable {
    pub fn validate(&self) -> Result<(), ItemError> {
        if self.entries.len() > 1024
            || self
                .entries
                .iter()
                .any(|e| e.weight == 0 || e.item.id == 0 || !(1..=e.item.limit).contains(&e.count))
        {
            return Err(ItemError::Invalid);
        }
        Ok(())
    }
    /// Deterministic across entity allocation order, save and network replay.
    pub fn roll(&self, tick: u64, placement: u32) -> Option<&DropEntry> {
        self.validate().ok()?;
        let total: u64 = self.entries.iter().map(|e| u64::from(e.weight)).sum();
        if total == 0 {
            return None;
        }
        let mut v = tick ^ (u64::from(self.seed) << 32) ^ u64::from(placement);
        v = v.wrapping_add(0x9e3779b97f4a7c15);
        v = (v ^ (v >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        v = (v ^ (v >> 27)).wrapping_mul(0x94d049bb133111eb);
        let mut pick = (v ^ (v >> 31)) % total;
        self.entries.iter().find(|e| {
            if pick < u64::from(e.weight) {
                true
            } else {
                pick -= u64::from(e.weight);
                false
            }
        })
    }
}
#[derive(Clone, Debug)]
pub struct LootEvent {
    pub recipient: Entity,
    pub defeated: Entity,
    pub item: Item,
    pub count: u32,
    pub result: Result<(), ItemError>,
}
pub(crate) fn on_defeat(world: &mut World, source: Entity, target: Entity) {
    let Some(table) = world.get::<LootTable>(target) else {
        return;
    };
    let tick = world.resource::<FixedTime>().map_or(0, |t| t.tick);
    let Some(drop) = table
        .roll(tick, world.get::<Placement>(target).map_or(0, |p| p.id))
        .cloned()
    else {
        return;
    };
    let result = world
        .get_mut::<Inventory>(source)
        .ok_or(ItemError::Missing)
        .and_then(|inventory| inventory.grant(drop.item.clone(), drop.count));
    world.send(LootEvent {
        recipient: source,
        defeated: target,
        item: drop.item,
        count: drop.count,
        result,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transfer_and_equip_are_atomic() {
        let mut bag = Inventory::default();
        let sword = Item {
            slot: 1,
            power: 3,
            limit: 2,
            ..Default::default()
        };
        bag.grant(sword.clone(), 2).unwrap();
        bag.equip(1, true).unwrap();
        assert_eq!(bag.bonuses(), (3, 0));
        let old = bag.clone();
        assert_eq!(bag.take(1, 2), Err(ItemError::Equipped));
        let mut other = Inventory {
            capacity: 1,
            ..Default::default()
        };
        other
            .grant(
                Item {
                    id: 3,
                    ..Default::default()
                },
                1,
            )
            .unwrap();
        assert_eq!(bag.transfer(&mut other, 1, 1), Err(ItemError::Full));
        assert_eq!(bag, old);
        bag.grant(
            Item {
                id: 2,
                power: 9,
                ..sword
            },
            1,
        )
        .unwrap();
        bag.equip(2, true).unwrap();
        assert_eq!(bag.bonuses(), (9, 0));
        assert!(bag.take(1, 2).is_ok());
    }
}
