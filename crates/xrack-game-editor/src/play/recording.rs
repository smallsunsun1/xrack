//! Local Play captures resolved action frames and accepted gameplay commands.
//! The authored level, transient device IDs and save files stay outside the tape.
use super::{Appearance, Flipbook, Placement, Session, Vitals, invalid};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
    sync::Arc,
};
use xrack_game::activity::{InputActions, InputPlayback, InputRecorder, InputRecording};

const RATE: u16 = super::TICKS_PER_SECOND as u16;
const MAX_ORDERS: usize = 36_000;
const MAX_BYTES: usize = 8 << 20;
// Bound aggregate live memory even for scenes with many local inputs.
const MAX_RUNS: usize = MAX_BYTES / std::mem::size_of::<xrack_runtime::world::GameReplayRun>();

fn valid_scene(scene: &str) -> bool {
    !scene.is_empty() && scene.len() <= 255 && !scene.contains(['/', '\\', '\0'])
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Order {
    Notify {
        sender: u32,
        group: String,
        value: i64,
        delivery: xrack_game::groups::Delivery,
    },
    Motion {
        actor: u32,
        state: Option<u32>,
        direct: bool,
        reset: bool,
    },
    Move {
        actor: u32,
        point: [u64; 2],
    },
    Slot {
        actor: u32,
        slot: u32,
        target: u32,
    },
    Cast {
        actor: u32,
    },
    Buy {
        actor: u32,
        item: u32,
    },
    Equip {
        actor: u32,
        item: u32,
        enabled: bool,
    },
    Choice {
        actor: u32,
        beat: u32,
        accept: bool,
    },
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Command {
    tick: u32,
    order: Order,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Channel {
    actor: u32,
    input: InputRecording,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionReplay {
    format: u8,
    scene: String,
    ticks: u32,
    channels: Vec<Channel>,
    orders: Vec<Command>,
    checks: Vec<u64>,
    #[serde(skip)]
    changes: std::sync::OnceLock<Vec<u32>>,
}

impl ActionReplay {
    pub fn scene(&self) -> &str {
        &self.scene
    }
    pub fn ticks(&self) -> u32 {
        self.ticks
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
        if self.format != 2
            || !valid_scene(&self.scene)
            || !(1..=InputRecording::MAX_TICKS).contains(&self.ticks)
            || self.checks.len() != self.ticks as usize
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
            match entry.order {
                Order::Notify {
                    sender, ref group, ..
                } if sender != 0 && xrack_game::groups::Groups::valid_name(group) => {}
                Order::Motion {
                    actor,
                    state,
                    direct,
                    reset,
                } if actor != 0
                    && match state {
                        Some(id) => id > 0,
                        None => !direct && reset,
                    } => {}
                Order::Move { actor, point }
                    if actor != 0 && point.map(f64::from_bits).into_iter().all(f64::is_finite) => {}
                Order::Slot {
                    actor,
                    slot,
                    target,
                } if actor != 0
                    && target != 0
                    && (slot as usize) < xrack_game::abilities::MAX_SLOTS => {}
                Order::Cast { actor } | Order::Choice { actor, .. } if actor != 0 => {}
                Order::Buy { actor, item } | Order::Equip { actor, item, .. }
                    if actor != 0 && item != 0 => {}
                _ => return Err(invalid("Invalid recorded gameplay command")),
            }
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
    pub fn read(path: &Path) -> io::Result<Self> {
        use std::io::Read;
        let f = std::fs::File::open(path)?;
        if !f.metadata()?.is_file() {
            return Err(invalid("Expected a replay file"));
        }
        let mut data = Vec::new();
        f.take(MAX_BYTES as u64 + 1).read_to_end(&mut data)?;
        Self::decode(&data)
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn write(&self, path: &Path) -> io::Result<()> {
        use std::io::Write;
        self.validate()?;
        let data = serde_json::to_vec(self)?;
        if data.len() > MAX_BYTES {
            return Err(invalid("Replay file exceeds 8 MiB"));
        }
        let dir = path
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut f = tempfile::NamedTempFile::new_in(dir)?;
        f.write_all(&data)?;
        f.as_file().sync_all()?;
        f.persist_noclobber(path).map_err(|e| e.error)?;
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Trial {
    recording: Option<Recording>,
    playback: Option<Playing>,
    saved: Option<Arc<ActionReplay>>,
}
struct Recording {
    scene: String,
    actors: BTreeMap<u32, InputRecorder>,
    orders: Vec<Command>,
    checks: Vec<u64>,
    overflow: bool,
}
struct Playing {
    actors: BTreeMap<u32, InputPlayback>,
    next_order: usize,
}

impl Trial {
    pub(super) fn order(&mut self, order: Order) {
        if let Some(r) = &mut self.recording {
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

impl Session {
    pub fn is_recording(&self) -> bool {
        self.trial.recording.is_some()
    }
    pub fn is_replaying(&self) -> bool {
        self.trial.playback.is_some()
    }
    pub fn recorded_actions(&self) -> Option<Arc<ActionReplay>> {
        self.trial.saved.clone()
    }
    pub fn control_actors(&self) -> Vec<u32> {
        let mut ids = self
            .runtime
            .app
            .world
            .join::<InputActions, Placement>()
            .filter_map(|(_, table, p)| (!table.bindings().is_empty()).then_some(p.id))
            .collect::<Vec<_>>();
        ids.sort_unstable();
        ids
    }
    fn controls(&self, key: u32) -> io::Result<&InputActions> {
        self.entity(key)
            .and_then(|id| self.runtime.app.world.get::<InputActions>(id))
            .ok_or_else(|| invalid("Recorded input actor is unavailable"))
    }
    pub fn record_actions(&mut self, scene: &str) -> io::Result<()> {
        if !valid_scene(scene) {
            return Err(invalid("Invalid scene name for action recording"));
        }
        if self.runtime.app.time().tick != 0 || self.is_recording() || self.is_replaying() {
            return Err(invalid("Start recording at the beginning of the scene"));
        }
        let ids = self.control_actors();
        if ids.len() > MAX_RUNS {
            return Err(invalid("Too many action channels for a replay"));
        }
        let actors = ids
            .into_iter()
            .map(|key| Ok((key, InputRecorder::new(self.controls(key)?, RATE)?)))
            .collect::<io::Result<BTreeMap<_, _>>>()?;
        if actors.is_empty() {
            return Err(invalid("Attach input actions before recording"));
        }
        self.release_inputs();
        self.trial = Trial {
            recording: Some(Recording {
                scene: scene.into(),
                actors,
                orders: vec![],
                checks: vec![],
                overflow: false,
            }),
            ..Default::default()
        };
        Ok(())
    }
    pub fn finish_recording(&mut self) -> io::Result<Arc<ActionReplay>> {
        let r = self
            .trial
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
        let result = Arc::new(ActionReplay {
            format: 2,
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
            changes: Default::default(),
        });
        result.validate()?;
        self.trial.recording = None;
        self.trial.saved = Some(result.clone());
        Ok(result)
    }
    pub fn replay_actions(&mut self, scene: &str, tape: Arc<ActionReplay>) -> io::Result<()> {
        tape.validate()?;
        if self.runtime.app.time().tick != 0
            || scene != tape.scene
            || self.is_recording()
            || self.is_replaying()
        {
            return Err(invalid(
                "Play the recording from the start of the matching scene",
            ));
        }
        let actors = tape
            .channels
            .iter()
            .map(|c| Ok((c.actor, c.input.playback(self.controls(c.actor)?, RATE)?)))
            .collect::<io::Result<BTreeMap<_, _>>>()?;
        if actors.keys().copied().ne(self.control_actors()) {
            return Err(invalid("Controlled actors differ from the recording"));
        }
        self.release_inputs();
        self.trial = Trial {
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
    pub fn take_control(&mut self) {
        self.trial.playback = None;
        self.release_inputs();
    }
    /// Take over a verified replay in place, retaining all input channels,
    /// checks and completed orders up to this simulation boundary. The source
    /// remains available until the branch finishes successfully.
    pub fn branch_recording(&mut self) -> io::Result<()> {
        let (Some(play), Some(tape)) = (&self.trial.playback, &self.trial.saved) else {
            return Err(invalid("Choose an active replay to branch"));
        };
        let at = self.runtime.app.time().tick;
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
            .map(|(&id, channel)| Ok((id, channel.fork_recording(self.controls(id)?)?)))
            .collect::<io::Result<BTreeMap<_, _>>>()?;
        let recording = Recording {
            scene: tape.scene.clone(),
            orders: tape.orders[..play.next_order].to_vec(),
            checks: tape.checks[..at as usize].to_vec(),
            actors,
            overflow: false,
        };
        self.take_control();
        self.trial.recording = Some(recording);
        Ok(())
    }
    pub fn cancel_recording(&mut self) {
        self.trial.recording = None;
    }
    pub(super) fn before_actions(&mut self) -> io::Result<()> {
        if !self.is_replaying() {
            return Ok(());
        }
        let tick = self.runtime.app.time().tick;
        let tape = self
            .recorded_actions()
            .ok_or_else(|| invalid("Missing input replay"))?;
        let Some(state) = self.trial.playback.as_mut() else {
            return Ok(());
        };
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
            let input = self
                .layer
                .entity(id)
                .and_then(|e| self.runtime.app.world.get_mut::<InputActions>(e))
                .ok_or_else(|| invalid("Recorded input actor disappeared"))?;
            play.queue(input)?;
        }
        for event in &tape.orders[begin..end] {
            match event.order {
                Order::Notify {
                    sender,
                    ref group,
                    value,
                    delivery,
                } => self.apply_group(sender, group, value, delivery)?,
                Order::Motion {
                    actor,
                    state,
                    direct,
                    reset,
                } => self.apply_motion(actor, state, direct, reset)?,
                Order::Move { actor, point } => {
                    let target = point.map(f64::from_bits);
                    let entity = self.ground_actor(&self.scene, target, Some(actor))?;
                    self.order_ground(entity, target)?;
                }
                Order::Cast { actor } => self.cast_actor(Some(actor))?,
                Order::Slot {
                    actor,
                    slot,
                    target,
                } => self.cast_slot(actor, slot, target)?,
                Order::Buy { actor, item } => self.edit_item(actor, item, None)?,
                Order::Equip {
                    actor,
                    item,
                    enabled,
                } => self.edit_item(actor, item, Some(enabled))?,
                Order::Choice {
                    actor,
                    beat,
                    accept,
                } => self.choose_dialogue(actor, beat, accept)?,
            }
        }
        Ok(())
    }
    pub(super) fn after_actions(&mut self) -> io::Result<()> {
        if let Some(r) = &mut self.trial.recording {
            if r.overflow {
                return Err(invalid("Input recording exceeded the command limit"));
            }
            let mut check = self.runtime.app.time().tick;
            for (&id, rec) in &mut r.actors {
                let e = self
                    .layer
                    .entity(id)
                    .ok_or_else(|| invalid("Input actor disappeared"))?;
                let w = &self.runtime.app.world;
                rec.push(
                    w.get::<InputActions>(e)
                        .ok_or_else(|| invalid("Input actions removed during recording"))?,
                )?;
                sample(&mut check, id, e, w);
            }
            sample_interactions(&mut check, &self.runtime.app.world);
            r.checks.push(check);
            let next = r
                .actors
                .values()
                .map(InputRecorder::run_count)
                .sum::<usize>()
                + r.actors.len();
            if r.checks.len() == InputRecording::MAX_TICKS as usize || next > MAX_RUNS {
                self.finish_recording()?;
                self.pause_after_step();
            }
        } else if let (Some(p), Some(tape)) = (&self.trial.playback, &self.trial.saved) {
            let tick = self.runtime.app.time().tick;
            let mut check = tick;
            for &id in p.actors.keys() {
                let actor = self
                    .entity(id)
                    .ok_or_else(|| invalid("Input actor disappeared"))?;
                sample(&mut check, id, actor, &self.runtime.app.world);
            }
            sample_interactions(&mut check, &self.runtime.app.world);
            if tape.checks.get(tick.saturating_sub(1) as usize) != Some(&check) {
                return Err(invalid(&format!(
                    "First control replay difference at frame {tick}"
                )));
            }
            if tick == u64::from(tape.ticks) {
                self.take_control();
                self.pause_after_step();
            }
        }
        Ok(())
    }
}

// A cheap per-step comparison of controlled actors. Full save equality
// remains a separate preflight check. No input layout or device identity
// contributes to the sample.
fn sample(check: &mut u64, id: u32, actor: xrack_ecs::Entity, world: &super::World) {
    let mut add = |value: u64| *check = (*check ^ value).wrapping_mul(0x100000001b3);
    add(u64::from(id));
    if let Some(pose) = world.get::<super::LocalTransform>(actor) {
        for v in pose.0.coefficients() {
            add(v.to_bits());
        }
    }
    if let Some(style) = world.get::<Appearance>(actor) {
        for v in [style.yaw, style.scale, style.pitch, style.roll] {
            add(v as u64);
        }
    }
    if let Some(v) = world.get::<Vitals>(actor) {
        for n in [v.health, v.mana, v.cooldown, v.casting, v.hurt] {
            add(n.into());
        }
    }
    if let Some(s) = world.get::<super::Swing>(actor) {
        for state in [
            s.started,
            s.slot.into(),
            s.target.into(),
            s.frame.to_bits(),
            u64::from(s.hit),
            s.queued.map_or(u64::MAX, u64::from),
        ] {
            add(state);
        }
    }
    if let Some(s) = world.get::<super::Stagger>(actor) {
        add(s.until);
    }
    if let Some(timers) = world.get::<super::SlotTimers>(actor) {
        for remaining in &timers.remaining {
            add((*remaining).into());
        }
    }
    if let Some(focus) = world.get::<super::Engagement>(actor) {
        add(focus.target.into());
        add(focus.returning.into());
    }
    if let Some(m) = world.get::<xrack_game::physics::CharacterMotor>(actor)
        && let Some(status) = m.status
    {
        let state = status.state;
        add(status.support_id.into());
        add(state.jumps as u64);
        add(state.air_count as u64);
        add(state.wall_count as u64);
        add(u64::from(state.grounded)
            | u64::from(state.hit_wall) << 1
            | u64::from(state.hit_ceiling) << 2
            | u64::from(state.wall_sliding) << 3
            | u64::from(state.climbing) << 4);
        for v in status.velocity {
            add(v.to_bits());
        }
    }
    if let Some(player) = world.get::<super::Player>(actor) {
        add(player.node.into());
        add(player.prior_node.into());
        add(player.ticks.into());
    }
    if let Some(sprite) = world.get::<Flipbook>(actor) {
        add(sprite.frame().into());
        add(sprite.elapsed);
        add(sprite.speed as u64);
        add(sprite.subtick.into());
        add(u64::from(sprite.pending_start)
            | u64::from(sprite.completed) << 1
            | u64::from(sprite.playing) << 2);
        for byte in sprite.active.as_bytes() {
            add((*byte).into());
        }
    }
    if let Some(c) = world.get::<xrack_game::platform::PlatformController2D>(actor)
        && let Some(status) = &c.state
    {
        let m = &status.motion;
        add(m.jump_count as u64);
        add(m.air_jump_count as u64);
        add(status.floor as u64);
        add(u64::from(status.grounded));
        add(m.velocity.x.0.to_bits());
        add(m.velocity.y.0.to_bits());
        for s in [&m.supporting_platform, &m.climbing_ladder] {
            add(s.len() as u64);
            for v in s.bytes() {
                add(v.into());
            }
        }
    }
}

/// An unowned gate or sensor may change state without moving any player.
/// Fold gameplay observations in stable scene order, never ECS slot order.
fn sample_interactions(check: &mut u64, world: &super::World) {
    use xrack_game::physics::{
        Area2D, Area3D, AreaEvent2D, AreaEvent3D, AreaPhase, Collider2D, CollisionLayers,
        RayCast2D, RayCast3D,
    };
    let mut add = |n: u64| *check = (*check ^ n).wrapping_mul(0x100000001b3);
    for message in world.current_events::<xrack_game::groups::GroupMessage>() {
        for actor in [message.sender, message.recipient] {
            add(world.get::<Placement>(actor).map_or(0, |p| p.id as u64));
        }
        add(message.group.len() as u64);
        for byte in message.group.bytes() {
            add(byte.into());
        }
        add(message.value as u64);
    }
    if let Some(facts) = world.resource::<super::Facts>() {
        for pair in &facts.entries {
            add(pair.key.len() as u64);
            for byte in pair.key.bytes() {
                add(byte.into());
            }
            add(pair.value as u64);
        }
    }
    for (actor, bag) in world.ordered::<super::Inventory>() {
        let Some(placement) = world.get::<Placement>(actor) else {
            continue;
        };
        add(placement.id.into());
        add(bag.capacity.into());
        add(bag.stacks.len() as u64);
        for item in &bag.stacks {
            for n in [
                item.item.id,
                item.item.slot,
                item.item.power,
                item.item.armor,
                item.item.limit,
                item.count,
            ] {
                add(n.into());
            }
            add(u64::from(item.equipped));
        }
    }
    let ray_settings = |tag: u64,
                        enabled: bool,
                        filter: &xrack_game::physics::RayFilter,
                        add: &mut dyn FnMut(u64)| {
        add(tag | u64::from(enabled) | (u64::from(filter.exclude_parent) << 1));
        add(filter.exceptions.len() as u64);
        for reference in &filter.exceptions {
            add(reference.id().unwrap_or_default().into());
        }
    };
    let mut observations = BTreeMap::new();
    for actor in world
        .query::<Area2D>()
        .map(|(e, _)| e)
        .chain(world.query::<RayCast2D>().map(|(e, _)| e))
        .chain(world.query::<Area3D>().map(|(e, _)| e))
        .chain(world.query::<RayCast3D>().map(|(e, _)| e))
        .chain(world.query::<Collider2D>().map(|(e, _)| e))
        .chain(world.query::<CollisionLayers>().map(|(e, _)| e))
    {
        if let Some(p) = world.get::<Placement>(actor) {
            observations.insert(p.id, actor);
        }
    }
    for (id, e) in observations {
        add(id.into());
        let f = CollisionLayers::of(world, e);
        add(u64::from(f.layer) << 32 | u64::from(f.mask));
        if let Some(solid) = world.get::<Collider2D>(e) {
            add(0x100 | u64::from(solid.enabled));
        }
        if let Some(area) = world.get::<Area2D>(e) {
            add(0x200 | u64::from(area.monitoring) | (u64::from(area.monitorable) << 1));
            add(area.members().len() as u64);
            for target in area.members() {
                add(u64::from(target.id) << 1 | u64::from(target.area));
            }
        }
        if let Some(ray) = world.get::<RayCast2D>(e) {
            ray_settings(0x300, ray.enabled, &ray.filter, &mut add);
            if let Some(report) = ray.result {
                add(u64::from(report.hit.target.id) << 1 | u64::from(report.hit.target.area));
                for v in report.point.into_iter().chain(report.hit.contact.normal) {
                    add(v.to_bits());
                }
            }
        }
        if let Some(area) = world.get::<Area3D>(e) {
            add(0x600 | u64::from(area.monitoring) | u64::from(area.monitorable) << 1);
            add(area.members().len() as u64);
            for target in area.members() {
                add(u64::from(target.id) << 1 | u64::from(target.area));
            }
        }
        if let Some(ray) = world.get::<RayCast3D>(e) {
            ray_settings(0x700, ray.enabled, &ray.filter, &mut add);
            if let Some(hit) = ray.result {
                add(u64::from(hit.target.id) << 1 | u64::from(hit.target.area));
                for v in hit.point.into_iter().chain(hit.normal) {
                    add(v.to_bits());
                }
            }
        }
    }
    for event in world.current_events::<AreaEvent2D>() {
        if let Some(owner) = world.get::<Placement>(event.observer) {
            add(match event.phase {
                AreaPhase::Exited => 0x401,
                AreaPhase::Entered => 0x402,
                AreaPhase::Crossed => 0x403,
            });
            add(owner.id.into());
            add(u64::from(event.target.id) << 1 | u64::from(event.target.area));
        }
    }
    for event in world.current_events::<AreaEvent3D>() {
        if let Some(owner) = world.get::<Placement>(event.observer) {
            add(match event.phase {
                AreaPhase::Exited => 0x801,
                AreaPhase::Entered => 0x802,
                AreaPhase::Crossed => 0x803,
            });
            add(owner.id.into());
            add(u64::from(event.target.id) << 1 | u64::from(event.target.area));
        }
    }
    for marker in world.current_events::<xrack_game::atlas::SpriteMarker>() {
        if let Some(owner) = world.get::<Placement>(marker.actor) {
            add(0x500);
            add(owner.id.into());
            add(marker.frame.into());
            add(marker.count);
            for &b in marker.name.as_bytes() {
                add(b.into());
            }
        }
    }
}
