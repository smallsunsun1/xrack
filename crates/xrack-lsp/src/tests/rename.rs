use super::*;

#[test]
fn references_and_rename_use_declaration_identity_across_workspace_files() {
    let root = workspace_fixture("rename");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let root_uri = workspace.uri(&root).unwrap();
    let widget = workspace.uri(&root.join("widget.xr")).unwrap();
    let app = workspace.uri(&root.join("app.xr")).unwrap();
    let unopened = workspace.uri(&root.join("unopened.xr")).unwrap();
    let declaration = "export component Card inherits Rectangle { in property <int> count; }";
    let client = "import { Card as Tile } from \"widget.xr\";\ncomponent App inherits Window {\n tile := Tile { count <- 3; }\n Text { text <- \"🙂\" + tile.count; }\n}";
    std::fs::write(
        root.join("widget.xr"),
        "export component Saved inherits Rectangle {}",
    )
    .unwrap();
    std::fs::write(root.join("unopened.xr"), "import { Card } from \"widget.xr\"; component Another inherits Window { Card { count <- 9; } }").unwrap();
    let request = |id, method: &str, uri: &str, text: &str, marker: &str, name: &str| {
        let offset = text.find(marker).unwrap() + marker.len() - 1;
        let (line, character) = analysis::Source::new(text).coordinates(offset);
        json!({"jsonrpc":"2.0","id":id,"method":method,"params":{"textDocument":{"uri":uri},"position":{"line":line,"character":character},"newName":name,"context":{"includeDeclaration":false}}})
    };
    let open = |uri: &str, text: &str| json!({"jsonrpc":"2.0", "method":"textDocument/didOpen", "params":{"textDocument":{"uri":uri,"version":1,"text":text}}});
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"rootUri":root_uri}}),
        open(&widget, declaration),
        open(&app, client),
        request(2, "textDocument/references", &app, client, "tile.count", ""),
        request(
            3,
            "textDocument/rename",
            &app,
            client,
            "tile.count",
            "quantity",
        ),
        request(
            4,
            "textDocument/rename",
            &widget,
            declaration,
            "Card",
            "PanelCard",
        ),
        request(
            5,
            "textDocument/rename",
            &app,
            client,
            "as Tile",
            "PanelTile",
        ),
        request(
            6,
            "textDocument/prepareRename",
            &app,
            client,
            "tile.count",
            "",
        ),
        request(7, "textDocument/rename", &app, client, "tile.count", "tile"),
    ]);
    let response = |id| messages.iter().find(|message| message["id"] == id).unwrap();
    assert_eq!(response(2)["result"].as_array().unwrap().len(), 3);
    let edits = |id, uri: &str| {
        response(id)["result"]["changes"][uri]
            .as_array()
            .map_or(0, Vec::len)
    };
    assert_eq!(
        [edits(3, &app), edits(3, &widget), edits(3, &unopened)],
        [2, 1, 1]
    );
    assert_eq!(
        [edits(4, &app), edits(4, &widget), edits(4, &unopened)],
        [1, 1, 2]
    );
    assert_eq!(
        [edits(5, &app), edits(5, &widget), edits(5, &unopened)],
        [2, 0, 0]
    );
    assert_eq!(response(6)["result"]["placeholder"], "count");
    // The instance ID and a property on that instance occupy different scopes.
    assert_eq!(
        [edits(7, &app), edits(7, &widget), edits(7, &unopened)],
        [2, 1, 1]
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn reference_requests_observe_preceding_buffer_updates_over_stdio() {
    let uri = "untitled:counter.xr";
    let first = "component App inherits Window { property <int> count; Text { text <- \"\" + root.count; } }";
    let second = first.replace("count", "total");
    let request = |id, text: &str, spelling: &str| {
        let offset = text.rfind(spelling).unwrap();
        let (line, character) = analysis::Source::new(text).coordinates(offset);
        json!({"jsonrpc":"2.0","id":id,"method":"textDocument/references","params":{
            "textDocument":{"uri":uri}, "position":{"line":line,"character":character},
            "context":{"includeDeclaration":true}
        }})
    };
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"version":1,"text":first}}}),
        request(2, first, "count"),
        json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":2},"contentChanges":[{"text":format!("\n{second}")} ]}}),
        request(3, &format!("\n{second}"), "total"),
    ]);
    for (id, line) in [(2, 0), (3, 1)] {
        let response = messages.iter().find(|message| message["id"] == id).unwrap();
        let references = response["result"].as_array().unwrap();
        assert_eq!(references.len(), 2);
        assert!(
            references.iter().all(
                |location| location["uri"] == uri && location["range"]["start"]["line"] == line
            )
        );
    }
}

