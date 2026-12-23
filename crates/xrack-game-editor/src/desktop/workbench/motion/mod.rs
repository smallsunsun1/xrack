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
        if let Some(link) =
            play::read::<xrack_game::graph::motion::MotionSource>(map, p.id, "MotionSource")
        {
            if !map.scene.motion_sets.contains_key(&link.key) {
                return Err(io::Error::other(format!(
                    "Missing motion library {} on object {}",
                    link.key, p.id
                )));
            }
            let graph = play::read::<xrack_game::graph::MotionGraph>(map, p.id, "MotionGraph")
                .ok_or_else(|| invalid("A linked motion library requires a resolved graph"))?;
            let visual = play::visual(map, p.id);
            let name = visual
                .as_ref()
                .and_then(|v| v.model.key())
                .unwrap_or(&p.kind);
            if assets.contains_key(name) {
                let model = super::transfer::base(map, p.id, name, assets)?;
                for node in graph.graph.nodes {
                    if let xrack_game::graph::NodeKind::State { clip, .. } = node.kind
                        && !clip.is_empty()
                        && model.animation_duration(&clip) <= 0.
                    {
                        return Err(io::Error::other(format!(
                            "Object {} uses missing clip {clip} from {} state {} on {name}",
                            p.id, link.key, node.id
                        )));
                    }
                }
            }
        }
        if map.scene.components(p.id).is_some_and(|m| {
            m.contains_key("RootMotion")
                || m.contains_key("MotionMatching")
                || m.contains_key("AnimationLayers")
        }) {
            let visual = play::visual(map, p.id);
            let name = visual
                .as_ref()
                .and_then(|v| v.model.key())
                .unwrap_or(&p.kind);
            let mesh = assets.get(name).ok_or_else(|| {
                invalid("Root motion, layers and matching require an animated model")
            })?;
            if let Some(layers) =
                play::read::<xrack_game::animation::AnimationLayers>(map, p.id, "AnimationLayers")
            {
                layers.validate().map_err(invalid)?;
                for track in layers.tracks {
                    if mesh.animation_duration(&track.clip) <= 0.
                        || (!track.root.is_empty() && !mesh.node(&track.root).valid())
                    {
                        return Err(io::Error::other(format!(
                            "Unknown animation clip or joint on object {} in layer {}",
                            p.id, track.clip
                        )));
                    }
                }
            }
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
            if !edits.is_empty() && edits.model != data.asset_name {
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
            if edits.is_empty() {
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

use xrack_game::animation::{AnimationLayers, LayerMode, LayerTrack};

// Only the first continuous, normal-speed track for this joint and clip
// belongs to the quick editor. Preserve authored envelopes and pose cues.
pub(super) fn loop_track(layers: &AnimationLayers, clip: &str, root: &str) -> Option<usize> {
    layers.tracks.iter().position(|t| {
        !root.is_empty()
            && t.root == root
            && t.clip == clip
            && t.pose.is_none()
            && t.start == 0
            && t.duration == 0
            && t.fade_in == 0
            && t.fade_out == 0
            && t.looping
            && t.speed_percent == 100
    })
}
impl Editor {
    pub(super) fn edit_loop_layer(
        &mut self,
        ui: &Studio,
        id: u32,
        verb: &str,
        step: i64,
    ) -> io::Result<()> {
        let data = ui.get_work_data();
        let root = data.layer_root;
        if root.is_empty()
            || !data.model.node(&root).valid()
            || data.model.animation_duration(&data.clip) <= 0.
        {
            return Err(invalid("Select a clip and a joint for the layer"));
        }
        let map = self.doc.current();
        let mut components = map.scene.components(id).cloned().unwrap_or_default();
        let name = "AnimationLayers";
        let mut layers = match play::read::<AnimationLayers>(map, id, name) {
            Some(layers) => layers,
            None if components.contains_key(name) => {
                return Err(invalid("Cannot read existing animation layers"));
            }
            None => AnimationLayers::default(),
        };
        let idx = loop_track(&layers, &data.clip, &root);
        match verb {
            "wb-layer-remove" | "wb-layer-weight" => {
                let i = idx.ok_or_else(|| invalid("Choose a layer mode first"))?;
                if verb == "wb-layer-remove" {
                    layers.tracks.remove(i);
                } else if matches!(step, -10 | 10) {
                    let t = &mut layers.tracks[i];
                    t.weight = (i64::from(t.weight) + step).clamp(0, 100) as u32;
                } else {
                    return Err(invalid("Invalid layer weight step"));
                }
            }
            _ => {
                let mode = match verb {
                    "wb-layer-add" => LayerMode::Additive,
                    "wb-layer-replace" => LayerMode::Override,
                    "wb-layer-mix" => LayerMode::Blend,
                    _ => return Err(invalid("Unknown layer operation")),
                };
                if let Some(i) = idx {
                    layers.tracks[i].mode = mode;
                } else {
                    layers.tracks.push(LayerTrack {
                        clip: data.clip,
                        root,
                        mode,
                        ..Default::default()
                    });
                }
            }
        }
        layers.validate().map_err(invalid)?;
        if layers.tracks.is_empty() {
            components.remove(name);
        } else {
            if !components.contains_key("Animator") {
                return Err(invalid("Attach an Animator before adding layers"));
            }
            components.insert(name.into(), Inspection::collect(&layers).stored);
        }
        self.doc.transaction("Edit masked loop", |map| {
            map.set_components(id, components)?;
            self.inspector.validate(map)
        })?;
        Ok(())
    }
}
