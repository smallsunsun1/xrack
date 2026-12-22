//! Reflected per-actor playback state, including phase for save and restore.
use super::{FrameKey, Grid, SpriteMarker, Strip};
use crate::partition::{PersistentId, SimStep};
use xrack_ecs::{AssetRef, Component, Entity, Reflect, World};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
pub enum Playback {
    #[default]
    #[inspect(name = "loop", label = "Loop")]
    Loop,
    #[inspect(name = "once", label = "Once")]
    Once,
    #[inspect(name = "ping-pong", label = "Ping pong")]
    PingPong,
}

#[derive(Clone, Debug, PartialEq, Eq, Component, Reflect)]
pub struct Flipbook {
    pub image: AssetRef,
    pub grid: Grid,
    pub clip: Strip,
    pub mode: Playback,
    pub clips: Vec<SpriteClip>,
    /// Empty selects the base strip.
    pub active: String,
    /// Follow the existing Animator's named pose transitions.
    pub follow_pose: bool,
    #[inspect(label = "Width cm", min = 1, max = 10000)]
    pub width_cm: u16,
    #[inspect(label = "Anchor Y %", min = 0, max = 100)]
    pub anchor_y: u8,
    pub layer: i16,
    pub mirror: bool,
    pub playing: bool,
    pub elapsed: u64,
    /// Signed playback rate. Zero holds the current frame.
    #[inspect(label="Playback %",min=-1600,max=1600)]
    pub speed: i16,
    #[inspect(min = 0, max = 99)]
    pub subtick: u8,
    /// The initial frame is observable on the first running tick, including
    /// after a restart. This flag is checkpointed with the playback cursor.
    pub pending_start: bool,
    pub completed: bool,
}
impl Default for Flipbook {
    fn default() -> Self {
        Self {
            image: Default::default(),
            grid: Default::default(),
            clip: Default::default(),
            mode: Default::default(),
            clips: vec![],
            active: String::new(),
            follow_pose: false,
            width_cm: 100,
            anchor_y: 50,
            layer: 0,
            mirror: false,
            playing: true,
            elapsed: 0,
            speed: 100,
            subtick: 0,
            pending_start: true,
            completed: false,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Reflect)]
pub struct SpriteClip {
    pub name: String,
    pub strip: Strip,
    pub mode: Playback,
    pub keys: Vec<FrameKey>,
}
impl SpriteClip {
    fn validate(&self, grid: Grid) -> std::io::Result<()> {
        if self.name.is_empty()
            || self.name.len() > 64
            || self.name.trim() != self.name
            || self.name.chars().any(char::is_control)
        {
            return Err(super::invalid("Expected a clip name of 1 to 64 bytes"));
        }
        self.strip.validate(grid)?;
        self.validate_keys(grid)
    }
}
impl Flipbook {
    pub const MAX_CLIPS: usize = 32;
    pub fn validate(&self) -> std::io::Result<()> {
        self.clip.validate(self.grid)?;
        if !(-1600..=1600).contains(&self.speed) || self.subtick >= 100 {
            return Err(super::invalid(
                "Invalid sprite playback rate or fractional position",
            ));
        }
        if self.clips.len() > Self::MAX_CLIPS {
            return Err(super::invalid("Too many sprite clips"));
        }
        let mut names = std::collections::BTreeSet::new();
        for clip in &self.clips {
            clip.validate(self.grid)?;
            if !names.insert(clip.name.as_str()) {
                return Err(super::invalid("Duplicate sprite clip"));
            }
        }
        if !self.active.is_empty() && !names.contains(self.active.as_str()) {
            return Err(super::invalid("Unknown active sprite clip"));
        }
        Ok(())
    }
    pub fn named(&self, name: &str) -> Option<&SpriteClip> {
        self.clips.iter().find(|c| c.name == name)
    }
    /// The unnamed strip and its mode stay intact while a named clip plays.
    pub fn current(&self) -> (Strip, Playback) {
        let base = (self.clip, self.mode);
        if self.active.is_empty() {
            base
        } else {
            self.named(&self.active).map_or(base, |c| (c.strip, c.mode))
        }
    }
    /// Repeated locomotion decisions should not rewind the same animation.
    /// An explicit restart also replays a completed one-shot.
    pub fn play_clip(&mut self, name: &str, restart: bool) -> std::io::Result<bool> {
        if name.is_empty() {
            self.clip.validate(self.grid)?;
        } else {
            self.named(name)
                .ok_or_else(|| super::invalid("Unknown sprite clip"))?
                .validate(self.grid)?;
        }
        if !restart && self.active == name {
            return Ok(false);
        }
        self.active.clear();
        self.active.push_str(name);
        self.rewind();
        self.playing = true;
        Ok(true)
    }
    /// Install or rename a clip without leaving a dangling active name.
    /// Validate the replacement and any edited grid before publication.
    pub fn define(&mut self, previous: Option<&str>, value: SpriteClip) -> std::io::Result<()> {
        let mut next = self.clone();
        match previous {
            None => next.clips.push(value),
            Some(old) => {
                let item = next
                    .clips
                    .iter_mut()
                    .find(|c| c.name == old)
                    .ok_or_else(|| super::invalid("Unknown sprite clip"))?;
                let active = old == next.active;
                let reset = active
                    && (item.strip != value.strip
                        || item.mode != value.mode
                        || item.keys != value.keys);
                if active {
                    next.active.clone_from(&value.name);
                }
                *item = value;
                if reset {
                    next.rewind();
                }
            }
        }
        next.validate()?;
        *self = next;
        Ok(())
    }
    pub fn remove_clip(&mut self, name: &str) -> std::io::Result<()> {
        let Some(i) = self.clips.iter().position(|c| c.name == name) else {
            return Err(super::invalid("Unknown sprite clip"));
        };
        if self.active == name {
            self.play_clip("", true)?;
        }
        self.clips.remove(i);
        Ok(())
    }
}

impl Flipbook {
    pub fn play(&mut self, clip: Strip, mode: Playback) -> std::io::Result<()> {
        clip.validate(self.grid)?;
        self.active.clear();
        self.clip = clip;
        self.mode = mode;
        self.rewind();
        self.playing = true;
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpriteFinished {
    pub actor: Entity,
    pub frame: u16,
    pub clip: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpriteLooped {
    pub actor: Entity,
    pub clip: String,
    pub cycles: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpriteFrameChanged {
    pub actor: Entity,
    pub frame: u16,
}
pub(crate) fn advance_sprites(world: &mut World, tick: u64) {
    let mut order = world
        .ordered::<Flipbook>()
        .filter_map(|(e, s)| {
            if !s.playing || (s.active.is_empty() && s.clip.frames == 1 && s.mode != Playback::Once)
            {
                return None;
            }
            let id = world.get::<PersistentId>(e).copied();
            let dt = if id.is_some() {
                world.get::<SimStep>(e).filter(|s| s.tick == tick)?.elapsed
            } else {
                1
            };
            Some((id, e, dt))
        })
        .collect::<Vec<_>>();
    order.sort_by_key(|v| v.0);
    for (_, actor, dt) in order {
        let Some(s) = world.get_mut::<Flipbook>(actor) else {
            continue;
        };
        let (strip, _) = s.current();
        if strip.validate(s.grid).is_err() {
            continue;
        }
        let prior = s.frame();
        let mut markers = Vec::new();
        let (finished, cycles) = s.advance_with_markers(dt, |clip, key, count| {
            markers.push(SpriteMarker {
                actor,
                clip: clip.to_owned(),
                frame: key.index,
                name: key.marker.clone(),
                count,
            });
        });
        let frame = s.frame();
        let name = (finished || cycles > 0).then(|| s.active.clone());
        for marker in markers {
            world.send(marker);
        }
        if prior != frame {
            world.send(SpriteFrameChanged { actor, frame });
        }
        if let Some(clip) = name {
            if finished {
                world.send(SpriteFinished { actor, frame, clip });
            } else {
                world.send(SpriteLooped {
                    actor,
                    clip,
                    cycles,
                });
            }
        }
    }
}
