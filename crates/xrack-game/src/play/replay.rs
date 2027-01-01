//! Local Play captures resolved action frames and accepted gameplay commands.
//! The authored level, transient device IDs and save files stay outside the tape.
use super::differences::{Recorder, Trace};
pub use super::replay_check::fingerprint;
use super::{ObjectLayer, Placement, World, invalid};
use crate::activity::{InputActions, InputPlayback, InputRecorder, InputRecording};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};

const RATE: u16 = super::TICKS_PER_SECOND as u16;
const MAX_ORDERS: usize = 36_000;
pub const MAX_BYTES: usize = 8 << 20;
// Bound aggregate live memory even for scenes with many local inputs.
const MAX_RUNS: usize = MAX_BYTES / std::mem::size_of::<xrack_runtime::world::GameReplayRun>();

fn valid_scene(scene: &str) -> bool {
    !scene.is_empty() && scene.len() <= 255 && !scene.contains(['/', '\\', '\0'])
}

use crate::GameplayCommand;
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Command {
    tick: u32,
    order: GameplayCommand,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Channel {
    actor: u32,
    input: InputRecording,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionTape {
    mode: ReplayMode,
    format: u8,
    scene: String,
    ticks: u32,
    channels: Vec<Channel>,
    orders: Vec<Command>,
    checks: Vec<u64>,
    #[serde(default, skip_serializing_if = "Trace::empty")]
    diagnostics: Trace,
    #[serde(skip)]
    changes: std::sync::OnceLock<Vec<u32>>,
}

/// Input replays permit gameplay changes. Strict also checks every saved
/// component and registered resource, trading speed for coverage.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReplayMode {
    Input,
    #[default]
    Gameplay,
    Strict,
}

impl ActionTape {
    pub const FORMAT: u8 = 3;
    pub fn mode(&self) -> ReplayMode {
        self.mode
    }
    pub fn scene(&self) -> &str {
        &self.scene
    }
    pub fn ticks(&self) -> u32 {
        self.ticks
    }
    pub fn diagnostic_ticks(&self) -> u32 {
        self.diagnostics.coverage()
    }
    pub fn commands(&self) -> usize {
        self.orders.len()
    }
    pub fn actors(&self) -> impl Iterator<Item = u32> + '_ {
        self.channels.iter().map(|c| c.actor)
    }
    pub fn input(&self, actor: u32) -> Option<&InputRecording> {
        self.channels
            .iter()
            .find(|c| c.actor == actor)
            .map(|c| &c.input)
    }
    /// Simulation steps affected by new inputs or commands. A command issued
    /// at the boundary following step N first affects the result of step N+1.
    pub fn change_ticks(&self) -> &[u32] {
        self.changes.get_or_init(|| {
            let mut ticks: Vec<_> = self
                .channels
                .iter()
                .flat_map(|c| c.input.change_ticks())
                .chain(self.orders.iter().map(|event| event.tick + 1))
                .collect();
            ticks.sort_unstable();
            ticks.dedup();
            ticks
        })
    }
    fn validate(&self) -> io::Result<()> {
        if self.format != Self::FORMAT
            || !valid_scene(&self.scene)
            || !(1..=InputRecording::MAX_TICKS).contains(&self.ticks)
            || self.checks.len() != self.ticks as usize
            || !self.diagnostics.valid(self.ticks)
            || self.channels.is_empty()
            || self.orders.len() > MAX_ORDERS
        {
            return Err(invalid("Invalid action replay header or duration"));
        }
        let mut ids = BTreeSet::new();
        for c in &self.channels {
            c.input.validate()?;
            if c.actor == 0
                || !ids.insert(c.actor)
                || c.input.rate() != RATE
                || c.input.ticks() != self.ticks
            {
                return Err(invalid("Invalid replay actor or input duration"));
            }
        }
        let mut boundary = 0;
        for entry in &self.orders {
            if entry.tick < boundary || entry.tick >= self.ticks {
                return Err(invalid("Gameplay commands must be in simulation order"));
            }
            boundary = entry.tick;
            entry.order.validate()?;
        }
        Ok(())
    }
    pub fn decode(data: &[u8]) -> io::Result<Self> {
        if data.len() > MAX_BYTES {
            return Err(invalid("Replay file exceeds 8 MiB"));
        }
        let tape: Self = serde_json::from_slice(data)?;
        tape.validate()?;
        Ok(tape)
    }
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        self.validate()?;
        let bytes = serde_json::to_vec(self)?;
        if bytes.len() > MAX_BYTES {
            return Err(invalid("Replay file exceeds 8 MiB"));
        }
        Ok(bytes)
    }
}
#[derive(Default)]
pub struct Trial {
    recording: Option<Recording>,
    playback: Option<Playing>,
    saved: Option<Arc<ActionTape>>,
}
struct Recording {
    mode: ReplayMode,
    scene: String,
    actors: BTreeMap<u32, InputRecorder>,
    orders: Vec<Command>,
    checks: Vec<u64>,
    overflow: bool,
    diagnostics: Recorder,
}
struct Playing {
    actors: BTreeMap<u32, InputPlayback>,
    next_order: usize,
}

