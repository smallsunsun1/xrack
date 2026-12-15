//! Commands are derived from the focused subgroup. The HUD, mouse and
//! keyboard all use this table, including prerequisites and targeting modes.
use crate::battle::{
    Battle,
    Kind::{self, *},
    Order, Pos,
};

#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum Page {
    #[default]
    Main,
    Build,
    Skills,
    Research,
}
#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum Intent {
    #[default]
    Normal,
    Move,
    Patrol,
    Work,
    Rally,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Move,
    Stop,
    Hold,
    Attack,
    Patrol,
    Work,
    Rally,
    Cancel,
    Menu(Page),
    Build(Kind),
    Train(Kind),
    Undo,
    Study(crate::doctrine::Study),
    Abort,
    Learn(usize),
    Skill(usize),
    Shop,
    Pickup,
    Tactic,
    Upgrade,
    AbortTier,
    Summon,
    Revive,
}
use Action::*;
pub(crate) struct Command {
    pub index: usize,
    pub key: &'static str,
    pub icon: i64,
    pub name: &'static str,
    pub note: String,
    pub blocked: Option<&'static str>,
    pub action: Action,
}
impl Battle {
    pub fn subgroups(&self) -> Vec<Kind> {
        let mut groups = Vec::new();
        for &id in &self.picked {
            if let Some(node) = self.unit(id) {
                let kind = node.kind;
                if !groups.contains(&kind) {
                    groups.push(kind);
                }
            }
        }
        groups.sort_by_key(|kind| kind.hero_index().unwrap_or(3));
        groups
    }
    pub fn focused(&self) -> Option<Kind> {
        let groups = self.subgroups();
        self.focus
            .filter(|kind| groups.contains(kind))
            .or_else(|| {
                groups
                    .contains(&self.active_kind())
                    .then_some(self.active_kind())
            })
            .or_else(|| groups.first().copied())
    }
    pub fn focus_group(&mut self, kind: Kind) {
        self.reset_mode();
        self.training.open = false;
        self.training.selling = false;
        self.inspected = None;
        self.focus = Some(kind);
        if let Some(i) = kind.hero_index() {
            self.choose_hero(i);
        }
    }
    pub fn refresh_selection(&mut self) {
        self.roster_page = 0;
        self.focus = None;
        self.sync_hero();
        if let Some(kind) = self.focused() {
            self.focus_group(kind);
        } else {
            self.reset_mode();
            self.training.open = false;
            self.training.selling = false;
        }
    }
    pub fn commands(&self) -> Vec<Command> {
        let mut card = Vec::with_capacity(12);
        let mut add = |index, key, icon, name, note: String, blocked, action| {
            card.push(Command {
                index,
                key,
                icon,
                name,
                note,
                blocked,
                action,
            });
        };
        let Some(kind) = self.focused() else {
            return card;
        };
        let back = |card: &mut Vec<Command>| {
            card.push(Command {
                index: 11,
                key: "escape",
                icon: 23,
                name: "返回",
                note: "取消当前操作".into(),
                blocked: None,
                action: Cancel,
            })
        };
        if self.pending.is_some() || self.blast || self.intent != Intent::Normal || self.assault {
            back(&mut card);
            return card;
        }
        if kind == Worker && self.page == Page::Build {
            for (index, key, icon, k) in [
                (0, "b", 5, Hall),
                (1, "f", 6, Cabin),
                (2, "t", 11, Tower),
                (3, "l", 27, Altar),
            ] {
                if k == Altar && !self.expanded {
                    continue;
                }
                let (w, g) = k.cost();
                add(
                    index,
                    key,
                    icon,
                    k.name(),
                    format!("{g} 金  {w} 木  ·  点选空地"),
                    (!self.afford(k)).then_some("资源不足"),
                    Build(k),
                );
            }
            back(&mut card);
            return card;
        }
        if kind == Hall && self.page == Page::Research {
            for (n, s) in crate::doctrine::Study::ALL.into_iter().enumerate() {
                let (idx, key, icon, summary) = [
                    (0, "u", 12, "全军攻击 +4，最多三级"),
                    (1, "a", 18, "铁卫、重装和哨塔减伤 2"),
                    (2, "j", 25, "解锁破阵者"),
                    (4, "l", 27, "解锁第二英雄霜语者"),
                    (5, "w", 26, "两名英雄自然回蓝加倍"),
                ][n];
                let (g, w, t) = s.cost();
                add(
                    idx,
                    key,
                    icon,
                    s.name(),
                    format!("{g} 金  {w} 木  ·  {} 秒  ·  {summary}", t / 20),
                    self.study_block(s),
                    Study(s),
                );
            }
            if self.blue.academy.project.is_some() {
                add(8, "x", 13, "撤研", "停止当前研究并退款".into(), None, Abort);
            }
            back(&mut card);
            return card;
        }
        if kind.hero_index().is_some() && self.page == Page::Skills {
            for (i, key) in ["q", "w", "e", "r"].into_iter().enumerate() {
                let (name, icon, detail) = self.skill_meta(i);
                let limit = self.profile().max_rank(i);
                add(
                    i,
                    key,
                    icon,
                    name,
                    format!(
                        "{detail}  ·  {}/{limit}  ·  1 技能点",
                        self.profile().rank(i)
                    ),
                    self.learn_block(i),
                    Learn(i),
                );
            }
            back(&mut card);
            return card;
        }
        if matches!(kind, Keep | Hall | Altar) {
            let mut recruit = |idx, key, icon, k: Kind, label| {
                let (w, g) = k.cost();
                add(
                    idx,
                    key,
                    icon,
                    label,
                    format!(
                        "{g} 金  {w} 木  ·  {} 秒  ·  {}",
                        self.training_ticks(k).div_ceil(20),
                        k.matchup()
                    ),
                    self.recruit_block(k),
                    Train(k),
                );
            };
            if kind == Keep {
                recruit(0, "w", 4, Worker, "工匠");
                if self.expedition && self.blue.heroes.iter().any(|h| h.revival > 0) {
                    let block = if self.spring_return().is_none() {
                        Some("需安全月辉泉")
                    } else if self.blue.gold < 90 {
                        Some("赤金不足")
                    } else {
                        None
                    };
                    add(
                        2,
                        "j",
                        8,
                        "泉返",
                        "90 金 · 在己方月辉泉立即复苏一位英雄".into(),
                        block,
                        Revive,
                    );
                }
                if self.expanded {
                    if self.blue.realm.building > 0 {
                        add(
                            1,
                            "u",
                            13,
                            "撤升",
                            "停止主堡升级并退款".into(),
                            None,
                            AbortTier,
                        );
                    } else if let Some((gold, wood, ticks)) = self.blue.realm.upgrade() {
                        add(
                            1,
                            "u",
                            12,
                            if self.blue.realm.tier == 1 {
                                "要塞"
                            } else {
                                "王城"
                            },
                            format!(
                                "{gold} 金 {wood} 木 · {} 秒，人口 +3 建筑护甲 +2",
                                ticks / 20
                            ),
                            self.upgrade_block(crate::skirmish::Side::West),
                            Upgrade,
                        );
                    }
                }
            } else if kind == Altar {
                recruit(0, "r", 26, Ranger, "巡林");
            } else {
                if self.expedition {
                    recruit(10, "t", 24, Kite, self.blue.realm.house.wing().0);
                }
                recruit(0, "q", 9, Guard, "铁卫");
                recruit(1, "w", 10, Mystic, "术师");
                recruit(2, "j", 25, Breaker, "破阵");
                recruit(3, "l", 27, Oracle, "霜语");
                if self.expanded {
                    recruit(7, "d", 0, Archer, "弓手");
                    recruit(9, "r", 1, Rider, "骑士");
                }
                if !self.classic {
                    recruit(6, "e", 8, Mender, "医师");
                }
                add(
                    4,
                    "y",
                    22,
                    "科技",
                    "研究锻造、列阵、重构、符文与灵泉".into(),
                    None,
                    Menu(Page::Research),
                );
                add(
                    5,
                    "u",
                    12,
                    "锻造",
                    "65 金  35 木  ·  全军攻击 +4".into(),
                    self.study_block(crate::doctrine::Study::Forge),
                    Study(crate::doctrine::Study::Forge),
                );
            }
            add(8, "f", 24, "集结", "左键设置新兵集结点".into(), None, Rally);
            let empty = !self.picked.iter().any(|&id| {
                self.unit(id)
                    .is_some_and(|n| n.kind == kind && !n.queue.is_empty())
            });
            add(
                11,
                "x",
                13,
                "撤单",
                "退还训练费用".into(),
                empty.then_some("队列为空"),
                Undo,
            );
            return card;
        }
        if !kind.mobile() {
            return card;
        }
        add(
            0,
            "m",
            16,
            "移动",
            "点选目的地，沿途不主动交战".into(),
            None,
            Move,
        );
        add(
            1,
            "s",
            17,
            "停止",
            "取消当前动作，清空队列".into(),
            None,
            Stop,
        );
        add(
            2,
            "h",
            18,
            "坚守",
            "原地攻击射程内的敌人，不追击".into(),
            None,
            Hold,
        );
        add(
            3,
            "a",
            0,
            "攻击",
            "点敌人集火，点地面进攻移动".into(),
            None,
            Attack,
        );
        add(
            4,
            "p",
            19,
            "巡逻",
            "在当前位置与目标点之间往返警戒".into(),
            None,
            Patrol,
        );
        if kind == Worker {
            add(
                5,
                "g",
                3,
                "采集",
                "点选树木、金矿或未完工建筑".into(),
                None,
                Work,
            );
            add(
                7,
                "b",
                5,
                "建造",
                "展开可建造的建筑".into(),
                None,
                Menu(Page::Build),
            );
        }
        if !self.classic
            && matches!(
                kind,
                Guard | Mystic | Breaker | Mender | Archer | Rider | Kite
            )
        {
            let units = self
                .picked
                .iter()
                .filter(|&&id| self.unit(id).is_some_and(|u| u.kind == kind))
                .filter_map(|&id| self.world.get::<crate::battle::Status>(id))
                .collect::<Vec<_>>();
            let (title, icon, detail) = match kind {
                Kite => (
                    match self.blue.realm.house {
                        crate::realm::House::Grove => "林荫",
                        crate::realm::House::Gale => "顺流",
                        crate::realm::House::Ember => "余烬",
                    },
                    26,
                    self.blue.realm.house.wing().1,
                ),
                Archer => ("齐射", 0, "6 秒内攻击间隔缩短，冷却 18 秒"),
                Rider => ("疾驰", 24, "5 秒内加速 40%，冷却 16 秒"),
                Guard => ("列盾", 18, "5 秒内普攻减伤 40%，移速降低 28%"),
                Mystic => ("净化", 26, "清除周围 3.2 格友军的霜冻与眩晕"),
                Breaker => ("震地", 25, "6 秒内对建筑额外造成 18 点基础伤害"),
                _ if units.first().is_some_and(|s| s.manual) => {
                    ("启疗", 8, "开启自动治疗，每 3 秒恢复 18 生命")
                }
                _ => ("停疗", 8, "停止自动治疗，优先治疗生命比例最低的友军"),
            };
            let disabled = kind != Mender && !units.iter().any(|s| s.tactic_cd == 0 && s.stun == 0);
            add(
                8,
                "q",
                icon,
                title,
                detail.into(),
                disabled.then_some("冷却"),
                Tactic,
            );
        }
        if kind.hero_index().is_some() {
            if self.expedition {
                let (name, effect) = self.blue.realm.house.wing();
                add(
                    10,
                    "t",
                    24,
                    "召翼",
                    format!("45 法力 · {name} {} 秒 · {effect}", 12 + self.level() * 2),
                    self.summon_block(),
                    Summon,
                );
            }
            add(
                5,
                "g",
                20,
                "拾取",
                "前往最近的已发现宝箱".into(),
                None,
                Pickup,
            );
            add(
                6,
                "v",
                14,
                "军需",
                "在主堡或矿场前哨附近交易".into(),
                None,
                Shop,
            );
            add(
                7,
                "k",
                22,
                "技能",
                format!(
                    "可分配 {} 点  ·  学习或提升技能",
                    self.profile().skill_points()
                ),
                None,
                Menu(Page::Skills),
            );
            for (i, key) in ["q", "w", "e", "r"].into_iter().enumerate() {
                if i == 2 && self.expedition {
                    continue;
                }
                let h = self.profile();
                let (name, icon, detail) = self.skill_meta(i);
                if h.rank(i) == 0 {
                    add(
                        8 + i,
                        key,
                        icon,
                        name,
                        format!("按 K 学习  ·  {detail}"),
                        Some("未学"),
                        Skill(i),
                    );
                    continue;
                }
                let cd = match i {
                    0 => h.cooldowns[0],
                    1 => h.cooldowns[1],
                    3 => h.cooldowns[2],
                    _ => 0,
                };
                let cost = match i {
                    0 | 1 => self.spell_cost(i == 1),
                    3 => self.ability(self.active, 3).cost,
                    _ => 0,
                };
                let note = if cd > 0 {
                    format!("冷却 {} 秒  ·  {detail}", cd.div_ceil(20))
                } else if i == 2 {
                    format!("被动 · 攻击 +{}", h.ranks[2] * 4)
                } else {
                    format!("{} 级  ·  {cost} 法力  ·  {detail}", h.rank(i))
                };
                let disabled = !self.classic
                    && self.hero().is_none_or(|b| {
                        self.world
                            .get::<crate::battle::Status>(b.id)
                            .is_none_or(|s| s.stun != 0 || s.recall.is_some())
                    });
                let blocked = if i == 2 {
                    Some("被动")
                } else if disabled {
                    Some("受控")
                } else if cd > 0 {
                    Some("冷却")
                } else if h.mana < cost {
                    Some("法力不足")
                } else {
                    None
                };
                add(8 + i, key, icon, name, note, blocked, Skill(i));
            }
        }
        card
    }

