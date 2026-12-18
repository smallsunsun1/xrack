//! A saved rotation mapping references the raw source asset. Always rebuild
//! from the two imports before applying the destination's local ClipEdits.
use super::{
    BenchData, Editor, Entry, Inspection, Studio, WorldMap, invalid, motion::rig, play, row,
};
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

pub(crate) const NAME: &str = "Retarget";
#[derive(Clone, Default, Reflect, PartialEq)]
pub(crate) struct Pair {
    pub from: u32,
    pub to: u32,
}
#[derive(Clone, Default, Component, Reflect, PartialEq)]
pub(crate) struct Mapping {
    pub source: AssetRef,
    pub input: String,
    pub output: String,
    pub target: String,
    #[inspect(min = 0, max = 100)]
    pub weight: i32,
    pub transfer_root: bool,
    pub pairs: Vec<Pair>,
}

pub(super) fn joints(mesh: &MeshAsset3D) -> Vec<(u32, String)> {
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
fn slot(mesh: &MeshAsset3D, clip: &str) -> io::Result<usize> {
    mesh.animation_clip_selectors()
        .snapshot()
        .iter()
        .position(|v| v == clip)
        .ok_or_else(|| invalid("Retarget clip not found"))
}
impl Mapping {
    fn automatic(&mut self, src: &MeshAsset3D, dst: &MeshAsset3D) {
        let a = joints(src);
        let b = joints(dst);
        self.pairs = xrack_game::motion::match_joint_names(&a, &b)
            .into_iter()
            .map(|(from, to)| Pair { from, to })
            .take(xrack_ecs::MAX_LIST_ITEMS)
            .collect();
    }
    fn input_mesh<'a>(
        &self,
        assets: &'a BTreeMap<String, MeshAsset3D>,
    ) -> io::Result<&'a MeshAsset3D> {
        self.source
            .key()
            .and_then(|key| assets.get(key))
            .ok_or_else(|| invalid("Select a source model"))
    }
    fn bake(&self, src: &MeshAsset3D, dst: &MeshAsset3D, key: &str) -> io::Result<MeshAsset3D> {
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
            let ratio = span(dst) / span(src);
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
            let i = joint(a, pair.from)?;
            let j = joint(b, pair.to)?;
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
            let mut times = if t.interpolation == MeshInterpolation::Step && self.weight == 100 {
                t.times.iter().map(|v| (*v / duration) * end).collect()
            } else {
                (0..=steps)
                    .map(|k| (k as f32 / steps as f32) * end)
                    .collect::<Vec<_>>()
            };
            times.dedup();
            let mut values = Vec::with_capacity(times.len());
            for (k, &at) in times.iter().enumerate() {
                let source_time =
                    if t.interpolation == MeshInterpolation::Step && self.weight == 100 {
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
                        .slerp(map.rotation(pose), self.weight as f64 * 0.01)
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
                interpolation: if t.interpolation == MeshInterpolation::Step && self.weight == 100 {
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
pub(crate) fn base(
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
pub(super) fn initial(assets: &BTreeMap<String, MeshAsset3D>, name: &str) -> Mapping {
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

impl Editor {
    pub(super) fn publish_transfer(
        &self,
        data: &mut BenchData,
        rows: &mut Vec<Entry>,
        lines: &mut Vec<Entry>,
    ) {
        let b = &self.bench;
        let m = &b.mapping;
        for (i, (key, mesh)) in self.assets.iter().enumerate() {
            if !joints(mesh).is_empty() {
                row(
                    rows,
                    i as i64,
                    key.clone(),
                    m.source.key() == Some(key.as_str()),
                );
            }
        }
        let Some(dst) = self.assets.get(&data.asset_name) else {
            data.info = "Select an object with a rigged model".into();
            return;
        };
        let Ok(src) = m.input_mesh(&self.assets) else {
            return;
        };
        let names = joints(src);
        let targets = joints(dst);
        for (i, (key, label)) in targets.iter().enumerate() {
            let pair = m.pairs.iter().find(|p| p.to == *key);
            let source = pair
                .and_then(|p| names.iter().find(|t| t.0 == p.from))
                .map_or("—", |t| t.1.as_str());
            row(
                lines,
                i as i64,
                format!("{source}  →  {label}"),
                b.joint_slot == i,
            );
        }
        data.stats = format!(
            "Mapped {} / {} target joints     ·     Weight {}%",
            m.pairs.len(),
            targets.len(),
            m.weight
        );
        data.input_clip = m.input.clone();
        data.clip = m.output.clone();
        data.duration = dst.animation_duration(&m.output);
        data.mapping_weight = m.weight.into();
        data.transfer_root = m.transfer_root;
        let preview = m.bake(src, dst, &data.asset_name).and_then(|mesh| {
            let local = play::read::<super::motion::Edits>(
                self.doc.current(),
                b.actor.unwrap_or_default(),
                super::motion::NAME,
            )
            .unwrap_or_default();
            local.bake(&mesh, &data.asset_name)
        });
        match preview {
            Ok(mesh) => {
                data.model = mesh;
                data.info = if m.transfer_root {
                    "Map rotations and scale root translation to the model. Keep bone lengths and overrides."
                } else {
                    "Preview rotation mapping. Keep target bone lengths, translation and existing local key overrides."
                }
                .into();
            }
            Err(e) => {
                data.warning = true;
                data.info = e.to_string();
                data.model = dst.clone();
            }
        }
    }
    pub(super) fn transfer_action(
        &mut self,
        ui: &mut Studio,
        id: u32,
        action: &str,
        index: i64,
    ) -> io::Result<&'static str> {
        let b = &mut self.bench;
        let key = ui.get_work_data().asset_name;
        let m = &mut b.mapping;
        if action == "wb-map-reset" {
            let mut components = self
                .doc
                .current()
                .scene
                .components(id)
                .cloned()
                .unwrap_or_default();
            components.remove(NAME);
            self.doc.edit(|d| d.set_components(id, components))?;
            b.mapping = initial(&self.assets, &key);
            b.joint_slot = 0;
            return Ok("Retarget removed, Restore original motion");
        }
        let dst = self
            .assets
            .get(&key)
            .ok_or_else(|| invalid("Bind a model first"))?;
        let cycle = |mesh: &MeshAsset3D, clip: &str| -> io::Result<String> {
            let list = mesh.animation_clip_selectors().snapshot();
            if list.is_empty() {
                return Err(invalid("No clips"));
            }
            let i = list.iter().position(|n| n == clip).unwrap_or(0);
            Ok(list[(i as i64 + index.signum()).rem_euclid(list.len() as i64) as usize].clone())
        };
        match action {
            "wb-pick" => {
                let rows = ui.get_work_rows();
                let name = &rows
                    .get(index as usize)
                    .ok_or_else(|| invalid("Select a source model"))?
                    .label;
                let src = self
                    .assets
                    .get(name)
                    .ok_or_else(|| invalid("Source model changed"))?;
                m.source = AssetRef::new(name).map_err(io::Error::other)?;
                m.target = key;
                m.input = src
                    .animation_clip_selectors()
                    .snapshot()
                    .first()
                    .cloned()
                    .ok_or_else(|| invalid("Source model has no animation"))?;
                m.automatic(src, dst);
            }
            "wb-map-input" => m.input = cycle(m.input_mesh(&self.assets)?, &m.input)?,
            "wb-map-output" => m.output = cycle(dst, &m.output)?,
            "wb-map-root" => m.transfer_root = !m.transfer_root,
            "wb-map-weight" => m.weight = index.clamp(1, 100) as i32,
            "wb-map-auto" => m.automatic(m.input_mesh(&self.assets)?, dst),
            "wb-map-select" if (index as usize) < joints(dst).len() => {
                b.joint_slot = index as usize
            }
            "wb-map-change" => {
                let names = joints(m.input_mesh(&self.assets)?);
                let to = joints(dst)
                    .get(b.joint_slot)
                    .ok_or_else(|| invalid("Select a target joint"))?
                    .0;
                let at = m
                    .pairs
                    .iter()
                    .find(|p| p.to == to)
                    .and_then(|p| names.iter().position(|n| n.0 == p.from))
                    .map_or(0, |i| i + 1);
                let next = (at as i64 + index.signum()).rem_euclid(names.len() as i64 + 1) as usize;
                m.pairs.retain(|p| p.to != to);
                if next > 0 {
                    m.pairs.push(Pair {
                        from: names[next - 1].0,
                        to,
                    });
                }
            }
            "wb-map-apply" => {
                let mut components = self
                    .doc
                    .current()
                    .scene
                    .components(id)
                    .cloned()
                    .unwrap_or_default();
                components.insert(NAME.into(), Inspection::collect(m).stored);
                self.doc.edit(|map| {
                    map.set_components(id, components)?;
                    self.inspector.validate(map)?;
                    super::motion::validate(map, &self.assets)
                })?;
                return Ok(if m.transfer_root {
                    "Rotation and root translation applied, Source asset unchanged"
                } else {
                    "Rotation mapping applied, Source asset unchanged"
                });
            }
            _ => return Err(invalid("Invalid retarget command")),
        }
        ui.set_work_seconds(0.);
        Ok("Retarget preview updated")
    }
}
