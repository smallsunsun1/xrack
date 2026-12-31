//! Shared projections of version-one Live snapshots. Only return the requested data.
use super::{Fault, Reply};
use serde_json::{Value, json};
use std::path::Path;

pub const SNAPSHOT_QUERIES: &[&str] = &[
    "ui.tree@1",
    "ui.spatial@1",
    "ui.node@1",
    "ui.calls@1",
    "ui.stack@1",
    "ui.diagnostics@1",
    "ui.wait@1",
];
pub const UI_THREAD_QUERIES: &[&str] = &["ui.model.read@1", "ui.text@1"];
pub const INPUTS: &[&str] = &["ui.click@1", "ui.fill@1"];

pub fn query(op: &str, args: &Value) -> Result<Value, Fault> {
    if op == "ui.text@1" {
        Ok(
            json!({"textNode":args["nodeKey"],"offset":args["offset"].as_u64().unwrap_or(0),
            "limit":args["limit"].as_u64().unwrap_or(12),"generation":args["generation"]}),
        )
    } else if op == "ui.model.read@1" {
        Ok(
            json!({"nodeKey":args["nodeKey"],"property":args["property"],
            "offset":args["offset"].as_u64().unwrap_or(0),"limit":args["limit"].as_u64().unwrap_or(12),
            "generation":args["generation"]}),
        )
    } else if INPUTS.contains(&op) {
        let mut input = json!({"type":if op=="ui.fill@1" {"fill"}else{"click"},"id":args["id"]});
        if op == "ui.fill@1" {
            input["text"] = args["text"].clone();
        }
        Ok(json!({"generation":args["generation"],"input":input}))
    } else {
        Err(Fault::new("CAPABILITY_MISSING", "Not a Live query"))
    }
}

fn select(value: &Value, fields: &[&str]) -> Value {
    let mut projected = json!({});
    for key in fields {
        if let Some(v) = value.get(*key) {
            projected[*key] = v.clone();
        }
    }
    projected
}

fn diagnostic_text(root: &Path, text: &str) -> String {
    let original = root.to_string_lossy();
    let name = original.strip_prefix(r"\\?\").unwrap_or(&original);
    if name.len() <= 3 {
        return text.to_string();
    }
    text.replace(&*original, ".")
        .replace(name, ".")
        .replace(&name.replace('\\', "/"), ".")
}

fn localize(value: &mut Value, root: &Path) {
    match value {
        Value::Array(rows) => {
            for row in rows {
                localize(row, root)
            }
        }
        Value::Object(fields) => {
            for (key, v) in fields.iter_mut() {
                if key == "sourceVersions" {
                    if let Some(versions) = v.as_object_mut() {
                        let original = std::mem::take(versions);
                        for (file, version) in original {
                            if let Ok(relative) = Path::new(&file).strip_prefix(root) {
                                versions
                                    .insert(relative.to_string_lossy().replace('\\', "/"), version);
                            }
                        }
                    }
                } else if matches!(
                    key.as_str(),
                    "reloadDiagnostic" | "treeError" | "message" | "error"
                ) && let Some(text) = v.as_str()
                {
                    *v = json!(diagnostic_text(root, text));
                } else if key == "file" && v.as_str().is_some_and(|s| Path::new(s).is_absolute()) {
                    if let Some(file) = v.as_str() {
                        *v = Path::new(file)
                            .strip_prefix(root)
                            .map(|relative| json!(relative.to_string_lossy().replace('\\', "/")))
                            .unwrap_or(Value::Null);
                    }
                } else {
                    localize(v, root);
                }
            }
        }
        _ => {}
    }
}

/// A source generation may contain many different trees as bindings and
/// repeaters update. Only hash the projection shown to the client.
fn tree_page(
    result: &mut Value,
    args: &Value,
    field: &str,
    rows: Vec<Value>,
    truncated: bool,
) -> Result<(), Fault> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(field);
    hash.update(args["viewport"].as_str().unwrap_or(""));
    hash.update([u8::from(truncated)]);
    for row in &rows {
        hash.update(row.to_string());
        hash.update([0]);
    }
    let snapshot = super::hex(&hash.finalize());
    if args.get("snapshotId").is_some_and(|id| id != &snapshot) {
        return Err(Fault::new(
            "CURSOR_STALE",
            "Tree changed. Read the first page again.",
        ));
    }
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;
    let limit = args["limit"].as_u64().unwrap_or(32).clamp(1, 128) as usize;
    let count = rows.len();
    let next = offset.saturating_add(limit);
    result["snapshotId"] = json!(snapshot);
    result["count"] = json!(count);
    result["offset"] = json!(offset);
    result["nextOffset"] = json!((next < count).then_some(next));
    result["truncated"] = json!(truncated);
    result[field] = Value::Array(rows.into_iter().skip(offset).take(limit).collect());
    Ok(())
}

