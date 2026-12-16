//! One research project at a time. The same prerequisites drive the
//! command handler, button states and explanations in the academy.
use crate::battle::{
    Battle,
    Kind::{self, *},
};
use crate::skirmish::Side;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Study {
    Forge,
    Plates,
    Engines,
    Runes,
    Wellspring,
}
use Study::*;
impl Study {
    pub const ALL: [Self; 5] = [Forge, Plates, Engines, Runes, Wellspring];
    pub fn name(self) -> &'static str {
        match self {
            Forge => "锻造",
            Plates => "列阵",
            Engines => "重构",
            Runes => "符文学",
            Wellspring => "灵泉",
        }
    }
    // Gold, timber and simulation ticks.
    pub fn cost(self) -> (i32, i32, u32) {
        match self {
            Forge => (65, 35, 200),
            Plates => (55, 35, 120),
            Engines => (90, 50, 180),
            Runes => (50, 25, 120),
            Wellspring => (80, 45, 160),
        }
    }
}

#[derive(Default, Clone)]
pub(crate) struct Academy {
    pub forge: i32,
    pub plates: bool,
    pub engines: bool,
    pub runes: bool,
    pub wellspring: bool,
    pub project: Option<(Study, u32)>,
}
impl Academy {
    pub fn finished(&self, s: Study) -> bool {
        match s {
            Forge => self.forge >= 3,
            Plates => self.plates,
            Engines => self.engines,
            Runes => self.runes,
            Wellspring => self.wellspring,
        }
    }
    fn complete(&mut self, s: Study) {
        match s {
            Forge => self.forge += 1,
            Plates => self.plates = true,
            Engines => self.engines = true,
            Runes => self.runes = true,
            Wellspring => self.wellspring = true,
        }
    }
    pub fn defense(&self, kind: Kind) -> i32 {
        if self.plates && matches!(kind, Guard | Tower | Breaker) {
            2
        } else {
            0
        }
    }
}

