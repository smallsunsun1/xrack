//! Sensors are sampled before script callbacks. Saving only their current
//! settings would lose a pending enter or exit when a callback flips a mask.
use super::{
    Area2D, Area3D, CollisionObject, GroundSurface, Hit2D, RayCast2D, RayCast3D, RayHit2D,
    RayHit3D, Sweep2D,
};
use crate::map::ObjectLayer;
use serde::{Deserialize, Serialize};
use std::io;
use xrack_ecs::{Entity, Resource, World};

#[derive(Resource)]
pub(super) struct Restored;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Observations {
    occupants: Option<Vec<Target>>,
    probe: Option<Probe>,
    volume: Option<Vec<Target>>,
    ray: Option<Probe>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    id: u32,
    area: bool,
    retired: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Probe {
    target: Target,
    sample: [u64; 7],
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Invalid saved physics observation",
    )
}

impl Target {
    fn capture(o: CollisionObject, layer: &ObjectLayer) -> Self {
        Self {
            id: o.id,
            area: o.area,
            retired: layer.entity(o.id) != Some(o.entity),
        }
    }

    fn restore(
        &self,
        w: &mut World,
        layer: &ObjectLayer,
        observer: Entity,
    ) -> io::Result<CollisionObject> {
        if self.id == 0 {
            return Err(invalid());
        }
        let entity = if self.retired {
            // A target can be removed between simulation steps. Allocate a
            // local dead generation so the queued exit cannot refer to a
            // replacement occupying the same slot or carrying the same ID.
            let dead = w.spawn(());
            w.despawn(dead);
            dead
        } else {
            layer
                .entity(self.id)
                .filter(|&e| e != observer)
                .ok_or_else(invalid)?
        };
        Ok(CollisionObject {
            id: self.id,
            area: self.area,
            entity,
        })
    }
}

impl Observations {
    /// Keep the previous sample across live scene replacement. Retire
    /// missing or repurposed targets so an exit cannot flag a new object.
    pub(crate) fn transfer(
        &mut self,
        old: &World,
        source: &ObjectLayer,
        w: &mut World,
        layer: &ObjectLayer,
        owner: Entity,
    ) -> io::Result<()> {
        if !w.has::<Area2D>(owner) {
            self.occupants = None;
        }
        if !w.has::<Area3D>(owner) {
            self.volume = None;
        }
        if !w.has::<RayCast2D>(owner) {
            self.probe = None;
        }
        if !w.has::<RayCast3D>(owner) {
            self.ray = None;
        }
        for target in self
            .occupants
            .iter_mut()
            .flatten()
            .chain(self.volume.iter_mut().flatten())
            .chain(self.probe.iter_mut().map(|v| &mut v.target))
            .chain(self.ray.iter_mut().map(|v| &mut v.target))
        {
            if target.id == 0 || target.retired {
                continue;
            }
            target.retired = source
                .entity(target.id)
                .and_then(|e| old.get::<crate::map::Placement>(e))
                .zip(
                    layer
                        .entity(target.id)
                        .and_then(|e| w.get::<crate::map::Placement>(e)),
                )
                .is_none_or(|(a, b)| a.kind != b.kind);
        }
        self.restore(w, layer, owner)
    }
    pub(crate) fn capture(w: &World, layer: &ObjectLayer, owner: Entity) -> Option<Box<Self>> {
        let area = w.get::<Area2D>(owner);
        let ray = w.get::<RayCast2D>(owner);
        let sensor = w.get::<Area3D>(owner);
        let cast = w.get::<RayCast3D>(owner);
        if area.is_none() && ray.is_none() && sensor.is_none() && cast.is_none() {
            return None;
        }
        let capture = |members: &[CollisionObject]| {
            members
                .iter()
                .filter(|m| m.id != 0)
                .map(|&m| Target::capture(m, layer))
                .collect()
        };
        let occupants = area.map(|a| capture(a.members()));
        let volume = sensor.map(|a| capture(a.members()));
        let probe = ray
            .and_then(|r| r.result)
            .filter(|r| r.hit.target.id != 0)
            .map(|h| {
                let c = h.hit.contact;
                Probe {
                    target: Target::capture(h.hit.target, layer),
                    sample: [
                        h.point[0],
                        h.point[1],
                        h.distance,
                        c.fraction,
                        c.normal[0],
                        c.normal[1],
                        c.penetration,
                    ]
                    .map(f64::to_bits),
                }
            });
        let ray = cast
            .and_then(|r| r.result)
            .filter(|h| h.target.id != 0 || w.has::<GroundSurface>(h.target.entity))
            .map(|h| {
                let [x, y, z] = h.point;
                let [a, b, c] = h.normal;
                Probe {
                    target: Target::capture(h.target, layer),
                    sample: [x, y, z, h.distance, a, b, c].map(f64::to_bits),
                }
            });
        Some(Box::new(Self {
            occupants,
            probe,
            volume,
            ray,
        }))
    }

    pub(crate) fn restore(
        &self,
        w: &mut World,
        layer: &ObjectLayer,
        owner: Entity,
    ) -> io::Result<()> {
        for (spatial, items) in [(true, &self.volume), (false, &self.occupants)] {
            let Some(members) = items else {
                continue;
            };
            if members.len() > crate::map::MAX_SCENE_OBJECTS * 2
                || members
                    .windows(2)
                    .any(|pair| (pair[0].id, pair[0].area) >= (pair[1].id, pair[1].area))
            {
                return Err(invalid());
            }
            let mut occupants = members
                .iter()
                .map(|k| k.restore(w, layer, owner))
                .collect::<io::Result<Vec<_>>>()?;
            occupants.sort_unstable();
            if spatial {
                w.get_mut::<Area3D>(owner).ok_or_else(invalid)?.members = occupants;
            } else {
                w.get_mut::<Area2D>(owner).ok_or_else(invalid)?.members = occupants;
            }
        }
        if let Some(r) = &self.ray {
            let sample = r.sample.map(f64::from_bits);
            let [x, y, z, distance, a, b, c] = sample;
            if !sample.into_iter().all(f64::is_finite)
                || distance < 0.
                || a.hypot(b).hypot(c) > 1.001
            {
                return Err(invalid());
            }
            let target = if r.target.id == 0 && !r.target.area {
                CollisionObject {
                    id: 0,
                    area: false,
                    entity: GroundSurface::entity(w),
                }
            } else {
                r.target.restore(w, layer, owner)?
            };
            w.get_mut::<RayCast3D>(owner).ok_or_else(invalid)?.result = Some(RayHit3D {
                target,
                point: [x, y, z],
                normal: [a, b, c],
                distance,
            });
        }
        if let Some(r) = &self.probe {
            let values = r.sample.map(f64::from_bits);
            let [x, z, distance, fraction, nx, nz, penetration] = values;
            if !values.into_iter().all(f64::is_finite)
                || distance < 0.
                || !(0. ..=1.).contains(&fraction)
                || (nx.hypot(nz) - 1.).abs() > 1e-6
                || penetration < -1e-9
            {
                return Err(invalid());
            }
            let contact = Sweep2D {
                fraction,
                normal: [nx, nz],
                penetration,
            };
            let target = r.target.restore(w, layer, owner)?;
            w.get_mut::<RayCast2D>(owner).ok_or_else(invalid)?.result = Some(RayHit2D {
                hit: Hit2D { target, contact },
                point: [x, z],
                distance,
            });
        }
        if w.resource::<Restored>().is_none() {
            w.insert_resource(Restored);
        }
        Ok(())
    }
}
