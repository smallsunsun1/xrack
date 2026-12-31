//! One authoritative fixed step. Artist previews and exported players feed
//! the same timeline. Inspecting a take never starts audio or repeats hits.
use super::*;
use crate::{art2d as art, liquid};
use xrack_runtime::{PhysicsWorld3D, Point3D, Vector3D};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Fragment {
    pub cast: usize,
    pub atlas: String,
    pub sprite: String,
    pub draw: art::Draw,
}
/// Only the first wetting of each shard creates a water event. Buoyancy
/// continues every step without replaying the entry effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SurfaceContact {
    Solid,
    WaterEntry,
}

/// Contact order within a fixed step. The piece ID belongs to the drawing,
/// so playback never needs to resolve a transient physics handle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contact {
    pub kind: SurfaceContact,
    pub cast: usize,
    pub piece: u64,
    pub at: Point,
    pub impulse: f32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Trigger {
    pub cast: usize,
    pub channel: String,
    pub event: vfx::Event,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControlSample {
    pub regions: BTreeMap<String, art::RegionSample>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transitions: Vec<art::TransitionHit>,
    pub state: String,
    pub elapsed_ms: u64,
    pub play: art::RigPlayback,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Sample {
    pub tick: u32,
    pub camera: Point,
    pub anchors: Vec<Point>,
    pub clips: BTreeMap<String, ActiveClip>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub montages: BTreeMap<String, BTreeMap<String, Slot>>,
    pub controllers: BTreeMap<String, BTreeMap<String, ControlSample>>,
    pub motion_events: Vec<AnimationEvent>,
    pub motion_cues: Vec<MotionCue>,
    /// Posed joints shared by sprite drawing, secondary motion and sockets.
    pub poses: BTreeMap<String, BTreeMap<String, Vec<Transform>>>,
    pub hidden: BTreeSet<String>,
    pub destroyed: BTreeSet<(i32, art::Cell)>,
    pub lighting_damage: Vec<art::LightDamage>,
    pub fragments: Vec<Fragment>,
    pub triggers: Vec<Trigger>,
    pub values: Vec<(usize, String, vfx::V4)>,
    pub bindings: Vec<Reading>,
    pub sounds: Vec<String>,
    pub surface: Vec<f32>,
    pub water_volume: f64,
    pub contacts: u32,
    pub water_entries: u32,
    pub contact_events: Vec<Contact>,
    pub splashes: u32,
}

struct Debris {
    source: usize,
    atlas: String,
    sprite: String,
    plane: i32,
    bodies: art::Debris,
}
struct Flight {
    cast: usize,
    from: Point,
    to: Point,
    start: u32,
    duration: u32,
    interval: u32,
    channel: String,
}
pub struct Playback {
    pub frame: Sample,
    pub map: Option<art::WorldMap>,
    pub water: Option<liquid::Playback>,
    world: PhysicsWorld3D,
    wall: Option<i64>,
    wall_edges: Vec<art::Occluder>,
    pieces: Vec<Debris>,
    flights: Vec<Flight>,
    camera: Option<(Point, u32, u32)>,
    submerged: BTreeSet<u64>,
    next_id: u64,
    springs: BTreeMap<(String, String), art::ChainSpring>,
    controllers: BTreeMap<(String, String), art::MotionReplay>,
    previous_anchors: Vec<Point>,
    positions: Option<neighborhood::Positions>,
}
impl Plan<'_> {
    pub fn start(&self) -> Result<Playback> {
        let gravity = self.scene.gravity / self.scene.pixels_per_meter;
        let mut playback = Playback {
            frame: Sample {
                camera: self.scene.camera_at(0),
                ..Default::default()
            },
            map: self.map.clone(),
            water: self.water.as_ref().map(liquid::Recipe::start).transpose()?,
            world: PhysicsWorld3D::new(Vector3D::new(0., gravity.into(), 0.), 1. / HZ as f64),
            wall: None,
            wall_edges: Vec::new(),
            pieces: vec![],
            flights: vec![],
            camera: None,
            submerged: BTreeSet::new(),
            next_id: 1 << 45,
            springs: BTreeMap::new(),
            controllers: BTreeMap::new(),
            previous_anchors: Vec::new(),
            positions: self
                .skills
                .iter()
                .any(|skill| skill.script.probes())
                .then(neighborhood::Positions::default),
        };
        playback.sample_surface(self);
        playback.pose(self)?;
        Ok(playback)
    }
    pub fn bounds(&self, at: Point) -> [Point; 2] {
        [-0.5, 0.5].map(|sign| std::array::from_fn(|i| at[i] + sign * self.scene.view[i]))
    }
}
impl Playback {
    fn pose(&mut self, plan: &Plan) -> Result<()> {
        let tick = self.frame.tick;
        self.frame.controllers.clear();
        let intervals = self.frame.advance_montages(plan)?;
        let mut poses: BTreeMap<String, BTreeMap<String, Vec<Transform>>> = BTreeMap::new();
        let mut active = BTreeSet::new();
        let mut sampled = BTreeSet::new();
        for actor in &plan.scene.actors {
            if actor.sprite.is_some() || self.frame.hidden.contains(&actor.id) {
                continue;
            }
            let book = &plan.books[&actor.atlas];
            let (_, exposure) = book
                .sample(&actor.sequence, millis(tick))
                .ok_or("Missing actor exposure")?;
            for part in &exposure.parts {
                let Some(skin) = plan.rigs.get(&(actor.atlas.clone(), part.sprite.clone())) else {
                    continue;
                };
                if !sampled.insert((&actor.id, &part.sprite)) {
                    continue;
                }
                let mut events = Vec::new();
                if let Some(inputs) = &actor.controller
                    && !skin.motion.graph.states.is_empty()
                {
                    let identity = (actor.id.clone(), part.sprite.clone());
                    let replay = match self.controllers.entry(identity) {
                        std::collections::btree_map::Entry::Vacant(entry) => {
                            let mut next = art::MotionReplay::default();
                            next.replace(inputs.clone())?;
                            entry.insert(next)
                        }
                        std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                    };
                    let pass = replay.step_sample(skin, u64::from(tick), HZ)?;
                    events = pass.events;
                    self.frame
                        .controllers
                        .entry(actor.id.clone())
                        .or_default()
                        .insert(
                            part.sprite.clone(),
                            ControlSample {
                                transitions: pass.transitions,
                                regions: pass.regions,
                                state: pass.state,
                                elapsed_ms: pass.elapsed,
                                play: pass.play,
                            },
                        );
                } else if tick > 0
                    && let Some(key) = &actor.clip
                    && let Some(clip) = skin.motion.clips.get(key)
                {
                    let after = (tick > 1).then(|| millis(tick - 1));
                    for (at_ms, cue) in clip.events(after, millis(tick))? {
                        events.push(art::FiredCue {
                            track: art::CueTrack::Clip,
                            at_ms,
                            clip: key.clone(),
                            cue: cue.clone(),
                        });
                    }
                }
                let base = self.frame.motion_cues.len();
                self.frame.collect_cues(actor, &part.sprite, skin, events)?;
                if let Some(spans) = intervals.get(&actor.id) {
                    self.frame
                        .slot_cues(actor, &part.sprite, skin, spans, base)?;
                }
                if skin.motion.springs.is_empty() {
                    continue;
                }
                let play = actor.motion(skin, &part.sprite, &self.frame)?;
                let sample = skin.animate(&play, millis(tick))?;
                let mut joints = skin.rest();
                for (joint, delta) in joints.iter_mut().zip(sample.deltas) {
                    *joint = delta.transform().then(*joint);
                }
                let k = (actor.id.clone(), part.sprite.clone());
                active.insert(k.clone());
                let matrix = self.springs.entry(k).or_default().constrained_pose(
                    skin,
                    &joints,
                    &BTreeMap::new(),
                    &[],
                    1. / HZ as f32,
                )?;
                poses
                    .entry(actor.id.clone())
                    .or_default()
                    .insert(part.sprite.clone(), matrix.world);
            }
        }
        self.frame.motion_cues.sort_by_key(|cue| cue.marker.at_ms);
        self.frame.finish_motions();
        self.springs.retain(|key, _| active.contains(key));
        self.frame.poses = poses;
        let anchors = plan
            .scene
            .casts
            .iter()
            .map(|cast| plan.anchor(cast, &self.frame))
            .collect::<Result<Vec<_>>>()?;
        self.previous_anchors = std::mem::replace(&mut self.frame.anchors, anchors);
        Ok(())
    }
    fn rebuild(&mut self, plan: &Plan) -> Result<()> {
        let (Some(index), Some(world)) = (&plan.index, &self.map) else {
            return Ok(());
        };
        let tick = self.frame.tick;
        let areas = plan
            .debris
            .iter()
            .filter(|a| a.start < tick && tick <= a.last)
            .map(|a| a.bounds)
            .collect::<Vec<_>>();
        let boundary = index.collision_areas(world, self.frame.camera, &areas, millis(tick))?;
        if boundary.edges() == self.wall_edges {
            return Ok(());
        }
        let next = if boundary.edges().is_empty() {
            None
        } else {
            let shape = boundary.walls(1. / plan.scene.pixels_per_meter, 1., 12.)?;
            let id = self.world.add_body(
                Point3D::default(),
                Vector3D::default(),
                shape,
                0.,
                0.6,
                0.18,
            );
            yes(id != 0, "Cannot create stage colliders")?;
            // A receiver only sees solved contacts from bodies that opted
            // into sending reports. Swap the wall after both steps succeed.
            if !self.world.set_contact_reports(id, true, false) {
                self.world.remove(id);
                return Err("Cannot report stage contacts".into());
            }
            Some(id)
        };
        if let Some(id) = self.wall.take() {
            self.world.remove(id);
        }
        self.wall = next;
        self.wall_edges = boundary.edges().to_vec();
        Ok(())
    }
    fn inputs<'a>(
        &'a self,
        plan: &'a Plan,
        source: usize,
        socket: Point,
        layer: Option<i32>,
    ) -> Result<Inputs<'a>> {
        let cast = &plan.scene.casts[source];
        let v = self.previous_anchors.get(source).copied().unwrap_or(socket);
        let velocity = [
            (socket[0] - v[0]) * HZ as f32,
            (socket[1] - v[1]) * HZ as f32,
            0.,
        ];
        let target = cast.target.unwrap_or(socket);
        let surface = if let (Some(map), Some(index)) = (&self.map, &plan.index) {
            Surface::find(
                map,
                index,
                self.frame.camera,
                target,
                cast.collision_layer.or(layer),
                self.frame.tick,
                velocity,
            )?
        } else {
            None
        };
        let water = match (&plan.scene.water, &self.water) {
            (
                Some(w),
                Some(liquid::Playback {
                    water: liquid::Reservoir::Sea(b),
                    ..
                }),
            ) => Some((w, b)),
            _ => None,
        };
        Ok(Inputs {
            positions: self.positions.as_ref(),
            scene: &plan.scene,
            frame: &self.frame,
            cast: source,
            tick: self.frame.tick.saturating_sub(cast.start),
            socket,
            target: cast.target,
            velocity,
            surface,
            index: plan.index.as_ref(),
            camera: self.frame.camera,
            water,
        })
    }
    fn emit(&mut self, plan: &Plan, i: usize, e: &Emission, at: Point) -> Result<()> {
        let mut rows = Vec::new();
        let mut event = e
            .event(
                &plan.skills[i].program,
                &self.inputs(plan, i, at, contact_layer(&e.fields))?,
                &mut rows,
            )
            .map_err(|err| {
                format!(
                    "{} / {}: {err}",
                    plan.scene.casts[i].id, plan.scene.casts[i].skill
                )
            })?;
        let anchor = plan.anchor(&plan.scene.casts[i], &self.frame)?;
        let projection = plan.placement(i, anchor);
        let inverse = projection.inverse().ok_or("Invalid simulation space")?;
        let particle = &mut event.particle;
        for field in [vfx::POS, vfx::CONTACT] {
            let [x, y, z, _] = particle.data[field];
            let [u, v] = inverse.map([x, y]);
            particle.data[field][..3].copy_from_slice(&[u, v, z / projection.x[0]]);
        }
        let [x, y, z, _] = particle.data[vfx::VEL];
        let [u, v] = inverse.vector([x, y]);
        particle.data[vfx::VEL][..3].copy_from_slice(&[u, v, z / projection.x[0]]);
        if projection.y[1] < 0. {
            particle.data[vfx::HIT][1] *= -1.;
        }
        // Typed spatial fields are authored in canvas coordinates just
        // like the event origin. Preserve the W lane of points and vectors.
        let program = &plan.skills[i].program;
        if let Some(schema) = program.payloads.get(&e.channel) {
            for (field, kind) in schema {
                if !matches!(kind, vfx::FieldType::Point | vfx::FieldType::Direction) {
                    continue;
                }
                let lane = program
                    .attribute(field)
                    .ok_or("Missing spatial event field")?;

                let value = kind.read(particle.data[lane])?;
                let source = &e.fields.get(field).ok_or("Missing spatial binding")?.source;
                particle.data[lane] = source.project(value, projection)?.values();
            }
        }
        self.frame.bindings.extend(rows);
        self.frame.triggers.push(Trigger {
            cast: i,
            channel: e.channel.clone(),
            event,
        });
        Ok(())
    }
    fn fracture(
        &mut self,
        plan: &Plan,
        i: usize,
        id: &str,
        n: u32,
        speed: f32,
        impact: Point,
    ) -> Result<()> {
        if self.frame.hidden.contains(id) {
            return Ok(());
        }
        let actor = plan
            .scene
            .actors
            .iter()
            .find(|a| a.id == id)
            .ok_or("Unknown breakable")?;
        let key = actor.sprite.as_ref().ok_or("Choose a breakable sprite")?;
        let book = &plan.books[&actor.atlas];
        let frame = &book.sprites[key];
        let mesh = frame.mesh(book.pages[frame.page as usize].size);
        let burst = art::Burst {
            origin: impact,
            pieces: n,
            speed,
            inherited: streaming::debris_speed(speed),
            seed: 17 + self.next_id as u32,
            ..Default::default()
        };
        let parts = burst.split(&mesh, actor.world(self.frame.tick))?;
        let settings = art::DebrisSettings {
            meters_per_unit: 1. / plan.scene.pixels_per_meter,
            layer: 2,
            mask: 1,
            ttl: streaming::DEBRIS_SECONDS as f32,
            ..Default::default()
        };
        let bodies = art::Debris::attach(
            &self.world,
            parts,
            settings,
            self.next_id,
            Default::default(),
        )?;
        self.next_id += 256;
        self.pieces.push(Debris {
            source: i,
            atlas: actor.atlas.clone(),
            sprite: key.clone(),
            plane: actor.plane,
            bodies,
        });
        self.frame.hidden.insert(id.into());
        Ok(())
    }
    fn splash(&mut self, plan: &Plan, i: usize, p: Point, amount: f32) -> Result<()> {
        let Some(w) = &plan.scene.water else {
            return Ok(());
        };
        let Some(liquid::Playback {
            water: liquid::Reservoir::Sea(b),
            ..
        }) = &mut self.water
        else {
            return Ok(());
        };
        let Some(point) = w.basin_position(b, p[0]) else {
            return Ok(());
        };
        b.pulse(
            point,
            b.spacing * 2.,
            0.04 * amount,
            [0.15 * amount, 0.1 * amount],
        )?;
        self.frame.splashes += 1;
        if !w.contact.is_empty() && plan.skills[i].program.channels.contains(&w.contact) {
            self.emit(
                plan,
                i,
                &Emission {
                    channel: w.contact.clone(),
                    impact: amount,
                    ..Default::default()
                },
                p,
            )?;
        }
        Ok(())
    }
    fn physics(&mut self, plan: &Plan) -> Result<()> {
        let dt = 1. / HZ as f32;
        yes(self.world.step(), "Unable to advance stage physics")?;
        let mut splashes = vec![];
        let ppm = plan.scene.pixels_per_meter;
        for batch in &mut self.pieces {
            let hits = batch.bodies.collect(dt, 0.02)?;
            self.frame.contacts = self
                .frame
                .contacts
                .checked_add(hits.len() as u32)
                .ok_or("Stage contact counter overflow")?;
            self.frame
                .contact_events
                .extend(hits.into_iter().map(|hit| Contact {
                    kind: SurfaceContact::Solid,
                    cast: batch.source,
                    piece: hit.piece,
                    at: hit.position,
                    impulse: hit.impulse,
                }));
            for (draw, &id) in batch.bodies.draws().iter().zip(batch.bodies.handles()) {
                let mut draw = draw.clone();
                draw.key.plane = batch.plane;
                let [x, y] = draw.transform.offset;
                let piece = draw.id;
                self.frame.fragments.push(Fragment {
                    cast: batch.source,
                    atlas: batch.atlas.clone(),
                    sprite: batch.sprite.clone(),
                    draw,
                });
                if let (
                    Some(w),
                    Some(liquid::Playback {
                        water: liquid::Reservoir::Sea(b),
                        ..
                    }),
                ) = (&plan.scene.water, &mut self.water)
                    && let Some([u, v]) = w.basin_position(b, x)
                {
                    let velocity = self.world.velocity(id);
                    let mut float = liquid::Object::fixed(
                        id,
                        [u, w.rest + (w.level - y) / ppm, v],
                        liquid::Shape::Ball { radius: 0.22 },
                    );
                    float.velocity = [velocity.x as f32, -velocity.y as f32, 0.];
                    let reaction = b.floating_ball(float, 50., 0.74, dt)?;
                    if reaction.contacts > 0 {
                        let [a, b, _] = reaction.impulse;
                        self.world
                            .apply_impulse(id, Vector3D::new(a.into(), (-b).into(), 0.));
                        if self.submerged.insert(piece) {
                            let at = [x, w.level];
                            self.frame.water_entries += 1;
                            self.frame.contact_events.push(Contact {
                                kind: SurfaceContact::WaterEntry,
                                cast: batch.source,
                                piece,
                                at,
                                impulse: crate::math2d::length([a, b]),
                            });
                            splashes.push((batch.source, at));
                        }
                    }
                }
            }
        }
        self.pieces.retain(|p| !p.bodies.draws().is_empty());
        for (id, p) in splashes {
            self.splash(plan, id, p, 0.35)?;
        }
        if let (Some(recipe), Some(state)) = (&plan.water, &mut self.water) {
            state.seek(recipe, self.frame.tick)?;
        }
        self.sample_surface(plan);
        Ok(())
    }
    fn sample_surface(&mut self, plan: &Plan) {
        if let (
            Some(w),
            Some(liquid::Playback {
                water: liquid::Reservoir::Sea(b),
                ..
            }),
        ) = (&plan.scene.water, &self.water)
        {
            self.frame.water_volume = b.volume();
            self.frame.surface.clear();
            for x in 0..b.size[0] {
                let cell = b.cells[(b.size[1] / 2 * b.size[0] + x) as usize];
                self.frame
                    .surface
                    .push(w.level - (cell.level() - w.rest) * plan.scene.pixels_per_meter);
            }
        }
    }
    pub fn step(&mut self, plan: &Plan) -> Result<()> {
        let step = self.frame.tick;
        self.step_inner(plan)
            .map_err(|e| format!("Stage frame {} (step {}): {e}", step + 1, step))
    }
    fn step_inner(&mut self, plan: &Plan) -> Result<()> {
        let tick = self.frame.tick;
        yes(tick < plan.scene.duration, "End of stage")?;
        if let Some(cache) = &mut self.positions {
            cache.update(&plan.scene, tick);
        }
        self.frame.triggers.clear();
        self.frame.values.clear();
        self.frame.bindings.clear();
        self.frame.sounds.clear();
        self.frame.fragments.clear();
        self.frame.contact_events.clear();
        self.frame.motion_events.clear();
        self.frame.motion_cues.clear();
        let destroyed = self.frame.destroyed.len();
        for (i, (cast, skill)) in plan.scene.casts.iter().zip(&plan.skills).enumerate() {
            let mut anchor = self.frame.anchors[i];
            let Some(age) = tick.checked_sub(cast.start) else {
                continue;
            };
            let start = skill.script.cues.partition_point(|q| q.tick < age);
            let end = skill.script.cues.partition_point(|q| q.tick <= age);
            for (offset, m) in skill.script.cues[start..end].iter().enumerate() {
                if matches!(m.action, Action::Montage(_) | Action::StopSlot { .. }) {
                    self.frame
                        .change_montage(plan, i, start + offset, &m.action)?;
                    anchor = plan.anchor(cast, &self.frame)?;
                } else if matches!(m.action, Action::Animate(_) | Action::Resume { .. }) {
                    self.frame.override_motion(plan, i, &m.action)?;
                    anchor = plan.anchor(cast, &self.frame)?;
                }
            }
            let target = cast.target.unwrap_or(anchor);

            let mut readings = vec![];
            if !skill.script.bindings.is_empty() {
                let inputs = self.inputs(plan, i, anchor, contact_layer(&skill.script.bindings))?;
                let mut values = Vec::with_capacity(skill.script.bindings.len());
                for (k, b) in &skill.script.bindings {
                    if cast.parameters.contains_key(k) {
                        continue;
                    }
                    let value = observe(&mut readings, format!("{}.{}", cast.id, k), b, &inputs)?;
                    // Parameter literals and their defaults are graph values. Live points
                    // and velocities share the same projection as typed event fields.
                    let converted = if readings.last().is_some_and(|r| r.fallback)
                        || matches!(b.source, Source::Value(_))
                    {
                        value
                    } else {
                        b.source.project(value, plan.placement(i, anchor))?
                    };
                    values.push((i, k.clone(), skill.program.typed(k, converted)?));
                }
                self.frame.values.extend(values);
            }
            self.frame.bindings.extend(readings);
            for marker in &skill.script.cues[start..end] {
                match &marker.action {
                    Action::Montage(_)
                    | Action::StopSlot { .. }
                    | Action::Animate(_)
                    | Action::Resume { .. } => {}
                    Action::Sound { file } => self.frame.sounds.push(asset(&cast.skill, file)?),
                    Action::Set { parameter, value } => self.frame.values.push((
                        i,
                        parameter.clone(),
                        skill.program.typed(parameter, *value)?,
                    )),
                    Action::Camera { offset, duration } => {
                        self.camera = Some((*offset, tick, *duration))
                    }
                    Action::Emit(e) => self.emit(plan, i, e, anchor)?,
                    Action::Projectile {
                        duration,
                        interval,
                        channel,
                    } => self.flights.push(Flight {
                        cast: i,
                        from: anchor,
                        to: target,
                        start: tick,
                        duration: *duration,
                        interval: *interval,
                        channel: channel.clone(),
                    }),
                    Action::Splash { strength } => self.splash(plan, i, target, *strength)?,
                    Action::Fracture {
                        actor,
                        pieces,
                        speed,
                    } => self.fracture(plan, i, actor, *pieces, *speed, target)?,
                    Action::BreakTile { layer, cell } => {
                        let map = self.map.as_mut().ok_or("Missing breakable map")?;
                        if self.frame.destroyed.contains(&(*layer, *cell)) {
                            continue;
                        }
                        yes(
                            map.get(*layer, *cell)
                                .is_some_and(|tile| map.palette[&tile.id].hit_points > 0),
                            &format!(
                                "{}: missing breakable tile on layer {} at {:?}",
                                cast.id, layer, cell
                            ),
                        )?;
                        if let Some(broken) =
                            map.damage_at(*layer, *cell, u16::MAX, millis(tick))?
                        {
                            let meta = &map.palette[&broken.tile.id];
                            let mut cast = plan
                                .ground
                                .as_ref()
                                .and_then(|k| {
                                    plan.books[k].materials.get(meta.sample(millis(tick)))
                                })
                                .map_or(0, |m| m.cast);
                            if meta.occludes {
                                cast = u32::MAX;
                            }
                            if cast != 0 {
                                let mut lo = broken.position;
                                let mut hi = lo;
                                for p in broken.shapes.iter().flat_map(|p| &p.vertices) {
                                    for i in 0..2 {
                                        lo[i] = lo[i].min(p[i]);
                                        hi[i] = hi[i].max(p[i]);
                                    }
                                }
                                self.frame.lighting_damage.push(art::LightDamage {
                                    layer: *layer,
                                    bounds: [lo, hi],
                                    cast,
                                });
                            }
                            self.frame.destroyed.insert((*layer, *cell));
                        }
                    }
                }
            }
        }
        let mut shots = vec![];
        self.flights.retain(|flight| {
            let age = tick - flight.start;
            if age.is_multiple_of(flight.interval) || age == flight.duration {
                let t = age as f32 / flight.duration as f32;
                let at = std::array::from_fn(|i| flight.from[i] * (1. - t) + flight.to[i] * t);
                shots.push((flight.cast, flight.channel.clone(), at));
            }
            age < flight.duration
        });
        for (i, channel, p) in shots {
            self.emit(
                plan,
                i,
                &Emission {
                    channel,
                    ..Default::default()
                },
                p,
            )?;
        }
        let last_camera = self.frame.camera;
        self.frame.camera = plan.scene.camera_at(tick + 1);
        if let Some((delta, begin, duration)) = self.camera {
            let t = ((tick - begin) as f32 / duration as f32).min(1.);
            let weight = (1. - t) * (1. - t);
            for (x, d) in self.frame.camera.iter_mut().zip(delta) {
                *x += d * weight;
            }
        }
        self.frame.tick += 1;
        let paged = if let Some(map) = self.map.as_mut() {
            plan.page(map, &self.frame)?
        } else {
            false
        };
        if (paged
            || destroyed != self.frame.destroyed.len()
            || plan
                .debris
                .iter()
                .any(|a| a.start == tick || a.last == tick)
            || last_camera != self.frame.camera
            || self.map.as_ref().is_some_and(|m| {
                m.palette
                    .values()
                    .any(|v| v.platform.is_some_and(|p| p.travel != [0.; 2]))
            }))
            && (!self.pieces.is_empty() || self.wall.is_some())
        {
            self.rebuild(plan)?;
        }
        self.physics(plan)?;
        self.pose(plan)
    }
}

fn contact_layer(bindings: &BTreeMap<String, Binding>) -> Option<i32> {
    bindings.values().find_map(|b| match b.source {
        Source::Material { layer } => Some(layer),
        _ => None,
    })
}
