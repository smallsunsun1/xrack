//! A complete manifest is kept for export. Only the active window and
//! explicitly scheduled interactions are materialized in a playing map.
use super::*;
use crate::art2d::{self as art, Region, WorldMap};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StageView {
    pub name: String,
    pub center: Point,
    pub size: Point,
    pub path: Vec<Waypoint>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Streaming {
    pub padding: f32,
    pub lookahead: u32,
    pub follow_actors: bool,
    pub views: Vec<StageView>,
}
impl Default for Streaming {
    fn default() -> Self {
        Self {
            padding: 0.,
            lookahead: 8,
            follow_actors: true,
            views: vec![],
        }
    }
}
pub(super) fn position(path: &[Waypoint], origin: Point, tick: u32) -> Point {
    let i = path.partition_point(|p| p.tick <= tick);
    let (time, at) = i
        .checked_sub(1)
        .map_or((0, origin), |j| (path[j].tick, path[j].at));
    if let Some(end) = path.get(i) {
        let t = (tick - time) as f32 / (end.tick - time) as f32;
        std::array::from_fn(|j| at[j] + (end.at[j] - at[j]) * t)
    } else {
        at
    }
}
fn bounds(at: Point, size: Point, margin: f32) -> [Point; 2] {
    [-1., 1.].map(|sign| std::array::from_fn(|i| at[i] + sign * (size[i] * 0.5 + margin)))
}
impl Scene {
    pub fn camera_at(&self, tick: u32) -> Point {
        position(&self.camera_path, self.camera, tick)
    }
    pub(super) fn check_views(&self) -> Result<()> {
        let options = &self.streaming;
        let ordered = |track: &[Waypoint]| {
            track.len() <= 4096
                && track.iter().all(|v| point(v.at) && v.tick <= self.duration)
                && track.windows(2).all(|v| v[0].tick < v[1].tick)
        };
        let mut names = BTreeSet::new();
        yes(
            ordered(&self.camera_path)
                && options.lookahead <= 3600
                && (0.0..=16384.).contains(&options.padding)
                && options.views.len() <= 32
                && options.views.iter().all(|v| {
                    name(&v.name)
                        && names.insert(&v.name)
                        && point(v.center)
                        && v.size.iter().all(|x| (1.0..=16384.).contains(x))
                        && ordered(&v.path)
                }),
            "Invalid streaming settings or view track",
        )
    }
}

pub(super) const DEBRIS_SECONDS: u32 = 5;
/// A camera is a rendering input. A shard still needs support while the
/// camera observes a different area. Forecast these regions from authored
/// cues so an asynchronous host can fetch them before the first step.
pub(super) struct DebrisArea {
    pub start: u32,
    pub last: u32,
    pub bounds: [Point; 2],
}
impl DebrisArea {
    pub fn schedule(plan: &Plan) -> Result<Vec<Self>> {
        let Some(index) = &plan.index else {
            return Ok(Vec::new());
        };
        let mut first = BTreeMap::new();
        for (cast, skill) in plan.scene.casts.iter().zip(&plan.skills) {
            for cue in &skill.script.cues {
                let Action::Fracture { actor, speed, .. } = &cue.action else {
                    continue;
                };
                let tick = cast.start + cue.tick;
                // The first fracture hides the original, including for later casts.
                let row = first.entry(actor).or_insert((tick, *speed));
                if tick < row.0 {
                    *row = (tick, *speed);
                }
            }
        }
        let mut areas = Vec::new();
        for actor in &plan.scene.actors {
            let Some(&(start, speed)) = first.get(&actor.id) else {
                continue;
            };
            let sprite = actor.sprite.as_ref().ok_or("Missing fracture target")?;
            let book = &plan.books[&actor.atlas];
            let frame = &book.sprites[sprite];
            let world = actor.world(start);
            let mesh = frame.mesh(book.pages[frame.page as usize].size);
            let radius = mesh
                .points
                .iter()
                .map(|p| crate::math2d::length(world.vector(*p)))
                .fold(0.0, f32::max);
            let last = (start + HZ * DEBRIS_SECONDS).min(plan.scene.duration);
            let dt = (last - start) as f32 / HZ as f32;
            // Include the full sprite, initial burst, gravity and a tile
            // of clearance. Reserve no additional space between far areas.
            let velocity = debris_speed(speed);
            let reach: Point = std::array::from_fn(|i| {
                radius
                    + index.layout.size[i]
                    + (velocity[i].abs() + art::Burst::radial_speed(speed, 1.)) * dt
            });
            let [x, y] = world.offset;
            let fall = 0.5 * plan.scene.gravity * dt * (dt + 1.0 / HZ as f32);
            areas.push(Self {
                start,
                last,
                bounds: [
                    [x - reach[0], y - reach[1]],
                    [x + reach[0], y + reach[1] + fall],
                ],
            });
        }
        Ok(areas)
    }
}

pub(super) fn debris_speed(speed: f32) -> Point {
    [12., -0.4 * speed]
}

impl Plan<'_> {
    pub fn read(&self, key: &str) -> Result<Vec<u8>> {
        asset("", key)?;
        (self
            .reader
            .try_borrow_mut()
            .map_err(|_| "Reentrant stage reader")?)(key)
    }

    pub fn active_regions(&self, sample: &Sample) -> Result<BTreeSet<Region>> {
        let mut keep = BTreeSet::new();
        let Some(index) = &self.index else {
            return Ok(keep);
        };
        let scene = &self.scene;
        let opts = &scene.streaming;
        let now = sample.tick;
        let ahead = now.saturating_add(opts.lookahead).min(scene.duration);
        let mut requested = vec![(sample.camera, scene.view)];
        let mut interaction = vec![];
        let tile = index.layout.size;
        for t in [now, ahead] {
            if t > now && !scene.camera_path.is_empty() {
                requested.push((scene.camera_at(t), scene.view));
            }
            for view in &opts.views {
                requested.push((position(&view.path, view.center, t), view.size));
            }
            if opts.follow_actors {
                for actor in &scene.actors {
                    if !sample.hidden.contains(&actor.id)
                        && (actor.controller.is_some() || !actor.path.is_empty())
                    {
                        interaction.push(actor.world(t).offset);
                    }
                }
            }
            if ahead == now {
                break;
            }
        }
        for (cast, skill) in scene.casts.iter().zip(&self.skills) {
            if cast.start > ahead {
                continue;
            }
            let lo = skill
                .script
                .cues
                .partition_point(|cue| cue.tick + cast.start < now);
            let hi = skill
                .script
                .cues
                .partition_point(|cue| cue.tick + cast.start <= ahead);
            for m in &skill.script.cues[lo..hi] {
                match &m.action {
                    Action::BreakTile { layer, cell } => {
                        keep.insert(Region::locate(*layer, *cell).0);
                    }
                    Action::Camera { offset, .. } => {
                        let c = scene.camera_at(m.tick + cast.start);
                        requested.push(([c[0] + offset[0], c[1] + offset[1]], scene.view));
                    }
                    _ => {}
                }
            }
            if lo != hi || !skill.script.bindings.is_empty() {
                if let Some(target) = cast.target {
                    interaction.push(target);
                }
                if let Some(id) = &cast.actor {
                    if let Some(a) = scene.actors.iter().find(|a| a.id == *id) {
                        interaction.push(a.world(now).map(cast.offset));
                    }
                } else {
                    interaction.push(cast.offset);
                }
            }
        }
        for area in &self.debris {
            if area.start <= ahead && now <= area.last {
                keep.extend(index.window(sample.camera, area.bounds)?);
            }
        }
        for (camera, size) in requested {
            keep.extend(index.window(camera, bounds(camera, size, opts.padding))?);
        }
        for at in interaction {
            keep.extend(index.window(sample.camera, bounds(at, [tile[0] * 2., tile[1] * 4.], 0.))?);
        }
        keep.retain(|k| self.regions.contains(k));
        yes(keep.len() <= 8192, "Too many resident stage regions")?;
        Ok(keep)
    }

    pub fn page(&self, map: &mut WorldMap, sample: &Sample) -> Result<bool> {
        let (Some(index), Some(path)) = (&self.index, &self.scene.map) else {
            return Ok(false);
        };
        let keep = self.active_regions(sample)?;
        if map.regions().eq(keep.iter().copied()) {
            return Ok(false);
        }
        let mut store = index.mount(|key| self.read(&asset(path, key)?))?;
        // The source pages stay immutable. Reapply only committed removals
        // in arriving chunks, including when replaying an old recording.
        map.stream(keep, &mut store)?;
        self.apply_removals(map, sample.destroyed.iter())?;
        Ok(true)
    }
    pub fn apply_removals<'r>(
        &self,
        map: &mut WorldMap,
        removed: impl Iterator<Item = &'r (i32, art::Cell)>,
    ) -> Result<()> {
        let edits = removed
            .filter_map(|&(layer, at)| {
                map.get(layer, at).map(|_| art::Edit {
                    layer,
                    at,
                    value: None,
                })
            })
            .collect::<Vec<_>>();
        if !edits.is_empty() {
            map.transaction(edits)?;
        }
        Ok(())
    }
    pub(super) fn tile_at_source(&self, layer: i32, cell: art::Cell) -> Result<Option<art::Tile>> {
        let Some(map) = self.map.as_ref() else {
            return Ok(None);
        };
        let region = Region::locate(layer, cell).0;
        if map.resident(region) {
            return Ok(map.get(layer, cell));
        }
        if !self.regions.contains(&region) {
            return Ok(None);
        }
        let (Some(index), Some(path)) = (&self.index, &self.scene.map) else {
            return Ok(None);
        };
        let mut world = index.world()?;
        let mut store = index.mount(|key| self.read(&asset(path, key)?))?;
        world.stream([region], &mut store)?;
        Ok(world.get(layer, cell))
    }
}

