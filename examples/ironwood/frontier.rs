//! World-space rules shared by navigation, fog, camera and economy.
use crate::battle::{Battle, Body, Pos};

pub(crate) const HALF_X: f64 = 30.;
pub(crate) const HALF_Z: f64 = 18.;
pub(crate) const LIMIT_X: f64 = HALF_X - 1.2;
pub(crate) const LIMIT_Z: f64 = HALF_Z - 1.2;
pub(crate) const HOME: Pos = Pos(-16., 0.4);
pub(crate) const BANK: f64 = 1.08;
pub(crate) const BRIDGES: [(f64, f64); 3] = [(-10., 1.8), (0., 2.4), (10., 1.8)];

// Between bends the channel is linear. These stations also correspond to
// the bank vertices of ridge.glb and crossings.glb.
const BENDS: [(f64, f64); 7] = [
    (2.4, 0.),
    (4.8, 1.12),
    (6., 1.2),
    (8.2, 0.),
    (11.8, 0.),
    (15., -1.65),
    (18., -1.1),
];
pub(crate) fn channel(z: f64) -> f64 {
    let depth = z.abs();
    if depth <= BENDS[0].0 {
        return 0.;
    }
    for pair in BENDS.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if depth <= b.0 {
            return z.signum() * (a.1 + (b.1 - a.1) * (depth - a.0) / (b.0 - a.0));
        }
    }
    z.signum() * BENDS[BENDS.len() - 1].1
}

pub(crate) fn on_land(p: Pos, radius: f64) -> bool {
    (p.0 - channel(p.1)).abs() >= BANK + radius
        || BRIDGES.iter().any(|&(z, w)| (p.1 - z).abs() + radius <= w)
}

pub(crate) fn landing(p: Pos, radius: f64) -> Pos {
    let p = p.clamp();
    if on_land(p, radius) {
        p
    } else {
        let mid = channel(p.1);
        Pos(mid + (BANK + radius + 0.02).copysign(p.0 - mid), p.1)
    }
}

// Split at every change in slope. A path with both ends on dry ground
// can still intersect the inside of a bend.
pub(crate) fn dry_segment(a: Pos, b: Pos, radius: f64) -> bool {
    let limit = BANK + radius + 1.65;
    if a.0.min(b.0) >= limit || a.0.max(b.0) <= -limit {
        return true;
    }
    let (a, b) = if a.1 <= b.1 { (a, b) } else { (b, a) };
    let mut start = Pos(a.0 - channel(a.1), a.1);
    let depths = BENDS
        .iter()
        .rev()
        .map(|v| -v.0)
        .chain(BENDS.iter().map(|v| v.0));
    for z in depths.filter(|&z| z > a.1 && z < b.1) {
        let end = Pos(a.0 + (b.0 - a.0) * (z - a.1) / (b.1 - a.1) - channel(z), z);
        if !dry_span(start, end, radius) {
            return false;
        }
        start = end;
    }
    dry_span(start, Pos(b.0 - channel(b.1), b.1), radius)
}

fn dry_span(a: Pos, b: Pos, radius: f64) -> bool {
    let edge = BANK + radius;
    if a.0.min(b.0) >= edge || a.0.max(b.0) <= -edge {
        return true;
    }
    let depth = |x: f64| a.1 + (b.1 - a.1) * ((x - a.0) / (b.0 - a.0)).clamp(0., 1.);
    let (near, far) = if a.0 == b.0 {
        (a.1, b.1)
    } else {
        (depth(-edge), depth(edge))
    };
    BRIDGES
        .iter()
        .any(|&(z, w)| (near - z).abs().max((far - z).abs()) + radius <= w)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    Beacon,
    Spring,
    Outpost,
    Caravan,
}

#[derive(Clone, Copy)]
pub(crate) struct Site {
    pub place: Place,
    pub pos: Pos,
    pub name: &'static str,
    pub known: bool,
    pub held: u32,
}

