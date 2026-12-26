//! Record from a clean local Play world. Pause and export keep the recording
//! in the editor so stopping Play cannot silently delete the last take.
use super::{
    Editor, Studio, invalid,
    play::{ActionReplay, Session},
};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use xrack_game::{
    GameSession,
    activity::{ActionBinding, InputActions, MovementAxis},
};

fn key_name(binding: &ActionBinding) -> String {
    let key = if binding.key.is_empty() {
        &binding.alternate
    } else {
        &binding.key
    };
    match key.as_str() {
        "ArrowUp" => "↑".into(),
        "ArrowLeft" => "←".into(),
        "ArrowDown" => "↓".into(),
        "ArrowRight" => "→".into(),
        " " => "Space".into(),
        key if key.len() == 1 => key.to_ascii_uppercase(),
        _ => key.clone(),
    }
}

fn input_at(tape: &ActionReplay, selected: Option<u32>, at: u64) -> Option<(i64, String)> {
    let id = selected
        .filter(|&id| tape.input(id).is_some())
        .or_else(|| tape.actors().next())?;
    let channel = tape.input(id)?;
    let frame = channel.frame_at(u32::try_from(at).ok()?)?;
    let mut text = String::new();
    for (index, key) in channel.names().iter().enumerate() {
        let mask = 1i64 << index;
        if mask & (frame.pressed | frame.released | frame.held) == 0 {
            continue;
        }
        if !text.is_empty() {
            text.push_str(" · ");
        }
        match (
            frame.pressed & mask != 0,
            frame.released & mask != 0,
            frame.held & mask != 0,
        ) {
            (true, true, true) => text.push_str("−+"),
            (true, true, false) => text.push_str("+−"),
            (true, _, _) => text.push('+'),
            (_, true, _) => text.push('−'),
            _ => {}
        }
        text.push_str(key);
    }
    Some((id.into(), text))
}

fn input_legend((input, jump): (&InputActions, Option<&str>)) -> (String, String, bool) {
    let movement = [
        MovementAxis::Up,
        MovementAxis::Left,
        MovementAxis::Down,
        MovementAxis::Right,
    ]
    .into_iter()
    .filter_map(|direction| input.bindings().iter().find(|b| b.direction == direction))
    .map(key_name)
    .filter(|name| !name.is_empty())
    .collect::<Vec<_>>()
    .join(" ");
    let interact = input
        .bindings()
        .iter()
        .find(|b| b.name == jump.unwrap_or("interact"))
        .map(key_name)
        .unwrap_or_default();
    (movement, interact, jump.is_some())
}

#[derive(Default)]
pub(super) struct Replays {
    last: Option<(PathBuf, Arc<ActionReplay>)>,
    seek: Option<Seek>,
}

/// The displayed world stays intact until the candidate reaches its target.
/// A saved physics checkpoint does not include all solver contact caches, so
/// scrubbing reconstructs the original run and checks every intervening step.
struct Seek {
    session: Box<Session>,
    target: u32,
}
impl Seek {
    fn advance(&mut self) -> io::Result<bool> {
        let start = Instant::now();
        for _ in 0..32 {
            if self.session.clock().tick >= u64::from(self.target) {
                return Ok(true);
            }
            self.session.step_checked().map_err(io::Error::other)?;
            if self.session.is_paused() || start.elapsed() >= Duration::from_millis(4) {
                break;
            }
        }
        // A script breakpoint is a committed step and remains inspectable.
        Ok(self.session.is_paused() || self.session.clock().tick >= u64::from(self.target))
    }
}

impl Editor {
    pub(super) fn keep_recording(&mut self) -> io::Result<()> {
        self.replays.seek = None;
        if let Some(session) = &mut self.session {
            if session.is_recording() && session.runtime.app.time().tick > 0 {
                session.finish_recording()?;
            }
            if let Some(tape) = session.recorded_actions() {
                self.replays.last = Some((self.file.path().to_owned(), tape));
            }
        }
        Ok(())
    }

    fn last_replay(&self) -> Option<Arc<ActionReplay>> {
        self.session
            .as_ref()
            .and_then(|s| s.recorded_actions())
            .or_else(|| {
                self.replays
                    .last
                    .as_ref()
                    .filter(|(p, _)| p == self.file.path())
                    .map(|(_, r)| r.clone())
            })
    }