    pub fn invoke(&mut self, key: &str) {
        let Some(cmd) = self.commands().into_iter().find(|c| c.key == key) else {
            if matches!(key, "q" | "w" | "e" | "r")
                && self.focused().is_some_and(|k| k.hero_index().is_some())
            {
                self.hint = "按 K 学习英雄技能".into();
            }
            return;
        };
        if let Some(reason) = cmd.blocked {
            self.hint = format!("{}  ·  {reason}", cmd.name);
            return;
        }
        self.reset_mode();
        match cmd.action {
            Summon => {
                self.summon();
                return;
            }
            Revive => {
                self.revive();
                return;
            }
            Upgrade => {
                self.upgrade(crate::skirmish::Side::West);
                return;
            }
            AbortTier => {
                self.abort_upgrade();
                return;
            }
            Move => self.intent = Intent::Move,
            Patrol => self.intent = Intent::Patrol,
            Work => self.intent = Intent::Work,
            Rally => self.intent = Intent::Rally,
            Attack => self.assault = true,
            Menu(page) => {
                self.page = page;
                self.training.open = false;
                self.training.selling = false;
            }
            Build(k) => self.pending = Some(k),
            Train(k) => {
                self.train(k);
                return;
            }
            Study(s) => {
                self.study(s);
                self.page = Page::Research;
                return;
            }
            Abort => {
                self.cancel_study();
                self.page = Page::Research;
                return;
            }
            Undo => {
                self.cancel_training(None);
                return;
            }
            Learn(i) => {
                self.learn(i);
                return;
            }
            Shop => {
                self.trade("v");
                return;
            }
            Skill(0) => self.blast = true,
            Skill(1) => {
                self.cast(Pos::default(), true);
                return;
            }
            Skill(3) => {
                self.ultimate();
                return;
            }
            Skill(_) => return,
            Stop | Hold => {
                let hold = cmd.action == Hold;
                for id in self.picked.clone() {
                    if let Some(u) = self.edit(id).filter(|u| u.kind.mobile()) {
                        u.command(if hold { Order::Hold } else { Order::Halt });
                    }
                }
            }
            Tactic => {
                self.tactic();
                return;
            }
            Pickup => {
                self.pickup_nearest();
                return;
            }
            Cancel => {}
        }
        self.hint = format!("{}  ·  {}", cmd.name, cmd.note);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        doctrine::Study,
        wilds::{Item, Relic},
    };

