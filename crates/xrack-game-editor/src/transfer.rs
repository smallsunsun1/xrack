use super::{WorldMap, invalid, motion::rig, play};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};
use xrack_ecs::{AssetRef, Component, Reflect};
use xrack_game::motion::JointMap;
use xrack_runtime::{
    Quaternion3D as Q,
    scene3d::{
        AnimatedMesh, MeshAnimationProperty as Property, MeshAnimationTrack, MeshAsset,
        MeshAsset3D, MeshInterpolation, MeshNodeTransform,
    },
};

pub const NAME: &str = "Retarget";
#[derive(Clone, Default, Reflect, PartialEq)]
pub struct Pair {
    #[inspect(min = 0, max = 100)]
    pub influence: u32,
    pub from: u32,
    pub to: u32,
}
#[derive(Clone, Default, Component, Reflect, PartialEq)]
pub struct Mapping {
    pub source: AssetRef,
    pub input: String,
    pub output: String,
    pub target: String,
    #[inspect(min = 0, max = 100)]
    pub weight: i32,
    pub transfer_root: bool,
    /// Optional explicit target/source distance ratio. Automatic scaling uses
    /// the median length ratio of mapped bones, falling back to mesh extents.
    pub root_scale: Option<f64>,
    pub pairs: Vec<Pair>,
}

pub fn joints(mesh: &MeshAsset3D) -> Vec<(u32, String)> {
    let mut seen = BTreeSet::new();
    let mut rows = vec![];
    if let Some(rig) = rig(mesh) {
        for j in rig.skins().iter().flat_map(|s| &s.joints) {
            let key = rig.nodes()[j.node].source_node;
            if seen.insert(key) {
                let name = mesh.node_at(key.into()).name;
                rows.push((
                    key,
                    if name.is_empty() {
                        format!("#{key}")
                    } else {
                        name
                    },
                ));
            }
        }
    }
    rows
}
fn joint(rig: &AnimatedMesh, key: u32) -> io::Result<usize> {
    rig.skins()
        .iter()
        .flat_map(|s| &s.joints)
        .find(|j| rig.nodes()[j.node].source_node == key)
        .map(|j| j.node)
        .ok_or_else(|| invalid("Mapped bone removed"))
}
fn rotation(v: [f32; 4]) -> Q {
    let [x, y, z, w] = v.map(f64::from);
    Q::new(x, y, z, w)
}
fn rest(rig: &AnimatedMesh, i: usize) -> io::Result<(Q, Q)> {
    let local = |i: usize| match rig.nodes()[i].transform {
        MeshNodeTransform::Trs {
            rotation: q, scale, ..
        } if scale.iter().all(|v| *v > 0.) => Ok(rotation(q)),
        _ => Err(invalid("Retargeting requires positive TRS Bone")),
    };
    let mut parent = rig.nodes()[i].parent;
    let mut basis = Q::IDENTITY;
    while let Some(j) = parent {
        basis = basis.then(local(j)?);
        parent = rig.nodes()[j].parent;
    }
    Ok((local(i)?, basis))
}
pub fn slot(mesh: &MeshAsset3D, clip: &str) -> io::Result<usize> {
    mesh.animation_clip_selectors()
        .snapshot()
        .iter()
        .position(|v| v == clip)
        .ok_or_else(|| invalid("Retarget clip not found"))
}
fn root_ratio(values: &mut [f32]) -> Option<f32> {
    if values.is_empty() || values.iter().any(|v| !v.is_finite() || *v <= 0.) {
        return None;
    }
    values.sort_by(f32::total_cmp);
    let middle = values.len() / 2;
    let ratio = if values.len().is_multiple_of(2) {
        values[middle - 1] * 0.5 + values[middle] * 0.5
    } else {
        values[middle]
    };
    Some(ratio.clamp(0.01, 100.))
}

#[test]
fn retarget_distance_rejects_invalid_bones_and_ignores_outliers() {
    assert_eq!(root_ratio(&mut [0.5, 20., 0.5]), Some(0.5));
    assert_eq!(root_ratio(&mut [2., 1., 3., 4.]), Some(2.5));
    assert_eq!(root_ratio(&mut [f32::NAN]), None);
    assert_eq!(root_ratio(&mut []), None);
}

