use crate::frontier::{BANK, HOME, LIMIT_X, LIMIT_Z, Place, Site, channel, on_land};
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
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Guard => "铁卫",
            Worker => "工匠",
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
        self <= Wraith || self == Champion || self.neutral()
    }
    pub fn resource(self) -> bool {
        matches!(self, Wood | Mine)
    }
    pub fn enemy(self) -> bool {
        matches!(self, Raider | Wraith | Citadel | Spire)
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
            Wisp => 0.68,
            Golem => 0.84,
            Titan => 1.02,
            Champion => 0.88,
            Mine => 1.58,
            Cabin => 1.48,
            Worker => 0.60,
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
            Worker => 64,
            Wraith => 60,
            Raider => 80,
            Wood => 250,
        }
    }
    pub fn power(self) -> i32 {
        match self {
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
    fn reach(self) -> f64 {
        match self {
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
    route: Route,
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
            Order::Idle | Order::AttackMove(_) if self.kind.power() > 0 && self.kind != Worker => {
                bodies
                    .iter()
                    .filter(|b| {
                        body.pos.dist(b.pos)
                            <= b.radius
                                + if self.kind.mobile() {
                                    3.4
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
                        damage: self.kind.power() + bonus,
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
}

pub(crate) struct CombatText {
    pub pos: Pos,
    pub amount: i32,
    pub age: u32,
}

pub(crate) struct Battle {
    pub numbers: Vec<CombatText>,
    pub gold: i32,
    pub vision: Vision,
    pub wilds: Wilds,
    pub sites: [Site; 4],
    pub next_site: usize,
    pub mana: u32,
    pub experience: u32,
    pub cooldowns: [u32; 2],
    pub revival: u32,
    pub blast: bool,
    pub bolts: Vec<Strike>,
    pub pulses: Vec<Pulse>,
    pub groups: [Vec<Id>; 7],
    pub tier: i32,
    pub research: u32,
    pub world: GameWorld3D<Unit>,
    templates: BTreeMap<Kind, Rc<Prefab3D<Unit>>>,
    pub picked: Vec<Id>,
    pub tick: u32,
    pub stock: i32,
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
            gold: 185,
            vision: Vision::default(),
            sites: Site::map(),
            next_site: 0,
            mana: 100,
            experience: 0,
            cooldowns: [0; 2],
            revival: 0,
            blast: false,
            bolts: vec![],
            pulses: vec![],
            numbers: vec![],
            groups: Default::default(),
            tier: 0,
            research: 0,
            world: GameWorld3D::default(),
            templates: BTreeMap::new(),
            picked: vec![],
            tick: 0,
            stock: 145,
            result: "",
            hint: "右键小地图问号派英雄探路  ·  按 2 选工匠，右键采矿或伐木".into(),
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
            (Citadel, 19.4, -2.6),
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
                    stationary: !u.kind.mobile() || matches!(u.order, Order::Idle | Order::Halt),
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
        (1 + self.experience / 90).min(5)
    }
    pub fn hero(&self) -> Option<Body> {
        self.bodies().into_iter().find(|b| b.kind == Champion)
    }
    pub fn afford(&self, k: Kind) -> bool {
        let (wood, gold) = k.cost();
        self.stock >= wood && self.gold >= gold
    }
    fn pay(&mut self, k: Kind) -> bool {
        let (wood, gold) = k.cost();
        if !self.afford(k) {
            self.hint = format!("{}需要 {} 木材、{} 赤金", k.name(), wood, gold);
            return false;
        }
        self.stock -= wood;
        self.gold -= gold;
        true
    }
    pub fn train(&mut self, kind: Kind) {
        let source = if kind == Worker { Keep } else { Hall };
        if self.population() + usize::from(self.revival > 0) >= self.capacity() {
            self.hint = "人口不足，按 F 建造民居（每座增加 5 人）".into();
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
        let id = self.picked.iter().copied().find(|id| {
            self.world
                .get(*id)
                .is_some_and(|o| !o.component().queue.is_empty())
        });
        if let Some((k, _)) = id.and_then(|key| self.edit(key)?.queue.pop_back()) {
            let (w, g) = k.cost();
            self.stock += w;
            self.gold += g;
            self.hint = format!("已取消{}训练，返还 {} 木材、{} 赤金", k.name(), w, g);
        } else {
            self.hint = "先选中正在训练单位的建筑".into();
        }
    }
    pub fn research(&mut self) {
        if self.tier >= 3 || self.research > 0 {
            self.hint = "锻造已满级或正在研究".into();
            return;
        }
        if !self.bodies().iter().any(|b| b.kind == Hall && b.complete) {
            self.hint = "需要先建成兵营".into();
            return;
        }
        if self.stock < 35 || self.gold < 65 {
            self.hint = "需要 35 木材、65 赤金".into();
            return;
        }
        self.stock -= 35;
        self.gold -= 65;
        self.research = 200;
        self.hint = "锻造研究中，完成后部队攻击力提高 4 点".into();
    }
    pub fn clear_site(&self, kind: Kind, pos: Pos) -> bool {
        self.vision.sees(pos)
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
    pub fn build(&mut self, kind: Kind, pos: Pos) {
        if !self.clear_site(kind, pos) {
            self.hint = "请选择视野内的空地，避开单位和资源点".into();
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
            self.hint = "按 W 招募工匠".into();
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
            Order::Loot(id) => {
                if self.pickup(id, body.pos) {
                    u.order = Order::Idle;
                } else {
                    return (
                        Motion::Rest,
                        self.wilds.drops.iter().find(|d| d.id == id).map(|d| d.pos),
                    );
                }
            }
            Order::Move(p) | Order::AttackMove(p) => {
                if body.pos.dist(p) < 0.16
                    || bodies.iter().any(|b| {
                        b.stationary
                            && b.id != body.id
                            && p.dist(b.pos) < b.radius + body.radius
                            && body.pos.dist(b.pos) < b.radius + body.radius + 0.14
                    })
                {
                    u.order = Order::Idle;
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
                let deposit = matches!(u.order, Order::Harvest(_)) && u.cargo > 0;
                let dst = bodies
                    .iter()
                    .find(|b| if deposit { b.kind == Keep } else { b.id == id });
                if let Some(v) = dst {
                    let (pos, radius) = self
                        .sites
                        .iter()
                        .find(|s| {
                            deposit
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
                        if u.gold_cargo {
                            self.gold += u.cargo;
                        } else {
                            self.stock += u.cargo;
                        }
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

    pub fn cast(&mut self, at: Pos, heal: bool) {
        let Some(hero) = self.hero() else {
            self.hint = "守望者正在复苏".into();
            self.blast = false;
            return;
        };
        let slot = usize::from(heal);
        let cost = if heal { 40 } else { 30 };
        if self.paused || self.mana < cost || self.cooldowns[slot] > 0 {
            self.hint = "请检查暂停状态、法力和技能冷却".into();
            self.blast = false;
            return;
        }
        let at = if heal { hero.pos } else { at };
        if at.dist(hero.pos) > 6. || !self.vision.sees(at) || !self.vision.line(hero.pos, at, false)
        {
            self.hint = "星落只能施放在英雄 6 格内的可见区域".into();
            return;
        }
        self.blast = false;
        self.mana -= cost;
        self.cooldowns[slot] = if heal { 300 } else { 180 };
        let level = self.level() as i32;
        let magic = self.wilds.count(Relic::Ember) as i32 * 20;
        self.pulses.push(Pulse { at, age: 0, heal });
        for b in self.bodies() {
            if b.pos.dist(at) > if heal { 3.6 } else { 2.4 } || !b.kind.mobile() {
                continue;
            }
            if !heal && (!self.vision.sees(b.pos) || !self.vision.line(hero.pos, b.pos, false)) {
                continue;
            }
            if let Some(u) = self.edit(b.id) {
                let before = u.hp;
                if heal && u.kind.friendly() {
                    u.hp = (u.hp + 45 + level * 10).min(u.kind.max_hp());
                } else if !heal && u.kind.hostile() {
                    u.hp -= 42 + level * 12 + magic;
                    u.last_friendly = true;
                    u.stun = 22;
                    u.windup = None;
                    u.flash = 4;
                }
                let amount = u.hp - before;
                if amount < 0
                    && let Some((index, _)) = u.den
                {
                    self.wilds.camps[index].quarry = Some(hero.id);
                }
                if amount != 0 && self.vision.sees(b.pos) {
                    self.numbers.push(CombatText {
                        pos: b.pos,
                        amount,
                        age: 0,
                    });
                }
            }
        }
        self.hint = if heal {
            "春潮 · 附近部队恢复生命"
        } else {
            "星落 · 区域受击，敌军短暂眩晕"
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
        let hero = self.hero();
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
            self.world.despawn(b.id);
            self.picked.retain(|key| *key != b.id);
            for group in &mut self.groups {
                group.retain(|key| *key != b.id);
            }
            match b.kind {
                Champion => {
                    self.revival = 400;
                    self.blast = false;
                    self.hint = "守望者将在 20 秒后于主堡复苏".into();
                }
                Citadel => self.result = "暮岭大捷",
                Keep => self.result = "主堡陷落",
                Raider | Wraith | Spire | Wisp | Golem | Titan if credited => {
                    self.gold += match b.kind {
                        Spire => 50,
                        Wisp => 10,
                        Golem => 22,
                        Titan => 50,
                        _ => 12,
                    };
                    if let Some(hero) = hero.filter(|h| h.pos.dist(b.pos) <= 7.) {
                        let before = self.level();
                        self.experience += match b.kind {
                            Spire | Golem => 60,
                            Titan => 90,
                            Wisp => 25,
                            _ => 30,
                        };
                        if self.level() > before {
                            self.mana = 100;
                            if let Some(u) = self.edit(hero.id) {
                                u.hp = (u.hp + 60).min(Champion.max_hp());
                            }
                            self.hint = format!(
                                "守望者提升至 {} 级 · 回满法力，攻击与技能增强",
                                self.level()
                            );
                        }
                    }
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
    pub fn step(&mut self) {
        if self.paused || !self.result.is_empty() {
            return;
        }
        self.tick += 1;
        for cd in &mut self.cooldowns {
            *cd = cd.saturating_sub(1);
        }
        if self.tick.is_multiple_of(8) {
            self.mana = (self.mana + 1).min(100);
        }
        self.numbers.retain_mut(|note| {
            note.age += 1;
            note.age < 16
        });
        self.pulses.retain_mut(|fx| {
            fx.age += 1;
            fx.age < 14
        });
        if self.research > 0 {
            self.research -= 1;
            if self.research == 0 {
                self.tier += 1;
                self.hint = format!("锻造 {} 级 · 部队攻击力增加 {}", self.tier, self.tier * 4);
            }
        }
        if self.revival > 0 {
            self.revival -= 1;
            if self.revival == 0 {
                self.spawn(Champion, free_point(HOME, 1.9, &self.bodies()));
                self.mana = 100;
                self.hint = "守望者已复苏，按 F1 切换至英雄".into();
            }
        }
        if self.tick.is_multiple_of(700) {
            let wave = self.tick / 700;
            let alive = self
                .world
                .iter()
                .filter(|(_, o)| o.component().kind.enemy() && o.component().kind.mobile())
                .count();
            for i in 0..(3 + wave).min(9).min(32usize.saturating_sub(alive) as u32) {
                let id = self.spawn(
                    if i % 3 == 1 { Wraith } else { Raider },
                    Pos(17.6 + (i % 5) as f64 * 0.88, -1. + (i / 5) as f64 * 0.86),
                );
                if let Some(u) = self.edit(id) {
                    // Spread the front rank across the deck, with a second
                    // waypoint on the far bank before turning toward the keep.
                    let lane = [10., 0., -10.][(wave % 3) as usize];
                    let z = lane + (f64::from(i % 3) - 1.) * 0.86;
                    u.command(Order::AttackMove(Pos(2.4, z)));
                    u.enqueue(Order::AttackMove(Pos(-2.4, z)));
                    u.enqueue(Order::AttackMove(HOME));
                }
            }
            self.hint = format!(
                "第 {} 波灰烬军团正沿{}逼近",
                wave,
                ["南桥", "中桥", "北桥"][(wave % 3) as usize]
            );
        }
        let mut bodies = self.bodies();
        self.alert_camps(&bodies);
        let mut hits = std::mem::take(&mut self.bolts);
        for bolt in &mut hits {
            bolt.flight = bolt.flight.saturating_sub(1);
            if let Some(b) = bodies.iter().find(|b| b.id == bolt.target) {
                bolt.to = b.pos;
            }
        }
        let level = self.level() as i32;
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
            u.cooldown = u.cooldown.saturating_sub(1);
            if !body.complete || u.hp <= 0 || u.stun > 0 {
                u.stun = u.stun.saturating_sub(1);
                u.animate(Motion::Rest);
                if let Some(node) = self.world.get_mut(body.id) {
                    *node.edit() = u;
                }
                continue;
            }
            if matches!(u.order, Order::Idle)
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
            if u.kind == Champion && self.tick.is_multiple_of(20) {
                u.hp = (u.hp + 6 * self.wilds.count(Relic::Heart) as i32).min(Champion.max_hp());
            }
            let (mut motion, goal) = if let Some((index, home)) = u.den {
                let camp = self.wilds.camps[index];
                if let Some(&target) = bodies.iter().find(|b| {
                    Some(b.id) == camp.quarry
                        && b.pos.dist(camp.pos) <= 5.8
                        && self.vision.line(body.pos, b.pos, false)
                }) {
                    u.attack(body, target, &mut hits, 0)
                } else {
                    u.windup = None;
                    if self.tick.is_multiple_of(20) {
                        u.hp = (u.hp + 12).min(u.kind.max_hp());
                    }
                    (Motion::Rest, (body.pos.dist(home) > 0.18).then_some(home))
                }
            } else if let Some(target) = u.target(body, &bodies, &self.vision) {
                u.pursuit = Some(target.pos);
                let bonus = if u.kind.enemy() {
                    (self.tick / 1400).min(12) as i32
                } else if u.kind.mobile() {
                    self.tier * 4
                        + if u.kind == Champion {
                            (level - 1) * 6 + self.wilds.attack()
                        } else {
                            0
                        }
                } else {
                    0
                };
                // Shared sight is enough to pursue. The attacker still needs
                // its own clear shot, including during the strike wind-up.
                if matches!(u.order, Order::Focus(_))
                    && !self.vision.line(body.pos, target.pos, false)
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
                } else if u.kind.enemy() {
                    0.079
                } else if u.kind == Champion {
                    0.115 * (1. + 0.15 * self.wilds.count(Relic::Boots) as f64)
                } else {
                    0.115
                };
                let rise = (terrain::elevation(dest) - terrain::elevation(body.pos)).max(0.);
                let speed = base / (1. + 0.35 * (rise / body.pos.dist(dest).max(0.1)).min(1.));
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
            let armor = self.wilds.count(Relic::Hide) as i32 * 3;
            if let Some(target) = self.edit(hit.target) {
                let damage = if target.kind == Citadel {
                    hit.damage / (1 + shields as i32 * 2)
                } else if target.kind == Champion {
                    hit.damage - armor
                } else {
                    hit.damage
                };
                if target.hp <= 0 {
                    continue;
                }
                target.last_friendly = !hit.enemy;
                target.hp -= damage.max(1);
                target.flash = 3;
                let (_, amount) = impacts.entry(hit.target).or_insert((hit.to, 0));
                *amount -= damage.max(1);
                if let Some((index, _)) = target.den {
                    self.wilds.camps[index].quarry = Some(hit.source);
                }
            }
        }
        for (_, (pos, amount)) in impacts {
            if self.vision.sees(pos) {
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
        assert!(b.stock > 145, "{}", b.stock);
        let site = Pos(-11.3, 3.9);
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
        click(&mut b, "r", site);
        assert!(!old.is_alive());
        assert_eq!(b.stock, 145);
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
            click(&mut b, key, site);
            click(&mut b, "select", site);
            tick(&mut b, 175);
            click(&mut b, "order", mine);
        }
        assert!(first(&b, Hall).complete && first(&b, Cabin).complete);
        for _ in 0..15 {
            if b.population() >= 13 {
                break;
            }
            click(&mut b, "q", mine);
            tick(&mut b, 90);
        }
        click(&mut b, "1", mine);
        assert!(b.picked.len() >= 7);
        let east = Pos(17., -2.);
        click(&mut b, "a", east);
        click(&mut b, "select", east);
        for _ in 0..120 {
            if !b.result.is_empty() {
                break;
            }
            if let Some(hero) = b.hero() {
                if b.cooldowns[1] == 0 {
                    click(&mut b, "d", hero.pos);
                }
                if b.cooldowns[0] == 0
                    && let Some(v) = b
                        .bodies()
                        .into_iter()
                        .find(|v| v.kind.enemy() && v.kind.mobile() && v.pos.dist(hero.pos) < 5.)
                {
                    click(&mut b, "e", v.pos);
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
        let initial = b.gold;
        tick(&mut b, 190);
        assert!(b.gold > initial);
        let keep = first(&b, Keep);
        b.picked = vec![keep.id];
        let goal = Pos(-13.5, -0.7);
        click(&mut b, "order", goal);
        let gold = b.gold;
        for _ in 0..5 {
            click(&mut b, "w", goal);
        }
        assert_eq!(b.population(), b.capacity());
        assert_eq!(b.gold, gold - 75);
        click(&mut b, "x", goal);
        assert_eq!(b.gold, gold - 50);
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
        assert!(!b.vision.sees(target.pos));
        click(&mut b, "order", target.pos);
        assert!(matches!(b.edit(hero.id).unwrap().order, Order::Move(_)));
        b.world
            .get_mut(hero.id)
            .unwrap()
            .set_local(Some(Pos(7., -1.).transform()));
        b.step();
        assert!(b.vision.sees(target.pos));
        click(&mut b, "order", target.pos);
        assert!(matches!(b.edit(hero.id).unwrap().order, Order::Focus(_)));
        b.world
            .get_mut(hero.id)
            .unwrap()
            .set_local(Some(hero.pos.transform()));
        b.step();
        assert!(!b.vision.sees(target.pos));
        assert!(b.vision.explored(target.pos));
        b.step();
        assert!(!matches!(b.edit(hero.id).unwrap().order, Order::Focus(_)));
    }
    #[test]
    fn hero_spells_respect_range_and_cooldown_and_preserve_level_after_revival() {
        let mut b = Battle::new();
        let hero = first(&b, Champion);
        b.cast(Pos(12., 0.), false);
        assert_eq!(b.mana, 100);
        for i in 0..3 {
            let id = b.spawn(Raider, Pos(hero.pos.0 + 1., hero.pos.1 + i as f64 * 0.4));
            b.edit(id).unwrap().hp = 20;
        }
        b.cast(hero.pos, false);
        assert_eq!(b.level(), 2);
        assert_eq!(b.mana, 100);
        b.cast(hero.pos, false);
        assert_eq!(b.mana, 100);
        b.edit(hero.id).unwrap().hp = 60;
        b.cast(hero.pos, true);
        assert_eq!(b.mana, 60);
        assert_eq!(b.edit(hero.id).unwrap().hp, 125);
        b.edit(hero.id).unwrap().hp = 0;
        b.step();
        assert_eq!(b.revival, 400);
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