    pub(super) fn present_replay(&self, ui: &mut Studio, simulation_only: bool) {
        let session = self
            .session
            .as_ref()
            .filter(|s| self.peer.is_none() && s.preview_dir.is_none() && !s.live);
        let enabled = session.is_some_and(|s| {
            s.runtime
                .app
                .world
                .query::<InputActions>()
                .any(|(_, v)| !v.bindings().is_empty())
        });
        // Input mappings are immutable while playing. Publish key labels
        // only when the world changes or a different actor takes over.
        if !simulation_only || enabled != ui.get_action_replay() {
            let (movement, interact, jump) = session
                .filter(|_| enabled)
                .and_then(|s| s.local_controls())
                .map(input_legend)
                .unwrap_or_default();
            ui.set_movement_keys(movement);
            ui.set_interact_key(interact);
            ui.set_jump_control(jump);
        }
        ui.set_action_replay(enabled);
        ui.set_action_recording(enabled && session.is_some_and(|s| s.is_recording()));
        ui.set_action_replaying(enabled && session.is_some_and(|s| s.is_replaying()));
        let tape = self.last_replay().filter(|_| enabled);
        let length = tape.as_ref().map_or(0, |v| v.ticks().into());
        let (actor, actions) = session
            .filter(|s| s.is_replaying() || s.is_paused() && !s.is_recording())
            .and_then(|s| input_at(tape.as_ref()?, self.selected, s.clock().tick))
            .unwrap_or_default();
        ui.set_replay_actor(actor);
        ui.set_replay_actions(actions);
        if !simulation_only || ui.get_action_length() != length {
            let changes = tape.as_ref().map_or(&[][..], |t| t.change_ticks());
            // Bound the number of on-screen ticks. Keyboard navigation still
            // visits every input, including consecutive analog samples.
            ui.set_action_changes(
                changes
                    .iter()
                    .step_by(changes.len().div_ceil(80).max(1))
                    .map(|&tick| i64::from(tick))
                    .collect(),
            );
        }
        ui.set_action_length(length);
        ui.set_replay_seeking(self.replays.seek.is_some());
        ui.set_replay_target(self.replays.seek.as_ref().map_or(0, |s| s.target.into()));
        ui.set_replay_cursor(
            self.replays
                .seek
                .as_ref()
                .map_or(0, |s| s.session.clock().tick as i64),
        );
    }

    pub(super) fn seeking(&self) -> bool {
        self.replays.seek.is_some()
    }

    pub(super) fn cancel_seek(&mut self) {
        self.replays.seek = None;
    }

    fn begin_seek(&mut self, name: &str, requested: f64) -> io::Result<()> {
        let current = self
            .session
            .as_ref()
            .filter(|s| {
                self.peer.is_none() && s.preview_dir.is_none() && !s.live && !s.is_recording()
            })
            .ok_or_else(|| invalid("Stop recording before seeking a local replay"))?;
        let tape = self
            .last_replay()
            .ok_or_else(|| invalid("Open a replay first"))?;
        let at = current.clock().tick.min(u64::from(tape.ticks())) as u32;
        let points = tape.change_ticks();
        let target = match name {
            "input-next" => points
                .get(points.partition_point(|n| *n <= at))
                .copied()
                .unwrap_or(tape.ticks()),
            "input-previous" => points[..points.partition_point(|n| *n < at)]
                .last()
                .copied()
                .unwrap_or(0),
            "input-seek"
                if requested.fract() == 0.
                    && (0.0..=f64::from(tape.ticks())).contains(&requested) =>
            {
                requested as u32
            }
            _ => return Err(invalid("Choose a step within the replay")),
        };
        if let Some(seek) = &mut self.replays.seek
            && seek.session.clock().tick <= u64::from(target)
        {
            seek.target = target;
            return Ok(());
        }
        self.validate_playtest()?;
        let mut candidate = self.inspector.profile().start_level(
            self.level_name(),
            self.doc.current(),
            self.debug_plan(),
        )?;
        let level = &self.levels.catalog.names()[self.levels.index];
        candidate.replay_actions(level, tape)?;
        if let Some(old) = self.session.as_mut() {
            old.pause(true);
        }
        self.replays.seek = Some(Seek {
            session: Box::new(candidate),
            target,
        });
        Ok(())
    }

