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
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Sample {
    pub tick: u32,
    pub camera: Point,
    pub anchors: Vec<Point>,
    pub clips: BTreeMap<String, (String, u32)>,
    /// Posed joints shared by sprite drawing, secondary motion and sockets.
    pub poses: BTreeMap<String, BTreeMap<String, Vec<Transform>>>,
    pub hidden: BTreeSet<String>,
    pub destroyed: BTreeSet<(i32, art::Cell)>,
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
    pieces: Vec<Debris>,
    flights: Vec<Flight>,
    camera: Option<(Point, u32, u32)>,
    submerged: BTreeSet<u64>,
    next_id: u64,
    springs: BTreeMap<(String, String), art::ChainSpring>,
    previous_anchors: Vec<Point>,
}
impl Plan {
    pub fn start(&self) -> Result<Playback> {
        let gravity = self.scene.gravity / self.scene.pixels_per_meter;
        let mut playback = Playback {
            frame: Sample {
                camera: self.scene.camera,
                ..Default::default()
            },
            map: self.map.clone(),
            water: self.water.as_ref().map(liquid::Recipe::start).transpose()?,
            world: PhysicsWorld3D::new(Vector3D::new(0., gravity.into(), 0.), 1. / HZ as f64),
            wall: None,
            pieces: vec![],
            flights: vec![],
            camera: None,
            submerged: BTreeSet::new(),
            next_id: 1 << 45,
            springs: BTreeMap::new(),
            previous_anchors: Vec::new(),
        };
        playback.rebuild(self)?;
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
        let mut poses: BTreeMap<String, BTreeMap<String, Vec<Transform>>> = BTreeMap::new();
        let mut active = BTreeSet::new();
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
                if skin.motion.springs.is_empty() {
                    continue;
                }
                let play = actor.motion(skin, tick, &self.frame.clips)?;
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
        let frame = index.contacts(
            world,
            plan.bounds(self.frame.camera),
            millis(self.frame.tick),
        )?;
        let next = if frame.collisions.edges().is_empty() {
            None
        } else {
            let shape = frame
                .collisions
                .walls(1. / plan.scene.pixels_per_meter, 1., 12.)?;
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
        Ok(())
    }
    fn inputs<'a>(&'a self, plan: &'a Plan, source: usize, socket: Point) -> Inputs<'a> {
        let cast = &plan.scene.casts[source];
        let v = self.previous_anchors.get(source).copied().unwrap_or(socket);
        let velocity = [
            (socket[0] - v[0]) * HZ as f32,
            (socket[1] - v[1]) * HZ as f32,
            0.,
        ];
        let target = cast.target.unwrap_or(socket);
        let normal = self.map.as_ref().and_then(|m| {
            let layer = plan.index.as_ref()?.layers.iter().find(|l| l.visible)?;
            let shift = layer.translation(self.frame.camera);
            let at = [target[0] - shift[0], target[1] - shift[1]];
            let height = m.layout.size[1];
            m.landing(
                layer.key,
                art::Feet::at([at[0], at[1] - height], [at[0], at[1] + height], 0.),
                millis(self.frame.tick),
                millis(self.frame.tick),
            )
            .ok()?
            .map(|s| [s.normal[0], s.normal[1], 0.])
        });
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
        Inputs {
            tick: self.frame.tick.saturating_sub(cast.start),
            socket,
            target: cast.target,
            velocity,
            normal,
            map: self.map.as_ref(),
            index: plan.index.as_ref(),
            camera: self.frame.camera,
            water,
        }
    }
    fn emit(&mut self, plan: &Plan, i: usize, e: &Emission, at: Point) -> Result<()> {
        let mut rows = Vec::new();
        let mut event = e.event(
            &plan.skills[i].program,
            &self.inputs(plan, i, at),
            &mut rows,
        )?;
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
            inherited: [12., -0.4 * speed],
            seed: 17 + self.next_id as u32,
            ..Default::default()
        };
        let parts = burst.split(&mesh, actor.world(self.frame.tick))?;
        let settings = art::DebrisSettings {
            meters_per_unit: 1. / plan.scene.pixels_per_meter,
            layer: 2,
            mask: 1,
            ttl: 5.,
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
                                impulse: a.hypot(b),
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
            state.seek(recipe, self.frame.tick + 1)?;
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
        let tick = self.frame.tick;
        yes(tick < plan.scene.duration, "End of stage")?;
        self.frame.triggers.clear();
        self.frame.values.clear();
        self.frame.bindings.clear();
        self.frame.sounds.clear();
        self.frame.fragments.clear();
        self.frame.contact_events.clear();
        for (i, (cast, skill)) in plan.scene.casts.iter().zip(&plan.skills).enumerate() {
            let mut anchor = self.frame.anchors[i];
            let Some(age) = tick.checked_sub(cast.start) else {
                continue;
            };
            let start = skill.script.cues.partition_point(|q| q.tick < age);
            let end = skill.script.cues.partition_point(|q| q.tick <= age);
            for m in &skill.script.cues[start..end] {
                if let Action::Animate { clip } = &m.action {
                    let id = cast.actor.as_ref().ok_or("Missing animation actor")?;
                    self.frame.clips.insert(id.clone(), (clip.clone(), tick));
                    self.frame.poses.remove(id);
                    anchor = plan.anchor(cast, &self.frame)?;
                }
            }
            let target = cast.target.unwrap_or(anchor);
            let mut readings = vec![];
            for (k, b) in &skill.script.bindings {
                if cast.parameters.contains_key(k) {
                    continue;
                }
                let value = observe(
                    &mut readings,
                    format!("{}.{}", cast.id, k),
                    b,
                    &self.inputs(plan, i, anchor),
                )?;
                self.frame
                    .values
                    .push((i, k.clone(), skill.program.typed(k, value)?));
            }
            self.frame.bindings.extend(readings);
            for marker in &skill.script.cues[start..end] {
                match &marker.action {
                    Action::Animate { .. } => {}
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
                        if map
                            .damage_at(*layer, *cell, u16::MAX, millis(tick))?
                            .is_some()
                        {
                            self.frame.destroyed.insert((*layer, *cell));
                            self.rebuild(plan)?;
                        }
                    }
                }
            }
        }
        let mut shots = vec![];
        self.flights.retain(|flight| {
            let age = tick - flight.start;
            if age % flight.interval == 0 || age == flight.duration {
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
        self.frame.camera = plan.scene.camera;
        if let Some((delta, begin, duration)) = self.camera {
            let t = ((tick - begin) as f32 / duration as f32).min(1.);
            let weight = (1. - t) * (1. - t);
            for (x, d) in self.frame.camera.iter_mut().zip(delta) {
                *x += d * weight;
            }
        }
        if self.map.as_ref().is_some_and(|m| {
            m.palette
                .values()
                .any(|v| v.platform.is_some_and(|p| p.travel != [0.; 2]))
        }) {
            self.rebuild(plan)?;
        }
        self.physics(plan)?;
        self.frame.tick += 1;
        self.pose(plan)
    }
}
