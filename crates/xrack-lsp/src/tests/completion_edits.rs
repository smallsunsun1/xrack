use super::*;

#[test]
fn edit_buffer_updates_diagnostics_and_outline_over_stdio() {
    let bad =
        "export component Demo inherits Window {\r\n    Text { text <- \"中🙂\" + missing; }\r\n}";
    let good = bad.replace(" + missing", "").replace("Demo", "Renamed");
    let mut input = Vec::new();
    let request = |id: i32, method: &str, params: Value| json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
    let notify = |method: &str, params: Value| json!({ "jsonrpc": "2.0", "method": method, "params": params });
    let change = |version: i32, text: &str| {
        notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": URI, "version": version }, "contentChanges": [{ "text": text }],
            }),
        )
    };
    let document = json!({ "textDocument": { "uri": URI } });
    for message in [
        request(1, "initialize", json!({})),
        notify("initialized", json!({})),
        notify(
            "textDocument/didOpen",
            json!({ "textDocument": {
                "uri": URI, "languageId": "xrack", "version": 1, "text": bad,
            }}),
        ),
        change(2, &good),
        change(1, bad),
        request(2, "textDocument/documentSymbol", document.clone()),
        notify("textDocument/didClose", document.clone()),
        request(3, "textDocument/documentSymbol", document),
        request(4, "shutdown", Value::Null),
        notify("exit", Value::Null),
    ] {
        protocol::write_message(&mut input, &message).unwrap();
    }

    let mut output = Vec::new();
    assert_eq!(serve_bytes(&input, &mut output).unwrap(), ExitCode::SUCCESS);
    let mut output = output.as_slice();
    let mut messages = Vec::new();
    while let Some(message) = protocol::read_message(&mut output).unwrap() {
        messages.push(message);
    }

    assert_eq!(messages.len(), 7);
    assert_eq!(
        messages[0]["result"]["capabilities"]["textDocumentSync"]["change"],
        1
    );
    let capabilities = &messages[0]["result"]["capabilities"];
    assert_eq!(capabilities["definitionProvider"], true);
    assert_eq!(capabilities["hoverProvider"], true);
    assert_eq!(capabilities["documentHighlightProvider"], true);
    assert_eq!(
        capabilities["semanticTokensProvider"]["legend"],
        completion::legend()
    );
    let problem = &messages[1]["params"]["diagnostics"][0];
    let column = "    Text { text <- \"中🙂\" + ".encode_utf16().count();
    assert_eq!(problem["code"], "semantic");
    assert!(problem["message"].as_str().unwrap().contains("missing"));
    assert_eq!(
        problem["range"],
        json!({
            "start": { "line": 1, "character": column },
            "end": { "line": 1, "character": column + 7 },
        })
    );
    assert_eq!(
        messages[2]["params"],
        json!({ "uri": URI, "version": 2, "diagnostics": [] })
    );
    assert_eq!(messages[3]["result"][0]["name"], "Renamed");
    assert_eq!(
        messages[4]["params"],
        json!({ "uri": URI, "diagnostics": [] })
    );
    assert_eq!(messages[5]["result"], json!([]));
    assert_eq!(messages[6]["result"], Value::Null);
}

#[test]
fn incomplete_source_and_imports_follow_the_frontend_boundaries() {
    let incomplete = analysis::analyze(URI, "component Demo inherits Window {\n", None);
    assert_eq!(incomplete.diagnostics[URI][0]["code"], "syntax");
    assert!(incomplete.symbols.is_empty());

    let imported = analysis::analyze(
        URI,
        concat!(
            "import { Card } from \"widgets.xr\";\n",
            "export /* 中文 */ component\nDemo inherits Card {}",
        ),
        None,
    );
    assert_eq!(imported.diagnostics[URI][0]["code"], "semantic");
    assert_eq!(imported.symbols[0]["name"], "Demo");
    assert_eq!(
        imported.symbols[0]["location"]["range"],
        json!({
            "start": { "line": 2, "character": 0 },
            "end": { "line": 2, "character": 4 },
        })
    );
}

#[test]
fn completion_replaces_declaration_and_named_instance_tokens() {
    for (marker, label, start, end) in [
        ("export comp|", "component", 7, 11),
        (
            "export |component Demo inherits Window {}",
            "component",
            7,
            16,
        ),
        (
            "component BranchEditor inherits HorizontalLayout {\n    input := lin| { accessible-name <- \"分支名称\"; horizontal-stretch <- 1; }\n}",
            "LineEdit",
            13,
            16,
        ),
        (
            "component BranchEditor inherits HorizontalLayout {\n    input := |LineEdit { accessible-name <- \"分支名称\"; horizontal-stretch <- 1; }\n}",
            "LineEdit",
            13,
            21,
        ),
    ] {
        let items = complete_at(marker);
        let item = items
            .iter()
            .find(|item| item["label"] == label)
            .unwrap_or_else(|| panic!("missing {label} in {marker:?}: {items:?}"));
        let line = marker[..marker.find('|').unwrap()].matches('\n').count();
        assert_eq!(
            item["textEdit"],
            json!({
                "newText": label,
                "range": {
                    "start": {"line":line,"character":start},
                    "end": {"line":line,"character":end}
                }
            }),
            "{marker:?}"
        );
    }
}

