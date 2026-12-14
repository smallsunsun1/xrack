//! Hero progression and trades are match rules, not UI state.
use crate::{
    battle::Battle,
    frontier::{HOME, Place},
    wilds::{
        Item,
        Relic::{self, *},
    },
};

#[derive(Default)]
pub(crate) struct Training {
    pub open: bool,
    pub selling: bool,
}

impl Battle {
    pub fn market_open(&self) -> bool {
        self.hero().is_some_and(|h| {
            h.pos.dist(HOME) <= 5.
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
            self.hint = "英雄需靠近主堡或已控制的矿场前哨".into();
            return;
        }
        self.training.selling = action == "sell";
        match action {
            "sell" => self.hint = "左键选择一件物品出售  ·  再点出售可取消".into(),
            "combine" => self.combine(),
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
            self.hint = "背包已满".into();
            return;
        };
        if self.blue.gold < cost {
            self.hint = "赤金不足".into();
            return;
        }
        self.blue.gold -= cost;
        *slot = Some(Item { relic, tier: 0 });
        self.hint = format!("购得{}  ·  {}", relic.name(), relic.effect());
    }
    pub fn sell_slot(&mut self, index: usize) {
        self.training.selling = false;
        if !self.market_open() {
            self.hint = "英雄已离开商店".into();
            return;
        }
        if let Some(item) = self.blue.heroes[self.active].bag[index].take() {
            let price = match item.relic {
                Tonic | Dew => 10,
                Drum => 20,
                Return => 30,
                Ember => 90,
                Heart => 65,
                _ => 35,
            };
            self.blue.gold += price;
            self.hint = format!("出售{}  ·  赤金 +{price}", item.relic.name());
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
            self.hint = "合成烬火印需要月牙坠和鹰眼石".into();
            return;
        };
        if self.blue.gold < 30 {
            self.hint = "还需 30 赤金支付合成费用".into();
            return;
        }
        self.blue.gold -= 30;
        self.blue.heroes[self.active].bag[b] = None;
        self.blue.heroes[self.active].bag[a] = Some(Item {
            relic: Ember,
            tier: 2,
        });
        self.hint = "合成烬火印  ·  攻击 +10，Q 伤害 +20".into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle::{Kind, Order, Pos};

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
