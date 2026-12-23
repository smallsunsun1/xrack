//! Optional fixed-step gameplay load on the existing city's GPU actor slots.
//! Local datagrams exercise the replication codec, not a network transport.
use super::{City, Result};
use std::{sync::Arc, time::Duration};
use xrack_ecs::{Entity, EntityRef};
use xrack_game::{
    GameApp, GameSession,
    animation::{Animator, AnimatorPlugin},
    brain::{Blackboard, Brain, BrainPlugin, Condition, Rule, Task},
    combat::{Attributes, CombatPlugin, Skill},
    content::mix::{Mixer, Voice},
    effects::{Cue, Feedback, FeedbackEvent, FeedbackPlugin, Trigger},
    map::Placement,
    network::snapshots::{Inbox, MAX_DATAGRAM, Motion, Outbox},
    partition::{CellPlan, SimulationBudget, SimulationTier, StreamingSource},
    physics::{Body, BodyMode, CharacterMotor, Grounding, PhysicsBridge, Shape},
    replication::NetId,
    transform::{GlobalTransform, LocalTransform},
};
use xrack_runtime::Vector3D;

const STEP: Duration = Duration::from_nanos(16_666_667);
struct Agent {
    entity: Entity,
    group: usize,
    slot: usize,
    sent: [f32; 3],
    on_road: bool,
}

struct TimedPhysics {
    bridge: PhysicsBridge,
    elapsed: Duration,
}
impl xrack_game::GameHost for TimedPhysics {
    fn shutdown(&mut self) {
        self.bridge.shutdown();
    }
    fn physics(
        &mut self,
        world: &mut xrack_ecs::World,
        time: xrack_game::FixedTime,
    ) -> std::result::Result<(), xrack_game::GameError> {
        let start = Instant::now();
        self.bridge.physics(world, time)?;
        self.elapsed = start.elapsed();
        Ok(())
    }
}

/// All times are host wall time. Only the simulation phases add up to
/// gameplay_ns. The worker start delay may overlap the rendering thread.
#[derive(Clone, Copy, Default)]
pub(super) struct Phases {
    pub dispatch: u64,
    pub ecs: u64,
    pub physics: u64,
    pub replication: u64,
    pub audio: u64,
    pub publish: u64,
}
impl Phases {
    pub fn elapsed(self) -> u64 {
        self.ecs + self.physics + self.replication + self.audio + self.publish
    }
}

struct Simulation {
    app: GameApp<TimedPhysics>,
    agents: Vec<Agent>,
    mixer: Mixer,
    clip: Arc<[f32]>,
    wire: Outbox,
    inbox: Inbox,
    lost_every: u32,
    packets: u64,
    lost: u64,
    bytes: u64,
    voices: u64,
    cells: CellPlan,
    budget: SimulationBudget,
    road: Option<Entity>,
    contacts: u64,
    ascents: u64,
}
impl Simulation {
    fn new(actors: Vec<ActorSlot>, config: Config) -> Result<Self> {
        let Config {
            count,
            lost_every,
            stair_sweeps,
            step_requires_support,
            terrain,
            parallel,
            workers,
        } = config;
        const HALF_HEIGHT: f64 = 0.88;
        const RISE: f64 = 0.22;
        let gravity = Vector3D::new(0., if terrain { -9.81 } else { 0. }, 0.);
        let mut app = GameApp::with_host(
            STEP,
            TimedPhysics {
                bridge: PhysicsBridge::new(gravity, STEP)?,
                elapsed: Duration::ZERO,
            },
        )?;
        // The load is intentionally collision-only. Keep the same draw list,
        // light count, camera, and vertex budgets as the original street.
        app.host.bridge.set_simultaneous_characters(parallel);
        app.host.bridge.set_character_worker_limit(workers);
        let crossings = std::array::from_fn::<_, 20, _>(|i| -6. - i as f64 * 18.);
        let road = terrain.then(|| {
            let road = app.world.spawn((
                LocalTransform::at(0., -0.5, -180.),
                Body::new(BodyMode::Fixed, Shape::Box(Vector3D::new(32., 1., 400.))),
            ));
            for z in crossings {
                app.world.spawn((
                    LocalTransform::at(0., RISE / 2., z),
                    Body::new(BodyMode::Fixed, Shape::Box(Vector3D::new(26., RISE, 3.))),
                ));
            }
            road
        });
        let goal = Placement {
            id: 1,
            kind: "goal".into(),
            at: [0, 0],
        };
        app.world
            .spawn((goal, LocalTransform::at(0., 0., 0.), Attributes::default()));
        let mut agents = Vec::new();
        for ActorSlot {
            group,
            slot,
            position,
        } in actors
        {
            let [x, y, z] = position.map(f64::from);
            let y = if terrain {
                HALF_HEIGHT
                    + 0.01
                    + if crossings.iter().any(|at| (at - z).abs() < 1.85) {
                        RISE
                    } else {
                        0.
                    }
            } else {
                y
            };
            let e = app.world.spawn((
                Placement {
                    id: agents.len() as u32 + 2,
                    kind: "walker".into(),
                    at: [0, 0],
                },
                LocalTransform::at(x, y, z),
                Attributes::default(),
                Skill {
                    target: EntityRef::new(1),
                    range: 1,
                    ..Default::default()
                },
                Brain {
                    rules: vec![Rule::new(Condition::Always, Task::Seek)],
                    ..Default::default()
                },
                Blackboard::default(),
                CharacterMotor {
                    step_height: (!stair_sweeps).then_some(0.),
                    step_requires_support,
                    ..Default::default()
                },
                Animator {
                    stride_ticks: 8,
                    ..Default::default()
                },
            ));
            app.world
                .insert(
                    e,
                    Feedback {
                        cues: vec![Cue {
                            trigger: Trigger::Step,
                            sound: 1,
                            particles: 1,
                        }],
                    },
                )
                .map_err(|_| "Missing actor for feedback")?;
            agents.push(Agent {
                entity: e,
                slot,
                group,
                sent: position,
                on_road: false,
            });
        }
        if agents.len() != count {
            return Err("Not enough visible actor groups for gameplay agents".into());
        }
        app.add_plugin(CombatPlugin)?
            .add_plugin(BrainPlugin)?
            .add_plugin(AnimatorPlugin)?
            .add_plugin(FeedbackPlugin)?;
        let mut inbox = Inbox::new(1);
        inbox.set_history(8)?;
        Ok(Self {
            app,
            agents,
            mixer: Mixer::new(48000, 1, 32)?,
            clip: Arc::from([0.05f32; 256]),
            wire: Outbox::new(1),
            inbox,
            cells: CellPlan::build(
                &[StreamingSource {
                    center: [0, 0],
                    full: 0,
                    reduced: 1,
                    background: 4,
                    retain: 4,
                }],
                [],
            )?,
            budget: Default::default(),
            packets: 0,
            lost_every,
            lost: 0,
            voices: 0,
            bytes: 0,
            road,
            contacts: 0,
            ascents: 0,
        })
    }