#[test]
fn completion_triggers_on_space_in_declaration_headers_over_stdio() {
    let uri = "untitled:completion.xr";
    let mut requests = vec![json!({"jsonrpc":"2.0","id":1,"method":"initialize"})];
    for (i, marker) in [
        "export |",
        "component BranchEditor inherits HorizontalLayout { input := | }",
        "component BranchEditor inherits HorizontalLayout { input := |LineEdit {} }",
        "component Demo inherits Window { title: | }",
        "component Demo inherits Window { input :=\n    | }",
        "component Demo inherits Window { TreeView { for row in rows: | } }",
        "component Demo inherits Window { if true: | }",
        "component Demo inherits Window { if true ? false: | }",
    ]
    .into_iter()
    .enumerate()
    {
        let id = i + 2;
        let (before, after) = marker.split_once('|').unwrap();
        let text = format!("{before}{after}");
        let (line, character) = analysis::Source::new(&text).coordinates(before.len());
        if i == 0 {
            requests.push(
                json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
                    "textDocument":{"uri":uri,"version":id,"text":text}
                }}),
            );
        } else {
            requests.push(
                json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{
                    "textDocument":{"uri":uri,"version":id},"contentChanges":[{"text":text}]
                }}),
            );
        }
        requests.push(
            json!({"jsonrpc":"2.0","id":id,"method":"textDocument/completion","params":{
                "textDocument":{"uri":uri},"position":{"line":line,"character":character},
                "context":{"triggerKind":2,"triggerCharacter":" "}
            }}),
        );
    }
    let messages = exchange(requests);
    let result = |id| &messages.iter().find(|message| message["id"] == id).unwrap()["result"];
    for (id, label) in [
        (2, "component"),
        (3, "LineEdit"),
        (4, "LineEdit"),
        (7, "TreeRow"),
        (8, "Rectangle"),
    ] {
        assert!(
            result(id)
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["label"] == label),
            "missing {label} in {}",
            result(id)
        );
    }
    assert_eq!(result(5), &json!([]));
    assert_eq!(result(6), &json!([]));
    assert_eq!(result(7).as_array().unwrap().len(), 1);
    assert_eq!(result(9), &json!([]));
    assert!(
        result(1)["capabilities"]["completionProvider"]["triggerCharacters"]
            .as_array()
            .unwrap()
            .contains(&json!(" "))
    );
}

#[test]
fn completion_prefers_values_of_the_expected_type() {
    for source in [
        "component App inherits Window { property <bool> ready; property <string> note; Button { enabled <- | } }",
        "component App inherits Window { property <bool> ready; property <string> note; if | }",
    ] {
        let items = complete_at(source);
        for label in ["ready", "true", "false"] {
            assert!(
                items
                    .iter()
                    .any(|item| item["label"] == label && item["sortText"] == format!("0:{label}")),
                "{source}"
            );
        }
        assert!(
            !items.iter().any(|item| item["label"] == "note"),
            "{source}"
        );
    }
    let items = complete_at(
        "component App inherits Window { property <string> note; Button { enabled <- no| } }",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "note" && item["sortText"] == "2:note")
    );

    let items = complete_at("component App inherits Window { Slider { orientation <- | } }");
    assert_eq!(items[0]["label"], "horizontal");
    assert_eq!(items[1]["label"], "vertical");
    assert!(
        !items
            .iter()
            .any(|item| matches!(item["label"].as_str(), Some("true" | "false")))
    );
}

#[test]
fn completion_replaces_only_the_numeric_unit() {
    for (source, digits, existing, unit) in [
        (
            "component App inherits Window { height <- 12| }",
            "12",
            "",
            "px",
        ),
        (
            "component App inherits Window { height: -12p|x; }",
            "12",
            "px",
            "px",
        ),
        (
            "component App inherits Window { opacity: 42|; }",
            "42",
            "",
            "%",
        ),
        (
            "component App inherits Window { animate width { duration: 200m| } }",
            "200",
            "m",
            "ms",
        ),
    ] {
        let start = source.find(digits).unwrap() + digits.len();
        let end = start + existing.len();
        let items = complete_at(source);
        assert_eq!(items.len(), 1, "{source}: {items:?}");
        assert_eq!(
            items[0]["textEdit"],
            json!({
                "range": {"start":{"line":0,"character":start},"end":{"line":0,"character":end}},
                "newText":unit,
            }),
            "{source}"
        );
    }
    assert!(
        !complete_at("component App inherits Window { width: 2px * 12| }")
            .iter()
            .any(|item| item["label"] == "px")
    );
}

#[test]
fn child_completion_obeys_view_parent_and_clause() {
    for (marker, label) in [
        (
            "component App inherits Window { TreeView { for row[i] in rows: Tr| } }",
            "TreeRow",
        ),
        (
            "component App inherits Window { TableView { for row in rows: Tab| } }",
            "TableRow",
        ),
        (
            "component App inherits Window { StandardTableView { Tab| } }",
            "TableColumn",
        ),
    ] {
        let classes: Vec<_> = complete_at(marker)
            .into_iter()
            .filter(|item| item["kind"] == 7)
            .collect();
        assert_eq!(classes.len(), 1, "{marker}: {classes:?}");
        assert_eq!(classes[0]["label"], label);
    }
    assert!(
        complete_at("component App inherits Window { if true ? false : | }")
            .iter()
            .all(|item| item["label"] != "Rectangle")
    );
    assert!(
        complete_at("component App inherits Window { for row in rows: Tr|")
            .iter()
            .all(|item| item["label"] != "TreeRow")
    );
}

#[test]
fn completion_snippets_preserve_existing_headers_and_work_with_abbreviations() {
    let top = complete_at("export comp|");
    let declarations = completion_response(json!(top), false, true);
    let snippet = declarations
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == completion::SNIPPET)
        .unwrap();
    assert_eq!(snippet["insertTextFormat"], 2);
    let expanded = snippet["textEdit"]["newText"]
        .as_str()
        .unwrap()
        .replace("${1:Name}", "Demo")
        .replace("${2:Window}", "Window")
        .replace("$0", "");
    assert!(xrack_parser::parse(&format!("export {expanded}")).is_ok());
    assert!(
        completion_response(declarations, false, false)
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["kind"] != completion::SNIPPET)
    );

    let elements = complete_at("component App inherits Window { input := LE| }");
    assert!(
        elements
            .iter()
            .any(|item| item["label"] == "LineEdit" && item["filterText"] == "LE")
    );
    assert!(
        elements
            .iter()
            .any(|item| item["kind"] == completion::SNIPPET
                && item["textEdit"]["newText"] == "LineEdit {\n\t$0\n}")
    );
    assert!(
        complete_at("component App inherits Window { input := Lin|eEdit { text: \"existing\"; } }")
            .iter()
            .all(|item| item["kind"] != completion::SNIPPET)
    );
    assert!(
        complete_at("export comp|onent Demo inherits Window {}")
            .iter()
            .all(|item| item["kind"] != completion::SNIPPET)
    );
    assert!(
        complete_at("component App inherits Window { Rectangle { h-str| } }")
            .iter()
            .any(|item| item["label"] == "horizontal-stretch" && item["filterText"] == "h-str")
    );
}

