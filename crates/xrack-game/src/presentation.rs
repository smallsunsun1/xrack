//! Bounded projections for a host camera and audio listener. A projection
//! never removes authoritative entities, even when a proxy replaces them.
use crate::{Instance3D, SceneFrame, SceneRow};
use std::collections::{BTreeMap, BTreeSet};
use xrack_ecs::Entity;
use xrack_runtime::scene3d::{MAX_SCENE_LIGHTS, SceneLight, SceneLightSource};
pub type Position = [f64; 3];

/// The portable simulation's output for an authored placement. Horizontal
/// motion is a displacement in map pixels, independent of the host scale.
#[derive(Clone, Default)]
pub struct AuthoredPose {
    pub translation: Position,
    pub orientation: Option<[f64; 3]>,
    pub scale: Option<f64>,
    pub collision_radius: Option<f64>,
    pub model: xrack_runtime::MeshAsset3D,
    pub material: xrack_runtime::MeshMaterial3D,
    pub tint: Option<xrack_runtime::Color>,
    pub animation: Option<ClipSample>,
    pub layers: Vec<crate::animation::LayerSample>,
}
#[derive(Clone, Default)]
pub struct ClipSample {
    pub source: String,
    pub time: f64,
    pub looping: bool,
    pub target: String,
    pub target_time: f64,
    pub target_loop: bool,
    pub blend: f64,
}

/// Persistent link between an ordered ECS projection and a typed scene model.
/// Entity includes the originating world and generation, so a recycled slot
/// never inherits a despawned object's row or visual state.
/// Non-ECS streams may supply a stable key such as a terrain cell and a
/// local prop index. Reset the projection when the source identity changes.
pub struct SceneRows<T, K = Entity> {
    ids: Vec<K>,
    order: SceneOrder,
    rows: xrack_runtime::VecModel<T>,
}
/// A cheap proof of membership and row order. Held samples cannot be
/// applied after a reorder or transferred into another projection.
#[derive(Clone, Default)]
pub struct SceneOrder(std::rc::Rc<()>);
impl<T, K> Default for SceneRows<T, K> {
    fn default() -> Self {
        Self {
            ids: Vec::new(),
            order: SceneOrder::default(),
            rows: Default::default(),
        }
    }
}
impl<T: PartialEq, K: Copy + Eq + std::hash::Hash> SceneRows<T, K> {
    pub fn model(&self) -> xrack_runtime::VecModel<T>
    where
        T: Clone,
    {
        self.rows.read_only()
    }

    /// Optional renderer hint. Publish immediately after updating the model.
    pub fn set_translation_sample(&self, sample: Option<xrack_runtime::TranslationSample>) {
        self.rows.set_translation_sample(sample);
    }

    /// Publish an interpolated frame with unchanged membership. Validate all
    /// row keys and indices before invoking the sampler. A new fixed step or
    /// reordered entity list must first use `update` with a complete snapshot.
    pub fn update_changed(
        &mut self,
        ids: &[K],
        indices: &[usize],
        sample: impl FnMut(usize) -> T,
    ) -> Result<usize, String> {
        if ids != self.ids {
            return Err("stale entity order or invalid changed rows".into());
        }
        self.update_slots(&self.order, indices, sample)
    }

    pub fn order(&self) -> SceneOrder {
        self.order.clone()
    }

