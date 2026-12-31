use super::*;
use crate::art2d as art;
use crate::asset_id::digest;

/// Frozen contacts, fragments, water and bound particle inputs. A take is a
/// visual recording and is never accepted as a stream of gameplay commands.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Take {
    pub source: String,
    pub frames: Vec<Sample>,
}

impl Plan<'_> {
    /// Books and chunk catalogs reference immutable external image pages.
    /// Hash the resolved skill parameters and modules, not their path alone.
    pub fn identity(&self) -> Result<String> {
        let mut scene = self.scene.clone();
        // Cooked mesh placement does not alter contacts or the input journal.
        scene.geometry.clear();
        let mut keys = vec![digest(&scene.encode()?)];
        for book in self.books.values() {
            keys.push(digest(&book.encode()?));
        }
        if let Some(world) = &self.index {
            keys.push(digest(
                &serde_json::to_vec(world).map_err(|e| e.to_string())?,
            ));
        }
        if let Some(recipe) = &self.water {
            keys.push(digest(&recipe.encode()?));
        }
        for skill in &self.skills {
            keys.push(digest(&skill.script.encode()?));
            keys.push(digest(&skill.graph.encode()?));
            keys.push(digest(&text(&skill.class)?));
        }
        Ok(digest(keys.join("/").as_bytes()))
    }
    pub fn preflight(&self) -> Result<()> {
        // Scene binding and contact sampling is independent of device LOD.
        // Check the target programs first, then run the shared clock once.
        for (cast, skill) in self.scene.casts.iter().zip(&self.skills) {
            for tier in vfx::DeviceTier::ALL {
                let compiled = skill
                    .class
                    .variant(&skill.graph, tier, cast.critical)
                    .compile(skill.class.limits(tier, cast.critical))
                    .map_err(|e| format!("{} / {tier:?}: {e}", cast.id))?;
                yes(
                    !cast.critical || compiled.count > 0 || compiled.flow.is_some(),
                    &format!("{} has no visible emitter on {tier:?}", cast.id),
                )?;
            }
        }
        let mut playback = self.start()?;
        for _ in 0..self.scene.duration {
            playback.step(self)?;
        }
        Ok(())
    }

    pub fn record(&self) -> Result<Take> {
        let mut playback = self.start()?;
        let mut frames = vec![playback.frame.clone()];
        let mut bytes = 0usize;
        for _ in 0..self.scene.duration {
            playback.step(self)?;
            bytes += serde_json::to_vec(&playback.frame)
                .map_err(|e| e.to_string())?
                .len();
            yes(bytes <= Take::LIMIT, "Split this take into shorter clips")?;
            frames.push(playback.frame.clone());
        }
        Ok(Take {
            source: self.identity()?,
            frames,
        })
    }
}