#[test]
fn completion_after_assignment_refreshes_auto_imports_as_typing_continues() {
    let uri = fixture_uri("demo.xr");
    let prefix = "component BranchEditor inherits HorizontalLayout { input := ";
    let documents = BTreeMap::from([(
        uri.clone(),
        Document {
            version: 1,
            text: format!("{prefix}}}").into(),
            analysis: Default::default(),
        },
    )]);
    let params = json!({"textDocument":{"uri":uri}, "position":{"line":0,"character":prefix.len()},
        "context":{"triggerKind":2,"triggerCharacter":" "}});
    let response = local_completion(&documents, &params, false, false).unwrap();
    assert_eq!(response["isIncomplete"], true);
    assert!(
        response["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["label"] == "LineEdit")
    );
}

#[test]
fn completion_suggests_inherits_after_the_component_name() {
    for marker in [
        "component Demo |",
        "export component Demo inh|",
        "import { Card } from \"widgets.xr\";\nexport component Demo inh|erits Window {}",
    ] {
        let items = complete_at(marker);
        assert!(
            items.iter().any(|item| item["label"] == "inherits"
                && item["kind"] == 14
                && item["textEdit"]["newText"] == "inherits"),
            "missing inherits in {marker:?}: {items:?}"
        );
    }
    assert!(complete_at("global Theme inh|").is_empty());
    let bases = complete_at("export component Demo inherits W|");
    assert!(bases.iter().any(|item| item["label"] == "Window"));
    let import = complete_at("import { Card } fr|");
    assert_eq!(import[0]["label"], "from");
}

#[test]
fn completion_suggests_window_height_while_typing() {
    for marker in [
        "export component Demo inherits Window {\n    h|",
        "export component Demo inherits Window {\n    width: 400px;\n    h|\n}",
        "export component Demo inherits Window {\n    title: \"Demo\"\n    h|\n}",
    ] {
        let items = complete_at(marker);
        assert!(
            items.iter().any(|item| item["label"] == "height"
                && item["kind"] == 10
                && item["detail"] == "length"),
            "missing height in {marker:?}: {items:?}"
        );
    }
    for marker in [
        "component Demo inherits Window { width:\n    h|\n}",
        "component Demo inherits Window { width: (1px +\n    h|\n}",
        "component Demo inherits Window { width: true ? 1px\n    h|\n}",
    ] {
        assert!(
            !complete_at(marker)
                .iter()
                .any(|item| item["label"] == "height"),
            "offered a member inside an expression in {marker:?}"
        );
    }
}

#[test]
fn property_completion_inserts_bindings_and_preserves_existing_values() {
    for (source, property) in [
        ("component App inherits Window {\n    wi|\n}", "width"),
        (
            "component App inherits Window {\n    he|\n    width: 400px;\n}",
            "height",
        ),
        (
            "component App inherits Window { panel := Rectangle {\n    width: 30px\n    back|\n} }",
            "background",
        ),
    ] {
        let items = complete_at(source);
        let item = items
            .iter()
            .find(|item| item["label"] == property)
            .unwrap_or_else(|| panic!("missing {property} in {source}: {items:?}"));
        assert_eq!(item["insertTextFormat"], 2);
        assert_eq!(item["textEdit"]["newText"], format!("{property}: $0;"));
    }

    let items = complete_at("component App inherits Rectangle { back|ground: #123456; }");
    let background = items
        .iter()
        .find(|item| item["label"] == "background")
        .unwrap();
    assert_eq!(background["textEdit"]["newText"], "background");
    assert!(background["insertTextFormat"].is_null());
}

#[test]
fn space_after_a_component_brace_completes_properties() {
    let source = "component App inherits Window { ";
    let params = json!({"context":{"triggerKind":2,"triggerCharacter":" "}});
    let items = completion_items(source, &params, (0, source.len()), None, |_, _| Vec::new());
    assert!(items.iter().any(|item| item["label"] == "width"));
    assert!(items.iter().any(|item| item["label"] == "height"));
}

#[test]
fn control_bodies_complete_every_writable_builtin_property_in_context() {
    use xrack_ir::semantic::{anchor_placement_allowed, builtin_property_info, is_anchor_property};
    use xrack_parser::builtins::ItemKind;

    for kind in ItemKind::language_items() {
        let source = format!(
            "component App inherits Window {{ item := {} {{ | }} }}",
            kind.name()
        );
        let items = complete_at(&source);
        let offered: BTreeSet<_> = items
            .iter()
            .filter(|item| item["kind"] == 10)
            .filter_map(|item| item["label"].as_str())
            .collect();
        let contextual_items = if kind
            .declaration()
            .has(xrack_syntax::item_schema::Capability::WheelChoice)
        {
            complete_at(&format!(
                r#"struct Entry {{ text:string }} component App inherits Window {{ item := {kind} {{ model: [Entry {{ text: "a" }}]; | }} }}"#
            ))
        } else if matches!(kind, ItemKind::TextArea | ItemKind::TextEdit) {
            complete_at(&format!(
                "component App inherits Window {{ property <styled-text> note; item := {kind} {{ styled-content <-> root.note; | }} }}"
            ))
        } else {
            Vec::new()
        };
        let missing: Vec<_> = xrack_syntax::property::PropertyId::public()
            .map(xrack_syntax::property::PropertyId::name)
            .filter(|name| {
                builtin_property_info(kind.name(), name).is_some_and(|info| info.writable)
                    && (!is_anchor_property(name)
                        || anchor_placement_allowed("Window", kind.name()))
                    && !(*name == "parent-node" && kind.is_spatial_visual())
                    && !offered.contains(name)
                    && !contextual_items
                        .iter()
                        .any(|i| i["kind"] == 10 && i["label"] == *name)
            })
            .collect();
        assert!(missing.is_empty(), "{}: {missing:?}", kind.name());
    }
}

#[test]
fn computed_properties_complete_on_receivers_without_suggesting_bindings() {
    for (kind, property, detail) in [
        ("AnimatedImage", "frame-count", "read-only int"),
        ("Flickable", "visible-width", "read-only length"),
        ("LineEdit", "input-validity", "read-only InputValidity"),
        ("MediaPlayer", "seekable", "read-only bool"),
    ] {
        let body = format!("component App inherits Window {{ item := {kind} {{ {property}| }} }}");
        assert!(
            !complete_at(&body)
                .iter()
                .any(|item| item["label"] == property)
        );
        let expression = format!(
            "component App inherits Window {{ item := {kind} {{}} Text {{ text <- item.{property}| }} }}"
        );
        assert!(
            complete_at(&expression)
                .iter()
                .any(|item| item["label"] == property && item["detail"] == detail),
            "{expression}"
        );
    }
    assert!(
        !complete_at("component Preview inherits Rectangle { canvas-request-| }")
            .iter()
            .any(|item| item["label"]
                .as_str()
                .is_some_and(|name| name.starts_with("canvas-")))
    );
}

#[test]
fn window_geometry_is_read_only_and_completed_on_window_receivers() {
    let completion = complete_at(
        "export component App inherits Window { property <length> obstruction: root.keyboard-h| }",
    );
    assert!(completion.iter().any(|item| {
        item["label"] == "keyboard-height" && item["detail"] == "read-only length"
    }));
    let completion = complete_at(
        "export component App inherits ApplicationWindow { property <bool> obstruction: root.keyboard-v| }",
    );
    assert!(
        completion.iter().any(|item| {
            item["label"] == "keyboard-visible" && item["detail"] == "read-only bool"
        })
    );
    assert!(
        !complete_at("component App inherits Window { safe-area-| }")
            .iter()
            .any(|item| item["label"] == "safe-area-bottom")
    );
    let invalid = "component App inherits Window { safe-area-bottom: 16px; }";
    let diagnostic = &analysis::analyze(URI, invalid, None).diagnostics[URI][0];
    assert!(
        diagnostic["message"]
            .as_str()
            .unwrap()
            .contains("read-only")
    );
}

#[test]
fn builtin_properties_complete_in_local_and_imported_component_definitions() {
    let local = "component Base inherits Rectangle {} component Card inherits Base { back| }";
    assert!(
        complete_at(local)
            .iter()
            .any(|item| item["label"] == "background")
    );

    let uri = fixture_uri("app.xr");
    let base = fixture_uri("base.xr");
    let workspace = completion::Workspace::new(
        &uri,
        [(&*base, "export component Frame inherits Rectangle {}")].into_iter(),
    )
    .unwrap();
    let inheritance = "import { Frame } from \"base.xr\"; component Card inherits Frame { back| }";
    let instance =
        "import { Frame } from \"base.xr\"; component App inherits Window { Frame { back| } }";
    assert!(
        complete_in(inheritance, Some(&workspace))
            .iter()
            .any(|item| item["label"] == "background"),
    );
    assert!(
        !complete_in(instance, Some(&workspace))
            .iter()
            .any(|item| item["label"] == "background"),
    );
}

#[test]
fn completion_suggests_timer_after_a_named_instance() {
    for marker in [
        "component Demo inherits Window {\n    endup := |\n}",
        "component Demo inherits Window {\n    endup := Ti|\n}",
        "component Demo inherits Window {\n    title: \"Demo\"\n    endup := Ti|\n}",
    ] {
        let items = complete_at(marker);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == "Timer" && item["kind"] == 7),
            "missing Timer in {marker:?}: {items:?}"
        );
    }
    let items = complete_at("component Demo inherits Window {\n    endup ：= Ti|\n}");
    let timer = items.iter().find(|item| item["label"] == "Timer").unwrap();
    assert_eq!(timer["textEdit"]["newText"], "Timer");
    assert_eq!(
        timer["textEdit"]["range"]["start"],
        json!({"line":1,"character":13})
    );
    assert_eq!(
        timer["additionalTextEdits"],
        json!([{
            "range":{"start":{"line":1,"character":10},"end":{"line":1,"character":11}},
            "newText":":"
        }])
    );
    for marker in [
        "component Demo inherits Ti|",
        "component Demo inherits Window { Ti| }",
        "component Demo inherits Window { Rectangle { endup := Ti| } }",
    ] {
        assert!(
            !complete_at(marker)
                .iter()
                .any(|item| item["label"] == "Timer")
        );
    }
    let body = complete_at("component Demo inherits Window { endup := Timer { | } }");
    for label in ["interval", "repeat", "triggered"] {
        assert!(body.iter().any(|item| item["label"] == label));
    }
    assert!(!body.iter().any(|item| item["label"] == "Text"));
    let derived = complete_at(
        "component Base inherits Window {} component Demo inherits Base { child := Sec| }",
    );
    assert!(
        derived
            .iter()
            .any(|item| item["label"] == "SecondaryWindow")
    );
}

