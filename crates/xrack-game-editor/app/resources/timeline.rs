//! Clip and channel cursor state is local to each animation window.
//! Authored key data is owned by the shared document history.
use super::{Rc, RefCell, SceneScope, State, io};
use animation_ui::{AnimationDesk, TimelineKey};
use std::fmt::Write;
use xrack_game_editor::resources::timeline::{KeyEdit, TrackView, track_view};
use xrack_runtime::scene3d::MeshInterpolation;

#[derive(Default)]
pub(super) struct Cursor {
    track: usize,
    key: usize,
    axis: Option<usize>,
}
impl Cursor {
    // Start on the channel with the largest motion. Keep a manual selection
    // stable even if edits change the relative range of the other axes.
    fn axis(&self, track: &TrackView) -> usize {
        let last = if track.channel == "rotation" { 3 } else { 2 };
        self.axis.map_or_else(
            || {
                let mut best = 0;
                let mut span = 0.;
                for axis in 0..=last {
                    let (lo, hi) = range(track, axis);
                    if hi - lo > span {
                        span = hi - lo;
                        best = axis;
                    }
                }
                best
            },
            |axis| axis.min(last),
        )
    }
}
fn range(track: &TrackView, axis: usize) -> (f64, f64) {
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    for (i, _) in track.track.times.iter().enumerate() {
        if let Ok(key) = track.key(i) {
            min = min.min(f64::from(key[axis]));
            max = max.max(f64::from(key[axis]));
        }
    }
    let margin = ((max - min) * 0.15).max(0.05);
    (min - margin, max + margin)
}
fn set_values(ui: &mut AnimationDesk, time: f32, values: [f32; 4]) {
    ui.set_key_time(time.to_string());
    ui.set_value_x(values[0].to_string());
    ui.set_value_y(values[1].to_string());
    ui.set_value_z(values[2].to_string());
    ui.set_value_w(values[3].to_string());
}
fn sample_time(t: f64) -> f32 {
    t as f32
}
pub(super) fn publish(ui: &mut AnimationDesk, s: &State, clip: &str) -> io::Result<()> {
    let model = s.model.as_ref().map(|mesh| s.doc.baked(mesh)).transpose()?;
    if let Some(model) = &model {
        ui.set_model(model.clone());
    }
    let Some(track) = model
        .as_ref()
        .and_then(|mesh| track_view(mesh, clip, s.timeline.track).ok())
    else {
        ui.set_tangents(false);
        ui.set_curve(String::new());
        ui.set_keys(vec![]);
        ui.set_track_label(String::new());
        ui.set_mode_label(String::new());
        ui.set_range_label(String::new());
        ui.set_duration(1.);
        ui.set_quaternion(false);
        return Ok(());
    };
    let rotation = track.channel == "rotation";
    let axis = s.timeline.axis(&track);
    let selected = s
        .timeline
        .key
        .min(track.track.times.len().saturating_sub(1));
    let duration = f64::from(track.duration).max(0.001);
    let (min, max) = range(&track, axis);
    let project = |v: f32| 148. - (f64::from(v) - min) * 127. / (max - min);
    let mut curve = String::new();
    for i in 0..=240 {
        let t = i as f64 / 240.;
        let sample = track.sample(sample_time(t * duration))?;
        let _ = write!(
            curve,
            "{}{:.2} {:.2} ",
            if i == 0 { "M" } else { "L" },
            25. + t * 927.,
            project(sample[axis])
        );
    }
    let mut keys = Vec::new();
    for (i, &time) in track.track.times.iter().enumerate() {
        let v = track.key(i)?;
        if selected == i {
            set_values(ui, time, v);
        }
        keys.push(TimelineKey {
            slot: i as i64,
            at: 25. + f64::from(time) * 927. / duration,
            level: project(v[axis]),
            active: i == selected,
        });
    }
    let tangent = track.tangent(selected, axis);
    ui.set_tangents(tangent.is_some());
    if let Some([a, b]) = tangent {
        ui.set_incoming(a.to_string());
        ui.set_outgoing(b.to_string());
    }
    ui.set_curve(curve);
    ui.set_keys(keys);
    ui.set_quaternion(rotation);
    ui.set_channel(axis as i64);
    ui.set_duration(duration);
    ui.set_track_label(format!(
        "{} / {}   •   #{}   {}   •   {} keys",
        s.timeline.track + 1,
        track.count,
        track.node,
        track.channel,
        track.track.times.len()
    ));
    ui.set_range_label(format!(
        "0 s     —     {duration:.3} s       ·       {}   {min:.3}  …  {max:.3}",
        ["X", "Y", "Z", "W"][axis]
    ));
    ui.set_mode_label(
        match track.track.interpolation {
            MeshInterpolation::Linear => "linear",
            MeshInterpolation::Step => "step",
            MeshInterpolation::CubicSpline => "smooth",
        }
        .into(),
    );
    Ok(())
}