impl Trial {
    pub fn order(&mut self, order: GameplayCommand) {
        if let Some(r) = &mut self.recording {
            // A long slow-motion interval should consume one order per
            // contiguous group of at most 600 presentation pulses.
            if let GameplayCommand::Interlude {
                pulses,
                film,
                dialogue,
            } = &order
                && let Some(Command {
                    tick,
                    order:
                        GameplayCommand::Interlude {
                            pulses: prior,
                            film: f,
                            dialogue: d,
                        },
                }) = r.orders.last_mut()
                && *tick == r.checks.len() as u32
                && *f == *film
                && *d == *dialogue
                && *prior <= 600u16.saturating_sub(*pulses)
            {
                *prior += *pulses;
                return;
            }
            if r.orders.len() == MAX_ORDERS {
                r.overflow = true;
                return;
            }
            r.orders.push(Command {
                tick: r.checks.len() as u32,
                order,
            });
        }
    }
}

impl Trial {
    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }
    pub fn is_replaying(&self) -> bool {
        self.playback.is_some()
    }
    pub fn recorded_actions(&self) -> Option<Arc<ActionTape>> {
        self.saved.clone()
    }
    pub fn control_actors(world: &World) -> Vec<u32> {
        let mut ids = world
            .join::<InputActions, Placement>()
            .filter_map(|(_, table, p)| (!table.bindings().is_empty()).then_some(p.id))
            .collect::<Vec<_>>();
        ids.sort_unstable();
        ids
    }
    fn controls<'a>(
        world: &'a World,
        layer: &ObjectLayer,
        key: u32,
    ) -> io::Result<&'a InputActions> {
        layer
            .entity(key)
            .and_then(|id| world.get::<InputActions>(id))
            .ok_or_else(|| invalid("Recorded input actor is unavailable"))
    }
    pub fn record_actions_with_mode(
        &mut self,
        world: &mut World,
        layer: &ObjectLayer,
        tick: u64,
        scene: &str,
        mode: ReplayMode,
    ) -> io::Result<()> {
        crate::app::check_committed_world(world)?;
        if !valid_scene(scene) {
            return Err(invalid("Invalid scene name for action recording"));
        }
        if tick != 0 || self.is_recording() || self.is_replaying() {
            return Err(invalid("Start recording at the beginning of the scene"));
        }
        let ids = Self::control_actors(world);
        if ids.len() > MAX_RUNS {
            return Err(invalid("Too many action channels for a replay"));
        }
        let actors = ids
            .into_iter()
            .map(|key| {
                Ok((
                    key,
                    InputRecorder::new(Self::controls(world, layer, key)?, RATE)?,
                ))
            })
            .collect::<io::Result<BTreeMap<_, _>>>()?;
        if actors.is_empty() {
            return Err(invalid("Attach input actions before recording"));
        }
        release_inputs(world);
        *self = Trial {
            recording: Some(Recording {
                mode,
                scene: scene.into(),
                actors,
                orders: vec![],
                checks: vec![],
                overflow: false,
                diagnostics: Recorder::default(),
            }),
            ..Default::default()
        };
        Ok(())
    }
    pub fn finish_recording(&mut self) -> io::Result<Arc<ActionTape>> {
        let r = self
            .recording
            .as_ref()
            .ok_or_else(|| invalid("No active input recording"))?;
        let ticks = r.checks.len() as u32;
        if ticks == 0 {
            return Err(invalid("Run at least one fixed step before saving"));
        }
        if r.overflow {
            return Err(invalid("Too many recorded commands"));
        }
        let channels = r
            .actors
            .iter()
            .map(|(&actor, rec)| {
                Ok(Channel {
                    actor,
                    input: rec.snapshot()?,
                })
            })
            .collect::<io::Result<Vec<_>>>()?;
        let mut result = ActionTape {
            format: ActionTape::FORMAT,
            mode: r.mode,
            scene: r.scene.clone(),
            ticks,
            channels,
            orders: r
                .orders
                .iter()
                .take_while(|o| o.tick < ticks)
                .cloned()
                .collect(),
            checks: r.checks.clone(),
            diagnostics: r.diagnostics.trace.clone(),
            changes: Default::default(),
        };
        // Diagnostics never crowd valid input and checks out of the tape.
        if !result.diagnostics.empty() && serde_json::to_vec(&result)?.len() > MAX_BYTES {
            result.diagnostics = Trace::default();
        }
        result.validate()?;
        let result = Arc::new(result);
        self.recording = None;
        self.saved = Some(result.clone());
        Ok(result)
    }
    pub fn replay_actions(
        &mut self,
        world: &mut World,
        layer: &ObjectLayer,
        tick: u64,
        scene: &str,
        tape: Arc<ActionTape>,
    ) -> io::Result<()> {
        crate::app::check_committed_world(world)?;
        tape.validate()?;
        if tick != 0 || scene != tape.scene || self.is_recording() || self.is_replaying() {
            return Err(invalid(
                "Play the recording from the start of the matching scene",
            ));
        }
        let actors = tape
            .channels
            .iter()
            .map(|c| {
                Ok((
                    c.actor,
                    c.input
                        .playback(Self::controls(world, layer, c.actor)?, RATE)?,
                ))
            })
            .collect::<io::Result<BTreeMap<_, _>>>()?;
        if actors.keys().copied().ne(Self::control_actors(world)) {
            return Err(invalid("Controlled actors differ from the recording"));
        }
        release_inputs(world);
        *self = Trial {
            playback: Some(Playing {
                actors,
                next_order: 0,
            }),
            saved: Some(tape),
            recording: None,
        };
        Ok(())
    }
    /// Stop replay in place and allow live input on subsequent steps.
    pub fn take_control(&mut self, world: &mut World) {
        self.playback = None;
        release_inputs(world);
    }
    /// Take over a verified replay in place, retaining all input channels,
    /// checks and completed orders up to this simulation boundary. The source
    /// remains available until the branch finishes successfully.
    pub fn branch_recording(
        &mut self,
        world: &mut World,
        layer: &ObjectLayer,
        tick: u64,
    ) -> io::Result<()> {
        crate::app::check_committed_world(world)?;
        let (Some(play), Some(tape)) = (&self.playback, &self.saved) else {
            return Err(invalid("Choose an active replay to branch"));
        };
        let at = tick;
        if at >= u64::from(tape.ticks)
            || play.actors.values().any(|p| u64::from(p.cursor()) != at)
            || play.next_order
                != tape
                    .orders
                    .partition_point(|event| u64::from(event.tick) < at)
        {
            return Err(invalid("Finish the current replay step before branching"));
        }
        let actors = play
            .actors
            .iter()
            .map(|(&id, channel)| {
                Ok((
                    id,
                    channel.fork_recording(Self::controls(world, layer, id)?)?,
                ))
            })
            .collect::<io::Result<BTreeMap<_, _>>>()?;
        let recording = Recording {
            mode: tape.mode,
            scene: tape.scene.clone(),
            orders: tape.orders[..play.next_order].to_vec(),
            checks: tape.checks[..at as usize].to_vec(),
            diagnostics: tape.diagnostics.branch(at as u32),
            actors,
            overflow: false,
        };
        self.take_control(world);
        self.recording = Some(recording);
        Ok(())
    }
    pub fn cancel_recording(&mut self) {
        self.recording = None;
    }

    /// External inputs precede the ECS tick. The caller executes these
    /// commands with SceneSystems::issue without recording them again.
    pub fn before_actions<'a>(
        &'a mut self,
        world: &mut World,
        layer: &ObjectLayer,
        tick: u64,
    ) -> io::Result<impl Iterator<Item = &'a GameplayCommand> + use<'a>> {
        let mut orders: &[Command] = &[];
        if let (Some(state), Some(tape)) = (&mut self.playback, &self.saved) {
            let begin = state.next_order;
            while tape
                .orders
                .get(state.next_order)
                .is_some_and(|entry| u64::from(entry.tick) == tick)
            {
                state.next_order += 1;
            }
            let end = state.next_order;
            for (&id, play) in &mut state.actors {
                let input = layer
                    .entity(id)
                    .and_then(|e| world.get_mut::<InputActions>(e))
                    .ok_or_else(|| invalid("Recorded input actor disappeared"))?;
                play.queue(input)?;
            }

            orders = &tape.orders[begin..end];
        }
        Ok(orders.iter().map(|event| &event.order))
    }
    pub fn mode(&self) -> Option<ReplayMode> {
        if let Some(r) = &self.recording {
            Some(r.mode)
        } else if self.playback.is_some() {
            self.saved.as_ref().map(|t| t.mode)
        } else {
            None
        }
    }
    /// Return true at the verified end of the tape or at the recording limit.
    pub fn after_actions(
        &mut self,
        world: &mut World,
        layer: &ObjectLayer,
        tick: u64,
        check: u64,
        plan: &crate::components::ComponentPlan,
    ) -> io::Result<bool> {
        let Some(mode) = self.mode() else {
            return Ok(false);
        };
        if let Some(r) = &mut self.recording {
            if r.overflow {
                return Err(invalid("Input recording exceeded the command limit"));
            }
            for (&id, rec) in &mut r.actors {
                let e = layer
                    .entity(id)
                    .ok_or_else(|| invalid("Input actor disappeared"))?;
                let w = &*world;
                rec.push(
                    w.get::<InputActions>(e)
                        .ok_or_else(|| invalid("Input actions removed during recording"))?,
                )?;
            }
            if mode != ReplayMode::Input {
                r.diagnostics.push(world, tick, plan);
            }
            r.checks.push(check);
            let next = r
                .actors
                .values()
                .map(InputRecorder::run_count)
                .sum::<usize>()
                + r.actors.len();
            if r.checks.len() == InputRecording::MAX_TICKS as usize || next > MAX_RUNS {
                self.finish_recording()?;
                return Ok(true);
            }
        } else if let Some(tape) = &self.saved {
            let expected = tape.checks.get(tick.saturating_sub(1) as usize);
            if expected != Some(&check) {
                let detail = tape
                    .diagnostics
                    .explain(world, tick, plan)
                    .unwrap_or_else(|| format!("expected digest {expected:?}, got {check}"));
                return Err(invalid(&format!(
                    "First control replay difference at frame {tick} ({mode:?}, {detail})"
                )));
            }
            if tick == u64::from(tape.ticks) {
                self.take_control(world);
                return Ok(true);
            }
        }
        Ok(false)
    }
}

