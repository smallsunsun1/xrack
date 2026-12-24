use crate::OperationKind;
use crate::{Module, OperationRef};
use serde_json::{Value, json};

const MAX_ENTRIES: usize = 512;

impl Module {
    /// Report the UI decisions made by the verified XR optimization pipeline.
    pub fn update_plan(&self) -> Value {
        let mut entries = Vec::new();
        let mut truncated = false;
        for component in self
            .operations()
            .filter(|op| op.kind() == OperationKind::Component)
        {
            if let Some(name) = component.attribute("sym_name") {
                collect(component, name, None, &mut entries, &mut truncated);
            }
        }
        json!({
            "pipelineApplied": self.has_visual_cache_plan(),
            "entries": entries,
            "truncated": truncated,
        })
    }
}

fn collect(
    op: OperationRef<'_>,
    component: &str,
    owner: Option<OperationRef<'_>>,
    entries: &mut Vec<Value>,
    truncated: &mut bool,
) {
    let owner = if op.kind() == OperationKind::Element {
        Some(op)
    } else {
        owner
    };
    let mut decisions: serde_json::Map<String, Value> = [
        ("xr.update_effect", "updateEffect"),
        ("xr.layout_guard", "layoutGuard"),
        ("xr.row_scene_cache", "rowSceneCache"),
        ("xr.static_subtree", "staticSubtree"),
        ("xr.static_subtree_group", "staticSubtreeGroup"),
        ("xr.visual_cache_group", "visualBindingGroup"),
    ]
    .into_iter()
    .filter_map(|(attribute, name)| {
        op.attribute(attribute)
            .map(|value| (name.to_owned(), json!(value)))
    })
    .collect();
    if op.kind() == OperationKind::Element
        && let Some(slot) = op.render_slot()
    {
        decisions.insert("renderSlot".into(), json!(slot));
        decisions.insert(
            "renderInputs".into(),
            json!(op.string_array_attribute("xr.render_inputs")),
        );
    }
    if !decisions.is_empty() {
        if entries.len() == MAX_ENTRIES {
            *truncated = true;
            return;
        }
        let span = op.span();
        entries.push(json!({
            "component": component,
            "operation": op.name(),
            "element": owner.and_then(|op| op.attribute("id")).filter(|name| !name.is_empty()),
            "kind": owner.and_then(|op| op.item_kind()).map(|kind| kind.name()),
            "property": op.attribute("name"),
            "source": op.source_file().map(|file| json!({
                "file": file, "line": span.line, "column": span.column,
            })),
            "decisions": decisions,
        }));
    }
    for child in op.children() {
        collect(child, component, owner, entries, truncated);
        if *truncated {
            return;
        }
    }
}

impl Module {
    pub(crate) fn optimization_report(&self, passes: Vec<Value>) -> Value {
        let mut retained = Vec::new();
        let mut retained_count = 0usize;
        let mut work: Vec<_> = self.operations().collect();
        while let Some(op) = work.pop() {
            work.extend(op.children());
            let reason = match op.kind() {
                OperationKind::For if op.attribute("xr.spatial_snapshot").is_none() => {
                    let body: Vec<_> = op.children().collect();
                    if body.iter().any(|v| {
                        matches!(
                            v.kind(),
                            OperationKind::Call | OperationKind::Invoke | OperationKind::Emit
                        )
                    }) {
                        "call-in-loop"
                    } else if body.iter().any(|v| {
                        matches!(v.kind(), OperationKind::ModelEdit | OperationKind::Assign)
                    }) {
                        "observable-write"
                    } else {
                        continue;
                    }
                }
                OperationKind::ModelAt => {
                    let Some(query) = op.operand(0).and_then(|v| v.defining_operation()) else {
                        continue;
                    };
                    if query.kind() != OperationKind::PhysicsFunction {
                        continue;
                    }
                    match query.attribute("value") {
                        Some("shape-overlap") => "handle-order",
                        Some("shape-cast-all" | "ray-cast-all") => "nonzero-or-dynamic-index",
                        _ => continue,
                    }
                }
                _ => continue,
            };
            retained_count += 1;
            if retained.len() < 128
                && let Some((file, line, column)) = op.source_location()
            {
                retained.push(json!({"operation":op.name(),"reason":reason,"file":file,"line":line,"column":column}));
            }
        }
        let before = passes
            .first()
            .and_then(|p| p["before"].as_u64())
            .unwrap_or_default();
        let after = passes
            .last()
            .and_then(|p| p["after"].as_u64())
            .unwrap_or_default();
        let omitted: u64 = passes.iter().filter_map(|p| p["omitted"].as_u64()).sum();
        json!({"version":1,"before":before,"after":after,"passes":passes,"omitted":omitted,
            "retained":retained,"retainedCount":retained_count,"visual":self.update_plan()})
    }
}
