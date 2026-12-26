//! The scene owns the authored timeline. Only selection, preview clock and
//! the camera to restore on exit belong to a particular editing session.
use super::{Editor, Studio, WorldMap, invalid, play};
use crate::studio_ui::{FilmLane, FilmShot};
use std::{collections::BTreeMap, fmt::Write, io};
use xrack_game::view::{
    CameraCurve, OrbitRig,
    cinematic::{
        ActorTrack, Cinematic, ClipKey, FieldKey, FieldTrack, Lane, MAX_FRAME, Property, RangeEdit,
        ScalarKey, Shot, TransformKey,
    },
    shots::ShotEdit,
};

#[derive(Default)]
pub(super) struct Preview {
    origin: Option<OrbitRig>,
    frame: u32,
    actor: u32,
    lane: i64,
    batch: bool,
    lanes: std::collections::BTreeSet<Lane>,
    selection: Option<[u32; 2]>,
    loop_range: bool,
    solo_end: Option<u32>,
    shot_first: Option<u32>,
}
const FIRST_FIELD: i64 = 4 + Property::ALL.len() as i64;
fn field_id(lane: i64) -> Option<u32> {
    let n = lane.checked_sub(FIRST_FIELD)?;
    (0..64).contains(&n).then_some(n as u32)
}
fn field_info(
    map: &WorldMap,
    registry: &xrack_ecs::Registry,
    id: u32,
    component: &str,
    path: &str,
) -> io::Result<(xrack_ecs::Property, String)> {
    let fields = map
        .scene
        .components(id)
        .and_then(|c| c.get(component))
        .ok_or_else(|| invalid("Attach the target component first"))?;
    let values = registry
        .inspect_fields(component, Some(fields), None)
        .map_err(io::Error::other)?;
    let result = values
        .iter()
        .find(|(name, _, _)| *name == path)
        .map(|(_, p, value)| (*p, value.to_string()));
    result.ok_or_else(|| invalid("Unknown reflected property"))
}

fn channel(lane: i64) -> Option<Property> {
    let index = usize::try_from(lane.checked_sub(4)?).ok()?;
    Property::ALL.get(index).copied()
}
fn lane_key(id: u32, kind: i64) -> Lane {
    match kind {
        1 => Lane::Transform(id),
        2 => Lane::Animation(id),
        3 => Lane::Event(id),
        _ if kind >= FIRST_FIELD => Lane::Field(id, (kind - FIRST_FIELD) as u32),
        _ => channel(kind).map_or(Lane::Camera, |prop| Lane::Property(id, prop)),
    }
}
fn exists(film: &Cinematic, lane: Lane) -> bool {
    match lane {
        Lane::Camera => true,
        Lane::Field(id, slot) => film
            .actors
            .get(&id)
            .is_some_and(|t| t.fields.contains_key(&slot)),
        Lane::Property(id, prop) => film
            .actors
            .get(&id)
            .is_some_and(|t| t.properties.contains_key(&prop)),
        Lane::Transform(id) | Lane::Animation(id) | Lane::Event(id) => {
            film.actors.contains_key(&id)
        }
    }
}
fn keys(film: &Cinematic, id: u32, lane: i64) -> Vec<u32> {
    if lane == 0 {
        return film.camera.keys().copied().collect();
    }
    let Some(track) = film.actors.get(&id) else {
        return vec![];
    };
    match lane {
        1 => track.poses.keys().copied().collect(),
        2 => track.clips.keys().copied().collect(),
        3 => track.cues.keys().copied().collect(),
        n if n >= FIRST_FIELD => field_id(n)
            .and_then(|slot| track.fields.get(&slot))
            .map_or_else(Vec::new, |f| f.keys.keys().copied().collect()),
        _ => channel(lane)
            .and_then(|c| track.properties.get(&c))
            .map_or_else(Vec::new, |k| k.keys().copied().collect()),
    }
}
fn edit<T>(track: &mut BTreeMap<u32, T>, from: u32, to: u32, remove: bool) -> io::Result<()> {
    if !remove && track.contains_key(&to) {
        return Err(invalid("Target frame occupied"));
    }
    let value = track
        .remove(&from)
        .ok_or_else(|| invalid("Select a keyframe first"))?;
    if !remove {
        track.insert(to, value);
    }
    Ok(())
}
fn curve(c: CameraCurve) -> CameraCurve {
    match c {
        CameraCurve::Linear => CameraCurve::Cut,
        CameraCurve::Cut => CameraCurve::Smooth,
        CameraCurve::Smooth => CameraCurve::Linear,
    }
}
fn number(text: &str) -> io::Result<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && n.abs() <= 1e7)
        .ok_or_else(|| invalid("Enter a finite value"))
}