impl Mapping {
    pub fn automatic(&mut self, src: &MeshAsset3D, dst: &MeshAsset3D) {
        let a = joints(src);
        let b = joints(dst);
        self.pairs = xrack_game::motion::match_joint_names(&a, &b)
            .into_iter()
            .map(|(from, to)| Pair {
                from,
                to,
                influence: 100,
            })
            .take(xrack_ecs::MAX_LIST_ITEMS)
            .collect();
    }
    pub fn input_mesh<'a>(
        &self,
        assets: &'a BTreeMap<String, MeshAsset3D>,
    ) -> io::Result<&'a MeshAsset3D> {
        self.source
            .key()
            .and_then(|key| assets.get(key))
            .ok_or_else(|| invalid("Select a source model"))
    }
    pub fn bake(&self, src: &MeshAsset3D, dst: &MeshAsset3D, key: &str) -> io::Result<MeshAsset3D> {
        if self.target != key {
            return Err(invalid("Target model changed. Reset the skeleton mapping"));
        }
        let a = rig(src).ok_or_else(|| invalid("Source model has no skeleton"))?;
        let b = rig(dst).ok_or_else(|| invalid("Target has no skeleton"))?;
        let input = &a.clips()[slot(src, &self.input)?];
        let output = slot(dst, &self.output)?;
        let mut clips = b.clips().to_vec();
        let end = clips[output].duration();
        let duration = input.duration();
        if duration <= 0. || end <= 0. || !(1..=100).contains(&self.weight) {
            return Err(invalid(
                "Select a clip and set its weight between 1 and 100.",
            ));
        }
        if self.transfer_root {
            let roots = |rig: &AnimatedMesh, tracks: &[MeshAnimationTrack]| -> io::Result<usize> {
                let mut sources = tracks.iter().enumerate().filter(|(_, t)| {
                    t.property == Property::Translation && rig.nodes()[t.node].parent.is_none()
                });
                let (i, _) = sources
                    .next()
                    .ok_or_else(|| invalid("Source and target need root translation tracks"))?;
                if sources.next().is_some() {
                    return Err(invalid("Multiple root translation tracks"));
                }
                Ok(i)
            };
            let source = &input.tracks[roots(a, &input.tracks)?];
            let k = roots(b, &clips[output].tracks)?;
            let target = &clips[output].tracks[k];
            let from = source
                .sample_at(0.)
                .ok_or_else(|| invalid("No root translation"))?;
            let to = target
                .sample_at(0.)
                .ok_or_else(|| invalid("No target root translation"))?;
            let span = |mesh: &MeshAsset3D| {
                let s = mesh.bounds().size();
                s.x.max(s.y).max(s.z).max(0.0001) as f32
            };
            let ratio = if let Some(scale) = self.root_scale {
                if !(0.01..=100.).contains(&scale) {
                    return Err(invalid("Root translation scale must be within 0.01 to 100"));
                }
                scale as f32
            } else {
                let mut ratios = Vec::new();
                let length = |skeleton: &AnimatedMesh, node: usize| -> Option<f32> {
                    let node = &skeleton.nodes()[node];
                    node.parent?;
                    let MeshNodeTransform::Trs {
                        translation: [x, y, z],
                        ..
                    } = node.transform
                    else {
                        return None;
                    };
                    let len = x.hypot(y).hypot(z);
                    (len.is_finite() && len > 0.0001).then_some(len)
                };
                for pair in self.pairs.iter().filter(|p| p.influence != 0) {
                    if let (Some(from), Some(to)) = (
                        length(a, joint(a, pair.from)?),
                        length(b, joint(b, pair.to)?),
                    ) {
                        ratios.push(to / from);
                    }
                }
                root_ratio(&mut ratios).unwrap_or_else(|| span(dst) / span(src))
            };
            let n = ((end * 30.).ceil() as usize).clamp(1, 2048);
            let mut times = (0..=n)
                .map(|f| f as f32 / n as f32 * end)
                .collect::<Vec<_>>();
            times.extend(target.times.iter().copied());
            times.extend(source.times.iter().map(|t| t / duration * end));
            times.sort_by(f32::total_cmp);
            times.dedup();
            let mut values = Vec::with_capacity(times.len());
            for &t in &times {
                let input = source
                    .sample_at(t / end * duration)
                    .ok_or_else(|| invalid("Source root sample failed"))?;
                let mut v = target
                    .sample_at(t)
                    .ok_or_else(|| invalid("Target root sample failed"))?;
                for i in 0..3 {
                    v[i] +=
                        (to[i] + (input[i] - from[i]) * ratio - v[i]) * self.weight as f32 * 0.01;
                }
                values.push(v);
            }
            clips[output].tracks[k] = MeshAnimationTrack {
                node: target.node,
                property: Property::Translation,
                times,
                values,
                interpolation: MeshInterpolation::Linear,
            };
        }
        let mut seen = BTreeSet::new();
        let mut count = 0;
        for pair in &self.pairs {
            if !seen.insert(pair.to) {
                return Err(invalid("Map a target bone only once"));
            }
            if pair.influence > 100 {
                return Err(invalid("Joint influence must be between 0 and 100"));
            }
            let weight = f64::from(self.weight) * f64::from(pair.influence) / 10000.;
            let i = joint(a, pair.from)?;
            let j = joint(b, pair.to)?;
            if weight == 0. {
                continue;
            }
            let Some(t) = input
                .tracks
                .iter()
                .find(|t| t.node == i && t.property == Property::Rotation)
            else {
                continue;
            };
            let (source_rest, s) = rest(a, i)?;
            let (destination_rest, d) = rest(b, j)?;
            let map = JointMap {
                node: format!("#{}", pair.to),
                source_rest,
                destination_rest,
                basis: s.then(d.inverse()),
            };
            let prior = b.clips()[output]
                .tracks
                .iter()
                .find(|t| t.node == j && t.property == Property::Rotation);
            let steps = (duration.max(end) * 60.).ceil().clamp(1., 3600.) as usize;
            let mut times = if t.interpolation == MeshInterpolation::Step && weight == 1. {
                t.times.iter().map(|v| (*v / duration) * end).collect()
            } else {
                (0..=steps)
                    .map(|k| (k as f32 / steps as f32) * end)
                    .collect::<Vec<_>>()
            };
            times.dedup();
            let mut values = Vec::with_capacity(times.len());
            for (k, &at) in times.iter().enumerate() {
                let source_time = if t.interpolation == MeshInterpolation::Step && weight == 1. {
                    t.times[k]
                } else {
                    at / end * duration
                };
                let pose = rotation(
                    t.sample_at(source_time)
                        .ok_or_else(|| invalid("Cannot sample source bone"))?,
                );
                let original = prior
                    .and_then(|old| old.sample_at(at))
                    .map(rotation)
                    .unwrap_or(destination_rest);
                values.push(
                    original
                        .slerp(map.rotation(pose), weight)
                        .components()
                        .map(|x| x as f32),
                );
            }
            let tracks = &mut clips[output].tracks;
            tracks.retain(|t| t.node != j || t.property != Property::Rotation);
            tracks.push(MeshAnimationTrack {
                node: j,
                property: Property::Rotation,
                times,
                values,
                interpolation: if t.interpolation == MeshInterpolation::Step && weight == 1. {
                    MeshInterpolation::Step
                } else {
                    MeshInterpolation::Linear
                },
            });
            count += 1;
        }
        if count == 0 && !self.transfer_root {
            return Err(invalid("No valid rotation track mapped"));
        }
        let copy = b.with_clips(clips).map_err(invalid)?;
        let mut asset = dst.asset().ok_or_else(|| invalid("Model removed"))?;
        let mut levels = vec![];
        let mut alternatives = vec![];
        loop {
            match asset {
                MeshAsset::Variants(v) => {
                    alternatives = v.alternatives().to_vec();
                    asset = v.primary();
                }
                MeshAsset::Lods(v) => {
                    levels = v
                        .levels()
                        .iter()
                        .map(|l| (l.max_size, l.meshes.to_vec()))
                        .collect();
                    asset = v.primary();
                }
                _ => break,
            }
        }
        Ok(MeshAsset3D::new(
            MeshAsset::Animated(Arc::new(copy))
                .with_lods(levels)
                .with_material_variants(alternatives),
        ))
    }
}
pub fn base(
    map: &WorldMap,
    id: u32,
    name: &str,
    assets: &BTreeMap<String, MeshAsset3D>,
) -> io::Result<MeshAsset3D> {
    let dst = assets
        .get(name)
        .ok_or_else(|| invalid("Target model removed"))?;
    let Some(mapping) = play::read::<Mapping>(map, id, NAME) else {
        return Ok(dst.clone());
    };
    mapping.bake(mapping.input_mesh(assets)?, dst, name)
}
pub fn initial(assets: &BTreeMap<String, MeshAsset3D>, name: &str) -> Mapping {
    let Some(dst) = assets.get(name) else {
        return Mapping::default();
    };
    let Some((key, src)) = assets
        .iter()
        .filter(|(_, m)| !joints(m).is_empty())
        .min_by_key(|(key, _)| key.as_str() == name)
    else {
        return Mapping::default();
    };
    let mut mapping = Mapping {
        transfer_root: false,
        root_scale: None,
        target: name.to_owned(),
        source: AssetRef::new(key).unwrap_or_default(),
        weight: 100,
        input: src
            .animation_clip_selectors()
            .snapshot()
            .first()
            .cloned()
            .unwrap_or_default(),
        output: dst
            .animation_clip_selectors()
            .snapshot()
            .first()
            .cloned()
            .unwrap_or_default(),
        pairs: vec![],
    };
    mapping.automatic(src, dst);
    mapping
}