    fn advance_seek(&mut self, ui: &mut Studio) -> io::Result<()> {
        let Some(mut seek) = self.replays.seek.take() else {
            return Ok(());
        };
        if !seek.advance()? {
            ui.set_replay_cursor(seek.session.clock().tick as i64);
            self.replays.seek = Some(seek);
            return Ok(());
        }
        seek.session.pause(true);
        seek.session
            .runtime
            .set_profiling(self.panels.mode == 3 || self.panels.detached);
        self.motion_monitor.follow();
        self.panels.capture = Default::default();
        self.panels.last_view = None;
        self.session = Some(*seek.session);
        Ok(())
    }

    pub(super) fn navigate_replay(&mut self, ui: &mut Studio, name: &str, step: f64) {
        if name == "input-poll" && !self.seeking() {
            return;
        }
        let result = match name {
            "input-poll" => self.advance_seek(ui),
            "input-cancel" => {
                self.cancel_seek();
                Ok(())
            }
            _ => self
                .begin_seek(name, step)
                .and_then(|_| self.advance_seek(ui)),
        };
        if name == "input-poll" && self.seeking() && result.is_ok() {
            return;
        }
        self.draw(ui, false);
        ui.set_failed(result.is_err());
        ui.set_notice(result.err().map(|e| e.to_string()).unwrap_or_default());
    }
    pub(super) fn replay_command(
        &mut self,
        name: &str,
        path: Option<&Path>,
    ) -> io::Result<&'static str> {
        self.cancel_seek();
        let old = self
            .session
            .as_mut()
            .filter(|s| self.peer.is_none() && s.preview_dir.is_none() && !s.live)
            .ok_or_else(|| invalid("Open a local Play session to record controls"))?;
        if name == "input-finish" {
            let tape = old.finish_recording()?;
            old.pause(true);
            self.replays.last = Some((self.file.path().to_owned(), tape));
            return Ok("Recording ready");
        }
        if name == "input-live" && old.is_replaying() {
            old.take_control();
            old.pause(false);
            return Ok("Live input resumed");
        }
        if name == "input-branch" {
            old.branch_recording()?;
            old.pause(false);
            return Ok("Recording from this replay step");
        }
        if old.is_recording() {
            return Err(invalid("Finish the active recording first"));
        }
        let file = || path.ok_or_else(|| invalid("Choose a replay file"));
        let tape = match name {
            "input-record" => None,
            "input-replay" => Some(
                self.last_replay()
                    .ok_or_else(|| invalid("Record controls first"))?,
            ),
            "input-load" => Some(Arc::new(ActionReplay::read(file()?)?)),
            "input-save" => {
                let tape = self
                    .last_replay()
                    .ok_or_else(|| invalid("Record controls first"))?;
                tape.write(file()?)?;
                return Ok("Replay saved");
            }
            _ => return Err(invalid("Unknown input replay command")),
        };
        let scene = self
            .levels
            .catalog
            .names()
            .get(self.levels.index)
            .ok_or_else(|| invalid("Unknown level"))?;
        self.validate_playtest()?;
        let mut next = self.inspector.profile().start_level(
            self.level_name(),
            self.doc.current(),
            self.debug_plan(),
        )?;
        next.runtime
            .set_profiling(self.panels.mode == 3 || self.panels.detached);
        let status = if let Some(tape) = tape {
            next.replay_actions(scene, tape.clone())?;
            self.replays.last = Some((self.file.path().to_owned(), tape));
            "Playing recorded controls"
        } else {
            next.record_actions(scene)?;
            "Recording controls from the start"
        };
        self.motion_monitor.follow();
        self.session = Some(next);
        Ok(status)
    }
}

// Local trials also accept placement and action names. These commands never
// cross the IPC boundary or change the protocol for independently linked hosts.
#[derive(serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum LocalEvent {
    Key {
        actor: Option<u32>,
        key: String,
        down: bool,
        shift: bool,
        control: bool,
    },
    Order {
        actor: Option<u32>,
        x: u16,
        y: u16,
        queued: bool,
    },
    Action {
        actor: Option<u32>,
        name: String,
        down: bool,
    },
    Stick {
        actor: Option<u32>,
        x: f64,
        z: f64,
    },
    Move {
        actor: u32,
        x: f64,
        z: f64,
    },
    Passage {
        network: u32,
        link: u32,
        open: bool,
    },
    #[serde(rename = "destination_3d")]
    Destination3D {
        actor: u32,
        landing: u32,
    },
    Interlude {
        pulses: u16,
        film: bool,
        dialogue: bool,
    },
    SpawnTree {
        owner: u32,
        at: [u32; 2],
    },
    RecycleTree {
        owner: u32,
        root: Option<u32>,
    },
    CastSlot {
        actor: u32,
        slot: u32,
        target: u32,
    },
    Cast {
        actor: Option<u32>,
    },
    Buy {
        key: String,
    },
    Equip {
        key: String,
        enabled: bool,
    },
    AssertFact {
        key: String,
        value: i64,
    },
    Choice {
        actor: u32,
        beat: u32,
        accept: bool,
    },
}