impl Take {
    pub const LIMIT: usize = 256 << 20;
    pub fn encode(&self) -> Result<Vec<u8>> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        yes(
            bytes.len() <= Self::LIMIT,
            "Stage recording exceeds 256 MiB",
        )?;
        Ok(bytes)
    }
    pub fn decode(plan: &Plan, bytes: &[u8]) -> Result<Self> {
        yes(
            bytes.len() <= Self::LIMIT,
            "Stage recording exceeds 256 MiB",
        )?;
        let take: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        take.validate(plan)?;
        Ok(take)
    }
    pub fn validate(&self, plan: &Plan) -> Result<()> {
        yes(
            self.source == plan.identity()?
                && self.frames.len() == plan.scene.duration as usize + 1,
            "Stage or linked assets changed. Bake a new take.",
        )?;
        let mut removed = BTreeSet::new();
        let mut entered = BTreeSet::new();
        let mut hits = 0u32;
        for (i, frame) in self.frames.iter().enumerate() {
            yes(
                frame.tick as usize == i
                    && frame.anchors.len() == plan.skills.len()
                    && frame.anchors.iter().copied().all(point)
                    && point(frame.camera)
                    && frame.surface.iter().all(|v| v.is_finite())
                    && frame.surface.len() <= 65536
                    && frame.water_volume.is_finite()
                    && frame.water_volume >= 0.
                    && removed.is_subset(&frame.destroyed),
                "Invalid stage sample or nonmonotonic destruction",
            )?;
            yes(
                frame.lighting_damage.len() <= frame.destroyed.len()
                    && frame.lighting_damage.iter().all(|d| {
                        d.cast != 0
                            && d.bounds.into_iter().all(point)
                            && (0..2).all(|axis| d.bounds[0][axis] <= d.bounds[1][axis])
                    }),
                "Invalid light damage",
            )?;
            for &(layer, cell) in frame.destroyed.difference(&removed) {
                yes(
                    plan.tile_at_source(layer, cell)?.is_some(),
                    "Recording removed a missing tile",
                )?;
            }
            removed.clone_from(&frame.destroyed);
            frame.validate_slots(plan)?;
            for (id, clip) in &frame.clips {
                let actor = plan
                    .scene
                    .actors
                    .iter()
                    .find(|a| a.id == *id)
                    .ok_or("Missing recorded actor")?;
                clip.validate(plan, actor, frame.tick)?;
            }
            yes(
                frame.motion_cues.len() <= 65536
                    && frame
                        .motion_cues
                        .windows(2)
                        .all(|p| p[0].marker.at_ms <= p[1].marker.at_ms),
                "Invalid recorded motion marker order",
            )?;
            for cue in &frame.motion_cues {
                cue.validate(plan, frame.tick)?;
            }
            for event in &frame.motion_events {
                yes(
                    event.tick <= frame.tick
                        && montage::valid_marker(
                            plan,
                            Some(event.cast),
                            &event.slot,
                            &event.section,
                            &event.clip,
                            event.tick,
                        )
                        && event.tick.saturating_add(1) >= frame.tick
                        && plan
                            .scene
                            .casts
                            .get(event.cast)
                            .and_then(|c| c.actor.as_ref())
                            == Some(&event.actor),
                    "Invalid motion event",
                )?;
            }
            for (id, parts) in &frame.controllers {
                let actor = plan
                    .scene
                    .actors
                    .iter()
                    .find(|a| a.id == *id && a.controller.is_some())
                    .ok_or("Missing controller")?;
                for (name, play) in parts {
                    let rig = plan
                        .rigs
                        .get(&(actor.atlas.clone(), name.clone()))
                        .ok_or("Missing recorded controller rig")?;

                    let graph = &rig.motion.graph;
                    validate_path(
                        graph,
                        &play.state,
                        play.elapsed_ms,
                        &play.transitions,
                        frame.tick,
                    )?;
                    yes(
                        graph.regions.keys().eq(play.regions.keys()),
                        "Missing or extra recorded parallel regions",
                    )?;
                    let empty = BTreeMap::new();
                    let params = actor
                        .controller
                        .as_ref()
                        .and_then(|s| s.changes.range(..=u64::from(frame.tick)).next_back())
                        .map_or(&empty, |(_, v)| v);
                    for (key, sample) in &play.regions {
                        let region = &graph.regions[key];
                        yes(
                            sample.weight == region.weight(params),
                            "Invalid recorded region weight",
                        )?;
                        validate_path(
                            &region.graph,
                            &sample.state,
                            sample.elapsed_ms,
                            &sample.transitions,
                            frame.tick,
                        )?;
                    }
                    rig.animate(&play.play, millis(frame.tick))?;
                }
            }
            for (id, layers) in &frame.poses {
                let actor = plan
                    .scene
                    .actors
                    .iter()
                    .find(|a| a.id == *id)
                    .ok_or("Recording contains an unknown actor")?;
                for (key, pose) in layers {
                    let rig = plan
                        .rigs
                        .get(&(actor.atlas.clone(), key.clone()))
                        .ok_or("Recording contains an unknown rig")?;
                    rig.from_world(pose.clone())?;
                }
            }

            for r in &frame.bindings {
                yes(
                    r.cast < plan.skills.len()
                        && !r.field.is_empty()
                        && r.value.kind().read(r.value.values())? == r.value,
                    "Invalid recorded skill reading",
                )?;
                if let Some(hit) = &r.nearby {
                    hit.validate(&plan.scene)?;
                }
            }
            for (cast, name, value) in &frame.values {
                plan.skills
                    .get(*cast)
                    .ok_or("Unknown recorded effect")?
                    .program
                    .check_parameter(name, *value)?;
            }
            for input in &frame.triggers {
                let effect = plan
                    .skills
                    .get(input.cast)
                    .ok_or("Invalid event recipient")?;
                yes(
                    input.event.valid_input(&effect.graph)
                        && effect
                            .program
                            .signal(&vfx::Signal::Channel(input.channel.clone()))
                            == Some(input.event.signals()),
                    "Invalid recorded particle event",
                )?;
            }
            let mut pieces = BTreeSet::new();
            for v in &frame.fragments {
                yes(
                    v.cast < plan.skills.len() && pieces.insert((v.cast, v.draw.id)),
                    "Unknown cast or duplicate recorded fragment",
                )?;
                yes(
                    plan.books
                        .get(&v.atlas)
                        .is_some_and(|b| b.sprites.contains_key(&v.sprite)),
                    "Unknown recorded fragment sprite",
                )?;
                v.draw.validate()?;
            }
            for hit in &frame.contact_events {
                yes(
                    i > 0
                        && pieces.contains(&(hit.cast, hit.piece))
                        && point(hit.at)
                        && hit.impulse.is_finite()
                        && hit.impulse >= 0.,
                    "Invalid recorded contact",
                )?;
                match hit.kind {
                    SurfaceContact::Solid => {
                        hits = hits.checked_add(1).ok_or("Too many recorded contacts")?
                    }
                    SurfaceContact::WaterEntry => {
                        yes(
                            plan.scene.water.is_some() && entered.insert(hit.piece),
                            "Duplicate water entry or missing water surface",
                        )?;
                    }
                }
            }
            yes(
                hits == frame.contacts
                    && entered.len() == frame.water_entries as usize
                    && frame.splashes >= frame.water_entries,
                "Recorded contact counts disagree with events",
            )?;
            for key in &frame.sounds {
                yes(plan.users.contains_key(key)&&plan.skills.iter().zip(&plan.scene.casts).any(|(skill,cast)|skill.script.cues.iter().any(|c|matches!(&c.action,Action::Sound{file} if asset(&cast.skill,file).as_ref()==Ok(key)))),"Unknown recorded sound")?;
            }
        }
        Ok(())
    }
}

fn validate_path(
    graph: &art::MotionGraph,
    state: &str,
    elapsed: u64,
    hits: &[art::TransitionHit],
    tick: u32,
) -> Result<()> {
    yes(
        graph.states.contains_key(state) && elapsed <= millis(tick),
        "Invalid animation state or clock",
    )?;
    let mut previous: Option<(u64, &str)> = None;
    for hit in hits {
        let edge = graph
            .transitions
            .get(usize::from(hit.edge))
            .ok_or("Unknown controller edge")?;
        yes(
            hit.at_ms >= millis(tick.saturating_sub(1))
                && hit.at_ms <= millis(tick)
                && hit.exit_ms <= hit.at_ms
                && previous.is_none_or(|(start, from)| {
                    hit.at_ms - hit.exit_ms == start && graph.matches(&edge.from, from)
                }),
            "Invalid controller transition path",
        )?;
        previous = Some((
            hit.at_ms,
            graph.leaf(&edge.to).ok_or("Invalid state group entry")?,
        ));
    }
    if let Some((start, shown)) = previous {
        yes(
            state == shown && millis(tick) - start == elapsed,
            "Controller transition does not match the displayed state",
        )?;
    }
    Ok(())
}
