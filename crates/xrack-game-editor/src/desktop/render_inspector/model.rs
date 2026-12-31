//! Project a bounded page of the captured graph onto Studio controls. IDs
//! link entries within a plan. Lifetimes refer to positions in schedule order.
use super::PAGE;
use super::frame::{Cursor, Frame, array, text};
use crate::studio_ui::{RdgLink, RdgReport, RdgRow};
use serde_json::Value;

fn bytes(value: &Value) -> String {
    let n = value.as_u64().unwrap_or_default();
    if n >= 1024 * 1024 {
        format!("{:.2} MiB", n as f64 / 1_048_576.)
    } else if n >= 1024 {
        format!("{:.1} KiB", n as f64 / 1024.)
    } else {
        format!("{n} B")
    }
}

fn by_id<'a>(rows: &'a [Value], id: &Value) -> Option<&'a Value> {
    rows.iter().find(|row| row["id"] == *id)
}

fn life(row: &Value, len: usize) -> Option<(usize, usize)> {
    let first = row["first"].as_u64()? as usize;
    let last = row["last"].as_u64()? as usize;
    // An exported version stays alive at the graph exit, one position
    // beyond the last pass. Its bar runs to the end of the visible axis.
    let last = if last == len && row["exported"] == true {
        len.checked_sub(1)?
    } else {
        last
    };
    (first <= last && last < len).then_some((first, last))
}

fn row(row: &Value, index: usize, cursor: Cursor, count: usize) -> RdgRow {
    let (range, tag) = if cursor.resources {
        (life(row, count), bytes(&row["bytes"]))
    } else {
        (Some((index, index)), text(&row["queue"]).to_owned())
    };
    let (start, span) = range.map_or((0., 0.), |(first, last)| {
        (
            first as f64 / count as f64,
            (last + 1 - first) as f64 / count as f64,
        )
    });
    RdgRow {
        line: (index % PAGE) as i64,
        key: row["id"].as_i64().unwrap_or_default(),
        name: format!("{}  ·  {}", index + 1, text(&row["label"])),
        chosen: index == cursor.entry,
        compute: row["queue"] == "Compute",
        waits: array(&row["waits"]).len() as i64,
        start,
        span,
        tag,
    }
}

impl Frame {
    pub(super) fn fill(&self, cursor: Cursor, out: &mut RdgReport) {
        out.frame = self.sequence;
        out.graphs = self.graphs.len() as i64;
        let Some(graph) = self.graphs.get(cursor.graph) else {
            return;
        };
        let plan = &graph["plan"];
        let tasks = array(&plan["tasks"]);
        let resources = array(&plan["resources"]);
        let facts = self.facts(graph);
        let memory = facts
            .clone()
            .find(|e| e["type"] == "scene_memory")
            .map_or(&plan["metrics"]["memory"], |event| &event["memory"]);
        let heap = facts.clone().find(|e| e["type"] == "heap");
        out.graph = cursor.graph as i64 + 1;
        out.scope = text(&graph["scope"]).to_owned();
        out.phase = text(&graph["phase"]).to_owned();
        out.memory = bytes(&memory["total_bytes"]);
        out.native = bytes(heap.map_or(&memory["native_bytes"], |h| &h["total"]));
        out.transfer = bytes(&memory["transfer_bytes"]);
        if memory["over_target"].as_u64().is_some_and(|v| v > 0) {
            out.over = bytes(&memory["over_target"]);
        }
        out.passes = tasks.len() as i64;
        out.resources = resources.len() as i64;
        out.aliases = plan["metrics"]["aliases"].as_i64().unwrap_or_default();
        out.waits = tasks.iter().map(|t| array(&t["waits"]).len() as i64).sum();
        out.show_resources = cursor.resources;
        let list = if cursor.resources { resources } else { tasks };
        let Some(selected) = list.get(cursor.entry) else {
            return;
        };
        let page = cursor.entry / PAGE;
        out.page = page as i64 + 1;
        out.pages = list.len().div_ceil(PAGE) as i64;
        out.rows = list
            .iter()
            .enumerate()
            .skip(page * PAGE)
            .take(PAGE)
            .map(|(i, item)| row(item, i, cursor, tasks.len()))
            .collect::<Vec<_>>()
            .into();
        out.name = text(&selected["label"]).to_owned();
        let mut links = Vec::new();
        if cursor.resources {
            resource_detail(selected, tasks, resources, heap, out, &mut links);
        } else {
            task_detail(selected, tasks, resources, out, &mut links);
            for event in facts.filter(|e| e["type"] == "scene_queue") {
                if array(&event["tasks"]).contains(&selected["id"])
                    || array(&event["compute"]).contains(&selected["id"])
                {
                    out.reason = text(&event["reason"]).to_owned();
                    out.policy = text(&event["preferred"]).to_owned();
                }
            }
        }
        out.link_count = links.len() as i64;
        out.links = links.into();
    }
}

