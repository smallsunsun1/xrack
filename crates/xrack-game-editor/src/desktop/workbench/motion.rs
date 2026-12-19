//! Per-instance, non-destructive edits. Imported channel identities survive
//! channel reordering. Never use a frame index as a persistent key.
use super::{Editor, Studio, WorldMap, invalid, play};
use std::{collections::BTreeMap, io};
use xrack_ecs::Inspection;
use xrack_runtime::scene3d::{MeshAnimationProperty as Property, MeshAsset3D, MeshInterpolation};
pub(crate) mod controls;
mod rig;
pub(crate) use crate::motion::*;
pub(super) use rig::Controls;
pub(crate) fn validate(map: &WorldMap, assets: &BTreeMap<String, MeshAsset3D>) -> io::Result<()> {
    crate::desktop::sequencer::validate(map, assets)?;
    for p in &map.objects {
        if map
            .scene
            .components(p.id)
            .is_some_and(|m| m.contains_key("RootMotion") || m.contains_key("MotionMatching"))
        {
            let visual = play::visual(map, p.id);
            let name = visual
                .as_ref()
                .and_then(|v| v.model.key())
                .unwrap_or(&p.kind);
            let mesh = assets
                .get(name)
                .ok_or_else(|| invalid("Root motion and matching require an animated model"))?;
            let check = |clip: &str, ms: u32| {
                if ms == 0 || (mesh.animation_duration(clip) * 1000. - f64::from(ms)).abs() > 1. {
                    Err(invalid("Clip removed or duration changed, Resample"))
                } else {
                    Ok(())
                }
            };
            if let Some(d) = play::read::<xrack_game::motion::RootMotion>(map, p.id, "RootMotion") {
                d.validate().map_err(invalid)?;
                check(&d.clip, d.duration_ms)?;
            }
            if let Some(lib) =
                play::read::<xrack_game::motion::MotionMatching>(map, p.id, "MotionMatching")
            {
                lib.database().map_err(invalid)?;
                for g in lib.clips {
                    check(&g.clip, g.duration_ms)?;
                }
            }
        }
        if let Some(profile) =
            play::read::<xrack_game::motion::ControlRig>(map, p.id, controls::COMPONENT)
        {
            let visual = play::visual(map, p.id);
            let name = visual
                .as_ref()
                .and_then(|v| v.model.key())
                .unwrap_or(&p.kind);
            let model = assets
                .get(name)
                .ok_or_else(|| invalid("Rigged model required"))?;
            controls::validate(map, &profile, model)
                .map_err(|e| io::Error::other(format!("#{} · {name} · {e}", p.id)))?;
        }
        super::blend::validate_states(map, p.id)?;
        let states = play::read::<xrack_game::animation::StateBlends>(map, p.id, "StateBlends")
            .unwrap_or_default();
        for space in play::read::<xrack_game::animation::BlendSpace>(map, p.id, "BlendSpace")
            .into_iter()
            .chain(states.entries.into_iter().map(|binding| binding.space))
        {
            let visual = play::visual(map, p.id);
            let name = visual
                .as_ref()
                .and_then(|v| v.model.key())
                .unwrap_or(&p.kind);
            super::blend::validate(
                &space,
                assets
                    .get(name)
                    .ok_or_else(|| invalid("Blend space requires an animated model"))?,
            )?;
        }
        if !map
            .scene
            .components(p.id)
            .is_some_and(|m| m.contains_key(NAME) || m.contains_key(super::transfer::NAME))
        {
            continue;
        }
        let edits = play::read::<Edits>(map, p.id, NAME).unwrap_or_default();
        let visual = play::visual(map, p.id);
        let name = visual
            .as_ref()
            .and_then(|v| v.model.key())
            .unwrap_or(&p.kind);
        let asset = super::transfer::base(map, p.id, name, assets)?;
        edits
            .bake(&asset, name)
            .map_err(|e| io::Error::other(format!("#{} · {name} · {e}", p.id)))?;
    }
    Ok(())
}