#[test]
fn definition_and_rename_use_inherited_private_members_and_fall_back_during_edits() {
    let root = workspace_fixture("semantic-navigation");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let base_path = root.join("base.xr");
    let base_uri = workspace.uri(&base_path).unwrap();
    let app_uri = workspace.uri(&root.join("app.xr")).unwrap();
    let base = "export component Base inherits Window { property <int> hidden-count: 1; }";
    std::fs::write(&base_path, base).unwrap();
    let app = "import { Base } from \"base.xr\"; component App inherits Base { Text { text <- \"🙂\" + root.hidden-count; } }";
    let incomplete = app.replace("root.hidden-count", "root");
    let open = json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":app_uri,"version":1,"text":app}}});
    let request = |id, method: &str, text: &str, marker: &str| {
        let (line, character) =
            analysis::Source::new(text).coordinates(text.rfind(marker).unwrap());
        json!({"jsonrpc":"2.0","id":id,"method":method,"params":{"textDocument":{"uri":app_uri},
            "position":{"line":line,"character":character},"newName":"private-total"}})
    };
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"rootUri":workspace.uri(&root)}}),
        open,
        request(2, "textDocument/definition", app, "hidden-count"),
        request(3, "textDocument/rename", app, "hidden-count"),
        json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{
            "textDocument":{"uri":app_uri,"version":2},"contentChanges":[{"text":incomplete.trim_end_matches('}')}]
        }}),
        request(4, "textDocument/definition", &incomplete, "Base"),
    ]);
    let response = |id| messages.iter().find(|message| message["id"] == id).unwrap();
    assert_eq!(
        response(2)["result"],
        location_at(
            &base_uri,
            &base.replace("hidden-count", "|hidden-count"),
            "hidden-count"
        )
    );
    let edits = &response(3)["result"]["changes"];
    assert_eq!(edits[&base_uri].as_array().unwrap().len(), 1);
    assert_eq!(edits[&app_uri].as_array().unwrap().len(), 1);
    assert_eq!(response(4)["result"]["uri"], base_uri);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn workspace_search_and_auto_import_use_indexed_exports_and_unsaved_names() {
    let root = workspace_fixture("auto-import");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let widgets = root.join("widgets.xr");
    let widget_uri = workspace.uri(&widgets).unwrap();
    let app_uri = workspace.uri(&root.join("app.xr")).unwrap();
    let typed_uri = workspace.uri(&root.join("nested/typed.xr")).unwrap();
    std::fs::write(&widgets, "export component OldCard inherits Rectangle {}").unwrap();
    std::fs::write(
        root.join("cycle.xr"),
        "import { App } from \"app.xr\"; export component CardCycle inherits App {}",
    )
    .unwrap();
    let app = "// keep this comment\r\nexport component App inherits Window {\r\n  car\r\n}";
    let typed = "component Typed inherits Window { property <card> value; }";
    let typed_position = analysis::Source::new(typed).coordinates(typed.find("card").unwrap() + 4);
    let (line, character) = analysis::Source::new(app).coordinates(app.find("car").unwrap() + 3);
    let open = |uri: &str, text: &str| json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"version":1,"text":text}}});
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"rootUri":workspace.uri(&root)}}),
        open(
            &widget_uri,
            "export component CardView inherits Rectangle {} component CardPrivate inherits Rectangle {} export struct CardData { count: int }",
        ),
        open(&app_uri, app),
        open(&typed_uri, typed),
        json!({"jsonrpc":"2.0","id":2,"method":"workspace/symbol","params":{"query":"cardv"}}),
        json!({"jsonrpc":"2.0","id":3,"method":"textDocument/completion","params":{"textDocument":{"uri":app_uri},"position":{"line":line,"character":character}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"textDocument/completion","params":{"textDocument":{"uri":typed_uri},"position":{"line":typed_position.0,"character":typed_position.1}}}),
    ]);
    let response = |id| messages.iter().find(|message| message["id"] == id).unwrap();
    let symbols = response(2)["result"].as_array().unwrap();
    assert_eq!(symbols.len(), 1);
    assert_eq!(symbols[0]["name"], "CardView");
    assert_eq!(symbols[0]["location"]["uri"], widget_uri);
    let items = response(3)["result"].as_array().unwrap();
    let auto_imports: Vec<_> = items
        .iter()
        .filter(|item| item.get("additionalTextEdits").is_some())
        .collect();
    assert_eq!(auto_imports.len(), 1, "{items:?}");
    let candidate = auto_imports[0];
    assert_eq!(candidate["label"], "CardView");
    let edit = &candidate["additionalTextEdits"][0];
    assert_eq!(edit["range"]["start"], json!({"line":1,"character":0}));
    assert_eq!(
        edit["newText"],
        "import { CardView } from \"widgets.xr\";\r\n"
    );
    let records: Vec<_> = response(4)["result"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item.get("additionalTextEdits").is_some())
        .collect();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["label"], "CardData");
    assert_eq!(
        records[0]["additionalTextEdits"][0]["newText"],
        "import { CardData } from \"../widgets.xr\";\n"
    );
    let edited = app
        .replace(
            "export component",
            &format!("{}export component", edit["newText"].as_str().unwrap()),
        )
        .replace("car\r\n", "CardView {}\r\n");
    let entry = xrack_parser::parse(&edited).unwrap();
    let buffers = BTreeMap::from([(widgets, "export component CardView inherits Rectangle {}")]);
    let document = xrack_ir::modules::resolve_document(
        entry,
        &root.join("app.xr"),
        None,
        &buffers,
        &mut BTreeMap::new(),
        None,
    )
    .unwrap();
    assert!(xrack_ir::semantic::resolve_symbols(&document).is_ok());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn rename_allows_equal_names_in_independent_component_and_handler_scopes() {
    let source = r#"component One inherits Window {
        property <int> count: 1;
        callback first(int) -> int;
        first(value) => { value + root.count }
        callback second(int) -> int;
        second(total) => { total }
    }
    component Two inherits Window {
        property <int> total: 2;
        Text { text <- "" + root.total; }
    }"#;
    let request = |id, marker: &str, new_name: &str| {
        let offset = source.find(marker).unwrap();
        let (line, character) = analysis::Source::new(source).coordinates(offset);
        json!({"jsonrpc":"2.0","id":id,"method":"textDocument/rename","params":{
            "textDocument":{"uri":URI},"position":{"line":line,"character":character},"newName":new_name
        }})
    };
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":URI,"version":1,"text":source}
        }}),
        request(2, "count: 1", "total"),
        request(3, "value +", "total"),
    ]);
    let edits = |id| {
        let response = messages.iter().find(|message| message["id"] == id).unwrap();
        response["result"]["changes"][URI]
            .as_array()
            .unwrap_or_else(|| panic!("{response}"))
    };
    assert_eq!(edits(2).len(), 2);
    assert_eq!(edits(3).len(), 2);
    assert!(
        edits(2)
            .iter()
            .chain(edits(3))
            .all(|edit| edit["range"]["start"]["line"].as_u64().unwrap() < 7)
    );
}

