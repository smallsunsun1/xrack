use super::*;

#[test]
fn missing_component_diagnostic_offers_a_versioned_quick_fix() {
    let root = workspace_fixture("import-quick-fix");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let app = workspace.uri(&root.join("app.xr")).unwrap();
    let widget = root.join("widgets.xr");
    let widget_uri = workspace.uri(&widget).unwrap();
    std::fs::write(&widget, "export component SavedName inherits Rectangle {}").unwrap();
    std::fs::write(
        root.join("private.xr"),
        "component Card inherits Rectangle {}",
    )
    .unwrap();
    std::fs::write(
        root.join("cycle.xr"),
        "import { App } from \"app.xr\"; export component Card inherits App {}",
    )
    .unwrap();
    let source = "// Comment\r\nexport component App inherits Window { card := Card {} }";
    let open = |uri: &str, text: &str| {
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":uri,"version":1,"text":text}
        }})
    };
    let initial = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"rootUri":workspace.uri(&root)}});
    let library_text = "export component Card inherits Rectangle {}";
    let notifications = vec![initial, open(&widget_uri, library_text), open(&app, source)];
    let messages = exchange(notifications.clone());
    let diagnostic = messages
        .iter()
        .find(|message| message["params"]["uri"] == app)
        .unwrap()["params"]["diagnostics"][0]
        .clone();
    let start = source.rfind("Card").unwrap();
    assert_eq!(
        diagnostic["range"],
        analysis::Source::new(source).range(start, start + 4)
    );
    assert_eq!(diagnostic["data"]["missingComponent"], "Card");
    let action = |id, kind: &str| {
        json!({"jsonrpc":"2.0","id":id,"method":"textDocument/codeAction","params":{
            "textDocument":{"uri":app},"range":diagnostic["range"],"context":{"diagnostics":[diagnostic],"only":[kind]}
        }})
    };
    let mut requests = notifications;
    requests.extend([
        action(2, "quickfix"),
        action(3, "refactor"),
        json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{
            "textDocument":{"uri":app,"version":2},"contentChanges":[{"text":source.replace("Card", "Rectangle")}]
        }}),
        action(4, "quickfix"),
    ]);
    let messages = exchange(requests);
    let response = |id| &messages.iter().find(|message| message["id"] == id).unwrap()["result"];
    let fixes = response(2).as_array().unwrap();
    assert_eq!(fixes.len(), 1, "{fixes:?}");
    assert_eq!(fixes[0]["title"], "Import Card from widgets.xr");
    let edit = &fixes[0]["edit"]["documentChanges"][0];
    assert_eq!(edit["textDocument"], json!({"uri":app,"version":1}));
    assert_eq!(
        edit["edits"][0]["newText"],
        "import { Card } from \"widgets.xr\";\r\n"
    );
    assert_eq!(response(3), &json!([]));
    assert_eq!(response(4), &json!([]));
    let updated = source.replace(
        "export component",
        &format!(
            "{}export component",
            edit["edits"][0]["newText"].as_str().unwrap()
        ),
    );
    let updated_workspace =
        completion::Workspace::new(&app, [(&*widget_uri, library_text)].into_iter()).unwrap();
    assert!(
        analysis::analyze(&app, &updated, Some(&updated_workspace))
            .diagnostics
            .is_empty()
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn cross_file_ownership_diagnostics_reject_definite_and_possible_writes() {
    let entry = fixture_uri("ownership-app.xr");
    let dependency = fixture_uri("ownership-editor.xr");
    let editor = r#"export component Editor inherits Rectangle {
        in-out property <string> value;
        in-out property <string> alternate <-> root.value;
        callback rename(string);
        rename(text) => { root.value = text; }
        callback maybe-rename(string);
        maybe-rename(text) => { if text != "" { root.value = text; } }
    }"#;
    for (write, severity, message) in [
        (
            r#"editor.value = "X";"#,
            1,
            "cannot write read-only property",
        ),
        (r#"editor.rename("X");"#, 1, "writes read-only property"),
        (
            r#"editor.maybe-rename("X");"#,
            1,
            "may write read-only property",
        ),
    ] {
        let source = format!(
            r#"import {{ Editor }} from "ownership-editor.xr";
export component App inherits Window {{
    editor := Editor {{ alternate <- "A"; }}
    callback act();
    act => {{ {write} }}
}}"#
        );
        let workspace =
            completion::Workspace::new(&entry, [(dependency.as_str(), editor)].into_iter())
                .unwrap();
        let report = analysis::analyze(&entry, &source, Some(&workspace));
        let diagnostics = &report.diagnostics[&entry];
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(diagnostics[0]["range"]["start"]["line"], 4);
        assert_eq!(diagnostics[0]["severity"], severity);
        assert!(
            diagnostics[0]["message"]
                .as_str()
                .unwrap()
                .contains(message)
        );
    }
}

#[test]
fn static_parent_anchors_warn_on_redundant_sizes() {
    let source = r#"component App inherits Window {
    Button {
        anchor-left: parent.left;
        anchor-right: "parent.right";
        width: 100px;
        height: 36px;
    }
    Rectangle {
        anchor-fill: parent;
        width: 120px;
        height: 40px;
    }
}"#;
    let report = analysis::analyze(URI, source, None);
    let diagnostics = &report.diagnostics[URI];
    assert_eq!(diagnostics.len(), 3, "{diagnostics:?}");
    for (diagnostic, (line, property)) in
        diagnostics
            .iter()
            .zip([(4, "width"), (9, "width"), (10, "height")])
    {
        assert_eq!(diagnostic["severity"], 2);
        assert_eq!(diagnostic["code"], "redundant-anchor-size");
        assert_eq!(
            diagnostic["range"]["start"],
            json!({ "line": line, "character": 8 })
        );
        assert_eq!(
            diagnostic["range"]["end"],
            json!({ "line": line, "character": 8 + property.len() })
        );
        assert!(diagnostic["message"].as_str().unwrap().contains(property));
    }
}

