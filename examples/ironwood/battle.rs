use crate::frontier::{BANK, HOME, LIMIT_X, LIMIT_Z, Place, Site, channel, on_land};
use crate::{
    doctrine::Academy,
    heroes::{Hero, ROLES},
};
use crate::{routing::Route, vision::Vision};
use crate::{
    terrain,
    wilds::{Relic, Wilds},
};
use Kind::*;
use std::{
    collections::{BTreeMap, VecDeque},
    rc::Rc,
};
use xrack_runtime::scene3d::{GameWorld3D, ObjectId3D as Id, Prefab3D, Transform3D};

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pos(pub f64, pub f64);
impl Pos {
    pub fn dist(self, p: Self) -> f64 {
        (self.0 - p.0).hypot(self.1 - p.1)
    }
    pub fn clamp(self) -> Self {
        Self(
            self.0.clamp(-LIMIT_X, LIMIT_X),
            self.1.clamp(-LIMIT_Z, LIMIT_Z),
        )
    }
    pub fn transform(self) -> Transform3D {
        let mut m = Transform3D::IDENTITY.coefficients();
        m[9] = self.0;
        m[10] = terrain::elevation(self);
        m[11] = self.1;
        Transform3D::from_coefficients(m)
    }
}

#[repr(i64)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Guard,
    Worker,
    Mystic,
    Raider,
    Wraith,
    Keep,
    Citadel,
    Hall,
    Tower,
    Spire,
    Wood,
    Champion,
    Mine,
    Cabin,
    Wisp,
    Golem,
    Titan,
    Forager,
    Oracle,
    Breaker,
    Crusher,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Oracle => "霁雪 · 霜语者",
            Breaker => "破阵者",
            Crusher => "灰烬巨像",
            Guard => "铁卫",
            Worker => "工匠",
            Forager => "灰烬采集者",
            Mystic => "星术师",
            Raider => "灰烬卫士",
            Wraith => "暮影术士",
            Keep => "铁木主堡",
            Citadel => "灰烬堡垒",
            Hall => "兵营",
            Tower => "哨塔",
            Spire => "哨戒尖塔",
            Wood => "铁木林",
            Champion => "岚庭 · 守望者",
            Mine => "赤金矿场",
            Cabin => "民居",
            Wisp => "碎岩灵",
            Golem => "岩卫",
            Titan => "岩王",
        }
    }
    pub fn mobile(self) -> bool {
        self <= Wraith
            || matches!(self, Champion | Forager | Oracle | Breaker | Crusher)
            || self.neutral()
    }
    pub fn resource(self) -> bool {
        matches!(self, Wood | Mine)
    }
    pub fn enemy(self) -> bool {
        matches!(self, Raider | Wraith | Citadel | Spire | Forager | Crusher)
    }
    pub fn neutral(self) -> bool {
        matches!(self, Wisp | Golem | Titan)
    }
    pub fn hostile(self) -> bool {
        self.enemy() || self.neutral()
    }
    pub fn friendly(self) -> bool {
        !self.hostile() && !self.resource()
    }
    pub fn size(self) -> f64 {
        match self {
            Oracle => 0.91,
            Breaker | Crusher => 0.83,
            Wisp => 0.68,
            Golem => 0.84,
            Titan => 1.02,
            Champion => 0.88,
            Mine => 1.58,
            Cabin => 1.48,
            Worker | Forager => 0.60,
            Guard => 0.68,
            Mystic | Wraith => 0.69,
            Raider => 0.68,
            Keep | Citadel => 1.10,
            Hall => 1.44,
            Tower | Spire => 1.08,
            Wood => 1.6,
        }
    }
    pub fn height(self) -> f64 {
        match self {
            Keep | Citadel => 4.62,
            Tower | Spire => 3.05,
            Hall => 2.85,
            Wood => 1.7,
            Mine => 1.75,
            Cabin => 1.53,
            _ => self.size() * 2.52,
        }
    }
    pub fn radius(self) -> f64 {
        match self {
            Oracle => 0.4,
            Breaker | Crusher => 0.5,
            Wisp => 0.39,
            Golem => 0.51,
            Titan => 0.63,
            Keep | Citadel => 1.17,
            Hall | Mine => 1.05,
            Cabin => 0.74,
            Champion => 0.43,
            Tower | Spire => 0.59,
            Wood => 0.46,
            _ => 0.34,
        }
    }
    pub fn max_hp(self) -> i32 {
        match self {
            Oracle => 185,
            Breaker => 205,
            Crusher => 145,
            Wisp => 63,
            Golem => 158,
            Titan => 320,
            Keep => 600,
            Citadel => 1100,
            Champion => 245,
            Mine => 1650,
            Cabin => 155,
            Hall => 230,
            Tower => 175,
            Spire => 225,
            Guard => 130,
            Mystic => 82,
            Worker | Forager => 64,
            Wraith => 60,
            Raider => 80,
            Wood => 250,
        }
    }
    pub fn power(self) -> i32 {
        match self {
            Oracle => 24,
            Breaker => 25,
            Crusher => 16,
            Wisp => 8,
            Golem => 17,
            Titan => 29,
            Champion => 27,
            Guard => 18,
            Mystic => 16,
            Raider => 10,
            Wraith => 8,
            Tower => 22,
            Spire => 16,
            Worker => 4,
            _ => 0,
        }
    }
    pub fn reach(self) -> f64 {
        match self {
            Oracle => 4.2,
            Breaker | Crusher => 0.85,
            Mystic | Wraith => 3.6,
            Champion => 0.76,
            Golem => 0.84,
            Titan => 1.1,
            Tower | Spire => 3.9,
            _ => 0.58,
        }
    }
    // Timber, gold. Reservations and refunds always operate on the pair.
    pub fn cost(self) -> (i32, i32) {
        match self {
            Oracle => (40, 120),
            Breaker => (30, 75),
            Worker => (0, 25),
            Guard => (10, 40),
            Mystic => (20, 60),
            Tower => (45, 25),
            Hall => (60, 35),
            Cabin => (35, 10),
            _ => (0, 0),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Order {
    Idle,
    Halt,
    Hold,
    Patrol(Pos, Pos),
    Follow(Id),
    Move(Pos),
    AttackMove(Pos),
    Focus(Id),
    Harvest(Id),
    Build(Id),
    Loot(u32),
}
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) enum Motion {
    #[default]
    Rest,
    Run,
    Strike,
    Work,
}
impl Motion {
    pub fn clip(self) -> &'static str {
        match self {
            Self::Rest => "Idle",
            Self::Run => "Running_A",
            Self::Strike => "1H_Melee_Attack_Chop",
            Self::Work => "Interact",
        }
    }
}

