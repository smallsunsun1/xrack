//! Hero progression and trades are match rules, not UI state.
use crate::{
    battle::Battle,
    frontier::Place,
    wilds::{
        Item,
        Relic::{self, *},
    },
};

#[derive(Default, Clone)]
pub(crate) struct Training {
    pub open: bool,
    pub selling: bool,
}

impl Battle {
    pub fn market_open(&self) -> bool {
        self.hero().is_some_and(|h| {
            h.pos.dist(self.local.home()) <= 5.
                || (self.expedition && self.near_caravan())
                || self
                    .sites
                    .iter()
                    .any(|s| s.place == Place::Outpost && s.claimed() && h.pos.dist(s.pos) <= 3.5)
        })
    }

    pub fn trade(&mut self, action: &str) {
        if action == "v" {
            self.training.open = !self.training.open;
            self.training.selling = false;
            return;
        }
        if !self.training.open || self.paused {
            return;
        }
        if action == "sell" && self.training.selling {
            self.training.selling = false;
            return;
        }
        if !self.market_open() {
            self.hint = "Approach your keep or a controlled mine outpost".into();
            return;
        }
        self.training.selling = action == "sell";
        match action {
            "sell" => self.hint = "Click an item to sell  ·  Click Sell again to cancel".into(),
            "hire" if self.expedition && self.focused() == Some(self.active_kind()) => {
                if let Some(reason) = self.hire_block() {
                    self.hint = reason.into();
                } else {
                    self.hire();
                }
            }
            "combine" => self.combine(),
            "buy-veil" if self.expanded => self.buy(Veil, 90),
            "buy-bell" if self.expanded => self.buy(Bell, 105),
            "buy-drum" if !self.classic => self.buy(Drum, 45),
            "buy-return" if !self.classic => self.buy(Return, 70),
            "buy-red" => self.buy(Tonic, 25),
            "buy-blue" => self.buy(Dew, 20),
            "buy-fang" => self.buy(Fang, 80),
            "buy-lens" => self.buy(Lens, 75),
            _ => {}
        }
    }
    fn buy(&mut self, relic: Relic, cost: i32) {
        let Some(slot) = self.blue.heroes[self.active]
            .bag
            .iter_mut()
            .find(|v| v.is_none())
        else {
            self.hint = "Inventory full".into();
            return;
        };
        if self.blue.gold < cost {
            self.hint = "Not enough gold".into();
            return;
        }
        self.blue.gold -= cost;
        *slot = Some(Item { relic, tier: 0 });
        self.hint = format!("Purchased {}  ·  {}", relic.name(), relic.effect());
    }
    // UI slots carry only a local index and the expected item type. Check
    // both again at the tick boundary before changing either inventory.
    pub fn move_item(&mut self, from: usize, icon: f64, to: usize, give: bool) {
        if self.paused || self.training.selling || self.focused() != Some(self.active_kind()) {
            return;
        }
        let Some(item) = self
            .profile()
            .bag
            .get(from)
            .copied()
            .flatten()
            .filter(|it| it.relic as i64 as f64 == icon)
        else {
            return;
        };
        let Some(hero) = self.hero() else { return };
        let available = |id| {
            self.world
                .get::<crate::battle::Status>(id)
                .is_some_and(|s| s.recall.is_none() && s.stun == 0)
        };
        if !available(hero.id) {
            self.hint = "Cannot move items during stun or recall".into();
            return;
        }
        if !give {
            let bag = &mut self.blue.heroes[self.active].bag;
            if to < bag.len() && to != from {
                bag.swap(from, to);
                self.hint = format!("{} Moved to {} cells", item.relic.name(), to + 1);
            }
            return;
        }
        let Some(&role) = crate::heroes::ROLES.get(to) else {
            return;
        };
        if to == self.active {
            return;
        }
        let Some(ally) = self.bodies().into_iter().find(|u| u.kind == role) else {
            self.hint = "Receiving hero out of range".into();
            return;
        };
        if hero.pos.dist(ally.pos) > 2.8 || !self.surface.cross(hero.pos, ally.pos, 0.1) {
            self.hint = "Heroes must be on the same side, within 2.8 cells".into();
            return;
        }
        if !available(ally.id) || self.item_cooling(item.relic) {
            self.hint = "Cannot transfer this item now".into();
            return;
        }
        let Some(slot) = self.blue.heroes[to].bag.iter_mut().find(|v| v.is_none()) else {
            self.hint = "Their inventory is full".into();
            return;
        };
        *slot = Some(item);
        self.blue.heroes[self.active].bag[from] = None;
        self.hint = format!("General {} Give to {}", item.relic.name(), role.name());
    }

    pub fn item_cooling(&self, relic: Relic) -> bool {
        match relic {
            Veil => self.profile().item_cd[0] > 0,
            Bell => self.profile().item_cd[1] > 0,
            _ => false,
        }
    }