fn spatial(result: &mut Value, args: &Value, tree: &Value) -> Result<(), Fault> {
    let views = tree["views"]
        .as_array()
        .ok_or_else(|| Fault::new("NOT_CAPTURED", "No spatial tree is available for this host"))?;
    let truncated = tree["truncated"] == true;
    if let Some(key) = args["viewport"].as_str() {
        let mut matching = views.iter().filter(|view| view["key"] == key);
        let view = matching
            .next()
            .ok_or_else(|| Fault::new("NOT_FOUND", "No visible 3D viewport has this key"))?;
        if matching.next().is_some() {
            return Err(Fault::new(
                "AMBIGUOUS_TARGET",
                "Multiple viewports have this key",
            ));
        }
        let rows = view["nodes"]
            .as_array()
            .ok_or_else(|| Fault::new("NOT_CAPTURED", "No spatial rows available"))?;
        result["viewport"] = json!(key);
        let nodes = rows
            .iter()
            .map(|row| {
                select(
                    row,
                    &["row", "id", "parent", "kind", "visible", "worldPosition"],
                )
            })
            .collect();
        tree_page(result, args, "nodes", nodes, truncated)?;
        if tree["selection"]["viewport"] == key {
            result["selection"] = tree["selection"].clone();
        }
    } else {
        let rows = views
            .iter()
            .map(|view| {
                let mut item = select(view, &["key", "name", "path"]);
                item["count"] = json!(view["nodes"].as_array().map(Vec::len));
                item
            })
            .collect();
        tree_page(result, args, "views", rows, truncated)?;
    }
    Ok(())
}

fn frame_rows(snapshot: &Value, field: &str, args: &Value) -> Vec<Value> {
    let n = args["limit"].as_u64().unwrap_or(8).min(48) as usize;
    let mut result: Vec<_> = snapshot[field]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .filter(|s| args.get("frame").is_none_or(|frame| frame == &s["frame"]))
        .take(n)
        .cloned()
        .collect();
    result.reverse();
    result
}

/// A page can cross a process boundary directly or through the shared Live
/// projection. Verify that the reply belongs to this read and makes progress.
pub fn valid_text_page(args: &Value, page: &Value) -> bool {
    let (Some(key), Some(offset), Some(count), Some(rows)) = (
        args["nodeKey"].as_str(),
        page["offset"].as_u64(),
        page["count"].as_u64(),
        page["items"].as_array(),
    ) else {
        return false;
    };
    let limit = args["limit"].as_u64().unwrap_or(12);
    let Some(next) = offset.checked_add(rows.len() as u64) else {
        return false;
    };
    if !(1..=48).contains(&limit)
        || offset != args["offset"].as_u64().unwrap_or(0)
        || rows.len() as u64 > limit
        || next > count
        || rows
            .iter()
            .enumerate()
            .any(|(i, row)| row["index"].as_u64() != Some(offset + i as u64))
    {
        return false;
    }
    let continuation = if next < count {
        !rows.is_empty() && page["nextOffset"].as_u64() == Some(next)
    } else {
        page["nextOffset"].is_null()
    };
    continuation
        && page["nodeKey"] == key
        && page["generation"].as_u64().is_some()
        && args
            .get("generation")
            .is_none_or(|v| *v == page["generation"])
        && page["snapshotId"].as_str().is_some_and(|s| !s.is_empty())
        && args
            .get("snapshotId")
            .is_none_or(|v| *v == page["snapshotId"])
        && matches!(page["unit"].as_str(), Some("line" | "fragment"))
        && page["layout"].is_object()
        && page["input"].is_object()
        && page["format"].is_object()
}