#[derive(Clone)]
pub(crate) struct Unit {
    pub kind: Kind,
    pub hp: i32,
    pub radius: f64,
    pub yaw: f64,
    pub motion: Motion,
    pub phase: u32,
    pub order: Order,
    pub remaining: u32,
    pub cargo: i32,
    pub den: Option<(usize, Pos)>,
    last_friendly: bool,
    pub gold_cargo: bool,
    pub orders: VecDeque<Order>,
    pub rally: Option<Pos>,
    pub stun: u32,
    pub chill: u32,
    pub inspiration: u32,
    pub barrier: i32,
    pub ward_time: u32,
    pub route: Route,
    pursuit: Option<Pos>,
    pub flash: u32,
    pub queue: VecDeque<(Kind, u32)>,
    windup: Option<(Id, u32)>,
    cooldown: u32,
    working: u32,
}
impl Unit {
    fn new(k: Kind) -> Self {
        Self {
            kind: k,
            hp: k.max_hp(),
            radius: k.radius(),
            yaw: if k.enemy() { -60. } else { 45. },
            motion: Motion::Rest,
            phase: 0,
            order: Order::Idle,
            remaining: 0,
            cargo: 0,
            den: None,
            last_friendly: false,
            gold_cargo: false,
            orders: VecDeque::new(),
            rally: None,
            stun: 0,
            inspiration: 0,
            chill: 0,
            barrier: 0,
            ward_time: 0,
            route: Route::default(),
            pursuit: None,
            flash: 0,
            queue: VecDeque::new(),
            windup: None,
            cooldown: 0,
            working: 0,
        }
    }
    pub fn command(&mut self, order: Order) {
        self.orders.clear();
        self.start(order);
    }
    pub fn enqueue(&mut self, order: Order) -> bool {
        if self.orders.is_empty() && matches!(self.order, Order::Halt | Order::Idle) {
            self.command(order);
        } else if self.orders.len() < 16 {
            self.orders.push_back(order);
        } else {
            return false;
        }
        true
    }
    fn start(&mut self, order: Order) {
        self.route = Route::default();
        self.pursuit = None;
        self.order = order;
        self.windup = None;
        self.working = 0;
    }
    fn animate(&mut self, motion: Motion) {
        self.phase = if motion == self.motion {
            self.phase.wrapping_add(1)
        } else {
            0
        };
        self.motion = motion;
    }
    fn target(&self, body: Body, bodies: &[Body], vision: &Vision) -> Option<Body> {
        let known = |b: &Body| {
            !b.kind.resource()
                && (b.kind.neutral() || b.kind.enemy() != self.kind.enemy())
                && (self.kind.enemy() || vision.sees(b.pos))
        };
        match self.order {
            Order::Focus(id) => bodies.iter().find(|b| b.id == id && known(b)).copied(),
            Order::Idle | Order::Hold | Order::Patrol(..) | Order::AttackMove(_)
                if self.kind.power() > 0 && self.kind != Worker =>
            {
                bodies
                    .iter()
                    .filter(|b| {
                        body.pos.dist(b.pos)
                            <= b.radius
                                + if self.kind.mobile() && self.order != Order::Hold {
                                    3.4_f64.max(self.kind.reach())
                                } else {
                                    self.kind.reach()
                                }
                            && known(b)
                            && vision.line(body.pos, b.pos, matches!(self.kind, Tower | Spire))
                    })
                    .min_by_key(|b| (body.pos.dist(b.pos) * 100.) as i32)
                    .copied()
            }
            _ => None,
        }
    }
    fn attack(
        &mut self,
        body: Body,
        v: Body,
        hits: &mut Vec<Strike>,
        bonus: i32,
    ) -> (Motion, Option<Pos>) {
        self.yaw = facing(body.pos, v.pos);
        if body.pos.dist(v.pos) > self.kind.reach() + v.radius {
            self.windup = None;
            return (Motion::Rest, Some(v.pos));
        }
        if self.cooldown == 0 {
            match self.windup {
                Some((id, 1)) if id == v.id => {
                    hits.push(Strike {
                        target: id,
                        source: body.id,
                        damage: self.kind.versus(v.kind, self.kind.power() + bonus),
                        from: body.pos,
                        to: v.pos,
                        flight: if self.kind.reach() > 2. { 7 } else { 0 },
                        enemy: self.kind.hostile(),
                    });
                    self.cooldown = 12;
                    self.windup = None;
                }
                Some((id, n)) if id == v.id => self.windup = Some((id, n - 1)),
                _ => self.windup = Some((v.id, 5)),
            }
        } else if self.cooldown <= 7 {
            return (Motion::Rest, None);
        }
        (Motion::Strike, None)
    }
}
#[derive(Clone, Copy)]
pub(crate) struct Body {
    pub id: Id,
    pub pos: Pos,
    pub kind: Kind,
    pub radius: f64,
    pub complete: bool,
    pub stationary: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Strike {
    target: Id,
    source: Id,
    damage: i32,
    pub from: Pos,
    pub to: Pos,
    pub flight: u32,
    pub enemy: bool,
}
#[derive(Clone, Copy)]
pub(crate) struct Pulse {
    pub at: Pos,
    pub age: u32,
    pub heal: bool,
    pub frost: bool,
    pub ultimate: bool,
}

pub(crate) struct CombatText {
    pub pos: Pos,
    pub amount: i32,
    pub age: u32,
}

pub(crate) struct Fallen {
    pub pos: Pos,
    pub kind: Kind,
    pub yaw: f64,
    pub age: u32,
}

pub(crate) struct Faction {
    pub stock: i32,
    pub gold: i32,
    pub heroes: [Hero; 2],
    pub academy: Academy,
    pub vision: Vision,
}
impl Default for Faction {
    fn default() -> Self {
        Self {
            gold: 185,
            stock: 145,
            heroes: Default::default(),
            academy: Default::default(),
            vision: Default::default(),
        }
    }
}
impl Faction {
    pub fn afford(&self, kind: Kind) -> bool {
        let (wood, gold) = kind.cost();
        self.stock >= wood && self.gold >= gold
    }
    pub fn pay(&mut self, kind: Kind) -> bool {
        if !self.afford(kind) {
            return false;
        }
        let (wood, gold) = kind.cost();
        self.stock -= wood;
        self.gold -= gold;
        true
    }
    pub fn reserved(&self) -> usize {
        self.heroes.iter().filter(|h| h.revival > 0).count()
    }
}

pub(crate) struct Battle {
    pub numbers: Vec<CombatText>,
    pub fallen: Vec<Fallen>,
    pub horn: bool,
    pub blue: Faction,
    pub wilds: Wilds,
    pub commander: crate::director::Commander,
    pub training: crate::quartermaster::Training,
    pub sites: [Site; 4],
    pub next_site: usize,
    pub active: usize,
    pub page: crate::commands::Page,
    pub focus: Option<Kind>,
    pub intent: crate::commands::Intent,
    pub blast: bool,
    pub bolts: Vec<Strike>,
    pub pulses: Vec<Pulse>,
    pub groups: [Vec<Id>; 7],
    pub last_group: Option<(usize, u32)>,
    pub world: GameWorld3D<Unit>,
    templates: BTreeMap<Kind, Rc<Prefab3D<Unit>>>,
    pub picked: Vec<Id>,
    pub tick: u32,
    pub result: &'static str,
    pub hint: String,
    pub paused: bool,
    pub debug: bool,
    pub pan: Pos,
    pub zoom: f64,
    pub marker: Option<(Pos, u32)>,
    pub pending: Option<Kind>,
    pub assault: bool,
}
impl Battle {
    pub fn new() -> Self {
        use std::hash::{BuildHasher, RandomState};
        Self::seeded(RandomState::new().hash_one("ironwood"))
    }
    pub fn seeded(seed: u64) -> Self {
        let mut b = Self {
            wilds: Wilds::new(seed),
            commander: Default::default(),
            training: Default::default(),
            blue: Faction::default(),
            sites: Site::map(),
            next_site: 0,
            active: 0,
            page: Default::default(),
            focus: None,
            intent: Default::default(),
            blast: false,
            bolts: vec![],
            pulses: vec![],
            numbers: vec![],
            fallen: vec![],
            horn: false,
            groups: Default::default(),
            last_group: None,
            world: GameWorld3D::default(),
            templates: BTreeMap::new(),
            picked: vec![],
            tick: 0,
            result: "",
            hint: "按 K 学习首个技能  ·  右键移动  ·  按 2 选工匠采矿".into(),
            paused: false,
            debug: false,
            pan: Pos(-12.65, 1.88),
            zoom: 0.86,
            marker: None,
            pending: None,
            assault: false,
        };
        for (k, x, z) in [
            (Keep, -16.0, 0.4),
            (Tower, -13.8, -2.7),
            (
                Citadel,
                crate::director::STRONGHOLD.0,
                crate::director::STRONGHOLD.1,
            ),
            (Spire, 16.2, 0.5),
            (Guard, -12.4, 0.4),
            (Guard, -12.25, 2.2),
            (Mystic, -13.7, 1.75),
            (Worker, -15.8, 2.8),
            (Worker, -17.9, 2.1),
            (Champion, -10.7, 1.1),
            (Mine, -20.35, 0.0),
            (Mine, 10., -11.75),
            (Spire, 16.1, -4.3),
            (Raider, 8.4, -1.8),
            (Raider, 12.4, 1.9),
            (Wraith, 13.1, -3.6),
            (Raider, 9.6, -0.7),
            (Wraith, 11.0, -2.4),
            (Wood, -18.6, 4.2),
            (Wood, -17.3, 4.8),
            (Wood, -15.9, 4.5),
            (Wood, -18.7, -2.5),
            (Wood, -11.3, -4.8),
            (Wood, -10.1, -4.3),
            (Wood, 8.9, 3.9),
            (Wood, 10.2, 3.6),
            (Wood, 16.5, 2.2),
            (Wood, 17.8, 1.5),
            (Wood, -20.0, 3.9),
            (Wood, -19.3, 5.3),
            (Wood, -21.9, -3.9),
            (Wood, -19.4, -3.1),
            (Wood, -17.9, -3.8),
            (Wood, -16.7, -4.3),
            (Wood, -9.7, -5.5),
            (Wood, -8.9, -4.4),
            (Wood, -9.0, -3.3),
            (Wood, -7.9, -3.0),
            (Wood, 6.6, 2.9),
            (Wood, 7.8, 3.2),
            (Wood, 8.4, 5.1),
            (Wood, 6.85, 4.4),
            (Wood, -22.5, 3.9),
            (Wood, -22.8, 2.7),
            (Wood, -22.7, 1.6),
            (Wood, -22.4, 0.3),
            (Wood, -22.6, -1.1),
            (Wood, -21.7, -2.),
            (Wood, -9.1, 6.),
            (Wood, -7.8, 6.3),
            (Wood, 11.5, 4.5),
            (Wood, 12.5, 5.5),
            (Wood, 12.5, -6.),
            (Wood, 13.6, -5.5),
            (Raider, 6.25, -10.2),
            (Wraith, 8.1, -9.35),
            (Raider, 7.6, 10.2),
            (Raider, 10., 11.45),
            (Wood, -9.4, -12.4),
            (Wood, -10.5, -12.75),
            (Wood, -9.9, -11.5),
            (Wood, -4.8, -9.),
            (Wood, -5.6, -8.6),
            (Wood, -4.6, -7.9),
            (Wood, -6.3, 12.4),
            (Wood, -5., 12.),
            (Wood, -6.8, 13.4),
            (Wood, -11.3, 10.3),
            (Wood, -11.8, 9.3),
            (Wood, -12.3, 10.6),
            (Wood, 6.5, -13.75),
            (Wood, 7.4, -13.3),
            (Wood, 8.5, -13.5),
            (Wood, 11.8, -10.),
            (Wood, 12.05, -11.3),
            (Wood, 12.85, -10.6),
            (Wood, 6.4, 8.3),
            (Wood, 7.5, 8.),
            (Wood, 7.1, 7.),
            (Wood, 10.8, 12.6),
            (Wood, 11.7, 12.),
            (Wood, 11.8, 13.15),
        ] {
            let id = b.spawn(k, Pos(x, z));
            if k == Champion {
                b.picked.push(id);
            }
        }
        // Leave the three bridge approaches open, with denser stands
        // around the outer clearings. These trees are harvestable.
        for (x, z) in [
            (-15., -12.4),
            (-19.6, -8.7),
            (-21.6, -13.2),
            (-4.2, -14.3),
            (-16.9, 11.4),
            (-21., 8.9),
            (-12.6, 14.1),
            (-3.6, 14.2),
            (4.1, -5.4),
            (16.1, -13.),
            (20.9, -9.4),
            (22., 6.7),
            (17., 10.),
            (12.8, 14.),
            (5.3, 14.),
            (-4.2, 5.3),
        ] {
            for (dx, dz) in [
                (0., 0.),
                (-1.03, 0.35),
                (0.94, 0.4),
                (-0.6, -0.9),
                (0.56, -1.16),
            ] {
                b.spawn(Wood, Pos(x + dx, z + dz));
            }
        }
        b.start_economy();
        b.populate();
        b.explore(&b.bodies());
        b
    }
    pub fn spawn(&mut self, kind: Kind, pos: Pos) -> Id {
        let template = self
            .templates
            .entry(kind)
            .or_insert_with(|| Rc::new(Prefab3D::new(Unit::new(kind))));
        let id = self.world.spawn(template.clone());
        if let Some(n) = self.world.get_mut(id) {
            n.set_local(Some(pos.transform()));
        }
        id
    }
    pub fn bodies(&self) -> Vec<Body> {
        self.world
            .iter()
            .map(|(id, o)| {
                let p = o.local().origin();
                let u = o.component();
                Body {
                    id,
                    pos: Pos(p.x, p.z),
                    kind: u.kind,
                    radius: u.radius,
                    complete: u.remaining == 0,
                    stationary: !u.kind.mobile()
                        || matches!(u.order, Order::Idle | Order::Halt | Order::Hold),
                }
            })
            .collect()
    }
    pub fn edit(&mut self, id: Id) -> Option<&mut Unit> {
        Some(self.world.get_mut(id)?.edit())
    }
    pub fn population(&self) -> usize {
        self.world
            .iter()
            .map(|(_, o)| {
                let u = o.component();
                usize::from(u.kind.friendly() && u.kind.mobile()) + u.queue.len()
            })
            .sum()
    }
    pub fn capacity(&self) -> usize {
        (9 + 5 * self
            .world
            .iter()
            .filter(|(_, o)| o.component().kind == Cabin && o.component().remaining == 0)
            .count())
        .min(24)
    }
    pub fn level(&self) -> u32 {
        self.profile().level()
    }
    pub fn afford(&self, k: Kind) -> bool {
        self.blue.afford(k)
    }
    fn pay(&mut self, k: Kind) -> bool {
        if self.blue.pay(k) {
            return true;
        }
        let (wood, gold) = k.cost();
        self.hint = format!("{}需要 {} 木材、{} 赤金", k.name(), wood, gold);
        false
    }
    pub fn train(&mut self, kind: Kind) {
        let source = if kind == Worker { Keep } else { Hall };
        if let Some(reason) = self.recruit_block(kind) {
            self.hint = format!("{}  ·  {reason}", kind.name());
            return;
        }
        let site = self
            .world
            .iter()
            .filter(|(_, o)| o.component().kind == source && o.component().remaining == 0)
            .min_by_key(|(id, o)| (!self.picked.contains(id), o.component().queue.len()))
            .map(|(id, _)| id);
        let Some(id) = site else {
            self.hint = "需要先建成兵营".into();
            return;
        };
        if !self.pay(kind) {
            return;
        }
        if let Some(u) = self.edit(id) {
            u.queue.push_back((kind, 80));
        }
        self.hint = format!(
            "{}正在训练{}，选中建筑后右键设置集结点",
            source.name(),
            kind.name()
        );
    }
    pub fn cancel_training(&mut self) {
        let focus = self.focused();
        let id = self.picked.iter().copied().find(|id| {
            self.world.get(*id).is_some_and(|o| {
                Some(o.component().kind) == focus && !o.component().queue.is_empty()
            })
        });
        if let Some((k, _)) = id.and_then(|key| self.edit(key)?.queue.pop_back()) {
            let (w, g) = k.cost();
            self.blue.stock += w;
            self.blue.gold += g;
            self.hint = format!("已取消{}训练，返还 {} 木材、{} 赤金", k.name(), w, g);
        } else {
            self.hint = "先选中正在训练单位的建筑".into();
        }
    }
    pub fn clear_site(&self, kind: Kind, pos: Pos) -> bool {
        self.blue.vision.sees(pos)
            && terrain::flat(pos, kind.radius())
            && self
                .wilds
                .camps
                .iter()
                .all(|c| c.pos.dist(pos) > kind.radius() + 1.65)
            && self
                .wilds
                .drops
                .iter()
                .all(|d| d.pos.dist(pos) > kind.radius() + 0.25)
            && pos.0.abs() <= LIMIT_X - kind.radius()
            && pos.1.abs() <= LIMIT_Z - kind.radius()
            && (pos.0 - channel(pos.1)).abs() >= BANK + kind.radius() + 0.8
            && self
                .sites
                .iter()
                .all(|site| site.pos.dist(pos) > 2.2 + kind.radius())
            && self
                .bodies()
                .iter()
                .all(|b| b.pos.dist(pos) >= kind.radius() + b.radius + 0.12)
    }
    pub fn build_error(&self, kind: Kind, pos: Pos) -> Option<&'static str> {
        if !self.blue.vision.sees(pos) {
            Some("需要己方视野")
        } else if !terrain::flat(pos, kind.radius()) {
            Some("坡度过大")
        } else if !self.clear_site(kind, pos) {
            Some("避开河道、营地、资源和单位")
        } else if !self.afford(kind) {
            Some("资源不足")
        } else if !self.world.iter().any(|(_, n)| n.component().kind == Worker) {
            Some("需要工匠")
        } else {
            None
        }
    }
    pub fn build(&mut self, kind: Kind, pos: Pos) {
        if let Some(message) = self.build_error(kind, pos) {
            self.hint = message.into();
            return;
        }
        let Some(worker) = self
            .bodies()
            .into_iter()
            .filter(|b| b.kind == Worker)
            .min_by_key(|b| {
                (
                    !self.picked.contains(&b.id),
                    matches!(
                        self.world.get(b.id).map(|o| o.component().order),
                        Some(Order::Build(_))
                    ),
                    (pos.dist(b.pos) * 100.) as i32,
                )
            })
        else {
            self.hint = "选中主堡后按 W 招募工匠".into();
            return;
        };
        if !self.pay(kind) {
            return;
        }
        let site = self.spawn(kind, pos);
        if let Some(u) = self.edit(site) {
            u.remaining = 100;
            u.hp = 25;
        }
        if let Some(w) = self.edit(worker.id) {
            w.command(Order::Build(site));
        }
        self.pending = None;
        self.hint = format!("正在修建{}，选工匠右键工地可协助建造", kind.name());
    }

