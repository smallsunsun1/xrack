use super::{
    Bundle, Component, Entity, Query, Resource, Revision, World,
    query::{self, Access, Columns, Split},
};
use crate::params::{self, Loan, ResourceAccess};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::runtime::Handle;
mod dispatch;
mod dynamic;
#[cfg(all(test, feature = "derive"))]
mod dynamic_tests;
pub use dynamic::QueryBatch;
mod plan;
#[cfg(all(test, feature = "derive"))]
mod regions_tests;

type Deferred = Box<dyn FnOnce(&mut World) + Send>;

/// Structural edits are committed in submission order. A stale target is
/// ignored, even if a previous command has already reused its slot.
#[derive(Default)]
pub struct Commands(Vec<Deferred>);

impl Commands {
    pub fn defer(&mut self, edit: impl FnOnce(&mut World) + Send + 'static) {
        self.0.push(Box::new(edit))
    }
    pub fn spawn<B: Bundle>(&mut self, bundle: B) {
        self.defer(move |world| {
            world.spawn(bundle);
        })
    }
    pub fn despawn(&mut self, id: Entity) {
        self.defer(move |world| {
            world.despawn(id);
        })
    }
    pub fn insert<T: Component>(&mut self, id: Entity, value: T) {
        self.defer(move |world| {
            let _ = world.insert(id, value);
        })
    }
    pub fn remove<T: Component>(&mut self, id: Entity) {
        self.defer(move |world| {
            world.remove::<T>(id);
        })
    }
    pub fn insert_resource<T: Resource>(&mut self, value: T) {
        self.defer(move |world| {
            world.insert_resource(value);
        })
    }
    pub(crate) fn append(&mut self, other: &mut Self) {
        self.0.append(&mut other.0);
    }
    pub fn apply(&mut self, world: &mut World) {
        for edit in self.0.drain(..) {
            edit(world)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Execution {
    #[default]
    Serial,
    /// Run adjacent whole-world readers or independent typed queries in
    /// parallel. Whole-world writers remain exclusive. Publication is ordered.
    Parallel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduleError {
    Duplicate(&'static str),
    DuplicateSet(&'static str),
    MissingSet(&'static str),
    SetCycle(&'static str),
    BackwardDependency {
        system: &'static str,
        dependency: &'static str,
    },
    Missing {
        system: &'static str,
        dependency: &'static str,
    },
    Cycle(&'static str),
    DuplicateComponent {
        system: &'static str,
        component: &'static str,
    },
}
impl std::fmt::Display for ScheduleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid system schedule: {self:?}")
    }
}
impl std::error::Error for ScheduleError {}

type Dynamic =
    dyn FnMut(&mut World, Revision, Execution, Option<&Handle>, &mut Commands) + Send + Sync;
type Writer = dyn FnMut(&mut World, &mut Commands) + Send + Sync;
type Reader = dyn Fn(&World, &mut Commands) + Send + Sync;
type Visit = dyn Fn(Columns<'_>, &mut Commands, bool, &mut [Loan]) -> (usize, usize) + Send + Sync;
type Filtered = dyn FnMut(&mut World, Revision, &mut Commands) -> usize + Send + Sync;
#[derive(Default, Clone, Copy)]
struct Cursor {
    components: Revision,
    resources: crate::ResourceRevision,
}
impl Cursor {
    fn capture(world: &World) -> Self {
        Self {
            components: world.revision(),
            resources: world.resource_revision(),
        }
    }
}
type Condition = dyn Fn(&World, Cursor) -> bool + Send + Sync;

enum Operation {
    Write(Box<Writer>),
    Dynamic(Box<Dynamic>),
    Read(Arc<Reader>),
    Filtered {
        access: Vec<Access>,
        kernel: crate::disjoint::Kernel,
        serial: Box<Filtered>,
    },
    Query {
        resources: Vec<ResourceAccess>,
        access: Vec<Access>,
        // Multi-query systems schedule the union but retain the original
        // tuples for layout preparation (each has its own lead and filters).
        views: Option<Box<[Vec<Access>]>>,
        batching: Option<crate::BatchingStrategy>,
        kernel: Option<crate::disjoint::Kernel>,
        visit: Arc<Visit>,
    },
}

impl Operation {
    fn layout_requests(&self) -> impl Iterator<Item = crate::archetype::LayoutRequest<'_>> {
        let mut views: &[Vec<Access>] = &[];
        let single: Option<crate::archetype::LayoutRequest<'_>> = match self {
            Self::Query {
                views: Some(queries),
                ..
            } => {
                views = queries;
                None
            }
            Self::Query {
                access, batching, ..
            } => Some((access, Some(batching.unwrap_or_default()), None)),
            Self::Filtered { access, kernel, .. } => Some((
                access,
                Some(crate::BatchingStrategy::default()),
                Some(&kernel.pattern),
            )),
            _ => None,
        };
        single.into_iter().chain(views.iter().map(|access| {
            (
                access.as_slice(),
                Some(crate::BatchingStrategy::default()),
                None,
            )
        }))
    }
    fn resources(&self) -> &[ResourceAccess] {
        match self {
            Self::Query { resources, .. } => resources,
            _ => &[],
        }
    }
    fn region(&self) -> Option<(&[Access], &crate::disjoint::Kernel)> {
        match self {
            Self::Query {
                access,
                kernel: Some(kernel),
                ..
            }
            | Self::Filtered { access, kernel, .. } => Some((access, kernel)),
            _ => None,
        }
    }
    fn complementary(&self, other: &Self) -> bool {
        let (Some((a, left)), Some((b, right))) = (self.region(), other.region()) else {
            return false;
        };
        a.iter().any(|x| b.iter().any(|y| x.conflicts(*y))) && left.pattern.disjoint(&right.pattern)
    }
}

/// Ordered publication boundaries for a fixed simulation step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Input,
    PreUpdate,
    #[default]
    Update,
    Physics,
    PostUpdate,
    Extract,
}

/// A named group within one stage. A dependency on a set waits for all its
/// members. An optional predicate runs once before its first member.
pub struct SystemSet {
    name: &'static str,
    stage: Stage,
    after: Vec<&'static str>,
    condition: Option<Box<SetCondition>>,
}
type SetCondition = dyn Fn(&World) -> bool + Send + Sync;
impl SystemSet {
    pub fn new(name: &'static str, stage: Stage) -> Self {
        Self {
            name,
            stage,
            after: vec![],
            condition: None,
        }
    }
    pub fn after(mut self, name: &'static str) -> Self {
        self.after.push(name);
        self
    }
    pub fn run_if(mut self, condition: impl Fn(&World) -> bool + Send + Sync + 'static) -> Self {
        self.condition = Some(match self.condition {
            Some(first) => Box::new(move |w| first(w) && condition(w)),
            None => Box::new(condition),
        });
        self
    }
}

#[derive(Clone, Copy)]
enum Location {
    Single(Stage),
    Set(&'static str),
}
impl Default for Location {
    fn default() -> Self {
        Self::Single(Stage::Update)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SystemTiming {
    /// Actual worker start, never the point at which the task was queued.
    pub started: Option<Instant>,
    pub worker: Option<std::thread::ThreadId>,
    pub name: &'static str,
    pub stage: Stage,
    pub set: Option<&'static str>,
    pub wave: usize,
    pub batch: usize,
    pub skipped: bool,
    pub rows: Option<usize>,
    /// Number of row batches dispatched, including the coordinating thread.
    /// This is a work count, not a count of distinct OS threads.
    pub row_batches: usize,
    pub commands: usize,
    pub elapsed: Duration,
}

/// A reusable system definition. Use Schedule::system to register one with
/// a predicate, or Schedule::add, read and each for unconditional systems.
pub struct System {
    location: Location,
    operation: Operation,
    condition: Option<Box<Condition>>,
    last_run: Cursor,
}
impl System {
    pub fn in_stage(mut self, stage: Stage) -> Self {
        self.location = Location::Single(stage);
        self
    }
    pub fn in_set(mut self, name: &'static str) -> Self {
        self.location = Location::Set(name);
        self
    }

    pub fn write(run: impl FnMut(&mut World, &mut Commands) + Send + Sync + 'static) -> Self {
        Self {
            operation: Operation::Write(Box::new(run)),
            condition: None,
            last_run: Cursor::default(),
            location: Location::default(),
        }
    }
    pub fn read(run: impl Fn(&World, &mut Commands) + Send + Sync + 'static) -> Self {
        Self {
            operation: Operation::Read(Arc::new(run)),
            condition: None,
            last_run: Cursor::default(),
            location: Location::default(),
        }
    }
    /// Consume each retained event once with a cursor local to this system.
    /// Handlers may hold state and enqueue edits. Multiple subscribers do not
    /// consume one another's events.
    pub fn on<T: Send + Sync + 'static>(
        mut handler: impl FnMut(&World, &T, &mut Commands) + Send + Sync + 'static,
    ) -> Self {
        let mut reader = super::EventReader::<T>::default();
        Self::write(move |world, cmd| {
            for event in reader.read(world) {
                handler(world, event, cmd);
            }
        })
    }
    pub(crate) fn parameterized(
        resources: Vec<ResourceAccess>,
        access: Vec<Access>,
        views: Option<Box<[Vec<Access>]>>,
        visit: impl Fn(Columns<'_>, &mut Commands, bool, &mut [Loan]) -> (usize, usize)
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            operation: Operation::Query {
                access,
                resources,
                views,
                kernel: None,
                batching: None,
                visit: Arc::new(visit),
            },
            condition: None,
            last_run: Cursor::default(),
            location: Location::default(),
        }
    }
    pub(crate) fn structural(
        access: Vec<Access>,
        kernel: crate::disjoint::Kernel,
        serial: Box<Filtered>,
    ) -> Self {
        Self {
            operation: Operation::Filtered {
                access,
                kernel,
                serial,
            },
            condition: None,
            last_run: Cursor::default(),
            location: Location::default(),
        }
    }
    pub fn each<Q: Query>(
        run: impl for<'a> Fn(Entity, Q::Row<'a>, &mut Commands) + Send + Sync + 'static,
    ) -> Self {
        let run = Arc::new(run);
        Self {
            operation: Operation::Query {
                resources: Vec::new(),
                views: None,
                kernel: Q::row_kernel(run.clone()),
                access: Q::with_access(<[Access]>::to_vec),
                batching: None,
                visit: Arc::new(move |columns, commands, _, _| {
                    let n = Q::visit(columns, |id, row| run(id, row, commands));
                    (n, usize::from(n > 0))
                }),
            },
            condition: None,
            last_run: Cursor::default(),
            location: Location::default(),
        }
    }
    pub fn par_each<Q: query::ParallelQuery>(
        run: impl for<'a> Fn(Entity, Q::Row<'a>, &mut Commands) + Send + Sync + 'static,
    ) -> Self {
        Self::par_each_with::<Q>(crate::BatchingStrategy::default(), run)
    }
    pub fn par_each_with<Q: query::ParallelQuery>(
        strategy: crate::BatchingStrategy,
        run: impl for<'a> Fn(Entity, Q::Row<'a>, &mut Commands) + Send + Sync + 'static,
    ) -> Self {
        let run = Arc::new(run);
        Self {
            operation: Operation::Query {
                resources: Vec::new(),
                views: None,
                kernel: Q::row_kernel(run.clone()),
                access: Q::with_access(<[Access]>::to_vec),
                batching: Some(strategy),
                visit: Arc::new(move |columns, commands, parallel, _| {
                    if parallel {
                        Q::chunks(columns, commands, strategy, run.as_ref())
                    } else {
                        let n = Q::visit(columns, |id, row| run(id, row, commands));
                        (n, usize::from(n > 0))
                    }
                }),
            },
            condition: None,
            last_run: Cursor::default(),
            location: Location::default(),
        }
    }

    /// Predicates see all previous direct writes and earlier waves' commands.
    /// Chained conditions short-circuit. A skipped node still satisfies edges.
    pub fn run_if(self, condition: impl Fn(&World) -> bool + Send + Sync + 'static) -> Self {
        self.condition(move |w, _| condition(w))
    }

    /// Run on the first invocation, on world replacement, or after T was
    /// written, added or removed since the last successful invocation.
    /// Skipping a node keeps its cursor. Direct writes by this system are
    /// included in its cursor, deferred commands publish later.
    pub fn run_if_changed<T: Component>(self) -> Self {
        self.condition(|w, c| w.component_changed::<T>(c.components))
    }

    /// Run initially and when this particular resource is written or removed.
    pub fn run_if_resource_changed<T: Resource>(self) -> Self {
        self.condition(|w, c| w.resource_changed::<T>(c.resources))
    }

    fn condition(
        mut self,
        condition: impl Fn(&World, Cursor) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.condition = Some(match self.condition {
            Some(first) => {
                Box::new(move |world, last| first(world, last) && condition(world, last))
            }
            None => Box::new(condition),
        });
        self
    }
    fn run(
        &mut self,
        world: &mut World,
        cmd: &mut Commands,
        execution: Execution,
        runtime: Option<&Handle>,
    ) -> Outcome {
        if self
            .condition
            .as_ref()
            .is_some_and(|test| !test(world, self.last_run))
        {
            return Outcome::Skipped;
        }
        let parallel = execution == Execution::Parallel;
        let rows = match &mut self.operation {
            Operation::Dynamic(run) => {
                run(world, self.last_run.components, execution, runtime, cmd);
                None
            }
            Operation::Write(f) => {
                f(world, cmd);
                None
            }
            Operation::Read(f) => {
                f(world, cmd);
                None
            }
            Operation::Filtered { serial, .. } => {
                let n = serial(world, self.last_run.components, cmd);
                Some((n, usize::from(n > 0)))
            }
            Operation::Query {
                access,
                visit,
                resources,
                ..
            } => {
                if !params::ready(world, resources) {
                    return Outcome::Skipped;
                }
                Some(params::with_loans(world, resources, |w, values| {
                    visit(
                        Columns::local(
                            w,
                            access.iter().any(Access::writes),
                            self.last_run.components,
                        ),
                        cmd,
                        parallel,
                        values,
                    )
                }))
            }
        };
        self.last_run = Cursor::capture(world);
        Outcome::Ran(rows)
    }
}
enum Outcome {
    Skipped,
    Ran(Option<(usize, usize)>),
}

struct Node {
    name: &'static str,
    after: Vec<&'static str>,
    run: System,
}

struct Wave {
    reordered: bool,
    stage: Stage,
    order: Vec<usize>,
    batches: Vec<Batch>,
}
struct Batch {
    range: std::ops::Range<usize>,
    split: Option<Split>,
    complementary: bool,
}

/// An ordered group of systems eligible to execute together. The zero-based
/// wave number changes at a deferred command publication boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemBatch {
    pub stage: Stage,
    pub wave: usize,
    pub systems: Vec<&'static str>,
}

/// Dependency waves are computed before the first edit and cached until a
/// system is added. Dependencies are command visibility barriers.
#[derive(Default)]
pub struct Schedule {
    nodes: Vec<Node>,
    plan: Option<Vec<Wave>>,
    sets: Vec<SystemSet>,
    set_index: Vec<Option<usize>>,
    dependencies: Vec<Vec<&'static str>>,
    enabled: Vec<Option<bool>>,
    runtime: Option<Handle>,
    profiling: bool,
    timings: Vec<SystemTiming>,
    capture: Option<Vec<SystemTiming>>,
    execution: Execution,
}

impl Schedule {
    pub fn new() -> Self {
        Self::default()
    }
    /// Prefer the supplied host runtime. Without one, use the currently
    /// entered Tokio runtime or a lazily shared standalone blocking pool.
    pub fn set_runtime(&mut self, handle: Option<Handle>) {
        self.runtime = handle;
    }
    pub fn configure_set(&mut self, set: SystemSet) -> &mut Self {
        self.invalidate();
        self.sets.push(set);
        self
    }
    fn invalidate(&mut self) {
        self.plan = None;
        self.timings.clear();
    }
    pub fn set_profiling(&mut self, enabled: bool) {
        self.profiling = enabled;
        if !enabled {
            self.timings.clear();
            self.capture = None;
        }
    }
    /// One sample per system for its latest stage execution. Disabled by default.
    pub fn timings(&self) -> &[SystemTiming] {
        &self.timings
    }
    /// Include all fixed steps in one presentation interval. The ordinary
    /// timings() slice continues to expose only the latest stage execution.
    pub fn begin_timing_window(&mut self) {
        self.capture = self.profiling.then(Vec::new);
    }
    pub fn take_timing_window(&mut self) -> Vec<SystemTiming> {
        self.capture.take().unwrap_or_default()
    }
    /// Direct system and expanded set edges in the validated plan.
    pub fn dependencies(&self, name: &str) -> Option<&[&'static str]> {
        self.plan.as_ref()?;
        let index = self.nodes.iter().position(|n| n.name == name)?;
        Some(&self.dependencies[index])
    }
    pub fn set_execution(&mut self, execution: Execution) {
        if self.execution != execution {
            self.invalidate();
            self.execution = execution;
        }
    }
    pub fn add(
        &mut self,
        name: &'static str,
        after: &[&'static str],
        system: impl FnMut(&mut World, &mut Commands) + Send + Sync + 'static,
    ) -> &mut Self {
        self.system(name, after, System::write(system))
    }
    pub fn read(
        &mut self,
        name: &'static str,
        after: &[&'static str],
        system: impl Fn(&World, &mut Commands) + Send + Sync + 'static,
    ) -> &mut Self {
        self.system(name, after, System::read(system))
    }
    /// Register a stateful event reader. A dependency on the producer
    /// makes deferred events available within the same run.
    pub fn on<T: Send + Sync + 'static>(
        &mut self,
        name: &'static str,
        after: &[&'static str],
        handler: impl FnMut(&World, &T, &mut Commands) + Send + Sync + 'static,
    ) -> &mut Self {
        self.system(name, after, System::on(handler))
    }

    /// Run one callback per matched entity, in the first column's dense order.
    pub fn each<Q: Query>(
        &mut self,
        name: &'static str,
        after: &[&'static str],
        run: impl for<'a> Fn(Entity, Q::Row<'a>, &mut Commands) + Send + Sync + 'static,
    ) -> &mut Self {
        self.system(name, after, System::each::<Q>(run))
    }
    /// One or more writable columns followed by optional shared terms. The
    /// callback may run concurrently. Its deferred edits keep row order.
    pub fn par_each<Q: query::ParallelQuery>(
        &mut self,
        name: &'static str,
        after: &[&'static str],
        run: impl for<'a> Fn(Entity, Q::Row<'a>, &mut Commands) + Send + Sync + 'static,
    ) -> &mut Self {
        self.system(name, after, System::par_each::<Q>(run))
    }

    pub fn par_each_with<Q: query::ParallelQuery>(
        &mut self,
        name: &'static str,
        after: &[&'static str],
        strategy: crate::BatchingStrategy,
        run: impl for<'a> Fn(Entity, Q::Row<'a>, &mut Commands) + Send + Sync + 'static,
    ) -> &mut Self {
        self.system(name, after, System::par_each_with::<Q>(strategy, run))
    }
    pub fn system(&mut self, name: &'static str, after: &[&'static str], run: System) -> &mut Self {
        self.invalidate();
        self.nodes.push(Node {
            name,
            after: after.to_vec(),
            run,
        });
        self
    }
    /// Validate the complete plan, then run every stage in order.
    pub fn run(&mut self, world: &mut World) -> Result<(), ScheduleError> {
        self.execute(world, None, None, None)
    }
    /// Run one stage, for hosts with ordered work between stages. The host
    /// is responsible for running prerequisite stages first.
    pub fn run_stage(&mut self, stage: Stage, world: &mut World) -> Result<(), ScheduleError> {
        self.execute(world, Some(stage), None, None)
    }
}
