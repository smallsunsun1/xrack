//! Match rules for strongholds, playable houses and authored objectives.
use crate::{
    battle::{
        Battle,
        Kind::{self, *},
        Status, Unit,
    },
    skirmish::{Arena, Side},
    tactics::Buff,
};
use std::io;
use xrack_game::{
    gameplay::Stacking,
    objectives::{Campaign, Mission},
};

#[derive(Default, Copy, Clone, Debug, Eq, PartialEq, clap::ValueEnum)]
pub enum House {
    #[default]
    Grove,
    Gale,
    Ember,
}
impl House {
    pub const ALL: [Self; 3] = [Self::Grove, Self::Gale, Self::Ember];
    pub fn name(self) -> &'static str {
        match self {
            Self::Grove => "Ironwood Pact",
            Self::Gale => "Wind Court",
            Self::Ember => "Molten Oath",
        }
    }
    pub fn summary(self) -> &'static str {
        match self {
            Self::Grove => "Iron Guard defense · Deliver wood +3 · Ivywing shield",
            Self::Gale => "Ranged speed +12% · Windwing haste",
            Self::Ember => "Melee attack +4 · Flamewing siege",
        }
    }
    pub fn from_index(n: f64) -> Option<Self> {
        if !n.is_finite() || n < 0. || n.fract() != 0. {
            return None;
        }
        Self::ALL.get(n as usize).copied()
    }
    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % 3]
    }
}

#[derive(Clone, Debug)]
pub struct Realm {
    pub house: House,
    pub tier: u8,
    pub building: u32,
    pub campaign: Campaign,
    pub deliveries: u32,
    pub cleared: u32,
    pub held: u32,
}
impl Default for Realm {
    fn default() -> Self {
        Self {
            house: House::Grove,
            tier: 1,
            building: 0,
            campaign: Campaign::default(),
            deliveries: 0,
            cleared: 0,
            held: 0,
        }
    }
}
impl Realm {
    pub fn upgrade(&self) -> Option<(i32, i32, u32)> {
        match self.tier {
            1 => Some((95, 55, 320)),
            2 => Some((155, 90, 480)),
            _ => None,
        }
    }
    pub fn tier_name(&self) -> &'static str {
        match self.tier {
            1 => "Citadel",
            2 => "Fortress",
            _ => "Capital",
        }
    }
    pub fn attack(&self, k: Kind) -> i32 {
        if self.house == House::Ember && matches!(k.base(), Guard | Breaker | Rider) {
            4
        } else {
            0
        }
    }
    pub fn speed(&self, k: Kind) -> f64 {
        if self.house == House::Gale && k.mobile() && k.reach() > 2. {
            1.12
        } else {
            1.
        }
    }
    pub fn armor(&self, k: Kind) -> i32 {
        let timber = if self.house == House::Grove
            && (k.base() == Guard || (!k.mobile() && self.tier >= 2))
        {
            2
        } else {
            0
        };
        timber
            + if !k.mobile() {
                i32::from(self.tier - 1) * 2
            } else {
                0
            }
    }
}

