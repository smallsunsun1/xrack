//! Constraint solving and contact locks use sampled animation layers on
//! the owner thread. The resulting rotations feed Model3D on every host.
use crate::{WorldMap, invalid, motion::rig};
use std::io;
pub struct JointRotation {
    pub node: String,
    pub rotation: xrack_runtime::Quaternion3D,
    pub weight: f64,
}
use std::collections::{BTreeMap, BTreeSet};
use xrack_game::motion::{ControlRig, Effector, JointFrame, clamp_rotation, solve_body_with_poles};
use xrack_runtime::{
    Quaternion3D as Q,
    scene3d::{
        MeshAnimationBlend, MeshAnimationLayer, MeshAsset3D, MeshNodeTransform, MeshPlayback,
        Vector3D as V,
    },
};
pub const COMPONENT: &str = "ControlRig";

pub struct Space<'a> {
    pub map: &'a WorldMap,
    pub origin: [f64; 3],
    pub rotation: Q,
    pub scale: f64,
}
impl Space<'_> {
    fn contact(&self, point: [f64; 3], offset: i32) -> [f64; 3] {
        let [x, y, z] = self.origin;
        let d = self.rotation.rotate(V::new(
            point[0] * self.scale,
            point[1] * self.scale,
            point[2] * self.scale,
        ));
        let ground = self.map.scene.terrain.as_ref().map_or(0., |terrain| {
            let (width, depth, k) = crate::dimensions(self.map);
            let [nx, nz] = terrain.size().map(|n| n as f64 * terrain.spacing());
            terrain.elevation([(x + d.x) * k * nx / width, (z + d.z) * k * nz / depth])
        });
        let local =
            self.rotation
                .inverse()
                .rotate(V::new(d.x, ground + f64::from(offset) * 0.01 - y, d.z));
        [local.x, local.y, local.z].map(|v| v / self.scale)
    }
}
#[derive(Default)]
pub struct FootLocks {
    tick: u64,
    anchors: BTreeMap<u32, [f64; 3]>,
}
struct Support<'a> {
    feet: &'a [u32],
    weights: [f64; 2],
    total: f64,
}
fn support_weights<'a>(
    library: &'a xrack_game::motion::MotionMatching,
    motion: &MeshAnimationBlend,
    mix: Option<&super::blend::SpaceMix>,
) -> Support<'a> {
    let blend = motion.weight.clamp(0., 1.);
    let vertical = mix.map_or(0., |m| m.vertical_weight.clamp(0., 1.));
    let mut weights = [0.; 2];
    let mut total = 0.;
    let mut vote = |name: &str, time: f64, weight: f64| {
        if let Some(g) = library.clips.iter().find(|g| g.clip == name) {
            let mask = g.contacts_at(time);
            total += weight;
            for (bit, v) in weights.iter_mut().enumerate() {
                if mask & (1 << bit) != 0 {
                    *v += weight;
                }
            }
        }
    };
    vote(
        &motion.from.clip,
        motion.from.time,
        (1. - blend) * (1. - vertical),
    );
    vote(&motion.to.clip, motion.to.time, blend * (1. - vertical));
    if let Some(m) = mix {
        vote(&m.vertical, m.vertical_time, vertical);
    }
    Support {
        feet: &library.feet,
        weights,
        total,
    }
}
impl FootLocks {
    fn apply(
        &mut self,
        goals: &mut ControlRig,
        mesh: &MeshAsset3D,
        motion: &MeshAnimationBlend,
        space: &Space<'_>,
        contact: Support<'_>,
        tick: u64,
    ) -> io::Result<()> {
        if tick < self.tick || tick.saturating_sub(self.tick) > 1 {
            self.anchors.clear();
        }
        self.tick = tick;
        let Support {
            feet,
            weights,
            total,
        } = contact;
        if total < 0.001 {
            self.anchors.clear();
            return Ok(());
        }
        let skel = rig(mesh).ok_or_else(|| invalid("Missing skeleton"))?;
        let transforms = skel.sampled_transforms(motion);
        goals.contacts.retain_mut(|goal| {
            let Some(bit) = feet.iter().position(|&node| node == goal.node) else {
                return true;
            };
            if !goal.ground {
                return true;
            }
            let threshold = if self.anchors.contains_key(&goal.node) {
                0.4
            } else {
                0.6
            };
            if weights.get(bit).copied().unwrap_or_default() < threshold * total {
                self.anchors.remove(&goal.node);
                return false;
            }
            let Some(p) = skel
                .nodes()
                .iter()
                .position(|n| n.source_node == goal.node)
                .and_then(|i| transforms[i])
                .map(|t| t.origin())
            else {
                return true;
            };
            let target = space.contact([p.x, p.y, p.z], goal.offset_cm);
            let desired = space.rotation.rotate(V::new(
                target[0] * space.scale,
                target[1] * space.scale,
                target[2] * space.scale,
            ));
            let [x, y, z] = space.origin;
            let point = [x + desired.x, y + desired.y, z + desired.z];
            let anchor = self.anchors.entry(goal.node).or_insert(point);
            if (point[0] - anchor[0]).hypot(point[2] - anchor[2]) > space.scale * 0.5
                || (point[1] - anchor[1]).abs() > space.scale * 0.4
            {
                *anchor = point;
            }
            let local = space.rotation.inverse().rotate(V::new(
                anchor[0] - x,
                anchor[1] - y,
                anchor[2] - z,
            ));
            goal.target = [local.x, local.y, local.z].map(|v| v / space.scale);
            goal.ground = false;
            true
        });
        Ok(())
    }
}
pub(crate) struct Solution {
    pub(crate) local: BTreeMap<u32, Q>,
    #[cfg(feature = "desktop")]
    pub(crate) residual: f64,
    pub(crate) lift: f64,
}
pub(crate) fn solve(
    profile: &ControlRig,
    mesh: &MeshAsset3D,
    motion: &MeshAnimationBlend,
    space: &Space<'_>,
    live: bool,
) -> io::Result<Solution> {
    let skel = rig(mesh).ok_or_else(|| invalid("Rigged model required"))?;
    let index = |key: u32| {
        skel.nodes()
            .iter()
            .position(|n| n.source_node == key)
            .ok_or_else(|| invalid("Constraint bone removed"))
    };
    let refs = profile
        .contacts
        .iter()
        .map(|f| f.node)
        .chain(profile.limits.iter().map(|l| l.node))
        .chain(profile.drivers.iter().flat_map(|d| [d.source, d.target]));
    let mut members = BTreeSet::new();
    for source in refs {
        let mut cursor = Some(index(source)?);
        while let Some(i) = cursor {
            if !members.insert(i) {
                break;
            }
            cursor = skel.nodes()[i].parent;
        }
    }
    if members.is_empty() {
        return Err(invalid("Set constraints first"));
    }
    let transforms = skel.sampled_transforms(motion);
    let mut slots = BTreeMap::new();
    let mut parents = Vec::new();
    let mut frames = Vec::new();
    let mut rest = Vec::new();
    let mut keys = Vec::new();
    for i in members {
        let n = &skel.nodes()[i];
        parents.push(n.parent.map(|p| slots[&skel.nodes()[p].source_node]));
        let tr = transforms[i].ok_or_else(|| invalid("Cannot sample constraint node"))?;
        frames.push(from_axes(
            tr.origin(),
            [tr.basis_x(), tr.basis_y(), tr.basis_z()],
        )?);
        let MeshNodeTransform::Trs { rotation, .. } = n.transform else {
            return Err(invalid("Joint requires TRS Transform"));
        };
        let [x, y, z, w] = rotation.map(f64::from);
        rest.push(Q::new(x, y, z, w));
        slots.insert(n.source_node, keys.len());
        keys.push(n.source_node);
    }
    let mut goals = profile
        .contacts
        .iter()
        .map(|f| {
            let tip = slots[&f.node];
            Effector {
                tip,
                depth: f.links as usize,
                target: if f.ground {
                    space.contact(frames[tip].origin, f.offset_cm)
                } else {
                    f.target
                },
                weight: f64::from(f.weight) / 100.,
            }
        })
        .collect::<Vec<_>>();
    let lift = if live && profile.balance_cm > 0 && space.scale > 0. {
        let axis = space.rotation.inverse().rotate(V::new(0., 1., 0.));
        let up = [axis.x, axis.y, axis.z];
        let delta = xrack_game::motion::balance_offset(
            &frames,
            &parents,
            &goals,
            up,
            f64::from(profile.balance_cm.min(40)) * 0.01 / space.scale,
        )
        .ok_or_else(|| invalid("Invalid balance constraint"))?;
        for g in &mut goals {
            for (v, a) in g.target.iter_mut().zip(up) {
                *v -= a * delta;
            }
        }
        delta * space.scale
    } else {
        0.
    };
    let limits = profile
        .limits
        .iter()
        .map(|l| {
            let i = slots[&l.node];
            (i, (rest[i], f64::from(l.degrees)))
        })
        .collect();
    let mut poles = BTreeMap::new();
    for goal in profile.contacts.iter().filter(|g| g.pole != 0) {
        if goal.links != 2 || goal.pole.unsigned_abs() > 3 {
            return Err(invalid("Select a two-link chain and a valid pole axis"));
        }
        let mut direction = [0.; 3];
        direction[goal.pole.unsigned_abs() as usize - 1] = f64::from(goal.pole.signum());
        poles.insert(slots[&goal.node], direction);
    }
    let mut result =
        solve_body_with_poles(&frames, &parents, &goals, &limits, &poles).ok_or_else(|| {
            invalid("Cannot solve. Check chain length, bone lengths and duplicate targets.")
        })?;
    for d in profile
        .driver_order()
        .ok_or_else(|| invalid("Cycle or duplicate rotation target"))?
    {
        let a = slots[&d.source];
        let b = slots[&d.target];
        let delta = result.local[a].then(rest[a].inverse());
        let mut local = result.local[b].slerp(delta.then(rest[b]), f64::from(d.weight) / 100.);
        if let Some(&(ref_pose, degrees)) = limits.get(&b) {
            local = clamp_rotation(ref_pose, local, degrees);
        }
        result.local[b] = local;
        result.changed.insert(b);
    }
    let local = result
        .changed
        .into_iter()
        .map(|i| (keys[i], result.local[i]))
        .collect();
    Ok(Solution {
        local,
        #[cfg(feature = "desktop")]
        residual: result.residual,
        lift,
    })
}

