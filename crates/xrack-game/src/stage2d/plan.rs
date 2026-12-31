use super::*;
use crate::{art2d as art, liquid};
use std::sync::Arc;

/// Prepared against the actual asset catalog before the host replaces a
/// live scene. Image data and audio remain in separate package entries.
pub struct Plan {
    pub scene: Scene,
    pub books: BTreeMap<String, art::Book>,
    pub rigs: BTreeMap<(String, String), art::Skin>,
    pub index: Option<art::WorldIndex>,
    pub ground: Option<String>,
    pub map: Option<art::WorldMap>,
    pub water: Option<liquid::Recipe>,
    pub skills: Vec<BoundSkill>,
    pub users: BTreeMap<String, BTreeSet<String>>,
    pub tier: vfx::DeviceTier,
}

pub struct BoundSkill {
    pub script: Skill,
    pub graph: vfx::EffectGraph,
    pub key: String,
    pub class: vfx::EffectType,
    pub program: Arc<vfx::Compiled>,
}
impl Plan {
    pub fn prepare(
        scene: Scene,
        tier: vfx::DeviceTier,
        mut read: impl FnMut(&str) -> Result<Vec<u8>>,
    ) -> Result<Self> {
        scene.validate()?;
        let mut books = BTreeMap::new();
        let mut users: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut uses = |key: &str, owner: &str| {
            users.entry(key.into()).or_default().insert(owner.into());
        };
        if let Some(path) = &scene.background {
            uses(path, "background");
        }
        let mut ground = None;
        let mut map = None;
        let mut index = None;
        if let Some(path) = &scene.map {
            uses(path, "map");
            let catalog = art::WorldIndex::decode(&read(path)?)?;
            let mut world = catalog.world()?;
            let mut chunks = catalog.mount(|k| {
                let key = asset(path, k)?;
                uses(&key, "map");
                read(&key)
            })?;
            world.stream(catalog.chunks.iter().map(|p| p.0), &mut chunks)?;
            let atlas = asset(path, catalog.atlas.as_ref().ok_or("Map has no atlas")?)?;
            let book = art::Book::decode(&catalog.atlas_bytes(|_| read(&atlas))?)?;
            uses(&atlas, "map");
            for layer in &catalog.layers {
                if let Some(image) = &layer.image {
                    yes(
                        book.sprites.contains_key(&image.frame),
                        "Missing map background",
                    )?;
                }
            }
            for t in catalog.palette.values() {
                for frame in std::iter::once(&t.frame).chain(t.animation.iter().map(|item| &item.0))
                {
                    yes(
                        book.sprites.contains_key(frame),
                        &format!("Missing tile frame '{frame}'"),
                    )?;
                }
            }
            for p in &book.pages {
                uses(&asset(&atlas, &p.file)?, "map");
            }
            for key in catalog
                .light_map
                .iter()
                .chain(catalog.irradiance.iter().map(|v| &v.file))
            {
                uses(&asset(path, key)?, "map");
            }
            books.insert(atlas.clone(), book);
            ground = Some(atlas);
            map = Some(world);
            index = Some(catalog);
        }
        let water = if let Some(w) = &scene.water {
            uses(&w.file, "water");
            let recipe = liquid::Recipe::decode(&read(&w.file)?)?;
            yes(
                matches!(&recipe.source, liquid::Source::Shore(_)),
                "Scene water needs a shallow water recipe",
            )?;
            yes(
                scene.duration <= recipe.duration,
                "Water clip ends before this stage",
            )?;
            Some(recipe)
        } else {
            None
        };
        let mut rigs = BTreeMap::new();
        for actor in &scene.actors {
            uses(&actor.atlas, &actor.id);
            if !books.contains_key(&actor.atlas) {
                books.insert(
                    actor.atlas.clone(),
                    art::Book::decode(&read(&actor.atlas)?)?,
                );
            }
            let book = &books[&actor.atlas];
            for p in &book.pages {
                uses(&asset(&actor.atlas, &p.file)?, &actor.id);
            }
            if let Some(sprite) = &actor.sprite {
                yes(
                    book.sprites.contains_key(sprite),
                    &format!("{}: missing sprite '{sprite}'", actor.id),
                )?;
            } else {
                yes(
                    book.sequences.contains_key(&actor.sequence),
                    &format!("{}: missing sequence '{}'", actor.id, actor.sequence),
                )?;
            }
            for k in book.rigs.keys() {
                let key = (actor.atlas.clone(), k.clone());
                if let std::collections::btree_map::Entry::Vacant(slot) = rigs.entry(key) {
                    slot.insert(book.skin(k)?);
                }
            }
            if actor.controller.is_some() {
                yes(
                    actor.sprite.is_none()
                        && book
                            .rigs
                            .values()
                            .any(|r| !r.motion.graph.states.is_empty()),
                    &format!("{}: choose an animated actor with a motion graph", actor.id),
                )?;
            }
            if let Some(clip) = &actor.clip {
                yes(
                    book.rigs
                        .values()
                        .any(|v| v.motion.clips.contains_key(clip)),
                    &format!("{}: missing clip '{clip}'", actor.id),
                )?;
            }
            if let Some(outfit) = &actor.outfit {
                yes(
                    book.wardrobes
                        .values()
                        .any(|w| w.costume(Some(outfit)).is_ok()),
                    &format!("{}: missing outfit '{outfit}'", actor.id),
                )?;
            }
        }
        let mut skills = vec![];
        for c in &scene.casts {
            let owner = &c.id;
            uses(&c.skill, owner);
            let mut script = if c.skill.ends_with(".xrskill") {
                Skill::decode(&read(&c.skill)?)?
            } else {
                Skill {
                    graph: c.skill.clone(),
                    ..Default::default()
                }
            };
            let key = if c.skill.ends_with(".xrskill") {
                asset(&c.skill, &script.graph)?
            } else {
                script.graph.clone()
            };
            uses(&key, owner);
            let (mut graph, _) = vfx::EffectGraph::link(&read(&key)?, |file| {
                let module = asset(&key, file)?;
                uses(&module, owner);
                read(&module)
            })
            .map_err(|e| format!("{owner} / {key}: {e}"))?;
            if c.skill.ends_with(".xrvfx")
                && let Some(signal) = graph
                    .links
                    .iter()
                    .find(|l| l.source.is_none())
                    .map(|v| &v.signal)
                && let vfx::Signal::Channel(channel) = signal
            {
                script.cues.push(Marker {
                    tick: 0,
                    action: Action::Emit(Emission::channel(&graph, channel)?),
                });
            }
            for layer in &mut graph.emitters {
                if let Some(tint) = c.tint {
                    // Color curves can replace spawn colors. Apply the instance
                    // tint after the graph, including dynamically written colors.
                    if let Some(vfx::Paint::Tint(color)) = layer.shading.last_mut() {
                        for (v, t) in color.iter_mut().zip(tint) {
                            *v *= t;
                        }
                    } else {
                        layer.shading.push(vfx::Paint::Tint(tint));
                    }
                    if let Some(lamp) = &mut layer.illumination {
                        for (i, t) in lamp.color.iter_mut().zip(tint) {
                            *i *= t;
                        }
                    }
                }
                for o in &layer.outputs {
                    let file = match o {
                        vfx::Output::Sprite {
                            sheet: Some(sheet), ..
                        } => &sheet.image,
                        vfx::Output::Mesh { asset } => asset,
                        _ => continue,
                    };
                    uses(&asset(&key, file)?, owner);
                }
            }
            let class = if let Some(file) = &script.class {
                let path = asset(&c.skill, file)?;
                uses(&path, owner);
                vfx::EffectType::decode(&read(&path)?)?
            } else {
                vfx::EffectType::default()
            };
            let mut values = script.parameters.clone();
            values.extend(c.parameters.clone());
            if !values.is_empty() {
                graph
                    .set_preset(&values)
                    .map_err(|e| format!("{owner}: {e}"))?;
            }
            let program = graph
                .compile(class.limits(tier, c.critical))
                .map_err(|e| format!("{owner} / {tier:?}: {e}"))?;
            for (name, b) in &script.bindings {
                let kind = *program
                    .types
                    .get(name)
                    .ok_or_else(|| format!("{owner}: missing typed parameter '{name}'"))?;
                b.validate(kind)
                    .map_err(|e| format!("{owner} / {name}: {e}"))?;
            }
            for cue in &script.cues {
                yes(
                    c.start + cue.tick < scene.duration,
                    &format!("{owner}: cue after the end of the stage"),
                )?;
                match &cue.action {
                    Action::Emit(e) => {
                        check_channel(&program, &e.channel, &e.fields)
                            .map_err(|e| format!("{owner}: {e}"))?;
                        yes(
                            !e.from_target || c.target.is_some(),
                            "An event requires a target",
                        )?;
                    }
                    Action::Projectile {
                        channel, duration, ..
                    } => {
                        check_channel(&program, channel, &BTreeMap::new())?;
                        yes(
                            c.target.is_some() && *duration <= scene.duration - c.start - cue.tick,
                            "Set a projectile target and a valid flight time",
                        )?;
                    }
                    Action::Set { parameter, value } => {
                        program.typed(parameter, *value)?;
                    }
                    Action::Sound { file } => {
                        uses(&asset(&c.skill, file)?, owner);
                    }
                    Action::Animate { clip } => {
                        let actor = scene
                            .actors
                            .iter()
                            .find(|a| Some(&a.id) == c.actor.as_ref())
                            .ok_or("Animation cue needs an attached actor")?;
                        yes(
                            books[&actor.atlas]
                                .rigs
                                .values()
                                .any(|r| r.motion.clips.contains_key(clip)),
                            &format!("{owner}: no clip '{clip}' on {}", actor.id),
                        )?;
                    }
                    Action::Fracture { actor, .. } => yes(
                        scene
                            .actors
                            .iter()
                            .any(|a| a.id == *actor && a.sprite.is_some()),
                        "Fracture target needs a standalone sprite",
                    )?,
                    Action::BreakTile { layer, cell } => yes(
                        map.as_ref().is_some_and(|m| {
                            m.get(*layer, *cell)
                                .is_some_and(|t| m.palette[&t.id].hit_points > 0)
                        }),
                        "Choose a destructible tile",
                    )?,
                    Action::Splash { .. } => {
                        yes(water.is_some(), "Splash cue needs a water surface")?
                    }
                    Action::Camera { .. } => {}
                }
            }
            skills.push(BoundSkill {
                key,
                script,
                class,
                graph,
                program,
            });
        }
        let plan = Self {
            scene,
            books,
            rigs,
            index,
            ground,
            map,
            water,
            skills,
            users,
            tier,
        };
        for c in &plan.scene.casts {
            plan.anchor(
                c,
                &Sample {
                    tick: c.start,
                    ..Default::default()
                },
            )?;
        }
        Ok(plan)
    }

