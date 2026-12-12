use super::*;

#[test]
fn a_new_unsaved_import_satisfies_a_previously_missing_dependency() {
    let root = workspace_fixture("new-import");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let app = workspace.uri(&root.join("app.xr")).unwrap();
    let dependency = workspace.uri(&root.join("new.xr")).unwrap();
    let open = |uri: &str, text: &str| json!({"jsonrpc":"2.0", "method":"textDocument/didOpen", "params":{"textDocument":{"uri":uri,"version":1,"text":text}}});
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        open(
            &app,
            "import { NewItem } from \"new.xr\"; component App inherits Window { NewItem {} }",
        ),
        open(
            &dependency,
            "export component NewItem inherits Rectangle {}",
        ),
    ]);
    let reports: Vec<_> = messages
        .iter()
        .filter(|message| message["params"]["uri"] == app)
        .collect();
    assert_eq!(reports.len(), 2);
    assert!(
        reports[0]["params"]["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains("could not open")
    );
    assert_eq!(reports[1]["params"]["diagnostics"], json!([]));
    assert!(!root.join("new.xr").exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn watched_import_creation_and_deletion_refresh_open_dependents() {
    let root = workspace_fixture("watched-import");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let app = workspace.uri(&root.join("app.xr")).unwrap();
    let dependency = root.join("item.xr");
    let mut documents = BTreeMap::from([(
        app.clone(),
        Document {
            version: 1,
            text: "import { Item } from \"item.xr\"; component App inherits Window { Item {} }"
                .into(),
            analysis: analysis::Analysis::default(),
        },
    )]);
    let mut published = BTreeMap::new();
    let mut output = Vec::new();
    refresh_analysis(
        &mut output,
        &mut documents,
        &mut published,
        Some(&app),
        BTreeSet::new(),
    )
    .unwrap();
    assert!(
        published[&app]["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains("could not open")
    );
    std::fs::write(&dependency, "export component Item inherits Rectangle {}").unwrap();
    let changed = BTreeSet::from([normalize_source_path(&dependency)]);
    refresh_analysis(
        &mut output,
        &mut documents,
        &mut published,
        None,
        changed.clone(),
    )
    .unwrap();
    assert_eq!(published[&app]["diagnostics"], json!([]));
    std::fs::remove_file(dependency).unwrap();
    refresh_analysis(&mut output, &mut documents, &mut published, None, changed).unwrap();
    assert!(
        published[&app]["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains("could not open")
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn index_progress_waits_for_client_ack_and_reports_completion() {
    let root = workspace_fixture("index-progress");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    std::fs::write(
        root.join("card.xr"),
        "export component Card inherits Rectangle {}",
    )
    .unwrap();
    let initialize = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "rootUri":workspace.uri(&root),"capabilities":{"window":{"workDoneProgress":true}}
    }});
    let initialized = json!({"jsonrpc":"2.0","method":"initialized","params":{}});
    let search =
        json!({"jsonrpc":"2.0","id":2,"method":"workspace/symbol","params":{"query":"Card"}});
    let messages = exchange(vec![
        initialize.clone(),
        initialized.clone(),
        json!({"jsonrpc":"2.0","id":"xrack-index-0","result":null}),
        search.clone(),
    ]);
    let create = messages
        .iter()
        .position(|message| message["method"] == "window/workDoneProgress/create")
        .unwrap();
    assert_eq!(messages[create]["params"]["token"], "xrack-index-0");
    let reports: Vec<_> = messages
        .iter()
        .enumerate()
        .filter(|(_, message)| message["method"] == "$/progress")
        .collect();
    assert!(
        reports.iter().all(|(position, message)| *position > create
            && message["params"]["token"] == "xrack-index-0")
    );
    assert_eq!(
        reports.first().unwrap().1["params"]["value"]["kind"],
        "begin"
    );
    assert!(
        reports
            .iter()
            .any(|(_, message)| message["params"]["value"]["percentage"] == 100)
    );
    assert_eq!(reports.last().unwrap().1["params"]["value"]["kind"], "end");
    assert_eq!(
        messages.iter().find(|message| message["id"] == 2).unwrap()["result"][0]["name"],
        "Card"
    );

    let rejected = exchange(vec![
        initialize,
        initialized,
        json!({"jsonrpc":"2.0","id":"xrack-index-0","error":{"code":-32601,"message":"unsupported"}}),
        search,
    ]);
    assert!(
        !rejected
            .iter()
            .any(|message| message["method"] == "$/progress")
    );
    assert_eq!(
        rejected.iter().find(|message| message["id"] == 2).unwrap()["result"][0]["name"],
        "Card"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn cancelling_an_index_request_returns_one_error_and_keeps_the_session_usable() {
    let uri = "untitled:cancel.xr";
    let text = "component Demo inherits Window { property <int> count; Text { text <- \"\" + root.count; } }";
    let (line, character) = analysis::Source::new(text).coordinates(text.rfind("count").unwrap());
    let reference = |id| {
        json!({"jsonrpc":"2.0","id":id,"method":"textDocument/references","params":{
            "textDocument":{"uri":uri},"position":{"line":line,"character":character},"context":{"includeDeclaration":true}
        }})
    };
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":uri,"version":1,"text":text}
        }}),
        reference("cancel-me"),
        json!({"jsonrpc":"2.0","method":"$/cancelRequest","params":{"id":"cancel-me"}}),
        reference("keep-me"),
    ]);
    let cancelled: Vec<_> = messages
        .iter()
        .filter(|message| message["id"] == "cancel-me")
        .collect();
    assert_eq!(cancelled.len(), 1);
    assert_eq!(cancelled[0]["error"]["code"], -32800);
    let completed = messages
        .iter()
        .find(|message| message["id"] == "keep-me")
        .unwrap();
    assert_eq!(completed["result"].as_array().unwrap().len(), 2);
}

#[test]
fn consecutive_edits_publish_the_latest_version_before_an_index_query() {
    let uri = "untitled:edit-burst.xr";
    let first = "component Demo inherits Window { property <int> count; Text { text <- \"\" + root.count; } }";
    let final_text = format!("\n{}", first.replace("count", "total"));
    let (line, character) =
        analysis::Source::new(&final_text).coordinates(final_text.rfind("total").unwrap());
    let change = |version, text: &str| {
        json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{
            "textDocument":{"uri":uri,"version":version},"contentChanges":[{"text":text}]
        }})
    };
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":uri,"version":1,"text":first}
        }}),
        change(2, "component Demo inherits Window {"),
        change(3, &final_text),
        change(2, first),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/references","params":{
            "textDocument":{"uri":uri},"position":{"line":line,"character":character},"context":{"includeDeclaration":true}
        }}),
    ]);
    let versions: Vec<_> = messages
        .iter()
        .filter(|message| message["method"] == "textDocument/publishDiagnostics")
        .map(|message| message["params"]["version"].as_i64().unwrap())
        .collect();
    assert_eq!(versions, [1, 3]);
    let references = &messages.iter().find(|message| message["id"] == 2).unwrap()["result"];
    assert_eq!(references.as_array().unwrap().len(), 2);
    assert!(
        references
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["range"]["start"]["line"] == 1)
    );
}