pub fn validate(map: &WorldMap, profile: &ControlRig, model: &MeshAsset3D) -> io::Result<()> {
    if profile.contacts.is_empty()
        && profile.drivers.is_empty()
        && profile.limits.is_empty()
        && !profile.live
    {
        return Ok(());
    }
    let motion = MeshAnimationBlend::default();
    let space = Space {
        map,
        origin: [0.; 3],
        rotation: Q::IDENTITY,
        scale: 1.,
    };
    solve(profile, model, &motion, &space, false).map(drop)
}

/// Construct the exact pose input used by animation sampling before
/// procedural constraints or presentation-only bone overrides.
pub fn mesh_blend(
    sample: &xrack_game::animation::ClipSample<'_>,
    mix: Option<&super::blend::SpaceMix>,
    layers: &[xrack_game::animation::LayerSample],
) -> MeshAnimationBlend {
    let play = |clip: &str, time, looping| MeshPlayback {
        clip: clip.to_string(),
        time,
        looping,
    };
    let layers = layers
        .iter()
        .filter_map(|l| {
            MeshAnimationLayer::new(
                play(&l.clip, l.time, l.looping),
                l.root.clone(),
                l.weight,
                l.mode.name(),
            )
        })
        .collect();
    if let Some(m) = mix {
        MeshAnimationBlend {
            from: play(&m.center, m.base_time, true),
            to: play(&m.side, m.side_time, true),
            weight: m.side_weight,
            layers,
            ..Default::default()
        }
    } else {
        MeshAnimationBlend {
            from: play(sample.source, sample.source_time, sample.source_loop),
            to: play(sample.target, sample.target_time, sample.target_loop),
            weight: sample.blend,
            layers,
            ..Default::default()
        }
    }
}

