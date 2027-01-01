//! The legacy socket and the local DevTools bridge use the same typed UI requests.
use crate::{
    ReloadableInstance,
    live::EditorSources,
    live_inspect::{ModelQuery, model_page},
};
use serde::Deserialize;
use serde_json::{Value as Json, json};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use xrack_runtime::{InspectionInput, RecordedAction, WeakComponent};
const TIMEOUT: Duration = Duration::from_secs(2);
#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum Query {
    ReadModel(ModelQuery),
    ReadText(TextQuery),
    Input(InputQuery),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct InputQuery {
    generation: u64,
    input: InputAction,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum InputAction {
    Click { id: String },
    Fill { id: String, text: String },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct TextQuery {
    text_node: String,
    offset: usize,
    limit: usize,
    generation: Option<u64>,
}

fn text_reply(key: &str, generation: u64, page: xrack_runtime::InspectedText) -> Json {
    let selection = page.selection.map(|[anchor, caret]| {
        json!({
            "anchor":anchor,"caret":caret,"start":anchor.min(caret),"end":anchor.max(caret),
            "reversed":caret<anchor,"utf16":page.selection_utf16
        })
    });
    let next = page.offset.saturating_add(page.items.len());
    let items: Vec<_> = page
        .items
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            let cell = r.cell.map(|[row, column, rows, columns, depth]| {
                json!({
                    "row":row,"column":column,"rowSpan":rows,"columnSpan":columns,"depth":depth
                })
            });
            json!({"index":page.offset+i,"displayRange":r.range,"bounds":r.rect,"visible":r.visible,
            "rtl":r.rtl,"cell":cell,"marks":r.marks})
        })
        .collect();
    json!({
        "nodeKey":key,"kind":page.kind,"generation":generation,"snapshotId":format!("{}-{}",generation,page.snapshot),
        "documentRevision":page.revision.to_string(),"selection":selection,
        "input":{"focused":page.focused,"readOnly":page.read_only,"placeholder":page.placeholder,
            "composing":page.composing,"preeditRange":page.preedit,
            "committed":{"bytes":page.committed[0],"utf16":page.committed[1]},
            "displayed":{"bytes":page.displayed[0],"utf16":page.displayed[1]}},
        "format":{"runs":page.runs,"links":page.links,"anchors":page.anchors,"images":page.images,
            "paragraphs":page.paragraphs,"tables":page.tables},
        "layout":{"space":"logical-window","viewport":page.viewport,"caret":page.caret,
            "scroll":page.scroll,"maxScroll":page.max_scroll,"lines":page.line_count,
            "handles":page.handles,"magnifier":page.magnifier},
        "unit":page.unit,"offset":page.offset,"count":page.count,
        "items":items,"nextOffset":(next<page.count).then_some(next)
    })
}

fn read_text(
    ui: &WeakComponent<ReloadableInstance>,
    query: TextQuery,
) -> Result<Json, &'static str> {
    use xrack_runtime::{ComponentExt, TextInspectionRequest};
    if !(1..=48).contains(&query.limit) || query.text_node.is_empty() {
        return Err("INVALID_ARGUMENT");
    }
    let deadline = Instant::now() + TIMEOUT;
    let (tx, rx) = mpsc::channel();
    ui.upgrade_in_event_loop(move |live| {
        let result = (|| {
            let generation = live.source_generation();
            if query.generation.is_some_and(|n| n != generation) {
                return Err("REVISION_CONFLICT");
            }
            if Instant::now() >= deadline {
                return Err("DEADLINE_EXCEEDED");
            }
            let (scene, path) = crate::live_inspect::text_target(&live, &query.text_node)?;
            let (reply, result) = mpsc::channel();
            live.inspector().request_text(
                &scene,
                TextInspectionRequest {
                    generation,
                    deadline,
                    path,
                    offset: query.offset,
                    limit: query.limit,
                    reply,
                },
            );
            Ok((query.text_node, generation, result))
        })();
        let _ = tx.send(result);
    })
    .map_err(|_| "BUSY")?;
    let left = || deadline.saturating_duration_since(Instant::now());
    let (key, generation, reply) = rx.recv_timeout(left()).map_err(|_| "DEADLINE_EXCEEDED")??;
    let page = reply
        .recv_timeout(left())
        .map_err(|_| "DEADLINE_EXCEEDED")??;
    Ok(text_reply(&key, generation, page))
}

pub(crate) fn run_query(
    query: Query,
    ui: &WeakComponent<ReloadableInstance>,
    editor: &EditorSources,
) -> Json {
    match query {
        Query::ReadText(query) => {
            let mut response =
                read_text(ui, query).unwrap_or_else(|code| json!({"textFault":code}));
            response["sourceVersions"] = json!(editor.source_versions());
            response
        }
        Query::ReadModel(query) => {
            let (reply, received) = mpsc::channel();
            let sources = editor.clone();
            match ui.upgrade_in_event_loop(move |ui| {
                let _ = reply.send(model_page(&ui, &query, sources.source_versions()));
            }) {
                Ok(()) => received
                    .recv_timeout(TIMEOUT)
                    .unwrap_or_else(|error| json!({"error": error.to_string()})),
                Err(error) => json!({"error": error.to_string()}),
            }
        }
        Query::Input(query) => {
            let action = match query.input {
                InputAction::Click { id } => RecordedAction::Click { id },
                InputAction::Fill { id, text } if text.len() <= 2048 => {
                    RecordedAction::Fill { id, text }
                }
                InputAction::Fill { .. } => {
                    return json!({"error": "Text input exceeds 2048 bytes"});
                }
            };
            let (reply, received) = mpsc::channel();
            let generation = query.generation;
            let input = InspectionInput {
                action,
                generation,
                deadline: Instant::now() + TIMEOUT,
                reply,
            };
            match ui.upgrade_in_event_loop(move |ui| ui.inspector().queue_input(input)) {
                Ok(()) => match received.recv_timeout(TIMEOUT) {
                    Ok(Ok(())) => json!({"applied": true, "generation": generation}),
                    Ok(Err(error)) => json!({"error": error}),
                    Err(error) => json!({"error": error.to_string()}),
                },
                Err(error) => json!({"error": error.to_string()}),
            }
        }
    }
}