    fn execute(&mut self, u: &mut Unit, body: Body, bodies: &[Body]) -> (Motion, Option<Pos>) {
        u.windup = None;
        match u.order {
            Order::Follow(id) => {
                if let Some(leader) = bodies.iter().find(|v| v.id == id) {
                    if body.pos.dist(leader.pos) > leader.radius + u.radius + 0.82 {
                        return (Motion::Rest, Some(leader.pos));
                    }
                    if !u.orders.is_empty() {
                        u.order = Order::Idle;
                    }
                } else {
                    u.order = Order::Idle;
                }
            }
            Order::Loot(id) => {
                if self.pickup(id, body) {
                    u.order = Order::Idle;
                } else {
                    return (
                        Motion::Rest,
                        self.wilds.drops.iter().find(|d| d.id == id).map(|d| d.pos),
                    );
                }
            }
            Order::Move(p) | Order::AttackMove(p) | Order::Patrol(_, p) => {
                if body.pos.dist(p) < 0.16
                    || bodies.iter().any(|b| {
                        b.stationary
                            && b.id != body.id
                            && p.dist(b.pos) < b.radius + body.radius
                            && body.pos.dist(b.pos) < b.radius + body.radius + 0.14
                    })
                {
                    u.order = match u.order {
                        Order::Patrol(start, end)
                            if u.orders.is_empty() && start.dist(end) > 0.3 =>
                        {
                            Order::Patrol(end, start)
                        }
                        _ => Order::Idle,
                    };
                } else {
                    return (Motion::Rest, Some(p));
                }
            }
            Order::Focus(_) => {
                u.order = if let Some(p) = u.pursuit {
                    Order::AttackMove(p)
                } else {
                    Order::Idle
                };
            }
            Order::Harvest(id) | Order::Build(id) => {
                let red = u.kind == Forager;
                let depot = if red { Citadel } else { Keep };
                let deposit = matches!(u.order, Order::Harvest(_)) && u.cargo > 0;
                let dst = bodies
                    .iter()
                    .find(|b| if deposit { b.kind == depot } else { b.id == id });
                if let Some(v) = dst {
                    let (pos, radius) = self
                        .sites
                        .iter()
                        .find(|s| {
                            deposit
                                && !red
                                && s.place == Place::Outpost
                                && s.claimed()
                                && s.pos.dist(body.pos) < v.pos.dist(body.pos)
                        })
                        .map_or((v.pos, v.radius), |s| (s.pos, 0.9));
                    u.yaw = facing(body.pos, pos);
                    if body.pos.dist(pos) > radius + u.radius + 0.22 {
                        return (Motion::Rest, Some(pos));
                    }
                    if deposit {
                        let treasury = match (red, u.gold_cargo) {
                            (true, true) => &mut self.commander.gold,
                            (true, false) => &mut self.commander.timber,
                            (false, true) => &mut self.blue.gold,
                            (false, false) => &mut self.blue.stock,
                        };
                        *treasury += u.cargo;
                        u.cargo = 0;
                    } else if matches!(u.order, Order::Harvest(_)) {
                        u.working += 1;
                        if u.working >= 24 {
                            if let Some(tree) = self.edit(id) {
                                u.gold_cargo = tree.kind == Mine;
                                u.cargo = tree.hp.clamp(0, if u.gold_cargo { 20 } else { 15 });
                                tree.hp -= u.cargo;
                            }
                            u.working = 0;
                        }
                    } else if let Some(site) = self.edit(id) {
                        if site.remaining > 0 {
                            site.remaining -= 1;
                            let hp = site.kind.max_hp() - 25;
                            let left = site.remaining as i32;
                            site.hp += hp * (left + 1) / 100 - hp * left / 100;
                        }
                        if site.remaining == 0 {
                            u.order = Order::Idle;
                            self.hint = "建筑已完工".into();
                        }
                    }
                    return (Motion::Work, None);
                } else {
                    u.order = Order::Idle;
                }
            }
            _ => {}
        }
        (Motion::Rest, None)
    }