    fn step(&mut self, requested: Instant) -> Result<Output> {
        let begin = Instant::now();
        for a in &self.agents {
            let [x, _, z] = a.sent;
            let cell = [(x / 32.).round() as i64, (z / 32.).round() as i64];
            let tier = match self.cells.tier(cell) {
                Some(SimulationTier::Full) => 0,
                Some(SimulationTier::Reduced) => 1,
                _ => 2,
            };
            self.app
                .world
                .get_mut::<Blackboard>(a.entity)
                .ok_or("Missing blackboard")?
                .interval = self.budget.periods[tier];
        }
        let tick = self.app.step_checked()?.tick;
        let simulated = Instant::now();
        for (i, a) in self.agents.iter_mut().enumerate() {
            let pt = self
                .app
                .world
                .get::<GlobalTransform>(a.entity)
                .ok_or("Missing transform")?
                .current
                .origin();
            let mut position = [pt.x as f32, pt.y as f32, pt.z as f32];
            if let Some(road) = self.road {
                // Renderer poses use the foot of the capsule.
                position[1] -= 0.88;
                if let Some(support) = self
                    .app
                    .world
                    .get::<Grounding>(a.entity)
                    .filter(|g| g.grounded)
                    .and_then(|g| g.support)
                {
                    self.contacts += 1;
                    self.ascents += u64::from(a.on_road && support != road);
                    a.on_road = support == road;
                }
            }
            self.wire.offer(
                Motion {
                    id: NetId(i as u64 + 1),
                    position,
                    tick,
                    velocity: std::array::from_fn(|k| position[k] - a.sent[k]),
                },
                1,
            )?;
            a.sent = position;
        }
        for packet in self.wire.drain_packets(MAX_DATAGRAM, usize::MAX) {
            self.packets += 1;
            if self.lost_every != 0 && self.packets.is_multiple_of(u64::from(self.lost_every)) {
                self.lost += 1;
                continue;
            }
            let report = self.inbox.apply(&packet, tick..=tick, |id| {
                id.0 > 0 && id.0 <= self.agents.len() as u64
            })?;
            self.bytes += report.bytes as u64;
        }
        let mut poses = Vec::with_capacity(self.agents.len());
        for (offset, a) in self.agents.iter().enumerate() {
            let id = NetId(offset as u64 + 1);
            if let Some(position) = self.inbox.sample(id, tick.saturating_sub(2), 0., 2) {
                poses.push(ActorSlot {
                    group: a.group,
                    slot: a.slot,
                    position,
                });
            }
        }
        let replicated = Instant::now();
        for event in self.app.world.current_events::<FeedbackEvent>() {
            self.voices += 1;
            self.mixer.enqueue_feedback(
                self.voices,
                event,
                STEP,
                Voice {
                    mono: self.clip.clone(),
                    position: [0.; 3],
                    gain: 1.,
                    radius: 64.,
                    obstruction: 0.,
                    bus: 0,
                    repeat: false,
                },
            )?;
        }
        let mut samples = [[0.; 2]; 800];
        self.mixer.render([0.; 3], [1., 0., 0.], &mut samples)?;
        std::hint::black_box(samples);
        Ok(Output {
            requested,
            phases: Phases {
                dispatch: super::ns(begin.saturating_duration_since(requested)),
                ecs: super::ns((simulated - begin).saturating_sub(self.app.host.elapsed)),
                physics: super::ns(self.app.host.elapsed),
                replication: super::ns(replicated - simulated),
                audio: super::ns(replicated.elapsed()),
                publish: 0,
            },
            poses,
            stats: Stats {
                agents: self.agents.len(),
                tick,
                voices: self.voices,
                packets: self.packets,
                lost: self.lost,
                bytes: self.bytes,
                contacts: self.contacts,
                ascents: self.ascents,
            },
        })
    }
}