#[test]
fn anchor_warnings_keep_runtime_size_fallbacks() {
    for button in [
        r#"anchor-left: parent.left;
           anchor-right <- root.stretch ? "parent.right" : "";
           width: 100px;"#,
        r#"anchor-left: pane.right; anchor-right: parent.right; width: 100px;"#,
        r#"anchor-fill: parent; anchor-right <- root.stretch ? "pane.left" : "";
           width: 100px;"#,
        r#"anchor-left: parent.left; anchor-right: parent.right; width: 100px;
           states [ narrow when !root.stretch: { anchor-right: ""; } ]"#,
        "anchor-center-in: parent; width: 100px; height: 30px;",
    ] {
        let source = format!(
            r#"component App inherits Window {{
            in-out property <bool> stretch: true;
            pane := Rectangle {{}}
            Button {{ {button} }}
        }}"#
        );
        let diagnostics = analysis::analyze(URI, &source, None).diagnostics;
        assert!(diagnostics.is_empty(), "{source}\n{diagnostics:?}");
    }

    let inherited = r#"component Base inherits Window {
        action := Button {
            anchor-left: parent.left;
            anchor-right: parent.right;
            anchor-top: parent.top;
            anchor-bottom: parent.bottom;
            width: 100px;
            height: 36px;
        }
    }
    export component App inherits Base {
        states [ narrow when true: { action.anchor-right: ""; } ]
    }"#;
    let report = analysis::analyze(URI, inherited, None);
    let diagnostics = &report.diagnostics[URI];
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0]["severity"], 2);
    assert!(
        diagnostics[0]["message"]
            .as_str()
            .unwrap()
            .starts_with("`height`")
    );
}

#[test]
fn imported_anchor_warnings_use_the_original_declaration_location() {
    let entry = fixture_uri("anchor-app.xr");
    let dependency = fixture_uri("anchor-panel.xr");
    let panel = "export component Panel inherits Rectangle { Button { anchor-fill: parent; width: 100px; } }";
    let source = r#"import { Panel } from "anchor-panel.xr";
        export component App inherits Window { Panel {} }"#;
    let workspace =
        completion::Workspace::new(&entry, [(dependency.as_str(), panel)].into_iter()).unwrap();
    let report = analysis::analyze(&entry, source, Some(&workspace));
    assert!(!report.diagnostics.contains_key(&entry));
    let warnings = &report.diagnostics[&dependency];
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0]["severity"], 2);
    assert_eq!(
        warnings[0]["range"]["start"]["character"],
        panel.find("width:").unwrap()
    );
}

