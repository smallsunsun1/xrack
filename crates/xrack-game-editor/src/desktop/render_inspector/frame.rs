//! Keep only the data shown by the inspector. Frame history owns neither
//! renderer handles nor a complete Insights capture (previews, clocks, etc.).
use super::PAGE;
use serde_json::Value;

pub(super) struct Frame {
    pub sequence: i64,
    pub graphs: Vec<Value>,
    events: Vec<Value>,
}

pub(super) fn array(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}
pub(super) fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn drain(value: &mut Value) -> Vec<Value> {
    match value.take() {
        Value::Array(items) => items,
        _ => Vec::new(),
    }
}
fn entries(graph: &Value, resources: bool) -> &[Value] {
    array(&graph["plan"][if resources { "resources" } else { "tasks" }])
}

impl Frame {
    pub(super) fn from_report(sequence: i64, mut capture: Value) -> Self {
        let mut graphs = drain(&mut capture["graphs"]);
        // Start on the submitted frame even when a worker also published
        // a queue-only graph and per-viewport heap graphs.
        graphs.sort_by_key(|v| match text(&v["scope"]).trim_start_matches("worker/") {
            "submission" => 0,
            "queue submission" | "frame submissions" => 1,
            "native heap" | "viewport heap" => 2,
            "planned submission" | "frame attachments" => 3,
            _ => 4,
        });
        let mut events = drain(&mut capture["events"]);
        events.retain(|v| {
            matches!(
                text(&v["type"]),
                "scene_submission" | "scene_queue" | "scene_memory" | "heap"
            )
        });
        Self {
            sequence,
            graphs,
            events,
        }
    }

    pub(super) fn facts<'a>(&'a self, graph: &'a Value) -> impl Iterator<Item = &'a Value> + Clone {
        let key = &graph["plan"]["plan_key"];
        let proposal = self.events.iter().find_map(|e| {
            (e["type"] == "scene_submission" && e["submitted_key"] == *key)
                .then_some(&e["plan_key"])
        });
        self.events.iter().filter(move |e| {
            !key.is_null() && (e["plan_key"] == *key || Some(&e["plan_key"]) == proposal)
        })
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Cursor {
    pub graph: usize,
    pub resources: bool,
    pub entry: usize,
}

// Pass IDs and resource slots are local to one plan. Preserve the nth
// occurrence of a named entry as graphs are resequenced between captures.
fn corresponding(old: &[Value], new: &[Value], index: usize, field: &str) -> Option<usize> {
    let name = &old.get(index)?[field];
    let occurrence = old[..index].iter().filter(|e| &e[field] == name).count();
    new.iter()
        .enumerate()
        .filter(|(_, item)| &item[field] == name)
        .nth(occurrence)
        .map(|(i, _)| i)
}

impl Cursor {
    pub(super) fn follow(&mut self, old: &Frame, new: &Frame) {
        let Some(i) = corresponding(&old.graphs, &new.graphs, self.graph, "scope") else {
            *self = Self::default();
            return;
        };
        self.entry = corresponding(
            entries(&old.graphs[self.graph], self.resources),
            entries(&new.graphs[i], self.resources),
            self.entry,
            "label",
        )
        .unwrap_or_default();
        self.graph = i;
    }

    pub(super) fn navigate(&mut self, frame: &Frame, command: &str, key: usize) -> bool {
        let Some(graph) = frame.graphs.get(self.graph) else {
            return false;
        };
        match command {
            "rdg-prev" if self.graph > 0 => {
                self.graph -= 1;
                self.entry = 0;
            }
            "rdg-next" if self.graph + 1 < frame.graphs.len() => {
                self.graph += 1;
                self.entry = 0;
            }
            "rdg-resources" | "rdg-tasks" => {
                self.resources = command == "rdg-resources";
                self.entry = 0;
            }
            "rdg-pick" | "rdg-resource" | "rdg-task" => {
                let resource =
                    command == "rdg-resource" || (command == "rdg-pick" && self.resources);
                let Some(index) = entries(graph, resource)
                    .iter()
                    .position(|row| row["id"] == key)
                else {
                    return false;
                };
                self.entry = index;
                self.resources = resource;
            }
            "rdg-up" if self.entry >= PAGE => self.entry = (self.entry / PAGE - 1) * PAGE,
            "rdg-down" if (self.entry / PAGE + 1) * PAGE < entries(graph, self.resources).len() => {
                self.entry = (self.entry / PAGE + 1) * PAGE;
            }
            _ => return false,
        }
        true
    }
}