impl Battle {
    pub fn has_hall(&self) -> bool {
        self.has_hall_for(Side::West)
    }
    fn has_hall_for(&self, side: Side) -> bool {
        self.units()
            .any(|(_, o)| o.kind == side.unit(Hall) && o.remaining == 0)
    }
    pub fn study_block(&self, s: Study) -> Option<&'static str> {
        self.study_block_for(Side::West, s)
    }
    pub fn study_block_for(&self, side: Side, s: Study) -> Option<&'static str> {
        let faction = self.faction(side);
        if faction.academy.finished(s) {
            return Some("已完成");
        }
        if faction.academy.project.is_some() {
            return Some("研究中");
        }
        if !self.has_hall_for(side) {
            return Some("需要兵营");
        }
        match s {
            Plates if faction.academy.forge == 0 => return Some("先研究锻造"),
            Engines if !faction.academy.plates => return Some("先研究列阵"),
            Wellspring if !faction.academy.runes => return Some("先研究符文学"),
            _ => {}
        }
        let (gold, timber, _) = s.cost();
        (faction.gold < gold || faction.stock < timber).then_some("资源不足")
    }
    pub fn study_for(&mut self, side: Side, s: Study) -> Result<(), &'static str> {
        if let Some(reason) = self.study_block_for(side, s) {
            return Err(reason);
        }
        let (gold, timber, ticks) = s.cost();
        let state = self.faction_mut(side);
        state.gold -= gold;
        state.stock -= timber;
        state.academy.project = Some((s, ticks));
        Ok(())
    }
    pub fn study(&mut self, s: Study) {
        self.hint = match self.study_for(Side::West, s) {
            Ok(()) => format!("正在研究{}  ·  {} 秒", s.name(), s.cost().2 / 20),
            Err(reason) => format!("{} · {reason}", s.name()),
        };
    }
    pub fn cancel_study(&mut self) {
        if let Some((s, _)) = self.blue.academy.project.take() {
            let (gold, timber, _) = s.cost();
            self.blue.gold += gold;
            self.blue.stock += timber;
            self.hint = format!("已取消{}  ·  费用已返还", s.name());
        }
    }
    pub fn study_tick(&mut self, side: Side) {
        let Some((s, left)) = self.faction(side).academy.project else {
            return;
        };
        if !self.has_hall_for(side) {
            return;
        }
        let academy = &mut self.faction_mut(side).academy;
        if left > 1 {
            academy.project = Some((s, left - 1));
            return;
        }
        academy.project = None;
        academy.complete(s);
        if side != Side::West {
            return;
        }
        self.hint = match s {
            Forge => format!(
                "锻造 {} 级  ·  部队攻击 +{}",
                self.blue.academy.forge,
                self.blue.academy.forge * 4
            ),
            Plates => "列阵完成  ·  铁卫、破阵者和哨塔减伤 2".into(),
            Engines => "重构完成  ·  按 J 训练破阵者".into(),
            Runes => "符文学完成  ·  按 L 招募霜语者".into(),
            Wellspring => "灵泉完成  ·  两名英雄的自然回蓝加倍".into(),
        };
    }
    pub fn oracle_waiting(&self) -> bool {
        self.oracle_waiting_for(Side::West)
    }
    fn oracle_waiting_for(&self, side: Side) -> bool {
        self.units()
            .any(|(_, n)| n.queue.iter().any(|(k, _)| *k == side.unit(Oracle)))
    }
    pub fn recruit_block(&self, kind: Kind) -> Option<&'static str> {
        self.recruit_block_for(Side::West, kind)
    }
    pub fn recruit_block_for(&self, side: Side, kind: Kind) -> Option<&'static str> {
        let faction = self.faction(side);
        if kind == Kite && !self.expedition {
            return Some("需要新规则");
        }
        if matches!(kind, Ranger | Archer | Rider | Kite) {
            if !self.expanded {
                return Some("需要新规则");
            }
            if kind == Ranger {
                if !self.has_altar(side) {
                    return Some("需要祭坛");
                }
                if faction.heroes[2].revival > 0
                    || self.units().any(|(_, u)| {
                        u.kind == side.unit(Ranger)
                            || u.queue.iter().any(|(k, _)| *k == side.unit(Ranger))
                    })
                {
                    return Some("已招募");
                }
            }
            if faction.realm.tier < 2 {
                return Some("需要要塞");
            }
            if kind == Rider && faction.realm.tier < 3 {
                return Some("需要王城");
            }
        }
        if kind == Oracle {
            if faction.heroes[1].revival > 0
                || self.units().any(|(_, n)| n.kind == side.unit(Oracle))
            {
                return Some("已招募");
            }
            if self.oracle_waiting_for(side) {
                return Some("正在训练");
            }
        }
        if !matches!(kind, Worker | Ranger) && !self.has_hall_for(side) {
            return Some("需要兵营");
        }
        if kind == Oracle && !faction.academy.runes {
            return Some("需要符文学");
        }
        if kind == Mender && (self.classic || !faction.academy.runes) {
            return Some("需要符文学");
        }
        if kind == Breaker && !faction.academy.engines {
            return Some("需要重构");
        }
        if self.expanded
            && !self.units().any(|(_, u)| {
                u.kind
                    == side.unit(match kind {
                        Worker => Keep,
                        Ranger => Altar,
                        _ => Hall,
                    })
                    && u.remaining == 0
                    && u.queue.len() < 5
            })
        {
            return Some("队列已满");
        }
        if self.population_for(side) + faction.reserved() >= self.capacity_for(side) {
            return Some("人口不足");
        }
        if !faction.afford(kind) {
            return Some("资源不足");
        }
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Arm {
    Line,
    Arcane,
    Heavy,
    Structure,
    Other,
}

impl Kind {
    fn arm(self) -> Arm {
        match self.base() {
            Guard | Raider | Archer => Arm::Line,
            Mystic | Wraith | Mender => Arm::Arcane,
            Breaker | Crusher | Rider => Arm::Heavy,
            Hall | Cabin | Tower | Keep | Citadel | Spire | Altar => Arm::Structure,
            _ => Arm::Other,
        }
    }
    // Compute on launch so projectiles keep their damage if the source dies.
    pub fn versus(self, target: Kind, power: i32) -> i32 {
        use Arm::*;
        let scale = match (self.arm(), target.arm()) {
            (Heavy, Structure) => 150,
            (Line, Arcane) | (Arcane, Heavy) | (Heavy, Line) => 125,
            (Arcane, Line) | (Heavy, Arcane) | (Line, Heavy) => 80,
            _ => 100,
        };
        (power * scale + 50) / 100
    }
    pub fn matchup(self) -> &'static str {
        if self.air() {
            return "飞行  ·  可对空地";
        }
        match self.arm() {
            Arm::Line => "步兵  ·  克制术师",
            Arm::Arcane => "术师  ·  克制重装",
            Arm::Heavy => "重装  ·  克制步兵与建筑",
            _ => "",
        }
    }
}
