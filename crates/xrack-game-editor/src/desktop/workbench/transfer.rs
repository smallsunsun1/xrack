//! A saved rotation mapping references the raw source asset. Always rebuild
//! from the two imports before applying the destination's local ClipEdits.
use super::{BenchData, Editor, Entry, Inspection, Studio, invalid, play, row};
pub(crate) use crate::transfer::*;
use std::io;
use xrack_ecs::AssetRef;
use xrack_runtime::scene3d::MeshAsset3D;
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
                format!(
                    "{source}  →  {label}   {}%",
                    pair.map_or(0, |p| p.influence)
                ),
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
            "wb-map-influence" => {
                let to = joints(dst)
                    .get(b.joint_slot)
                    .ok_or_else(|| invalid("Select a target joint"))?
                    .0;
                let pair = m
                    .pairs
                    .iter_mut()
                    .find(|p| p.to == to)
                    .ok_or_else(|| invalid("Map this joint first"))?;
                pair.influence = if pair.influence == 0 {
                    100
                } else {
                    pair.influence.saturating_sub(25)
                };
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
                        influence: 100,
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