#[test]
fn completion_triggers_for_the_named_instance_operator_over_stdio() {
    let uri = "untitled:timer.xr";
    let text = "component Demo inherits Window { endup := }";
    let invalid_trigger = "component Demo inherits Window { property <bool> active: 1 == }";
    let request = |id, text: &str| {
        let offset = text.rfind('=').unwrap() + 1;
        let (line, character) = analysis::Source::new(text).coordinates(offset);
        json!({"jsonrpc":"2.0","id":id,"method":"textDocument/completion","params":{
            "textDocument":{"uri":uri}, "position":{"line":line,"character":character},
            "context":{"triggerKind":2,"triggerCharacter":"="}
        }})
    };
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":uri,"version":1,"text":text}
        }}),
        request(2, text),
        json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{
            "textDocument":{"uri":uri,"version":2}, "contentChanges":[{"text":invalid_trigger}]
        }}),
        request(3, invalid_trigger),
    ]);
    let result = |id| &messages.iter().find(|message| message["id"] == id).unwrap()["result"];
    assert!(
        result(1)["capabilities"]["completionProvider"]["triggerCharacters"]
            .as_array()
            .unwrap()
            .contains(&json!("="))
    );
    assert!(
        result(2)
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["label"] == "Timer")
    );
    assert_eq!(result(3), &json!([]));
}

