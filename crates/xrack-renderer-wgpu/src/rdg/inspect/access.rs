//! Declared byte coverage and the concrete hazard on each visible edge.
//! These are logical accesses, independent of caches, tiling and compression.
use super::*;
use serde_json::{Value, json};

#[derive(Clone, Copy, Default)]
pub(super) struct Traffic {
    pub read: u64,
    pub written: u64,
}
impl Traffic {
    pub fn add(&mut self, other: Self) {
        self.read = self.read.saturating_add(other.read);
        self.written = self.written.saturating_add(other.written);
    }
}

impl Plan {
    fn bytes(&self, r: Resource, range: Range<u64>) -> u64 {
        self.lifetime(r).map_or(0, |l| {
            l.kind
                .view_bytes(range.start..range.end.min(l.kind.units()))
        })
    }
    /// One invocation may bind the same read range more than once. Count
    /// the union separately for reads and writes, including attachment loads.
    pub(super) fn traffic(&self, pass: &Scheduled) -> Traffic {
        let mut views = Vec::new();
        for u in &pass.uses {
            if u.access.reads() {
                views.push((u.resource, false, u.range.start, u.range.end));
            }
            if u.access.writes() {
                views.push((u.resource, true, u.range.start, u.range.end));
            }
        }
        views.sort_unstable();
        let mut prior = None;
        let mut end = 0;
        let mut total = Traffic::default();
        for (r, write, start, limit) in views {
            if prior != Some((r, write)) {
                prior = Some((r, write));
                end = 0;
            }
            let from = start.max(end);
            if from < limit {
                let amount = self.bytes(r, from..limit);
                let field = if write {
                    &mut total.written
                } else {
                    &mut total.read
                };
                *field = field.saturating_add(amount);
                end = limit;
            }
        }
        total
    }

    pub(super) fn causes(&self, from: &Scheduled, to: &Scheduled) -> Vec<Value> {
        let mut result = Vec::new();
        let mut unique = BTreeSet::new();
        let mut add = |reason: &str, resource: Resource, start: u64, end: u64| {
            if unique.insert((reason.to_owned(), resource, start, end)) {
                result.push(
                    json!({"source":from.index,"cause":reason,"resource":resource.0,
                    "start":start,"end":end,"bytes":self.bytes(resource,start..end)}),
                );
            }
        };
        for current in &to.uses {
            let Some(life) = self.lifetime(current.resource) else {
                continue;
            };
            for prior in from.uses.iter().filter(|u| u.resource == current.resource) {
                let start = prior.range.start.max(current.range.start);
                let end = prior
                    .range
                    .end
                    .min(current.range.end)
                    .min(life.kind.units());
                if start >= end {
                    continue;
                }
                let (a, b) = (prior.access, current.access);
                let reason = if life.kind == Kind::Token {
                    "control"
                } else if a.writes() && b.reads() {
                    "RAW"
                } else if a.writes() && b.writes() {
                    "WAW"
                } else if b.writes() {
                    "WAR"
                } else if a != b {
                    "layout"
                } else {
                    continue;
                };
                add(reason, current.resource, start, end);
            }
        }
        for b in &to.barriers {
            if b.alias
                .is_some_and(|old| from.uses.iter().any(|u| u.resource == old))
            {
                add("alias", b.resource, b.range.start, b.range.end);
            }
        }
        if result.is_empty() {
            result.push(json!({"source":from.index,"cause":"ordering"}));
        }
        result
    }
}

#[test]
fn rdg_capture_counts_distinct_bytes_and_explains_edges() -> Result<(), String> {
    let mut graph = FrameGraph::default();
    let id = graph.resource("data", Kind::Buffer { bytes: 64 }, false);
    graph.pass(
        "write",
        Pipe::Compute,
        [id.all(Access::StorageWrite)],
        false,
    );
    graph.pass(
        "read",
        Pipe::Graphics,
        [
            id.at(8..24, Access::StorageRead),
            id.at(12..32, Access::StorageRead),
        ],
        true,
    );
    graph.pass(
        "replace",
        Pipe::Copy,
        [id.at(12..16, Access::CopyDst)],
        true,
    );
    graph.pass(
        "update",
        Pipe::Compute,
        [id.at(12..16, Access::StorageReadWrite)],
        true,
    );
    let plan = graph.compile(true)?.json();
    assert_eq!(plan["metrics"]["read_bytes"], 28);
    assert_eq!(plan["metrics"]["write_bytes"], 72);
    assert_eq!(plan["tasks"][1]["read_bytes"], 24);
    let edges = plan["tasks"][2]["causes"]
        .as_array()
        .ok_or("missing reasons")?;
    assert!(edges.iter().any(|e| e["cause"] == "WAR" && e["bytes"] == 4));
    assert!(edges.iter().any(|e| e["cause"] == "WAW" && e["bytes"] == 4));
    assert_eq!(plan["tasks"][3]["causes"][0]["cause"], "RAW");
    Ok(())
}
