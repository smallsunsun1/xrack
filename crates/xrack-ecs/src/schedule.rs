use super::{Bundle, Component, Entity, Resource, World};
use std::collections::HashMap;
use std::thread;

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
    /// Read-only systems within a wave can run concurrently. All writers have
    /// exclusive access. Command publication is identical in both modes.
    Parallel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduleError {
    Duplicate(&'static str),
    Missing {
        system: &'static str,
        dependency: &'static str,
    },
    Cycle(&'static str),
}
impl std::fmt::Display for ScheduleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid system schedule: {self:?}")
    }
}
impl std::error::Error for ScheduleError {}

type Writer = dyn Fn(&mut World, &mut Commands) + Send + Sync;
type Reader = dyn Fn(&World, &mut Commands) + Send + Sync;
enum System {
    Write(Box<Writer>),
    Read(Box<Reader>),
}
struct Node {
    name: &'static str,
    after: Vec<&'static str>,
    run: System,
}

/// Dependency waves are computed before the first edit and cached until a
/// system is added. Dependencies are command visibility barriers.
#[derive(Default)]
pub struct Schedule {
    nodes: Vec<Node>,
    plan: Option<Vec<Vec<usize>>>,
    execution: Execution,
}

impl Schedule {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn set_execution(&mut self, execution: Execution) {
        self.execution = execution
    }
    pub fn add(
        &mut self,
        name: &'static str,
        after: &[&'static str],
        system: impl Fn(&mut World, &mut Commands) + Send + Sync + 'static,
    ) -> &mut Self {
        self.push(name, after, System::Write(Box::new(system)))
    }
    pub fn read(
        &mut self,
        name: &'static str,
        after: &[&'static str],
        system: impl Fn(&World, &mut Commands) + Send + Sync + 'static,
    ) -> &mut Self {
        self.push(name, after, System::Read(Box::new(system)))
    }
    fn push(&mut self, name: &'static str, after: &[&'static str], run: System) -> &mut Self {
        self.plan = None;
        self.nodes.push(Node {
            name,
            after: after.to_vec(),
            run,
        });
        self
    }
    pub fn validate(&mut self) -> Result<(), ScheduleError> {
        if self.plan.is_some() {
            return Ok(());
        }
        let mut indices = HashMap::new();
        for (i, node) in self.nodes.iter().enumerate() {
            if indices.insert(node.name, i).is_some() {
                return Err(ScheduleError::Duplicate(node.name));
            }
        }
        let mut edges = vec![Vec::new(); self.nodes.len()];
        let mut counts = vec![];
        let mut ready = vec![];
        for (i, node) in self.nodes.iter().enumerate() {
            counts.push(node.after.len());
            if node.after.is_empty() {
                ready.push(i)
            }
            for &dependency in &node.after {
                let Some(&prev) = indices.get(dependency) else {
                    return Err(ScheduleError::Missing {
                        system: node.name,
                        dependency,
                    });
                };
                edges[prev].push(i);
            }
        }
        let mut waves = vec![];
        while !ready.is_empty() {
            let wave = std::mem::take(&mut ready);
            for &i in &wave {
                for &next in &edges[i] {
                    counts[next] -= 1;
                    if counts[next] == 0 {
                        ready.push(next)
                    }
                }
            }
            ready.sort_unstable();
            waves.push(wave);
        }
        if let Some(i) = counts.iter().position(|&n| n > 0) {
            return Err(ScheduleError::Cycle(self.nodes[i].name));
        }
        self.plan = Some(waves);
        Ok(())
    }
    pub fn run(&mut self, world: &mut World) -> Result<(), ScheduleError> {
        self.validate()?;
        let mut commands = Commands::default();
        for wave in self.plan.iter().flatten() {
            let mut rest = &wave[..];
            while let Some((&idx, tail)) = rest.split_first() {
                match &self.nodes[idx].run {
                    System::Write(f) => {
                        f(world, &mut commands);
                        rest = tail;
                    }
                    System::Read(f) => {
                        let n = if self.execution == Execution::Parallel {
                            rest.iter()
                                .take_while(|&&i| matches!(self.nodes[i].run, System::Read(_)))
                                .count()
                        } else {
                            1
                        };
                        if n == 1 {
                            f(world, &mut commands)
                        } else {
                            self.run_readers(&rest[..n], world, &mut commands)
                        }
                        rest = &rest[n..];
                    }
                }
            }
            commands.apply(world);
        }
        Ok(())
    }
    fn run_readers(&self, indices: &[usize], world: &World, commands: &mut Commands) {
        let limit = thread::available_parallelism().map_or(1, usize::from);
        let mut outputs: Vec<_> = indices.iter().map(|_| Commands::default()).collect();
        let size = indices.len().div_ceil(limit);
        thread::scope(|scope| {
            for (batch, out) in indices.chunks(size).zip(outputs.chunks_mut(size)) {
                scope.spawn(move || {
                    for (&idx, buffer) in batch.iter().zip(out) {
                        if let System::Read(f) = &self.nodes[idx].run {
                            f(world, buffer)
                        }
                    }
                });
            }
        });
        for mut buffer in outputs {
            commands.0.append(&mut buffer.0)
        }
    }
}