pub fn live(
    profile: &ControlRig,
    mesh: &MeshAsset3D,
    sample: &xrack_game::animation::ClipSample<'_>,
    mix: Option<&super::blend::SpaceMix>,
    layers: &[xrack_game::animation::LayerSample],
    space: Space<'_>,
    contact: Option<(&mut FootLocks, &xrack_game::motion::MotionMatching, u64)>,
) -> io::Result<(Vec<JointRotation>, f64)> {
    let motion = mesh_blend(sample, mix, layers);
    let mut locked;
    let profile = if let Some((locks, library, tick)) = contact {
        locked = profile.clone();
        let support = support_weights(library, &motion, mix);
        locks.apply(&mut locked, mesh, &motion, &space, support, tick)?;
        &locked
    } else {
        profile
    };
    let solution = solve(profile, mesh, &motion, &space, true)?;
    Ok((
        solution
            .local
            .into_iter()
            .map(|(key, rotation)| JointRotation {
                node: format!("#{key}"),
                rotation,
                weight: 1.,
            })
            .collect(),
        solution.lift,
    ))
}

pub(crate) fn from_axes(
    origin: xrack_runtime::Point3D,
    [x, y, z]: [V; 3],
) -> io::Result<JointFrame> {
    let length = |v: V| v.x.hypot(v.y).hypot(v.z);
    let dot = |a: V, b: V| a.x * b.x + a.y * b.y + a.z * b.z;
    let s = length(x);
    let cross = V::new(
        x.y * y.z - x.z * y.y,
        x.z * y.x - x.x * y.z,
        x.x * y.y - x.y * y.x,
    );
    if s < 1e-6
        || dot(cross, z) <= 0.
        || [y, z].iter().any(|&v| (length(v) - s).abs() > s * 1e-4)
        || [dot(x, y), dot(y, z), dot(x, z)]
            .iter()
            .any(|v| v.abs() > s * s * 1e-4)
    {
        return Err(invalid(
            "Bone editing requires positive, uniformly scaled chain",
        ));
    }
    Ok(JointFrame {
        origin: [origin.x, origin.y, origin.z],
        rotation: Q::look_rotation(V::new(-z.x, -z.y, -z.z), y),
    })
}
