//! Input recording uses the same run-length service as GameReplay in .xr.
//! Bind by action name at load so key rebinding and row order are portable.
use super::{GameInputFrame, InputActions, Live, Vector3D};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, io};
use xrack_runtime::{
    native::replay::GameReplay,
    world::{GameReplayRun, InputControl, ReplayOp},
};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
struct Run {
    ticks: u32,
    held: i64,
    pressed: i64,
    released: i64,
    // Match SceneSave poses. Decimal JSON decoding can change the last
    // bit, eventually changing a collision or a recorded actor check.
    movement_bits: [u64; 2],
    look_bits: [u64; 2],
}

impl Run {
    fn frame(&self) -> GameInputFrame {
        GameInputFrame {
            movement: Vector3D::new(
                f64::from_bits(self.movement_bits[0]),
                0.,
                f64::from_bits(self.movement_bits[1]),
            ),
            look: Vector3D::new(
                f64::from_bits(self.look_bits[0]),
                f64::from_bits(self.look_bits[1]),
                0.,
            ),
            held: self.held,
            pressed: self.pressed,
            released: self.released,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct InputRecording {
    version: u8,
    rate: u16,
    names: Vec<String>,
    runs: Vec<Run>,
    #[serde(skip)]
    ends: std::sync::OnceLock<Vec<u32>>,
}

pub struct InputRecorder {
    rate: u16,
    names: Vec<String>,
    service: GameReplay,
}

pub struct InputPlayback {
    rate: u16,
    names: Vec<String>,
    service: GameReplay,
}

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}
fn request(op: ReplayOp, rate: u16) -> InputControl {
    InputControl {
        op,
        rate: rate.into(),
        capacity: InputRecording::MAX_TICKS.into(),
        ..Default::default()
    }
}
fn names(input: &InputActions) -> io::Result<Vec<String>> {
    input.validate().map_err(invalid)?;
    if input.bindings.is_empty() {
        return Err(invalid("Bind at least one action before recording"));
    }
    Ok(input.bindings.iter().map(|b| b.name.clone()).collect())
}
fn matches(input: &InputActions, keys: &[String]) -> bool {
    input.bindings.len() == keys.len() && input.bindings.iter().zip(keys).all(|(b, n)| b.name == *n)
}

impl InputRecorder {
    pub fn new(input: &InputActions, rate: u16) -> io::Result<Self> {
        if !(1..=1000).contains(&rate) {
            return Err(invalid("Invalid input sample rate"));
        }
        let names = names(input)?;
        let mut service = GameReplay::default();
        service.apply(request(ReplayOp::Record, rate));
        Ok(Self {
            rate,
            names,
            service,
        })
    }
    pub fn ticks(&self) -> u32 {
        self.service.status().ticks as u32
    }
    pub fn run_count(&self) -> usize {
        self.service.status().runs as usize
    }
    /// Append exactly one already consumed input frame.
    pub fn push(&mut self, input: &InputActions) -> io::Result<()> {
        if !matches(input, &self.names) {
            return Err(invalid("Action order changed during recording"));
        }
        if self.ticks() >= InputRecording::MAX_TICKS {
            return Err(invalid("Recording is full"));
        }
        let mut next = request(ReplayOp::Next, self.rate);
        next.input = input.frame();
        if !self.service.apply(next).ok {
            return Err(invalid("Could not record input"));
        }
        Ok(())
    }
    pub fn snapshot(&self) -> io::Result<InputRecording> {
        let recording = InputRecording {
            version: 1,
            ends: Default::default(),
            rate: self.rate,
            names: self.names.clone(),
            runs: self
                .service
                .snapshot()
                .into_iter()
                .map(|run| {
                    let f = run.input;
                    Run {
                        ticks: run.ticks as u32,
                        held: f.held,
                        pressed: f.pressed,
                        released: f.released,
                        movement_bits: [f.movement.x, f.movement.z].map(f64::to_bits),
                        look_bits: [f.look.x, f.look.y].map(f64::to_bits),
                    }
                })
                .collect(),
        };
        recording.validate()?;
        Ok(recording)
    }
}

impl InputRecording {
    pub const MAX_TICKS: u32 = 36_000;
    pub const MAX_BYTES: usize = 8 * 1024 * 1024;

    pub fn rate(&self) -> u16 {
        self.rate
    }
    pub fn ticks(&self) -> u32 {
        self.runs
            .iter()
            .fold(0_u32, |n, r| n.saturating_add(r.ticks))
    }
    pub fn run_count(&self) -> usize {
        self.runs.len()
    }
    pub fn names(&self) -> &[String] {
        &self.names
    }
    /// Inspect a completed step using the recording's original action order.
    /// An index is built lazily for scrubbing. Ordinary playback needs none.
    pub fn frame_at(&self, tick: u32) -> Option<GameInputFrame> {
        if tick == 0 {
            return None;
        }
        let ends = self.ends.get_or_init(|| {
            let mut sum = 0u32;
            self.runs
                .iter()
                .map(|r| {
                    sum = sum.saturating_add(r.ticks);
                    sum
                })
                .collect()
        });
        self.runs
            .get(ends.partition_point(|end| *end < tick))
            .map(Run::frame)
    }
    /// First affected simulation steps, starting at one. The end of a
    /// one-step press pulse is not an edit point if the button stays down.
    /// Read the compressed runs directly, even for a long stationary take.
    pub fn change_ticks(&self) -> impl Iterator<Item = u32> + '_ {
        let mut next = 1u32;
        let mut prior = (0, [0; 2], [0; 2]);
        self.runs.iter().filter_map(move |run| {
            let tick = next;
            next = next.saturating_add(run.ticks);
            let state = (run.held, run.movement_bits, run.look_bits);
            let changed = run.pressed != 0 || run.released != 0 || state != prior;
            prior = state;
            changed.then_some(tick)
        })
    }
    pub fn validate(&self) -> io::Result<()> {
        if self.version != 1
            || !(1..=1000).contains(&self.rate)
            || !(1..=Self::MAX_TICKS).contains(&self.ticks())
            || !(1..=InputActions::MAX_ACTIONS).contains(&self.names.len())
        {
            return Err(invalid(
                "Expected a version 1 action recording with 1 to 36000 steps",
            ));
        }
        let mut unique = BTreeSet::new();
        for n in &self.names {
            if n.trim() != n
                || n.is_empty()
                || n.chars().count() > 64
                || n.chars().any(char::is_control)
                || !unique.insert(n)
            {
                return Err(invalid("Invalid recorded action name"));
            }
        }
        let available = (1u64 << self.names.len()) - 1;
        let valid_axis = |v: [u64; 2]| {
            let [x, y] = v.map(f64::from_bits);
            x.hypot(y) <= 1. + 1e-12
        };
        for run in &self.runs {
            if run.ticks == 0
                || (run.held | run.pressed | run.released) as u64 > available
                || !valid_axis(run.movement_bits)
                || !valid_axis(run.look_bits)
            {
                return Err(invalid("Invalid recorded input sample"));
            }
        }
        Ok(())
    }
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        self.validate()?;
        let bytes = serde_json::to_vec(self)?;
        if bytes.len() > Self::MAX_BYTES {
            return Err(invalid("Input recording exceeds 8 MiB"));
        }
        Ok(bytes)
    }
    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > Self::MAX_BYTES {
            return Err(invalid("Input recording exceeds 8 MiB"));
        }
        let recording: Self = serde_json::from_slice(bytes)?;
        recording.validate()?;
        Ok(recording)
    }
    /// Resolve every recorded action before starting the clock. Additional
    /// actions in the destination stay idle for the duration of playback.
    pub fn playback(&self, target: &InputActions, rate: u16) -> io::Result<InputPlayback> {
        self.validate()?;
        if rate != self.rate {
            return Err(invalid("Input rate differs from the simulation clock"));
        }
        let names = names(target)?;
        let map = self
            .names
            .iter()
            .map(|name| {
                target
                    .index(name)
                    .map(|slot| 1i64 << slot)
                    .ok_or_else(|| invalid(&format!("Missing recorded action {name}")))
            })
            .collect::<io::Result<Vec<i64>>>()?;
        let remap = |mask: i64| {
            let mut bits = mask;
            let mut out = 0;
            while bits != 0 {
                out |= map[bits.trailing_zeros() as usize];
                bits &= bits - 1;
            }
            out
        };
        let mut service = GameReplay::default();
        let mut load = request(ReplayOp::Load, rate);
        load.recorded_rate = rate.into();
        load.tape = self
            .runs
            .iter()
            .map(|run| GameReplayRun {
                ticks: run.ticks.into(),
                input: GameInputFrame {
                    held: remap(run.held),
                    pressed: remap(run.pressed),
                    released: remap(run.released),
                    ..run.frame()
                },
            })
            .collect();
        if !service.apply(load).ok || !service.apply(request(ReplayOp::Play, rate)).ok {
            return Err(invalid("Could not load recorded actions"));
        }
        Ok(InputPlayback {
            rate,
            names,
            service,
        })
    }
}

