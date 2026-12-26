use super::*;
use std::collections::BTreeMap;

impl Schedule {
    /// Validate the schedule and pre-pack eligible columns across all stages.
    /// Call after loading a scene to pay the initial layout cost before the
    /// first tick. Does not evaluate conditions, run callbacks or move cursors.
    pub fn prepare(&mut self, world: &mut World) -> Result<(), ScheduleError> {
        self.validate()?;
        world.flush_archetypes();
        world.prepare_wave(
            self.execution == Execution::Parallel,
            self.nodes
                .iter()
                .flat_map(|n| n.run.operation.layout_requests()),
        );
        Ok(())
    }

    pub fn validate(&mut self) -> Result<(), ScheduleError> {
        if self.plan.is_some() {
            return Ok(());
        }
        let mut names = HashMap::new();
        for (i, set) in self.sets.iter().enumerate() {
            if names.insert(set.name, i).is_some() {
                return Err(ScheduleError::DuplicateSet(set.name));
            }
        }
        self.set_index.clear();
        self.enabled = vec![None; self.sets.len()];
        let mut members = vec![Vec::new(); self.sets.len()];
        let mut systems = HashMap::new();
        let mut stages = Vec::new();
        for (i, node) in self.nodes.iter().enumerate() {
            if let Operation::Query { access, .. } = &node.run.operation
                && let Err(error) = query::validate(access)
            {
                return Err(ScheduleError::DuplicateComponent {
                    system: node.name,
                    component: error.0,
                });
            }
            if systems.insert(node.name, i).is_some() {
                return Err(ScheduleError::Duplicate(node.name));
            }
            match node.run.location {
                Location::Single(stage) => {
                    self.set_index.push(None);
                    stages.push(stage);
                }
                Location::Set(name) => {
                    let &index = names.get(name).ok_or(ScheduleError::MissingSet(name))?;
                    members[index].push(node.name);
                    self.set_index.push(Some(index));
                    stages.push(self.sets[index].stage);
                }
            }
        }
        // Expand set dependencies independently of membership. Empty sets
        // still participate in cycle detection and carry predecessor edges.
        let mut parents = vec![Vec::new(); self.sets.len()];
        let mut dependents = vec![Vec::new(); self.sets.len()];
        for (i, set) in self.sets.iter().enumerate() {
            for &name in &set.after {
                let &prev = names.get(name).ok_or(ScheduleError::MissingSet(name))?;
                if self.sets[prev].stage > set.stage {
                    return Err(ScheduleError::BackwardDependency {
                        system: set.name,
                        dependency: name,
                    });
                }
                parents[i].push(prev);
                dependents[prev].push(i);
            }
        }
        let mut waiting: Vec<_> = parents.iter().map(Vec::len).collect();
        let mut ready: Vec<_> = (0..waiting.len()).filter(|&i| waiting[i] == 0).collect();
        self.dependencies = self.nodes.iter().map(|n| n.after.clone()).collect();
        while let Some(i) = ready.pop() {
            let mut inherited = Vec::new();
            for &p in &parents[i] {
                inherited.extend_from_slice(&members[p]);
            }
            inherited.sort_unstable();
            inherited.dedup();
            if members[i].is_empty() {
                members[i] = inherited;
            } else {
                for name in &members[i] {
                    self.dependencies[systems[name]].extend_from_slice(&inherited);
                }
            }
            for &next in &dependents[i] {
                waiting[next] -= 1;
                if waiting[next] == 0 {
                    ready.push(next);
                }
            }
        }
        if let Some(i) = waiting.iter().position(|&n| n > 0) {
            return Err(ScheduleError::SetCycle(self.sets[i].name));
        }

        let mut edges = vec![Vec::new(); self.nodes.len()];
        let mut counts = vec![0; self.nodes.len()];
        let mut pending: BTreeMap<Stage, Vec<usize>> = BTreeMap::new();
        for (i, node) in self.nodes.iter().enumerate() {
            let after = &mut self.dependencies[i];
            after.sort_unstable();
            after.dedup();
            for &dependency in after.iter() {
                let &prev = systems.get(dependency).ok_or(ScheduleError::Missing {
                    system: node.name,
                    dependency,
                })?;
                if stages[prev] > stages[i] {
                    return Err(ScheduleError::BackwardDependency {
                        system: node.name,
                        dependency,
                    });
                }
                if stages[prev] == stages[i] {
                    edges[prev].push(i);
                    counts[i] += 1;
                }
            }
            if counts[i] == 0 {
                pending.entry(stages[i]).or_default().push(i);
            }
        }
        let mut waves = vec![];
        for (stage, mut ready) in pending {
            while !ready.is_empty() {
                let wave = std::mem::take(&mut ready);
                for &i in &wave {
                    for &next in &edges[i] {
                        counts[next] -= 1;
                        if counts[next] == 0 {
                            ready.push(next);
                        }
                    }
                }
                ready.sort_unstable();
                waves.push(self.wave(stage, wave));
            }
        }
        if let Some(i) = counts.iter().position(|&n| n > 0) {
            return Err(ScheduleError::Cycle(self.nodes[i].name));
        }
        self.plan = Some(waves);
        Ok(())
    }
    // Explicit dependency edges already define publication waves. Within
    // each unconditional query run, add registration-ordered RAW/WAR/WAW
    // edges and schedule each node at its earliest compatible depth.
    fn parallel_order(&self, order: &mut [usize]) {
        let access = |id: usize| {
            let system = &self.nodes[id].run;
            if system.condition.is_some()
                || self.set_index[id].is_some_and(|k| self.sets[k].condition.is_some())
            {
                return None;
            }
            match &system.operation {
                Operation::Query { access, .. } => Some((access.as_slice(), &system.operation)),
                _ => None,
            }
        };
        for run in order
            .split_mut(|i| access(*i).is_none())
            .filter(|r| r.len() > 2)
        {
            let mut layers: Vec<(usize, usize, &[Access], &Operation)> =
                Vec::with_capacity(run.len());
            for &id in run.iter() {
                let Some((current, op)) = access(id) else {
                    continue;
                };
                let depth = layers
                    .iter()
                    .filter(|(_, _, previous, prior)| {
                        params::conflict(op.resources(), prior.resources())
                            || (!op.complementary(prior)
                                && current
                                    .iter()
                                    .any(|a| previous.iter().any(|b| a.conflicts(*b))))
                    })
                    .map(|(depth, ..)| depth + 1)
                    .max()
                    .unwrap_or(0);
                layers.push((depth, id, current, op));
            }
            layers.sort_by_key(|(depth, ..)| *depth);
            for (dest, (_, id, ..)) in run.iter_mut().zip(layers) {
                *dest = id;
            }
        }
    }
    fn wave(&self, stage: Stage, mut order: Vec<usize>) -> Wave {
        if self.execution == Execution::Parallel {
            self.parallel_order(&mut order);
        }
        let eligible = |index: usize| {
            let s = &self.nodes[order[index]].run;
            (self.execution == Execution::Parallel
                && s.condition.is_none()
                && self.set_index[order[index]].is_none_or(|i| self.sets[i].condition.is_none()))
            .then_some(&s.operation)
        };
        let mut batches = Vec::new();
        let mut start = 0;
        while start < order.len() {
            let mut end = start + 1;
            let mut split = None;
            let complementary = end < order.len()
                && eligible(start)
                    .zip(eligible(end))
                    .is_some_and(|(a, b)| a.complementary(b));
            if complementary {
                end += 1;
                // A proof against the preceding system alone is insufficient:
                // the candidate must be disjoint from every earlier member.
                while end < order.len()
                    && eligible(end).is_some_and(|next| {
                        (start..end).all(|i| eligible(i).is_some_and(|op| op.complementary(next)))
                    })
                {
                    end += 1;
                }
            } else {
                match eligible(start) {
                    Some(Operation::Read(_)) => {
                        while end < order.len() && matches!(eligible(end), Some(Operation::Read(_)))
                        {
                            end += 1;
                        }
                    }
                    Some(Operation::Query { access, .. }) => {
                        let mut group = Split::default();
                        group.push(access);
                        while end < order.len() {
                            let Some(Operation::Query { access, .. }) = eligible(end) else {
                                break;
                            };
                            let resources = self.nodes[order[end]].run.operation.resources();
                            if (!resources.is_empty()
                                && order[start..end].iter().any(|&id| {
                                    params::conflict(
                                        resources,
                                        self.nodes[id].run.operation.resources(),
                                    )
                                }))
                                || !group.push(access)
                            {
                                break;
                            }
                            end += 1;
                        }
                        if end > start + 1 {
                            split = Some(group);
                        }
                    }
                    _ => {}
                }
            }
            batches.push(Batch {
                range: start..end,
                split,
                complementary,
            });
            start = end;
        }
        Wave {
            reordered: !order.is_sorted(),
            stage,
            order,
            batches,
        }
    }

    /// Inspect the same validated plan used by run without invoking systems.
    pub fn batches(&mut self) -> Result<Vec<SystemBatch>, ScheduleError> {
        self.validate()?;
        let mut plan = vec![];
        for (wave, w) in self.plan.iter().flatten().enumerate() {
            for batch in &w.batches {
                plan.push(SystemBatch {
                    wave,
                    stage: w.stage,
                    systems: w.order[batch.range.clone()]
                        .iter()
                        .map(|&i| self.nodes[i].name)
                        .collect(),
                });
            }
        }
        Ok(plan)
    }
}