    pub fn sell_slot(&mut self, index: usize) {
        self.training.selling = false;
        if !self.market_open() {
            self.hint = "Hero left the shop".into();
            return;
        }
        if let Some(item) = self.blue.heroes[self.active].bag[index].take() {
            let price = match item.relic {
                Tonic | Dew => 10,
                Veil => 45,
                Bell => 50,
                Drum => 20,
                Return => 30,
                Ember => 90,
                Heart => 65,
                _ => 35,
            };
            self.blue.gold += price;
            self.hint = format!("Sell {}  ·  Gold +{price}", item.relic.name());
        }
    }
    fn combine(&mut self) {
        let slot = |r| {
            self.blue.heroes[self.active]
                .bag
                .iter()
                .position(|v| v.is_some_and(|i| i.relic == r))
        };
        let (Some(a), Some(b)) = (slot(Fang), slot(Lens)) else {
            self.hint = "Ember Seal requires Moon Charm and Hawkstone".into();
            return;
        };
        if self.blue.gold < 30 {
            self.hint = "Still needed 30 gold to craft".into();
            return;
        }
        self.blue.gold -= 30;
        self.blue.heroes[self.active].bag[b] = None;
        self.blue.heroes[self.active].bag[a] = Some(Item {
            relic: Ember,
            tier: 2,
        });
        self.hint = "Craft Ember Seal  ·  Attack +10, Q Damage +20".into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle::{Kind, Order, Pos};

    #[test]
    fn inventory_gestures_check_range_room_control_state_and_cooldowns() {
        let mut b = Battle::seeded(37);
        let p = b.hero().unwrap().pos;
        let ally = b.spawn(Kind::Oracle, Pos(p.0 + 5., p.1));
        let item = Item {
            relic: Veil,
            tier: 1,
        };
        b.blue.heroes[0].bag[0] = Some(item);
        let index = Veil as i64 as f64;
        b.input("swap-slot", Pos(0., index), Pos(4., 0.));
        assert_eq!(b.profile().bag[0], None);
        assert_eq!(b.profile().bag[4], Some(item));
        let give = |b: &mut Battle| b.input("give-slot", Pos(4., index), Pos(1., 0.));
        give(&mut b);
        assert_eq!(b.profile().bag[4], Some(item));
        *b.world.get_mut::<Pos>(ally).unwrap() = Pos(p.0 + 1., p.1);
        b.blue.heroes[1].bag.fill(Some(item));
        give(&mut b);
        assert_eq!(b.profile().bag[4], Some(item));
        b.blue.heroes[1].bag.fill(None);
        b.blue.heroes[0].item_cd[0] = 300;
        b.use_slot(4, true);
        give(&mut b);
        assert_eq!(b.profile().bag[4], Some(item));
        b.blue.heroes[0].item_cd[0] = 0;
        b.world.get_mut::<crate::battle::Status>(ally).unwrap().stun = 5;
        give(&mut b);
        assert_eq!(b.profile().bag[4], Some(item));
        b.world.get_mut::<crate::battle::Status>(ally).unwrap().stun = 0;
        give(&mut b);
        give(&mut b);
        assert_eq!(b.blue.heroes[1].bag[0], Some(item));
        assert_eq!(b.blue.heroes[1].bag[1], None);
        assert_eq!(b.profile().bag[4], None);
    }

    #[test]
    fn a_failed_trade_keeps_resources_and_a_full_pack_can_craft_in_place() {
        let mut game = Battle::seeded(9);
        game.trade("v");
        game.trade("buy-fang");
        assert_eq!(game.blue.gold, 185);
        let id = game.hero().unwrap().id;
        *game.world.get_mut::<Pos>(id).unwrap() = Pos(-14.5, 0.4);
        game.trade("buy-fang");
        game.trade("buy-lens");
        game.blue.heroes[0].bag[2..].fill(Some(Item {
            relic: Tonic,
            tier: 0,
        }));
        game.trade("buy-red");
        assert_eq!(game.blue.gold, 30);
        let before = game.blue.heroes[0].bag;
        game.blue.gold = 29;
        game.trade("combine");
        assert_eq!(game.blue.heroes[0].bag, before);
        game.blue.gold = 30;
        game.trade("combine");
        assert_eq!(
            (
                game.blue.gold,
                game.blue.heroes[0].attack(),
                game.blue.heroes[0].sight()
            ),
            (0, 10, 0)
        );
        game.trade("sell");
        game.use_slot(0, false);
        assert_eq!((game.blue.gold, game.blue.heroes[0].attack()), (90, 0));
        assert!(!game.training.selling);
    }
    #[test]
    fn upgrading_spends_real_points_and_changes_spell_power() {
        let mut game = Battle::seeded(15);
        game.trade("v");
        game.learn(0);
        assert_eq!(game.blue.heroes[0].ranks, [1, 0, 0]);
        game.learn(0);
        assert_eq!(game.blue.heroes[0].ranks, [1, 0, 0]);
        game.blue.heroes[0].experience = 270;
        game.learn(0);
        game.learn(0);
        assert_eq!(game.profile().skill_points(), 2);
        game.learn(2);
        game.learn(1);
        game.learn(2);
        assert_eq!(game.blue.heroes[0].ranks, [2, 1, 1]);
        let p = game.hero().unwrap().pos;
        let id = game.spawn(Kind::Golem, Pos(p.0 + 1.2, p.1));
        game.edit(id).unwrap().command(Order::Halt);
        game.cast(p, false);
        assert_eq!(
            game.edit(id).unwrap().hp,
            Kind::Golem.max_hp() - 42 - 4 * 12 - 16
        );
    }
}