#[test]
fn rename_rejects_duplicate_declarations_and_capture_in_both_directions() {
    let source = r#"component App inherits Window {
        property <int> count: 1;
        property <int> total: 2;
        callback calculate(int) -> int;
        calculate(shadow) => { count + shadow + total }
        Rectangle {
            property <int> local: 3;
            Text { text <- "" + total; }
        }
    }"#;
    let request = |id, marker: &str, new_name: &str| {
        let offset = source.find(marker).unwrap();
        let (line, character) = analysis::Source::new(source).coordinates(offset);
        json!({"jsonrpc":"2.0","id":id,"method":"textDocument/rename","params":{
            "textDocument":{"uri":URI},"position":{"line":line,"character":character},"newName":new_name
        }})
    };
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":URI,"version":1,"text":source}
        }}),
        request(2, "count: 1", "total"),
        request(3, "count: 1", "shadow"),
        request(4, "shadow +", "total"),
        request(5, "local: 3", "total"),
        request(6, "local: 3", "count"),
    ]);
    let response = |id| messages.iter().find(|message| message["id"] == id).unwrap();
    for id in 2..=5 {
        assert_eq!(response(id)["error"]["code"], -32602, "{}", response(id));
    }
    assert_eq!(
        response(6)["result"]["changes"][URI]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn rename_checks_scopes_in_incomplete_buffers() {
    let source = r#"component App inherits Window {
        property <int> count;
        property <int> total;
        Text { text: "" + root.count;
    "#;
    let (line, character) =
        analysis::Source::new(source).coordinates(source.find("count").unwrap());
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":URI,"version":1,"text":source}
        }}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/rename","params":{
            "textDocument":{"uri":URI},"position":{"line":line,"character":character},"newName":"total"
        }}),
        json!({"jsonrpc":"2.0","id":3,"method":"textDocument/rename","params":{
            "textDocument":{"uri":URI},"position":{"line":line,"character":character},"newName":"amount"
        }}),
    ]);
    let response = |id| messages.iter().find(|message| message["id"] == id).unwrap();
    assert_eq!(response(2)["error"]["code"], -32602);
    assert_eq!(
        response(3)["result"]["changes"][URI]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn rename_rejects_conflicts_in_unedited_transitive_importers() {
    let root = workspace_fixture("rename-importer-conflict");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let base = root.join("base.xr");
    let base_uri = workspace.uri(&base).unwrap();
    let source = "export component Base inherits Window { property <int> count: 1; }";
    std::fs::write(&base, source).unwrap();
    std::fs::write(
        root.join("bridge.xr"),
        "import { Base } from \"base.xr\"; export component Bridge inherits Base {}",
    )
    .unwrap();
    std::fs::write(
        root.join("app.xr"),
        "import { Bridge } from \"bridge.xr\"; component App inherits Bridge { property <int> total: 2; }",
    ).unwrap();
    let (line, character) =
        analysis::Source::new(source).coordinates(source.find("count").unwrap());
    let rename = |id, name| {
        json!({"jsonrpc":"2.0","id":id,"method":"textDocument/rename","params":{
            "textDocument":{"uri":base_uri},"position":{"line":line,"character":character},"newName":name
        }})
    };
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"rootUri":workspace.uri(&root)}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":base_uri,"version":1,"text":source}
        }}),
        rename(2, "total"),
        rename(3, "amount"),
    ]);
    let response = |id| messages.iter().find(|message| message["id"] == id).unwrap();
    assert_eq!(response(2)["error"]["code"], -32602);
    let changes = response(3)["result"]["changes"].as_object().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[&base_uri].as_array().unwrap().len(), 1);
    std::fs::remove_dir_all(root).unwrap();
}
