use crate::{
    Brush, GradientStop, ItemKind, Length, Node, Percent, Point3D, RowKey, Value, Vector3D,
    scene3d::SceneModel,
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use xrack_core::mix_color;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Easing(Option<[f64; 4]>);

impl Easing {
    pub const LINEAR: Self = Self(None);

    pub fn cubic_bezier(x1: f64, y1: f64, x2: f64, y2: f64) -> Option<Self> {
        ((0.0..=1.0).contains(&x1) && (0.0..=1.0).contains(&x2) && y1.is_finite() && y2.is_finite())
            .then_some(Self(Some([x1, y1, x2, y2])))
    }

    fn sample(self, progress: f64) -> f64 {
        let Some([x1, y1, x2, y2]) = self.0 else {
            return progress;
        };
        if progress == 0.0 || progress == 1.0 {
            return progress;
        }
        let coordinate = |p1: f64, p2: f64, t: f64| {
            let inverse = 1.0 - t;
            (3.0 * inverse * inverse * t) * p1 + (3.0 * inverse * t * t) * p2 + t * t * t
        };
        // The x axis is monotonic. Bisection also handles horizontal tangents
        // and curves whose two x control points coincide.
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..24 {
            let mid = (low + high) * 0.5;
            if coordinate(x1, x2, mid) < progress {
                low = mid;
            } else {
                high = mid;
            }
        }
        coordinate(y1, y2, (low + high) * 0.5)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Animation {
    duration: Duration,
    delay: Duration,
    easing: Easing,
}

impl Animation {
    pub fn new(duration_ms: u64, delay_ms: u64, easing: Easing) -> Self {
        Self {
            duration: Duration::from_millis(duration_ms),
            delay: Duration::from_millis(delay_ms),
            easing,
        }
    }

    fn is_immediate(self) -> bool {
        self.duration.is_zero() && self.delay.is_zero()
    }
}

// Most animated items have just one declaration. Keep it inside the
// shared motion object. Multiple declarations retain property-name order.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Motion {
    standalone: Bindings,
    pub(crate) state_timings: BTreeMap<&'static str, StateTiming>,
}

type Binding = (&'static str, Animation);

#[derive(Clone, Debug, Default, PartialEq)]
enum Bindings {
    #[default]
    Empty,
    One(Binding),
    Many(Vec<Binding>),
}

impl Motion {
    pub(crate) const EMPTY: Self = Self {
        standalone: Bindings::Empty,
        state_timings: BTreeMap::new(),
    };

    pub(crate) fn animations(&self) -> &[Binding] {
        match &self.standalone {
            Bindings::Empty => &[],
            Bindings::One(value) => std::slice::from_ref(value),
            Bindings::Many(values) => values,
        }
    }

    pub(crate) fn animation(&self, name: &str) -> Option<&Animation> {
        match &self.standalone {
            Bindings::Empty => None,
            Bindings::One((key, value)) => (*key == name).then_some(value),
            Bindings::Many(values) => values
                .binary_search_by(|(key, _)| (*key).cmp(name))
                .ok()
                .map(|i| &values[i].1),
        }
    }
}

impl Node {
    /// Immediate standalone animations do not need a scene entry.
    #[doc(hidden)]
    pub fn set_animation(&mut self, property: &'static str, timing: Animation) {
        if timing.is_immediate() {
            return;
        }
        // Resolve the insertion point before writing. Repeating an existing
        // declaration must not detach the shared node or its motion state.
        let values = self.common.animations();
        let at = values.partition_point(|(name, _)| *name < property);
        let replacing = values.get(at).is_some_and(|(name, _)| *name == property);
        if replacing && values[at].1 == timing {
            return;
        }
        let next = (property, timing);
        let bindings = &mut self.motion_mut().standalone;
        match bindings {
            Bindings::Empty => *bindings = Bindings::One(next),
            Bindings::One(value) if replacing => *value = next,
            Bindings::One(value) => {
                let mut values = Vec::with_capacity(6);
                values.extend(if at == 0 {
                    [next, *value]
                } else {
                    [*value, next]
                });
                *bindings = Bindings::Many(values);
            }
            Bindings::Many(values) if replacing => values[at] = next,
            Bindings::Many(values) => values.insert(at, next),
        }
    }

    #[doc(hidden)]
    pub fn set_state_timing(&mut self, property: &'static str, timing: StateTiming) {
        if self.common.state_timings().get(property) != Some(&timing) {
            self.motion_mut().state_timings.insert(property, timing);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StateTiming {
    pub case: i64,
    pub enter: Option<Animation>,
    pub exit: Option<Animation>,
}

struct Track {
    from: Value,
    begin: Duration,
    end: Duration,
    easing: Easing,
}

impl Track {
    fn sample(&self, to: &Value, now: Duration) -> Option<Value> {
        if now >= self.end {
            return None;
        }
        if now <= self.begin {
            return Some(self.from.clone());
        }
        let progress = (now - self.begin).as_secs_f64() / (self.end - self.begin).as_secs_f64();
        interpolate(&self.from, to, self.easing.sample(progress))
    }

    fn retarget(
        previous: &Value,
        next: &Value,
        old: Option<Track>,
        timing: Option<Animation>,
        now: Duration,
    ) -> Option<Self> {
        if timing.is_some_and(Animation::is_immediate) {
            return None;
        }
        let old = old.filter(|track| now < track.end);
        if previous == next {
            return old;
        }
        let timing = timing?;
        let from = old
            .and_then(|track| track.sample(previous, now))
            .unwrap_or_else(|| previous.clone());
        if from == *next || interpolate(&from, next, 0.0).is_none() {
            return None;
        }
        let begin = now.saturating_add(timing.delay);
        Some(Self {
            from,
            begin,
            end: begin.saturating_add(timing.duration),
            easing: timing.easing,
        })
    }
}

type Tracks = BTreeMap<Vec<usize>, BTreeMap<&'static str, Track>>;
type MountedTargets = BTreeMap<String, BTreeMap<&'static str, MountedTrack>>;
type MountedTracks = BTreeMap<Vec<usize>, MountedTargets>;

struct MountedTrack {
    track: Track,
    target: Value,
}

fn retarget_mounted(
    previous: &SceneModel,
    next: &SceneModel,
    mut old: MountedTargets,
    now: Duration,
) -> MountedTargets {
    let before = previous.mounted_motion_targets();
    let mut result = BTreeMap::new();
    for (reference, properties) in next.mounted_motion_targets() {
        let Some(previous) = before.get(&reference) else {
            continue;
        };
        let mut active = old.remove(&reference).unwrap_or_default();
        let mut tracks = BTreeMap::new();
        for property in properties {
            let Some(prior) = previous.iter().find(|prior| prior.name == property.name) else {
                continue;
            };
            let timing = match property.state {
                Some(state) => prior
                    .state
                    .filter(|prior| prior.case != state.case)
                    .and_then(|prior| state.enter.or(prior.exit)),
                None => property.animation,
            };
            let target = property.target();
            let previous_track = active.remove(property.name).map(|entry| entry.track);
            if let Some(track) =
                Track::retarget(&prior.target(), &target, previous_track, timing, now)
            {
                tracks.insert(property.name, MountedTrack { track, target });
            }
        }
        if !tracks.is_empty() {
            result.insert(reference, tracks);
        }
    }
    result
}

#[derive(Default)]
pub struct SceneTransition {
    tracks: Tracks,
    mounted: MountedTracks,
}

// Only match siblings. A nested repeater can display the same model in several
// parents, and separate views can display different copies of the same row.
fn previous_row_indices(previous: &Node, next: &Node) -> HashMap<RowKey, usize> {
    let mut indices = HashMap::new();
    let mut seen = HashSet::new();
    for (index, child) in previous.materialized_children() {
        if let Some(key) = child.routing_row_key() {
            if seen.insert(key) {
                indices.insert(key, index);
            } else {
                indices.remove(&key);
            }
        }
    }
    // Ambiguous identities must never move a track between slots.
    seen.clear();
    for (_, child) in next.materialized_children() {
        if let Some(key) = child.routing_row_key()
            && !seen.insert(key)
        {
            indices.remove(&key);
        }
    }
    indices
}

impl SceneTransition {
    /// Resolve the visual scene at an explicit frame time for any frame driver.
    pub fn sample_shared(&self, target: &Rc<Node>, elapsed: Duration) -> Rc<Node> {
        match self.frame(target, elapsed) {
            Cow::Borrowed(_) => Rc::clone(target),
            Cow::Owned(scene) => Rc::new(scene),
        }
    }

    pub fn between(previous: &Node, next: &Node) -> Self {
        let mut result = Self::default();
        result.retarget(previous, next, Duration::ZERO);
        result
    }

    /// Replace the targets at this instant on the same scene clock.
    /// Unchanged targets keep their original start and end times.
    pub fn retarget(&mut self, previous: &Node, next: &Node, now: Duration) {
        fn collect(
            previous: &Node,
            next: &Node,
            old_path: &mut Vec<usize>,
            path: &mut Vec<usize>,
            old: &mut SceneTransition,
            new: &mut SceneTransition,
            now: Duration,
        ) {
            if previous.kind != next.kind
                || previous.element_id() != next.element_id()
                || previous.row_key != next.row_key
                || previous.row_scope != next.row_scope
                || previous.metadata.services.loader_mount != next.metadata.services.loader_mount
            {
                return;
            }
            let mut old_at_path = old.tracks.remove(old_path.as_slice()).unwrap_or_default();
            let mut tracks = BTreeMap::new();
            let mut track = |property, timing: Option<Animation>| {
                let (Some(previous_target), Some(next_target)) = (
                    previous
                        .properties
                        .get(property)
                        .and_then(crate::PropertyRef::to_value),
                    next.properties
                        .get(property)
                        .and_then(crate::PropertyRef::to_value),
                ) else {
                    return;
                };
                let old = old_at_path.remove(property);
                if let Some(track) =
                    Track::retarget(&previous_target, &next_target, old, timing, now)
                {
                    tracks.insert(property, track);
                }
            };
            for &(property, timing) in next.common.animations() {
                track(property, Some(timing));
            }
            for (&property, next_state) in next.common.state_timings() {
                let timing = previous
                    .common
                    .state_timings()
                    .get(property)
                    .filter(|state| state.case != next_state.case)
                    .and_then(|state| next_state.enter.or(state.exit));
                track(property, timing);
            }
            if !tracks.is_empty() {
                new.tracks.insert(path.clone(), tracks);
            }
            if crate::scene3d::ENABLED
                && next.kind == ItemKind::SceneView3D
                && let (
                    Some(crate::PropertyRef::SceneObjects(before)),
                    Some(crate::PropertyRef::SceneObjects(after)),
                ) = (
                    previous.properties.get("model"),
                    next.properties.get("model"),
                )
            {
                let tracks = retarget_mounted(
                    before,
                    after,
                    old.mounted.remove(old_path.as_slice()).unwrap_or_default(),
                    now,
                );
                if !tracks.is_empty() {
                    new.mounted.insert(path.clone(), tracks);
                }
            }
            // Keep the positional fast path for unchanged siblings. Build a
            // lookup once per reordered parent, using only materialized rows.
            let mut rows = None;
            for (index, child) in next.materialized_children() {
                let (old_index, prior) = match previous.child_at(index) {
                    Some(prior) if prior.routing_row_key() == child.routing_row_key() => {
                        (index, prior)
                    }
                    _ => {
                        let Some(key) = child.routing_row_key() else {
                            continue;
                        };
                        let indices =
                            rows.get_or_insert_with(|| previous_row_indices(previous, next));
                        let Some(&source) = indices.get(&key) else {
                            continue;
                        };
                        let Some(prior) = previous.child_at(source) else {
                            continue;
                        };
                        (source, prior)
                    }
                };
                old_path.push(old_index);
                path.push(index);
                collect(prior, child, old_path, path, old, new, now);
                path.pop();
                old_path.pop();
            }
        }
        let mut old = std::mem::take(self);
        collect(
            previous,
            next,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut old,
            self,
            now,
        );
    }

    /// Return the earliest useful frame time. Pending delays can sleep until
    /// their start time. A running interpolation needs another frame now.
    pub fn next_frame(&self, elapsed: Duration) -> Option<Duration> {
        self.tracks
            .values()
            .flat_map(|tracks| tracks.values())
            .chain(
                self.mounted
                    .values()
                    .flat_map(|nodes| nodes.values())
                    .flat_map(|tracks| tracks.values())
                    .map(|entry| &entry.track),
            )
            .filter(|track| elapsed < track.end)
            .map(|track| track.begin.max(elapsed))
            .min()
    }

    pub fn running(&self, elapsed: Duration) -> bool {
        self.next_frame(elapsed).is_some()
    }

    pub fn frame<'a>(&self, target: &'a Node, elapsed: Duration) -> Cow<'a, Node> {
        if !self.running(elapsed) {
            return Cow::Borrowed(target);
        }
        let mut frame = target.clone();
        let mut spatial_views = BTreeSet::new();
        for (path, tracks) in &self.tracks {
            if tracks.values().all(|track| elapsed >= track.end) {
                continue;
            }
            let mut node = Some(&mut frame);
            let mut viewport = None;
            for (depth, &index) in path.iter().enumerate() {
                node = node.and_then(|node| {
                    if node.kind == ItemKind::SceneView3D {
                        viewport = node
                            .metadata
                            .spatial
                            .spatial_frame_projection
                            .as_ref()
                            .map(|_| depth);
                    }
                    node.child_at_mut(index)
                });
            }
            let Some(node) = node else {
                continue;
            };
            let spatial = node.kind.is_spatial() && viewport.is_some();
            let mut spatial_changed = false;
            for (&property, track) in tracks {
                let key = crate::PropertyKey::from(property);
                if let Some(value) = node.properties.get(key)
                    && let Some(interpolated) = value
                        .to_value()
                        .and_then(|target| track.sample(&target, elapsed))
                {
                    spatial_changed |= spatial && value != interpolated.property_ref();
                    // Sampling uses the type of the already validated target.
                    node.write_input(key, crate::PropertyValue::from_expression(interpolated));
                }
            }
            if spatial_changed && let Some(depth) = viewport {
                spatial_views.insert(&path[..depth]);
            }
        }
        if !crate::scene3d::ENABLED {
            return Cow::Owned(frame);
        }
        // Descendant views are prepared before a view that can capture them.
        for path in spatial_views.into_iter().rev() {
            if let Some(view) = path
                .iter()
                .try_fold(&mut frame, |node, &index| node.child_at_mut(index))
            {
                view.reproject_spatial_frame();
            }
        }
        // Resolve mounted poses after projecting local parent motion so both
        // layers of movement contribute to the same layout and pick snapshot.
        for (path, nodes) in &self.mounted {
            if nodes
                .values()
                .all(|tracks| tracks.values().all(|entry| elapsed >= entry.track.end))
            {
                continue;
            }
            if let Some(view) = path
                .iter()
                .try_fold(&mut frame, |node, &index| node.child_at_mut(index))
                && let Some(crate::PropertyRef::SceneObjects(model)) = view.properties.get("model")
                && let Some(sampled) = model.sample_mounted_motion(|reference, property| {
                    let entry = nodes.get(reference)?.get(property)?;
                    entry.track.sample(&entry.target, elapsed)
                })
            {
                view.apply_mounted_motion_sample(sampled);
            }
        }
        Cow::Owned(frame)
    }
}

fn mix(a: f64, b: f64, amount: f64) -> f64 {
    a * (1.0 - amount) + b * amount
}

fn mix_stops(a: &[GradientStop], b: &[GradientStop], amount: f64) -> Option<Arc<[GradientStop]>> {
    if a.len() != b.len() {
        return None;
    }
    let position_progress = amount.clamp(0.0, 1.0);
    Some(
        a.iter()
            .zip(b)
            .map(|(a, b)| GradientStop {
                offset: mix(a.offset, b.offset, position_progress),
                color: mix_color(a.color, b.color, amount),
            })
            .collect(),
    )
}

fn interpolate(from: &Value, to: &Value, amount: f64) -> Option<Value> {
    if !amount.is_finite() {
        return None;
    }
    let number = |a: f64, b: f64| {
        let result = mix(a, b, amount);
        result.is_finite().then_some(result)
    };
    Some(match (from, to) {
        (Value::Int(a), Value::Int(b)) => {
            Value::Int(mix(*a as f64, *b as f64, amount).round() as i64)
        }
        (Value::Float(a), Value::Float(b)) => Value::Float(number(*a, *b)?),
        (Value::Length(Length(a)), Value::Length(Length(b))) => {
            Value::Length(Length(number(*a, *b)?))
        }
        (Value::Percent(Percent(a)), Value::Percent(Percent(b))) => {
            Value::Percent(Percent(number(*a, *b)?))
        }
        (Value::Point3D(a), Value::Point3D(b)) => Value::Point3D(Point3D::new(
            number(a.x, b.x)?,
            number(a.y, b.y)?,
            number(a.z, b.z)?,
        )),
        (Value::Vector3D(a), Value::Vector3D(b)) => Value::Vector3D(Vector3D::new(
            number(a.x, b.x)?,
            number(a.y, b.y)?,
            number(a.z, b.z)?,
        )),
        (Value::Quaternion3D(a), Value::Quaternion3D(b)) => {
            Value::Quaternion3D(a.slerp(*b, amount))
        }
        (Value::Color(a) | Value::Brush(Brush::Solid(a)), Value::Color(b)) => {
            Value::Color(mix_color(*a, *b, amount))
        }
        (Value::Color(a) | Value::Brush(Brush::Solid(a)), Value::Brush(Brush::Solid(b))) => {
            Value::Brush(Brush::Solid(mix_color(*a, *b, amount)))
        }
        (
            Value::Brush(Brush::Linear {
                angle_degrees: a,
                stops: from,
            }),
            Value::Brush(Brush::Linear {
                angle_degrees: b,
                stops: to,
            }),
        ) => Value::Brush(Brush::Linear {
            angle_degrees: number(*a, *b)?,
            stops: mix_stops(from, to, amount)?,
        }),
        (
            Value::Brush(Brush::Radial { stops: from }),
            Value::Brush(Brush::Radial { stops: to }),
        ) => Value::Brush(Brush::Radial {
            stops: mix_stops(from, to, amount)?,
        }),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Color;

    fn time(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn rectangle(width: f64, timing: Animation) -> Node {
        let mut node = Node::new("Rectangle", Some("bar"));
        node.write_input("width", Length(width));
        node.motion_mut().standalone = Bindings::One(("width", timing));
        node
    }

    #[test]
    fn moving_nested_rows_keeps_independent_tracks_and_deadlines() {
        let scene = |rows: &[(u64, &[(u64, f64)])]| {
            let mut group = Node::new("Rectangle", None);
            for &(id, items) in rows {
                let mut row = Node::new("Rectangle", None);
                row.set_row_key(Some(crate::RowKey::from_parts([1, id, 0])));
                for &(key, width) in items {
                    let mut child = rectangle(width, Animation::new(100, 0, Easing::LINEAR));
                    child.set_row_key(Some(crate::RowKey::from_parts([2, key, 0])));
                    row.push_child(child);
                }
                group.push_child(row);
            }
            group
        };
        let start = scene(&[(1, &[(1, 10.), (2, 20.)]), (2, &[(1, 200.)])]);
        let first = scene(&[(1, &[(1, 110.), (2, 120.)]), (2, &[(1, 400.)])]);
        let mut transition = SceneTransition::between(&start, &first);
        let moved = scene(&[(2, &[(1, 400.)]), (1, &[(2, 120.), (1, 160.)])]);
        transition.retarget(&first, &moved, time(50));
        let sample = |ms| {
            let frame = transition.frame(&moved, time(ms));
            frame
                .children
                .iter()
                .flat_map(|row| row.children.iter())
                .map(|node| node.length("width").unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(sample(50), [300., 70., 60.]);
        assert_eq!(sample(100), [400., 120., 110.]);
        assert!(!transition.running(time(150)));
    }

    #[test]
    fn moved_rows_respect_view_scope_and_replaced_mounts() {
        let row = |scope, width| {
            let mut node = rectangle(width, Animation::new(100, 0, Easing::LINEAR));
            node.set_row_key(Some(RowKey::from_parts([9, 1, 0])));
            node.set_row_scope(scope);
            node
        };
        let mut start = Node::new("Rectangle", None);
        start.set_children(vec![row(1, 10.), row(2, 100.)]);
        let mut moved = start.clone();
        moved.set_children(vec![row(2, 200.), row(1, 30.)]);
        let transition = SceneTransition::between(&start, &moved);
        let frame = transition.frame(&moved, time(50));
        assert_eq!(frame.children[0].length("width"), Some(150.));
        assert_eq!(frame.children[1].length("width"), Some(20.));

        let mut replaced = row(1, 70.);
        replaced.set_loader_mount(Default::default());
        let mut original = row(1, 30.);
        original.set_loader_mount(Default::default());
        assert!(!SceneTransition::between(&original, &replaced).running(time(0)));

        // Neither side may lend a track to an ambiguous sibling.
        let mut duplicate = start.clone();
        duplicate.set_children(vec![row(1, 90.), row(1, 70.)]);
        let mut single = start.clone();
        single.set_children(vec![row(2, 10.), row(3, 20.), row(1, 60.)]);
        assert!(!SceneTransition::between(&duplicate, &single).running(time(0)));
        assert!(!SceneTransition::between(&single, &duplicate).running(time(0)));
    }

    #[test]
    fn unrelated_updates_keep_deadlines_and_retargeting_starts_at_the_visible_value() {
        let timing = Animation::new(200, 100, Easing::LINEAR);
        let initial = rectangle(10.0, timing);
        let target = rectangle(110.0, timing);
        let mut transition = SceneTransition::between(&initial, &target);
        assert_eq!(transition.next_frame(time(20)), Some(time(100)));
        assert_eq!(
            transition.frame(&target, time(20)).length("width"),
            Some(10.0)
        );

        let mut updated = target.clone();
        updated.write_input("height", Length(40.0));
        transition.retarget(&target, &updated, time(50));
        assert_eq!(transition.next_frame(time(50)), Some(time(100)));
        assert_eq!(
            transition.frame(&updated, time(200)).length("width"),
            Some(60.0)
        );

        let reversed = rectangle(0.0, timing);
        transition.retarget(&updated, &reversed, time(200));
        assert_eq!(transition.next_frame(time(200)), Some(time(300)));
        assert_eq!(
            transition.frame(&reversed, time(200)).length("width"),
            Some(60.0)
        );
        assert_eq!(
            transition.frame(&reversed, time(400)).length("width"),
            Some(30.0)
        );
        assert!(matches!(
            transition.frame(&reversed, time(500)),
            Cow::Borrowed(_)
        ));

        let mut immediate = reversed.clone();
        immediate.motion_mut().standalone = Bindings::Empty;
        transition.retarget(&reversed, &immediate, time(400));
        assert_eq!(transition.next_frame(time(400)), None);
        assert_eq!(
            transition.frame(&immediate, time(400)).length("width"),
            Some(0.0)
        );
    }

    #[test]
    fn a_delayed_zero_duration_track_jumps_only_at_its_deadline() {
        let timing = Animation::new(0, 90, Easing::LINEAR);
        let initial = rectangle(20.0, timing);
        let target = rectangle(100.0, timing);
        let transition = SceneTransition::between(&initial, &target);
        assert_eq!(transition.next_frame(time(0)), Some(time(90)));
        assert_eq!(
            transition.frame(&target, time(89)).length("width"),
            Some(20.0)
        );
        assert_eq!(
            transition.frame(&target, time(90)).length("width"),
            Some(100.0)
        );
        assert_eq!(transition.next_frame(time(90)), None);
    }

    #[test]
    fn easing_clamps_overshooting_channels_and_interpolates_matching_gradients() {
        let fast = Easing::cubic_bezier(0.0, 0.8, 1.0, 0.8).unwrap();
        assert!((fast.sample(0.5) - 0.725).abs() < 1e-6);
        let overshoot = Easing::cubic_bezier(0.0, 2.0, 1.0, 2.0)
            .unwrap()
            .sample(0.5);
        assert!(overshoot > 1.0);
        assert_eq!(
            mix_color(Color(0x001020ff), Color(0xeeeeeeff), overshoot),
            Color(0xffffffff)
        );

        let brush = |angle_degrees, start, end, color| {
            Value::Brush(Brush::Linear {
                angle_degrees,
                stops: [
                    GradientStop {
                        color,
                        offset: start,
                    },
                    GradientStop { color, offset: end },
                ]
                .into(),
            })
        };
        let from = brush(0.0, 0.0, 0.8, Color(0xff0000ff));
        let to = brush(90.0, 0.2, 1.0, Color(0x0000ffff));
        assert_eq!(
            interpolate(&from, &to, 0.5),
            Some(brush(45.0, 0.1, 0.9, Color(0x800080ff)))
        );
    }
}