impl Site {
    pub const CAPTURE: u32 = 40;
    pub fn map() -> [Self; 4] {
        use Place::*;
        [
            (Beacon, Pos(-7.4, -10.8), "北岭烽台"),
            (Spring, Pos(-8.2, 10.65), "月辉泉"),
            (Outpost, Pos(7.5, -10.6), "矿场前哨"),
            (Caravan, Pos(9., 10.8), "失落商队"),
        ]
        .map(|(place, pos, name)| Self {
            place,
            pos,
            name,
            known: false,
            held: 0,
        })
    }
    pub fn claimed(self) -> bool {
        self.held == Self::CAPTURE
    }

    pub fn benefit(self) -> &'static str {
        match self.place {
            Place::Beacon => "持续照亮北桥",
            Place::Spring => "附近恢复生命和法力",
            Place::Outpost => "工匠就近交付资源",
            Place::Caravan => "赤金 +120  木材 +80",
        }
    }
}

impl Battle {
    pub fn explore(&mut self, bodies: &[Body]) {
        self.blue.vision.update(
            bodies,
            &self.sites,
            self.blue.heroes.each_ref().map(|h| h.sight()),
            self.night(),
        );
        // Ground items are static until this hero retrieves them. A
        // remembered chest is a valid destination even outside live sight.
        for d in &mut self.wilds.drops {
            d.known |= self.blue.vision.sees(d.pos);
        }
        for camp in &mut self.wilds.camps {
            if self.blue.vision.sees(camp.pos) {
                camp.known = true;
                camp.seen_cleared = camp.alive == 0;
            }
        }
        for i in 0..self.sites.len() {
            let site = &mut self.sites[i];
            if !site.known && self.blue.vision.sees(site.pos) {
                site.known = true;
                self.hint = format!(
                    "发现{}  ·  清敌后驻留 2 秒  ·  {}",
                    site.name,
                    site.benefit()
                );
            }
            if !site.claimed() {
                let present = site.known
                    && bodies.iter().any(|b| {
                        b.kind.friendly() && b.kind.mobile() && b.pos.dist(site.pos) <= 2.2
                    });
                let contested = bodies
                    .iter()
                    .any(|b| b.kind.hostile() && b.pos.dist(site.pos) < 3.6);
                if !present || contested {
                    site.held = 0;
                    continue;
                }
                site.held += 1;
                if !site.claimed() {
                    continue;
                }
                self.hint = format!("已控制{}  ·  {}", site.name, site.benefit());
                if site.place == Place::Caravan {
                    self.blue.gold += 120;
                    self.blue.stock += 80;
                }
                if site.place == Place::Beacon {
                    self.blue.vision.update(
                        bodies,
                        &self.sites,
                        self.blue.heroes.each_ref().map(|h| h.sight()),
                        self.night(),
                    );
                }
            }
        }
        if self.tick.is_multiple_of(20) {
            let Some(spring) = self
                .sites
                .iter()
                .find(|s| s.place == Place::Spring && s.claimed())
                .copied()
            else {
                return;
            };
            for b in bodies
                .iter()
                .filter(|b| b.kind.friendly() && b.kind.mobile() && b.pos.dist(spring.pos) <= 3.5)
            {
                if let Some(u) = self.edit(b.id) {
                    u.hp = (u.hp + 12).min(b.kind.max_hp());
                    if let Some(i) = b.kind.hero_index() {
                        self.blue.heroes[i].mana = (self.blue.heroes[i].mana + 8).min(100);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle::Kind;
    use crate::battle::Order;

    #[test]
    fn a_scout_claims_the_beacon_and_leaves_a_watch_on_the_bridge() {
        let mut b = Battle::new();
        let area = b.blue.vision.percent;
        let point = b.sites[0].pos;
        let bridge = Pos(2., -10.);
        assert!(!b.sites[0].known && !b.blue.vision.sees(bridge));
        b.input("n", Pos::default(), Pos::default());
        assert!(!b.blue.vision.sees(point));
        b.input("map-order", Pos::default(), point);
        for _ in 0..200 {
            b.step();
        }
        assert!(b.sites[0].claimed(), "{:?}", b.hero().unwrap().pos);
        b.input("map-order", Pos::default(), HOME);
        for _ in 0..180 {
            b.step();
        }
        assert!(b.hero().unwrap().pos.dist(HOME) < 3.);
        assert!(b.blue.vision.percent > area && b.blue.vision.sees(bridge));
    }

    #[test]
    fn river_paths_use_a_deck_and_water_orders_stop_at_the_bank() {
        let mut b = Battle::new();
        let body = b.hero().unwrap();
        let mut scout = body;
        let mut route = crate::routing::Route::default();
        let goal = Pos(6., -6.);
        scout.pos = Pos(-6., -6.);
        assert!(!dry_segment(scout.pos, goal, body.radius));
        let a = Pos(1.7, 2.);
        let c = Pos(1.7, 9.);
        assert!(on_land(a, body.radius) && on_land(c, body.radius));
        assert!(!dry_segment(a, c, body.radius));
        assert!(!dry_segment(c, a, body.radius));
        assert!(!dry_segment(Pos(0., 0.), Pos(0., 10.), body.radius));
        let mut crossed = false;
        for _ in 0..190 {
            let pos = route.advance(scout, goal, 0.115, &[scout]);
            assert!(on_land(pos, body.radius));
            if (pos.0 - channel(pos.1)).abs() < BANK {
                assert!((pos.1 + 10.).abs() < 1.8);
                crossed = true;
            }
            scout.pos = pos;
            if pos.dist(goal) < 0.16 {
                break;
            }
        }
        assert!(crossed && scout.pos.dist(goal) < 0.16);
        b.input("map-order", Pos::default(), Pos(channel(5.) - 0.25, 5.));
        let Order::Move(p) = b.edit(body.id).unwrap().order else {
            panic!("expected bank order")
        };
        assert!(p.0 < channel(p.1) - BANK && on_land(p, body.radius));
    }

    #[test]
    fn contested_caravan_needs_a_continuous_hold_and_pays_only_once() {
        let mut b = Battle::new();
        let mut hero = b.hero().unwrap();
        let gold = b.blue.gold;
        let wood = b.blue.stock;
        hero.pos = b.sites[3].pos;
        let guard = Body {
            kind: Kind::Raider,
            ..hero
        };
        for _ in 0..39 {
            b.explore(&[hero]);
        }
        assert_eq!(b.sites[3].held, 39);
        b.explore(&[hero, guard]);
        assert_eq!(b.sites[3].held, 0);
        for _ in 0..39 {
            b.explore(&[hero]);
        }
        assert_eq!((b.blue.gold, b.blue.stock), (gold, wood));
        for _ in 0..80 {
            b.explore(&[hero]);
        }
        assert_eq!((b.blue.gold, b.blue.stock), (gold + 120, wood + 80));
    }

    #[test]
    fn field_services_are_local_and_the_outpost_replaces_a_long_return_trip() {
        let mut b = Battle::new();
        let mut hero = b.hero().unwrap();
        b.blue.heroes[0].mana = 40;
        b.edit(hero.id).unwrap().hp = 40;
        b.sites[1].held = Site::CAPTURE;
        b.tick = 20;
        b.explore(&[hero]);
        assert_eq!(b.blue.heroes[0].mana, 40);
        hero.pos = b.sites[1].pos;
        b.explore(&[hero]);
        assert_eq!((b.blue.heroes[0].mana, b.edit(hero.id).unwrap().hp), (48, 52));

        let mut worker = b
            .bodies()
            .into_iter()
            .find(|v| v.kind == Kind::Worker)
            .unwrap();
        worker.pos = b.sites[2].pos;
        for _ in 0..40 {
            b.explore(&[worker]);
        }
        assert!(b.sites[2].claimed());
        let mine = b
            .bodies()
            .into_iter()
            .find(|v| v.kind == Kind::Mine && v.pos.0 > 0.)
            .unwrap();
        let unit = b.edit(worker.id).unwrap();
        unit.command(Order::Harvest(mine.id));
        unit.cargo = 20;
        unit.gold_cargo = true;
        let gold = b.blue.gold;
        b.world
            .get_mut(worker.id)
            .unwrap()
            .set_local(Some(worker.pos.transform()));
        b.step();
        assert_eq!(b.blue.gold, gold + 20);
    }
}
