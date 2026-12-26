//! Dynamic callbacks are opaque to the outer planner. Once they choose a
//! batch, its complete access graph is known and uses the regular scheduler.
use super::*;
use crate::{BatchingStrategy, DuplicateComponent, ParallelQuery, QueryFilter, QuerySet};

impl System {
    pub(crate) fn dynamic(
        run: impl FnMut(&mut World, Revision, Execution, Option<&Handle>, &mut Commands)
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            operation: Operation::Dynamic(Box::new(run)),
            condition: None,
            last_run: Cursor::default(),
            location: Location::default(),
        }
    }
}

/// A reusable, single-wave list of component queries. Register the queries
/// after choosing a branch at runtime, or retain a batch in system-local state.
#[derive(Default)]
pub struct QueryBatch {
    schedule: Schedule,
}
impl QueryBatch {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn each<Q: Query>(
        &mut self,
        name: &'static str,
        run: impl for<'a> Fn(Entity, Q::Row<'a>, &mut Commands) + Send + Sync + 'static,
    ) -> &mut Self {
        self.schedule.each::<Q>(name, &[], run);
        self
    }
    pub fn par_each<Q: ParallelQuery>(
        &mut self,
        name: &'static str,
        run: impl for<'a> Fn(Entity, Q::Row<'a>, &mut Commands) + Send + Sync + 'static,
    ) -> &mut Self {
        self.schedule.par_each::<Q>(name, &[], run);
        self
    }
    pub fn each_filtered<Q: Query, F: QueryFilter>(
        &mut self,
        name: &'static str,
        run: impl for<'a> FnMut(Entity, Q::Row<'a>, &mut Commands) + Send + Sync + 'static,
    ) -> Result<&mut Self, DuplicateComponent> {
        self.schedule
            .system(name, &[], System::each_filtered::<Q, F>(run)?);
        Ok(self)
    }
    pub fn set_profiling(&mut self, enabled: bool) {
        self.schedule.set_profiling(enabled);
    }
    pub fn timings(&self) -> &[SystemTiming] {
        self.schedule.timings()
    }
}

impl QuerySet<'_> {
    /// Join all chosen systems before returning. Direct writes are visible
    /// to subsequent queries. Commands are published by the enclosing wave.
    /// All predicates use the enclosing callback's previous successful run.
    pub fn run_batch(
        &mut self,
        batch: &mut QueryBatch,
        commands: &mut Commands,
    ) -> Result<(), ScheduleError> {
        let schedule = &mut batch.schedule;
        schedule.set_execution(self.execution);
        for node in &mut schedule.nodes {
            node.run.last_run.components = self.since;
        }
        schedule.execute(self.world, None, Some(commands), self.runtime)
    }

    /// A scoped traversal can borrow callback-local inputs. Only the row
    /// work runs concurrently. No references cross the return boundary.
    pub fn par_each<Q: ParallelQuery>(
        &mut self,
        commands: &mut Commands,
        run: impl for<'a> Fn(Entity, Q::Row<'a>, &mut Commands) + Sync,
    ) -> Result<usize, DuplicateComponent> {
        self.par_each_with::<Q>(commands, BatchingStrategy::default(), run)
    }

    pub fn par_each_with<Q: ParallelQuery>(
        &mut self,
        commands: &mut Commands,
        strategy: BatchingStrategy,
        run: impl for<'a> Fn(Entity, Q::Row<'a>, &mut Commands) + Sync,
    ) -> Result<usize, DuplicateComponent> {
        Q::with_access(query::validate)?;
        let mut local = Commands::default();
        let count = if self.execution == Execution::Parallel {
            self.world.flush_archetypes();
            Q::with_access(|terms| self.world.prepare_columns(terms, Some(strategy)));
            Q::chunks(
                Columns::local(self.world, true, self.since),
                &mut local,
                strategy,
                &run,
            )
            .0
        } else {
            self.world
                .for_each_since::<Q>(self.since, |id, row| run(id, row, &mut local))?
        };
        commands.append(&mut local);
        Ok(count)
    }
}
