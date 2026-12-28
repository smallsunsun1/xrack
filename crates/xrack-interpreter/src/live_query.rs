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

pub(crate) fn run_query(
    query: Query,
    ui: &WeakComponent<ReloadableInstance>,
    editor: &EditorSources,
) -> Json {
    match query {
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