#[test]
fn diagnostics_follow_transitive_unsaved_imports_and_fall_back_to_disk() {
    let root = workspace_fixture("diagnostics");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let app_uri = workspace.uri(&root.join("app.xr")).unwrap();
    let bridge_uri = workspace.uri(&root.join("bridge.xr")).unwrap();
    let leaf = root.join("leaf.xr");
    let leaf_uri = workspace.uri(&leaf).unwrap();
    let app = "import { Bridge } from \"bridge.xr\";\ncomponent App inherits Window { Bridge { value <- 1; } }";
    let bridge = "import { Leaf } from \"leaf.xr\";\nexport component Bridge inherits Leaf {}";
    let good = "export component Leaf inherits Rectangle { in property <int> value; }";
    let different_type = "export component Leaf inherits Rectangle { in property <string> value; }";
    let semantic_error = "export component Leaf inherits Rectangle {\n  Text { text <- \"中🙂\" + missing; }\n  in property <int> value;\n}";
    let syntax_error = "export component Leaf inherits Rectangle {";
    std::fs::write(root.join("bridge.xr"), bridge).unwrap();
    std::fs::write(&leaf, good).unwrap();
    let open = |uri: &str, text: &str| json!({"jsonrpc":"2.0", "method":"textDocument/didOpen", "params":{"textDocument":{"uri":uri,"version":1,"text":text}}});
    let change = |version, text| json!({"jsonrpc":"2.0", "method":"textDocument/didChange", "params":{"textDocument":{"uri":leaf_uri,"version":version}, "contentChanges":[{"text":text}]}});
    let diagnostics = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        open(&app_uri, app),
        open(&leaf_uri, different_type),
        change(2, semantic_error),
        request_document_symbols(10, &leaf_uri),
        change(3, syntax_error),
        json!({"jsonrpc":"2.0", "method":"textDocument/didClose", "params":{"textDocument":{"uri":leaf_uri}}}),
        open(&bridge_uri, bridge),
    ]);
    let reports = |uri: &str| {
        diagnostics
            .iter()
            .filter(|message| {
                message["method"] == "textDocument/publishDiagnostics"
                    && message["params"]["uri"] == uri
            })
            .map(|message| &message["params"])
            .collect::<Vec<_>>()
    };
    let app_reports = reports(&app_uri);
    assert_eq!(app_reports.len(), 5, "{app_reports:?}");
    assert_eq!(app_reports[0]["diagnostics"], json!([]));
    let mismatch = &app_reports[1]["diagnostics"][0];
    assert_eq!(mismatch["range"]["start"]["line"], 1);
    assert!(
        mismatch["message"]
            .as_str()
            .unwrap()
            .contains("type mismatch")
    );
    for report in &app_reports[2..4] {
        let error = &report["diagnostics"][0];
        assert_eq!(report["version"], 1);
        assert_eq!(error["range"]["start"]["line"], 0);
        assert_eq!(error["relatedInformation"][0]["location"]["uri"], leaf_uri);
    }
    assert_eq!(app_reports[4]["diagnostics"], json!([]));
    let leaf_reports = reports(&leaf_uri);
    let error = &leaf_reports[1]["diagnostics"][0];
    assert_eq!(error["code"], "semantic");
    assert_eq!(error["range"]["start"]["line"], 1);
    assert_eq!(
        error["range"]["start"]["character"],
        "  Text { text <- \"中🙂\" + ".encode_utf16().count()
    );
    assert_eq!(leaf_reports[2]["diagnostics"][0]["code"], "syntax");
    assert_eq!(leaf_reports[3]["diagnostics"], json!([]));
    std::fs::remove_dir_all(root).unwrap();
}