fn change(
    ui: &mut AnimationDesk,
    s: &mut State,
    op: &str,
    index: i64,
    dx: f64,
    dy: f64,
) -> io::Result<()> {
    if !dx.is_finite() || !dy.is_finite() {
        return Err(io::Error::other("Invalid keyframe gesture"));
    }
    let mesh = s
        .model
        .as_ref()
        .ok_or_else(|| io::Error::other("Choose a model with animated channels"))?;
    let clip = ui.get_clip();
    let view = track_view(&s.doc.baked(mesh)?, &clip, s.timeline.track)?;
    let active = s.timeline.key.min(view.track.times.len().saturating_sub(1));
    let axis = s.timeline.axis(&view);
    let parse = |s: String| s.trim().parse::<f32>().map_err(io::Error::other);
    let mut cursor = None;
    let edit = match op {
        "axis" => {
            if !(0..4).contains(&index) {
                return Err(io::Error::other("Invalid axis"));
            }
            s.timeline.axis = Some(index as usize);
            return Ok(());
        }
        "track" => {
            s.timeline.track = (s.timeline.track as i64 + index.clamp(-1, 1))
                .rem_euclid(view.count as i64) as usize;
            s.timeline.key = 0;
            s.timeline.axis = None;
            return Ok(());
        }
        "key" => {
            let i = usize::try_from(index).map_err(io::Error::other)?;
            let mut value = view.key(i)?;
            let old = view.track.times[i];
            if dx.hypot(dy) < 2. {
                s.timeline.key = i;
                ui.set_seconds(old.into());
                return Ok(());
            }
            let (min, max) = range(&view, axis);
            let time = (old + dx as f32 / 927. * view.duration).clamp(0., view.duration);
            value[axis] -= (dy * (max - min) / 127.) as f32;
            cursor = Some(time);
            KeyEdit::Move {
                index: i,
                time,
                value,
            }
        }
        "apply" => {
            let time = parse(ui.get_key_time())?;
            let value = [
                parse(ui.get_value_x())?,
                parse(ui.get_value_y())?,
                parse(ui.get_value_z())?,
                parse(ui.get_value_w())?,
            ];
            cursor = Some(time);
            KeyEdit::Move {
                index: active,
                time,
                value,
            }
        }
        "insert" => {
            let time = sample_time(ui.get_seconds()).clamp(0., view.duration);
            cursor = Some(time);
            KeyEdit::Put {
                time,
                value: view.sample(time)?,
            }
        }
        "tangent" | "auto-tangent" => KeyEdit::Tangent {
            index: active,
            axis,
            slopes: if op == "tangent" {
                Some([parse(ui.get_incoming())?, parse(ui.get_outgoing())?])
            } else {
                None
            },
        },
        "remove" => KeyEdit::Remove(active),
        "clear" => KeyEdit::Clear,
        "step" => KeyEdit::Interpolation("step"),
        "linear" => KeyEdit::Interpolation("linear"),
        "smooth" => KeyEdit::Interpolation("smooth"),
        "cue" => {
            let tick = (ui.get_seconds() * 50.).round() as u32;
            return s.doc.edit(&s.profile, "cue_tick", &tick.to_string());
        }
        _ => return Err(io::Error::other("Unknown curve command")),
    };
    s.doc.key_edit(mesh, &clip, s.timeline.track, edit)?;
    s.timeline.axis = Some(axis);
    if let Some(time) = cursor {
        let updated = track_view(&s.doc.baked(mesh)?, &clip, s.timeline.track)?;
        s.timeline.key = updated.track.times.partition_point(|v| *v < time);
        ui.set_seconds(f64::from(time));
    }
    Ok(())
}
pub(super) fn connect(
    ui: &AnimationDesk,
    state: Rc<RefCell<State>>,
    scope: &mut SceneScope,
    publish: fn(&mut AnimationDesk, &State) -> io::Result<()>,
) {
    scope.keep(
        ui.timeline()
            .connect_component(ui.as_weak(), move |ui, (op, idx, dx, dy)| {
                ui.set_playing(false);
                let mut s = state.borrow_mut();
                let result = change(ui, &mut s, op, *idx, *dx, *dy).and_then(|_| publish(ui, &s));
                ui.set_failure(result.err().map_or_else(String::new, |err| err.to_string()));
            }),
    );
}