pub const OBJECTIVES: [(&str, &str, u32); 5] = [
    ("mining", "Deliver gold", 4),
    ("army", "Rally troops", 8),
    ("tier", "Upgrade keep", 2),
    ("clear", "Clear camp", 1),
    ("hold", "Hold outpost (s)", 10),
];
pub fn objective_name(key: &str) -> &str {
    OBJECTIVES.iter().find(|e| e.0 == key).map_or(key, |e| e.1)
}
pub fn target_limit(key: &str) -> u32 {
    match key {
        "mining" => 80,
        "army" => 24,
        "tier" => 3,
        "clear" => 8,
        "hold" => 180,
        _ => 0,
    }
}
pub fn validate(plan: &[Mission]) -> io::Result<()> {
    if plan.len() > 6
        || plan.iter().any(|m| {
            m.target == 0
                || (m.objective == "tier" && m.target < 2)
                || m.target > target_limit(&m.objective)
                || m.gold > 250
        })
        || plan
            .iter()
            .filter(|m| m.objective == "clear")
            .map(|m| m.target)
            .sum::<u32>()
            > 8
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Check mission type, target and reward. Limit of six stages and eight camps.",
        ));
    }
    Ok(())
}
impl Battle {
    pub fn set_houses(&mut self, choices: [House; 2]) {
        self.lineup = choices;
        self.blue.realm.house = choices[0];
        self.red.realm.house = choices[1];
    }
    pub fn new_round(&self, seed: u64, arena: Arena, bot: crate::skirmish::Bot) -> Self {
        let mut game =
            Self::from_layout(seed, arena, bot, self.scenario.clone()).legacy(self.classic);
        game.expanded = self.expanded;
        game.field_orders = self.field_orders;
        game.expedition = self.expedition;
        game.set_houses(self.lineup);
        game
    }
    pub fn house_pair(&self) -> [House; 2] {
        [self.blue.realm.house, self.red.realm.house]
    }
    pub fn has_altar(&self, side: Side) -> bool {
        self.units()
            .any(|(_, u)| u.kind == side.unit(Altar) && u.remaining == 0 && u.hp > 0)
    }
    pub fn upgrade_block(&self, side: Side) -> Option<&'static str> {
        let faction = self.faction(side);
        if !self.expanded
            || !self
                .units()
                .any(|(_, u)| u.kind == side.unit(Keep) && u.hp > 0 && u.remaining == 0)
        {
            return Some("Requires keep");
        }
        if faction.realm.building != 0 {
            return Some("Upgrading");
        }
        let Some((gold, wood, _)) = faction.realm.upgrade() else {
            return Some("Max level");
        };
        if faction.stock < wood || faction.gold < gold {
            return Some("Not enough resources");
        }
        None
    }
    pub fn upgrade(&mut self, side: Side) -> bool {
        if self.paused || !self.result.is_empty() || self.upgrade_block(side).is_some() {
            return false;
        }
        let state = self.faction_mut(side);
        let Some((g, w, t)) = state.realm.upgrade() else {
            return false;
        };
        state.gold -= g;
        state.stock -= w;
        state.realm.building = t;
        if side == Side::West {
            self.hint = format!(
                "Keep upgrade · {} s remaining. Workers can still train.",
                t / 20
            );
        }
        true
    }
    pub fn abort_upgrade(&mut self) {
        if self.blue.realm.building == 0 || self.paused {
            return;
        }
        if let Some((g, w, _)) = self.blue.realm.upgrade() {
            self.blue.gold += g;
            self.blue.stock += w;
            self.blue.realm.building = 0;
            self.hint = "Upgrade canceled, Full refund".into();
        }
    }
    pub fn realm_tick(&mut self, side: Side) {
        let r = &mut self.faction_mut(side).realm;
        if r.building == 0 {
            return;
        }
        r.building -= 1;
        if r.building == 0 {
            r.tier += 1;
            let name = r.tier_name();
            if side == Side::West {
                self.hint = format!("Keep upgraded to {name} · Supply cap +3, Building armor +2");
            }
        }
    }
    pub fn plan(&self) -> &[Mission] {
        if self.expanded
            && self.arena == Arena::Workshop
            && let Some(map) = &self.scenario
        {
            return &map.map().scene.missions;
        }
        &[]
    }
    pub fn chapter(&self) -> String {
        let plan = self.plan();
        let Some(i) = self.blue.realm.campaign.current(plan) else {
            return "Destroy enemy keep".into();
        };
        let m = &plan[i];
        let n = self.blue.realm.campaign.progress()[i];
        format!(
            "{}. {}  {n}/{}   +{} Gold",
            i + 1,
            objective_name(&m.objective),
            m.target,
            m.gold
        )
    }
    pub fn campaign_tick(&mut self) {
        if !self.result.is_empty() || self.plan().is_empty() {
            return;
        }
        let Some(scenario) = self.scenario.clone() else {
            return;
        };
        let plan = &scenario.map().scene.missions;
        let mut won = [false; 2];
        for side in Side::ALL {
            let holding = self.sites.iter().any(|s| s.controlled_by(side));
            let alive = self
                .units()
                .filter(|(_, u)| side.owns(u.kind) && u.kind.mobile() && u.hp > 0)
                .count() as u32;
            let f = self.faction_mut(side);
            let r = &mut f.realm;
            let Some(i) = r.campaign.current(plan) else {
                continue;
            };
            let m = &plan[i];
            if m.objective == "hold" {
                r.held = if holding { r.held + 1 } else { 0 };
            }
            let increment = match m.objective.as_str() {
                "mining" => r.deliveries,
                "clear" => r.cleared,
                "army" => alive,
                "tier" => u32::from(r.tier),
                "hold" => r.held / 20,
                _ => 0,
            };
            if let Some(gold) = r.campaign.advance(plan, |_, _| increment) {
                r.deliveries = 0;
                r.cleared = 0;
                r.held = 0;
                f.gold += gold as i32;
                won[side as usize] = r.campaign.complete(plan);
                if side == Side::West {
                    self.hint = format!("Stage {} Done · Gold +{gold}", i + 1);
                }
            }
        }
        self.result = match won {
            [true, false] => "Mission complete",
            [false, true] => "Opponent finished the campaign",
            [true, true] => "Both sides finished",
            _ => "",
        };
    }
}

