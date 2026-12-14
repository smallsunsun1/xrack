//! Hierarchical machine shared by native Rust and XR. A graph is immutable
//! between starts. No user code is called with the service borrowed.
use crate::{parse_int, world::*};
use StateGraphIssue as Issue;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct Graph {
    config: StateDefinition,
    nodes: HashMap<String, usize>,
    events: HashMap<String, Vec<usize>>,
    timers: Vec<usize>,
}

impl Graph {
    fn compile(config: StateDefinition, initial: &str) -> Result<Self, Issue> {
        let mut nodes = HashMap::new();
        let mut parents = HashSet::new();
        for (i, n) in config.states.iter().enumerate() {
            nodes.entry(n.id.clone()).or_insert(i);
            parents.insert(n.parent.as_str());
        }
        if initial.is_empty() || !nodes.contains_key(initial) {
            return Err(Issue::UnknownStart);
        }
        for (i, n) in config.states.iter().enumerate() {
            if n.id.is_empty() || nodes[&n.id] != i {
                return Err(Issue::DuplicateId);
            }
            if !n.parent.is_empty() && nodes.get(&n.parent).is_none_or(|&parent| parent >= i) {
                return Err(Issue::InvalidParent);
            }
            if parents.contains(n.id.as_str()) {
                if n.initial.is_empty()
                    || nodes
                        .get(&n.initial)
                        .is_none_or(|&j| config.states[j].parent != n.id)
                {
                    return Err(Issue::InvalidInitial);
                }
            } else if !n.initial.is_empty() {
                return Err(Issue::InvalidInitial);
            }
        }
        let mut events = HashMap::<String, Vec<usize>>::new();
        let mut timers = vec![];
        for (i, edge) in config.transitions.iter().enumerate() {
            if !nodes.contains_key(&edge.to)
                || (!edge.from.is_empty() && !nodes.contains_key(&edge.from))
            {
                return Err(Issue::InvalidTransition);
            }
            match &edge.on {
                StateTrigger::Event(name) if !name.is_empty() => {
                    events.entry(name.clone()).or_default().push(i)
                }
                StateTrigger::After(ticks) if !edge.from.is_empty() && *ticks > 0 => timers.push(i),
                _ => return Err(Issue::InvalidTrigger),
            }
        }
        Ok(Self {
            config,
            nodes,
            events,
            timers,
        })
    }
    fn path(&self, target: &str, tick: i64) -> Vec<StateVisit> {
        let mut path = vec![];
        let mut at = target;
        while let Some(&index) = self.nodes.get(at) {
            let n = &self.config.states[index];
            path.push(StateVisit {
                id: n.id.clone(),
                since: tick,
            });
            at = &n.parent;
        }
        path.reverse();
        let mut at = target;
        while let Some(&index) = self.nodes.get(at) {
            at = &self.config.states[index].initial;
            if at.is_empty() {
                break;
            }
            path.push(StateVisit {
                id: at.into(),
                since: tick,
            });
        }
        path
    }
    fn accepts(&self, state: &StateMachineSnapshot) -> bool {
        let mut parent = "";
        for (i, visit) in state.path.iter().enumerate() {
            let Some(&index) = self.nodes.get(&visit.id) else {
                return false;
            };
            let n = &self.config.states[index];
            if n.parent != parent || (i + 1 == state.path.len() && !n.initial.is_empty()) {
                return false;
            }
            parent = &visit.id;
        }
        true
    }
}

#[derive(Default)]
pub struct Machine {
    graph: Graph,
    active: StateMachineSnapshot,
    sequence: i64,
    depths: HashMap<String, usize>,
    due: i64,
    eligible: Vec<usize>,
}

impl Machine {
    fn schedule(&mut self) {
        self.due = self
            .graph
            .timers
            .iter()
            .filter_map(|&i| {
                let edge = &self.graph.config.transitions[i];
                let depth = *self.depths.get(&edge.from)?;
                let StateTrigger::After(delay) = edge.on else {
                    return None;
                };
                self.active.path[depth]
                    .since
                    .checked_add(delay)
                    .filter(|&due| due > self.active.tick)
            })
            .min()
            .unwrap_or(0);
    }
    fn publish(&mut self, path: Vec<StateVisit>, tick: i64, shared: usize) -> StateUpdate {
        self.eligible.clear();
        self.depths = path
            .iter()
            .enumerate()
            .map(|(i, v)| (v.id.clone(), i))
            .collect();
        let ticket = if path.is_empty() {
            0
        } else {
            self.sequence += 1;
            self.sequence
        };
        self.active = StateMachineSnapshot { tick, ticket, path };
        self.schedule();
        StateUpdate {
            ok: true,
            snapshot: self.active.clone(),
            shared: shared as i64,
            due: self.due,
            ..Default::default()
        }
    }
    pub fn snapshot(&self) -> &StateMachineSnapshot {
        &self.active
    }
    pub fn next_due(&self) -> i64 {
        self.due
    }
    /// A guard is evaluated only if this candidate could beat the previous
    /// winner. An exact tie retains the earliest declared transition.
    pub fn dispatch(
        &mut self,
        event: &str,
        tick: i64,
        mut allows: impl FnMut(&str) -> bool,
    ) -> Option<StateUpdate> {
        let options = candidates(self, event.to_owned(), tick);
        let mut winner = None::<StateChoice>;
        for choice in options.choices {
            if winner.as_ref().is_none_or(|v| v.rank < choice.rank)
                && (choice.guard.is_empty() || allows(&choice.guard))
            {
                winner = Some(choice)
            }
        }
        Some(enter(self, winner?.index, tick))
    }
}

