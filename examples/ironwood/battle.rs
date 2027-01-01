use crate::frontier::{LIMIT_X, LIMIT_Z, Place, Site};
use crate::heroes::{Hero, ROLES};
use crate::skirmish::{Arena, Bot, Faction, Side};
use crate::{routing::Route, vision::Vision};
use crate::{
    terrain,
    wilds::{Relic, Wilds},
};
use Kind::*;
use std::collections::{BTreeMap, VecDeque};
use xrack_ecs::{Component, Entity as Id, Read, Schedule, Stage, System, SystemSet, World, Write};
use xrack_game::AnimationState;
use xrack_game::gameplay::Lifetime;
use xrack_runtime::scene3d::Transform3D;

#[derive(Component, xrack_ecs::Reflect, Default, Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pos(
    #[inspect(name = "x", label = "X", read_only)] pub f64,
    #[inspect(name = "z", label = "Z", read_only)] pub f64,
);
struct TargetIndex {
    grid: xrack_game::spatial::SpatialGrid<usize>,
    max_radius: f64,
}
impl TargetIndex {
    fn new(bodies: &[Body]) -> Self {
        let mut grid = xrack_game::spatial::SpatialGrid::new(5.);
        let mut max_radius = 0_f64;
        for (i, b) in bodies.iter().enumerate() {
            grid.set(i, [b.pos.0, b.pos.1]);
            max_radius = max_radius.max(b.radius);
        }
        Self { grid, max_radius }
    }
}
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
    pub fn transform(self, ground: &terrain::Ground) -> Transform3D {
        let mut m = Transform3D::IDENTITY.coefficients();
        m[9] = self.0;
        m[10] = ground.height(self);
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
    EastHall,
    EastCabin,
    Marshal,
    Seer,
    Mender,
    RedMender,
    Altar,
    EastAltar,
    Ranger,
    Huntress,
    Archer,
    Bowman,
    Rider,
    Reaver,
    Kite,
    EastKite,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kite => "Sky sentinel",
            EastKite => "Enemy sentinel",
            Altar => "Star altar",
            EastAltar => "East altar",
            Ranger => "Starfeather · Ranger",
            Huntress => "East Ranger",
            Archer => "Wind archer",
            Bowman => "East archer",
            Rider => "Molten knight",
            Reaver => "East knight",
            Mender => "Grove healer",
            RedMender => "Dusk healer",
            Oracle => "Snowlight · Frostcaller",
            Breaker => "Linebreaker",
            Crusher => "Ash Colossus",
            EastHall => "East barracks",
            EastCabin => "East house",
            Marshal => "East Warden",
            Seer => "East Frostcaller",
            Guard => "Iron Guard",
            Worker => "Worker",
            Forager => "Ash gatherer",
            Mystic => "Astromancer",
            Raider => "Ash Guard",
            Wraith => "Dusk mage",
            Keep => "Ironwood keep",
            Citadel => "Ash Fortress",
            Hall => "Barracks",
            Tower => "Tower",
            Spire => "Watch spire",
            Wood => "Ironwood Forest",
            Champion => "Gale Court · Warden",
            Mine => "Gold mine",
            Cabin => "House",
            Wisp => "Rock spirit",
            Golem => "Stone Guard",
            Titan => "Stone King",
        }
    }
    pub fn mobile(self) -> bool {
        self <= Wraith
            || matches!(
                self,
                Champion
                    | Forager
                    | Oracle
                    | Breaker
                    | Crusher
                    | Marshal
                    | Seer
                    | Mender
                    | RedMender
                    | Ranger
                    | Huntress
                    | Archer
                    | Bowman
                    | Rider
                    | Reaver
                    | Kite
                    | EastKite
            )
            || self.neutral()
    }
    pub fn resource(self) -> bool {
        matches!(self, Wood | Mine)
    }
    pub fn enemy(self) -> bool {
        self.base() != self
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
        match self.base() {
            Kite | EastKite => 0.97,
            Altar | EastAltar => 1.34,
            Ranger | Huntress => 0.91,
            Archer | Bowman => 0.66,
            Rider | Reaver => 0.85,
            Mender | RedMender => 0.74,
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
            EastHall | EastCabin | Marshal | Seer => unreachable!(),
        }
    }
    pub fn height(self) -> f64 {
        match self.base() {
            Kite => 0.58,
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
        match self.base() {
            Kite => 0.46,
            Altar => 1.02,
            Ranger => 0.41,
            Rider => 0.51,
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
        match self.base() {
            Kite | EastKite => 114,
            Altar | EastAltar => 320,
            Ranger | Huntress => 210,
            Archer | Bowman => 95,
            Rider | Reaver => 180,
            Mender | RedMender => 96,
            Oracle => 185,
            Breaker => 205,
            Wisp => 63,
            Golem => 158,
            Titan => 320,
            Keep => 600,
            Champion => 245,
            Mine => 1650,
            Cabin => 155,
            Hall => 230,
            Tower => 175,
            Guard => 130,
            Mystic => 82,
            Worker | Forager => 64,
            Wood => 250,
            Citadel | Spire | Crusher | Wraith | Raider | EastHall | EastCabin | Marshal | Seer => {
                unreachable!()
            }
        }
    }
    pub fn power(self) -> i32 {
        match self.base() {
            Kite => 15,
            Altar => 17,
            Ranger => 26,
            Archer => 19,
            Rider => 24,
            Mender => 8,
            Oracle => 24,
            Breaker => 25,
            Crusher => 16,
            Wisp => 8,
            Golem => 17,
            Titan => 29,
            Champion => 27,
            Guard => 18,
            Mystic => 16,
            Tower => 22,
            Worker => 4,
            _ => 0,
        }
    }
    pub fn reach(self) -> f64 {
        match self.base() {
            Kite => 3.8,
            Altar => 4.5,
            Ranger => 4.8,
            Archer => 4.4,
            Rider => 0.85,
            Mender => 3.1,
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
        match self.base() {
            Kite => (40, 85),
            Altar => (45, 70),
            Ranger => (55, 140),
            Archer => (15, 50),
            Rider => (35, 85),
            Mender => (25, 65),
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

#[derive(Component, Default, Clone, xrack_ecs::Reflect)]
pub(crate) struct Status {
    #[inspect(read_only, label = "Hit")]
    pub took_damage: bool,
    #[inspect(read_only, label = "Wounded")]
    pub wounded: bool,
    #[inspect(skip)]
    pub rescue: u32,
    #[inspect(skip)]
    pub pressure: u32,
    #[inspect(skip)]
    pub rest: u32,
    #[inspect(skip)]
    pub root: u32,
    #[inspect(skip)]
    pub vines: Option<(Side, i32)>,
    #[inspect(skip)]
    pub buffs: xrack_game::gameplay::Effects<crate::tactics::Buff>,
    #[inspect(skip)]
    pub tactic_cd: u32,
    #[inspect(read_only, label = "Manual")]
    pub manual: bool,
    #[inspect(skip)]
    pub recall: Option<(usize, u32)>,
    #[inspect(min = 0, max = 600, label = "Stun ticks")]
    pub stun: u32,
    #[inspect(min = 0, max = 600, label = "Chill ticks")]
    pub chill: u32,
    #[inspect(min = 0, max = 600, label = "Inspire ticks")]
    pub inspiration: u32,
    #[inspect(min = 0, max = 2000, label = "Barrier")]
    pub barrier: i32,
    #[inspect(skip)]
    pub ward_time: u32,
    #[inspect(skip)]
    pub flash: u32,
    #[inspect(read_only, label = "Cooldown")]
    cooldown: u32,
    #[inspect(read_only, label = "Stopped")]
    stopped: bool,
}

// A producer completes training before movement. Exit clearance must still
// use the positions after movement, in building creation order.
#[derive(Clone, Copy)]
struct Recruit {
    site: Id,
    kind: Kind,
    origin: Pos,
    radius: f64,
    rally: Option<Order>,
}

// The host advances two stages of one validated plan around the game-specific
// economy and AI. A stun with one tick left still prevents this tick's action.
fn simulation_schedule() -> Schedule {
    let mut schedule = Schedule::new();
    schedule
        .configure_set(SystemSet::new("timers", Stage::PreUpdate))
        .configure_set(SystemSet::new("retirement", Stage::PreUpdate).after("timers"))
        .system(
            "lifetimes",
            &[],
            Lifetime::system()
                .in_set("timers")
                .run_if(|world| world.query::<Lifetime>().next().is_some()),
        )
        .system(
            "expire_units",
            &[],
            System::on::<xrack_game::gameplay::Expired>(|_, event, out| {
                let id = event.0;
                out.defer(move |world| {
                    if let Some(unit) = world.get_mut::<Unit>(id) {
                        unit.hp = 0;
                    }
                });
            })
            .in_set("retirement"),
        )
        .par_each::<(Write<Status>, Write<Unit>)>("effects", &[], |_, (mut s, mut u), _| {
            s.buffs.advance(1, |_| {});
            s.tactic_cd = s.tactic_cd.saturating_sub(1);
            s.rescue = s.rescue.saturating_sub(1);
            s.pressure = s.pressure.saturating_sub(1);
            s.rest = s.rest.saturating_sub(1);
            if s.root > 0
                && s.root % 20 == 1
                && let Some((attacker, damage)) = s.vines
                && u.hp > 0
            {
                s.hurt(&mut u, damage, false, true);
                u.last_hit = Some(attacker);
                s.flash = 4;
            }
            s.root = s.root.saturating_sub(1);
            if s.root == 0 {
                s.vines = None;
            }
            s.flash = s.flash.saturating_sub(1);
            s.inspiration = s.inspiration.saturating_sub(1);
            s.chill = s.chill.saturating_sub(1);
            s.ward_time = s.ward_time.saturating_sub(1);
            if s.ward_time == 0 {
                s.barrier = 0;
            }
            s.cooldown = s.cooldown.saturating_sub(1);
            s.stopped = s.stun > 0;
            s.stun = s.stun.saturating_sub(1);
        })
        .par_each::<(Write<Unit>, Read<Status>)>("orders", &["effects"], |_, (mut u, s), _| {
            if !s.stopped
                && u.remaining == 0
                && u.hp > 0
                && matches!(u.order, Order::Idle | Order::Hold | Order::Halt)
                && !u.orders.is_empty()
                && let Some(next) = u.orders.pop_front()
            {
                u.start(next);
            }
        })
        .par_each::<(Write<Route>, Write<Unit>)>(
            "routes",
            &["orders"],
            |_, (mut route, mut unit), _| {
                if unit.reset_route {
                    unit.reset_route = false;
                    *route = Route::default();
                }
            },
        )
        .par_each::<(Write<Unit>, Read<Status>, Read<Pos>)>(
            "training",
            &["effects"],
            |site, (mut u, s, &origin), out| {
                if u.remaining > 0 || u.hp <= 0 || s.stopped || u.queue.is_empty() {
                    return;
                }
                if let Some((_, delay)) = u.queue.front_mut() {
                    *delay -= 1;
                    if *delay == 0
                        && let Some((kind, _)) = u.queue.pop_front()
                    {
                        out.send(Recruit {
                            site,
                            kind,
                            origin,
                            radius: u.radius + 0.6,
                            rally: u.rally,
                        });
                    }
                }
            },
        );
    schedule
}

#[derive(Component, Clone, xrack_ecs::Reflect)]
pub(crate) struct Unit {
    #[inspect(skip)]
    pub kind: Kind,
    #[inspect(read_only, label = "Health")]
    pub hp: i32,
    #[inspect(read_only, label = "Radius")]
    pub radius: f64,
    #[inspect(read_only, label = "Facing")]
    pub yaw: f64,
    #[inspect(skip)]
    pub order: Order,
    #[inspect(read_only, label = "Build ticks")]
    pub remaining: u32,
    #[inspect(read_only, label = "Cargo")]
    pub cargo: i32,
    #[inspect(skip)]
    pub den: Option<(usize, Pos)>,
    #[inspect(skip)]
    pub last_hit: Option<Side>,
    #[inspect(read_only, label = "Gold cargo")]
    pub gold_cargo: bool,
    #[inspect(skip)]
    pub orders: VecDeque<Order>,
    #[inspect(skip)]
    pub rally: Option<Order>,
    #[inspect(skip)]
    pub reset_route: bool,
    #[inspect(skip)]
    pursuit: Option<Pos>,
    #[inspect(skip)]
    pub queue: VecDeque<(Kind, u32)>,
    #[inspect(skip)]
    windup: Option<(Id, u32)>,
    #[inspect(skip)]
    working: u32,
}
impl Default for Unit {
    fn default() -> Self {
        Self::new(Guard)
    }
}

pub(crate) fn register_debug(
    registry: &mut xrack_ecs::Registry,
) -> Result<(), xrack_ecs::EditError> {
    registry.register::<Unit>("Actor")?;
    registry.register::<Pos>("Position")?;
    registry.register::<Status>("Status")?;
    registry.register_method::<Unit, (), i64>("Actor", "restore", &[], |unit, ()| {
        if unit.hp <= 0 || unit.remaining != 0 {
            return Err(xrack_ecs::EditError::InvalidValue);
        }
        unit.hp = unit.kind.max_hp();
        Ok(i64::from(unit.hp))
    })?;
    registry.register_event::<Unit, Recruit, (i64,)>("Actor", "recruited", &["health"], |e| {
        Some((e.site, (i64::from(e.kind.max_hp()),)))
    })
}
impl Unit {
    fn new(k: Kind) -> Self {
        Self {
            kind: k,
            hp: k.max_hp(),
            radius: k.radius(),
            yaw: if k.enemy() { -60. } else { 45. },
            order: Order::Idle,
            remaining: 0,
            cargo: 0,
            den: None,
            last_hit: None,
            gold_cargo: false,
            orders: VecDeque::new(),
            rally: None,
            reset_route: false,
            pursuit: None,
            queue: VecDeque::new(),
            windup: None,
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
        self.reset_route = self.kind.mobile();
        self.pursuit = None;
        self.order = order;
        self.windup = None;
        self.working = 0;
    }
    fn target(
        &self,
        body: Body,
        bodies: &[Body],
        vision: &Vision,
        expanded: bool,
        index: &TargetIndex,
    ) -> Option<Body> {
        let known = |b: &Body| {
            !b.kind.resource()
                && self.kind.can_hit(b.kind)
                && (b.kind.neutral() || b.kind.enemy() != self.kind.enemy())
                && vision.sees(b.pos)
        };
        match self.order {
            Order::Focus(id) => bodies.iter().find(|b| b.id == id && known(b)).copied(),
            Order::Idle | Order::Hold | Order::Patrol(..) | Order::AttackMove(_)
                if self.kind.power() > 0 && self.kind.base() != Worker =>
            {
                let reach = if self.kind.mobile() && self.order != Order::Hold {
                    3.4_f64.max(self.kind.reach())
                } else {
                    self.contact_reach(expanded)
                };
                let margin = reach + index.max_radius + 1e-7;
                let center = [body.pos.0, body.pos.1];
                let prefer_armies = expanded && !self.kind.mobile();
                let raised =
                    self.kind.air() || matches!(self.kind, Tower | Spire | Altar | EastAltar);
                // Buckets can change order as units move. Break even a
                // quantized-distance tie by the original body order, just as
                // the ordered query did, without sorting every neighborhood.
                let mut best = None;
                index.grid.visit(
                    center.map(|v| v - margin),
                    center.map(|v| v + margin),
                    |i| {
                        let b = &bodies[i];
                        if !known(b) {
                            return;
                        }
                        let distance = body.pos.dist(b.pos);
                        let key = (
                            prefer_armies && b.kind.neutral(),
                            (distance * 100.) as i32,
                            i,
                        );
                        if distance <= b.radius + reach
                            && best.is_none_or(|current| key < current)
                            && vision.line(body.pos, b.pos, raised)
                        {
                            best = Some(key);
                        }
                    },
                );
                best.map(|(_, _, i)| bodies[i])
            }
            _ => None,
        }
    }
    fn contact_reach(&self, expanded: bool) -> f64 {
        if !expanded || !self.kind.mobile() {
            return self.kind.reach();
        }
        let gap = if self.kind.reach() > 2. {
            self.kind.reach() - self.kind.radius()
        } else {
            (self.kind.reach() - self.kind.radius()).max(0.28)
        };
        self.radius + gap
    }
    fn attack(
        &mut self,
        body: Body,
        v: Body,
        status: &mut Status,
        hits: &mut Vec<Strike>,
        bonus: i32,
        rules: (bool, bool),
    ) -> (Motion, Option<Pos>) {
        let (expanded, expedition) = rules;
        let angle = facing(body.pos, v.pos);
        if !expedition {
            self.yaw = angle;
        }

        if body.pos.dist(v.pos) > self.contact_reach(expanded) + v.radius {
            self.windup = None;
            return (Motion::Rest, Some(v.pos));
        }
        if expedition {
            self.yaw = crate::expedition::turn(self.yaw, angle, self.kind);
            if (self.yaw - angle).to_radians().cos() < 0.65 {
                self.windup = None;
                return (Motion::Rest, None);
            }
        }
        if status.cooldown == 0 {
            match self.windup {
                Some((id, 1)) if id == v.id => {
                    hits.push(Strike {
                        style: match self.kind.base() {
                            Archer | Ranger | Tower => Weapon::Arrow,
                            _ if self.kind.reach() > 2. => Weapon::Arcane,
                            _ => Weapon::Blade,
                        },
                        siege: self.kind.base() == Breaker,
                        target: id,
                        source: body.id,
                        damage: self.kind.versus(
                            v.kind,
                            self.kind.power() + bonus + status.tactic_power(v.kind),
                        ),
                        from: body.pos,
                        from_air: body.kind.air(),
                        to_air: v.kind.air(),
                        to: v.pos,
                        flight: if self.kind.reach() > 2. { 7 } else { 0 },
                        enemy: self.kind.hostile(),
                        credit: self.kind.side(),
                    });
                    status.cooldown = if expanded && self.kind.base() == Altar {
                        17
                    } else if status.buffs.get(crate::tactics::Buff::Volley).is_some() {
                        6
                    } else {
                        12
                    };
                    if expedition && self.kind.base() == Rider {
                        status.cooldown = 16;
                    }
                    self.windup = None;
                }
                Some((id, n)) if id == v.id => self.windup = Some((id, n - 1)),
                _ => {
                    self.windup = Some((
                        v.id,
                        if expedition {
                            self.kind.windup_ticks()
                        } else {
                            5
                        },
                    ))
                }
            }
        } else if status.cooldown <= 7 {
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
    pub style: Weapon,
    siege: bool,
    target: Id,
    source: Id,
    damage: i32,
    pub from: Pos,
    pub from_air: bool,
    pub to_air: bool,
    pub to: Pos,
    pub flight: u32,
    pub enemy: bool,
    pub credit: Option<Side>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Weapon {
    Blade,
    Arrow,
    Arcane,
}

/// Short-lived presentation data. Neither expired entity handles nor combat
/// outcomes are read back by the renderer.
#[derive(Clone, Copy)]
pub(crate) struct Impact {
    pub from: Pos,
    pub at: Pos,
    pub aerial: bool,
    pub style: Weapon,
    pub credit: Option<Side>,
    pub age: u32,
}
#[derive(Clone, Copy)]
pub(crate) struct Pulse {
    pub caster: Option<usize>,
    pub at: Pos,
    pub age: u32,
    pub heal: bool,
    pub frost: bool,
    pub ultimate: bool,
}

#[derive(Clone)]
pub(crate) struct CombatText {
    pub pos: Pos,
    pub amount: i32,
    pub age: u32,
}

#[derive(Clone)]
pub(crate) struct Fallen {
    pub pos: Pos,
    pub kind: Kind,
    pub yaw: f64,
    pub age: u32,
}

pub(crate) struct Battle {
    pub expanded: bool,
    pub field_orders: bool,
    pub expedition: bool,
    pub inspected: Option<Id>,
    pub roster_page: usize,
    pub lineup: [crate::realm::House; 2],
    pub local: Side,
    pub multiplayer: bool,
    pub classic: bool,
    pub journal: bool,
    pub idle: Option<Id>,
    pub numbers: Vec<CombatText>,
    pub fallen: Vec<Fallen>,
    pub horn: bool,
    pub blue: Faction,
    pub red: Faction,
    pub bot: Bot,
    pub arena: Arena,
    pub surface: terrain::Ground,
    pub scenario: Option<std::sync::Arc<crate::maps::Scenario>>,
    pub setup: bool,
    pub choice: (Arena, Bot),
    pub wilds: Wilds,
    pub commander: crate::director::Commander,
    pub training: crate::quartermaster::Training,
    pub sites: [Site; 8],
    pub next_site: usize,
    pub active: usize,
    pub page: crate::commands::Page,
    pub focus: Option<Kind>,
    pub intent: crate::commands::Intent,
    pub blast: bool,
    pub bolts: Vec<Strike>,
    pub impacts: Vec<Impact>,
    pub pulses: Vec<Pulse>,
    pub groups: [Vec<Id>; 10],
    pub last_group: Option<(usize, u32)>,
    pub world: World,
    pub simulation: Schedule,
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
/// Optional measurements of one fixed simulation step. Routing includes
/// grid searches. Actor time includes both routing and target selection.
#[derive(Default, Clone, Copy, Debug)]
pub struct BattleSample {
    pub tick: u32,
    pub mobile: usize,
    pub moved: usize,
    pub routes: usize,
    pub searches: usize,
    pub reused_grids: usize,
    pub strikes: usize,
    pub damage_events: usize,
    pub simulation_ns: u128,
    pub actor_ns: u128,
    pub routing_ns: u128,
    pub search_ns: u128,
    pub publish_ns: u128,
    pub digest: u64,
}

impl Battle {
    /// Fixed-step boundary only. Rebuild event readers and the schedule,
    /// preserving creation order and translating references in two passes.
    pub(crate) fn fork(&self) -> (Self, BTreeMap<Id, Id>) {
        let mut world = World::new();
        let ids: BTreeMap<_, _> = self
            .world
            .entities()
            .map(|id| (id, world.spawn(())))
            .collect();
        // An expired attack source must stay stale. A foreign handle cannot
        // resolve to another unit, even when the slot is reused.
        let remap = |id: Id| ids.get(&id).copied().unwrap_or(id);
        let order = |o: &mut Order| {
            if let Order::Follow(target)
            | Order::Focus(target)
            | Order::Build(target)
            | Order::Harvest(target) = o
            {
                *target = remap(*target);
            }
        };
        for (&source, &target) in &ids {
            if let Some(mut unit) = self.world.get::<Unit>(source).cloned() {
                order(&mut unit.order);
                for item in &mut unit.orders {
                    order(item);
                }
                if let Some(rally) = &mut unit.rally {
                    order(rally);
                }
                if let Some((id, _)) = &mut unit.windup {
                    *id = remap(*id);
                }
                let _ = world.insert(target, unit);
            }
            macro_rules! copy_column{
                ($($t:ty),+)=>{$(if let Some(item)=self.world.get::<$t>(source).cloned(){let _=world.insert(target,item);})+};
            }
            copy_column!(Status, Pos, Route, AnimationState, Lifetime);
        }
        let mut wilds = self.wilds.clone();
        for camp in &mut wilds.camps {
            camp.quarry = camp.quarry.map(remap);
        }
        let mut bolts = self.bolts.clone();
        for projectile in &mut bolts {
            projectile.target = remap(projectile.target);
            projectile.source = remap(projectile.source);
        }
        let battle = Self {
            expanded: self.expanded,
            field_orders: self.field_orders,
            expedition: self.expedition,
            inspected: self.inspected.map(remap),
            roster_page: self.roster_page,
            lineup: self.lineup,
            local: self.local,
            multiplayer: self.multiplayer,
            classic: self.classic,
            journal: self.journal,
            idle: self.idle.map(remap),
            numbers: self.numbers.clone(),
            fallen: self.fallen.clone(),
            horn: self.horn,
            blue: self.blue.clone(),
            red: self.red.clone(),
            bot: self.bot,
            arena: self.arena,
            surface: self.surface.clone(),
            scenario: self.scenario.clone(),
            setup: self.setup,
            choice: self.choice,
            wilds,
            commander: self.commander.clone(),
            training: self.training.clone(),
            sites: self.sites,
            next_site: self.next_site,
            active: self.active,
            page: self.page,
            focus: self.focus,
            intent: self.intent,
            blast: self.blast,
            bolts,
            pulses: self.pulses.clone(),
            impacts: self.impacts.clone(),
            groups: self
                .groups
                .each_ref()
                .map(|group| group.iter().copied().map(remap).collect()),
            last_group: self.last_group,
            world,
            simulation: simulation_schedule(),
            picked: self.picked.iter().copied().map(remap).collect(),
            tick: self.tick,
            result: self.result,
            hint: self.hint.clone(),
            paused: self.paused,
            debug: self.debug,
            pan: self.pan,
            zoom: self.zoom,
            marker: self.marker,
            pending: self.pending,
            assault: self.assault,
        };
        (battle, ids)
    }
}

impl Battle {
    pub fn new() -> Self {
        use std::hash::{BuildHasher, RandomState};
        Self::seeded(RandomState::new().hash_one("ironwood"))
    }
    pub fn seeded(seed: u64) -> Self {
        Self::skirmish(seed, Arena::Ford, Bot::Normal)
    }
    pub fn skirmish(seed: u64, arena: Arena, bot: Bot) -> Self {
        Self::from_layout(seed, arena, bot, None)
    }
    pub fn from_layout(
        seed: u64,
        arena: Arena,
        bot: Bot,
        scenario: Option<std::sync::Arc<crate::maps::Scenario>>,
    ) -> Self {
        let arena = if arena == Arena::Custom && scenario.is_none() {
            Arena::Ford
        } else {
            arena
        };
        let surface = if arena == Arena::Custom {
            terrain::Ground(
                scenario
                    .as_ref()
                    .and_then(|s| s.map().scene.terrain.clone())
                    .map(std::sync::Arc::new),
            )
        } else {
            terrain::Ground::default()
        };
        let mut b = Self {
            surface,
            scenario,
            wilds: Wilds::new(seed),
            commander: Default::default(),
            training: Default::default(),
            blue: Faction::default(),
            red: Faction::default(),
            bot,
            arena,
            setup: false,
            choice: (arena, bot),
            sites: Site::map(),
            next_site: 0,
            active: 0,
            page: Default::default(),
            focus: None,
            intent: Default::default(),
            blast: false,
            bolts: vec![],
            pulses: vec![],
            impacts: vec![],
            numbers: vec![],
            fallen: vec![],
            horn: false,
            groups: Default::default(),
            last_group: None,
            world: World::new(),
            simulation: simulation_schedule(),
            classic: false,
            expanded: true,
            field_orders: true,
            expedition: true,
            inspected: None,
            roster_page: 0,
            lineup: Default::default(),
            local: Side::West,
            multiplayer: false,
            journal: false,
            idle: None,
            picked: vec![],
            tick: 0,
            result: "",
            hint: "K Learn first skill  ·  Right-click to move  ·  2 Select a worker to mine"
                .into(),
            paused: false,
            debug: false,
            pan: Pos(-12.65, 1.88),
            zoom: 0.86,
            marker: None,
            pending: None,
            assault: false,
        };
        if b.surface.0.is_some() {
            b.blue.vision.use_ground(&b.surface);
            b.red.vision.use_ground(&b.surface);
        }
        for side in Side::ALL {
            let count = b.plan().len();
            b.faction_mut(side).realm.campaign = xrack_game::objectives::Campaign::new(count);
        }
        b.apply_rules();
        b.populate_map();
        b.explore(&b.bodies());
        b
    }
    pub fn spawn(&mut self, kind: Kind, pos: Pos) -> Id {
        if kind.resource() {
            self.world.spawn((Unit::new(kind), pos))
        } else if kind.mobile() {
            self.world.spawn((
                Unit::new(kind),
                pos,
                Status::default(),
                Route::default(),
                AnimationState::new(Motion::Rest.clip()),
            ))
        } else {
            self.world.spawn((Unit::new(kind), pos, Status::default()))
        }
    }
    pub fn unit(&self, id: Id) -> Option<&Unit> {
        self.world.get::<Unit>(id)
    }
    // Dense component columns use swap-remove. Player orders, ties and unit
    // collisions must keep the same iteration order after a death.
    pub fn units(&self) -> impl Iterator<Item = (Id, &Unit)> {
        self.world.ordered::<Unit>()
    }
    pub fn scene_frame(&self) -> xrack_game::SceneFrame<Kind> {
        let unit = self.world.lookup::<Unit>();
        let position = self.world.lookup::<Pos>();
        xrack_game::SceneFrame::project(&self.world, |id| {
            let k = unit(id)?.kind;
            let pos = *position(id)?;
            (k.friendly()
                || self.blue.vision.sees(pos)
                || (k.resource() && self.blue.vision.explored(pos)))
            .then(|| xrack_game::Instance3D {
                prefab: k,
                transform: pos.transform(&self.surface),
            })
        })
    }
    pub fn bodies(&self) -> Vec<Body> {
        let position = self.world.lookup::<Pos>();
        self.units()
            .filter_map(|(id, u)| {
                let pos = *position(id)?;
                Some(Body {
                    id,
                    pos,
                    kind: u.kind,
                    radius: u.radius,
                    complete: u.remaining == 0,
                    stationary: !u.kind.mobile()
                        || matches!(u.order, Order::Idle | Order::Halt | Order::Hold),
                })
            })
            .collect()
    }
    pub fn edit(&mut self, id: Id) -> Option<&mut Unit> {
        self.world.get_mut::<Unit>(id)
    }
    pub fn population(&self) -> usize {
        self.population_for(Side::West)
    }
    pub fn capacity(&self) -> usize {
        self.capacity_for(Side::West)
    }
    pub fn level(&self) -> u32 {
        self.profile().level()
    }
    pub fn afford(&self, k: Kind) -> bool {
        self.blue.afford(k)
    }
    pub fn release_point(&self, origin: Pos, inner: f64, kind: Kind) -> Option<Pos> {
        let bodies = self.bodies();
        if !self.expanded {
            return Some(free_point(origin, inner, &bodies, &self.surface));
        }
        let radius = kind.radius();
        for ring in 0..5 {
            for slot in 0..32 {
                let a = f64::from(slot) * std::f64::consts::TAU / 32.;
                let r = inner + f64::from(ring) * 0.36;
                let p = Pos(origin.0 + a.cos() * r, origin.1 + a.sin() * r);
                if p.0.abs() + radius <= LIMIT_X
                    && p.1.abs() + radius <= LIMIT_Z
                    && (kind.air()
                        || (self.surface.land(p, radius) && self.surface.cross(origin, p, radius)))
                    && bodies.iter().all(|b| {
                        b.kind.air() != kind.air() || p.dist(b.pos) >= b.radius + radius + 0.03
                    })
                {
                    return Some(p);
                }
            }
        }
        None
    }
    pub fn training_ticks(&self, kind: Kind) -> u32 {
        self.training_ticks_for(Side::West, kind)
    }
    fn training_ticks_for(&self, side: Side, kind: Kind) -> u32 {
        if self.expanded
            && kind.base() == Breaker
            && self.faction(side).realm.house == crate::realm::House::Ember
        {
            return 100;
        }

        if self.classic {
            return 80;
        }
        match kind.base() {
            Kite => 140,
            Ranger => 180,
            Archer => 100,
            Rider => 140,
            Mender => 120,
            Breaker => 140,
            _ => 80,
        }
    }
    pub fn train(&mut self, kind: Kind) {
        self.hint = match self.train_for(Side::West, kind) {
            Ok(()) => format!(
                "Training {}, Right-click a building to set rally",
                kind.name()
            ),
            Err(reason) => format!("{} · {reason}", kind.name()),
        };
    }
    pub fn train_for(&mut self, side: Side, kind: Kind) -> Result<(), &'static str> {
        if let Some(reason) = self.recruit_block_for(side, kind) {
            return Err(reason);
        }
        let source = side.unit(match kind {
            Worker => Keep,
            Ranger => Altar,
            _ => Hall,
        });
        let site = self
            .units()
            .filter(|(_, o)| {
                o.kind == source && o.remaining == 0 && (!self.expanded || o.queue.len() < 5)
            })
            .min_by_key(|(id, o)| {
                (
                    side == Side::West && !self.picked.contains(id),
                    o.queue.len(),
                )
            })
            .map(|(id, _)| id)
            .ok_or("Production building missing")?;
        if !self.faction_mut(side).pay(kind) {
            return Err("Not enough resources");
        }
        let ticks = self.training_ticks_for(side, kind);
        if let Some(u) = self.edit(site) {
            u.queue.push_back((side.unit(kind), ticks));
        }
        Ok(())
    }
    pub fn cancel_training(&mut self, slot: Option<(usize, i64)>) {
        let focus = self.focused();
        let id = self.picked.iter().copied().find(|id| {
            self.unit(*id).is_some_and(|o| {
                o.kind.friendly()
                    && Some(o.kind) == focus
                    && (slot.is_some() || !o.queue.is_empty())
            })
        });
        let removed = id.and_then(|key| {
            let queue = &mut self.edit(key)?.queue;
            if let Some((index, kind)) = slot {
                if queue.get(index)?.0 as i64 != kind {
                    return None;
                }
                queue.remove(index)
            } else {
                queue.pop_back()
            }
        });
        if let Some((k, _)) = removed {
            let (w, g) = k.cost();
            self.blue.stock += w;
            self.blue.gold += g;
            self.hint = format!(
                "Cancel training {}  ·  Refund {} wood and {} gold",
                k.name(),
                w,
                g
            );
        } else {
            self.hint = "Select a training building first".into();
        }
    }
    pub fn clear_site(&self, side: Side, kind: Kind, pos: Pos) -> bool {
        self.faction(side).vision.sees(pos)
            && self.surface.flat(pos, kind.radius())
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
            && self.surface.can_build(pos, kind.radius())
            && self
                .sites
                .iter()
                .all(|site| site.pos.dist(pos) > 2.2 + kind.radius())
            && self
                .bodies()
                .iter()
                .all(|b| b.kind.air() || b.pos.dist(pos) >= kind.radius() + b.radius + 0.12)
    }
    pub fn build_error(&self, kind: Kind, pos: Pos) -> Option<&'static str> {
        if !self.blue.vision.sees(pos) {
            Some("Needs allied vision")
        } else if !self.surface.flat(pos, kind.radius()) {
            Some("Too steep")
        } else if !self.clear_site(Side::West, kind, pos) {
            Some("Avoid river, Camp, Resources and units")
        } else if !self.afford(kind) {
            Some("Not enough resources")
        } else if !self.units().any(|(_, n)| n.kind == Worker) {
            Some("Requires worker")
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
                    matches!(self.unit(b.id).map(|o| o.order), Some(Order::Build(_))),
                    (pos.dist(b.pos) * 100.) as i32,
                )
            })
        else {
            self.hint = "Select keep then press W Recruit worker".into();
            return;
        };
        if self.construct(Side::West, worker.id, kind, pos) {
            self.pending = None;
            self.hint = format!(
                "Building {}, Right-click a site with a worker to help build",
                kind.name()
            );
        }
    }

    pub fn construct(&mut self, side: Side, worker: Id, kind: Kind, pos: Pos) -> bool {
        if !matches!(kind, Hall | Cabin | Tower | Altar)
            || (kind == Altar && !self.expanded)
            || !self
                .unit(worker)
                .is_some_and(|o| o.kind == side.unit(Worker))
            || !self.clear_site(side, kind, pos)
            || !self.faction_mut(side).pay(kind)
        {
            return false;
        }
        let site = self.spawn(side.unit(kind), pos);
        if let Some(u) = self.edit(site) {
            u.remaining = 100;
            u.hp = 25;
        }
        if let Some(u) = self.edit(worker) {
            u.command(Order::Build(site));
        }
        true
    }

    fn execute(&mut self, body: Body, bodies: &[Body]) -> (Motion, Option<Pos>) {
        let Some(u) = self.world.get_mut::<Unit>(body.id) else {
            return (Motion::Rest, None);
        };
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
                    if let Some(u) = self.edit(body.id) {
                        u.order = Order::Idle;
                    }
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
                            && b.kind.air() == body.kind.air()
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
                let Some(side) = u.kind.side() else {
                    return (Motion::Rest, None);
                };
                let depot = side.unit(Keep);
                let deposit = matches!(u.order, Order::Harvest(_)) && u.cargo > 0;
                let dst = bodies
                    .iter()
                    .find(|b| if deposit { b.kind == depot } else { b.id == id });
                if let Some(v) = dst {
                    let mut pos = v.pos;
                    let mut radius = v.radius;
                    if deposit {
                        for site in &self.sites {
                            if site.place == Place::Outpost
                                && site.controlled_by(side)
                                && site.pos.dist(body.pos) < pos.dist(body.pos)
                            {
                                pos = site.pos;
                                radius = 0.9;
                            }
                        }
                    }
                    u.yaw = facing(body.pos, pos);
                    if body.pos.dist(pos) > radius + u.radius + 0.22 {
                        return (Motion::Rest, Some(pos));
                    }
                    if deposit {
                        let state = match side {
                            Side::West => &mut self.blue,
                            Side::East => &mut self.red,
                        };
                        if u.gold_cargo {
                            state.realm.deliveries += 1;
                            state.gold += (u.cargo * state.missions.income + 50) / 100;
                            if !self.classic && state.missions.deliveries.credit(1) {
                                state.gold += 30;
                                if side == Side::West {
                                    self.hint = "Supply line ready · Gold +30".into();
                                }
                            }
                        } else {
                            state.stock += u.cargo
                                + if self.expanded
                                    && state.realm.house == crate::realm::House::Grove
                                    && u.cargo > 0
                                {
                                    3
                                } else {
                                    0
                                };
                        }
                        u.cargo = 0;
                    } else if matches!(u.order, Order::Harvest(_)) {
                        u.working += 1;
                        if u.working >= 24 {
                            if let Some((u, tree)) = self.world.get_two_mut::<Unit>(body.id, id) {
                                u.gold_cargo = tree.kind == Mine;
                                u.cargo = tree.hp.clamp(0, if u.gold_cargo { 20 } else { 15 });
                                tree.hp -= u.cargo;
                            }
                            if let Some(u) = self.edit(body.id) {
                                u.working = 0;
                            }
                        }
                    } else if let Some((u, site)) = self.world.get_two_mut::<Unit>(body.id, id) {
                        if !self.classic
                            && site.remaining == 0
                            && site.hp < site.kind.max_hp()
                            && site.hp > 0
                        {
                            u.working += 1;
                            if u.working >= 10 {
                                let faction = match side {
                                    Side::West => &mut self.blue,
                                    Side::East => &mut self.red,
                                };
                                if faction.stock == 0 {
                                    u.order = Order::Idle;
                                    if side == Side::West {
                                        self.hint = "Not enough wood. Stop repairs".into();
                                    }
                                } else {
                                    faction.stock -= 1;
                                    site.hp = (site.hp + 8).min(site.kind.max_hp());
                                    if site.hp == site.kind.max_hp() {
                                        u.order = Order::Idle;
                                    }
                                }
                                u.working = 0;
                            }
                            return (Motion::Work, None);
                        }
                        if site.remaining > 0 {
                            site.remaining -= 1;
                            let hp = site.kind.max_hp() - 25;
                            let left = site.remaining as i32;
                            site.hp += hp * (left + 1) / 100 - hp * left / 100;
                        }
                        if site.remaining == 0 {
                            u.order = Order::Idle;
                            if side == Side::West {
                                self.hint = "Building complete".into();
                            }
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

    pub fn spell_radius(&self, index: usize) -> f64 {
        match (self.rules().is_some(), index) {
            (true, 1) => 2.,
            (true, 2) => 0.78,
            _ => 2.4,
        }
    }
    fn primary_target(&self, side: Side, hero: Body, index: usize, at: Pos) -> Option<Body> {
        let state = self.faction(side);
        let range = state.heroes[index].cast_range(index);
        self.bodies()
            .into_iter()
            .filter(|b| {
                !side.owns(b.kind)
                    && b.kind.mobile()
                    && (index != 2 || !b.kind.air())
                    && b.pos.dist(at) <= b.radius.max(0.78)
                    && b.pos.dist(hero.pos) <= range
                    && state.vision.sees(b.pos)
                    && state.vision.line(hero.pos, b.pos, false)
                    && self.unit(b.id).is_some_and(|u| u.hp > 0)
            })
            .min_by(|a, b| {
                a.pos
                    .dist(at)
                    .total_cmp(&b.pos.dist(at))
                    .then(a.id.cmp(&b.id))
            })
    }
    pub fn spell_error(&self, at: Pos) -> Option<&'static str> {
        let Some(hero) = self.hero() else {
            return Some("Hero reviving");
        };
        if at.dist(hero.pos) > self.profile().cast_range(self.active) {
            Some("Beyond spell range")
        } else if !self.blue.vision.sees(at) || !self.blue.vision.line(hero.pos, at, false) {
            Some("Sight blocked")
        } else if self.profile().melee
            && self.active > 0
            && self
                .primary_target(Side::West, hero, self.active, at)
                .is_none()
        {
            Some("Select a visible enemy in range")
        } else {
            None
        }
    }
    pub fn ultimate(&mut self) {
        let Some(hero) = self.hero() else {
            return;
        };
        self.ultimate_for(Side::West, hero);
    }
    pub fn ultimate_for(&mut self, side: Side, hero: Body) {
        let Some(index) = hero.kind.hero_index() else {
            return;
        };
        let enabled = !self.paused
            && side.owns(hero.kind)
            && self.unit(hero.id).is_some_and(|u| u.hp > 0)
            && (self.classic
                || self
                    .world
                    .get::<Status>(hero.id)
                    .is_some_and(|s| s.stun == 0));
        let ability = self.ability(index, 3);
        let h = &mut self.faction_mut(side).heroes[index];
        if !h.ultimate
            || ability
                .commit(&mut h.mana, &mut h.cooldowns[2], enabled)
                .is_err()
        {
            return;
        }
        let frost = hero.kind.base() == Oracle;
        for b in self.bodies() {
            if b.pos.dist(hero.pos) > 4.8 || !b.kind.mobile() {
                continue;
            }
            if index == 2 && side.owns(b.kind) {
                if let Some((unit, status)) = self.world.get_pair_mut::<Unit, Status>(b.id) {
                    unit.hp = (unit.hp + 110).min(unit.kind.max_hp());
                    status.stun = 0;
                    status.root = 0;
                    status.chill = 0;
                }
            } else if frost
                && !side.owns(b.kind)
                && self.faction(side).vision.sees(b.pos)
                && self.faction(side).vision.line(hero.pos, b.pos, false)
            {
                if let Some((unit, effects)) = self.world.get_pair_mut::<Unit, Status>(b.id) {
                    let loss = if self.expanded {
                        effects.hurt(unit, 85, false, true)
                    } else {
                        unit.hp -= 85;
                        85
                    };
                    if self.blue.vision.sees(b.pos) {
                        self.numbers.push(CombatText {
                            pos: b.pos,
                            amount: -loss,
                            age: 0,
                        });
                    }
                    effects.stun = 60;
                    unit.windup = None;
                    unit.last_hit = Some(side);
                    effects.flash = 4;
                }
            } else if index == 0
                && side.owns(b.kind)
                && let Some(status) = self.world.get_mut::<Status>(b.id)
            {
                status.inspiration = 200;
            }
        }
        self.pulses.push(Pulse {
            caster: Some(index),
            at: hero.pos,
            age: 0,
            heal: !frost,
            frost,
            ultimate: true,
        });
        if side == Side::West {
            self.hint = self.skill_meta(3).2.into();
        }
        self.retire();
    }
    pub fn cast(&mut self, at: Pos, heal: bool) {
        let Some(hero) = self.hero() else {
            self.hint = "Hero reviving".into();
            self.blast = false;
            return;
        };
        self.cast_for(Side::West, hero, at, heal);
    }
    pub fn cast_for(&mut self, side: Side, hero: Body, at: Pos, heal: bool) {
        let Some(index) = hero.kind.hero_index() else {
            return;
        };
        if !side.owns(hero.kind)
            || !self.unit(hero.id).is_some_and(|n| {
                n.hp > 0
                    && self
                        .world
                        .get::<Status>(hero.id)
                        .is_some_and(|s| s.stun == 0)
            })
        {
            return;
        }
        let state = self.faction(side);
        let h = &state.heroes[index];
        let slot = usize::from(heal);
        let frost = hero.kind.base() == Oracle;
        let ability = self.ability(index, slot);
        let local = side == Side::West;
        if h.rank(slot) == 0 {
            if local {
                self.hint = "Press K Learn hero skills".into();
            }
            return;
        }
        if ability
            .check(h.mana, h.cooldowns[slot], !self.paused)
            .is_err()
        {
            if local {
                self.hint = "Check pause state, Mana and cooldown".into();
                self.blast = false;
            }
            return;
        }
        let at = if heal { hero.pos } else { at };
        if !heal
            && (hero.pos.dist(at) > h.cast_range(index)
                || !state.vision.sees(at)
                || !state.vision.line(hero.pos, at, false))
        {
            if local {
                self.hint = format!("{} · Out of range or sight blocked", self.spell_name(false));
            }
            return;
        }
        let rank = usize::from(h.rank(0).clamp(1, 3) - 1);
        let primary = if h.melee && !heal && index > 0 {
            let Some(target) = self.primary_target(side, hero, index, at) else {
                if local {
                    self.hint = "Select a visible enemy in range".into();
                }
                return;
            };
            Some(target)
        } else {
            None
        };
        let at = primary.map_or(at, |b| b.pos);
        let radius = if heal { 3.6 } else { self.spell_radius(index) };
        if local {
            self.blast = false;
        }
        let h = &mut self.faction_mut(side).heroes[index];
        if ability
            .commit(&mut h.mana, &mut h.cooldowns[slot], true)
            .is_err()
        {
            return;
        }
        let level = h.level() as i32;
        let magic =
            20 * h.count(Relic::Ember) as i32 + 16 * i32::from(h.ranks[0].saturating_sub(1));
        let h_rank = h.ranks[1].saturating_sub(1);
        let restoration = 45 + level * 10 + i32::from(h.ranks[1].saturating_sub(1)) * 18;
        if local || self.blue.vision.sees(at) {
            self.pulses.push(Pulse {
                caster: Some(index),
                at,
                age: 0,
                heal,
                frost,
                ultimate: false,
            });
        }
        for b in self.bodies() {
            if b.pos.dist(at) > radius
                || !b.kind.mobile()
                || (index == 2 && primary.is_some_and(|target| target.id != b.id))
            {
                continue;
            }
            if !heal
                && (!self.faction(side).vision.sees(b.pos)
                    || !self.faction(side).vision.line(hero.pos, b.pos, false))
            {
                continue;
            }
            if let Some((u, effects)) = self.world.get_pair_mut::<Unit, Status>(b.id) {
                let before = u.hp;
                if heal && side.owns(u.kind) {
                    if index == 2 {
                        effects.buffs.apply(
                            crate::tactics::Buff::Haste,
                            30,
                            (120 + 20 * i32::from(h_rank)) as u32,
                            xrack_game::gameplay::Stacking::Strongest,
                        );
                    } else if frost {
                        effects.barrier = effects.barrier.max(restoration);
                        effects.ward_time = 120;
                    } else {
                        u.hp = (u.hp + restoration).min(u.kind.max_hp());
                    }
                } else if !heal && !side.owns(u.kind) {
                    let damage = if let Some(target) = primary {
                        let hero_target = b.kind.hero_index().is_some();
                        if index == 2 {
                            let seconds = if hero_target { [3, 4, 6] } else { [9, 17, 25] };
                            effects.root = seconds[rank] * 20;
                            effects.vines = Some((side, [15, 20, 30][rank]));
                            0
                        } else {
                            let seconds = if hero_target { [2, 3, 4] } else { [4, 6, 8] };
                            effects.chill = effects.chill.max(seconds[rank] * 20);
                            [50, 100, 150][rank] + if b.id == target.id { 100 } else { 0 }
                        }
                    } else if index == 2 {
                        effects.root = 41;
                        34 + level * 9 + magic
                    } else if frost {
                        effects.chill = 80;
                        30 + level * 10 + magic
                    } else {
                        effects.stun = 22;
                        42 + level * 12 + magic
                    };
                    if self.expanded {
                        effects.hurt(u, damage, false, true);
                    } else {
                        u.hp -= damage;
                    }
                    u.last_hit = Some(side);
                    u.windup = None;
                    effects.flash = 4;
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
        if local {
            self.hint = if index == 2 {
                if heal {
                    "Tailwind · Nearby allies move faster"
                } else {
                    "Entangle · Target rooted"
                }
            } else {
                match (frost, heal) {
                    (false, true) => "Spring Tide · Heal nearby units",
                    (false, false) => "Starfall · Hit an area and stun briefly",
                    (true, true) => "Star Veil · Shield nearby allies for 6 s",
                    (true, false) => "Frost Ring · Area damage and slow",
                }
            }
            .into();
        }
        self.retire();
    }
    // Resource runs return their last load before continuing. An explicit
    // queued order takes precedence over automatic logging of nearby trees.
    fn replace_target(&mut self, gone: Body) {
        let trees = if gone.kind == Wood {
            self.bodies()
                .into_iter()
                .filter(|b| {
                    b.kind == Wood
                        && b.pos.dist(gone.pos) <= 5.
                        && self.unit(b.id).is_some_and(|n| n.hp > 0)
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let next = Side::ALL.map(|side| {
            trees
                .iter()
                .filter(|b| self.faction(side).vision.explored(b.pos))
                .min_by(|a, b| a.pos.dist(gone.pos).total_cmp(&b.pos.dist(gone.pos)))
                .map(|b| b.id)
        });
        for (_, u) in self.world.query_mut::<Unit>() {
            let Some(side) = u.kind.side() else { continue };
            let tree = next[usize::from(side == Side::East)];
            if u.rally == Some(Order::Harvest(gone.id)) || u.rally == Some(Order::Follow(gone.id)) {
                u.rally = tree.map(Order::Harvest).or(Some(Order::Move(gone.pos)));
            }
            if u.order == Order::Harvest(gone.id)
                && u.orders.is_empty()
                && let Some(id) = tree
            {
                u.start(Order::Harvest(id));
            }
        }
    }

    pub fn retire(&mut self) {
        let bodies = self.bodies();
        if self.field_orders {
            for &body in &bodies {
                if self
                    .world
                    .get_mut::<Status>(body.id)
                    .is_some_and(|s| std::mem::take(&mut s.took_damage))
                {
                    self.signal_attack(body);
                }
            }
        }
        let dead: Vec<_> = bodies
            .into_iter()
            .filter(|b| self.unit(b.id).is_some_and(|n| n.hp <= 0))
            .collect();
        for b in dead {
            let Some(unit) = self.unit(b.id) else {
                continue;
            };
            let den = unit.den;
            let credited = unit.last_hit.filter(|_| !self.world.has::<Lifetime>(b.id));
            if b.kind.mobile() && !b.kind.air() && self.blue.vision.sees(b.pos) {
                self.fallen.push(Fallen {
                    pos: b.pos,
                    kind: b.kind,
                    yaw: unit.yaw,
                    age: 0,
                });
            }
            if self.field_orders
                && (b.kind.resource() || b.kind.mobile() && b.kind.side().is_some())
            {
                self.replace_target(b);
            }
            self.world.despawn(b.id);
            let selected = self.picked.contains(&b.id);
            self.picked.retain(|key| *key != b.id);
            if selected
                && !self.picked.iter().any(|id| {
                    self.unit(*id)
                        .is_some_and(|node| Some(node.kind) == self.focus)
                })
            {
                self.refresh_selection();
            }
            for group in &mut self.groups {
                group.retain(|key| *key != b.id);
            }
            match b.kind {
                Citadel => self.result = "Duskridge victory",
                Keep => self.result = "Keep fallen",
                kind if kind.hero_index().is_some() => {
                    if let (Some(i), Some(side)) = (kind.hero_index(), kind.side()) {
                        self.faction_mut(side).heroes[i].revival = 400;
                        if side == Side::West {
                            if self.active == i {
                                self.blast = false;
                                self.training.selling = false;
                            }
                            self.hint = format!("{} will 20 s to revive", kind.name());
                        }
                    }
                }
                _ => {}
            }
            if let Some(side) = credited.filter(|&s| !s.owns(b.kind) && !b.kind.resource()) {
                let (gold, xp) = match b.kind.base() {
                    Tower | Champion | Oracle | Ranger | Altar => (50, 60),
                    Wisp => (10, 25),
                    Golem => (22, 60),
                    Titan => (50, 90),
                    Kite => (18, 45),
                    Breaker => (12, 60),
                    Guard | Mystic | Worker | Mender | Archer | Rider => (12, 30),
                    _ => (0, 0),
                };
                self.faction_mut(side).gold += gold;
                if xp > 0 {
                    self.grant_experience(side, b, xp);
                }
            }
            if let Some((i, _)) = den {
                if !self.classic
                    && self.wilds.camps[i].alive == 1
                    && let Some(team) = credited
                {
                    let state = self.faction_mut(team);
                    state.realm.cleared += 1;
                    if state.missions.camps.credit(1) {
                        state.stock += 35;
                    }
                }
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
        self.step_measured(None);
    }

    pub(crate) fn step_measured(&mut self, mut sample: Option<&mut BattleSample>) {
        if self.setup || self.paused || !self.result.is_empty() {
            return;
        }
        self.world.advance_events();
        self.tick += 1;
        if self.expedition {
            if let Err(error) = self.simulation.run_stage(Stage::PreUpdate, &mut self.world) {
                self.paused = true;
                self.hint = error.to_string();
                return;
            }
            self.expedition_tick();
        }
        self.horn = false;
        self.fallen.retain_mut(|fall| {
            fall.age += 1;
            fall.age < 18
        });
        for side in Side::ALL {
            let regen = if self.faction(side).academy.wellspring {
                4
            } else {
                8
            };
            if self.expanded {
                self.realm_tick(side);
            }
            let regen =
                if self.expanded && self.faction(side).realm.house == crate::realm::House::Gale {
                    regen - 1
                } else {
                    regen
                };
            let recharge = self.tick.is_multiple_of(regen);
            let altar = self.expanded && self.has_altar(side);
            for (i, kind) in ROLES.into_iter().enumerate() {
                let extra_mana = self.expedition && i == 1 && self.tick.is_multiple_of(20);
                let h = &mut self.faction_mut(side).heroes[i];
                for cd in h.cooldowns.iter_mut().chain(&mut h.item_cd) {
                    *cd = cd.saturating_sub(1);
                }
                if recharge {
                    h.mana = (h.mana + 1).min(h.max_mana());
                }
                if extra_mana {
                    h.mana = (h.mana + h.level() / 3).min(h.max_mana());
                }
                if h.revival > 0 {
                    h.revival = h.revival.saturating_sub(if altar { 2 } else { 1 });
                    if h.revival == 0 {
                        h.mana = h.max_mana();
                        let center = if altar {
                            self.bodies()
                                .into_iter()
                                .find(|b| b.kind == side.unit(Altar) && b.complete)
                                .map_or(side.home(), |b| b.pos)
                        } else {
                            side.home()
                        };
                        let Some(pos) = self.release_point(center, 1.9, kind) else {
                            self.faction_mut(side).heroes[i].revival = 1;
                            continue;
                        };
                        self.spawn(side.unit(kind), pos);
                        if side == Side::West {
                            self.hint =
                                format!("{} Revived · Press F{} Locate", kind.name(), i + 1);
                        }
                    }
                }
            }
            self.study_tick(side);
        }
        self.numbers.retain_mut(|note| {
            note.age += 1;
            note.age < 16
        });
        self.impacts.retain_mut(|hit| {
            hit.age += 1;
            hit.age < 6
        });
        self.pulses.retain_mut(|fx| {
            fx.age += 1;
            fx.age < 14
        });
        if !self.classic {
            self.update_economy();
            self.support_tick();
        }
        self.command_enemy();
        let mut bodies = self.bodies();
        self.alert_camps(&bodies);
        self.camp_abilities(&bodies);
        if let Err(error) = self.simulation.run_stage(Stage::Update, &mut self.world) {
            self.paused = true;
            self.hint = error.to_string();
            return;
        }
        let mut hits = std::mem::take(&mut self.bolts);
        for bolt in &mut hits {
            bolt.flight = bolt.flight.saturating_sub(1);
            if let Some(b) = bodies.iter().find(|b| b.id == bolt.target) {
                bolt.to = b.pos;
            }
        }
        let actor_start = sample.as_ref().map(|_| std::time::Instant::now());
        let previous_bolts = hits.len();
        if let Some(frame) = sample.as_deref_mut() {
            frame.tick = self.tick;
            frame.mobile = bodies.iter().filter(|u| u.kind.mobile()).count();
        }
        let mut targets = TargetIndex::new(&bodies);
        let mut grids = crate::routing::RouteGrids::new(sample.is_some());
        for i in 0..bodies.len() {
            let body = bodies[i];
            let Some((u, effects)) = self.world.get_pair_mut::<Unit, Status>(body.id) else {
                continue;
            };
            if !body.complete || u.hp <= 0 || effects.stopped || effects.vines.is_some() {
                if let Some(anim) = self.world.get_mut::<AnimationState>(body.id) {
                    anim.advance(Motion::Rest.clip());
                }
                continue;
            }
            let army = match u.kind.side().unwrap_or(Side::West) {
                Side::West => &self.blue,
                Side::East => &self.red,
            };
            let chilled = effects.chill > 0;
            let rooted = effects.root > 0;
            let pace = effects.pace()
                * if self.expanded {
                    army.realm.speed(u.kind)
                } else {
                    1.
                };
            let profile = u.kind.hero_index().map(|i| &army.heroes[i]);
            if let Some(h) = profile
                && self.tick.is_multiple_of(20)
            {
                u.hp = (u.hp
                    + 6 * h.count(Relic::Heart) as i32
                    + if self.expanded && effects.wounded && effects.rest == 0 {
                        5
                    } else {
                        0
                    })
                .min(u.kind.max_hp());
            }
            let (mut motion, goal) = if let Some((index, home)) = u.den {
                let camp = self.wilds.camps[index];
                if u.kind == Titan && camp.windup > 0 && camp.windup < 16 {
                    u.windup = None;
                    (Motion::Strike, None)
                } else if let Some(&target) = bodies.iter().find(|b| {
                    Some(b.id) == camp.quarry
                        && b.pos.dist(camp.pos) <= 5.8
                        && self.blue.vision.line(body.pos, b.pos, false)
                }) {
                    u.attack(
                        body,
                        target,
                        effects,
                        &mut hits,
                        0,
                        (self.expanded, self.expedition),
                    )
                } else {
                    u.windup = None;
                    if self.tick.is_multiple_of(20) {
                        u.hp = (u.hp + 12).min(u.kind.max_hp());
                    }
                    (Motion::Rest, (body.pos.dist(home) > 0.18).then_some(home))
                }
            } else if let Some(target) =
                u.target(body, &bodies, &army.vision, self.expanded, &targets)
            {
                u.pursuit = Some(target.pos);
                let bonus = if u.kind.mobile() {
                    army.academy.forge * 4
                        + if self.expanded {
                            army.realm.attack(u.kind)
                        } else {
                            0
                        }
                        + profile.map_or(0, Hero::bonus)
                        + if self.expedition
                            && u.kind.air()
                            && army.realm.house == crate::realm::House::Ember
                            && !target.kind.mobile()
                        {
                            12
                        } else {
                            0
                        }
                        + if effects.inspiration > 0 { 12 } else { 0 }
                } else {
                    0
                };
                // Shared sight is enough to pursue. The attacker still needs
                // its own clear shot, including during the strike wind-up.
                if matches!(u.order, Order::Focus(_))
                    && !army.vision.line(body.pos, target.pos, body.kind.air())
                {
                    u.windup = None;
                    (Motion::Rest, Some(target.pos))
                } else {
                    u.attack(
                        body,
                        target,
                        effects,
                        &mut hits,
                        bonus,
                        (self.expanded, self.expedition),
                    )
                }
            } else {
                self.execute(body, &bodies)
            };
            if let Some(dest) = goal.filter(|_| body.kind.mobile() && !rooted) {
                let base = if body.kind.air() {
                    0.168
                } else if body.kind.base() == Rider {
                    0.148
                } else if body.kind.neutral() {
                    0.085
                } else if matches!(body.kind, Breaker | Crusher) {
                    0.078
                } else if let Some(i) = body.kind.hero_index() {
                    0.115
                        * (1.
                            + 0.15
                                * self.faction(body.kind.side().unwrap_or(Side::West)).heroes[i]
                                    .count(Relic::Boots) as f64)
                } else {
                    0.115
                };
                let rise = (self.surface.height(dest) - self.surface.height(body.pos)).max(0.);
                let speed = pace * (if chilled { base * 0.5 } else { base })
                    / (1. + 0.35 * (rise / body.pos.dist(dest).max(0.1)).min(1.));
                if let Some(route) = self.world.get_mut::<Route>(body.id) {
                    route.swept = self.expanded;
                    route.steer = self.expedition;
                    let route_start = sample.as_ref().map(|_| std::time::Instant::now());
                    let next = route.advance_in(
                        body,
                        dest,
                        if body.kind.air() {
                            pace * if chilled { base * 0.5 } else { base }
                        } else {
                            speed * self.surface.pace(body.pos)
                        },
                        &bodies,
                        &self.surface,
                        &mut grids,
                    );
                    if let (Some(frame), Some(start)) = (sample.as_deref_mut(), route_start) {
                        frame.routes += 1;
                        frame.routing_ns += start.elapsed().as_nanos();
                        frame.moved += usize::from(next != body.pos);
                    }
                    if next != body.pos
                        && let Some((unit, pos)) = self.world.get_pair_mut::<Unit, Pos>(body.id)
                    {
                        unit.yaw = if self.expedition {
                            crate::expedition::turn(unit.yaw, facing(body.pos, next), body.kind)
                        } else {
                            facing(body.pos, next)
                        };
                        motion = Motion::Run;
                        *pos = next;
                        bodies[i].pos = next;
                        targets.grid.set(i, [next.0, next.1]);
                    }
                }
            }
            if let Some(anim) = self.world.get_mut::<AnimationState>(body.id) {
                anim.advance(motion.clip());
            }
        }
        if let (Some(frame), Some(start)) = (sample.as_deref_mut(), actor_start) {
            frame.strikes = hits.len() - previous_bolts;
            frame.searches = grids.searches;
            frame.search_ns = grids.search_ns;
            frame.reused_grids = grids.reused;
            frame.actor_ns = start.elapsed().as_nanos();
        }
        // Dense removal swaps the last component into a vacancy, so event
        // publication order can differ from the order in which exits are used.
        let mut recruits = self.world.current_events::<Recruit>().to_vec();
        recruits.sort_unstable_by_key(|r| r.site);
        for Recruit {
            site,
            kind,
            origin,
            radius,
            rally,
        } in recruits
        {
            let Some(pos) = self.release_point(origin, radius, kind) else {
                if let Some(u) = self.edit(site) {
                    u.queue.push_front((kind, 1));
                }
                if kind.friendly() {
                    self.hint = "Exit blocked · Waiting for units to move".into();
                }
                continue;
            };
            let id = self.spawn(kind, pos);
            if kind == Ranger {
                self.hint = "Ranger joined · Press F3 Selected".into();
            }
            if kind == Oracle {
                self.hint = "Frostcaller joined · Press F2 Selected".into();
            }
            if let Some(order) = rally
                && let Some(u) = self.edit(id)
            {
                u.command(order);
            }
        }
        let mut impacts = BTreeMap::new();
        let rules = self.rules();
        for hit in hits {
            if hit.flight > 0 {
                self.bolts.push(hit);
                continue;
            }
            let Some(node) = self.unit(hit.target) else {
                continue;
            };
            let kind = node.kind;
            let armor = kind.side().map_or(0, |side| {
                let faction = self.faction(side);
                faction.academy.defense(kind.base())
                    + if self.expanded {
                        faction.realm.armor(kind)
                    } else {
                        0
                    }
                    + kind.hero_index().map_or(0, |i| self.hero_armor(side, i))
            });
            if let Some((target, effects)) = self.world.get_pair_mut::<Unit, Status>(hit.target) {
                let damage = if !self.classic && !kind.mobile() && !hit.siege {
                    (hit.damage * 80 + 50) / 100
                } else {
                    hit.damage
                };
                let shatter = self.expedition && effects.chill > 0 && hit.siege;
                let raw = effects.mitigate(damage + if shatter { 18 } else { 0 }) - armor;
                if shatter {
                    effects.chill = 0;
                    effects.stun = effects.stun.max(10);
                }
                let adjusted = rules.map_or(raw.max(1), |r| r.physical_damage(kind, raw));
                let damage = effects.hurt(target, adjusted, true, self.expanded);
                if let Some(frame) = sample.as_deref_mut() {
                    frame.damage_events += usize::from(damage > 0);
                }
                effects.flash = 3;
                // Cap simultaneous visual work, never the number of attacks.
                if self.impacts.len() < 96 && self.blue.vision.sees(hit.to) {
                    self.impacts.push(Impact {
                        from: hit.from,
                        at: hit.to,
                        aerial: hit.to_air,
                        style: hit.style,
                        credit: hit.credit,
                        age: 0,
                    });
                }
                if damage <= 0 {
                    continue;
                }
                target.last_hit = hit.credit;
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
        self.inspected = self.inspected_unit().map(|(id, _)| id);
        self.campaign_tick();
    }
}

fn facing(a: Pos, b: Pos) -> f64 {
    (b.0 - a.0).atan2(b.1 - a.1).to_degrees()
}

fn free_point(p: Pos, r: f64, bodies: &[Body], surface: &terrain::Ground) -> Pos {
    (0..24)
        .map(|i| {
            let a = f64::from(i) * 0.78;
            Pos(p.0 + a.cos() * r, p.1 + a.sin() * r).clamp()
        })
        .find(|q| surface.land(*q, 0.43) && bodies.iter().all(|b| q.dist(b.pos) > b.radius + 0.35))
        .unwrap_or_else(|| surface.landing(p, 0.43))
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
    fn targeting_breaks_distance_ties_by_body_order_across_cells() {
        let mut world = World::new();
        let mut body = |kind: Kind, x| Body {
            id: world.spawn(()),
            kind,
            pos: Pos(x, 0.0),
            radius: kind.radius(),
            complete: true,
            stationary: false,
        };
        // The second enemy is fractionally nearer and in an earlier cell.
        // The two distances have the same score in the simulation.
        let mut bodies = [
            body(Guard, 0.0),
            body(Raider, 1.008),
            body(Raider, -1.001),
            body(Guard, 0.2),
        ];
        let guard = Unit::new(Guard);
        let mut vision = Vision::default();
        vision.update(&bodies, &[], [0; 3], 0.);
        let mut index = TargetIndex::new(&bodies);
        let target = |rows: &[Body], grid: &TargetIndex| {
            guard
                .target(rows[0], rows, &vision, true, grid)
                .map(|b| b.id)
        };
        assert_eq!(target(&bodies, &index), Some(bodies[1].id));
        for (x, expected) in [(-1.02, 2), (-1.008, 1), (1.008, 1)] {
            bodies[1].pos.0 = x;
            index.grid.set(1, [x, 0.]);
            assert_eq!(target(&bodies, &index), Some(bodies[expected].id));
        }
    }

    #[test]
    fn training_events_keep_creation_order_after_dense_swap_and_pause() {
        let mut b = Battle::skirmish(85, Arena::Ford, Bot::Passive);
        let gone = b.spawn(Guard, Pos(-9., 1.));
        let first = b.spawn(Hall, Pos(-10., -7.));
        let second = b.spawn(Hall, Pos(-10., 7.));
        b.world.despawn(gone);
        b.edit(first).unwrap().queue.push_back((Guard, 1));
        b.edit(second).unwrap().queue.push_back((Archer, 1));
        let before = b.world.revision();
        b.paused = true;
        b.step();
        assert_eq!(b.world.revision(), before);
        assert!(b.world.current_events::<Recruit>().is_empty());
        b.paused = false;
        b.step();
        // The two producers are physically in reverse order.
        assert_eq!(
            b.world
                .current_events::<Recruit>()
                .iter()
                .map(|v| v.site)
                .collect::<Vec<_>>(),
            [second, first]
        );
        let created = b
            .units()
            .filter(|(id, _)| *id > second)
            .map(|(_, u)| u.kind)
            .collect::<Vec<_>>();
        assert_eq!(created, [Guard, Archer]);
        b.step();
        assert!(b.world.current_events::<Recruit>().is_empty());
    }

    #[test]
    fn simulation_is_worker_safe_and_preserves_the_last_stun_tick() {
        fn worker_safe<T: Send + Sync>() {}
        worker_safe::<Battle>();
        let mut game = Battle::skirmish(9, Arena::Ford, Bot::Passive);
        let hero = game.hero().unwrap();
        game.edit(hero.id)
            .unwrap()
            .command(Order::Move(Pos(hero.pos.0 + 2., hero.pos.1)));
        game.world.get_mut::<Status>(hero.id).unwrap().stun = 1;
        game.step();
        assert_eq!(*game.world.get::<Pos>(hero.id).unwrap(), hero.pos);
        assert_eq!(game.world.get::<Status>(hero.id).unwrap().stun, 0);
        game.step();
        assert_ne!(*game.world.get::<Pos>(hero.id).unwrap(), hero.pos);
        let tree = first(&game, Wood);
        assert!(!game.world.has::<Route>(tree.id));
        assert!(!game.world.has::<Status>(tree.id));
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
        let old = first(&b, Hall).id;
        let mut bridge = xrack_game::SceneBridge::default();
        bridge.register(
            Hall,
            std::rc::Rc::new(xrack_runtime::scene3d::Prefab3D::new(())),
        );
        bridge.sync(&b.scene_frame());
        let token = bridge.node(old).unwrap().scope.token();
        click(&mut b, "restart", site);
        assert!(!b.world.contains(old));
        bridge.sync(&b.scene_frame());
        assert!(!token.is_alive());
        assert_eq!(b.blue.stock, 145);
    }
    #[test]
    fn a_company_can_finish_and_the_clock_freezes() {
        let mut b = Battle::skirmish(77, Arena::Ford, Bot::Easy);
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
        assert_eq!(b.result, "Duskridge victory");
        let t = b.tick;
        b.step();
        assert_eq!(t, b.tick);
    }
    #[test]
    fn same_type_is_scoped_to_the_camera_and_groups_append_without_duplicates() {
        let mut b = Battle::seeded(41);
        let guard = first(&b, Guard);
        let distant = b.spawn(Guard, Pos(17., 3.));
        click(&mut b, "same", guard.pos);
        assert_eq!(b.picked.len(), 2);
        assert!(!b.picked.contains(&distant));
        click(&mut b, "save3", guard.pos);
        click(&mut b, "f1", guard.pos);
        click(&mut b, "add3", guard.pos);
        click(&mut b, "add3", guard.pos);
        click(&mut b, "3", guard.pos);
        assert_eq!(b.picked.len(), 3);
        let at = Pos(0., Guard as i64 as f64);
        let selected = b.picked.clone();
        b.input("locate-member", at, Pos::default());
        b.input("member", Pos(3., 0.), Pos::default());
        b.input("member", Pos(0., 11.), Pos::default());
        assert_eq!(b.picked, selected);
        b.input("isolate-kind", at, Pos::default());
        assert_eq!(b.picked.len(), 2);
        b.input("remove-member", at, Pos::default());
        assert_eq!(b.picked, selected[1..2]);
        click(&mut b, "3", guard.pos);
        b.input("member", at, Pos::default());
        assert_eq!(b.picked, selected[..1]);
        click(&mut b, "extend-same", guard.pos);
        assert_eq!(b.picked, selected[..2]);
    }

    #[test]
    fn inspection_loses_sight_and_never_confers_control() {
        let mut b = Battle::seeded(4);
        let target = first(&b, Raider);
        let hero = first(&b, Champion);
        click(&mut b, "select", target.pos);
        assert!(b.inspected_unit().is_none());
        *b.world.get_mut::<Pos>(hero.id).unwrap() = Pos(7., -1.);
        b.step();
        let at = *b.world.get::<Pos>(target.id).unwrap();
        click(&mut b, "select", at);
        assert_eq!(b.inspected_unit().unwrap().0, target.id);
        assert!(b.picked.is_empty());
        let order = b.unit(target.id).unwrap().order;
        click(&mut b, "order", hero.pos);
        assert_eq!(b.unit(target.id).unwrap().order, order);
        *b.world.get_mut::<Pos>(hero.id).unwrap() = hero.pos;
        b.step();
        assert!(b.inspected.is_none());
    }

    #[test]
    fn workers_rally_to_mine_and_gold_arrives_without_further_clicks() {
        let mut b = Battle::skirmish(2, Arena::Ford, Bot::Passive);
        let mine = first(&b, Mine);
        let keep = first(&b, Keep);
        b.picked = vec![keep.id];
        click(&mut b, "order", mine.pos);
        assert_eq!(
            b.unit(keep.id).unwrap().rally,
            Some(Order::Harvest(mine.id))
        );
        b.train(Worker);
        let gold = b.blue.gold;
        tick(&mut b, 80);
        assert!(
            b.units()
                .any(|(_, u)| u.kind == Worker && u.order == Order::Harvest(mine.id))
        );
        tick(&mut b, 200);
        assert!(b.blue.gold > gold);
        let hero = first(&b, Champion);
        click(&mut b, "order", hero.pos);
        assert_eq!(b.unit(keep.id).unwrap().rally, Some(Order::Follow(hero.id)));
        b.edit(hero.id).unwrap().hp = 0;
        b.retire();
        assert_eq!(b.unit(keep.id).unwrap().rally, Some(Order::Move(hero.pos)));
    }

    #[test]
    fn chopping_retargets_visible_wood_without_losing_cargo_or_queued_orders() {
        let mut b = Battle::skirmish(2, Arena::Ford, Bot::Passive);
        let keep = first(&b, Keep);
        let old = b.spawn(Wood, Pos(-14., -0.7));
        let next = b.spawn(Wood, Pos(-13., -0.7));
        let workers: Vec<_> = b
            .units()
            .filter(|(_, u)| u.kind == Worker)
            .map(|(id, _)| id)
            .collect();
        for &id in &workers {
            let u = b.edit(id).unwrap();
            u.command(Order::Harvest(old));
            u.cargo = 13;
        }
        b.edit(workers[1]).unwrap().enqueue(Order::Hold);
        b.edit(keep.id).unwrap().rally = Some(Order::Harvest(old));
        b.edit(old).unwrap().hp = 0;
        b.retire();
        assert_eq!(b.unit(keep.id).unwrap().rally, Some(Order::Harvest(next)));
        assert_eq!(b.unit(workers[0]).unwrap().order, Order::Harvest(next));
        assert_eq!(b.unit(workers[0]).unwrap().cargo, 13);
        let wood = b.blue.stock;
        tick(&mut b, 120);
        assert!(b.blue.stock >= wood + 26);
        assert_eq!(b.unit(workers[1]).unwrap().order, Order::Hold);
    }

    #[test]
    fn cancelling_middle_recruit_preserves_progress_and_rejects_stale_or_invalid_clicks() {
        let mut b = Battle::seeded(1);
        let hall = b.spawn(Hall, Pos(-13., -0.7));
        b.picked = vec![hall];
        b.train(Guard);
        b.train(Mystic);
        b.train(Guard);
        tick(&mut b, 7);
        let queue = b.unit(hall).unwrap().queue.clone();
        assert_eq!(queue.len(), 3);
        let (gold, stock, pop) = (b.blue.gold, b.blue.stock, b.population());
        for i in [-1., 0.5, 4., 1., 1.] {
            b.input("cancel-slot", Pos(i, Mystic as i64 as f64), Pos::default());
        }
        assert_eq!(
            (b.blue.gold, b.blue.stock, b.population()),
            (gold + 60, stock + 20, pop - 1)
        );
        assert_eq!(b.unit(hall).unwrap().queue, [queue[0], queue[2]]);
        b.input("cancel-slot", Pos(0., Guard as i64 as f64), Pos::default());
        assert_eq!(b.unit(hall).unwrap().queue, [queue[2]]);
    }

    #[test]
    fn attack_alert_prioritizes_endangered_hero_and_preserves_orders() {
        let mut b = Battle::seeded(51);
        let hero = first(&b, Champion);
        let keep = first(&b, Keep);
        b.signal_attack(keep);
        b.signal_attack(first(&b, Guard));
        assert_eq!(b.latest_alert().unwrap().kind, Keep);
        let (unit, status) = b.world.get_pair_mut::<Unit, Status>(hero.id).unwrap();
        unit.hp = 80;
        status.hurt(unit, 5, false, true);
        b.retire();
        assert!(b.latest_alert().unwrap().urgent);
        assert!(b.red.alert.is_none());
        b.picked = vec![keep.id];
        b.center(Pos(16., 0.));
        let old = b.pan;
        click(&mut b, "f5", Pos::default());
        assert!(old.dist(b.pan) > 10.);
        assert_eq!(b.picked, [keep.id]);
        assert_eq!(b.marker.unwrap().0, hero.pos);
        b.tick += 160;
        assert!(b.latest_alert().is_none());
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
        *b.world.get_mut::<Pos>(hero.id).unwrap() = Pos(7., -1.);
        b.step();
        assert!(b.blue.vision.sees(target.pos));
        click(&mut b, "order", target.pos);
        assert!(matches!(b.edit(hero.id).unwrap().order, Order::Focus(_)));
        *b.world.get_mut::<Pos>(hero.id).unwrap() = hero.pos;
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
        assert_eq!(b.result, "Keep fallen");
    }
}

#[cfg(test)]
mod exit_tests {
    use super::*;
    #[test]
    fn trapped_recruit_reserves_its_place_until_a_full_disc_fits() {
        let mut b = Battle::skirmish(13, Arena::Ford, Bot::Passive);
        let point = Pos(-11., 4.);
        let site = b.spawn(Hall, point);
        let block = b.spawn(Wood, Pos(-10., 4.));
        b.edit(block).unwrap().radius = 5.;
        b.edit(site).unwrap().queue.push_back((Rider, 1));
        b.step();
        assert_eq!(b.unit(site).unwrap().queue.front(), Some(&(Rider, 1)));
        assert!(!b.units().any(|(_, u)| u.kind == Rider));
        b.world.despawn(block);
        b.step();
        let rider = b.bodies().into_iter().find(|v| v.kind == Rider).unwrap();
        for other in b.bodies().into_iter().filter(|v| v.id != rider.id) {
            assert!(rider.pos.dist(other.pos) >= rider.radius + other.radius);
        }
        assert!(b.unit(site).unwrap().queue.is_empty());
    }
}