pub(super) fn validate(
    map: &WorldMap,
    assets: &BTreeMap<String, xrack_runtime::scene3d::MeshAsset3D>,
) -> io::Result<()> {
    let Some(film) = &map.scene.cinematic else {
        return Ok(());
    };
    film.validate(|id| map.objects.iter().any(|p| p.id == id))?;
    for (&id, t) in &film.actors {
        if !t.cues.is_empty()
            && !map
                .scene
                .components(id)
                .is_some_and(|m| m.contains_key("Appearance"))
        {
            return Err(io::Error::other(format!(
                "Object #{id} cinematic event requires Appearance"
            )));
        }
        let visual = play::visual(map, id);
        let key = visual.as_ref().and_then(|v| v.model.key()).or_else(|| {
            map.objects
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.kind.as_str())
        });
        for clip in t.clips.values() {
            if !key
                .and_then(|v| assets.get(v))
                .is_some_and(|m| m.animation_duration(&clip.name) > 0.)
            {
                return Err(io::Error::other(format!(
                    "Object #{id} No animation clips {}",
                    clip.name
                )));
            }
        }
    }
    Ok(())
}

impl Editor {
    pub(super) fn film_time(&self) -> Option<f64> {
        if let Some(s) = &self.session {
            return s.cinematic_frame();
        }
        self.film.origin.map(|_| f64::from(self.film.frame))
    }
    pub(super) fn leave_film(&mut self, ui: &mut Studio) {
        if let Some(origin) = self.film.origin.take() {
            self.camera = origin;
        }
        ui.set_film_open(false);
        ui.set_film_running(false);
    }
    pub(super) fn show_film(&mut self, ui: &mut Studio) {
        self.publish_film(ui, true);
        self.seek_camera();
    }
    fn seek_camera(&mut self) {
        let Some(origin) = self.film.origin else {
            return;
        };
        let frame = f64::from(self.film.frame);
        if let Some(pose) = self
            .doc
            .current()
            .scene
            .cinematic
            .as_ref()
            .and_then(|v| v.camera_at(frame))
        {
            self.camera.restore(pose);
        } else {
            self.camera = origin;
        }
    }
    fn publish_film(&mut self, ui: &mut Studio, refresh_lanes: bool) {
        let map = self.doc.current();
        let preview = &mut self.film;
        if preview.origin.is_none() {
            return;
        }
        let empty = Cinematic::default();
        let film = map.scene.cinematic.as_ref().unwrap_or(&empty);
        if preview.actor != 0 && !map.objects.iter().any(|o| o.id == preview.actor) {
            preview.actor = 0;
            preview.lane = 0;
        }
        if field_id(preview.lane).is_some() && !exists(film, lane_key(preview.actor, preview.lane))
        {
            preview.lane = 1;
        }
        preview.lanes.retain(|&lane| exists(film, lane));
        preview.frame = preview.frame.min(film.end);
        let at = preview.frame;
        let id = preview.actor;
        let t = film.actors.get(&id);
        let [first, last] = preview
            .selection
            .unwrap_or([0, film.end])
            .map(|n| n.min(film.end));
        ui.set_film_batch(preview.batch);
        ui.set_film_first(first.into());
        ui.set_film_last(last.into());
        ui.set_film_range_loop(preview.loop_range);
        if refresh_lanes {
            preview.lanes.retain(|&key| exists(film, key));
            ui.set_film_lane_count(preview.lanes.len() as i64);
            let mut rows = Vec::new();
            let mut add = |key: u32, kind: i64, label: String, muted: bool| {
                let mut dots = String::new();
                let frames = keys(film, key, kind);
                if kind == 2
                    && let Some(track) = film.actors.get(&key)
                {
                    for (i, &f) in frames.iter().enumerate() {
                        let start = f64::from(f);
                        let stop = frames.get(i + 1).copied().unwrap_or(film.end);
                        let span = track.clips[&f].span;
                        let end = if span == 0 {
                            stop
                        } else {
                            stop.min(f.saturating_add(span))
                        };
                        let x = 6. + start * 600. / f64::from(film.end);
                        let width = f64::from(end - f) * 600. / f64::from(film.end);
                        if width > 2. {
                            let _ = write!(
                                dots,
                                "M{x:.1} 20 h{:.1} v3 h-{:.1} Z ",
                                width - 1.,
                                width - 1.
                            );
                        }
                    }
                }
                for f in &frames {
                    let x = 6. + *f as f64 * 600. / film.end as f64;
                    let _ = write!(dots, "M{x:.1} 6 l6 6 l-6 6 l-6 -6 Z ");
                }
                rows.push(FilmLane {
                    slot: rows.len() as i64,
                    actor: key.into(),
                    kind,
                    label,
                    dots,
                    muted,
                    chosen: if preview.batch {
                        preview.lanes.contains(&lane_key(key, kind))
                    } else {
                        kind == preview.lane && id == key
                    },
                    count: frames.len() as i64,
                });
            };
            add(0, 0, "Camera".into(), false);
            for (&key, track) in &film.actors {
                for (kind, label) in [(1, "Transform"), (2, "Clip"), (3, "Event")] {
                    add(key, kind, format!("#{key}   {label}"), track.muted);
                }
                for (&slot, field) in &track.fields {
                    add(
                        key,
                        FIRST_FIELD + i64::from(slot),
                        format!("#{key}  {}.{}", field.component, field.path),
                        track.muted,
                    );
                }
                for (index, prop) in Property::ALL.into_iter().enumerate() {
                    if track.properties.contains_key(&prop) {
                        add(
                            key,
                            index as i64 + 4,
                            format!("#{key}  {}", prop.label()),
                            track.muted,
                        );
                    }
                }
            }
            ui.set_film_lanes(rows);
            ui.set_film_shots(
                film.shots()
                    .map(|shot| {
                        let name: String = shot.key.name.chars().take(12).collect();
                        FilmShot {
                            first: shot.first.into(),
                            last: shot.last.into(),
                            label: format!(
                                "#{}  {}  {}f",
                                shot.index + 1,
                                name,
                                shot.last - shot.first + 1
                            ),
                        }
                    })
                    .collect::<Vec<_>>(),
            );
        }
        let shot = film.shot_at(at);
        let first = shot.map(|s| s.first);
        if refresh_lanes || first != preview.shot_first {
            preview.shot_first = first;
            ui.set_film_shot_active(shot.is_some());
            if let Some(s) = shot {
                ui.set_film_shot_name(s.key.name.clone());
                ui.set_film_shot_frames((s.last - s.first + 1).to_string());
                ui.set_film_shot_range(format!(
                    "#{} / {}    {} – {} f",
                    s.index + 1,
                    film.camera.len(),
                    s.first,
                    s.last
                ));
            }
        }
        ui.set_film_frame(at.into());
        ui.set_film_end(film.end.into());
        ui.set_film_actor(id.into());
        ui.set_film_lane(preview.lane);
        ui.set_film_loop(film.repeat);
        ui.set_film_auto(film.autoplay);
        ui.set_film_muted(t.is_some_and(|t| t.muted));
        let field = field_id(preview.lane).and_then(|n| t?.fields.get(&n));
        ui.set_film_key(match preview.lane {
            n if n >= FIRST_FIELD => field.is_some_and(|v| v.keys.contains_key(&at)),
            0 => film.camera.contains_key(&at),
            1 => t.is_some_and(|t| t.poses.contains_key(&at)),
            2 => t.is_some_and(|t| t.clips.contains_key(&at)),
            3 => t.is_some_and(|t| t.cues.contains_key(&at)),
            _ => channel(preview.lane)
                .and_then(|c| t?.properties.get(&c))
                .is_some_and(|keys| keys.contains_key(&at)),
        });
        let interpolation = if let Some(field) = field {
            let path = format!("{}.{}", field.component, field.path);
            ui.set_film_channel(path.clone());
            ui.set_film_field_path(path);
            let value = field_info(
                map,
                self.inspector.registry(),
                id,
                &field.component,
                &field.path,
            )
            .and_then(|(p, initial)| Ok(field.sample(&p, f64::from(at))?.unwrap_or(initial)));
            ui.set_film_scalar(value.unwrap_or_default());
            field.keys.get(&at).map(|k| k.curve)
        } else if let Some(prop) = channel(preview.lane) {
            ui.set_film_channel(prop.label().into());
            let v = t
                .and_then(|t| t.property(prop, f64::from(at)))
                .unwrap_or(match prop {
                    Property::Yaw => 0.,
                    Property::Scale | Property::LightPower | Property::LightRadius => 100.,
                    _ => 255.,
                });
            ui.set_film_scalar(format!("{v:.0}"));
            t.and_then(|t| t.properties.get(&prop)?.get(&at))
                .map(|key| key.curve)
        } else if preview.lane == 0 {
            film.camera.get(&at).map(|k| k.curve)
        } else {
            t.and_then(|v| v.poses.get(&at)).map(|k| k.curve)
        };
        ui.set_film_curve(
            match interpolation {
                Some(CameraCurve::Linear) => "Linear",
                Some(CameraCurve::Cut) => "Switch",
                Some(CameraCurve::Smooth) => "Smooth",
                None => "Interpolation",
            }
            .into(),
        );
        if let Some(p) = map.objects.iter().find(|p| p.id == id) {
            let initial = play::appearance(map, id);
            let pose = t.and_then(|v| v.placement(at as f64));
            let position = pose.map_or_else(|| play::position(map, p), |p| p.position);
            ui.set_film_x(format!("{:.3}", position[0]));
            ui.set_film_y(format!("{:.3}", position[1]));
            ui.set_film_z(format!("{:.3}", position[2]));
            ui.set_film_yaw(format!(
                "{:.0}",
                pose.map_or(f64::from(initial.yaw), |s| s.yaw)
            ));
            ui.set_film_scale(format!(
                "{:.0}",
                pose.map_or(f64::from(initial.scale), |s| s.scale * 100.)
            ));
            ui.set_film_visible(pose.is_none_or(|v| v.visible));
            let clip = t
                .and_then(|v| v.clips.range(..=at).next_back())
                .map(|(_, k)| k);
            ui.set_film_clip(clip.map_or("Idle", |k| k.name.as_str()).into());
            ui.set_film_fade(clip.map_or(6, |k| k.fade).to_string());
            ui.set_film_repeat(clip.is_none_or(|v| v.looping));
            ui.set_film_speed(clip.map_or(100, |v| v.speed).to_string());
            ui.set_film_span(clip.map_or(0, |v| v.span).to_string());
            ui.set_film_offset((f64::from(clip.map_or(0, |v| v.offset)) / 100.).to_string());
            ui.set_film_code(
                t.and_then(|v| v.cues.get(&at))
                    .copied()
                    .unwrap_or(1)
                    .to_string(),
            );
        }
    }
    pub(super) fn film_action(
        &mut self,
        ui: &mut Studio,
        verb: &str,
        values: [f64; 3],
    ) -> io::Result<&'static str> {
        if self.session.is_some()
            || self.peer.is_some()
            || ui.get_player()
            || !values.iter().all(|v| v.is_finite())
        {
            return Err(invalid("Use Sequencer in a local scene"));
        }
        if verb == "film-close" {
            self.leave_film(ui);
            return Ok("Back in scene");
        }
        let running = ui.get_film_running();
        if verb != "film-step" {
            self.film.solo_end = None;
            ui.set_film_running(false);
        }
        if verb == "film-open" {
            self.preview = true;
            self.panels.mode = 0;
            self.film = Preview {
                origin: Some(self.deck.track_origin.take().unwrap_or(self.camera)),
                ..Default::default()
            };
            ui.set_film_open(true);
            ui.set_sequencing(false);
            ui.set_track_running(false);
            self.show_film(ui);
            return Ok("Select an object to add a track, Scrub to preview. Saved with the scene.");
        }
        if self.film.origin.is_none() {
            return Err(invalid("Open Sequencer"));
        }
        // Scrub and playback only touch the cursor. Replacing all rows on
        // every pointer move can lose capture and would copy off-screen tracks.
        if verb.starts_with("film-range-") {
            let mut film = self
                .doc
                .current()
                .scene
                .cinematic
                .clone()
                .unwrap_or_default();
            let state = &mut self.film;
            let [first, last] = state
                .selection
                .unwrap_or([0, film.end])
                .map(|f| f.min(film.end));
            let mut result = "Track selection updated";
            match verb {
                "film-range-toggle" => {
                    state.batch = !state.batch;
                    if state.batch && state.lanes.is_empty() {
                        state.lanes.insert(lane_key(state.actor, state.lane));
                    }
                    if !state.batch {
                        state.loop_range = false;
                    }
                }
                "film-range-lane" if state.batch => {
                    let lane = lane_key(values[0] as u32, values[1] as i64);
                    if !exists(&film, lane) {
                        return Err(invalid("Select a valid track"));
                    }
                    if !state.lanes.remove(&lane) {
                        state.lanes.insert(lane);
                    }
                }
                "film-range-all" if state.batch => {
                    state.lanes.clear();
                    state.lanes.insert(Lane::Camera);
                    for (&id, actor) in &film.actors {
                        state
                            .lanes
                            .extend(actor.fields.keys().map(|&slot| Lane::Field(id, slot)));
                        for k in 1..=3 + Property::ALL.len() as i64 {
                            let key = lane_key(id, k);
                            if exists(&film, key) {
                                state.lanes.insert(key);
                            }
                        }
                    }
                }
                "film-range-none" => {
                    state.lanes.clear();
                }
                "film-range-mark" if state.batch => {
                    let a = values[0].round().clamp(0., film.end as f64) as u32;
                    let b = values[1].round().clamp(0., film.end as f64) as u32;
                    state.selection = Some([a.min(b), a.max(b)]);
                    state.frame = a.min(b);
                }
                "film-range-in" => state.selection = Some([state.frame, last.max(state.frame)]),
                "film-range-out" => state.selection = Some([first.min(state.frame), state.frame]),
                "film-range-loop" => state.loop_range = !state.loop_range,
                _ if state.batch => {
                    let number = || {
                        ui.get_film_delta()
                            .trim()
                            .parse::<i32>()
                            .map_err(|_| invalid("Enter a whole frame number"))
                    };
                    let op = match verb {
                        "film-range-move" => RangeEdit::Move(number()?),
                        "film-range-copy" => RangeEdit::Copy(number()?),
                        "film-range-stretch" => RangeEdit::Stretch(
                            u32::try_from(number()?).map_err(|_| invalid("Invalid final frame"))?,
                        ),
                        "film-range-delete" => RangeEdit::Delete,
                        "film-range-reverse" => RangeEdit::Reverse,
                        _ => return Err(invalid("Unknown multi-track action")),
                    };
                    film.edit_range(&state.lanes, [first, last], op)?;
                    let after = match op {
                        RangeEdit::Move(d) | RangeEdit::Copy(d) => {
                            [first, last].map(|k| k.saturating_add_signed(d).min(film.end))
                        }
                        RangeEdit::Stretch(end) => [first, end],
                        _ => [first, last],
                    };
                    self.doc.transaction("Multi-track key edit", |map| {
                        map.scene.cinematic = Some(film);
                        validate(map, &self.assets)?;
                        map.to_scene()?;
                        Ok::<_, io::Error>(())
                    })?;
                    state.selection = Some(after);
                    state.frame = after[0];
                    result = "Selected tracks updated. Undo in one step";
                }
                _ => return Err(invalid("Enable multi-track selection")),
            }
            self.seek_camera();
            self.publish_film(ui, true);
            return Ok(result);
        }
        if matches!(
            verb,
            "film-shot-preview"
                | "film-play"
                | "film-step"
                | "film-select"
                | "film-seek"
                | "film-prev"
                | "film-next"
        ) {
            let default = Cinematic::default();
            let film = self
                .doc
                .current()
                .scene
                .cinematic
                .as_ref()
                .unwrap_or(&default);
            let frame = |v: f64| v.round().clamp(0., f64::from(film.end)) as u32;
            let looping = self.film.batch && self.film.loop_range;
            let [start, end] = if looping {
                self.film
                    .selection
                    .unwrap_or([0, film.end])
                    .map(|n| n.min(film.end))
            } else {
                [0, film.end]
            };
            let f = &mut self.film.frame;
            let mut refresh = false;
            match verb {
                "film-select" => {
                    let id = values[0] as u32;
                    let lane = values[1] as i64;
                    if !((id == 0 && lane == 0)
                        || (field_id(lane).is_some() && exists(film, lane_key(id, lane)))
                        || ((1..=3 + Property::ALL.len() as i64).contains(&lane)
                            && film.actors.contains_key(&id)))
                    {
                        return Err(invalid("Track changed"));
                    }
                    refresh = self.film.actor != id || self.film.lane != lane;
                    self.film.actor = id;
                    self.film.lane = lane;
                    if values[2] >= 0. {
                        *f = frame(values[2]);
                    }
                }
                "film-prev" | "film-next" => {
                    let times = keys(film, self.film.actor, self.film.lane);
                    let n = if verb == "film-next" {
                        times.into_iter().find(|v| *v > *f)
                    } else {
                        times.into_iter().rev().find(|v| *v < *f)
                    };
                    if let Some(at) = n {
                        *f = at;
                    }
                }
                "film-shot-preview" if self.film.lane == 0 => {
                    let shot = film
                        .shot_at(*f)
                        .ok_or_else(|| invalid("Select a camera shot"))?;
                    *f = shot.first;
                    self.film.solo_end = Some(shot.last);
                    ui.set_film_running(shot.last > shot.first);
                }
                "film-play" => {
                    if running {
                        return Ok("Cinematic preview paused");
                    }
                    if *f >= end || *f < start {
                        *f = start;
                    }
                    ui.set_film_running(true);
                }
                "film-step" => {
                    if !running {
                        return Ok("Paused");
                    }
                    if let Some(stop) = self.film.solo_end {
                        *f = (*f + 1).min(stop);
                        if *f == stop {
                            self.film.solo_end = None;
                            ui.set_film_running(false);
                        }
                    } else {
                        *f = if (*f >= end || *f < start) && (film.repeat || looping) {
                            start
                        } else {
                            (*f + 1).min(film.end)
                        };
                        if *f == film.end && !film.repeat && !looping {
                            ui.set_film_running(false);
                        }
                    }
                }
                _ => *f = frame(values[0]),
            }
            if verb != "film-select" || values[2] >= 0. {
                self.seek_camera();
            }
            self.publish_film(ui, refresh);
            return Ok("Preview timeline · Game events disabled");
        }
        let mut film = self
            .doc
            .current()
            .scene
            .cinematic
            .clone()
            .unwrap_or_default();
        let mut f = self.film.frame;
        let mut id = self.film.actor;
        let mut lane = self.film.lane;
        let mut changed = false;
        let mut seek = false;
        let frame = |n: f64| n.round().clamp(0., f64::from(film.end)) as u32;
        match verb {
            "film-shot-apply" | "film-shot-earlier" | "film-shot-later" | "film-shot-copy"
                if lane == 0 =>
            {
                let edit = match verb {
                    "film-shot-apply" => ShotEdit::Apply {
                        name: ui.get_film_shot_name().to_string(),
                        frames: ui
                            .get_film_shot_frames()
                            .trim()
                            .parse()
                            .map_err(|_| invalid("Enter a duration in frames"))?,
                    },
                    "film-shot-earlier" => ShotEdit::Earlier,
                    "film-shot-later" => ShotEdit::Later,
                    _ => ShotEdit::Duplicate,
                };
                f = film.edit_shot(f, edit)?;
                changed = true;
                seek = true;
            }
            "film-bind" if id != 0 => {
                let address = ui.get_film_field_path();
                let (component, path) = address
                    .trim()
                    .split_once('.')
                    .ok_or_else(|| invalid("Enter Component.field"))?;
                let track = film
                    .actors
                    .get_mut(&id)
                    .ok_or_else(|| invalid("Add an actor track first"))?;
                if let Some((&slot, _)) = track
                    .fields
                    .iter()
                    .find(|(_, t)| t.component == component && t.path == path)
                {
                    lane = FIRST_FIELD + i64::from(slot);
                } else {
                    let (p, value) = field_info(
                        self.doc.current(),
                        self.inspector.registry(),
                        id,
                        component,
                        path,
                    )?;
                    let curve = if p.kind == xrack_ecs::FieldKind::Number {
                        CameraCurve::Linear
                    } else {
                        CameraCurve::Cut
                    };
                    let slot = (0..64u32)
                        .find(|n| !track.fields.contains_key(n))
                        .ok_or_else(|| invalid("At most 64 reflected tracks per actor"))?;
                    track.fields.insert(
                        slot,
                        FieldTrack {
                            component: component.into(),
                            path: path.into(),
                            keys: BTreeMap::from([(f, FieldKey { value, curve })]),
                        },
                    );
                    lane = FIRST_FIELD + i64::from(slot);
                    changed = true;
                }
            }
            "film-channel" if id != 0 && film.actors.contains_key(&id) => {
                lane = if lane < 4 || channel(lane + 1).is_none() {
                    4
                } else {
                    lane + 1
                };
            }
            "film-add" => {
                id = self
                    .selected
                    .ok_or_else(|| invalid("Select an object first"))?;
                lane = 1;
                if let std::collections::btree_map::Entry::Vacant(e) = film.actors.entry(id) {
                    let map = self.doc.current();
                    let p = map
                        .objects
                        .iter()
                        .find(|p| p.id == id)
                        .ok_or_else(|| invalid("Target removed"))?;
                    let a = play::appearance(map, id);
                    e.insert(ActorTrack {
                        poses: [(
                            f,
                            TransformKey {
                                mm: play::position(map, p).map(|v| (v * 1000.).round() as i64),
                                yaw: a.yaw,
                                scale: a.scale,
                                visible: true,
                                curve: CameraCurve::Smooth,
                            },
                        )]
                        .into(),
                        ..Default::default()
                    });
                    changed = true;
                }
            }
            "film-import" => {
                let keys = self.local_camera_keys()?;
                if !film.camera.is_empty() {
                    return Err(invalid("Camera track exists. Remove the matching keyframe"));
                }
                film.camera = keys;
                lane = 0;
                id = 0;
                changed = true;
                seek = true;
            }
            "film-duration" => {
                film.end = values[0].round().clamp(1., MAX_FRAME.into()) as u32;
                f = f.min(film.end);
                changed = true;
            }
            "film-autoplay" => {
                film.autoplay = !film.autoplay;
                changed = true;
            }
            "film-loop" => {
                film.repeat = !film.repeat;
                changed = true;
            }
            "film-mute" | "film-remove" => {
                let t = film
                    .actors
                    .get_mut(&id)
                    .ok_or_else(|| invalid("Select an object track"))?;
                if verb == "film-mute" {
                    t.muted = !t.muted;
                } else {
                    film.actors.remove(&id);
                    lane = 0;
                    id = 0;
                }
                changed = true;
            }
            "film-split" if lane == 2 => {
                film.actors
                    .get_mut(&id)
                    .ok_or_else(|| invalid("Choose an actor track"))?
                    .split_clip(f)?;
                changed = true;
                seek = true;
            }
            "film-curve" => {
                let c = match lane {
                    0 => film.camera.get_mut(&f).map(|k| &mut k.curve),
                    1 => film
                        .actors
                        .get_mut(&id)
                        .and_then(|t| t.poses.get_mut(&f))
                        .map(|k| &mut k.curve),
                    n if n >= FIRST_FIELD => film
                        .actors
                        .get_mut(&id)
                        .and_then(|t| t.fields.get_mut(&field_id(n)?)?.keys.get_mut(&f))
                        .map(|k| &mut k.curve),
                    _ => channel(lane)
                        .and_then(|c| {
                            film.actors
                                .get_mut(&id)?
                                .properties
                                .get_mut(&c)?
                                .get_mut(&f)
                        })
                        .map(|k| &mut k.curve),
                }
                .ok_or_else(|| invalid("Locate a keyframe with an interpolation curve"))?;
                *c = curve(*c);
                changed = true;
            }
            "film-move" | "film-delete" => {
                let remove = verb == "film-delete";
                let to = frame(values[0]);
                if lane == 0 {
                    edit(&mut film.camera, f, to, remove)?;
                } else {
                    let t = film
                        .actors
                        .get_mut(&id)
                        .ok_or_else(|| invalid("Object track not found"))?;
                    match lane {
                        1 => edit(&mut t.poses, f, to, remove)?,
                        2 => edit(&mut t.clips, f, to, remove)?,
                        3 => edit(&mut t.cues, f, to, remove)?,
                        n if n >= FIRST_FIELD => {
                            let slot = field_id(n).ok_or_else(|| invalid("Bad field slot"))?;
                            let track = t
                                .fields
                                .get_mut(&slot)
                                .ok_or_else(|| invalid("Missing field track"))?;
                            edit(&mut track.keys, f, to, remove)?;
                            if track.keys.is_empty() {
                                t.fields.remove(&slot);
                                lane = 1;
                            }
                        }
                        _ => {
                            let prop = channel(lane).ok_or_else(|| invalid("Unknown channel"))?;
                            let values = t
                                .properties
                                .get_mut(&prop)
                                .ok_or_else(|| invalid("Missing property key"))?;
                            edit(values, f, to, remove)?;
                            if values.is_empty() {
                                t.properties.remove(&prop);
                            }
                        }
                    }
                }
                if !remove {
                    f = to;
                }
                changed = true;
                seek = true;
            }
            "film-record" => {
                if lane == 0 {
                    let interp = film.camera.get(&f).map_or(CameraCurve::Smooth, |k| k.curve);
                    let mut key = Shot::capture(self.camera.pose(), interp);
                    if let Some(old) = film.camera.get(&f) {
                        key.name.clone_from(&old.name);
                    }
                    film.camera.insert(f, key);
                } else {
                    let t = film
                        .actors
                        .get_mut(&id)
                        .ok_or_else(|| invalid("Select a track"))?;
                    match lane {
                        n if n >= FIRST_FIELD => {
                            let field = t
                                .fields
                                .get_mut(&field_id(n).ok_or_else(|| invalid("Invalid field slot"))?)
                                .ok_or_else(|| invalid("Missing field track"))?;
                            let curve = field
                                .keys
                                .range(..=f)
                                .next_back()
                                .or_else(|| field.keys.first_key_value())
                                .map_or(CameraCurve::Cut, |(_, k)| k.curve);
                            field.keys.insert(
                                f,
                                FieldKey {
                                    value: ui.get_film_scalar().to_string(),
                                    curve,
                                },
                            );
                        }
                        n if n >= 4 => {
                            let prop = channel(n).ok_or_else(|| invalid("Unknown channel"))?;
                            let value = ui
                                .get_film_scalar()
                                .trim()
                                .parse::<i32>()
                                .map_err(|_| invalid("Enter an integer property value"))?;
                            if !prop.range().contains(&value) {
                                return Err(invalid("Value outside property range"));
                            }
                            if matches!(prop, Property::LightPower | Property::LightRadius)
                                && !self
                                    .doc
                                    .current()
                                    .scene
                                    .components(id)
                                    .is_some_and(|c| c.contains_key("SceneLight"))
                            {
                                return Err(invalid(
                                    "Attach SceneLight before setting a light key",
                                ));
                            }
                            let keys = t.properties.entry(prop).or_default();
                            let curve = keys.get(&f).map_or(CameraCurve::Linear, |k| k.curve);
                            keys.insert(f, ScalarKey { value, curve });
                        }
                        1 => {
                            let mm = [
                                number(&ui.get_film_x())?,
                                number(&ui.get_film_y())?,
                                number(&ui.get_film_z())?,
                            ]
                            .map(|n| (1000. * n).round() as i64);
                            let yaw = number(&ui.get_film_yaw())?.round() as i32;
                            let scale = number(&ui.get_film_scale())?.round() as i32;
                            let curve = t.poses.get(&f).map_or(CameraCurve::Smooth, |k| k.curve);
                            t.poses.insert(
                                f,
                                TransformKey {
                                    mm,
                                    yaw,
                                    scale,
                                    visible: ui.get_film_visible(),
                                    curve,
                                },
                            );
                        }
                        2 => {
                            let offset = number(&ui.get_film_offset())?;
                            if !(0.0..=f64::from(MAX_FRAME * 16)).contains(&offset) {
                                return Err(invalid("Invalid source frame"));
                            }
                            t.clips.insert(
                                f,
                                ClipKey {
                                    name: ui.get_film_clip().trim().into(),
                                    offset: (offset * 100.).round() as u32,
                                    span: ui
                                        .get_film_span()
                                        .trim()
                                        .parse()
                                        .map_err(|_| invalid("Enter the duration in frames"))?,
                                    speed: ui
                                        .get_film_speed()
                                        .trim()
                                        .parse()
                                        .map_err(|_| invalid("Enter a nonzero speed in percent"))?,
                                    looping: ui.get_film_repeat(),
                                    fade: ui.get_film_fade().parse().map_err(|_| {
                                        invalid("Blend frames must be nonnegative integers")
                                    })?,
                                },
                            );
                        }
                        _ => {
                            if !self
                                .doc
                                .current()
                                .scene
                                .components(id)
                                .is_some_and(|d| d.contains_key("Appearance"))
                            {
                                return Err(invalid(
                                    "Event tracks require an Appearance component",
                                ));
                            }
                            t.cues.insert(
                                f,
                                ui.get_film_code()
                                    .parse()
                                    .map_err(|_| invalid("Integer event ID required"))?,
                            );
                        }
                    }
                }
                changed = true;
            }
            _ => return Err(invalid("Unknown timeline command")),
        }
        if changed {
            for (&actor, t) in &film.actors {
                for field in t.fields.values() {
                    let data = self
                        .doc
                        .current()
                        .scene
                        .components(actor)
                        .and_then(|d| d.get(&field.component))
                        .ok_or_else(|| invalid("Missing timeline component"))?;
                    field.validate_fields(self.inspector.registry(), data)?;
                }
            }
            self.doc.edit(|m| {
                m.scene.cinematic = Some(film);
                validate(m, &self.assets)?;
                m.validate()
            })?;
        }
        self.film.actor = id;
        self.film.lane = lane;
        self.film.frame = f;
        if seek {
            self.seek_camera();
        }
        self.publish_film(ui, true);
        Ok(if changed {
            "Cinematic updated, Undoable"
        } else {
            "Preview timeline · Game events disabled"
        })
    }
}