pub fn start(machine: &mut Machine, definition: StateDefinition, initial: String) -> StateUpdate {
    if machine.sequence == i64::MAX {
        return StateUpdate::default();
    }
    match Graph::compile(definition, &initial) {
        Ok(graph) => {
            let path = graph.path(&initial, 0);
            machine.graph = graph;
            machine.publish(path, 0, 0)
        }
        Err(issue) => StateUpdate {
            issue,
            ..Default::default()
        },
    }
}

pub fn candidates(machine: &mut Machine, event: String, tick: i64) -> StateChoices {
    machine.eligible.clear();
    if machine.active.ticket == 0 || tick < machine.active.tick || machine.sequence == i64::MAX {
        return Default::default();
    }
    machine.active.tick = tick;
    let indexes = if event.is_empty() {
        machine.schedule();
        &machine.graph.timers[..]
    } else {
        machine
            .graph
            .events
            .get(&event)
            .map_or(&[][..], Vec::as_slice)
    };
    let mut ranks = Vec::new();
    for &i in indexes {
        let edge = &machine.graph.config.transitions[i];
        let depth = machine.depths.get(&edge.from).copied();
        if depth.is_none() && !edge.from.is_empty() {
            continue;
        }
        if let StateTrigger::After(delay) = edge.on
            && depth.is_none_or(|d| tick - machine.active.path[d].since != delay)
        {
            continue;
        }
        ranks.push((edge.priority, depth));
        machine.eligible.push(i);
    }
    let mut sorted = ranks.clone();
    sorted.sort_unstable();
    sorted.dedup();
    let choices = machine
        .eligible
        .iter()
        .zip(ranks)
        .map(|(&i, rank)| StateChoice {
            index: i as i64,
            rank: sorted.partition_point(|v| v < &rank) as i64,
            guard: machine.graph.config.transitions[i].guard.clone(),
        })
        .collect();
    StateChoices {
        choices,
        due: machine.due,
    }
}

pub fn enter(machine: &mut Machine, index: i64, tick: i64) -> StateUpdate {
    let Ok(index) = usize::try_from(index) else {
        return Default::default();
    };
    if tick != machine.active.tick || !machine.eligible.contains(&index) {
        return Default::default();
    }
    let target = &machine.graph.config.transitions[index].to;
    let mut path = machine.graph.path(target, tick);
    let mut shared = 0;
    for (old, new) in machine.active.path.iter().zip(&mut path) {
        if new.id != old.id || old.id == *target {
            break;
        }
        new.since = old.since;
        shared += 1;
    }
    machine.publish(path, tick, shared)
}

pub fn stop(machine: &mut Machine, ticket: i64) -> StateUpdate {
    if ticket == 0 || ticket != machine.active.ticket {
        return Default::default();
    }
    machine.graph = Graph::default();
    machine.publish(vec![], 0, 0)
}

fn valid(state: &StateMachineSnapshot) -> bool {
    let mut since = 0;
    (0..i64::MAX).contains(&state.tick)
        && (1..i64::MAX - 1).contains(&state.ticket)
        && !state.path.is_empty()
        && state.path.iter().all(|v| {
            let ok = !v.id.is_empty() && (since..=state.tick).contains(&v.since);
            since = v.since;
            ok
        })
}

pub fn restore(
    machine: &mut Machine,
    input: StateDefinition,
    state: StateMachineSnapshot,
    commit: bool,
) -> StateUpdate {
    if !valid(&state) || machine.sequence >= i64::MAX - 1 {
        return Default::default();
    }
    let fresh = if machine.active.ticket == 0 {
        let Ok(graph) = Graph::compile(input, &state.path[0].id) else {
            return Default::default();
        };
        Some(graph)
    } else {
        None
    };
    if !fresh.as_ref().unwrap_or(&machine.graph).accepts(&state) {
        return Default::default();
    }
    if !commit {
        return StateUpdate {
            ok: true,
            ..Default::default()
        };
    }
    if let Some(graph) = fresh {
        machine.graph = graph;
    }
    machine.sequence = machine.sequence.max(state.ticket);
    machine.publish(state.path, state.tick, 0)
}

const VERSION: &str = "xrack-state-machine-1";
pub fn encode(key: String, state: StateMachineSnapshot) -> Vec<String> {
    if key.is_empty() || !valid(&state) {
        return vec![];
    }
    let mut out = vec![
        VERSION.into(),
        key,
        state.tick.to_string(),
        state.ticket.to_string(),
    ];
    for visit in state.path {
        out.extend([visit.id, visit.since.to_string()]);
    }
    out
}
pub fn decode(key: String, tokens: Vec<String>) -> StateMachineSnapshot {
    fn parse(key: &str, tokens: &[String]) -> Option<StateMachineSnapshot> {
        let [version, actual, tick, ticket, body @ ..] = tokens else {
            return None;
        };
        if version != VERSION || key.is_empty() || key != actual || !body.len().is_multiple_of(2) {
            return None;
        }
        let state = StateMachineSnapshot {
            tick: parse_int(tick)?,
            ticket: parse_int(ticket)?,
            path: body
                .as_chunks::<2>()
                .0
                .iter()
                .map(|[id, since]| {
                    Some(StateVisit {
                        id: id.clone(),
                        since: parse_int(since)?,
                    })
                })
                .collect::<Option<_>>()?,
        };
        valid(&state).then_some(state)
    }
    parse(&key, &tokens).unwrap_or_default()
}