impl LocalEvent {
    fn valid(&self) -> bool {
        use crate::ipc::Input;
        match self {
            Self::Key {
                actor,
                key,
                down,
                shift,
                control,
            } => {
                *actor != Some(0)
                    && !control
                    && Input::Key {
                        key: key.clone(),
                        down: *down,
                        shift: *shift,
                        control: *control,
                    }
                    .valid()
            }
            Self::Order {
                actor,
                x,
                y,
                queued,
            } => {
                *actor != Some(0)
                    && !queued
                    && Input::Order {
                        x: *x,
                        y: *y,
                        queued: *queued,
                    }
                    .valid()
            }
            Self::Action { actor, name, .. } => {
                *actor != Some(0) && !name.is_empty() && name.chars().count() <= 64
            }
            Self::Stick { actor, x, z } => {
                *actor != Some(0) && (-1.0..=1.0).contains(x) && (-1.0..=1.0).contains(z)
            }
            Self::Move { actor, x, z } => *actor != 0 && x.is_finite() && z.is_finite(),
            Self::Buy { key } | Self::Equip { key, .. } | Self::AssertFact { key, .. } => {
                !key.is_empty() && key.len() <= 96
            }
            Self::CastSlot {
                actor,
                slot,
                target,
            } => *actor != 0 && *target != 0 && (*slot as usize) < xrack_game::abilities::MAX_SLOTS,
            Self::Passage { network, link, .. } => *network > 0 && *link < 64,
            Self::Destination3D { actor, landing } => *actor > 0 && *landing < 64,
            Self::Interlude {
                pulses,
                film,
                dialogue,
            } => (1..=600).contains(pulses) && (*film || *dialogue),
            Self::SpawnTree { owner, .. } => *owner != 0,
            Self::RecycleTree { owner, root } => *owner != 0 && *root != Some(0),
            Self::Cast { actor } => *actor != Some(0),
            Self::Choice { actor, .. } => *actor != 0,
        }
    }
    fn send(
        self,
        game: &mut crate::play::Session,
        map: &xrack_game::map::WorldMap,
    ) -> io::Result<()> {
        use crate::ipc::{HEIGHT, WIDTH};
        let offer = |key: &str| -> io::Result<i64> {
            let c = game
                .campaign()
                .ok_or_else(|| invalid("A campaign is required for a shop command"))?;
            Ok(c.config.offer(key)?.item.into())
        };
        let accepted = match self {
            Self::Buy { key } => return game.hud_input(crate::play::HudAction::Buy(offer(&key)?)),
            Self::Equip { key, enabled } => {
                return game.hud_input(crate::play::HudAction::Equip(offer(&key)?, enabled));
            }
            Self::AssertFact { key, value } => {
                let actual = game
                    .runtime
                    .app
                    .world
                    .resource::<xrack_game::activity::Facts>()
                    .and_then(|facts| {
                        facts
                            .entries
                            .iter()
                            .find(|pair| pair.key == key)
                            .map(|pair| pair.value)
                    });
                if actual != Some(value) {
                    return Err(io::Error::other(format!(
                        "Expected {key}={value}, observed {actual:?}"
                    )));
                }
                return Ok(());
            }
            Self::Key {
                actor, key, down, ..
            } => match actor {
                Some(id) => game.input_key_for(id, &key, down),
                None => game.input_key(&key, down),
            },
            Self::Order { actor, x, y, .. } => {
                let (w, h, k) = map.scene_units();
                let position = [
                    (f64::from(x) / f64::from(WIDTH) - 0.5) * w / k,
                    (f64::from(y) / f64::from(HEIGHT) - 0.5) * h / k,
                ];
                return game.direct_ground(map, position, actor);
            }
            Self::Action { actor, name, down } => match actor {
                Some(id) => game.input_action_for(id, &name, down),
                None => game.input_action(&name, down),
            },
            Self::Stick { actor, x, z } => match actor {
                Some(id) => game.input_stick_for(id, [x, z]),
                None => game.input_stick([x, z]),
            },
            Self::Move { actor, x, z } => {
                return game.direct_ground(map, [x, z], Some(actor));
            }
            Self::CastSlot {
                actor,
                slot,
                target,
            } => return game.cast_slot(actor, slot, target),
            Self::Passage {
                network,
                link,
                open,
            } => {
                return game.issue(xrack_game::GameplayCommand::Passage {
                    network,
                    link,
                    open,
                });
            }
            Self::Destination3D { actor, landing } => {
                return game.issue(xrack_game::GameplayCommand::Destination3D { actor, landing });
            }
            Self::Interlude {
                pulses,
                film,
                dialogue,
            } => {
                return game.issue(xrack_game::GameplayCommand::Interlude {
                    pulses,
                    film,
                    dialogue,
                });
            }
            Self::SpawnTree { owner, at } => {
                return game.issue(xrack_game::GameplayCommand::SpawnTree { owner, at });
            }
            Self::RecycleTree { owner, root } => {
                return game.issue(xrack_game::GameplayCommand::RecycleTree { owner, root });
            }
            Self::Cast { actor } => return game.cast_actor(actor),
            Self::Choice {
                actor,
                beat,
                accept,
            } => return game.choose_dialogue(actor, beat, accept),
        };
        if !accepted {
            return Err(invalid("Unbound control or unavailable player"));
        }
        Ok(())
    }
}