fn link(links: &mut Vec<RdgLink>, row: &Value, resource: bool, relation: &str, detail: String) {
    let Some(key) = row["id"].as_i64() else {
        return;
    };
    links.push(RdgLink {
        line: links.len() as i64,
        key,
        resource,
        relation: relation.into(),
        name: text(&row["label"]).to_owned(),
        detail,
    });
}

fn task_detail(
    selected: &Value,
    tasks: &[Value],
    resources: &[Value],
    out: &mut RdgReport,
    links: &mut Vec<RdgLink>,
) {
    out.kind = format!(
        "{}  ·  ↓ {}   ↑ {}",
        text(&selected["pipe"]),
        bytes(&selected["read_bytes"]),
        bytes(&selected["write_bytes"])
    );
    out.order = text(&selected["order"]).to_owned();
    out.placement = text(&selected["queue"]).to_owned();
    if let Some(ns) = selected["gpu_ns"].as_u64() {
        out.placement
            .push_str(&format!("  ·  {:.3} ms", ns as f64 / 1e6));
    }
    let waits = array(&selected["waits"]);
    // Waits are also dependencies. Present them first and exactly once.
    let local = array(&selected["dependencies"])
        .iter()
        .filter(|id| !waits.contains(id));
    for id in waits.iter().chain(local) {
        let Some(prior) = by_id(tasks, id) else {
            continue;
        };
        let mut causes = vec![text(&prior["queue"]).to_string()];
        for cause in array(&selected["causes"])
            .iter()
            .filter(|c| c["source"] == *id)
        {
            let mut note = text(&cause["cause"]).to_owned();
            if let Some(resource) = by_id(resources, &cause["resource"]) {
                note.push(' ');
                note.push_str(text(&resource["label"]));
            }
            causes.push(note);
        }
        link(
            links,
            prior,
            false,
            if waits.contains(id) {
                "Wait"
            } else {
                "Dependency"
            },
            causes.join(" · "),
        );
    }
    for usage in array(&selected["uses"]) {
        if let Some(resource) = by_id(resources, &usage["resource"]) {
            let detail = format!(
                "[{}, {})  ·  {}",
                usage["start"],
                usage["end"],
                bytes(&resource["bytes"])
            );
            link(links, resource, true, text(&usage["access"]), detail);
        }
    }
}

fn resource_detail(
    selected: &Value,
    tasks: &[Value],
    resources: &[Value],
    heap: Option<&Value>,
    out: &mut RdgReport,
    links: &mut Vec<RdgLink>,
) {
    out.kind = text(&selected["kind"]).to_owned();
    out.placement = text(&selected["residency"]).to_owned();
    out.bytes = bytes(&selected["bytes"]);
    if let Some((first, last)) = life(selected, tasks.len()) {
        out.first = first as i64 + 1;
        out.last = last as i64 + 1;
    }
    if let Some(slot) = selected["slot"].as_i64() {
        out.slot = slot;
        for peer in resources
            .iter()
            .filter(|r| r["slot"] == slot && r["id"] != selected["id"])
        {
            link(links, peer, true, "Reuse", bytes(&peer["bytes"]));
        }
        if let Some(physical) = heap {
            let slots = array(&physical["slots"]);
            if let Some(info) = slots.iter().find(|s| s["slot"] == slot) {
                out.kind = format!(
                    "{} #{} +{}  ·  {}",
                    text(&physical["backend"]),
                    info["heap"],
                    info["offset"],
                    out.kind
                );
            }
            for change in array(&physical["switches"]) {
                let peer = if change["from"] == slot {
                    &change["to"]
                } else if change["to"] == slot {
                    &change["from"]
                } else {
                    continue;
                };
                for resource in resources.iter().filter(|r| r["slot"] == *peer) {
                    link(
                        links,
                        resource,
                        true,
                        "Handoff",
                        format!("#{} → #{}", change["from"], change["to"]),
                    );
                }
            }
        }
    }
    for (rank, task) in tasks.iter().enumerate() {
        for usage in array(&task["uses"])
            .iter()
            .filter(|u| u["resource"] == selected["id"])
        {
            let detail = format!(
                "{}  ·  {}  ·  [{}, {})",
                rank + 1,
                text(&task["queue"]),
                usage["start"],
                usage["end"]
            );
            link(links, task, false, text(&usage["access"]), detail);
        }
    }
}