impl InputPlayback {
    /// Branch after consuming the last queued step. The prefix uses the
    /// destination actor's remapped action order, even after rebinding.
    pub fn fork_recording(&self, target: &InputActions) -> io::Result<InputRecorder> {
        if !matches(target, &self.names)
            || target.live.as_ref().is_some_and(|s| s.recorded.is_some())
        {
            return Err(invalid(
                "Consume queued input before branching with the same action map",
            ));
        }
        let service = self
            .service
            .fork_recording()
            .ok_or_else(|| invalid("Select an active replay step before branching"))?;
        Ok(InputRecorder {
            rate: self.rate,
            names: self.names.clone(),
            service,
        })
    }
    pub fn cursor(&self) -> u32 {
        self.service.status().cursor as u32
    }
    pub fn finished(&self) -> bool {
        self.service.status().cursor == self.service.status().ticks
    }
    /// Queue the next exact mixed frame before the fixed step. Physical
    /// sources do not modify that frame, even if an event arrives later.
    pub fn queue(&mut self, target: &mut InputActions) -> io::Result<()> {
        if !matches(target, &self.names) {
            return Err(invalid("Action order changed during playback"));
        }
        if target.live.as_ref().is_some_and(|v| v.recorded.is_some()) {
            return Err(invalid(
                "The previous playback sample has not been consumed",
            ));
        }
        let result = self.service.apply(request(ReplayOp::Next, self.rate));
        if !result.ok || !result.sample.available {
            return Err(invalid("End of input recording"));
        }
        let state = target.live.get_or_insert_with(Default::default);
        let sampled = std::mem::take(&mut state.sampled);
        **state = Live {
            recorded: Some(result.sample.input),
            dirty: true,
            sampled,
            ..Default::default()
        };
        Ok(())
    }
}