#[test]
fn repeat_record_fields_and_indices_use_the_declared_model_types() {
    let source = concat!(
        "struct Address { city: string }\n",
        "struct Person { address: Address, age: int }\n",
        "component App inherits Window { in property <[Person]> people;\n",
        "  for item[index] in root.people : VerticalLayout { Text { text: "
    );
    let labels = |suffix| complete_at(&format!("{source}{suffix}"));
    assert!(
        labels("item.address.ci|")
            .iter()
            .any(|item| item["label"] == "city" && item["detail"] == "string")
    );
    assert!(
        labels("ind|")
            .iter()
            .any(|item| item["label"] == "index" && item["detail"] == "int")
    );
    assert!(
        complete_at(
            "component App inherits Window { in property <bool> mobile; states [ small when mo|"
        )
        .iter()
        .any(|item| item["label"] == "mobile")
    );
}

#[test]
fn repeated_components_with_named_slots_are_valid_in_layouts() {
    let source = r#"
        struct TileData { label: string }
        component Tile inherits Rectangle { @slot(marker); }
        export component App inherits Window {
            in property <[TileData]> tiles;
            VerticalLayout {
                for row in root.tiles: Tile {
                    slot marker { Text { text <- row.label; } }
                }
            }
        }
    "#;
    let report = analysis::analyze(URI, source, None);
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    let items = complete_at(&source.replace("row.label;", "row.la|;"));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "label" && item["detail"] == "string")
    );
}

#[test]
fn completion_resolves_editing_scopes_and_replaces_a_partial_name() {
    let items = complete_at(concat!(
        "component Other inherits Rectangle { property <int> hidden: 0; }\n",
        "export component Demo inherits Window {\n",
        "  label := Text { text: \"🙂\" + root.co|unt; }\n",
        "  in-out property <int> count: 0;\n",
        "}",
    ));
    let count = items
        .iter()
        .find(|item| item["label"] == "count")
        .expect("local property completion");
    assert_eq!(count["detail"], "int");
    let start = "  label := Text { text: \"🙂\" + root."
        .encode_utf16()
        .count();
    assert_eq!(
        count["textEdit"]["range"],
        json!({
            "start": { "line": 2, "character": start },
            "end": { "line": 2, "character": start + 5 },
        })
    );

    let items = complete_at(concat!(
        "struct Person { age: int, name: string }\n",
        "component Child inherits Rectangle { out property <int> score: 0; property <int> secret: 1; }\n",
        "component Demo inherits Window { property <Person> person; child := Child {}\n",
        "  Text { text: root.person.|",
    ));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "age" && item["kind"] == 5)
    );
    assert!(items.iter().any(|item| item["label"] == "name"));

    let items = complete_at(concat!(
        "component Child inherits Rectangle { out property <int> score: 0; property <int> secret: 1; }\n",
        "component Demo inherits Window { child := Child {} Text { text: child.|",
    ));
    assert!(items.iter().any(|item| item["label"] == "score"));
    assert!(!items.iter().any(|item| item["label"] == "secret"));
}

#[test]
fn completion_offers_contextual_properties_types_and_events() {
    for (source, expected) in [
        (
            "component Demo inherits Window { Slider { ori|",
            "orientation",
        ),
        (
            "component Demo inherits Window { Slider { orientation: ver|",
            "vertical",
        ),
        (
            "component Demo inherits Window { ok := Button { cli|",
            "clicked",
        ),
        (
            "component Demo inherits Window { property <Tex|",
            "TextWrap",
        ),
        (
            "component Demo inherits Window { background: @lin|",
            "@linear-gradient",
        ),
        (
            "component Demo inherits Window { Button { clicked => { Log.deb|",
            "debug",
        ),
        (
            "component Demo inherits Window { title: Strings.for|",
            "format",
        ),
        (
            "component Demo inherits Window { Button { clicked => { Log.write(LogLevel.in|",
            "info",
        ),
        (
            "component Demo inherits Window { for item in 3 : Tex|",
            "Text",
        ),
        (
            "import { Card as Tile } from \"ui.xr\"; component Demo inherits Til|",
            "Tile",
        ),
        (
            "component Demo inherits Window { callback log(step: int); log(step) => { ste|",
            "step",
        ),
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| item["label"] == expected),
            "{source}"
        );
    }
    assert!(complete_at("component Demo inherits Window { Text { row-he| ").is_empty());
    assert!(complete_at("component Demo inherits Window { Text { text: \"root.| ").is_empty());
    assert!(complete_at("component Demo inherits Window { // root.|").is_empty());
}

#[test]
fn member_completion_recovers_nested_controls_while_the_preceding_binding_is_unfinished() {
    for header in ["Button {", "confirm := Button {", "if true: Button {"] {
        let source = format!(
            "component Demo inherits Window {{\n    title: \"确认\"\n    {header}\n        anchor-|\n    }}\n}}"
        );
        let items = complete_at(&source);
        let right = items.iter().find(|item| item["label"] == "anchor-right");
        assert!(right.is_some(), "{source}");
        assert_eq!(
            right.unwrap()["textEdit"]["range"],
            json!({
                "start": {"line":3,"character":8}, "end":{"line":3,"character":15}
            })
        );
    }
    let managed =
        "component Demo inherits Window { VerticalLayout { if true { Button { anchor-| } } } }";
    assert!(complete_at(managed).is_empty());
    let expression =
        "component Demo inherits Window {\n    width: Math.max(\n    Button { cli|\n} }";
    assert!(
        !complete_at(expression)
            .iter()
            .any(|item| item["label"] == "clicked")
    );
}