impl Status {
    /// Apply a hit after armour. Heroes soften concentrated attacks and have
    /// one automatic escape window per 45 s, including against spell damage.
    pub fn hurt(&mut self, u: &mut Unit, raw: i32, ordinary: bool, expanded: bool) -> i32 {
        if u.hp <= 0 || raw <= 0 {
            return 0;
        }
        let hero = expanded && u.kind.hero_index().is_some();
        let mut damage = if hero && ordinary {
            (raw * 65 + 50) / 100
        } else {
            raw
        };
        if hero {
            if self.pressure > 0 && ordinary {
                damage = (damage * 65 + 50) / 100;
            }
            self.pressure = 8;
            self.rest = 100;
            self.wounded = true;
        }
        let absorbed = self.barrier.min(damage);
        self.barrier -= absorbed;
        damage -= absorbed;
        if hero && damage > 0 && self.rescue == 0 && u.hp - damage <= u.kind.max_hp() / 4 {
            self.rescue = 900;
            self.buffs.apply(Buff::Haste, 35, 60, Stacking::Strongest);
            let reserve = u.kind.max_hp() / 4;
            self.barrier = (reserve - damage).max(0);
            self.ward_time = 60;
            damage = (damage - reserve).max(0);
        }
        self.took_damage |= damage > 0;
        u.hp -= damage;
        damage
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        battle::{Body, Order, Pos},
        maps::{Scenario, template},
        skirmish::Bot,
        wilds::{Item, Relic},
    };
    fn game() -> Battle {
        Battle::skirmish(41, Arena::Ford, Bot::Passive)
    }
    fn find(g: &Battle, k: Kind) -> Body {
        g.bodies().into_iter().find(|u| u.kind == k).unwrap()
    }
    fn advance(g: &mut Battle, ticks: u32) {
        for _ in 0..ticks {
            g.step();
        }
    }
    #[test]
    fn both_houses_pay_for_each_tier_and_hero_requires_a_live_altar() {
        let mut b = game();
        b.set_houses([House::Gale, House::Ember]);
        for side in Side::ALL {
            let f = b.faction_mut(side);
            f.gold = 1000;
            f.stock = 1000;
            assert!(b.upgrade(side));
            assert!(!b.upgrade(side));
            assert_eq!((b.faction(side).gold, b.faction(side).stock), (905, 945));
            b.spawn(side.unit(Hall), side.position(Pos(-11., 4.)));
            assert!(b.train_for(side, Ranger).is_err());
            assert!(b.train_for(side, Archer).is_err());
        }
        advance(&mut b, 319);
        assert_eq!(b.red.realm.tier, 1);
        b.abort_upgrade();
        assert_eq!((b.blue.gold, b.blue.stock), (1000, 1000));
        assert!(b.upgrade(Side::West));
        advance(&mut b, 320);
        for side in Side::ALL {
            assert_eq!(b.faction(side).realm.tier, 2);
            assert_eq!(b.capacity_for(side), 12);
            assert!(b.train_for(side, Rider).is_err());
            assert!(b.train_for(side, Archer).is_ok());
            assert!(b.train_for(side, Ranger).is_err());
            b.spawn(side.unit(Altar), side.position(Pos(-14., -4.8)));
            b.train_for(side, Ranger).unwrap();
            assert!(b.train_for(side, Ranger).is_err());
            assert!(b.upgrade(side));
        }
        advance(&mut b, 179);
        assert!(!b.units().any(|(_, u)| u.kind.base() == Ranger));
        b.step();
        assert!(find(&b, Ranger).complete && find(&b, Huntress).complete);
        advance(&mut b, 300);
        for side in Side::ALL {
            assert_eq!(b.faction(side).realm.tier, 3);
            assert!(b.train_for(side, Rider).is_ok());
            assert!(!b.upgrade(side));
        }
        assert!(b.blue.realm.speed(Archer) > b.red.realm.speed(Archer));
        assert!(b.red.realm.attack(Rider) > b.blue.realm.attack(Rider));
    }

