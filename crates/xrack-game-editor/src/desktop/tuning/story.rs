//! Author the existing Sequence component. Preview owns a private sequence
//! and facts and advances through the same decision code as a live actor.
use super::{Editor, PluginEvent, Studio, invalid};
use crate::{
    play,
    studio_ui::{StoryBeat, StoryView},
};
use std::io;
use xrack_ecs::Inspection;
use xrack_game::{
    activity::{Beat, Cue, Facts, Sequence},
    map::WorldMap,
};

struct Trial {
    track: Sequence,
    facts: Facts,
}
impl Trial {
    fn next(&mut self) {
        let ticks = u64::from(self.track.remaining) + 1;
        self.track.advance(ticks, &mut self.facts, |_, _| {});
    }
}
pub(super) struct Story {
    actor: u32,
    index: usize,
    insert: Option<i64>,
    trial: Option<Trial>,
}

fn load(map: &WorldMap, id: u32) -> io::Result<Sequence> {
    if !map.objects.iter().any(|p| p.id == id) {
        return Err(invalid("Select a dialogue actor"));
    }
    if !map
        .scene
        .components(id)
        .is_some_and(|c| c.contains_key("Sequence"))
    {
        return Ok(Sequence::default());
    }
    play::read::<Sequence>(map, id, "Sequence")
        .filter(Sequence::valid)
        .ok_or_else(|| invalid("Invalid Sequence component"))
}
fn label(cue: &Cue) -> (i64, String) {
    match cue {
        Cue::Dialogue(line) => (0, line.clone()),
        Cue::Choice { prompt, .. } => (1, prompt.clone()),
        Cue::Award { key, amount } => (2, format!("{key}  {amount:+}")),
        Cue::Wait => (3, "…".into()),
        Cue::Action(id) => (4, id.clone()),
        Cue::Camera(id) => (5, id.clone()),
    }
}
fn number(text: &str) -> io::Result<i64> {
    text.trim()
        .parse()
        .map_err(|_| invalid("Enter a signed whole number"))
}
fn text(value: String, limit: usize) -> io::Result<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > limit || value.chars().any(char::is_control) {
        return Err(invalid(&format!("Enter 1 to {limit} printable characters")));
    }
    Ok(value.to_owned())
}
impl Story {
    pub fn open(map: &WorldMap, id: u32) -> io::Result<Self> {
        let track = load(map, id)?;
        Ok(Self {
            actor: id,
            index: 0,
            insert: track.beats.is_empty().then_some(0),
            trial: None,
        })
    }
    pub fn publish(&self, map: &WorldMap, ui: &mut Studio) -> io::Result<()> {
        let track = load(map, self.actor)?;
        let actor = map
            .objects
            .iter()
            .find(|p| p.id == self.actor)
            .ok_or_else(|| invalid("Missing speaker"))?;
        let reached = track.reachable_beats();
        let mut view = StoryView {
            actor: self.actor.into(),
            name: map.label(actor.id).unwrap_or(&actor.kind).into(),
            index: self.index as i64,
            inserting: self.insert.is_some(),
            current: -1,
            ..Default::default()
        };
        if let Some(test) = &self.trial {
            let s = &test.track;
            view.preview = true;
            view.ended = s.finished();
            view.current = s.cursor.into();
            if let Some((line, a, b)) = s.choice() {
                view.playing = line.into();
                view.yes = a.into();
                view.no = b.into();
            } else if let Some(b) = s.beats.get(s.cursor as usize) {
                view.playing = label(&b.cue).1;
                view.halted = s.remaining == 0;
            }
        }
        view.beats = track
            .beats
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let (kind, label) = label(&b.cue);
                StoryBeat {
                    index: i as i64,
                    kind,
                    label,
                    selected: self.insert.is_none() && i == self.index,
                    reached: reached[i],
                    live: view.current == i as i64,
                    next: if b.next == 0 {
                        i as i64 + 2
                    } else {
                        b.next.into()
                    },
                    other: b.otherwise.into(),
                }
            })
            .collect::<Vec<_>>()
            .into();
        let default = Beat {
            duration: 100,
            ..Beat::default()
        };
        let beat = if let Some(kind) = self.insert {
            view.kind = kind;
            &default
        } else {
            let beat = track
                .beats
                .get(self.index)
                .ok_or_else(|| invalid("Missing beat"))?;
            view.kind = label(&beat.cue).0;
            beat
        };
        let (line, accept, decline, amount) = match &beat.cue {
            Cue::Choice {
                prompt,
                accept,
                decline,
            } => (prompt.clone(), accept.clone(), decline.clone(), 0),
            Cue::Award { key, amount } => (key.clone(), String::new(), String::new(), *amount),
            Cue::Wait => (String::new(), String::new(), String::new(), 1),
            cue => (label(cue).1, String::new(), String::new(), 0),
        };
        ui.set_story_line(line);
        ui.set_story_accept(accept);
        ui.set_story_decline(decline);
        ui.set_story_amount(amount.to_string());
        ui.set_story_threshold(beat.minimum.to_string());
        ui.set_story_gate(beat.condition.clone());
        ui.set_story_delay(beat.duration.into());
        ui.set_story_jump(beat.next.into());
        ui.set_story_alternate(beat.otherwise.into());
        ui.set_story(view);
        ui.set_story_open(true);
        Ok(())
    }
    fn change(&self, track: &Sequence, ui: &Studio, remove: bool) -> io::Result<Sequence> {
        let i = self.index;
        if remove {
            if self.insert.is_some() {
                return Err(invalid("Select a saved beat"));
            }
            return track.edited(i..i + 1, vec![]).map_err(invalid);
        }
        let kind = self
            .insert
            .or_else(|| track.beats.get(i).map(|b| label(&b.cue).0))
            .ok_or_else(|| invalid("Select a cue"))?;
        let line = ui.get_story_line();
        let cue = match kind {
            0 => Cue::Dialogue(text(line, 160)?),
            1 => {
                let prompt = text(line, 160)?;
                let accept = text(ui.get_story_accept(), 36)?;
                let decline = text(ui.get_story_decline(), 36)?;
                if self.insert.is_some() {
                    return track.branch(i, prompt, accept, decline).map_err(invalid);
                }
                Cue::Choice {
                    prompt,
                    accept,
                    decline,
                }
            }
            2 => Cue::Award {
                key: text(line, 64)?,
                amount: number(&ui.get_story_amount())?,
            },
            3 => Cue::Wait,
            4 => Cue::Action(text(line, 128)?),
            5 => Cue::Camera(text(line, 128)?),
            _ => return Err(invalid("Unsupported cue")),
        };
        let gate = ui.get_story_gate();
        let condition = if kind == 1 || gate.trim().is_empty() {
            String::new()
        } else {
            text(gate, 64)?
        };
        let delay = ui.get_story_delay();
        if !(0..=360000).contains(&delay) || (kind == 0 && delay == 0) {
            return Err(invalid(
                "Dialogue duration must be positive and at most 360000 ticks",
            ));
        }
        let minimum = if condition.is_empty() {
            0
        } else {
            number(&ui.get_story_threshold())?
        };
        let jump = |value: i64| u32::try_from(value).map_err(|_| invalid("Invalid destination"));
        let beat = Beat {
            cue,
            minimum,
            otherwise: if kind != 1 && condition.is_empty() {
                0
            } else {
                jump(ui.get_story_alternate())?
            },
            next: jump(ui.get_story_jump())?,
            duration: if kind == 1 { 0 } else { delay as u32 },
            condition,
        };
        track
            .edited(i..i + usize::from(self.insert.is_none()), vec![beat])
            .map_err(invalid)
    }
    pub fn action(
        &mut self,
        editor: &mut Editor,
        ui: &mut Studio,
        verb: &str,
        k: i64,
    ) -> io::Result<()> {
        let map = editor.doc.current();
        let track = load(map, self.actor)?;
        match verb {
            "actor" => {
                let i = map
                    .objects
                    .iter()
                    .position(|p| p.id == self.actor)
                    .ok_or_else(|| invalid("Missing speaker"))?;
                let to = (i as i64 + k.signum()).rem_euclid(map.objects.len() as i64) as usize;
                *self = Self::open(map, map.objects[to].id)?;
            }
            "preview" => {
                if self.trial.take().is_none() {
                    if track.beats.is_empty() {
                        return Err(invalid("Save at least one beat"));
                    }
                    let mut test = Trial {
                        track: Sequence {
                            beats: track.beats,
                            ..Default::default()
                        },
                        facts: Default::default(),
                    };
                    test.next();
                    self.trial = Some(test);
                }
            }
            "yes" | "no" | "advance" => {
                let test = self
                    .trial
                    .as_mut()
                    .ok_or_else(|| invalid("Start a story preview"))?;
                if test.track.finished()
                    || i64::from(test.track.cursor) != k
                    || (verb == "advance") == test.track.awaiting_choice
                {
                    return Err(invalid("Preview already changed"));
                }
                if verb != "advance" {
                    test.track
                        .choose(k as u32, verb == "yes")
                        .map_err(invalid)?;
                }
                test.next();
            }
            "pick" if (k as usize) < track.beats.len() => {
                self.index = k as usize;
                self.insert = None;
                self.trial = None;
            }
            "add" if (0..=3).contains(&k) && self.trial.is_none() => {
                if self.insert.is_none() {
                    self.index += 1;
                }
                self.insert = Some(k);
            }
            "apply" | "remove" if self.trial.is_none() => {
                let next = self.change(&track, ui, verb == "remove")?;
                let profile = editor.inspector.profile();
                let changed = editor.doc.transaction("Edit dialogue flow", |map| {
                    let mut data = map
                        .scene
                        .components(self.actor)
                        .cloned()
                        .unwrap_or_default();
                    if next.beats.is_empty() {
                        data.remove("Sequence");
                    } else {
                        data.insert("Sequence".into(), Inspection::collect(&next).stored);
                    }
                    map.set_components(self.actor, data)?;
                    map.validate_components(profile)?;
                    profile.start(map, Default::default())?;
                    Ok::<_, io::Error>(())
                })?;
                self.insert = next.beats.is_empty().then_some(0);
                self.index = self.index.min(next.beats.len().saturating_sub(1));
                if changed {
                    editor.plugin_event(PluginEvent::SceneChanged);
                    editor.draw(ui, false);
                }
            }
            _ => return Err(invalid("Choose a valid story action")),
        }
        self.publish(editor.doc.current(), ui)
    }
}