#[test]
fn control_body_completions_rank_members_and_insert_handlers_with_their_parameters() {
    let items = complete_at("component Demo inherits Window { Button { | } }");
    for (label, kind, group) in [
        ("text", 10, "0:"),
        ("clicked", 3, "0:"),
        ("Rectangle", 7, "1:"),
    ] {
        let item = items.iter().find(|item| item["label"] == label).unwrap();
        assert_eq!(item["kind"], kind);
        assert!(
            item["sortText"].as_str().unwrap().starts_with(group),
            "{item}"
        );
    }
    let cases = [
        ("Button", "cli", "clicked", "clicked => {\n\t$0\n}"),
        (
            "Slider",
            "chan",
            "changed",
            "changed(${1:value}) => {\n\t$0\n}",
        ),
        (
            "LineEdit",
            "editing-fin",
            "editing-finished",
            "editing-finished(${1:arg1}, ${2:arg2}) => {\n\t$0\n}",
        ),
        ("Timer", "trigg", "triggered", "triggered => {\n\t$0\n}"),
    ];
    for (kind, prefix, label, snippet) in cases {
        let items = complete_at(&format!(
            "component Demo inherits Window {{ {kind} {{ {prefix}| }} }}"
        ));
        let item = items.iter().find(|item| item["label"] == label).unwrap();
        assert_eq!(item["insertTextFormat"], 2, "{item}");
        assert_eq!(item["textEdit"]["newText"], snippet, "{item}");
    }
    let existing =
        complete_at("component Demo inherits Window { button := Button { cli|cked() => {} } }");
    let item = existing
        .iter()
        .find(|item| item["label"] == "clicked")
        .unwrap();
    assert_eq!(item["textEdit"]["newText"], "clicked");
    assert!(item["insertTextFormat"].is_null());
    assert!(item["additionalTextEdits"].is_null());

    let anonymous = "component Demo inherits Window { button := Button {} Button { cli| } }";
    let suggestions = complete_at(anonymous);
    let clicked = suggestions
        .iter()
        .find(|item| item["label"] == "clicked")
        .unwrap();
    let edit = &clicked["additionalTextEdits"][0];
    assert_eq!(edit["newText"], "button2 := ");
    let code = anonymous.replace("cli|", "clicked => {}");
    let offset = edit["range"]["start"]["character"].as_u64().unwrap() as usize;
    let code = format!("{}button2 := {}", &code[..offset], &code[offset..]);
    assert!(
        analysis::analyze(URI, &code, None).diagnostics.is_empty(),
        "{code}"
    );

    let custom = complete_at(concat!(
        "component Card inherits Rectangle { in property <string> title; callback submit(); }\n",
        "component Demo inherits Window { Card { | } }",
    ));
    assert!(custom.iter().any(|item| item["label"] == "title"));
    assert!(custom.iter().any(|item| item["label"] == "submit"));
    let handler = complete_at(
        "component Demo inherits Window { field := LineEdit {} Button { clicked => { field.select-a| } } }",
    );
    assert!(handler.iter().any(|item| item["label"] == "select-all"));
}

#[test]
fn local_completion_can_reply_during_a_workspace_scan() {
    let uri = fixture_uri("demo.xr");
    let prefix = "component Demo inherits Window { Button {\n    cli";
    let documents = BTreeMap::from([(
        uri.clone(),
        Document {
            version: 1,
            text: format!("{prefix}\n}} }}").into(),
            analysis: Default::default(),
        },
    )]);
    let params = json!({"textDocument":{"uri":uri}, "position":{"line":1,"character":7}});
    let response = local_completion(&documents, &params, true, true).unwrap();
    assert_eq!(response["isIncomplete"], true);
    assert_eq!(response["items"][0]["label"], "clicked");
    assert_eq!(response["items"][0]["insertTextFormat"], 2);
}

#[test]
fn control_body_autotrigger_preserves_snippet_compatibility_over_stdio() {
    let source = "component Demo inherits Window { Button { } }";
    let cursor = source.rfind('{').unwrap() + 1;
    let messages = |snippet_support| {
        exchange(vec![
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
                "capabilities":{"textDocument":{"completion":{"completionItem":{"snippetSupport":snippet_support}}}}
            }}),
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
                "textDocument":{"uri":URI,"version":1,"text":source}
            }}),
            json!({"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{
                "textDocument":{"uri":URI},"position":{"line":0,"character":cursor},
                "context":{"triggerKind":2,"triggerCharacter":"{"}
            }}),
        ])
    };
    for supported in [false, true] {
        let messages = messages(supported);
        let result = |id| &messages.iter().find(|message| message["id"] == id).unwrap()["result"];
        let triggers = result(1)["capabilities"]["completionProvider"]["triggerCharacters"]
            .as_array()
            .unwrap();
        assert!(triggers.contains(&json!("{")) && triggers.contains(&json!("-")));
        let clicked = result(2)
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["label"] == "clicked")
            .unwrap();
        assert_eq!(clicked["insertTextFormat"] == 2, supported);
        let expected = if supported {
            "clicked => {\n\t$0\n}"
        } else {
            "clicked"
        };
        assert_eq!(clicked["textEdit"]["newText"], expected);
    }
}

#[test]
fn shared_layout_properties_complete_on_controls_and_component_instances() {
    for kind in ["Button", "Card"] {
        for property in ["x", "y", "anchor-right"] {
            let source = format!(
                "component Card inherits Rectangle {{}}\ncomponent Demo inherits Window {{ {kind} {{ {property}| }} }}"
            );
            let items = complete_at(&source);
            assert!(
                items
                    .iter()
                    .any(|item| item["label"] == property && item["kind"] == 10),
                "{source}: {items:?}"
            );
        }
        let source = format!(
            "component Card inherits Rectangle {{}}\ncomponent Demo inherits Window {{ {kind} {{ x: 10px; y: 20px; }} }}"
        );
        assert!(analysis::analyze(URI, &source, None).diagnostics.is_empty());
    }
    let timer = complete_at("component Demo inherits Window { tick := Timer { x| } }");
    assert!(!timer.iter().any(|item| item["label"] == "x"));
    let managed =
        complete_at("component Demo inherits Window { VerticalLayout { Button { anchor-r| } } }");
    assert!(!managed.iter().any(|item| item["label"] == "anchor-right"));
}