    #[test]
    fn a_worker_builds_an_altar_and_an_enemy_can_focus_and_destroy_it() {
        let mut b = game();
        let worker = find(&b, Worker);
        let site = Pos(-11.3, 4.2);
        b.picked = vec![worker.id];
        b.focus_group(Worker);
        b.input("b", Pos::default(), Pos::default());
        b.input("l", Pos::default(), Pos::default());
        assert_eq!(b.pending, Some(Altar));
        b.input("select", b.screen(site), b.screen(site));
        let id = find(&b, Altar).id;
        assert_eq!((b.blue.gold, b.blue.stock), (115, 100));
        assert!(!b.has_altar(Side::West));
        advance(&mut b, 190);
        assert!(b.has_altar(Side::West));
        for body in b.bodies() {
            if body.kind.friendly() && body.id != id && body.kind != Keep {
                b.world.despawn(body.id);
            }
        }
        let foe = b.spawn(Crusher, Pos(site.0 + 1.75, site.1));
        b.edit(foe).unwrap().command(Order::Focus(id));
        b.explore(&b.bodies());
        advance(&mut b, 42);
        assert!(b.unit(foe).unwrap().hp < Crusher.max_hp());
        assert!(b.unit(id).unwrap().hp < Altar.max_hp());
        b.edit(id).unwrap().hp = 1;
        advance(&mut b, 30);
        assert!(!b.has_altar(Side::West));
        assert!(b.unit(id).is_none());
    }