    /// Apply a sparse sample in O(changed rows), independent of model size.
    pub fn update_slots(
        &self,
        order: &SceneOrder,
        indices: &[usize],
        mut sample: impl FnMut(usize) -> T,
    ) -> Result<usize, String> {
        if !std::rc::Rc::ptr_eq(&order.0, &self.order.0)
            || indices.last().is_some_and(|&last| last >= self.ids.len())
            || indices.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err("stale entity order or invalid changed rows".into());
        }
        // Sample before borrowing the model: callbacks may read the old frame.
        let patch = indices.iter().map(|&i| (i, sample(i))).collect();
        Ok(self.rows.set_sorted_rows(patch))
    }

    /// Reject malformed frames before making any changes. The common case
    /// with stable membership needs no key map and touches only changed rows.
    pub fn update(&mut self, ids: Vec<K>, rows: Vec<T>) -> Result<(), String> {
        if ids.len() != rows.len() {
            return Err("different entity and scene row counts".into());
        }
        if self.ids == ids {
            self.rows
                .set_sorted_rows(rows.into_iter().enumerate().collect());
            return Ok(());
        }
        let present: std::collections::HashSet<_> = ids.iter().copied().collect();
        if present.len() != ids.len() {
            return Err("duplicate entity in scene projection".into());
        }
        self.order = SceneOrder::default();
        let mut remaining = self.ids.iter();
        self.rows
            .retain(|_| remaining.next().is_some_and(|id| present.contains(id)));
        self.ids.retain(|id| present.contains(id));
        let previous: std::collections::HashSet<_> = self.ids.iter().copied().collect();
        for (i, (id, value)) in ids.iter().zip(rows).enumerate() {
            if !previous.contains(id) {
                self.rows.insert(i, value);
                self.ids.insert(i, *id);
                continue;
            }
            if self.ids[i] != *id {
                let index = self.ids[i..]
                    .iter()
                    .position(|v| v == id)
                    .ok_or("missing retained entity")?
                    + i;
                self.ids[i..=index].rotate_right(1);
                self.rows.move_row(index, i);
            }
            self.rows.set_row(i, value);
        }
        debug_assert!(self.ids == ids);
        Ok(())
    }
}