/// Record the same local controls as the editor from bounded input batches.
/// Orders are absolute full-map coordinates on the IPC reference rectangle,
/// independent of the user's window size, camera follow and display scale.
/// A trial must be reproducible before publishing a new replay file.
pub fn record_input_replay(
    root: &Path,
    output: &Path,
    inputs: &Path,
    ticks: u32,
    scene: Option<&str>,
    profile: &crate::GameProfile,
) -> io::Result<()> {
    record_input_replay_with_mode(
        root,
        output,
        inputs,
        ticks,
        scene,
        profile,
        crate::play::ReplayMode::Gameplay,
    )
}
pub fn record_input_replay_with_mode(
    root: &Path,
    output: &Path,
    inputs: &Path,
    ticks: u32,
    scene: Option<&str>,
    profile: &crate::GameProfile,
    mode: crate::play::ReplayMode,
) -> io::Result<()> {
    record_checked(root, output, inputs, ticks, scene, profile, mode).map(drop)
}
pub(super) fn record_checked(
    root: &Path,
    output: &Path,
    inputs: &Path,
    ticks: u32,
    scene: Option<&str>,
    profile: &crate::GameProfile,
    mode: crate::play::ReplayMode,
) -> io::Result<(usize, usize)> {
    use crate::TrialBatch;
    use xrack_game::GameSession;
    let batches = TrialBatch::read_checked(Some(inputs), ticks, LocalEvent::valid)?;
    let counts = (
        batches.len(),
        batches.iter().map(|batch| batch.events.len()).sum(),
    );
    if batches.last().is_some_and(|b| b.steps == 0) {
        return Err(invalid("Provide a simulation step after the final input"));
    }
    let mut editor = Editor::project_levels(root, profile.clone(), false)?;
    if let Some(name) = scene {
        let index = editor
            .levels
            .catalog
            .names()
            .iter()
            .position(|s| s == name)
            .ok_or_else(|| invalid("Trial level not found"))?;
        if editor.levels.index != index {
            editor.switch_level(index)?;
        }
    }
    let map = editor.doc.current();
    let profile = editor.inspector.profile();
    let level = &editor.levels.catalog.names()[editor.levels.index];
    let mut game = profile.start_level(level, map, Default::default())?;
    game.record_actions_with_mode(level, mode)?;
    for (index, batch) in batches.into_iter().enumerate() {
        for (slot, event) in batch.events.into_iter().enumerate() {
            event.send(&mut game, map).map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!("Batch {}, event {} failed: {e}", index + 1, slot + 1),
                )
            })?;
        }
        for _ in 0..batch.steps {
            game.step_checked().map_err(io::Error::other)?;
        }
    }
    let tape = game.finish_recording()?;
    let mut check = profile.start_level(level, map, Default::default())?;
    check.replay_actions(level, tape.clone())?;
    for _ in 0..ticks {
        check.step_checked().map_err(io::Error::other)?;
    }
    if check.checkpoint(map)?.state_digest()? != game.checkpoint(map)?.state_digest()? {
        return Err(invalid(
            "Local trial replay diverged from the final checkpoint",
        ));
    }
    tape.write(output)?;
    Ok(counts)
}
