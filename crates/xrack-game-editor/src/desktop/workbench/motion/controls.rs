//! Authoring and baking rig goals and contact windows in Studio.
use super::{Editor, Edits, Inspection, Key, NAME, Property, Studio, invalid, io, play, rig};
use crate::motion::constraints::solve;
pub(crate) use crate::motion::constraints::{COMPONENT, Space, validate};
use xrack_game::motion::{ContactGoal, ControlRig, RotationDriver, RotationLimit};
use xrack_runtime::{
    Quaternion3D as Q,
    scene3d::{MeshAnimationBlend, MeshAsset3D, MeshPlayback, Vector3D as V},
};
fn detect_contacts(
    mesh: &MeshAsset3D,
    profile: &ControlRig,
    library: &mut xrack_game::motion::MotionMatching,
) -> io::Result<()> {
    let skel = rig(mesh).ok_or_else(|| invalid("Missing skeleton"))?;
    library.feet = profile
        .contacts
        .iter()
        .filter(|g| g.ground)
        .map(|g| g.node)
        .take(2)
        .collect();
    for gait in &mut library.clips {
        gait.support = [0; 2];
        if library.feet.is_empty() {
            continue;
        }
        let count = gait.trajectory.len().saturating_sub(1);
        let mut heights = [Vec::new(), Vec::new()];
        for i in 0..count {
            let pose = MeshAnimationBlend {
                from: MeshPlayback {
                    clip: gait.clip.clone(),
                    time: f64::from(gait.duration_ms) * 0.001 * i as f64 / count as f64,
                    looping: true,
                },
                ..Default::default()
            };
            let transforms = skel.sampled_transforms(&pose);
            for (k, &id) in library.feet.iter().enumerate() {
                let at = skel
                    .nodes()
                    .iter()
                    .position(|n| n.source_node == id)
                    .and_then(|i| transforms[i])
                    .ok_or_else(|| invalid("Ground joint not found"))?;
                heights[k].push(at.origin().y);
            }
        }
        for (k, values) in heights.iter().enumerate().take(library.feet.len()) {
            let lo = values.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            for (i, &height) in values.iter().enumerate() {
                if height <= lo + ((hi - lo) * 0.28).max(0.001) {
                    gait.support[k] |= 1 << i;
                }
            }
        }
    }
    Ok(())
}
impl Editor {
    pub(crate) fn control_action(
        &mut self,
        ui: &mut Studio,
        id: u32,
        verb: &str,
        index: i64,
    ) -> io::Result<&'static str> {
        let map = self.doc.current();
        let mut profile = play::read::<ControlRig>(map, id, COMPONENT).unwrap_or_default();
        let mut data = ui.get_work_data();
        let mut components = map.scene.components(id).cloned().unwrap_or_default();
        if verb == "wb-control-clear" {
            components.remove(COMPONENT);
            self.doc.edit(|m| m.set_components(id, components))?;
            return Ok("All controls removed");
        }
        let base = &crate::desktop::workbench::transfer::base(
            self.doc.current(),
            id,
            &data.asset_name,
            &self.assets,
        )?;
        let mut edits = play::read::<Edits>(map, id, NAME)
            .unwrap_or_default()
            .unpack()?;
        let mesh = edits.bake(base, &data.asset_name)?;
        let skel = rig(&mesh).ok_or_else(|| invalid("Select an animated model"))?;
        if matches!(
            verb,
            "wb-control-drive" | "wb-control-match" | "wb-control-contacts"
        ) {
            use xrack_game::motion::{Gait, MotionMatching, RootMotion, RootPoint};
            let clip = skel
                .clips()
                .get(self.bench.clip)
                .ok_or_else(|| invalid("Select a clip"))?;
            let duration = clip.duration();
            if !duration.is_finite() || !(0.001..=600.).contains(&duration) {
                return Err(invalid("Select a nonempty clip"));
            }
            let mut channels = clip.tracks.iter().filter(|t| {
                t.property == Property::Translation && skel.nodes()[t.node].parent.is_none()
            });
            let root = channels.next();
            if channels.next().is_some() {
                return Err(invalid("Multiple root translation tracks"));
            }
            let size = mesh.bounds().size();
            let factor = 1500. / size.x.max(size.y).max(size.z).max(0.001);
            let duration_ms = (duration * 1000.).round() as u32;
            let trajectory = |steps: u32| -> io::Result<Vec<RootPoint>> {
                let Some(track) = root else {
                    return Ok(vec![RootPoint::default(); steps as usize + 1]);
                };
                let base = track
                    .sample_at(0.)
                    .ok_or_else(|| invalid("Empty root translation"))?;
                (0..=steps)
                    .map(|step| {
                        let point = track
                            .sample_at(duration * (step as f32 / steps as f32))
                            .ok_or_else(|| invalid("Translation sample failed"))?;
                        let delta =
                            |i: usize| (f64::from(point[i] - base[i]) * factor).round() as i32;
                        Ok(RootPoint {
                            x: delta(0),
                            z: delta(2),
                        })
                    })
                    .collect()
            };
            let note = if verb == "wb-control-drive" {
                if let Some(old) = play::read::<RootMotion>(map, id, "RootMotion") {
                    components.remove("RootMotion");
                    if old.owns_motor {
                        components.remove("CharacterMotor");
                    }
                    "Root motion released, Original translation restored"
                } else {
                    if map.scene.parent_id(id).is_some()
                        || [
                            "Collider",
                            "Vehicle",
                            "Junction",
                            "Traveler",
                            "Brain",
                            "Behavior",
                            "Patrol",
                            "JointLink",
                        ]
                        .iter()
                        .any(|k| components.contains_key(*k))
                        || play::read::<play::Motion>(map, id, "Motion")
                            .is_some_and(|m| m.gravity || m.speed != 0)
                    {
                        return Err(invalid(
                            "Select a root actor with no other motor or collider.",
                        ));
                    }
                    let drive = RootMotion {
                        clip: data.clip.clone(),
                        duration_ms,
                        samples: trajectory(63)?,
                        cursor_ms: 0,
                        owns_motor: !components.contains_key("CharacterMotor"),
                    };
                    if !drive.samples.iter().any(|p| p.x != 0 || p.z != 0) {
                        return Err(invalid("Select a clip with horizontal root motion"));
                    }
                    drive.validate().map_err(invalid)?;
                    self.inspector
                        .registry()
                        .attach_data(&mut components, "RootMotion")
                        .map_err(io::Error::other)?;
                    if drive.owns_motor {
                        let motor = xrack_game::physics::CharacterMotor {
                            radius: 0.25,
                            segment: 0.30,
                            ..Default::default()
                        };
                        components
                            .insert("CharacterMotor".into(), Inspection::collect(&motor).stored);
                    }
                    components.insert("RootMotion".into(), Inspection::collect(&drive).stored);
                    "Capsule now drives horizontal root motion. Click ground to retarget"
                }
            } else {
                let mut library =
                    play::read::<MotionMatching>(map, id, "MotionMatching").unwrap_or_default();
                if verb == "wb-control-contacts" {
                    if library.clips.is_empty() {
                        return Err(invalid("Add the clip to the library first"));
                    }
                    if !profile.contacts.iter().any(|c| c.ground) {
                        return Err(invalid("Set a ground constraint on a bone first"));
                    }
                    profile.live = true;
                    components.insert(COMPONENT.into(), Inspection::collect(&profile).stored);
                } else if let Some(at) = library.clips.iter().position(|g| g.clip == data.clip) {
                    library.clips.remove(at);
                } else {
                    library.clips.push(Gait {
                        clip: data.clip.clone(),
                        duration_ms,
                        speed_cm: index.clamp(0, 2000) as u32,
                        trajectory: trajectory(16)?,
                        support: [0; 2],
                    });
                }
                if library.clips.is_empty() {
                    components.remove("MotionMatching");
                } else {
                    if verb == "wb-control-contacts" || !library.feet.is_empty() {
                        detect_contacts(&mesh, &profile, &mut library)?;
                    }
                    library.database().map_err(invalid)?;
                    self.inspector
                        .registry()
                        .attach_data(&mut components, "MotionMatching")
                        .map_err(io::Error::other)?;
                    components.insert(
                        "MotionMatching".into(),
                        Inspection::collect(&library).stored,
                    );
                }
                "Motion library updated · State bindings take priority"
            };
            self.doc.transaction("Character motion", |m| {
                m.set_components(id, components)?;
                self.inspector.validate(m)?;
                super::validate(m, &self.assets)
            })?;
            return Ok(note);
        }
        let time = ui.get_work_seconds();
        let key = || {
            ui.get_work_bones()
                .iter()
                .find(|m| m.selected)
                .and_then(|m| skel.nodes().get(m.node as usize))
                .map(|n| n.source_node)
                .ok_or_else(|| invalid("Click a bone"))
        };
        match verb {
            "wb-control-source" => {
                self.bench.rig.source = Some(key()?);
                return Ok("Driver selected, then select the target joint and connect");
            }
            "wb-control-link" => {
                let source = self
                    .bench
                    .rig
                    .source
                    .ok_or_else(|| invalid("Set a driver first"))?;
                let target = key()?;
                profile.drivers.retain(|d| d.target != target);
                profile.drivers.push(RotationDriver {
                    source,
                    target,
                    weight: 100,
                });
            }
            "wb-control-limit" => {
                let node = key()?;
                profile.limits.retain(|l| l.node != node);
                if index < 180 {
                    profile.limits.push(RotationLimit {
                        node,
                        degrees: index.clamp(0, 180) as u32,
                    });
                }
            }
            "wb-control-foot" | "wb-control-pin" => {
                let node = key()?;
                profile.contacts.retain(|g| g.node != node);
                let target = super::rig::frame(&mesh, &data.clip, time, node)?.origin;
                profile.contacts.push(ContactGoal {
                    pole: 0,
                    node,
                    target,
                    ground: verb == "wb-control-foot",
                    links: self.bench.rig.links as u32,
                    weight: 100,
                    offset_cm: 0,
                });
            }
            "wb-control-pole" => {
                let node = key()?;
                let contact = profile
                    .contacts
                    .iter_mut()
                    .find(|c| c.node == node && c.links == 2)
                    .ok_or_else(|| invalid("Pin a two-link limb before choosing its bend axis"))?;
                contact.pole = match contact.pole {
                    0 => 1,
                    1 => -1,
                    -1 => 2,
                    2 => -2,
                    -2 => 3,
                    3 => -3,
                    _ => 0,
                };
            }
            "wb-control-remove" => {
                let node = key()?;
                profile.contacts.retain(|g| g.node != node);
                profile
                    .drivers
                    .retain(|g| g.target != node && g.source != node);
                profile.limits.retain(|g| g.node != node);
                if profile.contacts.is_empty()
                    && profile.drivers.is_empty()
                    && profile.limits.is_empty()
                {
                    return self.control_action(ui, id, "wb-control-clear", 0);
                }
            }
            "wb-control-balance" => {
                if !profile.contacts.iter().any(|g| g.ground) {
                    return Err(invalid("Set a ground target first"));
                }
                profile.balance_cm = match profile.balance_cm {
                    0 => 10,
                    1..=10 => 20,
                    11..=20 => 40,
                    _ => 0,
                };
                if profile.balance_cm > 0 {
                    profile.live = true;
                }
            }
            "wb-control-live" => profile.live = !profile.live,
            "wb-control-preview"
            | "wb-control-bake"
            | "wb-control-sequence"
            | "wb-control-root" => {}
            _ => return Err(invalid("Unknown constraint action")),
        }
        let obj = map
            .objects
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| invalid("Object removed"))?;
        let [x, y, z] = play::position(map, obj);
        let a = play::appearance(map, id);
        let bounds = mesh.bounds();
        let size = bounds.size();
        let scale = 1.5 * f64::from(a.scale) * 0.01 / size.x.max(size.y).max(size.z).max(0.001);
        let rotation = Q::from_euler(V::new(a.pitch.into(), a.yaw.into(), a.roll.into()));
        let offset = rotation.rotate(V::new(
            -bounds.center().x * scale,
            0.,
            -bounds.center().z * scale,
        ));
        if verb == "wb-control-root" {
            use xrack_game::view::{
                CameraCurve,
                cinematic::{ClipKey, FPS, MAX_FRAME, TransformKey},
            };
            if map.scene.parent_id(id).is_some() {
                return Err(invalid("Root motion requires a root object"));
            }
            let mut film = map.scene.cinematic.clone().unwrap_or_default();
            let track = film.actors.entry(id).or_default();
            if !track.poses.is_empty() || !track.clips.is_empty() {
                return Err(invalid(
                    "Transform or clip track already exists. Keep a copy or clear the track",
                ));
            }
            let clip = skel
                .clips()
                .get(self.bench.clip)
                .ok_or_else(|| invalid("Animation changed"))?;
            let mut choices = clip.tracks.iter().filter(|c| {
                c.property == Property::Translation && skel.nodes()[c.node].parent.is_none()
            });
            let channel = choices
                .next()
                .ok_or_else(|| invalid("No root translation track"))?;
            if choices.next().is_some()
                || channel.interpolation == super::MeshInterpolation::CubicSpline
            {
                return Err(invalid("Use one linear or stepped root track"));
            }
            let start = channel
                .sample_at(0.)
                .ok_or_else(|| invalid("Empty root translation"))?;
            let last = (clip.duration() * FPS as f32).ceil() as u32;
            if last == 0 || last > MAX_FRAME {
                return Err(invalid("Clip exceeds timeline"));
            }
            let mut moved = false;
            for f in 0..=last {
                let v = channel
                    .sample_at((f as f32 / FPS as f32).min(clip.duration()))
                    .ok_or_else(|| invalid("Root translation sampling failed"))?;
                let delta = |i: usize| f64::from(v[i] - start[i]) * scale;
                let d = rotation.rotate(V::new(delta(0), delta(1), delta(2)));
                let mm = [x + d.x, y + d.y, z + d.z].map(|n| (n * 1000.).round() as i64);
                moved |= d.x.abs().max(d.y.abs()).max(d.z.abs()) >= 0.0005;
                track.poses.insert(
                    f,
                    TransformKey {
                        mm,
                        yaw: a.yaw,
                        scale: a.scale,
                        visible: true,
                        curve: if channel.interpolation == super::MeshInterpolation::Step {
                            CameraCurve::Cut
                        } else {
                            CameraCurve::Linear
                        },
                    },
                );
            }
            if !moved {
                return Err(invalid("No translation to extract"));
            }
            track.clips.insert(
                0,
                ClipKey {
                    name: data.clip.clone(),
                    speed: 100,
                    offset: 0,
                    span: 0,
                    looping: false,
                    fade: 0,
                },
            );
            film.end = film.end.max(last);
            let node = skel.nodes()[channel.node].source_node;
            edits.model.clone_from(&data.asset_name);
            // Preserve tombstones for imported keys that the user had already removed.
            edits.keys.retain(|k| {
                k.removed || k.node != node || k.clip != data.clip || k.channel != "translation"
            });
            for &at in &channel.times {
                edits.keys.push(Key {
                    clip: data.clip.clone(),
                    node,
                    time: at,
                    channel: "translation".into(),
                    x: start[0],
                    y: start[1],
                    z: start[2],
                    w: start[3],
                    ..Default::default()
                });
            }
            if edits.keys.len() > Edits::CAPACITY {
                return Err(invalid("Root motion overrides full"));
            }
            edits.bake(base, &data.asset_name)?;
            components.insert(NAME.into(), Inspection::collect(&edits.packed()?).stored);
            self.doc.transaction("Extract root", |m| {
                m.scene.cinematic = Some(film);
                m.set_components(id, components)?;
                self.inspector.validate(m)?;
                crate::desktop::sequencer::validate(m, &self.assets)?;
                m.to_scene().map(|_| ())
            })?;
            return Ok(
                "Root motion moved to a cinematic track. The clip plays in place. Undo restores both.",
            );
        }
        let mut motion = MeshAnimationBlend {
            from: MeshPlayback {
                clip: data.clip.clone(),
                time,
                looping: false,
            },
            ..Default::default()
        };
        let space = Space {
            map,
            rotation,
            scale,
            origin: [
                x + offset.x,
                y + offset.y - bounds.min().y * scale,
                z + offset.z,
            ],
        };
        let solution = solve(&profile, &mesh, &motion, &space, false)?;
        if matches!(
            verb,
            "wb-control-preview" | "wb-control-bake" | "wb-control-sequence"
        ) {
            edits.model.clone_from(&data.asset_name);
            let original = rig(base).ok_or_else(|| invalid("Model changed"))?;
            let clip = original
                .clips()
                .get(self.bench.clip)
                .ok_or_else(|| invalid("Animation changed"))?;
            let mut samples = vec![time as f32];
            if verb == "wb-control-sequence" {
                let count = (clip.duration() * 30.).ceil() as usize;
                if count == 0 || count >= Edits::CAPACITY || solution.local.is_empty() {
                    return Err(invalid("Set valid constraints, and choose a shorter clip"));
                }
                samples = (0..=count)
                    .map(|f| (f as f32 / 30.).min(clip.duration()))
                    .collect();
                for track in &skel.clips()[self.bench.clip].tracks {
                    if track.property == Property::Rotation
                        && solution
                            .local
                            .contains_key(&skel.nodes()[track.node].source_node)
                    {
                        samples.extend_from_slice(&track.times);
                    }
                }
                samples.sort_by(f32::total_cmp);
                samples.dedup();
                if samples.len().saturating_mul(solution.local.len()) > Edits::CAPACITY {
                    return Err(invalid("Too many keys to bake this clip"));
                }
            }
            for t in samples {
                motion.from.time = f64::from(t);
                let frame = solve(&profile, &mesh, &motion, &space, false)?;
                for (node, q) in frame.local {
                    let track = clip.tracks.iter().find(|t| {
                        t.property == Property::Rotation
                            && original.nodes()[t.node].source_node == node
                    });
                    let stamp = track
                        .and_then(|c| c.times.iter().copied().find(|v| (*v - t).abs() < 0.0005))
                        .unwrap_or(t);
                    edits.keys.retain(|k| {
                        !(k.clip == data.clip
                            && k.node == node
                            && k.time == stamp
                            && k.channel == "rotation")
                    });
                    let [x, y, z, w] = q.components().map(|v| v as f32);
                    edits.keys.push(Key {
                        node,
                        clip: data.clip.clone(),
                        channel: "rotation".into(),
                        time: stamp,
                        generated: track.is_none(),
                        removed: false,
                        x,
                        y,
                        z,
                        w,
                    });
                }
            }
            if edits.keys.len() > Edits::CAPACITY {
                return Err(invalid("Too many keyframe overrides"));
            }
            data.model = edits.bake(base, &data.asset_name)?;
            if verb == "wb-control-preview" {
                ui.set_work_data(data);
                return Ok(if solution.residual > 0.01 {
                    "Constraint preview · Some targets are unreachable, Bone lengths preserved"
                } else {
                    "Constraint preview · Key not written"
                });
            }
            components.insert(NAME.into(), Inspection::collect(&edits.packed()?).stored);
            profile.live = false;
        }
        self.inspector
            .registry()
            .attach_data(&mut components, COMPONENT)
            .map_err(io::Error::other)?;
        components.insert(COMPONENT.into(), Inspection::collect(&profile).stored);
        self.doc.edit(|m| {
            m.set_components(id, components)?;
            self.inspector.validate(m)
        })?;
        Ok(if verb == "wb-control-sequence" {
            "Applied 30 Hz Bake clip constraints, Live IK off"
        } else if verb == "wb-control-bake" {
            "Current pose written, Live IK disabled"
        } else {
            "Joint constraints saved, Undoable"
        })
    }
}
