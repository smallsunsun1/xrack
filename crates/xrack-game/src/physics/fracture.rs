//! Break pre-authored compound bodies into independently simulated pieces.
use super::*;
use xrack_ecs::Reflect;
#[derive(Component, Clone, Copy, Debug, Reflect)]
pub struct Bond {
    pub toughness: f64,
    pub damage: f64,
    pub fatigue: f64,
}
impl Default for Bond {
    fn default() -> Self {
        Self {
            toughness: 100.,
            damage: 0.,
            fatigue: 1.,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Broken {
    pub joint: Entity,
    pub a: Entity,
    pub b: Entity,
}
/// Apply an impulse reported by the contact solver or game logic. When a
/// bond fails the next fixed physics step removes its actual Rapier joint.
pub fn damage_bond(world: &mut World, entity: Entity, impulse: f64) -> Result<bool, &'static str> {
    let j = *world.get::<Joint>(entity).ok_or("missing joint")?;
    if !world.contains(j.first) || !world.contains(j.second) {
        return Err("missing fragment");
    }
    let mut b = *world.get::<Bond>(entity).ok_or("missing bond")?;
    if ![impulse, b.toughness, b.fatigue, b.damage]
        .into_iter()
        .all(|x| x >= 0. && x.is_finite())
        || b.toughness == 0.
    {
        return Err("invalid impact");
    }
    b.damage += impulse * b.fatigue;
    if b.damage >= b.toughness {
        world.remove::<Joint>(entity);
        world.remove::<Bond>(entity);
        world.send(Broken {
            joint: entity,
            a: j.first,
            b: j.second,
        });
        return Ok(true);
    }
    let _ = world.insert(entity, b);
    Ok(false)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fatigue_breaks_only_the_impacted_constraint() {
        let mut w = World::new();
        let a = w.spawn((Velocity::default(),));
        let b = w.spawn((Velocity::default(),));
        let id = w.spawn((
            Joint {
                first: a,
                second: b,
                anchor: Point3D::new(0., 0., 0.),
                spherical: false,
            },
            Bond::default(),
        ));
        assert!(damage_bond(&mut w, id, f64::NAN).is_err());
        assert!(!damage_bond(&mut w, id, 30.).unwrap());
        assert!(damage_bond(&mut w, id, 70.).unwrap());
        assert!(w.contains(a) && w.contains(b) && !w.has::<Joint>(id));
        assert!(damage_bond(&mut w, id, 1.).is_err());
        let tires = Tires::default();
        let inner = tires.steer(0.8, 2.7, 1., 0.);
        let outer = tires.steer(-0.8, 2.7, 1., 0.);
        assert!(inner > outer && tires.steer(0.8, 2.7, 1., 30.) < inner);
    }
}