/// Resolve the spatial files used by a finite, deterministic shot. Hosts
/// with asynchronous asset stores can fetch this subset before starting a
/// synchronous playback clock without downloading unrelated map regions.
impl Plan<'_> {
    pub fn playback_pages(&self) -> Result<BTreeSet<String>> {
        let mut wanted = BTreeSet::new();
        let (Some(idx), Some(path)) = (&self.index, &self.scene.map) else {
            return Ok(wanted);
        };
        let mut keys = BTreeSet::new();
        if let Some(light) = &idx.light_map {
            wanted.insert(asset(path, light)?);
        }
        let mut frame = Sample {
            camera: self.scene.camera_at(0),
            ..Default::default()
        };
        let mut offsets = BTreeMap::new();
        for (cast, skill) in self.scene.casts.iter().zip(&self.skills) {
            for m in &skill.script.cues {
                if let Action::Camera { offset, duration } = m.action {
                    offsets.insert(cast.start + m.tick, (offset, duration));
                }
            }
        }
        let moving = !self.scene.camera_path.is_empty()
            || !offsets.is_empty()
            || self
                .scene
                .streaming
                .views
                .iter()
                .any(|v| !v.path.is_empty())
            || self.scene.actors.iter().any(|a| !a.path.is_empty());
        let mut stamps = BTreeSet::from([0]);
        if moving {
            stamps.extend(1..=self.scene.duration);
        } else {
            for (cast, skill) in self.scene.casts.iter().zip(&self.skills) {
                stamps.insert(cast.start);
                stamps.extend(skill.script.cues.iter().map(|q| q.tick + cast.start));
            }
        }
        for t in stamps {
            frame.tick = t;
            frame.camera = self.scene.camera_at(t);
            if let Some((&begin, &(d, span))) = offsets.range(..t).next_back() {
                let u = ((t - 1 - begin) as f32 / span as f32).min(1.);
                for (v, s) in frame.camera.iter_mut().zip(d) {
                    *v += s * (1. - u) * (1. - u);
                }
            }
            keys.extend(self.active_regions(&frame)?);
            let view = self.bounds(frame.camera);
            for section in &idx.irradiance {
                if (0..2)
                    .all(|i| view[0][i] < section.bounds[1][i] && section.bounds[0][i] < view[1][i])
                {
                    wanted.insert(asset(path, &section.file)?);
                }
            }
        }
        for (region, file) in &idx.chunks {
            if keys.contains(region) {
                wanted.insert(asset(path, file)?);
            }
        }
        Ok(wanted)
    }
}
