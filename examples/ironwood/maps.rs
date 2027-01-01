//! A scenario records one bank in Tiled pixels. Rotating around the map
//! centre yields the other bank. The authored terrain fixes the two keeps.
use crate::{
    battle::{
        Battle,
        Kind::{self, *},
        Pos,
    },
    frontier::{HOME, LIMIT_X, LIMIT_Z},
    routing,
    skirmish::{Arena, Bot, Side},
    wilds::{self, Item, Relic},
};
use std::{io, sync::Arc};
use xrack_game::map::{Placement, WorldMap};

pub const SITES: [&str; 4] = ["beacon", "spring", "outpost", "caravan"];
pub const CAMPS: [&str; 3] = ["camp1", "camp2", "camp3"];
pub const ARMY: [(&str, Kind, usize); 9] = [
    ("keep", Keep, 1),
    ("tower", Tower, 1),
    ("guard", Guard, 2),
    ("mystic", Mystic, 1),
    ("worker", Worker, 2),
    ("hero", Champion, 1),
    ("mine", Mine, 0),
    ("frostcaller", Oracle, 0),
    ("ranger", Ranger, 0),
];

pub fn position(point: &Placement) -> Pos {
    Pos(
        (f64::from(point.at[0]) - 3000.) / 100.,
        (f64::from(point.at[1]) - 1800.) / 100.,
    )
}
pub fn pixel(p: Pos) -> [u32; 2] {
    [
        (p.0 * 100. + 3000.).round() as u32,
        (p.1 * 100. + 1800.).round() as u32,
    ]
}
pub fn west(p: Pos) -> Pos {
    if p.0 > 0. { Side::East.position(p) } else { p }
}
pub(crate) fn is_actor(kind: &str) -> bool {
    kind == "actor" || kind.ends_with(".glb") || kind.ends_with(".gltf") || kind.ends_with(".obj")
}
pub(crate) fn unit(s: &str) -> Option<Kind> {
    if s == "wood" {
        Some(Wood)
    } else {
        ARMY.iter().find(|entry| entry.0 == s).map(|entry| entry.1)
    }
}
#[cfg(feature = "studio")]
pub fn label(class: &str) -> &str {
    match class {
        "chest" => "Supply chest",
        "camp1" => "Tier 1 camp",
        "camp2" => "Tier 2 camp",
        "camp3" => "Tier 3 camp",
        "beacon" => "Beacon",
        "spring" => "Moonspring",
        "outpost" => "Mine outpost",
        "caravan" => "Caravan",
        _ => match unit(class) {
            Some(k) => k.name(),
            None => class,
        },
    }
}
pub fn tier(s: &str) -> Option<u8> {
    CAMPS.iter().position(|&c| c == s).map(|i| i as u8)
}
fn error(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub fn template(arena: Arena) -> io::Result<WorldMap> {
    let b = Battle::skirmish(1, arena, Bot::Passive);
    let mut map = WorldMap::new([60, 36], [100, 100])?;
    for (kind, p) in b.western_layout() {
        let class = if kind == Wood {
            "wood"
        } else {
            ARMY.iter()
                .find(|e| e.1 == kind)
                .ok_or_else(|| error("Unknown starting unit"))?
                .0
        };
        map.place(class, pixel(p))?;
    }
    for camp in b.wilds.camps.iter().step_by(2) {
        map.place(CAMPS[camp.tier as usize], pixel(camp.pos))?;
    }
    for (site, class) in b.sites.iter().zip(SITES) {
        map.place(class, pixel(west(site.pos)))?;
    }
    Ok(map)
}

/// Validated entry point for authored matches, replays and spectators.
#[derive(Debug)]
pub struct Scenario(WorldMap, pub Option<crate::balance::Rules>);
impl Scenario {
    pub fn map(&self) -> &WorldMap {
        &self.0
    }
    pub fn new(map: WorldMap) -> io::Result<Arc<Self>> {
        validate(&map)?;
        let rules = crate::balance::read(&map)?;
        Ok(Arc::new(Self(map, rules)))
    }
    pub fn populate(&self, b: &mut Battle) -> Vec<(Kind, Pos)> {
        let mut layout = Vec::new();
        let mut group = 0;
        for o in &self.0.objects {
            let p = position(o);
            if let Some(k) = unit(&o.kind) {
                layout.push((k, p));
            } else if let Some(t) = tier(&o.kind) {
                for (i, side) in Side::ALL.into_iter().enumerate() {
                    let camp = &mut b.wilds.camps[2 * group + i];
                    camp.pos = side.position(p);
                    camp.warning = camp.pos;
                    camp.tier = t;
                    camp.alive = 2 + usize::from(t);
                }
                group += 1;
            } else if let Some(i) = SITES.iter().position(|&s| s == o.kind) {
                for site in [i, i + 4] {
                    let original = b.sites[site].pos;
                    b.sites[site].pos = if original.0 < 0. {
                        p
                    } else {
                        Side::East.position(p)
                    };
                }
            } else if o.kind == "chest" {
                for side in Side::ALL {
                    b.wilds.leave(
                        Item {
                            relic: Relic::Tonic,
                            tier: 0,
                        },
                        side.position(p),
                    );
                }
            }
        }
        layout
    }
}

fn navigation(map: &WorldMap) -> io::Result<xrack_game::navigation::NavGrid> {
    let mut nav = routing::grid().ok_or_else(|| error("Cannot build navigation grid"))?;
    for point in &map.objects {
        if let Some(k) = unit(&point.kind)
            && !k.mobile()
        {
            for side in Side::ALL {
                let p = side.position(position(point));
                nav.block_disc([p.0, p.1], Champion.radius() + k.radius() + 0.04);
            }
        }
    }
    Ok(nav)
}

pub(crate) fn needs_host(map: &WorldMap, mesh: impl Fn(&str) -> bool) -> bool {
    map.objects.iter().any(|object| {
        is_actor(&object.kind)
            || mesh(&object.kind)
            || map
                .scene
                .components(object.id)
                .is_some_and(|data| data.keys().any(|k| k != crate::balance::NAME))
    })
}

#[cfg(test)]
pub(crate) fn probe(map: &WorldMap, from: Pos, goal: Pos) -> io::Result<(Vec<Pos>, bool)> {
    let origin = if from.dist(goal) < 0.2 {
        let hero = map
            .objects
            .iter()
            .find(|o| o.kind == "hero")
            .ok_or_else(|| error("Hero spawn missing"))?;
        position(hero)
    } else {
        from
    };
    let agent = Champion.radius();
    if [origin, goal]
        .iter()
        .any(|p| p.0.abs() > LIMIT_X || p.1.abs() > LIMIT_Z)
    {
        return Err(error("Path endpoint outside battlefield"));
    }
    let surface = crate::terrain::Ground(map.scene.terrain.clone().map(Arc::new));
    let nav = navigation(map)?;
    let open = |[x, z]: [f64; 2]| surface.land(Pos(x, z), agent);
    if !nav.is_open([origin.0, origin.1], open) {
        return Err(error("Start blocked. Choose open ground"));
    }
    let path = nav
        .path_toward(
            [origin.0, origin.1],
            [goal.0, goal.1],
            open,
            |[x, z], [a, b]| surface.cross(Pos(x, z), Pos(a, b), agent),
        )
        .ok_or_else(|| error("Invalid start"))?;
    let route: Vec<_> = path.into_iter().map(|[x, z]| Pos(x, z)).collect();
    let reached = nav.is_open([goal.0, goal.1], open)
        && route.last().is_some_and(|point| point.dist(goal) < 0.29);
    Ok((route, reached))
}

pub fn validate(map: &WorldMap) -> io::Result<()> {
    map.validate()?;
    crate::realm::validate(&map.scene.missions)?;
    let max_mana = if crate::balance::read(map)?.is_some() {
        crate::heroes::MELEE_MANA
    } else {
        100
    };
    for (name, ability) in &map.scene.abilities {
        if !crate::heroes::SKILLS.iter().any(|entry| entry.0 == name)
            || ability.cost > max_mana
            || !(20..=2400).contains(&ability.cooldown)
        {
            return Err(error(
                "Ability cost exceeds the mana pool or cooldown is outside 1–120 seconds.",
            ));
        }
    }
    if let Some(t) = &map.scene.terrain {
        crate::terrain::check(t)?;
    }
    if map.tiles != [60, 36] || map.tile_size != [100, 100] || map.objects.len() > 256 {
        return Err(error(
            "Requires 60 × 36 Map, tiles wide 100, Limit 256 mirrored points",
        ));
    }
    let count = |s: &str| map.objects.iter().filter(|o| o.kind == s).count();
    for (class, kind, required) in ARMY {
        if required == 0 && kind.hero_index().is_some() && count(class) > 1 {
            return Err(error(format!("Only one {class} per side is allowed")));
        }
        if required > 0 && count(class) != required {
            return Err(error(format!("{class} Count must be {required}")));
        }
    }
    if SITES.iter().any(|s| count(s) != 1)
        || map
            .objects
            .iter()
            .filter(|o| tier(&o.kind).is_some())
            .count()
            != 4
    {
        return Err(error(
            "Requires four camp pairs and one pair of each outpost type",
        ));
    }
    let mut discs: Vec<(Pos, f64, u32)> = Vec::new();
    let surface = crate::terrain::Ground(map.scene.terrain.clone().map(Arc::new));
    let nav = navigation(map)?;
    let mut start = HOME;
    let mut essential = Vec::new();
    let mut nearby = [false; 2];
    let agent = Champion.radius();
    for o in &map.objects {
        let p = position(o);
        if p.0 >= 0. {
            return Err(error(
                "Place on the west bank. The east bank mirrors it by rotation.",
            ));
        }
        let mut add = |q: Pos, r: f64| -> io::Result<()> {
            if q.0.abs() + r > LIMIT_X + 0.001
                || q.1.abs() + r > LIMIT_Z + 0.001
                || q.0 + r >= 0.
                || !surface.land(q, r)
                || !surface.land(Side::East.position(q), r)
            {
                return Err(error(format!(
                    "Point #{} lies outside the map, in water or across the center.",
                    o.id
                )));
            }
            if let Some((_, _, other)) = discs
                .iter()
                .find(|(c, radius, _)| c.dist(q) + 0.001 < r + radius)
            {
                return Err(error(format!(
                    "points #{} and #{} footprints overlap",
                    o.id, other
                )));
            }
            discs.push((q, r, o.id));
            Ok(())
        };
        if let Some(k) = unit(&o.kind) {
            if k == Keep && p != HOME {
                return Err(error("Keep anchor is fixed"));
            }
            add(p, k.radius())?;
            if k == Champion {
                start = p;
            }
            if k.mobile() {
                essential.push((p, 0.65, o.id));
            }
            if k.resource() && p.dist(HOME) < 8. {
                nearby[usize::from(k == Mine)] = true;
            }
            if k == Mine {
                essential.push((p, 1.85, o.id));
            }
        } else if let Some(t) = tier(&o.kind) {
            for (k, q) in wilds::guards(p, t, false) {
                add(q, k.radius())?
            }
            essential.push((p, 1.8, o.id));
        } else if is_actor(&o.kind) {
            // Studio actors use the shared physics world.
            add(p, 0.15)?;
        } else if SITES.contains(&o.kind.as_str()) || o.kind == "chest" {
            add(p, if o.kind == "chest" { 0.32 } else { 0.8 })?;
            essential.push((p, if o.kind == "chest" { 0.65 } else { 1.7 }, o.id));
        } else {
            return Err(error(format!("Unsupported map object {}", o.kind)));
        }
    }
    if nearby != [true, true] {
        return Err(error("Keep 8 tiles must contain gold and trees"));
    }
    let reach = nav.reachable(
        [start.0, start.1],
        |[x, z]| surface.land(Pos(x, z), agent),
        |[x, z], [a, b]| surface.cross(Pos(x, z), Pos(a, b), agent),
    );
    if !map.objects.iter().any(|o| {
        o.kind == "wood" && {
            let p = position(o);
            p.dist(HOME) < 8. && reach.near([p.0, p.1], 1.15)
        }
    }) {
        return Err(error("Keep at least one harvestable tree near the keep"));
    }
    essential.push((HOME, 2.15, 0));
    for (p, r, id) in essential {
        for side in Side::ALL {
            let q = side.position(p);
            if !reach.near([q.0, q.1], r) {
                return Err(error(format!(
                    "Point #{id} is unreachable. Check trees and mines."
                )));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_invalid_armies_overlaps_and_enclosed_exits() -> io::Result<()> {
        let mut map = template(Arena::Ford)?;
        let mut broken = map.clone();
        broken.objects.retain(|o| o.kind != "hero");
        assert!(validate(&broken).is_err());
        let id = map.place("mine", pixel(HOME))?;
        assert!(validate(&map).is_err());
        map.remove(id);
        let id = map.place("wood", pixel(Pos(-0.1, 6.)))?;
        assert!(validate(&map).is_err());
        map.remove(id);
        let hero = position(map.objects.iter().find(|o| o.kind == "hero").unwrap());
        for i in 0..6 {
            let t = i as f64 * std::f64::consts::TAU / 6.;
            map.place(
                "wood",
                pixel(Pos(hero.0 + t.cos() * 1.06, hero.1 + t.sin() * 1.06)),
            )?;
        }
        assert!(validate(&map).is_err());
        Ok(())
    }

    #[test]
    fn custom_route_stays_on_land_and_reports_blocked_goals() -> io::Result<()> {
        let map = template(Arena::Ford)?;
        assert!(probe(&map, Pos(-5., 6.), Pos(5., 6.)).is_err());
        let (path, arrived) = probe(&map, Pos(-6., 2.8), Pos(6., 2.8))?;
        assert!(arrived);
        assert!(path.windows(2).all(|pair| crate::frontier::dry_segment(
            pair[0],
            pair[1],
            Champion.radius()
        )));
        let (_, arrived) = probe(&map, Pos(-5., 0.), HOME)?;
        assert!(!arrived);
        Ok(())
    }

    #[test]
    fn mirrored_templates_play_and_round_trip() -> io::Result<()> {
        for arena in Arena::ALL {
            let layout = template(arena)?;
            let restored = WorldMap::from_tiled(&layout.to_tiled()?)?;
            assert_eq!(layout, restored);
            let map = Scenario::new(restored)?;
            let b = Battle::from_layout(7, Arena::Custom, Bot::Normal, Some(map));
            let builtin = Battle::skirmish(7, arena, Bot::Normal);
            assert_eq!(b.bodies().len(), builtin.bodies().len());
            for (a, b) in b.bodies().iter().zip(builtin.bodies()) {
                assert_eq!(a.kind, b.kind);
                assert!(a.pos.dist(b.pos) < 1e-6);
            }
        }
        Ok(())
    }
}
