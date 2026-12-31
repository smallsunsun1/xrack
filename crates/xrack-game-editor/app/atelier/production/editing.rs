use super::*;
use serde::de::DeserializeOwned;
fn parse<T: DeserializeOwned>(s: &str) -> Result<T> {
    serde_json::from_str(s).map_err(err)
}
fn unique(scene: &seq::Scene, key: &str) -> String {
    let mut tag = key.to_string();
    let mut i = 2;
    while scene.actors.iter().any(|a| a.id == tag) || scene.casts.iter().any(|c| c.id == tag) {
        tag = format!("{key} {i}");
        i += 1;
    }
    tag
}
fn opt(v: &str) -> Option<String> {
    (!v.trim().is_empty()).then(|| v.trim().to_owned())
}
impl Desk {
    pub fn drop_files(&mut self, paths: &[String], p: art::Point) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        let at = self.world(p);
        let root = self.root.clone();
        let mut owner = self.actor().map(|i| self.scene().actors[i].id.clone());
        let mut selection = 0;
        self.change(|doc| {
            for path in paths {
                let f = Path::new(path);
                let key = doc.import(&root, f)?;
                let label = f
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .ok_or("Invalid asset name")?;
                let s = &mut doc.scene;
                let id = unique(s, label);
                match f.extension().and_then(|v| v.to_str()).unwrap_or("") {
                    "xrworld" => s.map = Some(key),
                    "xrwater" => {
                        s.water = Some(seq::Water {
                            file: key,
                            level: at[1],
                            left: s.camera[0] - s.view[0] * 0.5,
                            width: s.view[0],
                            ..Default::default()
                        })
                    }
                    "png" => s.background = Some(key),
                    "xratlas" => {
                        let book = art::Book::decode(&atelier::read(f, 64 << 20)?)?;
                        let sprite = if book
                            .sequences
                            .get("default")
                            .and_then(|_| book.sample("default", 0))
                            .is_none_or(|(_, e)| e.parts.is_empty())
                        {
                            book.sprites.keys().next().cloned()
                        } else {
                            None
                        };
                        owner = Some(id.clone());
                        s.actors.push(seq::Actor {
                            id,
                            atlas: key,
                            at,
                            sprite,
                            ..Default::default()
                        });
                        selection = s.actors.len();
                    }
                    "xrvfx" | "xrskill" => {
                        let cast = seq::Cast {
                            id,
                            skill: key,
                            local: true,
                            actor: owner.clone(),
                            offset: if owner.is_some() { [0.; 2] } else { at },
                            target: Some([at[0] + 180., at[1]]),
                            ..Default::default()
                        };
                        s.casts.push(cast);
                        selection = s.actors.len() + s.casts.len();
                    }
                    _ => {
                        return Err("Place an atlas, map, PNG, effect, skill or water asset".into());
                    }
                }
            }
            Ok(())
        })?;
        self.select(selection)
    }
    pub fn copy(&mut self) -> Result<()> {
        let (actor, cast) = (self.actor(), self.cast());
        let mut selected = 0;
        self.change(|d| {
            let s = &mut d.scene;
            if let Some(i) = actor {
                let mut a = s.actors[i].clone();
                let old = a.id.clone();
                a.id = unique(s, &old);
                a.at[0] += 36.;
                for p in &mut a.path {
                    p.at[0] += 36.;
                }
                let child = s
                    .casts
                    .iter()
                    .filter(|c| c.actor.as_ref() == Some(&old))
                    .cloned()
                    .collect::<Vec<_>>();
                for mut c in child {
                    c.id = unique(s, &c.id);
                    c.actor = Some(a.id.clone());
                    s.casts.push(c);
                }
                s.actors.push(a);
                selected = s.actors.len();
            } else if let Some(i) = cast {
                let mut c = s.casts[i].clone();
                c.id = unique(s, &c.id);
                c.start = c.start.saturating_add(1);
                s.casts.push(c);
                selected = s.actors.len() + s.casts.len();
            } else {
                return Err("Select an actor or skill first".into());
            }
            Ok(())
        })?;
        self.select(selected)
    }
    pub fn remove(&mut self) -> Result<()> {
        let actor = self.actor();
        let cast = self.cast();
        self.change(|doc| {
            let s = &mut doc.scene;
            if let Some(i) = actor {
                let id = s.actors.remove(i).id;
                s.casts.retain(|c| c.actor.as_ref() != Some(&id));
            } else if let Some(i) = cast {
                s.casts.remove(i);
            } else {
                return Err("Select an actor or effect to remove".into());
            }
            Ok(())
        })?;
        self.select(0)
    }
    pub fn stroke(&mut self, phase: &str, p: art::Point) -> Result<()> {
        let at = self.world(p);
        if phase == "cancel" {
            self.drag = None;
            return Ok(());
        }
        if phase == "begin" {
            if let Some(i) = self.player.actor_at(at)? {
                self.select(i + 1)?;
                self.drag = Some((i, at));
            } else if let Some(i) = self.cast() {
                return self.change(|d| {
                    d.scene.casts[i].target = Some(at);
                    Ok(())
                });
            } else {
                self.select(0)?;
            }
        } else if phase == "end"
            && let Some((i, before)) = self.drag.take()
        {
            let delta = difference(at, before);
            if delta[0].abs() + delta[1].abs() < 0.01 {
                return Ok(());
            }
            self.change(|doc| {
                let a = &mut doc.scene.actors[i];
                a.at = translate(a.at, delta);
                for p in &mut a.path {
                    p.at = translate(p.at, delta)
                }
                Ok(())
            })?;
        }
        Ok(())
    }
    /// A change to an existing shared skill is immediately visible on every
    /// instance. A dropped bare effect receives its own skill on first edit.
    pub(in super::super) fn script(
        &mut self,
        i: usize,
        run: impl FnOnce(&mut seq::Skill) -> Result<()>,
    ) -> Result<()> {
        let mut draft = self
            .player
            .plan
            .skills
            .get(i)
            .ok_or("Select a skill")?
            .script
            .clone();
        run(&mut draft)?;
        draft.cues.sort_by_key(|c| c.tick);
        draft.validate()?;
        self.change(|d| {
            let cast = &mut d.scene.casts[i];
            if cast.skill.ends_with(".xrvfx") {
                let label = cast.skill.trim_end_matches(".xrvfx");
                draft.graph = cast.skill.rsplit('/').next().unwrap_or_default().into();
                cast.skill = format!("{label}.xrskill");
            }
            d.skills.insert(cast.skill.clone(), draft);
            Ok(())
        })
    }
    pub fn cue(&mut self, op: &str) -> Result<()> {
        let i = self.cast().ok_or("Select a skill to edit its timeline")?;
        let start = self.scene().casts[i].start;
        let tick = self.player.frame.tick.saturating_sub(start);
        let marker = self.marker;
        let channel = self.entry(i);
        let animation = if op == "animate" {
            let owner = self.scene().casts[i]
                .actor
                .as_ref()
                .ok_or("Attach an animated actor first")?;
            let actor = self
                .scene()
                .actors
                .iter()
                .find(|v| v.id == *owner)
                .ok_or("Missing actor")?;
            let clip = self.player.plan.books[&actor.atlas]
                .rigs
                .values()
                .flat_map(|r| r.motion.clips.keys())
                .next()
                .ok_or("No animation clips")?
                .clone();
            Some(seq::Animation {
                clip,
                ..Default::default()
            })
        } else {
            None
        };
        let emission = channel
            .map(|key| seq::Emission::channel(&self.player.plan.skills[i].graph, &key))
            .transpose()?;
        self.script(i, |s| {
            if op == "remove-cue" {
                let n = marker
                    .filter(|&k| k < s.cues.len())
                    .ok_or("Select a marker")?;
                s.cues.remove(n);
            } else {
                let action = if let Some(motion) = animation {
                    seq::Action::Animate(motion)
                } else if op == "resume" {
                    seq::Action::Resume { fade_ms: 100 }
                } else if op == "add-camera" {
                    seq::Action::Camera {
                        offset: [0., -8.],
                        duration: 10,
                    }
                } else {
                    seq::Action::Emit(emission.ok_or("Connect an external event first")?)
                };
                s.cues.push(seq::Marker { tick, action });
            }
            Ok(())
        })?;
        self.marker = if op == "remove-cue" {
            None
        } else {
            self.player.plan.skills[i]
                .script
                .cues
                .iter()
                .rposition(|v| v.tick == tick)
        };
        Ok(())
    }
    pub fn track(&mut self, i: usize, n: usize, dx: f64) -> Result<()> {
        let s = self.scene();
        let owner = s.casts.get(i).ok_or("Missing timeline row")?;
        let marker = self.player.plan.skills[i]
            .script
            .cues
            .get(n)
            .ok_or("Missing skill cue")?;
        let t = if dx.abs() < 2.5 {
            marker.tick
        } else {
            (marker.tick as f64 + dx / self.pitch())
                .round()
                .clamp(0., f64::from(s.duration - 1 - owner.start)) as u32
        };
        let time = owner.start + t;
        let selected = s.actors.len() + 1 + i;
        if marker.tick != t {
            self.script(i, |skill| {
                skill.cues[n].tick = t;
                Ok(())
            })?;
        }
        self.select(selected)?;
        self.marker = self.player.plan.skills[i]
            .script
            .cues
            .iter()
            .position(|m| m.tick == t);
        if dx.abs() < 2.5 {
            self.marker = Some(n);
        }
        self.seek(u64::from(time) + 1)
    }
    pub(super) fn entry(&self, i: usize) -> Option<String> {
        let current = &self.player.plan.scene.casts[i];
        current.event.clone().or_else(|| {
            seq::external_events(&self.player.plan.skills[i].graph)
                .into_iter()
                .next()
        })
    }
    pub fn cycle_event(&mut self) -> Result<()> {
        let i = self.cast().ok_or("Select an effect instance")?;
        let events = seq::external_events(&self.player.plan.skills[i].graph);
        let choice = self.entry(i).ok_or("No external event on this graph")?;
        let j = events
            .iter()
            .position(|v| *v == choice)
            .ok_or("Missing external event")?;
        self.edit("cast-event", &events[(j + 1) % events.len()])
    }
    pub(super) fn local_key(&self, original: &str) -> Result<String> {
        let stem = original.rsplit_once('.').ok_or("Missing extension")?.0;
        (1..=8192)
            .map(|n| format!("{stem}-copy-{n}.xrskill"))
            .find(|candidate| {
                !self.doc.get().skills.contains_key(candidate)
                    && !self.root.join(candidate).exists()
                    && !self.player.plan.users.contains_key(candidate)
                    && self.doc.get().resolve(&self.root, candidate).is_err()
            })
            .ok_or("Unable to name the local skill".into())
    }
    pub fn fork_skill(&mut self) -> Result<()> {
        let i = self.cast().ok_or("Select a shared skill")?;
        let original = self.scene().casts[i].skill.clone();
        let current = &self.player.plan.skills[i];
        let mut copy = current.script.clone();
        if original.ends_with(".xrvfx") {
            copy.graph = original.rsplit('/').next().ok_or("Missing graph")?.into();
        }
        let key = self.local_key(&original)?;
        self.change(|doc| {
            doc.skills.insert(key.clone(), copy);
            doc.scene.casts[i].skill = key;
            Ok(())
        })
    }
    pub fn edit(&mut self, k: &str, value: &str) -> Result<()> {
        if k == "stage-context" {
            return self.choose_by_name(value);
        }
        if k == "stage-private" {
            self.require_owner()?;
            return if value.parse::<bool>().map_err(err)? {
                self.fork_skill()
            } else {
                Ok(())
            };
        }
        self.require_owner()?;
        if k == "stage-template" {
            return self.template(value);
        }
        if k == "stage-filter" {
            self.filter = value.into();
            return Ok(());
        }
        if k == "stage-item" {
            let s = self.scene();
            let i = s
                .actors
                .iter()
                .map(|a| &a.id)
                .chain(s.casts.iter().map(|v| &v.id))
                .position(|id| id == value)
                .ok_or("Unknown actor or skill")?;
            return self.select(i + 1);
        }
        if k == "stage-file" {
            return self.drop_files(&[value.into()], [400., 154.]);
        }
        let actor = self.actor();
        let cast = self.cast();
        if k.starts_with("skill-") {
            let index = cast.ok_or("Select an effect instance")?;
            let selected = self.marker;
            return self.script(index, |s| {
                match k {
                    "skill-cues" => s.cues = parse(value)?,
                    "skill-bindings" => s.bindings = parse(value)?,
                    "skill-parameter" => s.parameters = parse(value)?,
                    "skill-class" => s.class = opt(value),
                    "skill-graph" => s.graph = value.into(),
                    "skill-motion" | "skill-end" | "skill-fade-in" | "skill-fade-out"
                    | "skill-mask" | "skill-priority" => {
                        let Some(seq::Action::Animate(a)) = selected
                            .and_then(|j| s.cues.get_mut(j))
                            .map(|m| &mut m.action)
                        else {
                            return Err("Choose an animation marker".into());
                        };
                        match k {
                            "skill-motion" => a.clip = value.into(),
                            "skill-end" => {
                                a.end =
                                    serde_json::from_value(serde_json::Value::String(value.into()))
                                        .map_err(err)?
                            }
                            "skill-fade-in" => a.fade_in_ms = value.parse().map_err(err)?,
                            "skill-fade-out" => a.fade_out_ms = value.parse().map_err(err)?,
                            "skill-mask" => a.root = opt(value),
                            _ => a.priority = value.parse().map_err(err)?,
                        }
                    }
                    "skill-action" => {
                        let cue = selected
                            .and_then(|j| s.cues.get_mut(j))
                            .ok_or("Select a marker")?;
                        cue.action = parse(value)?;
                    }
                    _ => return Err("Unknown shared skill property".into()),
                }
                Ok(())
            });
        }
        self.change(|doc| {
            let d = &mut doc.scene;
            match k {
                "stage-camera" => d.camera = parse(value)?,
                "stage-path" => d.camera_path = parse(value)?,
                "stage-streaming" => d.streaming = parse(value)?,
                "stage-view" => d.view = parse(value)?,
                "stage-duration" => d.duration = value.parse().map_err(err)?,
                "stage-map" => d.map = opt(value),
                "stage-water" => d.water = parse(value)?,
                "stage-bg" => d.background = opt(value),
                "stage-gravity" => d.gravity = value.parse().map_err(err)?,
                "stage-scale" => d.pixels_per_meter = value.parse().map_err(err)?,
                "stage-ambient" => d.ambient = parse(value)?,
                "stage-casts" => d.casts = parse(value)?,
                "stage-actors" => d.actors = parse(value)?,
                _ if actor.is_some() => {
                    let a = &mut d.actors[actor.ok_or("Select an actor")?];
                    match k {
                        "actor-id" => {
                            for c in &mut d.casts {
                                if c.actor.as_ref() == Some(&a.id) {
                                    c.actor = Some(value.into());
                                }
                            }
                            a.id = value.into();
                        }
                        "actor-at" => a.at = parse(value)?,
                        "actor-scale" => a.scale = parse(value)?,
                        "actor-path" => a.path = parse(value)?,
                        "actor-angle" => a.angle = value.parse::<f32>().map_err(err)?.to_radians(),
                        "actor-atlas" => a.atlas = value.into(),
                        "actor-sequence" => a.sequence = value.into(),
                        "actor-frame" => a.sprite = opt(value),
                        "actor-controller" => a.controller = parse(value)?,
                        "actor-clip" => a.clip = opt(value),
                        "actor-outfit" => a.outfit = opt(value),
                        "actor-layer" => a.plane = value.parse().map_err(err)?,
                        "actor-order" => a.order = value.parse().map_err(err)?,
                        "actor-tint" => a.tint = parse(value)?,
                        "actor-mask" => a.mask = value.parse().map_err(err)?,
                        "actor-cast" => a.cast = value.parse().map_err(err)?,
                        "actor-clip-mask" => a.occlusion = parse(value)?,
                        _ => return Err("Unknown actor property".into()),
                    }
                }
                _ if cast.is_some() => {
                    let c = &mut d.casts[cast.ok_or("Select a skill")?];
                    match k {
                        "cast-id" => c.id = value.into(),
                        "cast-asset" => {
                            c.skill = value.into();
                            c.event = None;
                        }
                        "cast-event" => c.event = opt(value),
                        "cast-layer" => {
                            c.collision_layer = if value.trim().is_empty() {
                                None
                            } else {
                                parse(value)?
                            }
                        }
                        "cast-owner" => c.actor = opt(value),
                        "cast-socket" => c.socket = opt(value),
                        "cast-start" => c.start = value.parse().map_err(err)?,
                        "cast-offset" => c.offset = parse(value)?,
                        "cast-parameters" => c.parameters = parse(value)?,
                        "cast-target" => c.target = parse(value)?,
                        "cast-tint" => c.tint = parse(value)?,
                        "cast-local" => c.local = value.parse().map_err(err)?,
                        "cast-critical" => c.critical = value.parse().map_err(err)?,
                        _ => return Err("Unknown effect instance property".into()),
                    }
                }
                _ => return Err("Unknown stage property".into()),
            }
            Ok(())
        })
    }
}