    pub fn spell_error(&self, at: Pos) -> Option<&'static str> {
        let Some(hero) = self.hero() else {
            return Some("英雄正在复苏");
        };
        if at.dist(hero.pos) > 6. {
            Some("超出 6 格射程")
        } else if !self.blue.vision.sees(at) || !self.blue.vision.line(hero.pos, at, false) {
            Some("视线受阻")
        } else {
            None
        }
    }
    pub fn ultimate(&mut self) {
        let Some(hero) = self.hero() else {
            return;
        };
        if self.paused
            || !self.profile().ultimate
            || self.profile().mana < 60
            || self.profile().cooldowns[2] > 0
        {
            return;
        }
        self.blue.heroes[self.active].mana -= 60;
        self.blue.heroes[self.active].cooldowns[2] = 900;
        let frost = hero.kind == Oracle;
        for b in self.bodies() {
            if b.pos.dist(hero.pos) > 4.8 || !b.kind.mobile() {
                continue;
            }
            if frost
                && b.kind.hostile()
                && self.blue.vision.sees(b.pos)
                && self.blue.vision.line(hero.pos, b.pos, false)
            {
                if let Some(unit) = self.edit(b.id) {
                    unit.hp -= 85;
                    unit.stun = 60;
                    unit.windup = None;
                    unit.last_friendly = true;
                    unit.flash = 4;
                }
                self.numbers.push(CombatText {
                    pos: b.pos,
                    amount: -85,
                    age: 0,
                });
            } else if !frost
                && b.kind.friendly()
                && let Some(unit) = self.edit(b.id)
            {
                unit.inspiration = 200;
            }
        }
        self.pulses.push(Pulse {
            at: hero.pos,
            age: 0,
            heal: !frost,
            frost,
            ultimate: true,
        });
        self.hint = self.skill_meta(3).2.into();
        self.retire();
    }
    pub fn cast(&mut self, at: Pos, heal: bool) {
        let Some(hero) = self.hero() else {
            self.hint = "英雄正在复苏".into();
            self.blast = false;
            return;
        };
        let slot = usize::from(heal);
        if self.profile().rank(slot) == 0 {
            self.hint = "按 K 学习英雄技能".into();
            return;
        }
        let cost = self.spell_cost(heal);
        let frost = self.active_kind() == Oracle;
        if self.paused || self.profile().mana < cost || self.profile().cooldowns[slot] > 0 {
            self.hint = "请检查暂停状态、法力和技能冷却".into();
            self.blast = false;
            return;
        }
        let at = if heal { hero.pos } else { at };
        if !heal && let Some(reason) = self.spell_error(at) {
            self.hint = format!("{}  ·  {reason}", self.spell_name(false));
            return;
        }
        self.blast = false;
        let h = &mut self.blue.heroes[self.active];
        h.mana -= cost;
        h.cooldowns[slot] = match (frost, heal) {
            (false, false) => 180,
            (false, true) => 300,
            (true, false) => 220,
            (true, true) => 280,
        };
        let level = h.level() as i32;
        let magic =
            20 * h.count(Relic::Ember) as i32 + 16 * i32::from(h.ranks[0].saturating_sub(1));
        let restoration = 45 + level * 10 + i32::from(h.ranks[1].saturating_sub(1)) * 18;
        self.pulses.push(Pulse {
            at,
            age: 0,
            heal,
            frost,
            ultimate: false,
        });
        for b in self.bodies() {
            if b.pos.dist(at) > if heal { 3.6 } else { 2.4 } || !b.kind.mobile() {
                continue;
            }
            if !heal
                && (!self.blue.vision.sees(b.pos) || !self.blue.vision.line(hero.pos, b.pos, false))
            {
                continue;
            }
            if let Some(u) = self.edit(b.id) {
                let before = u.hp;
                if heal && u.kind.friendly() {
                    if frost {
                        u.barrier = u.barrier.max(restoration);
                        u.ward_time = 120;
                    } else {
                        u.hp = (u.hp + restoration).min(u.kind.max_hp());
                    }
                } else if !heal && u.kind.hostile() {
                    if frost {
                        u.hp -= 30 + level * 10 + magic;
                        u.chill = 80;
                    } else {
                        u.hp -= 42 + level * 12 + magic;
                        u.stun = 22;
                    }
                    u.last_friendly = true;
                    u.windup = None;
                    u.flash = 4;
                }
                let amount = u.hp - before;
                if amount < 0
                    && let Some((index, _)) = u.den
                {
                    self.wilds.camps[index].quarry = Some(hero.id);
                }
                if amount != 0 && self.blue.vision.sees(b.pos) {
                    self.numbers.push(CombatText {
                        pos: b.pos,
                        amount,
                        age: 0,
                    });
                }
            }
        }
        self.hint = match (frost, heal) {
            (false, true) => "春潮 · 附近部队恢复生命",
            (false, false) => "星落 · 区域受击，敌军短暂眩晕",
            (true, true) => "星幕 · 附近友军获得 6 秒护盾",
            (true, false) => "霜环 · 区域伤害，移动减速 4 秒",
        }
        .into();
        self.retire();
    }
    pub fn shields(&self) -> usize {
        self.world
            .iter()
            .filter(|(_, n)| n.component().kind == Spire)
            .count()
    }
    fn retire(&mut self) {
        let dead: Vec<_> = self
            .bodies()
            .into_iter()
            .filter(|b| self.world.get(b.id).is_some_and(|n| n.component().hp <= 0))
            .collect();
        for b in dead {
            let Some(unit) = self.world.get(b.id).map(|n| n.component()) else {
                continue;
            };
            let den = unit.den;
            let credited = unit.last_friendly;
            if b.kind.mobile() && self.blue.vision.sees(b.pos) {
                self.fallen.push(Fallen {
                    pos: b.pos,
                    kind: b.kind,
                    yaw: unit.yaw,
                    age: 0,
                });
            }
            self.world.despawn(b.id);
            let selected = self.picked.contains(&b.id);
            self.picked.retain(|key| *key != b.id);
            if selected
                && !self.picked.iter().any(|id| {
                    self.world
                        .get(*id)
                        .is_some_and(|node| Some(node.component().kind) == self.focus)
                })
            {
                self.refresh_selection();
            }
            for group in &mut self.groups {
                group.retain(|key| *key != b.id);
            }
            match b.kind {
                Champion | Oracle => {
                    if let Some(i) = b.kind.hero_index() {
                        self.blue.heroes[i].revival = 400;
                        if self.active == i {
                            self.blast = false;
                            self.training.selling = false;
                        }
                    }
                    self.hint = format!("{}将在 20 秒后复苏", b.kind.name());
                }
                Citadel => self.result = "暮岭大捷",
                Keep => self.result = "主堡陷落",
                Raider | Wraith | Spire | Wisp | Golem | Titan | Forager | Crusher if credited => {
                    self.blue.gold += match b.kind {
                        Spire => 50,
                        Wisp => 10,
                        Golem => 22,
                        Titan => 50,
                        _ => 12,
                    };
                    let points = match b.kind {
                        Spire | Golem | Crusher => 60,
                        Titan => 90,
                        Wisp => 25,
                        _ => 30,
                    };
                    self.grant_experience(b, points);
                    if b.kind == Spire {
                        self.hint = format!("尖塔失守，敌堡剩余 {} 层护盾", self.shields());
                    }
                }
                _ => {}
            }
            if let Some((i, _)) = den {
                self.camp_loss(i);
            }
        }
    }
    // One cycle takes three minutes. Visibility and lighting follow the
    // same clock on the host, during playback and for spectators.
    pub fn night(&self) -> f64 {
        let second = f64::from(self.tick % 3600) / 20.;
        ((second - 60.) / 20.)
            .min((150. - second) / 20.)
            .clamp(0., 1.)
    }
    pub fn step(&mut self) {
        if self.paused || !self.result.is_empty() {
            return;
        }
        self.tick += 1;
        self.horn = false;
        self.fallen.retain_mut(|fall| {
            fall.age += 1;
            fall.age < 18
        });
        for (i, kind) in ROLES.into_iter().enumerate() {
            let h = &mut self.blue.heroes[i];
            for cd in &mut h.cooldowns {
                *cd = cd.saturating_sub(1);
            }
            if self
                .tick
                .is_multiple_of(if self.blue.academy.wellspring { 4 } else { 8 })
            {
                h.mana = (h.mana + 1).min(100);
            }
            if h.revival > 0 {
                h.revival -= 1;
                if h.revival == 0 {
                    h.mana = 100;
                    self.spawn(kind, free_point(HOME, 1.9, &self.bodies()));
                    self.hint = format!("{}已复苏 · 按 F{} 定位", kind.name(), i + 1);
                }
            }
        }
        self.numbers.retain_mut(|note| {
            note.age += 1;
            note.age < 16
        });
        self.pulses.retain_mut(|fx| {
            fx.age += 1;
            fx.age < 14
        });
        self.study_tick();
        self.command_enemy();
        let mut bodies = self.bodies();
        self.alert_camps(&bodies);
        let mut hits = std::mem::take(&mut self.bolts);
        for bolt in &mut hits {
            bolt.flight = bolt.flight.saturating_sub(1);
            if let Some(b) = bodies.iter().find(|b| b.id == bolt.target) {
                bolt.to = b.pos;
            }
        }
        let mut recruits = vec![];
        for i in 0..bodies.len() {
            let body = bodies[i];
            let Some(n) = self.world.get(body.id) else {
                continue;
            };
            if body.kind.resource() {
                continue;
            }
            let mut u = n.component().clone();
            u.flash = u.flash.saturating_sub(1);
            u.inspiration = u.inspiration.saturating_sub(1);
            u.chill = u.chill.saturating_sub(1);
            u.ward_time = u.ward_time.saturating_sub(1);
            if u.ward_time == 0 {
                u.barrier = 0;
            }
            u.cooldown = u.cooldown.saturating_sub(1);
            if !body.complete || u.hp <= 0 || u.stun > 0 {
                u.stun = u.stun.saturating_sub(1);
                u.animate(Motion::Rest);
                if let Some(node) = self.world.get_mut(body.id) {
                    *node.edit() = u;
                }
                continue;
            }
            if matches!(u.order, Order::Idle | Order::Hold | Order::Halt)
                && let Some(next) = u.orders.pop_front()
            {
                u.start(next);
            }
            if let Some((kind, delay)) = u.queue.front_mut() {
                *delay -= 1;
                if *delay == 0 {
                    recruits.push((*kind, body.pos, body.radius + 0.6, u.rally));
                    u.queue.pop_front();
                }
            }
            let mut next = body.pos;
            let profile = u.kind.hero_index().map(|i| &self.blue.heroes[i]);
            if let Some(h) = profile
                && self.tick.is_multiple_of(20)
            {
                u.hp = (u.hp + 6 * h.count(Relic::Heart) as i32).min(u.kind.max_hp());
            }
            let (mut motion, goal) = if let Some((index, home)) = u.den {
                let camp = self.wilds.camps[index];
                if let Some(&target) = bodies.iter().find(|b| {
                    Some(b.id) == camp.quarry
                        && b.pos.dist(camp.pos) <= 5.8
                        && self.blue.vision.line(body.pos, b.pos, false)
                }) {
                    u.attack(body, target, &mut hits, 0)
                } else {
                    u.windup = None;
                    if self.tick.is_multiple_of(20) {
                        u.hp = (u.hp + 12).min(u.kind.max_hp());
                    }
                    (Motion::Rest, (body.pos.dist(home) > 0.18).then_some(home))
                }
            } else if let Some(target) = u.target(body, &bodies, &self.blue.vision) {
                u.pursuit = Some(target.pos);
                let bonus = if u.kind.enemy() {
                    (self.tick / 1400).min(12) as i32
                } else if u.kind.mobile() {
                    self.blue.academy.forge * 4
                        + profile.map_or(0, Hero::bonus)
                        + if u.inspiration > 0 { 12 } else { 0 }
                } else {
                    0
                };
                // Shared sight is enough to pursue. The attacker still needs
                // its own clear shot, including during the strike wind-up.
                if matches!(u.order, Order::Focus(_))
                    && !self.blue.vision.line(body.pos, target.pos, false)
                {
                    u.windup = None;
                    (Motion::Rest, Some(target.pos))
                } else {
                    u.attack(body, target, &mut hits, bonus)
                }
            } else {
                self.execute(&mut u, body, &bodies)
            };
            if let Some(dest) = goal.filter(|_| u.kind.mobile()) {
                let base = if u.kind.neutral() {
                    0.085
                } else if matches!(u.kind, Breaker | Crusher) {
                    0.078
                } else if u.kind.enemy() {
                    0.079
                } else if let Some(i) = u.kind.hero_index() {
                    0.115 * (1. + 0.15 * self.blue.heroes[i].count(Relic::Boots) as f64)
                } else {
                    0.115
                };
                let rise = (terrain::elevation(dest) - terrain::elevation(body.pos)).max(0.);
                let speed = (if u.chill > 0 { base * 0.5 } else { base })
                    / (1. + 0.35 * (rise / body.pos.dist(dest).max(0.1)).min(1.));
                next = u.route.advance(body, dest, speed, &bodies);
                if next != body.pos {
                    u.yaw = facing(body.pos, next);
                    motion = Motion::Run;
                }
            }
            u.animate(motion);
            if let Some(node) = self.world.get_mut(body.id) {
                *node.edit() = u;
                if next != body.pos {
                    node.set_local(Some(next.transform()));
                    bodies[i].pos = next;
                }
            }
        }
        for (kind, origin, radius, rally) in recruits {
            let pos = free_point(origin, radius, &self.bodies());
            let id = self.spawn(kind, pos);
            if kind == Oracle {
                self.hint = "霜语者加入战团 · 按 F2 选中".into();
            }
            if let Some(p) = rally
                && let Some(u) = self.edit(id)
            {
                u.command(Order::Move(p));
            }
        }
        let shields = self.shields();
        let mut impacts = BTreeMap::new();
        for hit in hits {
            if hit.flight > 0 {
                self.bolts.push(hit);
                continue;
            }
            let Some(node) = self.world.get(hit.target) else {
                continue;
            };
            let kind = node.component().kind;
            let armor = self.blue.academy.defense(kind)
                + kind.hero_index().map_or(0, |i| self.blue.heroes[i].armor());
            if let Some(target) = self.edit(hit.target) {
                let raw = if kind == Citadel {
                    hit.damage / (1 + shields as i32 * 2)
                } else {
                    hit.damage - armor
                };
                let absorbed = target.barrier.min(raw.max(1));
                target.barrier -= absorbed;
                let damage = raw.max(1) - absorbed;
                target.flash = 3;
                if damage == 0 {
                    continue;
                }
                if target.hp <= 0 {
                    continue;
                }
                target.last_friendly = !hit.enemy;
                target.hp -= damage;
                let (_, amount) = impacts.entry(hit.target).or_insert((hit.to, 0));
                *amount -= damage;
                if let Some((index, _)) = target.den {
                    self.wilds.camps[index].quarry = Some(hit.source);
                }
            }
        }
        for (_, (pos, amount)) in impacts {
            if self.blue.vision.sees(pos) {
                self.numbers.push(CombatText {
                    pos,
                    amount,
                    age: 0,
                });
            }
        }
        self.retire();
        self.explore(&self.bodies());
    }
}