#[test]
fn linked_action_completion_matches_binding_and_handler_ownership() {
    for kind in ["Button", "ToolButton", "RoundButton"] {
        let source = format!(
            "component Demo inherits Window {{ command := Action {{}} button := {kind} {{ action <- command; | }} }}"
        );
        let items = complete_at(&source);
        for name in ["clicked", "toggled", "checkable", "checked", "shortcut"] {
            assert!(
                !items.iter().any(|item| item["label"] == name),
                "{source}: {name}"
            );
        }
        for name in ["pressed", "released", "enabled"] {
            assert!(
                items.iter().any(|item| item["label"] == name),
                "{source}: {name}"
            );
        }
        let plain = complete_at(&source.replace("action <- command; ", ""));
        assert!(plain.iter().any(|item| item["label"] == "clicked"));
    }
    let later_binding = complete_at(
        "component Demo inherits Window { command := Action {} button := Button { cli|\n action <- command; } }",
    );
    assert!(!later_binding.iter().any(|item| item["label"] == "clicked"));

    let alias = complete_at(
        "component Demo inherits Window { command := Action {} button := Button { action <- command; } callback pressed <-> button.pr|; }",
    );
    assert!(!alias.iter().any(|item| item["label"] == "pressed"));
    let alias = complete_at(
        "component Demo inherits Window { button := Button {} callback pulse <-> button.pr|; }",
    );
    assert!(
        alias
            .iter()
            .any(|item| item["label"] == "pressed" && item["kind"] == 3)
    );
    let valid = "component Demo inherits Window { command := Action {} button := Button { action <- command; pressed => {} } }";
    assert!(analysis::analyze(URI, valid, None).diagnostics.is_empty());
    let bad = valid.replace("pressed =>", "clicked =>");
    assert!(
        analysis::analyze(URI, &bad, None).diagnostics[URI][0]["message"]
            .as_str()
            .unwrap()
            .contains("activation handler belongs to the linked Action")
    );
}

#[test]
fn callback_templates_use_named_parameters_and_valid_return_placeholders() {
    let entry = fixture_uri("app.xr");
    let shared = fixture_uri("widgets.xr");
    let declaration = concat!(
        "export component Card inherits Rectangle {",
        " callback submit(total: int) -> bool;",
        " pure function helper(value: int) -> int { value }",
        " }",
    );
    let workspace =
        completion::Workspace::new(&entry, [(shared.as_str(), declaration)].into_iter()).unwrap();
    let source = "import { Card as Tile } from \"widgets.xr\"; component Demo inherits Window { tile := Tile { | } }";
    let items = complete_in(source, Some(&workspace));
    let callback = items.iter().find(|item| item["label"] == "submit").unwrap();
    assert_eq!(callback["detail"], "submit(total: int) -> bool");
    assert_eq!(
        callback["textEdit"]["newText"],
        "submit(${1:total}) => {\n\t${2:false}$0\n}"
    );
    assert!(!items.iter().any(|item| item["label"] == "helper"));
    let finished = source.replace('|', "submit(total) => { false }");
    assert!(
        analysis::analyze(&entry, &finished, Some(&workspace))
            .diagnostics
            .is_empty()
    );

    let close = complete_at("component Demo inherits Window { close-req| }");
    assert_eq!(close[0]["detail"], "event handler -> bool");
    assert_eq!(
        close[0]["textEdit"]["newText"],
        "close-requested => {\n\t${1:true}$0\n}"
    );
    let wheel = complete_at("component Demo inherits Window { input := WheelHandler { whee| } }");
    let handler = wheel.iter().find(|item| item["label"] == "wheel").unwrap();
    assert_eq!(
        handler["textEdit"]["newText"],
        "wheel(${1:event}) => {\n\t${2:reject}$0\n}"
    );
    let valid = "component Demo inherits Window { input := WheelHandler { wheel(event) => { reject } } close-requested => { true } }";
    assert!(analysis::analyze(URI, valid, None).diagnostics.is_empty());

    let params = complete_at(
        "component Demo inherits Window { callback focus-within-changed(bool, string); control := FocusScope { focus-within-changed(focused, reason) => { Log.debug(rea|); } } }",
    );
    let reason = params
        .iter()
        .find(|item| item["label"] == "reason")
        .unwrap();
    assert_eq!(reason["detail"], "focusreason");
}

#[test]
fn builtin_members_respect_access_conflicts_and_the_edit_site() {
    for (source, unavailable) in [
        ("StackView { | }", "has-focus"),
        (r#"ComboBox { model: ["a"]; | }"#, "value-selected"),
        ("SplitView { fill-pane: area; | }", "fill-pane"),
        ("ScrollBar { target: view; | }", "target"),
        ("Action { group: group1; | }", "group"),
        ("Tumbler { model: [\"a\"]; | }", "count"),
        ("PathView { count: 3; | }", "model"),
        ("Shortcut { sequence: \"Ctrl+B\"; | }", "sequences"),
        (
            "ComboBox { model: [\"a\"]; current-index: 0; | }",
            "current-value",
        ),
        ("ComboBox { | current-value: \"a\"; }", "current-index"),
        ("Button { text: \"x\"; | }", "text"),
        ("CheckBox { checked: true; | }", "check-state"),
        ("Button { clicked => {} | }", "clicked"),
    ] {
        let source = format!("component App inherits Window {{ item := {source} }}");
        assert!(
            !complete_at(&source)
                .iter()
                .any(|entry| entry["label"] == unavailable),
            "{source}: {unavailable}"
        );
    }
    let pressed = complete_at("component App inherits Window { item := ItemDelegate { pre| } }");
    assert!(pressed.iter().any(|item| {
        item["label"] == "pressed"
            && item["textEdit"]["newText"]
                .as_str()
                .is_some_and(|s| s.starts_with("pressed =>"))
    }));
    let edit = complete_at("component App inherits Window { Button { te|xt: \"ok\"; } }");
    assert!(
        edit.iter()
            .any(|item| item["label"] == "text" && item["textEdit"]["newText"] == "text")
    );
    let read = complete_at(
        "component App inherits Window { item := StackView {} Text { visible <- item.has-|; } }",
    );
    assert!(
        read.iter()
            .any(|item| item["label"] == "has-focus" && item["detail"] == "read-only bool")
    );
}

#[test]
fn record_models_keep_dependent_property_and_handler_types() {
    let source = r#"export struct Entry { label: string, code: int }
        component App inherits Window {
            in property <[Entry]> rows;
            item := ComboBox { model <- root.rows; text-role: "label"; value-role: "code"; | }
        }"#;
    let items = complete_at(source);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "current-value" && item["detail"] == "int")
    );
    assert!(
        items.iter().any(
            |item| item["label"] == "value-selected" && item["detail"] == "event handler (int)"
        )
    );
    let empty = complete_at("component App inherits Window { ComboBox { mo| } }");
    assert!(
        empty
            .iter()
            .any(|item| item["label"] == "model" && item["detail"] == "[string] or [Record]")
    );
}