    fn key(b: &mut Battle, name: &str) {
        b.input(name, Pos::default(), Pos::default());
    }
    fn tick(b: &mut Battle, n: usize) {
        for _ in 0..n {
            b.step();
        }
    }
    fn selected(b: &mut Battle, k: Kind) {
        let id = b.bodies().into_iter().find(|v| v.kind == k).unwrap().id;
        b.picked = vec![id];
        b.refresh_selection();
    }

    #[test]
    fn hero_and_worker_do_not_execute_a_hidden_card() {
        let mut b = Battle::seeded(614);
        let before = (b.blue.gold, b.blue.stock);
        for s in ["b", "b", "t", "f", "u", "w", "q", "l", "j", "y", "x"] {
            key(&mut b, s);
        }
        assert_eq!(b.page, Page::Main);
        assert!(b.pending.is_none() && b.blue.academy.project.is_none());
        assert_eq!(before, (b.blue.gold, b.blue.stock));
        assert_eq!(b.population(), 6);
        key(&mut b, "2");
        key(&mut b, "k");
        key(&mut b, "q");
        assert_eq!(b.profile().skill_points(), 1);
        assert!(!b.blast);
        key(&mut b, "b");
        assert_eq!(b.page, Page::Build);
        key(&mut b, "escape");
        assert!(b.pending.is_none());
        key(&mut b, "b");
        key(&mut b, "t");
        assert_eq!(b.pending, Some(Tower));
        key(&mut b, "f1");
        assert!(b.pending.is_none());
        assert_eq!(b.focused(), Some(Champion));
    }

