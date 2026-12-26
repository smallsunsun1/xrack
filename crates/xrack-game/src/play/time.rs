//! Host pulses are independent of the authoritative fixed-step counter.
//! Zero-rate worlds still present the HUD and optionally a film or dialogue.
use super::*;
use crate::{GameError, GameSession, GameplayCommand};
use serde::{Deserialize, Serialize};

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneTime {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) clocks: BTreeMap<u32, (u64, u8)>,
    extra: u64,
    pending: Vec<(u32, i32)>,
}
impl SceneTime {
    pub(crate) fn empty(&self) -> bool {
        self.extra == 0 && self.pending.is_empty() && self.clocks.is_empty()
    }
    pub fn film_tick(&self, world: u64) -> u64 {
        world.saturating_add(self.extra)
    }
    pub(super) fn validate(&self, map: &WorldMap) -> io::Result<()> {
        if self
            .clocks
            .iter()
            .any(|(id, (_, phase))| *phase >= 100 || !map.objects.iter().any(|p| p.id == *id))
        {
            return Err(invalid("Invalid time domain checkpoint"));
        }
        if self.pending.len() > 4096
            || self
                .pending
                .iter()
                .any(|(id, _)| !map.objects.iter().any(|p| p.id == *id))
        {
            return Err(invalid("Invalid paused scene events"));
        }
        Ok(())
    }
    pub(super) fn advance(
        &mut self,
        w: &mut World,
        map: &WorldMap,
        pulses: u16,
        film: bool,
        dialogue: bool,
    ) -> io::Result<()> {
        let clock = w
            .resource::<FixedTime>()
            .copied()
            .ok_or_else(|| invalid("Missing scene clock"))?;
        if film
            && let Some(track) = &map.scene.cinematic
            && track.autoplay
        {
            let mut pending = vec![];
            let mut at = clock;
            at.tick = self.film_tick(clock.tick);
            for _ in 0..pulses {
                let prev = at.elapsed_ms();
                at.tick = at
                    .tick
                    .checked_add(1)
                    .ok_or_else(|| invalid("Film time overflow"))?;
                pending.extend(track.cues_between(Some(prev), at.elapsed_ms())?);
                if pending.len() + self.pending.len() > 4096 {
                    return Err(invalid("Too many deferred film events"));
                }
            }
            self.extra = self
                .extra
                .checked_add(u64::from(pulses))
                .ok_or_else(|| invalid("Film clock overflow"))?;
            self.pending.extend(pending);
        }
        if dialogue {
            let mut facts = w.resource::<Facts>().cloned().unwrap_or_default();
            for (_, seq) in w.query_mut::<Sequence>() {
                seq.advance_dialogue(pulses.into(), &mut facts, |_, _| {});
            }
        }
        Ok(())
    }
    pub(super) fn deliver(&mut self, w: &mut World, layer: &ObjectLayer) {
        for (id, code) in self.pending.drain(..) {
            // Global presentation pulses must not replay a local cue on resume.
            if let Some(e) = layer
                .entity(id)
                .filter(|&e| w.contains(e) && !w.has::<LocalStep>(e))
            {
                w.send(SceneCue(e, code));
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pacing {
    rate: u8,
    phase: u8,
    hold: u32,
    film: bool,
    dialogue: bool,
}
impl Default for Pacing {
    fn default() -> Self {
        Self {
            rate: 100,
            phase: 0,
            hold: 0,
            film: false,
            dialogue: false,
        }
    }
}
impl Pacing {
    pub fn new(percent: u8, hold: u32, film: bool, dialogue: bool) -> io::Result<Self> {
        if percent > 100 {
            return Err(invalid("Simulation rate must be 0 to 100 percent"));
        }
        Ok(Self {
            rate: percent,
            phase: 0,
            hold,
            film,
            dialogue,
        })
    }
    pub fn frozen(self) -> bool {
        self.rate == 0 || self.hold > 0
    }
    fn advances(&mut self) -> bool {
        if self.hold > 0 {
            self.hold -= 1;
            return false;
        }
        let n = self.phase + self.rate;
        self.phase = n % 100;
        n >= 100
    }
}

/// Hard pause and explicit debugger steps retain their GameSession semantics.
/// Real-time players call pulse at the fixed rate and draw even on a skipped step.
pub trait Realtime: GameSession + SceneHost {
    fn interlude(&mut self, command: GameplayCommand) -> io::Result<()>;
    fn replaying(&self) -> bool;
    fn pace(&mut self, pace: Pacing) {
        let access = self.access();
        if pace.frozen() || access.systems.pacing.frozen() {
            replay::release_inputs(&mut access.app.world);
        }
        access.systems.pacing = pace;
    }
    fn pulse(&mut self) -> Result<bool, GameError>
    where
        Self: Sized,
    {
        if self.is_paused() {
            return Ok(false);
        }
        if !self.replaying() {
            let access = self.access();
            let pace = &mut access.systems.pacing;
            let frozen = pace.frozen();
            let run = pace.advances();
            if frozen {
                replay::release_inputs(&mut access.app.world);
            }
            if !run {
                let (film, dialogue) = (pace.film, pace.dialogue);
                if film || dialogue {
                    self.interlude(GameplayCommand::Interlude {
                        pulses: 1,
                        film,
                        dialogue,
                    })
                    .map_err(|e| GameError::Host(e.to_string()))?;
                }
                return Ok(false);
            }
        }
        self.step_checked()?;
        Ok(true)
    }
}
impl Realtime for SceneWorld {
    fn interlude(&mut self, command: GameplayCommand) -> io::Result<()> {
        self.issue(&command)
    }
    fn replaying(&self) -> bool {
        self.is_replaying()
    }
}
