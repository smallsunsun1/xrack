//! Common fixtures and request helpers for the language server tests.

use super::*;

mod animation;
mod asset_paths;
mod builtin_contract;
mod campaign;
mod capture_targets;
mod captures;
mod combat;
mod completion_edits;
mod controls;
mod diagnostics;
mod document_formatting;
mod effects;
mod game_input;
mod game_navigation;
mod game_physics;
mod game_state;
mod game_world;
mod geometry;
mod grid_games;
mod imports;
mod language;
mod layout;
mod lighting;
mod materials;
mod media;
mod mesh;
mod models;
mod navigation;
mod particles;
mod physics;
mod physics_bodies;
mod platform;
mod racing;
mod rename;
mod replay;
mod scene_loaders;
mod scene_queries;
mod scene_sources;
mod scene_tools;
mod spatial_nodes;
mod spawning;
mod sprites;
mod stage_editing;
mod symbols;
mod text_input;
mod tiles;
mod ui_modules;
mod views;
mod workspace;

const URI: &str = "file:///demo.xr";

fn complete_at(marker: &str) -> Vec<Value> {
    complete_in(marker, None)
}

fn complete_in(marker: &str, workspace: Option<&completion::Workspace<'_>>) -> Vec<Value> {
    let (before, after) = marker.split_once('|').expect("cursor marker");
    let line = before.bytes().filter(|&b| b == b'\n').count();
    let column = before.rsplit('\n').next().unwrap().encode_utf16().count();
    completion::complete(&format!("{before}{after}"), line, column, workspace)
}

fn fixture_uri(name: &str) -> String {
    let drive = if cfg!(windows) { "C:/" } else { "" };
    format!("file:///{drive}xrack-completion-fixture/{name}")
}

pub(crate) fn workspace_file_uri(path: &std::path::Path) -> String {
    completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(path)
        .unwrap()
}

fn request_at(
    method: &str,
    uri: &str,
    marker: &str,
    workspace: Option<&completion::Workspace<'_>>,
) -> Value {
    let (before, after) = marker.split_once('|').unwrap();
    let line = before.bytes().filter(|&byte| byte == b'\n').count();
    let character = before.rsplit('\n').next().unwrap().encode_utf16().count();
    completion::query(
        method,
        uri,
        &format!("{before}{after}"),
        Some((line, character)),
        workspace,
    )
}

fn location_at(uri: &str, marker: &str, name: &str) -> Value {
    let start = marker.find(&format!("|{name}")).unwrap();
    let mut text = marker.to_owned();
    text.remove(start);
    let range = analysis::Source::new(&text).range(start, start + name.len());
    json!({ "uri": uri, "range": range })
}

pub(crate) fn workspace_fixture(name: &str) -> std::path::PathBuf {
    let root = std::env::var_os("TEST_TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("xrack-lsp-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    root.canonicalize().unwrap()
}

fn serve_bytes(input: &[u8], output: &mut impl io::Write) -> io::Result<ExitCode> {
    let (events, receiver) = mpsc::channel();
    server_events::read_input(input, events.clone());
    serve(receiver, events, output)
}

fn exchange(messages: Vec<Value>) -> Vec<Value> {
    let mut input = Vec::new();
    for message in messages {
        protocol::write_message(&mut input, &message).unwrap();
    }
    let mut output = Vec::new();
    serve_bytes(&input, &mut output).unwrap();
    let mut output = output.as_slice();
    std::iter::from_fn(|| protocol::read_message(&mut output).unwrap()).collect()
}

fn request_document_symbols(id: i32, uri: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"textDocument/documentSymbol","params":{"textDocument":{"uri":uri}}})
}