    #[test]
    fn one_card_layout_per_selection_and_keyboard_page() {
        let mut b = Battle::seeded(11);
        b.spawn(Hall, Pos(-12., 5.));
        b.spawn(Oracle, Pos(-8., 1.));
        b.spawn(Breaker, Pos(-6., 1.));
        b.spawn(Altar, Pos(-12., -5.));
        b.spawn(Ranger, Pos(-4., 0.));
        b.spawn(Archer, Pos(-5., 0.));
        b.spawn(Rider, Pos(-6., 0.));
        for kind in [
            Champion, Oracle, Guard, Mystic, Breaker, Worker, Keep, Hall, Tower, Altar, Ranger,
            Archer, Rider,
        ] {
            selected(&mut b, kind);
            for page in [Page::Main, Page::Skills, Page::Build, Page::Research] {
                b.page = page;
                let mut slots = std::collections::HashSet::new();
                let mut keys = std::collections::HashSet::new();
                for item in b.commands() {
                    assert!(item.index < 12 && slots.insert(item.index));
                    assert!(keys.insert(item.key));
                    assert!(
                        crate::link::Event::input(item.key, Pos::default(), Pos::default())
                            .is_some(),
                        "{}",
                        item.key
                    );
                    match item.action {
                        Build(_) => assert_eq!(kind, Worker),
                        Train(_) => assert!(matches!(kind, Hall | Keep | Altar)),
                        Skill(_) | Learn(_) => assert!(kind.hero_index().is_some()),
                        Action::Study(_) => assert_eq!(kind, Hall),
                        _ => {}
                    }
                }
            }
        }
    }