#[test]
fn every_builtin_event_and_method_reaches_the_editor() {
    for spec in xrack_ir::builtin_schema::all() {
        let kind = spec.kind.name();
        let setup = match spec.kind {
            xrack_syntax::builtins::ItemKind::ComboBox
            | xrack_syntax::builtins::ItemKind::Tumbler
            | xrack_syntax::builtins::ItemKind::PathView => r#"model: [Entry { text: "a" }];"#,
            xrack_syntax::builtins::ItemKind::ButtonGroup => "exclusive: false;",
            xrack_syntax::builtins::ItemKind::TextArea
            | xrack_syntax::builtins::ItemKind::TextEdit => "styled-content <-> root.note;",
            _ => "",
        };
        let body = complete_at(&format!(
            "struct Entry {{ text:string }} component App inherits Window {{ item := {kind} {{ {setup} | }} }}"
        ));
        for event in &spec.events {
            assert!(
                body.iter()
                    .any(|entry| entry["label"] == event.name && entry["kind"] == 3),
                "{kind}.{} event",
                event.name
            );
        }
        let receiver = complete_at(&format!(
            "struct Entry {{ text:string }} component App inherits Window {{ property <styled-text> note; item := {kind} {{ {setup} }} Button {{ clicked => {{ item.| }} }} }}"
        ));
        for method in &spec.methods {
            let name = method.signature.name;
            assert!(
                receiver
                    .iter()
                    .any(|entry| entry["label"] == name && entry["kind"] == 3),
                "{kind}.{name} command"
            );
        }
        for property in &spec.properties {
            if property.access.readable.is_some() {
                assert!(
                    receiver
                        .iter()
                        .any(|entry| entry["label"] == property.name() && entry["kind"] == 10),
                    "{kind}.{} read",
                    property.name()
                );
            }
        }
    }
}

#[test]
fn inserted_bindings_pass_the_compiler_in_standalone_controls() {
    fn analyze(source: &str) -> Result<(), String> {
        let doc = xrack_parser::parse(source).map_err(|errors| format!("{errors:?}"))?;
        xrack_ir::semantic::analyze(&doc)
            .map(|_| ())
            .map_err(|errors| format!("{errors:?}"))
    }
    let mut checked = 0;
    for spec in xrack_ir::builtin_schema::all() {
        let kind = spec.kind.name();
        let extra = match kind {
            "StackView" => "a := StackPage {}",
            "ComboBox" | "Tumbler" => r#"model: ["only"];"#,
            "PageIndicator" => "count: 3;",
            _ => "",
        };
        let source = if matches!(kind, "Window" | "ApplicationWindow") {
            format!("export component Probe inherits {kind} {{ | }}")
        } else {
            format!("export component Probe inherits Window {{ item := {kind} {{ {extra} | }} }}")
        };
        // Slots, delegates and parts that require a parent have their own context tests.
        if analyze(&source.replace('|', "")).is_err() {
            continue;
        }
        for item in complete_at(&source) {
            let Some(name) = item["label"].as_str() else {
                continue;
            };
            if !matches!(
                name,
                "pressed"
                    | "has-focus"
                    | "hovered"
                    | "can-copy"
                    | "checked"
                    | "current-text"
                    | "running"
                    | "count"
                    | "selected-text"
                    | "current-index"
                    | "resizing"
                    | "logical-index"
                    | "has-hover"
                    | "available"
                    | "status"
                    | "text"
                    | "is-open"
                    | "focused"
                    | "visible"
                    | "enabled"
                    | "progress"
            ) {
                continue;
            }
            let Some(snippet) = item["textEdit"]["newText"].as_str() else {
                continue;
            };
            if snippet != format!("{name}: $0;") {
                continue;
            }
            let value = match item["detail"].as_str() {
                Some("int") => "0",
                Some("float") => "0.5",
                Some("bool") => "true",
                Some("string") => "\"hello\"",
                _ => continue,
            };
            let inserted = source.replace('|', &snippet.replace("$0", value));
            if let Err(err) = analyze(&inserted) {
                panic!("{inserted}: {err}");
            }
            checked += 1;
        }
    }
    assert!(checked > 150, "only checked {checked} snippets");
}

#[test]
fn unrelated_conflicts_do_not_hide_valid_properties() {
    let items = complete_at(
        "component App inherits Window { Tumbler { model: [\"a\"]; count: 2; current-index: 0; | } }",
    );
    assert!(items.iter().any(|x| x["label"] == "width"));
    assert!(!items.iter().any(|x| x["label"] == "current-value"));
}

#[test]
fn event_hover_uses_the_declared_signature_despite_property_collisions() {
    for (source, expected) in [
        ("item := ItemDelegate { pre|ssed => {} }", "pressed()"),
        (
            "item := GameClock { st|ep(delta, elapsed, tick) => {} }",
            "step(delta: float, elapsed: float, tick: int)",
        ),
        (
            "item := Area2D { area-cr|ossed(other, handle, fraction) => {} }",
            "fraction?: float",
        ),
    ] {
        let marker = format!("component App inherits Window {{ {source} }}");
        let hover = request_at("textDocument/hover", URI, &marker, None);
        assert!(
            hover["contents"]["value"]
                .as_str()
                .is_some_and(|text| text.contains(expected)),
            "{marker}: {hover}"
        );
    }
}
