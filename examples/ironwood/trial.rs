//! Disposable debugging state. Recording is opt-in, bounded, and belongs
//! to exactly one trial revision. Restore both worlds at the same boundary.
use super::{Assets, Player, Reply, WorldMap, balance, invalid, wire};
use ironwood_game::TrialState;
use std::{collections::VecDeque, io, rc::Rc};
use wire::objects::{Captured, Control, Moment, TrialControls};

const LIMIT: usize = 48;
const BYTES: usize = 32 * 1024 * 1024;
struct Point {
    moment: Moment,
    battle: TrialState,
    saved: xrack_game_editor::Checkpoint,
}
#[derive(Default)]
pub(super) struct Tape {
    pub selected: Option<u32>,
    points: VecDeque<Point>,
    revision: u64,
    next: u64,
    cursor: Option<u64>,
    recording: bool,
    bytes: usize,
}
impl Tape {
    pub fn status(&self) -> TrialControls {
        TrialControls {
            selected: self.selected,
            revision: self.revision,
            recording: self.recording,
            cursor: self.cursor,
            moments: self.points.iter().map(|p| p.moment).collect(),
        }
    }
    fn branch(&mut self) {
        if let Some(id) = self.cursor.take() {
            while self.points.back().is_some_and(|p| p.moment.id != id) {
                if let Some(point) = self.points.pop_back() {
                    self.bytes -= point.saved.scene_bytes();
                }
            }
        }
    }
    fn push(
        &mut self,
        game: &ironwood_game::Playtest,
        runtime: &xrack_game_editor::Simulation,
    ) -> io::Result<()> {
        let saved = runtime.checkpoint()?;
        if saved.scene_bytes() > BYTES {
            return Err(invalid("Scene is too large for a snapshot"));
        }
        self.insert(game, runtime.tick(), saved);
        Ok(())
    }
    fn insert(
        &mut self,
        game: &ironwood_game::Playtest,
        tick: u64,
        saved: xrack_game_editor::Checkpoint,
    ) {
        self.branch();
        while self.points.len() >= LIMIT || self.bytes + saved.scene_bytes() > BYTES {
            if let Some(point) = self.points.pop_front() {
                self.bytes -= point.saved.scene_bytes();
            } else {
                break;
            }
        }
        self.next += 1;
        let moment = Moment {
            id: self.next,
            tick: game.tick(),
            simulation_tick: tick,
        };
        self.cursor = Some(moment.id);
        self.bytes += saved.scene_bytes();
        self.points.push_back(Point {
            moment,
            saved,
            battle: game.snapshot(),
        });
    }
    fn reset(&mut self) {
        self.points.clear();
        self.cursor = None;
        self.bytes = 0;
        self.revision += 1;
    }
}
impl Player {
    pub(super) fn capture_initial(&mut self) -> io::Result<()> {
        if self.trial
            && let Some(runtime) = &self.authored
        {
            self.tape.push(&self.simulation, runtime)?;
        }
        Ok(())
    }
    pub(super) fn before_input(&mut self) {
        if self.trial {
            self.tape.branch();
        }
    }
    pub(super) fn after_turn(&mut self) -> io::Result<()> {
        if self.trial && self.tape.recording {
            self.capture_initial()?;
        }
        Ok(())
    }
    pub(super) fn control(
        &mut self,
        world: u64,
        revision: u64,
        action: Control,
    ) -> io::Result<Reply> {
        self.check_revision(world, revision)?;
        let runtime = self
            .authored
            .as_mut()
            .ok_or_else(|| invalid("No active simulation"))?;
        let mut captured = None;
        match action {
            Control::Record { enabled } => {
                if enabled && !self.tape.recording && self.tape.cursor.is_none() {
                    self.tape.push(&self.simulation, runtime)?;
                }
                self.tape.recording = enabled;
            }
            Control::Snapshot => self.tape.push(&self.simulation, runtime)?,
            Control::Seek { point } => {
                let p = self
                    .tape
                    .points
                    .iter()
                    .find(|p| p.moment.id == point)
                    .ok_or_else(|| invalid("Snapshot has expired"))?;
                let restored = runtime.restored(&p.saved)?;
                if restored.tick() != p.moment.simulation_tick {
                    return Err(invalid("Inconsistent snapshot clock"));
                }
                self.simulation.restore(&p.battle);
                *runtime = restored;
                self.projected = None;
                self.held = false;
                self.scene.cancel_pointer();
                self.tape.cursor = Some(point);
                let mut ui = self
                    .view
                    .upgrade()
                    .ok_or_else(|| invalid("Detached player"))?;
                self.simulation.redraw(&mut ui);
            }
            Control::Observe { id } => {
                if !self.map.objects.iter().any(|p| p.id == id) {
                    return Err(invalid("Unknown authoring ID"));
                }
                self.tape.selected = Some(id);
            }
            Control::KeepPosition { id } => {
                let at = self
                    .simulation
                    .live_point(&self.map, id, runtime.poses())
                    .ok_or_else(|| invalid("Missing source placement"))?;
                let mut candidate = self.map.clone();
                let old = candidate
                    .get_mut(id)
                    .ok_or_else(|| invalid("Missing target"))?
                    .at;
                candidate.move_subtree(
                    id,
                    std::array::from_fn(|i| i64::from(at[i]) - i64::from(old[i])),
                )?;
                balance::validate(&candidate)?;
                captured = Some(Captured::Position { id, at });
            }
            Control::KeepAppearance { id } => {
                let pose = runtime
                    .poses()
                    .get(&id)
                    .ok_or_else(|| invalid("No authored pose"))?;
                let angles = pose
                    .orientation
                    .map(|v| v.map(|d| (d.round() as i32 + 180).rem_euclid(360) - 180));
                let scale = pose.scale.map(|n| (n * 100.).round() as i32);
                if angles.is_none() && scale.is_none() {
                    return Err(invalid("No authored rotation or scale"));
                }
                captured = Some(Captured::Appearance { id, angles, scale });
            }
        }
        self.tape.revision += 1;
        Ok(Reply::Controlled {
            view: self.remote_view()?,
            captured,
        })
    }
    fn check_revision(&self, world: u64, revision: u64) -> io::Result<()> {
        if !self.trial || world != self.objects.world() || revision != self.tape.revision {
            return Err(invalid("Expired simulation revision"));
        }
        Ok(())
    }
    pub(super) fn reconfigure(
        &mut self,
        world: u64,
        revision: u64,
        scene: &[u8],
        pack: Rc<Assets>,
    ) -> io::Result<Reply> {
        self.check_revision(world, revision)?;
        if scene.is_empty() || scene.len() > wire::MAX_SCENE {
            return Err(invalid("Invalid scene size"));
        }
        let next = WorldMap::from_tiled(scene)?;
        if serde_json::from_slice::<serde_json::Value>(scene)?
            != serde_json::from_slice::<serde_json::Value>(&next.to_tiled()?)?
        {
            return Err(invalid("Cannot preserve the full workspace schema"));
        }
        let mut native = next.clone();
        xrack_game_editor::ipc::author::restore_private(&self.map, &mut native, &[balance::NAME])?;
        balance::validate(&native)?;
        if native.to_tiled()?.len() > wire::MAX_SCENE {
            return Err(invalid("Scene too large"));
        }
        let mut ui = self
            .view
            .upgrade()
            .ok_or_else(|| invalid("Detached player"))?;
        let runtime = self
            .authored
            .as_mut()
            .ok_or_else(|| invalid("No active simulation"))?;
        // Construct the new component world before changing any native links.
        let saved = if pack.identity == self.assets.identity && runtime.logic_only(&next) {
            runtime.reload_scripts(next, pack.clone())?;
            // A script-only change is already committed here. If the snapshot
            // budget is exceeded, leave the revision usable without a baseline.
            runtime.checkpoint().ok()
        } else {
            let candidate =
                runtime.reconfigured(next, pack.clone(), self.simulation.actor_health())?;
            let saved = candidate.checkpoint()?;
            self.simulation.reconcile(&self.map, &native)?;
            *runtime = candidate;
            Some(saved)
        };
        self.map = native;
        self.assets = pack;
        self.simulation.apply_poses(runtime.poses());
        self.simulation.redraw(&mut ui);
        self.projected = None;
        self.tape.reset();
        self.tape.selected = self
            .tape
            .selected
            .filter(|id| self.map.objects.iter().any(|p| p.id == *id));
        if let Some(bytes) = saved {
            self.tape.insert(&self.simulation, runtime.tick(), bytes);
        }
        Ok(Reply::TrialReloaded {
            view: self.remote_view()?,
        })
    }
}