    #[test]
    fn mixed_group_changes_caster_without_stealing_queued_loot() {
        let mut b = Battle::seeded(22);
        let origin = b.hero().unwrap().pos;
        b.spawn(Oracle, Pos(origin.0 + 1.5, origin.1));
        b.wilds.leave(
            Item {
                relic: Relic::Fang,
                tier: 0,
            },
            origin,
        );
        key(&mut b, "1");
        let group = b.picked.clone();
        key(&mut b, "g");
        key(&mut b, "tab");
        assert_eq!(b.focused(), Some(Oracle));
        assert_eq!(b.picked, group);
        b.step();
        assert_eq!(b.blue.heroes[0].attack(), 6);
        assert_eq!(b.blue.heroes[1].attack(), 0);
        key(&mut b, "k");
        key(&mut b, "w");
        key(&mut b, "w");
        assert_eq!(b.blue.heroes[1].mana, 65);
        assert_eq!(b.blue.heroes[0].mana, 100);
        assert_eq!(b.blue.heroes[0].skill_points(), 1);
        let oracle = b.hero().unwrap().id;
        b.edit(oracle).unwrap().hp = 0;
        b.step();
        assert_eq!(b.active_kind(), Champion);
        assert_eq!(b.reserved(), 1);
        tick(&mut b, 400);
        key(&mut b, "f2");
        assert_ne!(b.hero().unwrap().id, oracle);
        assert_eq!(b.profile().rank(1), 1);
        assert_eq!(b.profile().attack(), 0);
        assert_eq!(b.reserved(), 0);
    }