fn facing(a: Pos, b: Pos) -> f64 {
    (b.0 - a.0).atan2(b.1 - a.1).to_degrees()
}

fn free_point(p: Pos, r: f64, bodies: &[Body]) -> Pos {
    (0..24)
        .map(|i| {
            let a = f64::from(i) * 0.78;
            Pos(p.0 + a.cos() * r, p.1 + a.sin() * r).clamp()
        })
        .find(|q| on_land(*q, 0.43) && bodies.iter().all(|b| q.dist(b.pos) > b.radius + 0.35))
        .unwrap_or(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tick(b: &mut Battle, n: usize) {
        for _ in 0..n {
            b.step();
        }
    }
    fn first(b: &Battle, k: Kind) -> Body {
        b.bodies().into_iter().find(|v| v.kind == k).unwrap()
    }
    fn click(b: &mut Battle, code: &str, p: Pos) {
        let at = b.screen(p);
        b.input(code, at, at);
    }
    #[test]
    fn manual_retreat_cancels_a_pending_hit_and_halt_disables_auto_acquisition() {
        let mut b = Battle::new();
        let guard = first(&b, Guard);
        // Isolate the attack from friendly guards, the mystic and the tower.
        for other in b
            .bodies()
            .into_iter()
            .filter(|v| v.id != guard.id && v.kind.friendly() && v.kind != Keep)
        {
            b.world.despawn(other.id);
        }
        b.picked = vec![guard.id];
        let p = Pos(guard.pos.0 + 0.84, guard.pos.1);
        let raider = b.spawn(Raider, p);
        b.edit(raider).unwrap().command(Order::Halt);
        click(&mut b, "order", p);
        tick(&mut b, 4);
        assert!(b.edit(guard.id).unwrap().windup.is_some());
        click(&mut b, "order", Pos(-14., -1.));
        tick(&mut b, 6);
        assert!(first(&b, Guard).pos.0 < guard.pos.0);
        click(&mut b, "s", p);
        let halted = first(&b, Guard).pos;
        tick(&mut b, 14);
        assert_eq!(first(&b, Guard).pos, halted);
        assert_eq!(b.edit(raider).unwrap().hp, Raider.max_hp());
    }
    #[test]
    fn deliver_build_queue_and_reset() {
        let mut b = Battle::new();
        click(&mut b, "2", Pos::default());
        let grove = first(&b, Wood).pos;
        click(&mut b, "order", grove);
        tick(&mut b, 145);
        assert!(b.blue.stock > 145, "{}", b.blue.stock);
        let site = Pos(-11.3, 3.9);
        click(&mut b, "b", site);
        click(&mut b, "b", site);
        click(&mut b, "select", site);
        tick(&mut b, 210);
        assert!(first(&b, Hall).complete);
        b.train(Guard);
        b.train(Mystic);
        assert_eq!(b.population(), 8);
        tick(&mut b, 121);
        assert_eq!(b.bodies().iter().filter(|v| v.kind == Guard).count(), 3);
        let old = b.world.get(first(&b, Hall).id).unwrap().scope.token();
        click(&mut b, "restart", site);
        assert!(!old.is_alive());
        assert_eq!(b.blue.stock, 145);
    }
    #[test]
    fn a_company_can_finish_and_the_clock_freezes() {
        let mut b = Battle::new();
        let grove = first(&b, Wood).pos;
        let mine = first(&b, Mine).pos;
        let workers: Vec<_> = b
            .bodies()
            .into_iter()
            .filter(|v| v.kind == Worker)
            .collect();
        for (w, point) in workers.iter().zip([grove, mine]) {
            click(&mut b, "select", w.pos);
            click(&mut b, "order", point);
        }
        for (key, site) in [("b", Pos(-11.3, 4.2)), ("f", Pos(-14.1, 4.3))] {
            click(&mut b, "b", site);
            click(&mut b, key, site);
            click(&mut b, "select", site);
            tick(&mut b, 175);
            click(&mut b, "order", mine);
        }
        assert!(first(&b, Hall).complete && first(&b, Cabin).complete);
        let hall = first(&b, Hall).pos;
        click(&mut b, "select", hall);
        for _ in 0..15 {
            if b.population() >= 13 {
                break;
            }
            click(&mut b, "q", mine);
            tick(&mut b, 90);
        }
        click(&mut b, "1", mine);
        assert!(b.picked.len() >= 7);
        b.learn(1);
        let east = Pos(17., -2.);
        click(&mut b, "a", east);
        click(&mut b, "select", east);
        for _ in 0..120 {
            if !b.result.is_empty() {
                break;
            }
            if let Some(hero) = b.hero() {
                if b.blue.heroes[0].cooldowns[1] == 0 {
                    click(&mut b, "w", hero.pos);
                }
                if b.blue.heroes[0].cooldowns[0] == 0
                    && let Some(v) = b
                        .bodies()
                        .into_iter()
                        .find(|v| v.kind.enemy() && v.kind.mobile() && v.pos.dist(hero.pos) < 5.)
                {
                    if b.profile().rank(0) == 0 {
                        b.learn(0);
                    }
                    if b.profile().rank(0) == 0 {
                        tick(&mut b, 20);
                        continue;
                    }
                    click(&mut b, "q", v.pos);
                    click(&mut b, "select", v.pos);
                }
            }
            tick(&mut b, 20);
        }
        assert_eq!(b.result, "暮岭大捷");
        let t = b.tick;
        b.step();
        assert_eq!(t, b.tick);
    }
    #[test]
    fn miner_income_training_reservations_and_rally_point() {
        let mut b = Battle::new();
        let worker = first(&b, Worker);
        let mine = first(&b, Mine);
        b.picked = vec![worker.id];
        click(&mut b, "order", mine.pos);
        let initial = b.blue.gold;
        tick(&mut b, 190);
        assert!(b.blue.gold > initial);
        let keep = first(&b, Keep);
        b.picked = vec![keep.id];
        let goal = Pos(-13.5, -0.7);
        click(&mut b, "order", goal);
        let gold = b.blue.gold;
        for _ in 0..5 {
            click(&mut b, "w", goal);
        }
        assert_eq!(b.population(), b.capacity());
        assert_eq!(b.blue.gold, gold - 75);
        click(&mut b, "x", goal);
        assert_eq!(b.blue.gold, gold - 50);
        tick(&mut b, 80);
        let newest = b
            .bodies()
            .into_iter()
            .rev()
            .find(|v| v.kind == Worker)
            .unwrap();
        let Order::Move(p) = b.edit(newest.id).unwrap().order else {
            panic!("missing rally order")
        };
        assert!(p.dist(goal) < 0.001);
    }
    #[test]
    fn scouts_reveal_hidden_units_and_fog_preserves_only_the_chart() {
        let mut b = Battle::new();
        let target = first(&b, Raider);
        let hero = first(&b, Champion);
        assert!(!b.blue.vision.sees(target.pos));
        click(&mut b, "order", target.pos);
        assert!(matches!(b.edit(hero.id).unwrap().order, Order::Move(_)));
        b.world
            .get_mut(hero.id)
            .unwrap()
            .set_local(Some(Pos(7., -1.).transform()));
        b.step();
        assert!(b.blue.vision.sees(target.pos));
        click(&mut b, "order", target.pos);
        assert!(matches!(b.edit(hero.id).unwrap().order, Order::Focus(_)));
        b.world
            .get_mut(hero.id)
            .unwrap()
            .set_local(Some(hero.pos.transform()));
        b.step();
        assert!(!b.blue.vision.sees(target.pos));
        assert!(b.blue.vision.explored(target.pos));
        b.step();
        assert!(!matches!(b.edit(hero.id).unwrap().order, Order::Focus(_)));
    }
    #[test]
    fn hero_spells_respect_range_and_cooldown_and_preserve_level_after_revival() {
        let mut b = Battle::new();
        let hero = first(&b, Champion);
        b.blue.heroes[0].ranks[0] = 1;
        b.cast(Pos(12., 0.), false);
        assert_eq!(b.blue.heroes[0].mana, 100);
        for i in 0..3 {
            let id = b.spawn(Raider, Pos(hero.pos.0 + 1., hero.pos.1 + i as f64 * 0.4));
            b.edit(id).unwrap().hp = 20;
        }
        b.cast(hero.pos, false);
        assert_eq!(b.level(), 2);
        assert_eq!(b.blue.heroes[0].mana, 100);
        b.cast(hero.pos, false);
        assert_eq!(b.blue.heroes[0].mana, 100);
        b.edit(hero.id).unwrap().hp = 60;
        b.blue.heroes[0].ranks[1] = 1;
        b.cast(hero.pos, true);
        assert_eq!(b.blue.heroes[0].mana, 60);
        assert_eq!(b.edit(hero.id).unwrap().hp, 125);
        b.edit(hero.id).unwrap().hp = 0;
        b.step();
        assert_eq!(b.blue.heroes[0].revival, 400);
        assert!(b.hero().is_none());
        tick(&mut b, 400);
        assert_ne!(b.hero().unwrap().id, hero.id);
        assert_eq!(b.level(), 2);
    }
    #[test]
    fn groups_queue_and_route_past_an_obstacle() {
        let mut b = Battle::new();
        let hero = first(&b, Champion);
        b.spawn(Cabin, Pos(-8.8, 1.1));
        click(&mut b, "save3", hero.pos);
        click(&mut b, "2", hero.pos);
        click(&mut b, "3", hero.pos);
        assert_eq!(b.picked, vec![hero.id]);
        let waypoint = Pos(-6.7, 1.1);
        click(&mut b, "order", waypoint);
        click(&mut b, "append", hero.pos);
        let mut crossed = false;
        for _ in 0..130 {
            b.step();
            let point = b.hero().unwrap().pos;
            assert!(point.dist(Pos(-8.8, 1.1)) >= Cabin.radius() + Champion.radius() - 0.001);
            crossed |= point.dist(waypoint) < 0.2;
        }
        assert!(crossed);
        assert!(b.hero().unwrap().pos.dist(hero.pos) < 0.2);
        click(&mut b, "order", waypoint);
        click(&mut b, "append", hero.pos);
        click(&mut b, "s", hero.pos);
        assert!(b.edit(hero.id).unwrap().orders.is_empty());
    }

    #[test]
    fn waves_can_end_an_undefended_match() {
        let mut b = Battle::new();
        tick(&mut b, 6000);
        assert_eq!(b.result, "主堡陷落");
    }
}