fn distance(a: Position, b: Position) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}
pub struct Cluster<K> {
    /// A dedicated stable proxy, separate from all member entities.
    pub proxy: Entity,
    pub instance: Instance3D<K>,
    pub members: Vec<Entity>,
    pub near: f64,
    pub far: f64,
}
#[derive(Default)]
pub struct HierarchicalLod {
    distant: BTreeSet<Entity>,
}
/// Perspective projection of a cluster's world-space bounding radius.
/// Enter the proxy at a small screen size and keep it until the larger threshold.
#[derive(Clone, Copy, Debug)]
pub struct PixelLod {
    pub viewport_height: u32,
    pub vertical_fov_radians: f64,
    pub enter_pixels: f64,
    pub leave_pixels: f64,
}
impl PixelLod {
    fn threshold(self, radius: f64, active: bool) -> Option<f64> {
        if self.viewport_height == 0
            || !(0.0..std::f64::consts::PI).contains(&self.vertical_fov_radians)
            || self.vertical_fov_radians == 0.
            || !(self.enter_pixels > 0.
                && self.leave_pixels > self.enter_pixels
                && self.leave_pixels.is_finite())
            || !radius.is_finite()
            || radius <= 0.
        {
            return None;
        }
        let pixels = if active {
            self.leave_pixels
        } else {
            self.enter_pixels
        };
        let scale = f64::from(self.viewport_height) / (self.vertical_fov_radians * 0.5).tan();
        // Angular diameter of the bounding sphere for a centred perspective view.
        Some(radius * (scale / pixels).hypot(1.))
    }
}
impl HierarchicalLod {
    /// Size-based LOD for perspective hosts. Never expose hidden entities
    /// by substituting a whole proxy for a partially visible group.
    pub fn project_pixels<K: Copy + Send + Sync + 'static>(
        &mut self,
        frame: &SceneFrame<K>,
        eye: Position,
        groups: &[Cluster<K>],
        view: PixelLod,
        mut radius: impl FnMut(Entity) -> Option<f64>,
        ready: impl FnMut(K) -> bool,
    ) -> SceneFrame<K> {
        self.select(frame, eye, groups, ready, true, |group, active| {
            view.threshold(radius(group.proxy)?, active)
        })
    }

    /// Use disjoint clusters. A pending proxy falls back to the original
    /// members, including the frame in which a material is invalidated.
    pub fn project<K: Copy + Send + Sync + 'static>(
        &mut self,
        frame: &SceneFrame<K>,
        eye: Position,
        groups: &[Cluster<K>],
        ready: impl FnMut(K) -> bool,
    ) -> SceneFrame<K> {
        self.select(frame, eye, groups, ready, false, |group, active| {
            (group.near >= 0. && group.far > group.near).then_some(if active {
                group.near
            } else {
                group.far
            })
        })
    }
    fn select<K: Copy + Send + Sync + 'static>(
        &mut self,
        frame: &SceneFrame<K>,
        eye: Position,
        groups: &[Cluster<K>],
        mut ready: impl FnMut(K) -> bool,
        require_all: bool,
        mut threshold: impl FnMut(&Cluster<K>, bool) -> Option<f64>,
    ) -> SceneFrame<K> {
        let present = frame
            .rows()
            .iter()
            .map(|r| r.entity)
            .collect::<BTreeSet<_>>();
        let mut hide = BTreeSet::new();
        let mut emit = Vec::new();
        let mut next = BTreeSet::new();
        for group in groups {
            if (require_all && group.members.iter().any(|m| !present.contains(m)))
                || present.contains(&group.proxy)
                || next.contains(&group.proxy)
                || !group.members.iter().any(|e| present.contains(e))
                || group.members.iter().any(|e| hide.contains(e))
            {
                continue;
            }
            let p = group.instance.transform.origin();
            let d = distance([p.x, p.y, p.z], eye);
            if d.is_finite()
                && threshold(group, self.distant.contains(&group.proxy))
                    .is_some_and(|limit| d >= limit)
                && ready(group.instance.prefab)
            {
                hide.extend(group.members.iter().copied());
                next.insert(group.proxy);
                emit.push(SceneRow {
                    entity: group.proxy,
                    instance: group.instance,
                    animation: None,
                });
            }
        }
        self.distant = next;
        let mut rows = Vec::with_capacity(frame.rows().len());
        rows.extend(
            frame
                .rows()
                .iter()
                .filter(|r| !hide.contains(&r.entity))
                .copied(),
        );
        rows.extend(emit);
        SceneFrame { rows }
    }
}
/// Prioritize world lights before the fixed Forward+ mask is built.
#[derive(Default)]
pub struct LightBudget {
    previous: BTreeSet<u64>,
}
impl LightBudget {
    pub fn select(
        &mut self,
        eye: Position,
        lights: impl IntoIterator<Item = (u64, SceneLight)>,
        limit: usize,
        mut shadows: usize,
    ) -> Vec<(u64, SceneLight)> {
        let mut scored = lights
            .into_iter()
            .filter_map(|(id, light)| {
                let energy = light
                    .radiance
                    .into_iter()
                    .chain(light.ambient)
                    .map(f64::from)
                    .sum::<f64>();
                let score = match light.source {
                    SceneLightSource::Directional { .. } => 1e12 + energy,
                    SceneLightSource::Spot { position, .. }
                    | SceneLightSource::Point { position, .. } => {
                        let d = distance(eye, position.map(f64::from));
                        energy / (1. + d * d)
                    }
                } * if self.previous.contains(&id) { 1.1 } else { 1. };
                (score.is_finite() && score > 0.).then_some((score, id, light))
            })
            .collect::<Vec<_>>();
        scored.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        self.previous.clear();
        scored
            .into_iter()
            .filter_map(|(_, id, mut light)| {
                if !self.previous.insert(id) {
                    return None;
                }
                light.casts_shadow &= shadows > 0;
                shadows -= usize::from(light.casts_shadow);
                Some((id, light))
            })
            .take(limit.min(MAX_SCENE_LIGHTS))
            .collect()
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Weather {
    pub rain: f64,
    pub clouds: f64,
    pub wind: [f64; 2],
}
#[derive(Default, Clone, Copy, Debug)]
pub struct Atmosphere {
    pub sun: Position,
    pub illuminance: f64,
    pub wetness: f64,
    pub outdoor: f64,
    pub weather: Weather,
}
impl Atmosphere {
    /// Day fraction wraps at midnight. Indoors attenuates the listener,
    /// not the weather or the outdoor surface simulation.
    pub fn advance(&mut self, day: f64, target: Weather, indoors: bool, seconds: f64) -> bool {
        if seconds < 0.
            || ![
                day,
                seconds,
                target.rain,
                target.clouds,
                target.wind[0],
                target.wind[1],
            ]
            .iter()
            .all(|v| v.is_finite())
        {
            return false;
        }
        let phi = (day.rem_euclid(1.) - 0.25) * std::f64::consts::TAU;
        self.sun = [phi.cos(), phi.sin(), 0.];
        let blend = |a: f64, b: f64, rate: f64| b + (a - b) * (-seconds * rate).exp();
        self.weather.rain = blend(self.weather.rain, target.rain.clamp(0., 1.), 0.45);
        self.weather.clouds = blend(self.weather.clouds, target.clouds.clamp(0., 1.), 0.25);
        for (old, v) in self.weather.wind.iter_mut().zip(target.wind) {
            *old = blend(*old, v, 0.5);
        }
        self.wetness = blend(
            self.wetness,
            self.weather.rain,
            if self.weather.rain > self.wetness {
                0.4
            } else {
                0.04
            },
        );
        self.illuminance = phi.sin().max(0.) * (1. - 0.8 * self.weather.clouds);
        self.outdoor = blend(self.outdoor, if indoors { 0. } else { 1. }, 4.);
        true
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Voice {
    pub key: u64,
    pub room: u32,
    pub at: Position,
    pub gain: f64,
    pub priority: u8,
}
#[derive(Clone, Copy, Debug)]
pub struct Portal {
    pub rooms: [u32; 2],
    pub transmission: f64,
}
#[derive(Debug, Clone, Copy)]
pub struct Mix {
    pub key: u64,
    pub gain: f64,
    pub reverb_send: f64,
}
/// Calculate the strongest acoustic path through the currently open portals.
/// Unselected sources remain virtual; playback time belongs to the game clock.
pub fn audible(
    listener: Position,
    room: u32,
    portals: &[Portal],
    voices: &[Voice],
    limit: usize,
) -> Vec<Mix> {
    let mut graph: BTreeMap<u32, Vec<(u32, f64)>> = BTreeMap::new();
    for &Portal {
        rooms: [a, b],
        transmission: t,
    } in portals
    {
        if !(0.0..=1.).contains(&t) || t == 0. {
            continue;
        }
        graph.entry(a).or_default().push((b, t));
        graph.entry(b).or_default().push((a, t));
    }
    let mut gain = BTreeMap::from([(room, 1f64)]);
    // Positive finite f64 bit patterns have the same ordering as their values.
    let mut q = std::collections::BinaryHeap::from([(1f64.to_bits(), room)]);
    while let Some((bits, a)) = q.pop() {
        let g = f64::from_bits(bits);
        if g < gain[&a] {
            continue;
        }
        for &(b, t) in graph.get(&a).into_iter().flatten() {
            let next = g * t;
            if gain.get(&b).copied().unwrap_or(0.) < next {
                gain.insert(b, next);
                q.push((next.to_bits(), b));
            }
        }
    }
    let mut scored = voices
        .iter()
        .filter_map(|v| {
            let factor = *gain.get(&v.room)?;
            let g = v.gain * factor / (1. + distance(v.at, listener).powi(2));
            (g.is_finite() && g > 0.).then_some((
                v.priority,
                Mix {
                    key: v.key,
                    gain: g,
                    reverb_send: g * (1. - factor),
                },
            ))
        })
        .collect::<Vec<_>>();
    scored.sort_unstable_by(|(p, x), (q, y)| {
        q.cmp(p)
            .then_with(|| y.gain.total_cmp(&x.gain))
            .then(x.key.cmp(&y.key))
    });
    scored.into_iter().take(limit).map(|(_, mix)| mix).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn sparse_frames_validate_membership_before_sampling() {
        let mut rows = super::SceneRows::default();
        rows.update(vec![8, 11, 21], vec![0, 0, 0]).unwrap();
        let view = rows.model();
        let key = view.row_key(1);
        let initial = view.edit_stamp();
        for (ids, indices) in [
            ([8, 11, 21], [0, 3]),
            ([8, 11, 21], [1, 1]),
            ([8, 11, 21], [2, 1]),
            ([8, 21, 11], [0, 2]),
        ] {
            assert!(
                rows.update_changed(&ids, &indices, |_| panic!("invalid sparse frame"))
                    .is_err()
            );
        }
        assert_eq!(rows.update_changed(&[8, 11, 21], &[1], |_| 0).unwrap(), 0);
        assert_eq!(initial, view.edit_stamp());
        assert_eq!(
            rows.update_changed(&[8, 11, 21], &[0, 2], |i| i + 1)
                .unwrap(),
            2
        );
        assert_eq!(view.snapshot(), [1, 0, 3]);
        assert_eq!(view.row_key(1), key);
    }
    #[test]
    fn a_scene_batch_notifies_one_revision_and_preserves_stable_rows() {
        let mut state = super::SceneRows::<i32, u32>::default();
        let ids = vec![1, 2, 3];
        state.update(ids.clone(), vec![3, 4, 5]).unwrap();
        let model = state.model();
        let before = state.rows.edit_stamp();
        let keys = [model.row_key(0), model.row_key(2)];
        assert_eq!(
            state
                .update_changed(&ids, &[0, 2], |i| {
                    assert_eq!(model.snapshot(), [3, 4, 5]);
                    i as i32 + 7
                })
                .unwrap(),
            2
        );
        assert_eq!(state.rows.edit_stamp().1, before.1 + 1);
        assert_eq!(model.snapshot(), [7, 4, 9]);
        assert_eq!(keys, [model.row_key(0), model.row_key(2)]);
        let after = state.rows.edit_stamp();
        state.update(ids, vec![7, 4, 9]).unwrap();
        assert_eq!(state.rows.edit_stamp(), after);
        for invalid in [
            vec![(0, 1), (3, 3)],
            vec![(0, 1), (0, 2)],
            vec![(2, 3), (1, 4)],
        ] {
            assert_eq!(state.rows.set_sorted_rows(invalid), 0);
            assert_eq!(model.snapshot(), [7, 4, 9]);
        }
    }

    #[test]
    fn cell_rows_keep_only_the_overlapping_scenery() {
        let mut state = super::SceneRows::default();
        state
            .update(vec![(1, 0), (2, 0), (2, 1)], vec![4, 5, 6])
            .unwrap();
        let model = state.model();
        let keys = [model.row_key(1), model.row_key(2)];
        state
            .update(vec![(2, 0), (2, 1), (3, 0)], vec![5, 7, 1])
            .unwrap();
        assert_eq!([model.row_key(0), model.row_key(1)], keys);
        assert_eq!(model.snapshot(), [5, 7, 1]);
        assert!(state.update(vec![(1, 0), (1, 0)], vec![1, 2]).is_err());
        assert_eq!(model.snapshot(), [5, 7, 1]);
    }
    #[test]
    fn scene_rows_preserve_live_ids_across_births_moves_and_deaths() {
        let mut w = xrack_ecs::World::new();
        let a = w.spawn((crate::transform::LocalTransform::default(),));
        let b = w.spawn((crate::transform::LocalTransform::default(),));
        let c = w.spawn((crate::transform::LocalTransform::default(),));
        let mut state = super::SceneRows::default();
        state.update(vec![a, b], vec![10, 20]).unwrap();
        let m = state.model();
        let (ka, kb) = (m.row_key(0), m.row_key(1));
        let initial = m.edit_stamp();
        state.update(vec![a, b], vec![10, 20]).unwrap();
        assert_eq!(m.edit_stamp(), initial);
        state.update(vec![c, b, a], vec![30, 21, 10]).unwrap();
        assert_eq!(m.snapshot(), [30, 21, 10]);
        assert_eq!((m.row_key(1), m.row_key(2)), (kb, ka));
        assert!(state.update(vec![b, b], vec![1, 2]).is_err());
        assert_eq!(m.snapshot(), [30, 21, 10]);
        w.despawn(a);
        let new = w.spawn((crate::transform::LocalTransform::default(),));
        state.update(vec![new, b], vec![10, 21]).unwrap();
        assert_ne!(m.row_key(0), ka);
        assert_eq!(m.row_key(1), kb);
        assert!(m.is_read_only());
    }
    use super::*;
    #[test]
    fn lod_retains_originals_until_proxy_ready() {
        use crate::transform::LocalTransform;
        let mut w = xrack_ecs::World::new();
        let object = Instance3D {
            prefab: 1u32,
            transform: LocalTransform::default().0,
        };
        let ids = [w.spawn((object,)), w.spawn((object,))];
        let proxy = w.spawn((LocalTransform::default(),));
        let frame = SceneFrame::extract(&w);
        let group = [Cluster {
            proxy,
            instance: Instance3D {
                prefab: 2,
                ..object
            },
            members: ids.to_vec(),
            near: 8.,
            far: 10.,
        }];
        let mut lod = HierarchicalLod::default();
        let view = PixelLod {
            viewport_height: 1000,
            vertical_fov_radians: std::f64::consts::FRAC_PI_2,
            enter_pixels: 100.,
            leave_pixels: 130.,
        };
        let mut sample = |distance: f64, camera: PixelLod, ready: bool| {
            lod.project_pixels(
                &frame,
                [distance, 0., 0.],
                &group,
                camera,
                |_| Some(1.),
                |_| ready,
            )
            .rows()
            .len()
        };
        assert_eq!(sample(11., view, true), 1);
        assert_eq!(sample(9., view, true), 1);
        assert_eq!(
            sample(
                9.,
                PixelLod {
                    viewport_height: 2000,
                    ..view
                },
                true
            ),
            2
        );
        assert_eq!(sample(9., view, true), 2);
        assert_eq!(sample(15., view, false), 2);
        assert_eq!(
            sample(
                15.,
                PixelLod {
                    enter_pixels: f64::NAN,
                    ..view
                },
                true
            ),
            2
        );
        assert_eq!(
            lod.project(&frame, [20.; 3], &group, |_| false)
                .rows()
                .len(),
            2
        );
        assert_eq!(
            lod.project(&frame, [20.; 3], &group, |_| true).rows()[0].entity,
            proxy
        );
        assert_eq!(
            lod.project(&frame, [9., 0., 0.], &group, |_| true)
                .rows()
                .len(),
            1
        );
        assert_eq!(
            lod.project(&frame, [0.; 3], &group, |_| true).rows().len(),
            2
        );
    }
    #[test]
    fn weather_and_portals() {
        let mut sky = Atmosphere::default();
        assert!(sky.advance(
            0.5,
            Weather {
                rain: 1.,
                ..Default::default()
            },
            false,
            30.
        ));
        assert!(sky.illuminance > 0.99 && sky.wetness > 0.95);
        sky.advance(0., Weather::default(), true, 2.);
        assert!(sky.wetness > 0.5 && sky.outdoor < 0.01 && sky.illuminance == 0.);
        let voice = Voice {
            key: 1,
            room: 2,
            at: [0.; 3],
            gain: 1.,
            priority: 1,
        };
        let door = |a, b, t| Portal {
            rooms: [a, b],
            transmission: t,
        };
        let mix = audible(
            [0.; 3],
            0,
            &[door(0, 1, 0.5), door(1, 2, 0.5), door(0, 2, 0.1)],
            &[
                voice,
                Voice {
                    key: 2,
                    room: 0,
                    priority: 0,
                    ..voice
                },
            ],
            1,
        );
        assert_eq!(mix[0].gain, 0.25);
        assert!(audible([0.; 3], 0, &[], &[voice], 1).is_empty());
    }
}

#[test]
fn sparse_snapshot_cannot_cross_an_order_change_or_another_world() {
    let mut scene = SceneRows::<u32, u32>::default();
    let ids: Vec<_> = (0..10000).collect();
    scene.update(ids.clone(), ids.clone()).unwrap();
    let order = scene.order();
    let mut sampled = 0;
    assert_eq!(
        scene
            .update_slots(&order, &[8012], |_| {
                sampled += 1;
                77
            })
            .unwrap(),
        1
    );
    assert_eq!(sampled, 1);
    assert_eq!(scene.model().row(8012), Some(77));
    let mut other = SceneRows::<u32, u32>::default();
    other.update(ids.clone(), ids.clone()).unwrap();
    assert!(other.update_slots(&order, &[0], |_| panic!()).is_err());
    let mut reordered = ids.clone();
    reordered.swap(4, 5);
    scene.update(reordered, ids).unwrap();
    assert!(scene.update_slots(&order, &[4], |_| panic!()).is_err());
}