    #[test]
    fn survival_under_six_attackers_and_charge_recovery() {
        fn survive(expanded: bool) -> u32 {
            let mut b = game();
            b.expanded = expanded;
            let hero = b.hero().unwrap();
            for body in b.bodies() {
                if body.id != hero.id && !matches!(body.kind, Keep | Citadel) {
                    b.world.despawn(body.id);
                }
            }
            b.edit(hero.id).unwrap().command(Order::Halt);
            for n in 0..6 {
                let angle = n as f64 * std::f64::consts::TAU / 6.;
                let p = Pos(
                    hero.pos.0 + 0.93 * angle.cos(),
                    hero.pos.1 + 0.93 * angle.sin(),
                );
                let id = b.spawn(Raider, p);
                b.edit(id).unwrap().command(Order::Focus(hero.id));
            }
            for _ in 0..500 {
                b.step();
                if b.unit(hero.id).is_none() {
                    return b.tick;
                }
                let others = b.bodies();
                for (i, a) in others.iter().enumerate() {
                    for c in &others[i + 1..] {
                        assert!(a.pos.dist(c.pos) + 1e-6 >= a.radius + c.radius);
                    }
                }
            }
            panic!("hero must remain defeatable")
        }
        let old = survive(false);
        let new = survive(true);
        println!("six attackers: old={old} new={new}");
        assert!(new >= 2 * old);
        let mut b = game();
        let id = b.hero().unwrap().id;
        let (u, s) = b.world.get_pair_mut::<Unit, Status>(id).unwrap();
        let hp = u.hp;
        s.hurt(u, hp - 30, false, true);
        assert!(s.rescue > 0 && u.hp > 30);
        let post = u.hp;
        advance(&mut b, 120);
        assert!(b.unit(id).unwrap().hp > post);
    }

    #[test]
    fn staged_campaign_counts_new_events_and_pays_each_stage_once() -> io::Result<()> {
        let mut map = template(Arena::Ford)?;
        map.scene.missions = vec![
            Mission {
                objective: "mining".into(),
                target: 2,
                gold: 45,
            },
            Mission {
                objective: "hold".into(),
                target: 2,
                gold: 20,
            },
        ];
        let mut b =
            Battle::from_layout(81, Arena::Workshop, Bot::Passive, Some(Scenario::new(map)?));
        b.blue.realm.deliveries = 2;
        b.campaign_tick();
        assert_eq!(b.blue.gold, 230);
        assert!(b.chapter().contains("Hold outpost"));
        b.sites[0].control.owner = Some(Side::West);
        for _ in 0..39 {
            b.campaign_tick();
        }
        b.sites[0].control.owner = None;
        b.campaign_tick();
        assert_eq!(b.blue.realm.held, 0);
        b.sites[0].control.owner = Some(Side::West);
        for _ in 0..41 {
            b.campaign_tick();
        }
        assert_eq!(b.blue.gold, 250);
        assert_eq!(b.result, "Mission complete");
        Ok(())
    }
    #[test]
    fn active_gear_persists_through_use_and_shared_cooldown() {
        let mut b = game();
        let id = b.hero().unwrap().id;
        b.blue.heroes[0].bag[0] = Some(Item {
            relic: Relic::Veil,
            tier: 1,
        });
        b.blue.heroes[0].bag[1] = b.blue.heroes[0].bag[0];
        b.use_slot(0, false);
        let (_, s) = b.world.get_pair_mut::<Unit, Status>(id).unwrap();
        assert_eq!(s.barrier, 75);
        s.barrier = 23;
        b.use_slot(1, false);
        assert_eq!(b.world.get::<Status>(id).unwrap().barrier, 23);
        assert_eq!(b.profile().item_cd[0], 600);
        b.blue.heroes[0].bag[2] = Some(Item {
            relic: Relic::Bell,
            tier: 1,
        });
        b.edit(id).unwrap().hp = 100;
        b.use_slot(2, false);
        assert_eq!(b.unit(id).unwrap().hp, 150);
        assert!(b.profile().bag[..3].iter().all(Option::is_some));
        // Removing the veil restores the bell's standalone value.
        b.blue.heroes[0].bag[0] = None;
        b.blue.heroes[0].bag[1] = None;
        b.blue.heroes[0].item_cd[1] = 0;
        b.edit(id).unwrap().hp = 100;
        b.use_slot(2, false);
        assert_eq!(b.unit(id).unwrap().hp, 138);
        assert!(b.profile().bag[2].is_some());
    }
}