// Only the presentation copy is held in place. Releasing the motor recovers
// the source curve including every hand-authored edit.
impl Editor {
    pub(super) fn edit_key(&mut self, ui: &mut Studio, id: u32, action: &str) -> io::Result<()> {
        let map = self.doc.current();
        let data = ui.get_work_data();
        let mut components = map.scene.components(id).cloned().unwrap_or_default();
        if action == "wb-key-reset" {
            if components.remove(NAME).is_none() {
                return Err(invalid("No keyframes to reset"));
            }
        } else {
            let base = &super::transfer::base(map, id, &data.asset_name, &self.assets)?;
            let mut edits = play::read::<Edits>(map, id, NAME)
                .unwrap_or_default()
                .unpack()?;
            if !edits.keys.is_empty() && edits.model != data.asset_name {
                return Err(invalid(
                    "Object model changed. Reset key overrides on the source model",
                ));
            }
            edits.model.clone_from(&data.asset_name);
            let mesh = edits.bake(base, &data.asset_name)?;
            let original = rig(base).ok_or_else(|| invalid("Select an animated model"))?;
            let rig = rig(&mesh).ok_or_else(|| invalid("Select an animated model"))?;
            let t = rig
                .clips()
                .get(self.bench.clip)
                .and_then(|c| c.tracks.get(self.bench.channel))
                .ok_or_else(|| invalid("Select a transform track"))?;
            let requested = ui.get_work_seconds() as f32;
            if !requested.is_finite() || requested < 0. || requested > data.duration as f32 {
                return Err(invalid("Time outside clip"));
            }
            let nearest = t
                .times
                .iter()
                .copied()
                .min_by(|a, b| (a - requested).abs().total_cmp(&(b - requested).abs()));
            let snap = nearest.filter(|v| (*v - requested).abs() <= 0.0005);
            let time = snap.unwrap_or(requested);
            let removed = action == "wb-key-delete";
            if removed && snap.is_none() {
                return Err(invalid("No key at playhead. Use previous or next key"));
            }
            let mut value = t
                .sample_at(time)
                .ok_or_else(|| invalid("Cannot sample track"))?;
            let text = ui.get_work_text();
            if !removed && !text.trim().is_empty() {
                let n = text
                    .trim()
                    .parse::<f32>()
                    .ok()
                    .filter(|n| n.is_finite() && n.abs() <= 1e6)
                    .ok_or_else(|| invalid("Enter a finite value"))?;
                *value
                    .get_mut(data.axis as usize)
                    .ok_or_else(|| invalid("Invalid channel"))? = n;
            }
            if t.property == Property::Rotation && !removed {
                let norm = value.iter().map(|x| x * x).sum::<f32>().sqrt();
                if norm < 1e-6 || !norm.is_finite() {
                    return Err(invalid("Rotation quaternion cannot be zero"));
                }
                value = value.map(|v| v / norm);
            }
            let node = rig.nodes()[t.node].source_node;
            let property = channel(t.property);
            edits.keys.retain(|k| {
                !(k.node == node && k.clip == data.clip && k.channel == property && k.time == time)
            });
            let [x, y, z, w] = value;
            // Removing a newly inserted key frees its slot. Only imported
            // keys need a tombstone to mask them on subsequent re-imports.
            let source = original.clips()[self.bench.clip]
                .tracks
                .iter()
                .find(|s| s.node == t.node && s.property == t.property);
            if !removed
                || source.is_some_and(|s| s.times.contains(&time))
                || source.is_none()
                    && (time == 0. || time == original.clips()[self.bench.clip].duration())
            {
                if edits.keys.len() >= Edits::CAPACITY {
                    return Err(invalid(
                        "Animation overrides reached the per-object limit of 64 Key limit",
                    ));
                }
                edits.keys.push(Key {
                    clip: data.clip,
                    node,
                    channel: property.into(),
                    time,
                    removed,
                    generated: source.is_none(),
                    x,
                    y,
                    z,
                    w,
                });
            }
            if edits.keys.is_empty() {
                components.remove(NAME);
            } else {
                edits.bake(base, &data.asset_name)?;
                components.insert(NAME.into(), Inspection::collect(&edits.packed()?).stored);
            }
        }
        self.doc.edit(|m| {
            m.set_components(id, components)?;
            self.inspector.validate(m)
        })?;
        ui.set_work_text(String::new());
        Ok(())
    }
}