    pub fn placement(&self, i: usize, socket: Point) -> Transform {
        let cast = &self.scene.casts[i];
        let graph = &self.skills[i].graph;
        let origin = if cast.local { socket } else { [0.; 2] };
        let units = if graph.space == vfx::Space::World {
            self.scene.pixels_per_meter
        } else {
            1.
        };
        let y = if graph.space == vfx::Space::World {
            -units
        } else {
            units
        };
        Transform::trs(origin, 0., [units, y])
    }
    /// Use the same bind-pose adjustment and local clip time as the drawn part.
    pub fn anchor(&self, c: &Cast, sample: &Sample) -> Result<Point> {
        let tick = sample.tick;
        let actions = &sample.clips;
        let Some(id) = &c.actor else {
            return Ok(c.offset);
        };
        let actor = self
            .scene
            .actors
            .iter()
            .find(|a| &a.id == id)
            .ok_or("Detached actor")?;
        let world = actor.world(tick);
        let Some(socket) = &c.socket else {
            return Ok(world.map(c.offset));
        };
        let book = &self.books[&actor.atlas];
        if let Some(sprite) = &actor.sprite {
            if let Some(at) = book.sprites[sprite].socket(socket, world) {
                return Ok(at.map(c.offset));
            }
        } else if let Some((_, frame)) = book.sample(&actor.sequence, millis(tick)) {
            for part in &frame.parts {
                let desc = &book.sprites[&part.sprite];
                let at = std::array::from_fn(|i| part.origin[i] + desc.pivot[i]);
                let tr = Transform::trs(at, 0., [1.; 2]).then(world);
                if let Some(at) = desc.socket(socket, tr) {
                    return Ok(at.map(c.offset));
                }
                if let Some(rig) = self.rigs.get(&(actor.atlas.clone(), part.sprite.clone()))
                    && let Some(j) = rig.joints.iter().position(|v| &v.name == socket)
                {
                    if let Some(pose) = sample
                        .poses
                        .get(&actor.id)
                        .and_then(|p| p.get(&part.sprite))
                        && let Some(joint) = pose.get(j)
                    {
                        return Ok(joint.then(tr).map(c.offset));
                    }
                    let play = actor.motion(rig, tick, actions)?;
                    let animation = rig.animate(&play, millis(tick))?;
                    let mut rest = rig.rest();
                    for (bone, d) in rest.iter_mut().zip(animation.deltas) {
                        *bone = d.transform().then(*bone);
                    }
                    let pose = rig.pose(&rig.constrained(&rest, &Default::default())?)?;
                    return Ok(pose.world[j].then(tr).map(c.offset));
                }
            }
        }
        Err(format!("{}: missing attachment '{socket}' on '{id}'", c.id))
    }
}
impl Actor {
    pub fn motion(
        &self,
        rig: &art::Skin,
        tick: u32,
        actions: &BTreeMap<String, (String, u32)>,
    ) -> Result<art::RigPlayback> {
        if !actions.contains_key(&self.id)
            && let Some(inputs) = &self.controller
            && !rig.motion.graph.states.is_empty()
        {
            let mut replay = art::MotionReplay::default();
            replay.replace(inputs.clone())?;
            return Ok(replay.sample(&rig.motion, u64::from(tick), HZ)?.play);
        }
        let track = actions
            .get(&self.id)
            .map(|(clip, k)| (clip, tick.saturating_sub(*k)))
            .or_else(|| self.clip.as_ref().map(|n| (n, tick)));
        if let Some((clip, elapsed)) = track
            && rig.motion.clips.contains_key(clip)
        {
            return Ok(art::RigPlayback {
                clip: Some(clip.clone()),
                time_ms: Some(millis(elapsed)),
                ..Default::default()
            });
        }
        Ok(Default::default())
    }
}

fn check_channel(p: &vfx::Compiled, name: &str, fields: &BTreeMap<String, Binding>) -> Result<()> {
    let mask = p
        .signal(&vfx::Signal::Channel(name.to_owned()))
        .ok_or_else(|| format!("Missing event '{name}'"))?;
    yes(
        p.emitters.iter().any(|e| {
            e.links
                .iter()
                .any(|l| l.from.is_none() && l.mask & mask != 0)
        }),
        &format!("Event '{name}' has no external route"),
    )?;
    let Some(schema) = p.payloads.get(name) else {
        return yes(fields.is_empty(), "Use a typed channel for bound fields");
    };
    yes(
        schema.len() == fields.len(),
        &format!("Check the payload of event '{name}'"),
    )?;
    for (key, kind) in schema {
        fields
            .get(key)
            .ok_or_else(|| format!("{name}: missing '{key}'"))?
            .validate(*kind)
            .map_err(|e| format!("{name}.{key}: {e}"))?;
    }
    Ok(())
}