    #[test]
    fn a_hero_learns_ultimate_at_level_three_and_cannot_forego_its_cooldown() {
        let mut b = Battle::seeded(2);
        key(&mut b, "k");
        key(&mut b, "r");
        assert!(!b.profile().ultimate);
        b.blue.heroes[0].experience = 180;
        key(&mut b, "r");
        key(&mut b, "r");
        assert!(b.profile().ultimate);
        assert_eq!(b.profile().mana, 40);
        let id = b.hero().unwrap().id;
        assert_eq!(
            b.world
                .get::<crate::battle::Status>(id)
                .unwrap()
                .inspiration,
            200
        );
        b.blue.heroes[0].mana = 100;
        key(&mut b, "r");
        assert_eq!(b.profile().mana, 100);
        tick(&mut b, 200);
        assert_eq!(
            b.world
                .get::<crate::battle::Status>(id)
                .unwrap()
                .inspiration,
            0
        );
        assert_eq!(b.profile().cooldowns[2], 700);
    }

    #[test]
    fn training_requires_a_finished_branch_and_reserves_only_one_oracle() {
        let mut b = Battle::seeded(7);
        b.blue.gold = 2000;
        b.blue.stock = 2000;
        b.spawn(Hall, Pos(-12., 5.));
        selected(&mut b, Hall);
        for k in ["j", "l", "y", "a", "j", "w"] {
            key(&mut b, k);
        }
        assert_eq!((b.blue.gold, b.blue.stock), (2000, 2000));
        assert!(b.blue.academy.project.is_none());
        key(&mut b, "u");
        assert!(b.blue.academy.project.is_some());
        key(&mut b, "x");
        key(&mut b, "x");
        assert_eq!((b.blue.gold, b.blue.stock), (2000, 2000));
        for (k, s) in [
            ("l", Study::Runes),
            ("u", Study::Forge),
            ("a", Study::Plates),
            ("j", Study::Engines),
            ("w", Study::Wellspring),
        ] {
            key(&mut b, k);
            assert_eq!(b.blue.academy.project, Some((s, s.cost().2)));
            tick(&mut b, s.cost().2 as usize);
            assert!(b.blue.academy.project.is_none());
        }
        key(&mut b, "escape");
        key(&mut b, "l");
        key(&mut b, "l");
        assert_eq!(b.population(), 7);
        key(&mut b, "j");
        tick(&mut b, 160);
        assert_eq!(b.bodies().iter().filter(|v| v.kind == Oracle).count(), 1);
        assert!(!b.bodies().iter().any(|v| v.kind == Breaker));
        tick(&mut b, 59);
        assert!(!b.bodies().iter().any(|v| v.kind == Breaker));
        tick(&mut b, 1);
        assert!(b.bodies().iter().any(|v| v.kind == Breaker));
        assert!(b.recruit_block(Oracle).is_some());
    }

    #[test]
    fn patrol_returns_hold_stays_and_move_ignores_friendly_targets() {
        let mut b = Battle::seeded(44);
        let h = b.hero().unwrap();
        let p = Pos(-6., 1.1);
        key(&mut b, "p");
        b.input("select", Pos::default(), b.screen(p));
        tick(&mut b, 43);
        assert!(matches!(b.edit(h.id).unwrap().order,Order::Patrol(from,_) if from.dist(p)<0.01));
        tick(&mut b, 40);
        assert!(b.hero().unwrap().pos.dist(h.pos) < 0.5);
        key(&mut b, "h");
        let now = b.hero().unwrap().pos;
        b.spawn(Raider, Pos(now.0 + 2., now.1));
        tick(&mut b, 6);
        assert_eq!(b.hero().unwrap().pos, now);
        let friend = b.bodies().into_iter().find(|u| u.kind == Guard).unwrap();
        b.input("order", Pos::default(), b.screen(friend.pos));
        assert_eq!(b.edit(h.id).unwrap().order, Order::Follow(friend.id));
        key(&mut b, "m");
        b.input("select", Pos::default(), b.screen(friend.pos));
        assert!(matches!(b.edit(h.id).unwrap().order, Order::Move(_)));
    }

    #[test]
    fn counter_damage_is_symmetric_between_factions_and_does_not_change_hero_damage() {
        for (a, b) in [
            (Guard, Wraith),
            (Mystic, Crusher),
            (Breaker, Raider),
            (Raider, Mystic),
            (Wraith, Breaker),
            (Crusher, Guard),
        ] {
            assert_eq!(a.versus(b, 20), 25);
            assert_eq!(b.versus(a, 20), 16);
        }
        assert_eq!(Breaker.versus(Citadel, 20), 30);
        assert_eq!(Crusher.versus(Keep, 20), 30);
        assert_eq!(Guard.versus(Oracle, 20), 20);
        assert_eq!(Champion.versus(Wraith, 20), 20);
    }
}