pub fn release_inputs(world: &mut World) {
    for (_, input) in world.query_mut::<InputActions>() {
        input.release_all();
    }
}

impl Trial {
    /// Both native and scripted scenes apply orders before the fixed step.
    pub fn apply_inputs(
        &mut self,
        app: &mut crate::GameApp<crate::physics::PhysicsBridge>,
        scene: &crate::map::WorldMap,
        layer: &ObjectLayer,
        systems: &mut super::SceneSystems,
        campaign: Option<&crate::campaign::Campaign>,
    ) -> io::Result<()> {
        let tick = app.time().tick;
        for command in self.before_actions(&mut app.world, layer, tick)? {
            systems.issue(&mut app.world, scene, layer, campaign, command)?;
        }
        Ok(())
    }
}

impl super::SceneWorld {
    pub fn record_actions(&mut self, scene: &str, mode: ReplayMode) -> io::Result<()> {
        let tick = self.app.time().tick;
        self.trial
            .record_actions_with_mode(&mut self.app.world, &self.layer, tick, scene, mode)
    }
    pub fn finish_recording(&mut self) -> io::Result<Arc<ActionTape>> {
        self.trial.finish_recording()
    }
    pub fn recorded_actions(&self) -> Option<Arc<ActionTape>> {
        self.trial.recorded_actions()
    }
    pub fn replay_actions(&mut self, scene: &str, tape: Arc<ActionTape>) -> io::Result<()> {
        let tick = self.app.time().tick;
        self.trial
            .replay_actions(&mut self.app.world, &self.layer, tick, scene, tape)
    }
    pub fn take_control(&mut self) {
        self.trial.take_control(&mut self.app.world);
    }
    pub fn branch_recording(&mut self) -> io::Result<()> {
        let tick = self.app.time().tick;
        self.trial
            .branch_recording(&mut self.app.world, &self.layer, tick)
    }
    pub fn is_recording(&self) -> bool {
        self.trial.is_recording()
    }
    pub fn is_replaying(&self) -> bool {
        self.trial.is_replaying()
    }
    pub fn cancel_recording(&mut self) {
        self.trial.cancel_recording();
    }
}