pub fn project(root: &Path, op: &str, args: &Value, mut snapshot: Value) -> Reply {
    if op == "ui.text@1"
        && let Some(code) = snapshot["textFault"].as_str()
    {
        let message = match code {
            "DENIED" => "Protected fields cannot be inspected",
            "INVALID_ARGUMENT" => "Choose a text editor or StyledText with a valid page",
            "AMBIGUOUS_TARGET" => "More than one item has this key",
            "NOT_FOUND" => "No matching text element",
            "BUSY" => "Another text request is pending",
            "REVISION_CONFLICT" => "Refresh the tree after a source or scene change",
            "DEADLINE_EXCEEDED" => "Text inspection timed out",
            "NOT_CAPTURED" => "The editor is not in the prepared frame",
            _ => return Err(Fault::new("HOST_FAILED", "Unable to inspect text")),
        };
        return Err(Fault::new(code, message));
    }
    if let Some(error) = snapshot["error"].as_str() {
        return Err(Fault::new(
            if error.contains("generation") {
                "REVISION_CONFLICT"
            } else {
                "HOST_FAILED"
            },
            diagnostic_text(root, error),
        ));
    }
    let generation = snapshot["trace"]["generation"]
        .as_u64()
        .or_else(|| snapshot["generation"].as_u64());
    if !INPUTS.contains(&op)
        && args
            .get("generation")
            .is_some_and(|v| v.as_u64() != generation)
    {
        return Err(Fault::new(
            "REVISION_CONFLICT",
            "Source generation changed. Refresh the UI tree.",
        ));
    }
    let mut result = json!({"generation":generation});
    match op {
        "ui.click@1" | "ui.fill@1" => result = snapshot,
        "ui.text@1" => {
            if args
                .get("snapshotId")
                .is_some_and(|id| id != &snapshot["snapshotId"])
            {
                return Err(Fault::new(
                    "CURSOR_STALE",
                    "Text, selection or geometry changed. Read the first page again.",
                ));
            }
            if !valid_text_page(args, &snapshot) {
                return Err(Fault::new(
                    "PROTOCOL_MISMATCH",
                    "Invalid text inspection reply",
                ));
            }
            result = select(
                &snapshot,
                &[
                    "generation",
                    "snapshotId",
                    "nodeKey",
                    "kind",
                    "documentRevision",
                    "selection",
                    "layout",
                    "format",
                    "input",
                    "unit",
                    "count",
                    "items",
                    "offset",
                    "nextOffset",
                ],
            );
        }
        "ui.model.read@1" => {
            if args
                .get("modelRevision")
                .is_some_and(|r| r != &snapshot["modelRevision"])
            {
                return Err(Fault::new(
                    "CURSOR_STALE",
                    "The model changed. Read the first page again.",
                ));
            }
            result = snapshot;
        }
        "ui.tree@1" => {
            let rows = snapshot["tree"]["nodes"]
                .as_array()
                .ok_or_else(|| Fault::new("NOT_CAPTURED", "UI tree is unavailable"))?;
            let nodes: Vec<_> = rows
                .iter()
                .map(|n| {
                    select(
                        n,
                        &["key", "parent", "kind", "name", "source", "componentSource"],
                    )
                })
                .collect();
            tree_page(
                &mut result,
                args,
                "nodes",
                nodes,
                snapshot["tree"]["truncated"] == true,
            )?;
        }
        "ui.spatial@1" => spatial(&mut result, args, &snapshot["spatialTree"])?,
        "ui.node@1" | "ui.wait@1" => {
            let key = args["nodeKey"].as_str().unwrap_or("root");
            let mut rows = snapshot["tree"]["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|n| n["key"] == key);
            let Some(node) = rows.next() else {
                if op == "ui.wait@1" {
                    return Ok(
                        json!({"generation":generation,"matched":false,"property":null,"nodePresent":false}),
                    );
                }
                return Err(Fault::new(
                    "NOT_FOUND",
                    "Node is absent from the inspected tree",
                ));
            };
            if rows.next().is_some() {
                return Err(Fault::new(
                    "AMBIGUOUS_TARGET",
                    "More than one UI node has this key",
                ));
            }
            let properties = if key == "root" {
                &snapshot["properties"]
            } else {
                &node["componentProperties"]
            };
            if op == "ui.wait@1" {
                let field = args["field"].as_str().unwrap_or("value");
                let prop = properties
                    .as_array()
                    .into_iter()
                    .flatten()
                    .chain(node["properties"].as_array().into_iter().flatten())
                    .find(|p| p["name"] == args["property"]);
                result["matched"] = json!(
                    prop.and_then(|p| p.get(field))
                        .is_some_and(|v| v == &args["equals"])
                );
                result["property"] = json!(prop);
            } else {
                result["node"] = node.clone();
                result["componentProperties"] = properties.clone();
            }
        }
        "ui.diagnostics@1" => {
            for key in [
                "reloadDiagnostic",
                "treeError",
                "diagnostics",
                "sourceVersions",
            ] {
                result[key] = snapshot[key].take();
            }
        }
        "ui.calls@1" | "ui.stack@1" => {
            let frames = snapshot["trace"]["frames"]
                .as_array()
                .ok_or_else(|| Fault::new("NOT_CAPTURED", "Call tracing is disabled"))?;
            if op == "ui.calls@1" {
                let limit = args["limit"].as_u64().unwrap_or(16).min(48) as usize;
                result["frames"] = json!(frames.iter().rev().take(limit).collect::<Vec<_>>());
                result["captureValues"] = snapshot["trace"]["captureValues"].clone();
            } else {
                let mut next = args["frame"].as_u64();
                let mut stack = vec![];
                while let Some(id) = next {
                    let Some(frame) = frames.iter().find(|f| f["id"] == id) else {
                        break;
                    };
                    stack.push(frame);
                    next = frame["parentId"].as_u64().filter(|p| *p < id);
                }
                if stack.is_empty() {
                    return Err(Fault::new(
                        "NOT_CAPTURED",
                        "Frame is outside retained history",
                    ));
                }
                stack.reverse();
                result["stack"] = json!(stack);
                result["truncated"] = json!(next.is_some());
            }
        }
        "ui.recording@1" => {
            if snapshot["recording"].is_null() {
                return Err(Fault::new("NOT_CAPTURED", "Recording is disabled"));
            }
            result["recording"] = snapshot["recording"].take();
        }
        "profile.summary@1" => {
            if snapshot["updatePlan"].is_null() {
                return Err(Fault::new(
                    "NOT_CAPTURED",
                    "Enable XRACK_PROFILE_UI before launch",
                ));
            }
            result["summary"] = summary(&snapshot, generation);
        }
        "profile.read@1" => {
            let mut plan = snapshot["updatePlan"].take();
            if plan.is_null() {
                return Err(Fault::new(
                    "NOT_CAPTURED",
                    "Enable XRACK_PROFILE_UI before launch",
                ));
            }
            if let Some(entries) = plan["entries"].as_array_mut() {
                entries.retain(|e| {
                    ["element", "component"]
                        .iter()
                        .all(|k| args.get(*k).is_none_or(|v| v == &e[*k]))
                        && args.get("inputProperty").is_none_or(|v| {
                            e["decisions"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .flat_map(|d| d["renderInputs"].as_array().into_iter().flatten())
                                .any(|input| input == v)
                        })
                });
                let max = args["limit"].as_u64().unwrap_or(8).min(48) as usize;
                result["planTruncated"] = json!(entries.len() > max);
                entries.truncate(max);
            }
            result["plan"] = plan;
            for key in ["updates", "renderSamples", "presentedFrames"] {
                result[key] = json!(frame_rows(&snapshot, key, args));
            }
            result["viewportStatistics"] = snapshot["viewportStatistics"].take();
        }
        _ => {
            return Err(Fault::new(
                "CAPABILITY_MISSING",
                "Unknown inspection operation",
            ));
        }
    }
    localize(&mut result, root);
    Ok(result)
}

fn percentiles(mut times: Vec<u64>) -> Value {
    if times.is_empty() {
        return Value::Null;
    }
    times.sort_unstable();
    let percentile = |n: usize| times[(times.len() * n).div_ceil(100) - 1];
    json!({"samples":times.len(),"p50":percentile(50),"p95":percentile(95),"max":percentile(100)})
}

fn summary(snapshot: &Value, generation: Option<u64>) -> Value {
    use std::collections::BTreeMap;
    // A timestamp from a previous source generation or a different frame must
    // never satisfy a missing presentation callback in the selected window.
    let rows = |key: &str| -> BTreeMap<u64, &Value> {
        snapshot[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|row| row["generation"].as_u64() == generation)
            .filter_map(|row| Some((row["frame"].as_u64()?, row)))
            .collect()
    };
    let renders = rows("renderSamples");
    let presentations = rows("presentedFrames");
    let mut cpu = Vec::new();
    let mut latency = Vec::new();
    let mut missing = Vec::new();
    for (&id, row) in &renders {
        if let Some(us) = row["cpuMicros"].as_u64() {
            cpu.push(us)
        }
        match presentations.get(&id) {
            Some(feedback) => {
                if let Some(us) = feedback["inputToPresentedMicros"].as_u64() {
                    latency.push(us)
                }
            }
            None => missing.push(id),
        }
    }
    let report = &snapshot["viewportStatistics"];
    let views: Vec<_> = report["views"]
        .as_array()
        .into_iter()
        .flatten()
        .take(16)
        .map(|v| {
            select(
                v,
                &[
                    "id",
                    "path",
                    "outputSize",
                    "rasterSize",
                    "samples",
                    "cpuRecordMicros",
                    "linkedWorkingBytes",
                ],
            )
        })
        .collect();
    let gpu = &report["gpu"];
    let gpu_views: Vec<_> = gpu["views"]
        .as_array()
        .into_iter()
        .flatten()
        .take(16)
        .map(|v| select(v, &["id", "path", "gpuNanos"]))
        .collect();
    json!({
        "renderSamples":renders.len(), "matchedPresentations":renders.len()-missing.len(),
        "withoutRetainedFeedback":missing, "updateCpuMicros":percentiles(cpu),
        "inputToPresentedMicros":percentiles(latency),
        "latestViewportSample":{"frame":report["frame"],"views":views,
            "gpuTimingSupported":report["gpuTimingSupported"],"gpuFrame":gpu["frame"],"gpuViews":gpu_views,
            "frameTiming":report["frameTiming"],"resourceFrame":report["resources"]["frame"],
            "backend":report["resources"]["graphicsBackend"],
            "truncated":report["truncated"]==true || gpu["truncated"]==true
                || report["views"].as_array().is_some_and(|v|v.len()>16)
                || gpu["views"].as_array().is_some_and(|v|v.len()>16)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_pages_reject_mixed_tokens_unbounded_data_and_repeated_offsets() {
        let args =
            json!({"nodeKey":"body","limit":2,"generation":3,"offset":1,"snapshotId":"3-11"});
        let page = json!({"nodeKey":"body","generation":3,"snapshotId":"3-11",
            "input":{},"format":{},"layout":{},"unit":"line","offset":1,
            "count":5,"nextOffset":3,"items":[{"index":1},{"index":2}]});
        assert!(valid_text_page(&args, &page));
        for (field, value) in [
            ("offset", json!(0)),
            ("generation", json!(4)),
            ("snapshotId", json!("3-12")),
            ("unit", json!("pixel")),
            ("count", json!(2)),
            ("nextOffset", json!(1)),
            ("nextOffset", json!(4)),
            ("nextOffset", Value::Null),
            ("nodeKey", json!("other")),
            ("items", json!([])),
            ("items", json!([{"index":1},{"index":1}])),
            ("items", json!([{"index":1},{"index":2},{"index":3}])),
        ] {
            let mut bad = page.clone();
            bad[field] = value;
            assert!(!valid_text_page(&args, &bad), "{bad}");
        }
        let mut end = page.clone();
        end["count"] = json!(3);
        end["nextOffset"] = Value::Null;
        assert!(valid_text_page(&args, &end));
        end["items"] = json!([]);
        end["count"] = json!(1);
        assert!(valid_text_page(&args, &end));
        end["nextOffset"] = json!(1);
        assert!(!valid_text_page(&args, &end));
        let mut wrap = page;
        wrap["offset"] = json!(u64::MAX);
        wrap["count"] = json!(u64::MAX);
        assert!(!valid_text_page(
            &json!({"nodeKey":"body","offset":u64::MAX}),
            &wrap
        ));
    }

    #[test]
    fn ui_pages_are_stable_only_while_the_exposed_structure_matches() {
        let root = Path::new("/project");
        let mut tree = json!({"generation":4,"tree":{"nodes":[
            {"key":"root","properties":[{"name":"unrelated","value":12}]},
            {"key":"button","parent":0}] }});
        let first = project(root, "ui.tree@1", &json!({"limit":1}), tree.clone()).unwrap();
        assert_eq!(first["nextOffset"], 1);
        assert_eq!(first["count"], 2);
        let next = json!({"offset":1,"snapshotId":first["snapshotId"]});
        tree["tree"]["nodes"][0]["properties"][0]["value"] = json!(13);
        let second = project(root, "ui.tree@1", &next, tree.clone()).unwrap();
        assert_eq!(second["nodes"][0]["key"], "button");
        tree["tree"]["nodes"][1]["key"] = json!("different");
        assert_eq!(
            project(root, "ui.tree@1", &next, tree.clone())
                .unwrap_err()
                .code,
            "CURSOR_STALE"
        );
        let wait = project(
            root,
            "ui.wait@1",
            &json!({"nodeKey":"button","property":"visible","equals":true}),
            tree,
        )
        .unwrap();
        assert_eq!(wait["matched"], false);
        assert_eq!(wait["nodePresent"], false);
        let diag = project(
            root,
            "ui.diagnostics@1",
            &json!({}),
            json!({"reloadDiagnostic":"/project/main.xr:5: invalid"}),
        )
        .unwrap();
        assert_eq!(diag["reloadDiagnostic"], "./main.xr:5: invalid");
    }

    #[test]
    fn spatial_listing_and_position_queries_do_not_mix_views() {
        let root = Path::new(".");
        let mut snapshot = json!({"generation":2,"spatialTree":{
            "views":[{"key":"left","nodes":[{"id":"actor","worldPosition":[1,0,2]}]},
                {"key":"right","nodes":[]}],
            "selection":{"viewport":"left","object":"actor"}}});
        let list = project(root, "ui.spatial@1", &json!({}), snapshot.clone()).unwrap();
        assert_eq!(list["count"], 2);
        assert_eq!(list["views"][0]["count"], 1);
        let get = |key| {
            project(
                root,
                "ui.spatial@1",
                &json!({"viewport":key}),
                snapshot.clone(),
            )
        };
        let left = get("left").unwrap();
        assert_eq!(left["nodes"][0]["worldPosition"], json!([1, 0, 2]));
        assert_eq!(left["selection"]["object"], "actor");
        assert!(get("right").unwrap().get("selection").is_none());
        assert_eq!(get("gone").unwrap_err().code, "NOT_FOUND");
        snapshot["spatialTree"]["views"][0]["nodes"][0]["worldPosition"] = json!([1, 1, 2]);
        let args = json!({"viewport":"left","snapshotId":left["snapshotId"]});
        assert_eq!(
            project(root, "ui.spatial@1", &args, snapshot)
                .unwrap_err()
                .code,
            "CURSOR_STALE"
        );
    }
    #[test]
    fn summary_does_not_substitute_submissions_or_old_frames_for_presentation() {
        let snapshot = json!({
            "renderSamples":[{"frame":9,"generation":2,"cpuMicros":17},{"frame":10,"generation":2,"cpuMicros":23}],
            "presentedFrames":[{"frame":9,"generation":1,"inputToPresentedMicros":1},{"frame":10,"generation":2,"inputToPresentedMicros":33}],
            "viewportStatistics":{"frame":10,"frameTiming":{"submitted":{"framesPerSecond":90},"presented":null}}
        });
        let result = summary(&snapshot, Some(2));
        assert_eq!(result["matchedPresentations"], 1);
        assert_eq!(result["withoutRetainedFeedback"], json!([9]));
        assert_eq!(result["updateCpuMicros"]["p95"], 23);
        assert_eq!(result["inputToPresentedMicros"]["p50"], 33);
        assert!(result["latestViewportSample"]["frameTiming"]["presented"].is_null());
        assert!(result["latestViewportSample"]["gpuFrame"].is_null());
        assert!(summary(&json!({}), Some(8))["updateCpuMicros"].is_null());
    }

    #[test]
    fn model_revision_and_generation_cannot_mix_across_pages() {
        let rows = json!({"modelRevision":["101","7"],"generation":2,"items":["a"]});
        let query = json!({"modelRevision":["101","6"],"generation":2});
        assert_eq!(
            project(Path::new("."), "ui.model.read@1", &query, rows.clone())
                .unwrap_err()
                .code,
            "CURSOR_STALE"
        );
        assert_eq!(
            project(
                Path::new("."),
                "ui.model.read@1",
                &json!({"generation":1}),
                rows
            )
            .unwrap_err()
            .code,
            "REVISION_CONFLICT"
        );
    }
}