use std::time::Instant;
use xrack_game::session::StepWorker;

pub(super) struct Config {
    pub count: usize,
    pub lost_every: u32,
    pub stair_sweeps: bool,
    pub step_requires_support: bool,
    pub terrain: bool,
    pub parallel: bool,
    pub workers: Option<std::num::NonZeroUsize>,
}
struct ActorSlot {
    group: usize,
    slot: usize,
    position: [f32; 3],
}
#[derive(Default)]
struct Stats {
    agents: usize,
    tick: u64,
    voices: u64,
    packets: u64,
    lost: u64,
    bytes: u64,
    contacts: u64,
    ascents: u64,
}
struct Output {
    requested: Instant,
    phases: Phases,
    poses: Vec<ActorSlot>,
    stats: Stats,
}

enum Mode {
    Inline(Box<Simulation>),
    Overlap(StepWorker<Instant, Output>),
}

pub(super) struct Driver {
    mode: Mode,
    updates: u64,
    latest: Stats,
    ready: Option<Output>,
}
impl Driver {
    pub fn new(
        city: &City,
        config: Config,
        runtime: Option<&tokio::runtime::Handle>,
    ) -> Result<Self> {
        let mut actors = Vec::with_capacity(config.count);
        for (group, g) in city
            .groups
            .iter()
            .enumerate()
            .filter(|(_, g)| matches!(g.name, "pedestrians" | "crowd"))
        {
            for (slot, actor) in g
                .frame
                .actors
                .iter()
                .enumerate()
                .take(config.count - actors.len())
            {
                actors.push(ActorSlot {
                    group,
                    slot,
                    position: actor.position,
                });
            }
        }
        let mode = if let Some(runtime) = runtime {
            let mut worker = StepWorker::spawn(
                runtime,
                move || {
                    Simulation::new(actors, config)
                        .map_err(|e| std::io::Error::other(e.to_string()))
                },
                |sim, at| {
                    sim.step(at)
                        .map_err(|e| std::io::Error::other(e.to_string()))
                },
            );
            worker.submit(Instant::now())?;
            Mode::Overlap(worker)
        } else {
            Mode::Inline(Box::new(Simulation::new(actors, config)?))
        };
        Ok(Self {
            mode,
            updates: 0,
            latest: Default::default(),
            ready: None,
        })
    }
    /// Collect simulation results before the final camera input sample.
    pub fn collect(&mut self) -> Result {
        if let Mode::Overlap(worker) = &mut self.mode {
            self.ready = Some(
                worker
                    .receive(Duration::from_secs(30))?
                    .ok_or("Simulation timeout")?,
            );
        }
        Ok(())
    }
    pub fn apply(&mut self, city: &mut City) -> Result<(Phases, Instant)> {
        let output = match &mut self.mode {
            Mode::Inline(sim) => sim.step(Instant::now())?,
            Mode::Overlap(_) => self.ready.take().ok_or("Missing simulation result")?,
        };
        if output.stats.tick != self.latest.tick + 1 {
            return Err("Out-of-order simulation result".into());
        }
        let start = Instant::now();
        let mut edits = Vec::new();
        for batch in output.poses.chunk_by(|a, b| a.group == b.group) {
            let group = &mut city.groups[batch[0].group];
            edits.clear();
            for a in batch {
                let mut actor = group.frame.actors[a.slot];
                if actor.position != a.position {
                    actor.position = a.position;
                    edits.push((a.slot, actor, Default::default()));
                }
            }
            self.updates += group.gpu.update_actors(&edits)? as u64;
            for &(slot, actor, _) in &edits {
                group.frame.actors[slot] = actor;
            }
        }
        self.latest = output.stats;
        Ok((
            Phases {
                publish: super::ns(start.elapsed()),
                ..output.phases
            },
            output.requested,
        ))
    }
    /// Start one independent AI step after publishing the current poses.
    pub fn advance(&mut self) -> Result {
        if let Mode::Overlap(worker) = &mut self.mode {
            worker.submit(Instant::now())?;
        }
        Ok(())
    }
    pub fn report(&self) {
        let s = &self.latest;
        println!(
            "gameplay_agents={} fixed_ticks={} gpu_pose_updates={} mixed_voices={} packets={} dropped={} delivered_bytes={} ground_contacts={} crossing_ascents={}",
            s.agents,
            s.tick,
            self.updates,
            s.voices,
            s.packets,
            s.lost,
            s.bytes,
            s.contacts,
            s.ascents
        );
    }
}
