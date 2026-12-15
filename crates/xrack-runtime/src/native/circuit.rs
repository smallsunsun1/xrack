//! Compile a combinational graph once and retain the state of timed gates.
use crate::world::*;
use CircuitRule as Rule;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Circuit {
    ids: HashMap<String, usize>,
    nodes: Vec<Gate>,
    order: Vec<usize>,
    tick: i64,
}
struct Gate {
    id: String,
    rule: Rule,
    inputs: Vec<usize>,
    outputs: Vec<usize>,
    active: bool,
    elapsed: i64,
    dirty: bool,
}
pub fn valid(rule: Rule, count: i64) -> bool {
    match rule {
        Rule::Input => count == 0,
        Rule::All | Rule::Any => count > 0,
        Rule::Not => count == 1,
        Rule::AtLeast(n) => n > 0 && n <= count,
        Rule::Hold(t) => count == 1 && t > 0,
        Rule::Latch => count == 2,
    }
}
impl Circuit {
    pub fn active(&self, id: &str) -> bool {
        self.ids.get(id).is_some_and(|&i| self.nodes[i].active)
    }
    pub fn build(input: Vec<CircuitNode>) -> Result<Self, CircuitBuild> {
        use CircuitBuild::*;
        let n = input.len();
        if !(1..=256).contains(&n) {
            return Err(Size);
        }
        let mut ids = HashMap::new();
        for (i, g) in input.iter().enumerate() {
            if g.id.is_empty() || ids.insert(g.id.clone(), i).is_some() {
                return Err(DuplicateId);
            }
            if g.inputs.len() > 32 {
                return Err(Size);
            }
            if !valid(g.rule.clone(), g.inputs.len() as i64) {
                return Err(InvalidRule);
            }
        }
        let mut nodes = Vec::with_capacity(n);
        for g in input {
            let mut seen = HashSet::new();
            let mut inputs = Vec::new();
            for id in g.inputs {
                let &j = ids.get(&id).ok_or(InvalidLink)?;
                if !seen.insert(j) {
                    return Err(InvalidLink);
                }
                inputs.push(j);
            }
            nodes.push(Gate {
                id: g.id,
                rule: g.rule,
                inputs,
                outputs: vec![],
                active: false,
                elapsed: 0,
                dirty: true,
            });
        }
        for i in 0..n {
            for k in 0..nodes[i].inputs.len() {
                let parent = nodes[i].inputs[k];
                nodes[parent].outputs.push(i);
            }
        }
        let mut marks = vec![0; n];
        let mut order = Vec::with_capacity(n);
        let mut stack = Vec::new();
        for root in 0..n {
            if marks[root] != 0 {
                continue;
            }
            stack.push((root, 0));
            marks[root] = 1;
            while let Some((i, k)) = stack.pop() {
                if let Some(&j) = nodes[i].inputs.get(k) {
                    stack.push((i, k + 1));
                    match marks[j] {
                        1 => return Err(Cycle),
                        0 => {
                            marks[j] = 1;
                            stack.push((j, 0));
                        }
                        _ => {}
                    }
                } else {
                    marks[i] = 2;
                    order.push(i);
                }
            }
        }
        Ok(Self {
            ids,
            nodes,
            order,
            tick: 0,
        })
    }
    pub fn advance(&mut self, readings: &[CircuitSignal]) -> CircuitBatch {
        let invalid = || CircuitBatch {
            tick: self.tick,
            ..Default::default()
        };
        if self.nodes.is_empty() || readings.len() > self.nodes.len() {
            return invalid();
        }
        let mut levels = [None; 256];
        for r in readings {
            let Some(&i) = self.ids.get(&r.id) else {
                return invalid();
            };
            if self.nodes[i].rule != Rule::Input || levels[i].replace(r.active).is_some() {
                return invalid();
            }
        }
        self.tick = self.tick.saturating_add(1);
        let mut out = CircuitBatch {
            tick: self.tick,
            ..Default::default()
        };
        out.step.accepted = true;
        for &i in &self.order {
            let gate = &self.nodes[i];
            if !gate.dirty && gate.rule != Rule::Input {
                continue;
            }
            let on = |slot: usize| self.nodes[gate.inputs[slot]].active;
            let mut elapsed = 0;
            let mut keep = false;
            let level = match gate.rule {
                Rule::Input => levels[i].unwrap_or(false),
                Rule::All => gate.inputs.iter().all(|&j| self.nodes[j].active),
                Rule::Any => gate.inputs.iter().any(|&j| self.nodes[j].active),
                Rule::Not => !on(0),
                Rule::AtLeast(n) => {
                    gate.inputs
                        .iter()
                        .filter(|&&j| self.nodes[j].active)
                        .count() as i64
                        >= n
                }
                Rule::Hold(duration) => {
                    if on(0) {
                        elapsed = gate.elapsed.saturating_add(1).min(duration);
                        keep = elapsed < duration;
                    }
                    elapsed >= duration
                }
                Rule::Latch => !on(1) && (on(0) || gate.active),
            };
            let gate = &mut self.nodes[i];
            gate.elapsed = elapsed;
            gate.dirty = keep;
            if level != gate.active {
                gate.active = level;
                out.indices.push(i as i64);
                out.step.edges.push(CircuitSignal {
                    id: gate.id.clone(),
                    active: level,
                });
                for k in 0..self.nodes[i].outputs.len() {
                    let child = self.nodes[i].outputs[k];
                    self.nodes[child].dirty = true;
                }
            }
        }
        out
    }
}
pub fn configure(c: &mut Circuit, input: CircuitSetup) -> CircuitBuild {
    match Circuit::build(input.nodes) {
        Ok(graph) => {
            *c = graph;
            CircuitBuild::Applied
        }
        Err(issue) => issue,
    }
}
pub fn tick(c: &mut Circuit, input: CircuitReadings) -> CircuitBatch {
    c.advance(&input.inputs)
}
