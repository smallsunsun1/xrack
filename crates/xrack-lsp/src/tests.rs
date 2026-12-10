use super::*;

const URI: &str = "file:///demo.xr";

#[test]
fn scene_object_source_follows_the_selected_view_and_keeps_bindings() {
    let text = r#"
        component Demo inherits Window {
            property <[Actor]> road: [Actor { id: "road", x: 0 }];
            property <scenemodel3d> traffic <- Scene3D.prepare([
                Actor {
                    id: "车右", x: -3.56, y: root.height, z: 2 + 3,
                    yaw: 35, scale-x: - /* mirror */ 1.0, scale-z: 1.2,
                    ..root.defaults
                },
            ]);
            view := SceneView3D {
                model <- Scene3D.combine(Scene3D.prepare(root.road), root.traffic);
            }
            other := SceneView3D { model: [Actor { id: "车右", x: 999 }]; }
        }
    "#;
    let found = completion::scene_object_source(text, "Demo", Some("view"), "车右")
        .expect("unique source record");
    let fields = found["fields"].as_array().expect("editable fields");
    assert_eq!(
        fields
            .iter()
            .map(|field| &field["name"])
            .collect::<Vec<_>>(),
        ["x", "yaw", "scale-z"]
    );
    assert_eq!(fields[0]["literal"], "-3.56");
    assert_eq!(fields[0]["value"], -3.56);
    let source = analysis::Source::new(text);
    let offset = |position: &Value| {
        source
            .offset_at(
                position["line"].as_u64().unwrap() as usize,
                position["character"].as_u64().unwrap() as usize,
            )
            .unwrap()
    };
    let range = &found["range"];
    assert_eq!(
        &text[offset(&range["start"])..offset(&range["end"])],
        "车右"
    );
    assert!(completion::scene_object_source(text, "Other", Some("view"), "车右").is_none());
    let ambiguous = text.replace(
        "Actor { id: \"road\", x: 0 }",
        "Actor { id: \"车右\", x: 0 }",
    );
    assert!(completion::scene_object_source(&ambiguous, "Demo", Some("view"), "车右").is_none());
    let dynamic = text.replace(
        "root.traffic);",
        "root.traffic ? root.traffic : root.road);",
    );
    assert!(completion::scene_object_source(&dynamic, "Demo", Some("view"), "车右").is_none());
}

#[test]
fn scene_object_edits_the_euler_literal_used_by_quaternion_records() {
    let text = r#"
        component Demo inherits Window {
            view := SceneView3D {
                model: [
                    Actor { id: "part", x: 2, yaw: 999, pitch: 0,
                        orientation: Quaternion3D.from-euler(Vector3D.new(20, -118, root.roll)) },
                ];
            }
        }
    "#;
    let found =
        completion::scene_object_source(text, "Demo", Some("view"), "part").expect("scene record");
    assert_eq!(found["quaternionRotation"], true);
    let fields = found["fields"].as_array().expect("editable fields");
    assert_eq!(
        fields
            .iter()
            .map(|field| &field["name"])
            .collect::<Vec<_>>(),
        ["x", "pitch", "yaw"],
    );
    assert_eq!(fields[1]["value"].as_f64(), Some(20.0));
    assert_eq!(fields[2]["literal"], "-118");
}

#[test]
fn scene_object_mesh_keeps_options_and_overrides_only_the_selected_record() {
    let text = r#"
        component Demo inherits Window {
            property <Actor> defaults: Actor { x: 0 };
            property <Actor> vehicle: Actor {
                mesh: @mesh-url("assets/car.glb", auto-lod, lightmap-uv),
                ..root.defaults
            };
            view := SceneView3D {
                model: [
                    Actor { id: "left", mesh: @mesh-url("assets/left.glb", auto-lod), x: 3 },
                    Actor { id: "right", x: -3, ..root.vehicle },
                    Actor { id: "solid", mesh: "primitive:box" },
                    Actor { id: "runtime", mesh: root.dynamic-mesh },
                    Actor { id: "custom", geometry: root.geometry, ..root.vehicle },
                ];
            }
        }
    "#;
    let asset = |id| {
        completion::scene_object_source(text, "Demo", Some("view"), id)
            .expect("scene record")["asset"]
            .clone()
    };
    let direct = asset("left");
    assert_eq!(direct["path"], "assets/left.glb");
    assert_eq!(direct["fromFile"], true);
    assert_eq!(direct["literal"], "\"assets/left.glb\"");
    assert_eq!(direct["prefix"], "");
    assert_eq!(direct["suffix"], "");

    let inherited = asset("right");
    assert_eq!(inherited["path"], "assets/car.glb");
    assert_eq!(inherited["prefix"], "mesh: @mesh-url(");
    assert_eq!(inherited["suffix"], ", auto-lod, lightmap-uv), ");
    let range = &inherited["range"];
    assert_eq!(range["start"], range["end"]);
    let start = &range["start"];
    let offset = analysis::Source::new(text)
        .offset_at(
            start["line"].as_u64().unwrap() as usize,
            start["character"].as_u64().unwrap() as usize,
        )
        .unwrap();
    assert!(text[offset..].starts_with("..root.vehicle"));

    let primitive = asset("solid");
    assert_eq!(primitive["fromFile"], false);
    assert_eq!(primitive["prefix"], "@mesh-url(");
    assert_eq!(primitive["literal"], "\"primitive:box\"");
    assert!(asset("runtime").is_null());
    assert!(asset("custom").is_null());
}

#[test]
fn completes_renderables_in_a_capture_subpass() {
    for (prefix, label) in [
        ("op", "opaque"),
        ("ite", "item2d"),
        ("sky", "skybox"),
        ("all-", "all-3d"),
        ("transparent-", "transparent-3d"),
    ] {
        let source = r#"component Demo inherits Window { SceneView3D { scene-captures: [Feed { subpasses: [Segment { renderables: "PREFIX|" }] }]; } }"#;
        let items = complete_at(&source.replace("PREFIX", prefix));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
        let source = r#"component Demo inherits Window { SceneView3D { scene-captures: [Feed { renderables: "PREFIX|" }]; } }"#;
        let items = complete_at(&source.replace("PREFIX", prefix));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
}

#[test]
fn completes_material_modes_in_a_capture_subpass() {
    let items = complete_at(
        r#"component Demo inherits Window { SceneView3D { scene-captures: [Feed { subpasses: [Segment { material-mode: "|" }] }]; } }"#,
    );
    for mode in ["inherit", "original", "override", "augment"] {
        assert!(items.iter().any(|item| item["label"] == mode), "{items:?}");
    }
}

#[test]
fn subpass_augment_input_completes_and_navigates_to_a_local_capture() {
    let source = r#"
        component App inherits Window {
            SceneView3D {
                scene-captures: [
                    Feed { name: "scene-input" },
                    Feed { name: "scene-disabled", enabled: false },
                    Feed { name: "scene-consumer", subpasses: [Pass {
                        material-mode: "augment", augment-textures: [Input { capture: "scene-in|put" }],
                    }] },
                ];
            }
            SceneView3D { scene-captures: [Feed { name: "scene-other" }]; }
        }
    "#;
    let items = complete_at(&source.replace("scene-in|put", "scene-|"));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "scene-input");
    let expected = source.replace("scene-in|put", "scene-input").replacen(
        "name: \"scene-input\"",
        "name: \"|scene-input\"",
        1,
    );
    assert_eq!(
        request_at("textDocument/definition", URI, source, None),
        location_at(URI, &expected, "scene-input")
    );
}

#[test]
fn capture_model_references_complete_and_navigate_inside_subpasses() {
    let marker = r#"
        component Demo inherits Window {
            SceneView3D {
                model: [
                    Actor { id: "left-group", mesh: "" }, Actor { id: "right", parent: "left-group" }
                ];
                scene-captures: [Feed {
                    subpasses: [Stage { models: Filter { recursive: true, include: ["le|"] } }],
                }];
            }
            SceneView3D { model: [Actor { id: "left-unrelated" }]; }
        }
    "#;
    let items = complete_at(marker);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "left-group");
    let reference = marker.replace("le|", "le|ft-group");
    let definition = request_at("textDocument/definition", URI, &reference, None);
    assert_eq!(definition["uri"], URI, "{definition:?}");
    assert_eq!(definition["range"]["start"]["line"], 4);
    let excluded = marker.replace("include", "exclude").replace("le|", "ri|");
    assert_eq!(complete_at(&excluded)[0]["label"], "right");
}

#[test]
fn viewport_model_filter_completes_property_and_local_model_references() {
    let items = complete_at("component Demo inherits Window { SceneView3D { render-mo| } }");
    assert!(
        items.iter().any(|item| item["label"] == "render-models"),
        "{items:?}"
    );
    let marker = r#"
        component Demo inherits Window {
            SceneView3D {
                model: [Actor { id: "front" }, Actor { id: "back" }];
                render-models: Filter { exclude: ["fr|"], recursive: true };
            }
            SceneView3D { model: [Actor { id: "frame-of-another-view" }]; }
        }
    "#;
    let items = complete_at(marker);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "front");
    let reference = marker.replace("fr|", "fr|ont");
    let definition = request_at("textDocument/definition", URI, &reference, None);
    assert_eq!(definition["uri"], URI, "{definition:?}");
    assert_eq!(definition["range"]["start"]["line"], 3);
}

#[test]
fn viewport_model_filter_completes_declarative_scene_paths() {
    let source = r#"
        component Demo inherits Window {
            SceneView3D {
                shields := Node3D { cover := Model3D {} }
                card := Item2D {}
                render-models: Selection { exclude: ["shields/co|"], recursive: true };
            }
            SceneView3D { shields := Node3D { unrelated := Model3D {} } }
        }
    "#;
    let items = complete_at(source);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "shields/cover");
    let reference = source.replace("/co|", "/co|ver");
    assert_eq!(
        request_at("textDocument/definition", URI, &reference, None),
        location_at(
            URI,
            &reference
                .replace("/co|ver", "/cover")
                .replace("cover :=", "|cover :="),
            "cover"
        )
    );
    let card = complete_at(&source.replace("shields/co|", "ca|"));
    assert!(card.iter().any(|item| item["label"] == "card"), "{card:?}");
    let conditional = source.replace("exclude: [", "exclude: root.hidden ? [] : [");
    let items = complete_at(&conditional);
    assert!(
        items.iter().any(|item| item["label"] == "shields/cover"),
        "{items:?}"
    );
}

#[test]
fn capture_attachment_blends_complete_attachment_names_and_factors() {
    for (field, expected) in [
        (r#"attachment: "base-co|""#, "base-color-metalness"),
        (r#"source-color: "con|""#, "constant"),
        (r#"color-operation: "rev|""#, "reverse-subtract"),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ SceneView3D {{ scene-captures: [Feed {{ pipeline-state: Pass {{ target-blends: [Blend {{ {field} }}] }} }}]; }} }}"
        ));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let items = complete_at(
        r#"component App inherits Window { SceneView3D { scene-captures: [Feed { pipeline-state: State { target-blends: [Blend { attachment: "dep|" }] } }]; } }"#,
    );
    assert!(items.iter().all(|item| item["label"] != "depth"));
}

#[test]
fn named_target_blends_follow_capture_and_bound_subpass_outputs() {
    let inline = r#"
        component App inherits Window {
            SceneView3D {
                scene-captures: [Feed {
                    color-attachments: root.swap ? [Output { name: "layer_mask" }, Output { name: "layer_weight" }]
                        : [Output { name: "layer_weight" }, Output { name: "layer_mask" }],
                    pipeline-state: State { target-blends: [Blend { attachment: "layer_|" }] },
                }];
            }
        }
    "#;
    let items = complete_at(inline);
    let labels: Vec<_> = items
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert_eq!(labels, ["layer_mask", "layer_weight"]);

    let bound = r#"
        component App inherits Window {
            property <State> overlay: State { target-blends: [Blend { attachment: "layer_wei|ght" }] };
            SceneView3D { scene-captures: [
                Feed { name: "left", color-attachments: [Output { name: "layer_weight" }],
                    subpasses: root.staged ? [Subpass { pipeline-state: root.overlay }] : [] },
                Feed { name: "right", color-attachments: [Output { name: "layer_mask" }] },
            ]; }
        }
    "#;
    let items = complete_at(&bound.replace("layer_wei|ght", "layer_|"));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "layer_weight");
    let expected = bound.replace("layer_wei|ght", "layer_weight").replacen(
        "name: \"layer_weight\"",
        "name: \"|layer_weight\"",
        1,
    );
    assert_eq!(
        request_at("textDocument/definition", URI, bound, None),
        location_at(URI, &expected, "layer_weight")
    );
}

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

fn complete_at(marker: &str) -> Vec<Value> {
    complete_in(marker, None)
}

fn complete_in(marker: &str, workspace: Option<&completion::Workspace<'_>>) -> Vec<Value> {
    let (before, after) = marker.split_once('|').expect("cursor marker");
    let line = before.bytes().filter(|&b| b == b'\n').count();
    let column = before.rsplit('\n').next().unwrap().encode_utf16().count();
    completion::complete(&format!("{before}{after}"), line, column, workspace)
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
fn import_path_completion_handles_directories_existing_quotes_and_unsaved_files() {
    let root = tempfile::tempdir().unwrap();
    let root_path = root.path();
    std::fs::create_dir(root_path.join("widgets")).unwrap();
    std::fs::write(
        root_path.join("widgets/card.xr"),
        "export component Card inherits Rectangle {}",
    )
    .unwrap();
    std::fs::write(root_path.join("widgets/card.txt"), "").unwrap();
    let uri_converter =
        completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let app = uri_converter.uri(&root_path.join("app.xr")).unwrap();
    let unsaved = uri_converter
        .uri(&root_path.join("widgets/card-panel.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(
        &app,
        [(
            &*unsaved,
            "export component CardPanel inherits Rectangle {}",
        )]
        .into_iter(),
    )
    .unwrap();
    let marker = "import { Card } from \"widgets/ca|rd.xr\";";
    let items = complete_in(marker, Some(&workspace));
    let start = marker.find("ca|").unwrap();
    let file = items
        .iter()
        .find(|item| item["label"] == "card.xr")
        .unwrap();
    assert_eq!(
        file["textEdit"],
        json!({
            "newText":"card.xr",
            "range":{"start":{"line":0,"character":start},"end":{"line":0,"character":start + 7}},
        })
    );
    assert!(items.iter().any(|item| item["label"] == "card-panel.xr"));
    assert!(!items.iter().any(|item| item["label"] == "card.txt"));
    let folder = complete_in("import { Card } from \"wi|get/card.xr\";", Some(&workspace));
    assert_eq!(folder[0]["label"], "widgets/");
    assert_eq!(folder[0]["textEdit"]["newText"], "widgets/");
    let unclosed = complete_in("import { Card } from \"widgets/car|", Some(&workspace));
    assert!(
        unclosed
            .iter()
            .any(|item| item["textEdit"]["newText"] == "card.xr\"")
    );
    assert!(
        complete_in(
            "component App inherits Window { title <- \"widgets/ca|\"; }",
            Some(&workspace)
        )
        .is_empty()
    );
}

#[test]
fn installed_sdk_imports_support_completion_diagnostics_and_navigation() {
    const FIXTURE: &str = "XRACK_LSP_TEST_SDK_ROOT";
    let Some(root) = std::env::var_os(FIXTURE).map(std::path::PathBuf::from) else {
        let root = tempfile::tempdir().unwrap();
        let sdk = root.path().join("XRack SDK");
        let modules = sdk.join("share/xrack/ui");
        std::fs::create_dir_all(&modules).unwrap();
        std::fs::write(
            modules.join("canvas.xr"),
            "export component CanvasProbe inherits Rectangle { in property <int> count: 0; }",
        )
        .unwrap();
        let binary = std::env::current_exe().unwrap();
        let bin = sdk.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let installed = bin.join(binary.file_name().unwrap());
        std::fs::copy(&binary, &installed).unwrap();
        let result = std::process::Command::new(installed)
            .args([
                "--exact",
                "tests::installed_sdk_imports_support_completion_diagnostics_and_navigation",
            ])
            .env(FIXTURE, root.path())
            .env_remove("XRACK_IMPORT_PATH")
            .output()
            .unwrap();
        assert!(
            result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
            "SDK import check failed: {}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr),
        );
        return;
    };
    let root = root.canonicalize().unwrap();
    let workspace =
        completion::Workspace::new(&fixture_uri("main.xr"), std::iter::empty()).unwrap();
    let app_path = root.join("consumer/main.xr");
    let app = workspace.uri(&app_path).unwrap();
    let sdk = workspace
        .uri(&root.join("XRack SDK/share/xrack/ui/canvas.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&app, std::iter::empty()).unwrap();
    let mut index = completion::WorkspaceIndex::default();
    index.set_roots(&std::collections::BTreeSet::new());
    assert_eq!(
        index.auto_imports(
            &xrack_ir::modules::normalize_source_path(&app_path),
            "CanvasPro",
            7, // CompletionItemKind.Class
            &crate::server_events::Cancellation::default(),
        ),
        [("CanvasProbe".into(), "xrack/ui/canvas.xr".into())]
    );
    assert!(
        complete_in(
            "import { CanvasProbe } from \"xrack/ui/ca|",
            Some(&workspace)
        )
        .iter()
        .any(|item| item["textEdit"]["newText"] == "canvas.xr\"")
    );
    assert!(
        complete_in(
            "import { Can| } from \"xrack/ui/canvas.xr\";",
            Some(&workspace)
        )
        .iter()
        .any(|item| item["label"] == "CanvasProbe")
    );
    let source = concat!(
        "import { CanvasProbe } from \"xrack/ui/canvas.xr\"; ",
        "component App inherits Window { CanvasProbe { count: 1; } }"
    );
    assert!(
        analysis::analyze(&app, source, Some(&workspace))
            .diagnostics
            .is_empty()
    );
    let links = completion::document_links(source, &workspace);
    assert_eq!(links[0]["target"], sdk);

    let local = workspace
        .uri(&root.join("consumer/xrack/ui/canvas.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(
        &app,
        [(
            &*local,
            "export component CanvasProbe inherits Rectangle { in property <int> count: 0; }",
        )]
        .into_iter(),
    )
    .unwrap();
    assert!(
        analysis::analyze(&app, source, Some(&workspace))
            .diagnostics
            .is_empty()
    );
    assert_eq!(
        completion::document_links(source, &workspace)[0]["target"],
        local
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

    for &kind in ItemKind::BUILTINS.iter().chain(&[
        ItemKind::ItemDelegate,
        ItemKind::CheckDelegate,
        ItemKind::RadioDelegate,
        ItemKind::SwitchDelegate,
    ]) {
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
        let missing: Vec<_> = catalog::property_names()
            .filter(|name| {
                builtin_property_info(kind.name(), name).is_some_and(|info| info.writable)
                    && (!is_anchor_property(name)
                        || anchor_placement_allowed("Window", kind.name()))
                    && !(*name == "parent-node" && kind.is_spatial_visual())
                    && !offered.contains(name)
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
fn tree_completions_expose_queries_and_effectful_expansion_commands() {
    let properties = complete_at("component Demo inherits Window { TreeView { | } }");
    assert!(properties.iter().any(|item| item["label"] == "root-key"));
    let items = complete_at(
        "component Demo inherits Window { tree := TreeView {} Button { clicked => { tree.| } } }",
    );
    for method in [
        "expand",
        "collapse",
        "toggle-expanded",
        "expand-recursively",
        "collapse-recursively",
        "expand-to",
        "is-expanded",
        "depth",
        "row-for-key",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == method),
            "missing {method}"
        );
    }
}

#[test]
fn loader_scene_model_completes_as_a_read_only_scene() {
    let items = complete_at(concat!(
        "component Room inherits Rectangle {} ",
        "component Demo inherits Window { loader := Loader { Room {} } ",
        "SceneView3D { model <- loader.scene-| } }",
    ));
    assert!(
        items.iter().any(|item| item["label"] == "scene-model"),
        "{items:?}"
    );
    let bindings = complete_at("component Demo inherits Window { loader := Loader { scene-| } }");
    assert!(!bindings.iter().any(|item| item["label"] == "scene-model"));
}

#[test]
fn scene_loader_completes_controls_and_read_only_output() {
    let props = complete_at("component Demo inherits Window { room := Loader3D { sour| } }");
    for name in ["source", "source-url"] {
        assert!(
            props
                .iter()
                .any(|item| item["label"] == name && item["detail"] == "string"),
            "{props:?}"
        );
    }
    let properties = complete_at("component Demo inherits Window { room := Loader3D { | } }");
    for (name, ty) in [
        ("position", "point3d"),
        ("orientation", "quaternion3d"),
        ("scale", "vector3d"),
        ("pivot", "point3d"),
    ] {
        assert!(
            properties
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty),
            "missing {name}: {ty} in Loader3D completion"
        );
    }
    assert!(!properties.iter().any(|item| item["label"] == "progress"));
    let progress = complete_at(
        "component Demo inherits Window { room := Loader3D {} out property <float> transferred <- room.prog|; }",
    );
    assert!(
        progress
            .iter()
            .any(|item| item["label"] == "progress" && item["detail"] == "read-only float")
    );
    let loaded = complete_at("component Demo inherits Window { room := Loader3D { loa| } }");
    assert!(
        loaded.iter().any(|item| item["label"] == "loaded"),
        "{loaded:?}"
    );
    let model = complete_at(
        "component Demo inherits Window { room := Loader3D {} SceneView3D { model <- room.scene-|; } }",
    );
    assert!(
        model.iter().any(|item| item["label"] == "scene-model"),
        "{model:?}"
    );
}

#[test]
fn scene_loader_completes_item_and_candidate_types() {
    let methods = complete_at(
        "component Demo inherits Window { room := Loader3D {} out property <bool> loaded <- room.i|; }",
    );
    assert!(
        methods.iter().any(|item| item["label"] == "item"),
        "{methods:?}"
    );
    let items = complete_at(concat!(
        "component Room inherits Rectangle { out property <scenemodel3d> scene; } ",
        "export component Demo inherits Window { stage := Loader3D { room := Room {} } ",
        "out property <RoomHandle> active-room <- stage.item(\"Ro|\"); }",
    ));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "Room" && item["detail"] == "RoomHandle"),
        "{items:?}"
    );
}

#[test]
fn scene_repeater_completes_as_a_read_only_model() {
    let items = complete_at(concat!(
        "component Room inherits Rectangle { out property <scenemodel3d> scene; } ",
        "component Demo inherits Window { rooms := Repeater3D { for i in 3: Room {} } ",
        "SceneView3D { model <- rooms.scene-| } }",
    ));
    assert!(
        items.iter().any(|item| item["label"] == "scene-model"),
        "{items:?}"
    );
    let kinds = complete_at("component Demo inherits Window { rooms := Rep| }");
    assert!(
        kinds.iter().any(|item| item["label"] == "Repeater3D"),
        "{kinds:?}"
    );
    let bindings =
        complete_at("component Demo inherits Window { rooms := Repeater3D { scene-| } }");
    assert!(!bindings.iter().any(|item| item["label"] == "scene-model"));
}

#[test]
fn instance_table_repeat_completes_typed_delegate_fields() {
    let items = complete_at(concat!(
        "component Station inherits Rectangle { out property <scenemodel3d> scene; in property <float> channel; } ",
        "component Demo inherits Window { property <instancetable3d> table; ",
        "copies := Repeater3D { for entry[index] in root.table: Station { channel <- entry.|; } } }",
    ));
    for name in ["origin", "axis-x", "color", "data-x"] {
        assert!(
            items.iter().any(|item| item["label"] == name),
            "missing {name}"
        );
    }
}

#[test]
fn scene_repeater_completes_count_and_typed_handle_methods() {
    let prefix = concat!(
        "component Exhibit inherits Rectangle { out property <scenemodel3d> scene; } ",
        "component App inherits Window { instances := Repeater3D { for row in 3: Exhibit {} } ",
    );
    let read = complete_at(&format!(
        "{prefix}out property <int> total <- instances.co|; }}"
    ));
    assert!(read.iter().any(|item| item["label"] == "count"), "{read:?}");
    let handle = complete_at(&format!(
        "{prefix}private property <ExhibitH|> selected; }}"
    ));
    assert!(
        handle.iter().any(|item| item["label"] == "ExhibitHandle"),
        "{handle:?}"
    );
    let methods = complete_at(&format!(
        "{prefix}callback edit(); edit => {{ instances.| }} }}"
    ));
    for method in ["object-at", "is-mounted", "get", "set", "call"] {
        assert!(
            methods.iter().any(|item| item["label"] == method),
            "{methods:?}"
        );
    }
    assert!(!methods.iter().any(|item| item["label"] == "mount"));
    let nested = complete_at(&format!(
        "{prefix}out property <int> result <- instances.get(instances.obj|(0), \"unused\", 0); }}"
    ));
    assert!(
        nested.iter().any(|item| item["label"] == "object-at"),
        "{nested:?}"
    );
}

#[test]
fn scene_repeater_offers_typed_lifecycle_handlers() {
    let source = concat!(
        "component Exhibit inherits Rectangle { out property <scenemodel3d> scene; } ",
        "component App inherits Window { instances := Repeater3D { ",
        "for row in 3: Exhibit {} ",
    );
    let items = complete_at(&format!("{source}object-| }} }}"));
    for event in ["object-added", "object-removed"] {
        let item = items
            .iter()
            .find(|item| item["label"] == event)
            .expect("scene delegate lifecycle event");
        assert!(
            item["detail"].as_str().unwrap().contains("ExhibitHandle"),
            "{item:?}"
        );
    }
}

#[test]
fn scene_repeater_completes_model_access_and_its_modes() {
    let property =
        complete_at("component Demo inherits Window { exhibits := Repeater3D { delegate-mode| } }");
    assert!(
        property
            .iter()
            .any(|item| item["label"] == "delegate-model-access" && item["detail"] == "string"),
        "{property:?}"
    );
    let values = complete_at(
        r#"component Demo inherits Window { exhibits := Repeater3D { delegate-model-access <- "read-|"; } }"#,
    );
    for mode in ["read-only", "read-write"] {
        assert!(
            values.iter().any(|item| item["label"] == mode),
            "{values:?}"
        );
    }
}

#[test]
fn stack_page_completions_offer_lifecycle_and_read_only_state() {
    let state = complete_at(concat!(
        "component Demo inherits Window { nav := StackView { home := StackPage {} } ",
        "Text { text: home.| } }",
    ));
    for property in ["active", "stack-index"] {
        assert!(
            state.iter().any(|item| item["label"] == property),
            "{state:?}"
        );
    }
    let members = complete_at(
        "component Demo inherits Window { nav := StackView { home := StackPage { | } } }",
    );
    for event in ["leave-requested", "activated", "deactivated", "removed"] {
        assert!(members.iter().any(|item| item["label"] == event));
    }
    for property in ["active", "stack-index"] {
        assert!(!members.iter().any(|item| item["label"] == property));
    }
}

fn fixture_uri(name: &str) -> String {
    let drive = if cfg!(windows) { "C:/" } else { "" };
    format!("file:///{drive}xrack-completion-fixture/{name}")
}

fn workspace_file_uri(path: &std::path::Path) -> String {
    completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(path)
        .unwrap()
}

#[test]
fn imported_aliases_resolve_exported_members_and_bases_from_open_buffers() {
    let entry = fixture_uri("Main%20View.xr");
    let shared = concat!(
        "import { Foundation as Parent } from \"base.xr\";\n",
        "export component Card inherits Parent {\n",
        "  in property <string> title; property <int> hidden;\n",
        "  out property <int> size; callback activate();\n",
        "  Text { text: root.",
    );
    let base = "export component Foundation inherits Rectangle { in-out property <int> enabled-count; callback reset; }";
    let unrelated = "export component Card inherits Rectangle { in property <int> different; }";
    let buffers = [
        (fixture_uri("Card%20%E4%B8%AD.xr"), shared),
        (fixture_uri("base.xr"), base),
        (fixture_uri("other.xr"), unrelated),
    ];
    let workspace = completion::Workspace::new(
        &entry,
        buffers.iter().map(|(uri, text)| (uri.as_str(), *text)),
    )
    .unwrap();
    let prefix = concat!(
        "import \"fonts/demo.ttc\";\n",
        "import { Card as Tile } from \"Card 中.xr\";\n",
        "import { Card as Other } from \"other.xr\";\n",
    );
    let labels_at = |line: &str| {
        let text = format!("{prefix}{line}");
        completion::complete(
            &text,
            prefix.lines().count(),
            line.encode_utf16().count(),
            Some(&workspace),
        )
        .into_iter()
        .map(|item| item["label"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>()
    };
    let labels = labels_at("component Demo inherits Window { card := Tile {} Text { text: card.");
    for member in ["title", "size", "activate", "enabled-count", "reset"] {
        assert!(
            labels.iter().any(|label| label == member),
            "missing {member}"
        );
    }
    assert!(
        !labels
            .iter()
            .any(|label| matches!(label.as_str(), "hidden" | "different"))
    );

    let inputs = labels_at("component Demo inherits Window { card := Tile { ");
    assert!(inputs.iter().any(|label| label == "title"));
    assert!(inputs.iter().any(|label| label == "enabled-count"));
    assert!(!inputs.iter().any(|label| label == "size"));
    assert!(inputs.iter().any(|label| label == "activate"));

    let derived = labels_at("component Demo inherits Tile { Text { text: root.");
    assert!(derived.iter().any(|label| label == "activate"));
    let other = labels_at("component Demo inherits Window { card := Other {} Text { text: card.");
    assert!(other.iter().any(|label| label == "layout-width"));
    assert_eq!(
        other
            .iter()
            .filter(|label| xrack_ir::semantic::geometry_property(label).is_none())
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["different"]
    );
}

#[test]
fn completion_ignores_non_exported_imports_and_terminates_on_inheritance_cycles() {
    let uri = fixture_uri("main.xr");
    let buffers = [
        (
            fixture_uri("a.xr"),
            concat!(
                "import { B } from \"b.xr\"; ",
                "export component A inherits B { in property <int> first; } ",
                "component Hidden inherits Rectangle { in property <int> secret; }",
            ),
        ),
        (
            fixture_uri("b.xr"),
            "import { A } from \"a.xr\"; export component B inherits A { callback call; }",
        ),
    ];
    let workspace = completion::Workspace::new(
        &uri,
        buffers.iter().map(|(uri, text)| (uri.as_str(), *text)),
    )
    .unwrap();
    let prefix = "import { A as Visible, Hidden } from \"a.xr\";\n";
    let complete = |kind| {
        let line =
            format!("component Demo inherits Window {{ node := {kind} {{}} Text {{ text: node.");
        completion::complete(&format!("{prefix}{line}"), 1, line.len(), Some(&workspace))
    };
    assert_eq!(
        complete("Visible")
            .iter()
            .map(|item| item["label"].as_str().unwrap())
            .filter(|label| xrack_ir::semantic::geometry_property(label).is_none())
            .collect::<Vec<_>>(),
        ["first", "call"]
    );
    assert!(complete("Hidden").is_empty());
}

#[test]
fn named_import_completion_offers_unused_exports_from_the_open_module() {
    let entry = fixture_uri("main.xr");
    let module = fixture_uri("widgets.xr");
    let source = concat!(
        "export component Card inherits Rectangle {}\n",
        "export struct CardData { title: string }\n",
        "component CardPrivate inherits Rectangle {}\n",
        "struct CardInternal { id: int }",
    );
    let workspace =
        completion::Workspace::new(&entry, [(module.as_str(), source)].into_iter()).unwrap();
    let complete = |text| complete_in(text, Some(&workspace));
    let items =
        complete("import \"demo.ttc\";\nimport { Card as Tile, Ca|rdData } from \"widgets.xr\";");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["label"], "CardData");
    assert_eq!(items[0]["kind"], 22);
    assert_eq!(
        items[0]["textEdit"]["range"],
        json!({
            "start": { "line": 1, "character": 23 },
            "end": { "line": 1, "character": 31 },
        })
    );
    let items = complete("import { Ca| } from \"widgets.xr\"");
    assert_eq!(
        items
            .iter()
            .map(|item| item["label"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["Card", "CardData"]
    );
    assert!(complete("import { Card as Ca| } from \"widgets.xr\";").is_empty());
}

#[test]
fn packaged_imports_complete_symbols_and_open_the_packaged_source() {
    let root = workspace_fixture("module-package");
    let folder = root.join("package");
    std::fs::create_dir(&folder).unwrap();
    let entry = folder.join("library.xr");
    std::fs::write(&entry, "export component Panel inherits Rectangle {}").unwrap();
    std::fs::write(
        folder.join("xrack-module.json"),
        json!({
            "version": 1, "entry": "library.xr", "mlir": "library.xr.mlir",
            "rust": "module.rs", "components": ["Panel"], "inputs": ["library.xr"],
        })
        .to_string(),
    )
    .unwrap();
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = workspace.uri(&root.join("app.xr")).unwrap();
    let target = workspace.uri(&entry).unwrap();
    let workspace = completion::Workspace::new(
        &uri,
        [(
            target.as_str(),
            "export component PendingPanel inherits Rectangle {}",
        )]
        .into_iter(),
    )
    .unwrap();
    let text = r#"import { PendingPanel } from "package/xrack-module.json";"#;
    let items = complete_in(
        r#"import { Pend| } from "package/xrack-module.json";"#,
        Some(&workspace),
    );
    assert!(items.iter().any(|item| item["label"] == "PendingPanel"));
    let position = text.find("xrack-module.json").unwrap() + 1;
    assert_eq!(
        completion::import_definition(text, (0, position), &workspace).unwrap()["uri"],
        target
    );
    std::fs::remove_dir_all(root).unwrap();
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
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["label"], "count");
    assert_eq!(items[0]["detail"], "int");
    let start = "  label := Text { text: \"🙂\" + root."
        .encode_utf16()
        .count();
    assert_eq!(
        items[0]["textEdit"]["range"],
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
fn table_completions_include_read_only_selection_state_and_commands() {
    let items = complete_at(
        "component Demo inherits Window { table := TableView {} Button { clicked => { table.| } } }",
    );
    for name in [
        "current-column",
        "selection-count",
        "has-selection",
        "select-cell",
        "set-current-cell",
        "select-range",
        "select-all",
        "clear-selection",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == name),
            "missing {name}"
        );
    }
    let bindings = complete_at("component Demo inherits Window { TableView { | } }");
    assert!(
        !bindings
            .iter()
            .any(|item| item["label"] == "current-column")
    );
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

#[test]
fn builtin_functions_expose_documentation_and_contextual_completions() {
    const SOURCE: &str = r#"component Demo inherits Window {
        callback log();
        log => {}
        title <- Strings.format("{}", 1);
        button := Button {
            clicked => {
                root.log();
                Log.debug(Strings.format("{}", 2));
                Log.write(LogLevel.info, "first");
                Log.write(LogLevel.warn, "second");
            }
        }
    }"#;
    assert!(analysis::analyze(URI, SOURCE, None).diagnostics.is_empty());
    let hover = |from, to| {
        request_at(
            "textDocument/hover",
            URI,
            &SOURCE.replacen(from, to, 1),
            None,
        )["contents"]["value"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(hover("title <- Strings.format", "title: Strings.for|mat").contains("sequential"));
    assert!(hover("Log.debug(", "Log.de|bug(").contains("Log.write(LogLevel.debug, message)"));
    assert!(hover("LogLevel.info", "LogLevel.in|fo").contains("selects the info level"));
    assert!(hover("root.log()", "root.lo|g()").contains("callback log"));
    assert_eq!(
        request_at(
            "textDocument/definition",
            URI,
            &SOURCE.replace("root.log()", "root.lo|g()"),
            None
        ),
        location_at(URI, &SOURCE.replace("callback log", "callback |log"), "log"),
    );
    assert!(
        request_at(
            "textDocument/definition",
            URI,
            &SOURCE.replace("Log.write(LogLevel.info", "Log.wr|ite(LogLevel.info"),
            None
        )
        .is_null()
    );
    let highlights = request_at(
        "textDocument/documentHighlight",
        URI,
        &SOURCE.replace("Log.write(LogLevel.info", "Log.wr|ite(LogLevel.info"),
        None,
    );
    assert_eq!(highlights.as_array().unwrap().len(), 2);

    let binding = complete_at("component Demo inherits Window { title: Strings.| }");
    assert!(
        binding.iter().any(|item| item["label"] == "format"
            && item["detail"].as_str().unwrap().ends_with("-> string"))
    );
    assert!(!binding.iter().any(|item| item["label"] == "debug"));
    let argument =
        complete_at("component Demo inherits Window { Button { clicked => { Log.debug(Strings.|");
    assert!(argument.iter().any(|item| item["label"] == "format"));
    assert!(!argument.iter().any(|item| item["label"] == "write"));
    let level =
        complete_at("component Demo inherits Window { Button { clicked => { Log.write(LogLevel.|");
    assert_eq!(level.len(), 5);
}

#[test]
fn global_properties_are_completed_and_resolve_to_their_declarations() {
    let source = "export global Session { in-out property <int> count: 1; private property <int> hidden: 0; } component App inherits Window { out property <int> seen: Session.|; }";
    let items = complete_at(source);
    assert!(items.iter().any(|item| item["label"] == "count"));
    assert!(!items.iter().any(|item| item["label"] == "hidden"));
    let source = source.replace("Session.|", "Session.co|unt");
    let result = request_at("textDocument/definition", URI, &source, None);
    assert_eq!(result["uri"], URI);
    let invalid = source.replace("co|unt", "hidden");
    assert!(
        analysis::analyze(URI, &invalid, None).diagnostics[URI][0]["message"]
            .as_str()
            .unwrap()
            .contains("private")
    );
}

#[test]
fn imported_global_properties_complete_through_an_alias() {
    let root = workspace_fixture("imported-global-completion");
    std::fs::write(root.join("lighting.xr"),
        "export global BakedLightmaps { out property <float> intensity: 1; private property <float> hidden: 0; }"
    ).unwrap();
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = workspace.uri(&root.join("app.xr")).unwrap();
    let text = r#"import { BakedLightmaps as Atlas } from "lighting.xr";
        struct Material { intensity: float }
        component App inherits Window {
            property <Material> material: Material { intensity: Atlas.| };
        }"#;
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let (before, after) = text.split_once('|').unwrap();
    let line = before.bytes().filter(|&byte| byte == b'\n').count();
    let character = before.rsplit('\n').next().unwrap().encode_utf16().count();
    let items = completion::complete(
        &format!("{before}{after}"),
        line,
        character,
        Some(&workspace),
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "intensity" && item["detail"] == "float")
    );
    assert!(!items.iter().any(|item| item["label"] == "hidden"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn canvas_drawing_and_region_methods_complete_from_the_standard_module() {
    let root = workspace_fixture("canvas-drawing-completion");
    std::fs::write(
        root.join("canvas.xr"),
        include_str!("../../xrack/ui/canvas.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let source = r#"import { Canvas, Canvas2D, CanvasBlend, CanvasHatch, CanvasFontStyle, CanvasShape, CanvasRenderStrategy as RenderMode } from "canvas.xr";
        component App inherits Window {
            drawing := Canvas {}
            callback exercise();
            exercise => { COMMAND; }
        }"#;
    let complete = |marker: &str| {
        let (before, after) = marker.split_once('|').unwrap();
        let line = before.bytes().filter(|&byte| byte == b'\n').count();
        let character = before.rsplit('\n').next().unwrap().encode_utf16().count();
        completion::complete(
            &format!("{before}{after}"),
            line,
            character,
            Some(&workspace),
        )
    };
    let path_space = complete(
        &source
            .replace(
                "Canvas, Canvas2D",
                "Canvas, CanvasCommand as DrawCommand, Canvas2D",
            )
            .replace(
                "drawing := Canvas {}",
                "drawing := Canvas { commands: [DrawCommand { path-in-canvas-s| }]; }",
            ),
    );
    assert!(
        path_space
            .iter()
            .any(|item| item["label"] == "path-in-canvas-space" && item["detail"] == "bool"),
        "{path_space:?}"
    );
    let pixels = complete(&source.replace("COMMAND", "drawing.get-image-d|"));
    assert!(
        pixels.iter().any(|item| item["label"] == "get-image-data"
            && item["detail"]
                .as_str()
                .is_some_and(|text| text.contains("width: float"))),
        "{pixels:?}"
    );
    let antialiasing =
        complete(&source.replace("drawing := Canvas {}", "drawing := Canvas { antial| }"));
    assert!(
        antialiasing
            .iter()
            .any(|item| item["label"] == "antialiasing"),
        "{antialiasing:?}"
    );
    let smooth = complete(&source.replace("drawing := Canvas {}", "drawing := Canvas { smoo| }"));
    assert!(
        smooth.iter().any(|item| item["label"] == "smooth"
            && item["detail"]
                .as_str()
                .is_some_and(|text| text.contains("bool"))),
        "{smooth:?}"
    );
    let viewport =
        complete(&source.replace("drawing := Canvas {}", "drawing := Canvas { view-| }"));
    for axis in ["view-width", "view-height"] {
        assert!(
            viewport.iter().any(|item| item["label"] == axis
                && item["detail"]
                    .as_str()
                    .is_some_and(|text| text.contains("length"))),
            "{viewport:?}"
        );
    }
    let lazy_context = complete(&source.replace(
        "drawing := Canvas {}",
        "drawing := Canvas { auto-activate-con| }",
    ));
    assert!(
        lazy_context
            .iter()
            .any(|item| item["label"] == "auto-activate-context"
                && item["detail"]
                    .as_str()
                    .is_some_and(|text| text.contains("bool"))),
        "{lazy_context:?}"
    );
    let active_context = complete(&source.replace("COMMAND", "drawing.context-act|"));
    assert!(
        active_context
            .iter()
            .any(|item| item["label"] == "context-active"),
        "{active_context:?}"
    );
    let availability =
        complete(&source.replace("drawing := Canvas {}", "drawing := Canvas { avail| }"));
    assert!(
        availability
            .iter()
            .any(|item| item["label"] == "available-changed"),
        "{availability:?}",
    );
    let strategy = complete(&source.replace(
        "drawing := Canvas {}",
        "drawing := Canvas { effective-render-strategy-ch| }",
    ));
    assert!(
        strategy
            .iter()
            .any(|item| item["label"] == "effective-render-strategy-changed"),
        "{strategy:?}"
    );
    let imports = complete(&source.replacen(
        "CanvasRenderStrategy as RenderMode",
        "CanvasRenderStrat|",
        1,
    ));
    assert!(
        imports
            .iter()
            .any(|item| item["label"] == "CanvasRenderStrategy"),
        "{imports:?}"
    );
    for (input, expected) in [
        ("drawing.avai|", "available"),
        ("drawing.resource-direct|", "resource-directory"),
        ("drawing.request-paint-r|", "request-paint-region"),
        ("drawing.clip-p|", "clip-path"),
        ("drawing.clip-local-r|", "clip-local-rect"),
        ("drawing.replace-image-r|", "replace-image-region"),
        ("drawing.compac|", "compact"),
        ("drawing.request-animation-fr|", "request-animation-frame"),
        (
            "drawing.animation-timestamp-m|",
            "animation-timestamp-millis",
        ),
        ("CanvasFrames.timestamp-m|", "timestamp-millis"),
        ("CanvasFrames.next-ha|", "next-handle"),
        ("CanvasFrames.delivery-cut|", "delivery-cutoff"),
        ("CanvasFrames.source-item-s|", "source-item-size"),
        ("Canvas2D.with-bl|", "with-blend"),
        ("Canvas2D.with-stroke-p|", "with-stroke-paint"),
        ("Canvas2D.tangent-arc-t|", "tangent-arc-to"),
        ("Canvas2D.append-ar|", "append-arc"),
        ("Canvas2D.rounded-rect-pa|", "rounded-rect-path"),
        ("Canvas2D.image-dat|", "image-data"),
        ("Canvas2D.dashed-len|", "dashed-lengths"),
        ("Canvas2D.pixel-pattern-p|", "pixel-pattern-paint"),
        ("Canvas2D.hatch-p|", "hatch-paint"),
        ("CanvasHatch::Cro|", "Cross"),
        ("Canvas2D.tex|", "texture"),
        ("drawing.request-text-pa|", "request-text-path"),
        ("drawing.put-image-d|", "put-image-data"),
        ("Canvas2D.replace-image-d|", "replace-image-data"),
        ("CanvasPixels.put-image-r|", "put-image-region"),
        ("Canvas2D.is-point-in-p|", "is-point-in-path"),
        ("Canvas2D.text-sty|", "text-style"),
        ("Canvas2D.with-conic-f|", "with-conic-fill"),
        ("Canvas2D.with-patt|", "with-pattern"),
        ("drawing.request-image-d|", "request-image-data"),
        ("drawing.get-image-d|", "get-image-data"),
        ("drawing.get-content-im|", "get-content-image-data"),
        ("CanvasPixels.read-v|", "read-viewport"),
        ("drawing.create-image-d|", "create-image-data"),
        ("drawing.create-image-data-l|", "create-image-data-like"),
        (
            "drawing.create-image-data-from-im|",
            "create-image-data-from-image",
        ),
        (
            "drawing.create-image-data-from-u|",
            "create-image-data-from-url",
        ),
        ("drawing.image-from-u|", "image-from-url"),
        ("TextureData2D.trans|", "transparent"),
        ("CanvasPixels.from-im|", "from-image"),
        ("CanvasPixels.image-u|", "image-url"),
        ("Canvas2D.create-linear-g|", "create-linear-gradient"),
        ("Canvas2D.create-radial-g|", "create-radial-gradient"),
        ("Canvas2D.create-conic-g|", "create-conic-gradient"),
        ("Canvas2D.add-color-s|", "add-color-stop"),
        ("CanvasGradient.with-st|", "with-stop"),
        ("Transform2D.mat|", "matrix"),
        ("drawing.she|", "shear"),
        ("drawing.snapshot-im|", "snapshot-image"),
        ("drawing.to-data-u|", "to-data-url"),
        ("drawing.context-render-str|", "context-render-strategy"),
        ("drawing.effective-render-str|", "effective-render-strategy"),
        ("drawing.save-to-fi|", "save-to-file"),
        ("drawing.save-to-file-si|", "save-to-file-sized"),
        ("CanvasPixels.data-u|", "data-url"),
        ("CanvasPixels.re|", "read"),
        ("drawing.save-pn|", "save-png"),
        ("drawing.load-image-si|", "load-image-sized"),
        ("drawing.is-image-loa|", "is-image-loaded"),
        ("drawing.unload-im|", "unload-image"),
        ("drawing.save-im|", "save-image"),
        ("drawing.export-im|", "export-image"),
        ("drawing.save-image-scal|", "save-image-scaled"),
        ("drawing.save-image-siz|", "save-image-sized"),
        ("drawing.export-image-scal|", "export-image-scaled"),
        ("drawing.export-image-siz|", "export-image-sized"),
        ("drawing.snapshot-sourc|", "snapshot-source"),
        ("drawing.snapshot-source.layout-a|", "layout-axes"),
        (
            "drawing.snapshot-source.layout-axes.viewport-w|",
            "viewport-width",
        ),
        ("CanvasBlend::Cl|", "Clear"),
        ("CanvasBlend::Destinatio|", "Destination"),
        ("CanvasShape::StrokeTe|", "StrokeText"),
        ("Canvas2D.stroke-pa|", "stroke-path"),
        ("drawing.begin-pa|", "begin-path"),
        ("drawing.arc-t|", "arc-to"),
        ("drawing.current-pa|", "current-path"),
        ("drawing.clip-current-pa|", "clip-current-path"),
        ("drawing.set-fill-sty|", "set-fill-style"),
        ("drawing.set-line-dash-off|", "set-line-dash-offset"),
        ("drawing.get-line-da|", "get-line-dash"),
        ("drawing.stroke-te|", "stroke-text"),
        ("drawing.text-w|", "text-width"),
        ("drawing.te|", "text"),
        ("CanvasText.out|", "outline"),
        ("CanvasText.wi|", "width"),
        ("drawing.set-small-ca|", "set-small-caps"),
        ("Canvas2D.small-ca|", "small-caps"),
        ("drawing.set-font-sty|", "set-font-style"),
        ("Canvas2D.with-font-sty|", "with-font-style"),
        ("CanvasFontStyle::Obl|", "Oblique"),
        ("drawing.drawing-sty|", "drawing-style"),
        ("Canvas2D.brush-pa|", "brush-paint"),
        ("Canvas2D.dash-fa|", "dash-factor"),
        ("drawing.draw-with-str|", "draw-with-stroke"),
        ("drawing.tile-w|", "tile-width"),
        ("drawing.tile-h|", "tile-height"),
        ("drawing.draw-im|", "draw-image"),
        ("drawing.set-image-sam|", "set-image-sampling"),
        ("Canvas2D.image-a|", "image-at"),
        ("Canvas2D.image-data-a|", "image-data-at"),
        (
            "drawing.is-point-in-current-pa|",
            "is-point-in-current-path",
        ),
        ("PathGeometry.last-po|", "last-point"),
        ("Transform2D.inverse-or-iden|", "inverse-or-identity"),
        ("Transform2D.is-non|", "is-nonsingular"),
        ("Transform2D.unmap-d|", "unmap-direction"),
        ("RenderMode::Coo|", "Cooperative"),
        ("TextureData2D.pix|", "pixel"),
        ("TextureData2D.rgba-by|", "rgba-bytes"),
    ] {
        let items = complete(&source.replace("COMMAND", input));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{expected} at {input}: {items:?}"
        );
    }
    let options = complete(&source.replace("COMMAND", "CanvasText.wid|"));
    assert!(
        options.iter().any(|item| item["label"] == "width"
            && item["detail"]
                .as_str()
                .is_some_and(|text| text.contains("small-caps?: bool"))),
        "{options:?}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn pdf_view_module_completes_properties_callbacks_and_methods() {
    let root = workspace_fixture("pdf-view-module-completion");
    std::fs::write(root.join("pdf.xr"), include_str!("../../xrack/ui/pdf.xr")).unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            "import { Pdf| } from \"pdf.xr\"; component App inherits Window {}",
            "PdfView",
        ),
        (
            "import { PdfView } from \"pdf.xr\"; component App inherits Window { viewer := PdfView { page-c| } }",
            "page-count",
        ),
        (
            "import { PdfView } from \"pdf.xr\"; component App inherits Window { viewer := PdfView { page-r| } }",
            "page-requested",
        ),
        (
            "import { PdfView } from \"pdf.xr\"; component App inherits Window { viewer := PdfView {} go := Button { clicked => { viewer.next-pa| } } }",
            "next-page",
        ),
        (
            "import { PdfMulti| } from \"pdf.xr\"; component App inherits Window {}",
            "PdfMultiPageView",
        ),
        (
            "import { PdfMultiPageView } from \"pdf.xr\"; component App inherits Window { viewer := PdfMultiPageView { viewport-c| } }",
            "viewport-changed",
        ),
        (
            r#"import { PdfMultiPageView } from "pdf.xr"; component App inherits Window { viewer := PdfMultiPageView { page-po| } }"#,
            "page-pointer",
        ),
        (
            r#"import { PdfMultiPageView } from "pdf.xr"; component App inherits Window { viewer := PdfMultiPageView {} go := Button { clicked => { viewer.set-til| } } }"#,
            "set-tile",
        ),
        (
            r#"import { PdfMultiPageView } from "pdf.xr"; component App inherits Window { viewer := PdfMultiPageView {} go := Button { clicked => { viewer.remove-til| } } }"#,
            "remove-tile",
        ),
        (
            r#"import { PdfMultiPageView } from "pdf.xr"; component App inherits Window { viewer := PdfMultiPageView {} go := Button { clicked => { viewer.set-selection-bo| } } }"#,
            "set-selection-box",
        ),
        (
            r#"import { PdfMultiPageView } from "pdf.xr"; component App inherits Window { viewer := PdfMultiPageView {} go := Button { clicked => { viewer.remove-selection-bo| } } }"#,
            "remove-selection-box",
        ),
        (
            r#"import { PdfMultiPageView } from "pdf.xr"; component App inherits Window { viewer := PdfMultiPageView {} go := Button { clicked => { viewer.clear-sele| } } }"#,
            "clear-selection",
        ),
    ] {
        let (before, after) = source.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{before}{after}"),
            0,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn animation_player_module_completes_clip_properties_and_controls() {
    let root = workspace_fixture("animation3d-module-completion");
    std::fs::write(
        root.join("animation_timeline.xr"),
        include_str!("../../xrack/ui/animation_timeline.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("animation3d.xr"),
        include_str!("../../xrack/ui/animation3d.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { AnimationPl| } from "animation3d.xr"; component App inherits Window {}"#,
            "AnimationPlayer3D",
        ),
        (
            r#"import { AnimationMar| } from "animation3d.xr"; component App inherits Window {}"#,
            "AnimationMarker3D",
        ),
        (
            r#"import { AnimationPlayer3D as Player } from "animation3d.xr"; component App inherits Window { Player { marker-r| } }"#,
            "marker-reached",
        ),
        (
            r#"import { AnimationPlayer3D as Player } from "animation3d.xr"; component App inherits Window { Player { marker-reached(mark) => { debug(mark.na|); } } }"#,
            "name",
        ),
        (
            r#"import { AnimationPlayer3D } from "animation3d.xr"; component App inherits Window { AnimationPlayer3D { auto-cl| } }"#,
            "auto-clock",
        ),
        (
            r#"import { AnimationPlayer3D } from "animation3d.xr"; component App inherits Window { player := AnimationPlayer3D {} property <string> active <- player.active-cl|; }"#,
            "active-clip",
        ),
        (
            r#"import { AnimationPlayer3D } from "animation3d.xr"; component App inherits Window { player := AnimationPlayer3D {} go := Button { clicked => { player.transition-t| } } }"#,
            "transition-to",
        ),
    ] {
        let (before, after) = source.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{before}{after}"),
            0,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { AnimationPlayer3D } from "animation3d.xr"; component App inherits Window { player := AnimationPlayer3D {} go := Button { clicked => { player.transition-to("Turn", |0.5); } } }"#;
    let (before, after) = source.split_once('|').unwrap();
    let help = completion::signature_help(
        &format!("{before}{after}"),
        (0, before.encode_utf16().count()),
        Some(&workspace),
    );
    assert_eq!(help["activeParameter"], 1, "{help}");
    assert!(
        help["signatures"][0]["label"]
            .as_str()
            .is_some_and(|label| label.contains("seconds: float")),
        "{help}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn surface_anchor_editor_completes_the_type_queries_and_fields() {
    for (source, expected) in [
        (
            "component App inherits Window { property <surfacean|> anchor; }",
            "surfaceanchor3d",
        ),
        (
            "component App inherits SceneView3D { out property <surfaceanchor3d> anchor <- self.surface-an|; }",
            "surface-anchor",
        ),
        (
            "component App inherits Window { in property <surfaceanchor3d> anchor; out property <point3d> tracked <- anchor.posi|; }",
            "position",
        ),
        (
            "component App inherits Window { out property <surfaceanchor3d> anchor <- Scene3D.resolve-surface-an|; }",
            "resolve-surface-anchor",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = r#"
        export component App inherits Window {
            in-out property <surfaceanchor3d> anchor;
            out property <surfaceanchor3d> tracked <- view.resolve-surface-anchor(root.anchor);
            out property <bool> available <- root.tracked.valid;
            view := SceneView3D {}
            button := Button { clicked => { root.anchor = view.surface-anchor(Point2D.new(4px, 3px)); } }
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.values().all(Vec::is_empty), "{diagnostics:?}");
}

#[test]
fn scene_measure_editor_supports_aliased_imports_and_distance_readouts() {
    const MODULE: &str = include_str!("../../xrack/ui/measure3d.xr");
    let uri = fixture_uri("measurement.xr");
    let module = fixture_uri("measure3d.xr");
    let workspace =
        completion::Workspace::new(&uri, [(module.as_str(), MODULE)].into_iter()).unwrap();
    let import = "import { SceneMeasure3D as Ruler } from \"measure3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { Ruler { hit-a| } }",
            "hit-at",
        ),
        (
            "component App inherits Window { Ruler { anchor-a| } }",
            "anchor-at",
        ),
        (
            "component App inherits Window { Ruler { source-m| } }",
            "source-model",
        ),
        (
            "component App inherits Window { Ruler { follow-s| } }",
            "follow-surfaces",
        ),
        (
            "component App inherits Window { ruler := Ruler {} out property <bool> available <- ruler.distance-v|; }",
            "distance-valid",
        ),
        (
            "component App inherits Window { ruler := Ruler {} out property <float> length <- ruler.total-dis|; }",
            "total-distance",
        ),
        (
            "component App inherits Window { ruler := Ruler {} out property <float> angle <- ruler.last-an|; }",
            "last-angle",
        ),
        (
            "component App inherits Window { ruler := Ruler {} btn := Button { clicked => { ruler.add-p| } } }",
            "add-point",
        ),
        (
            "component App inherits Window { ruler := Ruler {} btn := Button { clicked => { ruler.add-a| } } }",
            "add-anchor",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = format!("{import}component App inherits Window {{ Ru|ler {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &MODULE.replace("component SceneMeasure3D", "component |SceneMeasure3D"),
            "SceneMeasure3D"
        ),
    );
    let source = format!(
        "{import}component App inherits Window {{
        private property <scenemodel3d> world;
        view := SceneView3D {{ model <- Scene3D.combine(root.world, ruler.scene-model); }}
        ruler := Ruler {{
            follow-surfaces: true;
            source-model <- root.world;
            hit-at(point) => {{ view.hit(point) }}
            anchor-at(point) => {{ view.surface-anchor(point) }}
        }}
        out property <float> distance <- ruler.total-distance;
        out property <float> angle <- ruler.last-angle;
        out property <bool> available <- ruler.last-point-valid;
        start := Button {{ clicked => {{ ruler.add-point(Point3D.new(1, 2, 3)); }} }}
    }}"
    );
    let diagnostics = analysis::analyze(&uri, &source, Some(&workspace)).diagnostics;
    assert!(diagnostics.values().all(Vec::is_empty), "{diagnostics:?}");
    let builtin = complete_at(
        "component App inherits Window { SceneView3D { model <- Scene3D.measure-p|; } }",
    );
    assert!(
        builtin.iter().any(|item| item["label"] == "measure-path"),
        "{builtin:?}"
    );
    let builtin = complete_at(
        "component App inherits Window { out property <float> angle <- Vector3D.angle-b|; }",
    );
    assert!(
        builtin.iter().any(|item| item["label"] == "angle-between"),
        "{builtin:?}"
    );
}

#[test]
fn scene_minimap_editor_supports_aliased_imports_and_orthographic_view_settings() {
    const MODULE: &str = include_str!("../../xrack/ui/minimap3d.xr");
    let uri = fixture_uri("console.xr");
    let module = fixture_uri("minimap3d.xr");
    let workspace =
        completion::Workspace::new(&uri, [(module.as_str(), MODULE)].into_iter()).unwrap();
    let import = "import { SceneMinimap3D as SiteMap } from \"minimap3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { SiteMap { layer-ma| } }",
            "layer-mask",
        ),
        (
            "component App inherits Window { SiteMap { map-cl| } }",
            "map-clicked",
        ),
        (
            "component App inherits Window { map := SiteMap {} out property <point3d> at <- map.ground-a|; }",
            "ground-at",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = format!("{import}component App inherits Window {{ Site|Map {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &MODULE.replace("component SceneMinimap3D", "component |SceneMinimap3D"),
            "SceneMinimap3D"
        )
    );
    let settings = complete_at("component App inherits Window { SceneView3D { camera-ortho| } }");
    for expected in ["camera-orthographic-height", "camera-orthographic-zoom"] {
        assert!(
            settings.iter().any(|item| item["label"] == expected),
            "{settings:?}"
        );
    }
    let source = format!(
        "{import}component App inherits Window {{ map := SiteMap {{ heading: 42; map-clicked(position, hit) => {{}} }} }}"
    );
    assert!(
        analysis::analyze(&uri, &source, Some(&workspace))
            .diagnostics
            .values()
            .all(Vec::is_empty)
    );
}

#[test]
fn plane_drag_editor_completes_aliased_components_and_vector_operations() {
    const MODULE: &str = include_str!("../../xrack/ui/drag3d.xr");
    let uri = fixture_uri("drag_app.xr");
    let module = fixture_uri("drag3d.xr");
    let workspace =
        completion::Workspace::new(&uri, [(module.as_str(), MODULE)].into_iter()).unwrap();
    let import = "import { PlaneDrag3D as GroundDrag } from \"drag3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { GroundDrag { grid-st| } }",
            "grid-step",
        ),
        (
            "component App inherits Window { GroundDrag { ray-a| } }",
            "ray-at",
        ),
        (
            "component App inherits Window { GroundDrag { drag-ca| } }",
            "drag-canceled",
        ),
        (
            "component App inherits Window { drag := GroundDrag {} out property <point3d> at <- drag.pos|; }",
            "position",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = format!("{import}component App inherits Window {{ Ground|Drag {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &MODULE.replace("component PlaneDrag3D", "component |PlaneDrag3D"),
            "PlaneDrag3D"
        )
    );
    for name in ["dot", "cross", "normalized"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ property <vector3d> axis: Vector3D.{}|",
            &name[..2]
        ));
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
}

#[test]
fn axis_drag_completes_inherited_properties_and_callbacks_after_an_aliased_import() {
    const MODULE: &str = include_str!("../../xrack/ui/drag3d.xr");
    let uri = fixture_uri("axis_app.xr");
    let module = fixture_uri("drag3d.xr");
    let workspace =
        completion::Workspace::new(&uri, [(module.as_str(), MODULE)].into_iter()).unwrap();
    let import = "import { AxisDrag3D as RailDrag } from \"drag3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { RailDrag { max-of| } }",
            "max-offset",
        ),
        (
            "component App inherits Window { RailDrag { drag-end| } }",
            "drag-ended",
        ),
        (
            "component App inherits Window { drag := RailDrag {} out property <bool> moving <- drag.drag|; }",
            "dragging",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = format!("{import}component App inherits Window {{ Rai|lDrag {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &MODULE.replace("component AxisDrag3D", "component |AxisDrag3D"),
            "AxisDrag3D"
        )
    );
    let complete = format!(
        "{import}component App inherits Window {{
            view := SceneView3D {{}}
            RailDrag {{
                axis: Vector3D.new(1, 1, 0);
                min-offset: -0.5;
                max-offset: 2;
                ray-at(point) => {{ view.input-ray(point) }}
                drag-ended(position) => {{}}
            }}
        }}"
    );
    let checked = analysis::analyze(&uri, &complete, Some(&workspace));
    assert!(
        checked.diagnostics.values().all(Vec::is_empty),
        "{:?}",
        checked.diagnostics
    );
}

#[test]
fn rotation_drag_editor_resolves_the_orientation_and_degree_interface() {
    const MODULE: &str = include_str!("../../xrack/ui/drag3d.xr");
    let uri = fixture_uri("rotation_app.xr");
    let module = fixture_uri("drag3d.xr");
    let workspace =
        completion::Workspace::new(&uri, [(module.as_str(), MODULE)].into_iter()).unwrap();
    let import = "import { RotationDrag3D as Rotor } from \"drag3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { Rotor { angular-st| } }",
            "angular-step",
        ),
        (
            "component App inherits Window { Rotor { drag-end| } }",
            "drag-ended",
        ),
        (
            "component App inherits Window { spin := Rotor {} out property <quaternion3d> rot <- spin.orie|; }",
            "orientation",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }

    let source = format!("{import}component App inherits Window {{ Ro|tor {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &MODULE.replace("component RotationDrag3D", "component |RotationDrag3D"),
            "RotationDrag3D"
        )
    );
    let complete = format!(
        "{import}component App inherits Window {{
            view := SceneView3D {{}}
            in-out property <quaternion3d> saved: Quaternion3D.identity();
            Rotor {{
                target-orientation <- root.saved;
                angular-step: 15;
                ray-at(point) => {{ view.input-ray(point) }}
                drag-ended(orientation, degrees) => {{ root.saved = orientation; }}
            }}
        }}"
    );
    let checked = analysis::analyze(&uri, &complete, Some(&workspace));
    assert!(
        checked.diagnostics.values().all(Vec::is_empty),
        "{:?}",
        checked.diagnostics
    );
}

#[test]
fn scale_drag_editor_completes_the_scale_and_imported_mode_enum() {
    const MODULE: &str = include_str!("../../xrack/ui/drag3d.xr");
    let uri = fixture_uri("scale_app.xr");
    let module = fixture_uri("drag3d.xr");
    let workspace =
        completion::Workspace::new(&uri, [(module.as_str(), MODULE)].into_iter()).unwrap();
    let import = "import { ScaleDrag3D as Stretch, ScaleDragMode3D } from \"drag3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { Stretch { factor-st| } }",
            "factor-step",
        ),
        (
            "component App inherits Window { Stretch { mode: ScaleDragMode3D::|; } }",
            "Uniform",
        ),
        (
            "component App inherits Window { Stretch { mode: ScaleDragMode3D::|; } }",
            "X",
        ),
        (
            "component App inherits Window { grip := Stretch {} out property <vector3d> size <- grip.scale-v|; }",
            "scale-value",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = format!("{import}component App inherits Window {{ Stre|tch {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &MODULE.replace("component ScaleDrag3D", "component |ScaleDrag3D"),
            "ScaleDrag3D"
        )
    );

    let complete = format!(
        "{import}component App inherits Window {{
            view := SceneView3D {{}}
            in-out property <vector3d> saved: Vector3D.new(1, 1, 1);
            Stretch {{
                mode: ScaleDragMode3D::Y;
                target-scale <- root.saved;
                factor-step: 0.25;
                ray-at(point) => {{ view.input-ray(point) }}
                drag-ended(scale, factor) => {{ root.saved = scale; }}
            }}
        }}"
    );
    let checked = analysis::analyze(&uri, &complete, Some(&workspace));
    assert!(
        checked.diagnostics.values().all(Vec::is_empty),
        "{:?}",
        checked.diagnostics
    );
}

#[test]
fn touch_area_hit_test_completes_with_its_point2d_and_bool_result() {
    let items = complete_at("component App inherits Window { area := TouchArea { hit-te| } }");
    assert!(items.iter().any(|item| item["label"] == "hit-test"));
    let items = complete_at(
        "component App inherits Window { area := TouchArea { hit-test(point) => { point.| < 20px } } }",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "x" && item["detail"] == "length")
    );
    let uri = fixture_uri("hit_test.xr");
    let source = "component App inherits Window { area := TouchArea { hit-test(point) => { point.x < 20px } } }";
    assert!(analysis::analyze(&uri, source, None).diagnostics.is_empty());
    let bad = source.replace("point.x < 20px", "point.x");
    assert!(!analysis::analyze(&uri, &bad, None).diagnostics.is_empty());
}

#[test]
fn transform_gizmo_editor_resolves_nested_sdk_imports_and_pose_fields() {
    const GIZMO: &str = include_str!("../../xrack/ui/transform_gizmo3d.xr");
    const DRAG: &str = include_str!("../../xrack/ui/drag3d.xr");
    let uri = fixture_uri("gizmo_app.xr");
    let module = fixture_uri("transform_gizmo3d.xr");
    let drag = fixture_uri("drag3d.xr");
    let workspace = completion::Workspace::new(
        &uri,
        [(module.as_str(), GIZMO), (drag.as_str(), DRAG)].into_iter(),
    )
    .unwrap();
    let import = "import { TransformGizmo3D as Handles, TransformGizmoMode3D, GizmoPose3D } from \"transform_gizmo3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { Handles { angular-st| } }",
            "angular-step",
        ),
        (
            "component App inherits Window { Handles { screen-si| } }",
            "screen-size",
        ),
        (
            "component App inherits Window { Handles { plane-ha| } }",
            "plane-handles",
        ),
        (
            "component App inherits Window { Handles { units-per| } }",
            "units-per-pixel",
        ),
        (
            "component App inherits Window { Handles { mode: TransformGizmoMode3D::|; } }",
            "Rotate",
        ),
        (
            "component App inherits Window { Handles { hit-a| } }",
            "hit-at",
        ),
        (
            "component App inherits Window { tool := Handles {} out property <point3d> p <- tool.pose.pos|; }",
            "position",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{}{before}{after}", import.replace(", GizmoPose3D", "")),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = format!("{import}component App inherits Window {{ Han|dles {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &GIZMO.replace("component TransformGizmo3D", "component |TransformGizmo3D"),
            "TransformGizmo3D"
        )
    );
    let complete = format!(
        "{import}component App inherits Window {{
            in-out property <GizmoPose3D> saved;
            view := SceneView3D {{ model <- tool.scene; }}
            tool := Handles {{
                mode: TransformGizmoMode3D::Translate;
                plane-handles: true;
                target <- root.saved;
                screen-size: 64px;
                units-per-pixel <- view.input-world-units-per-pixel(tool.pose.position);
                ray-at(point) => {{ view.input-ray(point) }}
                hit-at(point) => {{ view.hit(point) }}
                drag-ended(pose) => {{ root.saved = pose; }}
            }}
        }}"
    );
    let checked = analysis::analyze(&uri, &complete, Some(&workspace));
    assert!(
        checked.diagnostics.values().all(Vec::is_empty),
        "{:?}",
        checked.diagnostics
    );
}

#[test]
fn scene_selection_editor_completes_operations_stable_references_and_handlers() {
    const MODULE: &str = include_str!("../../xrack/ui/drag3d.xr");
    let uri = fixture_uri("selection_app.xr");
    let module = fixture_uri("drag3d.xr");
    let workspace =
        completion::Workspace::new(&uri, [(module.as_str(), MODULE)].into_iter()).unwrap();
    let import =
        "import { SceneSelection3D as Selector, SelectionOperation3D } from \"drag3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { Selector { operation: SelectionOperation3D::|; } }",
            "Toggle",
        ),
        (
            "component App inherits Window { Selector { selection-com| } }",
            "selection-committed",
        ),
        (
            "component App inherits Window { select := Selector {} out property <[string]> current <- select.preview-se|; }",
            "preview-selection",
        ),
        (
            "component App inherits Window { SceneView3D { selected-n| } }",
            "selected-nodes",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = format!("{import}component App inherits Window {{ Sel|ector {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &MODULE.replace("component SceneSelection3D", "component |SceneSelection3D"),
            "SceneSelection3D"
        )
    );
    let complete = format!(
        "{import}component App inherits Window {{
            in-out property <[string]> chosen: [];
            view := SceneView3D {{ selected-nodes <- select.preview-selection; }}
            select := Selector {{
                selection <- root.chosen;
                operation: SelectionOperation3D::Add;
                pick-at(point) => {{ view.pick-node(point) }}
                pick-in(start, end) => {{ view.pick-nodes-in-rect(start, end) }}
                selection-committed(nodes) => {{ root.chosen = nodes; }}
            }}
        }}"
    );
    let checked = analysis::analyze(&uri, &complete, Some(&workspace));
    assert!(
        checked.diagnostics.values().all(Vec::is_empty),
        "{:?}",
        checked.diagnostics
    );
}

#[test]
fn group_transform_gizmo_completes_pose_lists_and_commit_handler() {
    const GIZMO: &str = include_str!("../../xrack/ui/transform_gizmo3d.xr");
    const DRAG: &str = include_str!("../../xrack/ui/drag3d.xr");
    let uri = fixture_uri("group_app.xr");
    let module = fixture_uri("transform_gizmo3d.xr");
    let drag = fixture_uri("drag3d.xr");
    let workspace = completion::Workspace::new(
        &uri,
        [(module.as_str(), GIZMO), (drag.as_str(), DRAG)].into_iter(),
    )
    .unwrap();
    let import = "import { GroupTransformGizmo3D as Group, GizmoGroupMember3D } from \"transform_gizmo3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { Group { memb| } }",
            "members",
        ),
        (
            "component App inherits Window { Group { plane-ha| } }",
            "plane-handles",
        ),
        (
            "component App inherits Window { Group { drag-end| } }",
            "drag-ended",
        ),
        (
            "component App inherits Window { tool := Group {} out property <point3d> p <- tool.preview-piv|; }",
            "preview-pivot",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = format!("{import}component App inherits Window {{ Gro|up {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &GIZMO.replace(
                "component GroupTransformGizmo3D",
                "component |GroupTransformGizmo3D"
            ),
            "GroupTransformGizmo3D",
        ),
    );
    let complete = format!(
        "{import}component App inherits Window {{
            in-out property <[GizmoGroupMember3D]> saved: [];
            view := SceneView3D {{ model <- tool.scene; }}
            tool := Group {{
                members <- root.saved;
                ray-at(point) => {{ view.input-ray(point) }}
                hit-at(point) => {{ view.hit(point) }}
                drag-ended(members, pivot, orientation) => {{ root.saved = members; }}
            }}
        }}"
    );
    let checked = analysis::analyze(&uri, &complete, Some(&workspace));
    assert!(
        checked.diagnostics.values().all(Vec::is_empty),
        "{:?}",
        checked.diagnostics
    );
}

#[test]
fn transform_history_editor_completes_commands_and_replay_state() {
    const GIZMO: &str = include_str!("../../xrack/ui/transform_gizmo3d.xr");
    const DRAG: &str = include_str!("../../xrack/ui/drag3d.xr");
    let uri = fixture_uri("history_app.xr");
    let module = fixture_uri("transform_gizmo3d.xr");
    let drag = fixture_uri("drag3d.xr");
    let workspace = completion::Workspace::new(
        &uri,
        [(module.as_str(), GIZMO), (drag.as_str(), DRAG)].into_iter(),
    )
    .unwrap();
    let import = "import { TransformHistory3D as History } from \"transform_gizmo3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { History { record-ed| } }",
            "record-edit",
        ),
        (
            "component App inherits Window { history := History {} out property <bool> ready <- history.can-re|; }",
            "can-redo",
        ),
        (
            "component App inherits Window { History { apply(state) => { state.piv| } } }",
            "pivot",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = format!("{import}component App inherits Window {{ Hist|ory {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &GIZMO.replace(
                "component TransformHistory3D",
                "component |TransformHistory3D"
            ),
            "TransformHistory3D",
        ),
    );
    let complete = format!(
        "{import}component App inherits Window {{
            history := History {{
                limit: 8;
                apply(state) => {{ Model.count(state.members) > 0 }}
            }}
            undo-button := Button {{ enabled <- history.can-undo; clicked => {{ history.undo(); }} }}
        }}"
    );
    let checked = analysis::analyze(&uri, &complete, Some(&workspace));
    assert!(
        checked.diagnostics.values().all(Vec::is_empty),
        "{:?}",
        checked.diagnostics
    );
}

#[test]
fn view_cube_editor_completes_orientation_requests_and_orbit_alignment() {
    const CAMERA: &str = include_str!("../../xrack/ui/camera3d.xr");
    let uri = fixture_uri("view_cube_app.xr");
    let module = fixture_uri("camera3d.xr");
    let workspace =
        completion::Workspace::new(&uri, [(module.as_str(), CAMERA)].into_iter()).unwrap();
    let import = "import { ViewCube3D as Cube, OrbitCameraController } from \"camera3d.xr\";\n";
    for (line, expected) in [
        (
            "component App inherits Window { Cube { view-req| } }",
            "view-requested",
        ),
        (
            "component App inherits Window { Cube { orie| } }",
            "orientation",
        ),
        (
            "component App inherits Window { camera := OrbitCameraController {} Cube { view-requested(orientation, direction) => { camera.align-| } } }",
            "align-view",
        ),
        (
            "component App inherits Window { camera := OrbitCameraController {} Cube { view-requested(orientation, direction) => { camera.animate-| } } }",
            "animate-view",
        ),
        (
            "component App inherits Window { camera := OrbitCameraController {} Button { clicked => { camera.frame-b| } } }",
            "frame-bounds",
        ),
        (
            "component App inherits Window { camera := OrbitCameraController {} out property <bool> moving <- camera.transiti|; }",
            "transitioning",
        ),
        (
            "component App inherits Window { OrbitCameraController { ortho| } }",
            "orthographic",
        ),
        (
            "component App inherits Window { OrbitCameraController { zoom-to-c| } }",
            "zoom-to-cursor",
        ),
        (
            "component App inherits Window { camera := OrbitCameraController {} Button { clicked => { camera.zoom-a| } } }",
            "zoom-at",
        ),
    ] {
        let (before, after) = line.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{import}{before}{after}"),
            1,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let source = format!("{import}component App inherits Window {{ Cu|be {{}} }}");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &module,
            &CAMERA.replace("component ViewCube3D", "component |ViewCube3D"),
            "ViewCube3D",
        ),
    );
    let complete = format!(
        "{import}component App inherits Window {{
            camera := OrbitCameraController {{ orthographic: true; zoom-to-cursor: true; }}
            Cube {{
                orientation <- camera.camera-orientation;
                view-requested(orientation, direction) => {{ camera.animate-view(orientation, 0.28); }}
            }}
            zoom-button := Button {{ clicked => {{ camera.zoom-at(Point2D.new(20px, 30px), 0.8); }} }}
        }}"
    );
    let checked = analysis::analyze(&uri, &complete, Some(&workspace));
    assert!(
        checked.diagnostics.values().all(Vec::is_empty),
        "{:?}",
        checked.diagnostics
    );
}

#[test]
fn animation_player_completes_named_clips_in_play_and_crossfade_calls() {
    let root = workspace_fixture("animation3d-clip-completion");
    std::fs::write(
        root.join("animation3d.xr"),
        include_str!("../../xrack/ui/animation3d.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("rig.gltf"),
        r#"{"asset":{"version":"2.0"},"animations":[{"name":"Slide"},{"name":"Turn"}]}"#,
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (binding, call, clip) in [
        (
            r#"source: @mesh-url("rig.gltf");"#,
            r#"player.play("Sl|");"#,
            "Slide",
        ),
        (
            r#"asset <- loader.asset;"#,
            r#"player.transition-to("Tu|", 0.5);"#,
            "Turn",
        ),
    ] {
        let source = format!(
            r#"import {{ AnimationPlayer3D as Player }} from "animation3d.xr";
            component App inherits Window {{
                loader := MeshLoader3D {{ source: "rig.gltf"; }}
                player := Player {{ {binding} }}
                go := Button {{ clicked => {{ {call} }} }}
            }}"#,
        );
        let cursor = source.find('|').unwrap();
        let text = source.replace('|', "");
        let (line, character) = analysis::Source::new(&text).coordinates(cursor);
        let items = completion::complete(&text, line, character, Some(&workspace));
        assert_eq!(items.len(), 1, "{call}: {items:?}");
        assert_eq!(items[0]["textEdit"]["newText"], clip);
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn charts3d_module_completes_imports_properties_and_methods() {
    let root = workspace_fixture("charts3d-module-completion");
    for (file, source) in [
        ("charts3d.xr", include_str!("../../xrack/ui/charts3d.xr")),
        ("camera3d.xr", include_str!("../../xrack/ui/camera3d.xr")),
    ] {
        std::fs::write(root.join(file), source).unwrap();
    }
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            "import { Surf| } from \"charts3d.xr\"; component App inherits Window {}",
            "Surface3D",
        ),
        (
            "import { Bars3D } from \"charts3d.xr\"; component App inherits Window { Bars3D { seri| } }",
            "series",
        ),
        (
            "import { Scatter3D } from \"charts3d.xr\"; component App inherits Window { chart := Scatter3D {} go := Button { clicked => { chart.reset-ca| } } }",
            "reset-camera",
        ),
        (
            "component App inherits Window { property <[int]> indices <- Scene3D.grid-ind|",
            "grid-indices",
        ),
    ] {
        let (before, after) = source.split_once('|').unwrap();
        let items = completion::complete(
            &format!("{before}{after}"),
            0,
            before.encode_utf16().count(),
            Some(&workspace),
        );
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn list_selection_api_completes_and_has_typed_signatures() {
    let items = complete_at(
        "component App inherits Window { list := GridView {} out property <int> count: list.selection-|",
    );
    assert!(items.iter().any(|item| item["label"] == "selection-count"));
    let items = complete_at(
        "component App inherits Window { list := GridView {} button := Button { clicked => { list.toggle-| } } }",
    );
    assert!(items.iter().any(|item| item["label"] == "toggle-row"));
    let line = "component App inherits Window { list := GridView {} out property <bool> found: list.is-row-selected(";
    let signature = completion::signature_help(line, (0, line.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "is-row-selected(row: int) -> bool"
    );
}

#[test]
fn tree_selection_api_completes_key_queries_and_commands() {
    let items = complete_at(
        "component App inherits Window { tree := TreeView {} out property <bool> can-clear: tree.|",
    );
    for expected in [
        "selection-count",
        "has-selection",
        "selected-keys",
        "is-key-selected",
        "is-row-selected",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{expected}"
        );
    }
    assert!(!items.iter().any(|item| item["label"] == "select-key"));

    let items = complete_at(
        "component App inherits Window { tree := TreeView {} Button { clicked => { tree.| } } }",
    );
    for expected in [
        "select-key",
        "select-keys",
        "select-row",
        "toggle-row",
        "select-all",
        "clear-selection",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{expected}"
        );
    }
    assert!(!items.iter().any(|item| item["label"] == "select-column"));

    let line = "component App inherits Window { tree := TreeView {} out property <bool> found: tree.is-key-selected(";
    let signature = completion::signature_help(line, (0, line.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "is-key-selected(key: int) -> bool"
    );
    let line = "component App inherits Window { tree := TreeView {} Button { clicked => { tree.select-keys(";
    let signature = completion::signature_help(line, (0, line.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "select-keys(keys: [int])"
    );
}

#[test]
fn keyed_list_selection_batch_completes_for_all_list_kinds() {
    for kind in ["ListView", "GridView", "StandardListView"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ view := {kind} {{ row-key-field: \"id\"; }} out property <[int]> saved: view.selected-|"
        ));
        assert!(
            items.iter().any(|item| item["label"] == "selected-keys"),
            "{kind}"
        );
        let line = format!(
            "component App inherits Window {{ view := {kind} {{ row-key-field: \"id\"; }} Button {{ clicked => {{ view.select-keys("
        );
        let signature = completion::signature_help(&line, (0, line.len()), None);
        assert_eq!(
            signature["signatures"][0]["label"], "select-keys(keys: [int])",
            "{kind}"
        );
    }
}

#[test]
fn keyed_tables_offer_stable_selection_and_navigation() {
    for kind in ["TableView", "StandardTableView"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ table := {kind} {{ row-key-field: \"id\"; }} out property <int> row: table.|"
        ));
        for property in ["selected-keys", "view-index-for-key", "current-column"] {
            assert!(
                items.iter().any(|item| item["label"] == property),
                "{kind} {property}"
            );
        }
        assert!(!items.iter().any(|item| item["label"] == "select-key"));
        let line = format!(
            "component App inherits Window {{ table := {kind} {{ row-key-field: \"id\"; }} Button {{ clicked => {{ table.position-view-at-key("
        );
        let signature = completion::signature_help(&line, (0, line.len()), None);
        assert_eq!(
            signature["signatures"][0]["label"],
            "position-view-at-key(key: int, alignment: ScrollAlignment)"
        );
    }
}

#[test]
fn radio_group_completes_read_only_focus_and_commands() {
    let read = complete_at(
        "component App inherits Window { options := RadioGroup {} out property <bool> active: options.| }",
    );
    assert!(
        read.iter()
            .any(|item| item["label"] == "has-focus" && item["detail"] == "read-only bool")
    );
    assert!(!read.iter().any(|item| item["label"] == "focus"));
    let binding = complete_at("component App inherits Window { options := RadioGroup { | } }");
    assert!(!binding.iter().any(|item| item["label"] == "has-focus"));
    let command = complete_at(
        "component App inherits Window { options := RadioGroup {} action := Button { clicked => { options.| } } }",
    );
    for name in ["focus", "clear-focus"] {
        assert!(command.iter().any(|item| item["label"] == name));
    }
    let line = "component App inherits Window { options := RadioGroup {} action := Button { clicked => { options.focus(";
    let signature = completion::signature_help(line, (0, line.len()), None);
    assert_eq!(signature["signatures"][0]["label"], "focus()");
}

#[test]
fn radio_group_completes_options_in_conditional_and_repeated_declarations() {
    for prefix in ["", "if true: ", "for option in 3: ", "option := "] {
        let options = complete_at(&format!(
            "component App inherits Window {{ RadioGroup {{ {prefix}| }} }}"
        ));
        assert!(options.iter().any(|item| item["label"] == "RadioButton"));
        assert!(!options.iter().any(|item| item["label"] == "Button"));
    }
}

#[test]
fn push_button_click_completes_in_callbacks_and_has_a_signature() {
    for kind in ["Button", "ToolButton", "RoundButton"] {
        let prefix = format!(
            "component App inherits Window {{ target := {kind} {{}} trigger := Button {{ clicked => {{ target."
        );
        let items = complete_at(&format!("{prefix}| }} }} }}"));
        for name in ["click", "animate-click", "toggle"] {
            assert!(items.iter().any(|item| item["label"] == name));
            let line = format!("{prefix}{name}(");
            let signature = completion::signature_help(&line, (0, line.len()), None);
            assert_eq!(signature["signatures"][0]["label"], format!("{name}()"));
        }
    }
    let value = complete_at(
        "component App inherits Window { target := Button {} out property <bool> result: target.| }",
    );
    assert!(!value.iter().any(|item| item["label"] == "click"));
    assert!(!value.iter().any(|item| item["label"] == "toggle"));
}

#[test]
fn button_appearance_flags_complete_for_controls_and_visual_states() {
    for kind in [
        "Button",
        "ToolButton",
        "RoundButton",
        "DelayButton",
        "DialogButton",
        "StandardButton",
    ] {
        let members = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ | }} }}"
        ));
        for name in ["primary", "flat"] {
            assert!(
                members
                    .iter()
                    .any(|item| item["label"] == name && item["detail"] == "bool"),
                "{kind}.{name}"
            );
        }
    }
    let state = complete_at(
        "component App inherits Window { Button { states [ normal when true: { fla| } ] } }",
    );
    assert!(state.iter().any(|item| item["label"] == "flat"));
}

#[test]
fn button_display_completes_members_and_enum_values() {
    for kind in ["Button", "ToolButton", "RoundButton", "DelayButton"] {
        let source = format!("component App inherits Window {{ {kind} {{ | }} }}");
        let members = complete_at(&source);
        for property in ["display", "spacing", "colorize-icon", "ButtonContent"] {
            assert!(
                members.iter().any(|item| item["label"] == property),
                "{kind}.{property}"
            );
        }
        let source =
            format!("component App inherits Window {{ {kind} {{ display: ButtonDisplay.| }} }}");
        let values = complete_at(&source);
        for value in [
            "icon-only",
            "text-only",
            "text-beside-icon",
            "text-under-icon",
        ] {
            assert!(
                values.iter().any(|item| item["label"] == value),
                "{kind}.{value}"
            );
        }
    }
}

#[test]
fn scene_viewport_options_have_viewport_specific_types() {
    for (prefix, name, ty) in [
        ("multisample-c", "multisample-count", "int"),
        ("supersam", "supersampling", "float"),
        ("progressive-a", "progressive-aa", "int"),
        ("temporal-a", "temporal-aa", "bool"),
        ("temporal-aa-m", "temporal-aa-mode", "string"),
        ("screen-space-refl", "screen-space-reflections", "bool"),
        ("ssr-clip", "ssr-clip-depth", "bool"),
        ("ssr-st", "ssr-steps", "int"),
        ("ssr-th", "ssr-thickness", "float"),
        (
            "screen-space-global",
            "screen-space-global-illumination",
            "bool",
        ),
        ("ssgi-ra", "ssgi-radius", "float"),
        ("ssgi-ra", "ssgi-rays", "int"),
        ("ssgi-indirect", "ssgi-indirect-light-enabled", "bool"),
        ("ssgi-simulated", "ssgi-simulated-bounce-enabled", "bool"),
        ("ssgi-simulated", "ssgi-simulated-bounce-factor", "float"),
        ("temporal-aa-s", "temporal-aa-strength", "float"),
        ("auto-c", "auto-camera", "bool"),
        ("texture-w", "texture-width", "int"),
        ("texture-h", "texture-height", "int"),
        ("render-sc", "render-scale", "float"),
        ("layer-ma", "layer-mask", "int"),
        ("cache-rend", "cache-rendering", "bool"),
        ("preload-m", "preload-model", "scenemodel3d"),
        ("lod-fa", "lod-fade-width", "length"),
        ("render-mo", "render-mode", "string"),
        ("render-form", "render-format", "string"),
        ("render-over", "render-overrides", "string"),
        ("render-extensio", "render-extensions", "[string]"),
        ("render-extensio", "render-extension-revision", "int"),
        ("imported-li", "imported-lights", "bool"),
        ("specular-", "specular-aa", "bool"),
        ("particle-t", "particle-time", "float"),
    ] {
        let members = complete_at(&format!(
            "component App inherits Window {{ SceneView3D {{ {prefix}| }} }}"
        ));
        let member = members
            .iter()
            .find(|item| item["label"] == name)
            .expect("typed SceneView3D property");
        assert_eq!(member["detail"], ty);
        let outside = complete_at(&format!(
            "component App inherits Window {{ Rectangle {{ {prefix}| }} }}"
        ));
        assert!(!outside.iter().any(|item| item["label"] == name));
    }
}

#[test]
fn scene_particle_binding_completes_a_user_defined_record_list() {
    let source = "struct Sparks { position: point3d, size: float, lifetime: float, color: color }
        component App inherits Window {
            property <[Sparks]> emitters;
            SceneView3D { particle-em| }
        }";
    let items = complete_at(source);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "particle-emitters")
    );
    let outside = complete_at("component App inherits Window { Rectangle { particle-em| } }");
    assert!(
        !outside
            .iter()
            .any(|item| item["label"] == "particle-emitters")
    );
}

#[test]
fn sprite_playback_values_complete_in_emitter_records() {
    let source = r#"struct Emitter {
            position: point3d, size: float, lifetime: float, color: color, sprite-playback: string,
        }
        component App inherits Window {
            property <[Emitter]> emitters <- [
                Emitter {
                    position: Point3D.new(0, 0, 0), size: 1, color: #fff, lifetime: 2,
                    sprite-playback: "ping-|",
                },
            ];
            SceneView3D { particle-emitters <- root.emitters; }
        }"#;
    let items = complete_at(source);
    assert!(items.iter().any(|item| item["label"] == "ping-pong"));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "ping-pong-reverse")
    );
}

#[test]
fn model_particle_fields_complete_in_typed_emitter_records() {
    let items = complete_at(
        r#"struct Emitter { particle-model: string, particle-angular-velocity: vector3d }
        component App inherits Window {
            property <Emitter> body: Emitter { particle-angular-v| };
        }"#,
    );
    assert!(
        items.iter().any(
            |item| item["label"] == "particle-angular-velocity" && item["detail"] == "vector3d"
        )
    );
}

#[test]
fn particle_reversed_life_completes_and_requires_a_boolean() {
    let source = r#"struct Emitter {
        position: point3d, color: color, size: float, lifetime: float, reversed: bool,
    }
    component Demo inherits Window {
        SceneView3D { particle-emitters: [Emitter { rev| }]; }
    }"#;
    let items = complete_at(source);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "reversed" && item["detail"] == "bool")
    );

    let bound = source.replace(
        "rev|",
        "position: Point3D.new(0,0,0), color: #ffffff, size: 1, lifetime: 1, reversed: true",
    );
    assert!(
        analysis::analyze(URI, &bound, None)
            .diagnostics
            .values()
            .all(Vec::is_empty)
    );
    let wrong = source
        .replace(
            "component Demo inherits Window {",
            "component Demo inherits Window { property <[Emitter]> rows: [];",
        )
        .replace("[Emitter { rev| }]", "root.rows")
        .replace("reversed: bool", "reversed: int");
    assert!(
        analysis::analyze(URI, &wrong, None)
            .diagnostics
            .values()
            .flatten()
            .any(|issue| issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("reversed") && message.contains("bool")))
    );
}

#[test]
fn particle_target_direction_fields_complete_and_validate() {
    let template = r#"struct Emitter {
        position: point3d, color: color, size: float, lifetime: float,
        velocity-mode: string, velocity-target-normalized: bool, velocity-target-magnitude: float,
    }
    component App inherits Window {
        SceneView3D { particle-emitters: [Emitter { FIELD }]; }
    }"#;
    let choices = complete_at(&template.replace("FIELD", "velocity-target-|"));
    for (name, ty) in [
        ("velocity-target-normalized", "bool"),
        ("velocity-target-magnitude", "float"),
    ] {
        assert!(
            choices
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty)
        );
    }
    let modes = complete_at(&template.replace("FIELD", r#"velocity-mode: "tar|""#));
    assert!(modes.iter().any(|item| item["label"] == "target"));
    let complete = template.replace(
        "FIELD",
        r#"
        position: Point3D.new(0, 0, 0), color: #ffffff, size: 1, lifetime: 2,
        velocity-mode: "target", velocity-target-normalized: false, velocity-target-magnitude: -2,
    "#,
    );
    assert!(
        analysis::analyze(URI, &complete, None)
            .diagnostics
            .values()
            .all(Vec::is_empty)
    );

    for (field, expected, incorrect) in [
        ("velocity-target-normalized", "bool", "string"),
        ("velocity-target-magnitude", "float", "bool"),
    ] {
        let invalid = template
            .replace("[Emitter { FIELD }]", "root.rows")
            .replace(
                "component App inherits Window {",
                "component App inherits Window { property <[Emitter]> rows: [];",
            )
            .replace(
                &format!("{field}: {expected}"),
                &format!("{field}: {incorrect}"),
            );
        let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
        assert!(
            diagnostics.values().flatten().any(|issue| issue["message"]
                .as_str()
                .is_some_and(|text| text.contains(field) && text.contains(expected))),
            "{diagnostics:?}"
        );
    }
}

#[test]
fn particle_lighting_flags_complete_as_booleans() {
    let items = complete_at(
        r#"struct Emitter {
            particle-casts-shadow: bool, particle-casts-reflections: bool, particle-receives-shadow: bool,
        }
        component App inherits Window {
            property <Emitter> body: Emitter { particle-casts-| };
        }"#,
    );
    for field in ["particle-casts-shadow", "particle-casts-reflections"] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == field && item["detail"] == "bool")
        );
    }
    let items = complete_at(
        r#"struct Emitter { particle-receives-shadow: bool }
        component App inherits Window {
            property <Emitter> body: Emitter { particle-receives-s| };
        }"#,
    );
    assert!(
        items.iter().any(|item| {
            item["label"] == "particle-receives-shadow" && item["detail"] == "bool"
        })
    );
    let items = complete_at(
        r#"struct Sprite { sprite: image, trail-segments: int, particle-casts-reflections: bool }
        component App inherits Window {
            property <Sprite> trail: Sprite { trail-segments: 8, particle-casts-ref| };
        }"#,
    );
    assert!(
        items.iter().any(|item| {
            item["label"] == "particle-casts-reflections" && item["detail"] == "bool"
        })
    );
}

#[test]
fn sprite_offsets_complete_and_require_local_size_fractions() {
    for field in ["sprite-offset-x", "sprite-offset-y"] {
        let source = format!(
            r#"struct Emitter {{ {field}: float }}
        component App inherits Window {{ property <Emitter> row: Emitter {{ sprite-off| }}; }}"#
        );
        assert!(
            complete_at(&source)
                .iter()
                .any(|item| item["label"] == field && item["detail"] == "float")
        );
    }
    let invalid = r#"struct Emitter {
        position: point3d, color: color, size: float, lifetime: float, sprite-offset-x: length,
    }
    component App inherits Window {
        property <[Emitter]> rows: [];
        SceneView3D { particle-emitters: root.rows; }
    }"#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("sprite-offset-x") && message.contains("float"))
    }));
}

#[test]
fn particle_light_lists_complete_and_validate_the_nested_schema() {
    let completions = complete_at(
        r#"
        struct Lamp { kind: string }
        struct Emitter { particle-lights: [Lamp] }
        component App inherits Window {
            SceneView3D { particle-emitters: [Emitter { particle-lights: [Lamp { kind: "sp|" }] }]; }
        }"#,
    );
    assert!(completions.iter().any(|item| item["label"] == "spot"));
    let completions = complete_at(
        r#"
        struct Lamp { kind: string }
        struct Emitter { particle-lights: [Lamp] }
        component App inherits Window { property <Emitter> source: Emitter { particle-lig| }; }
    "#,
    );
    assert!(
        completions
            .iter()
            .any(|item| item["label"] == "particle-lights"
                && item["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.contains("Lamp"))),
        "{completions:?}"
    );
    let invalid = r#"
        struct Lamp { kind: string }
        struct Emitter {
            position: point3d, color: color, size: float, lifetime: float,
            particle-lights: [Lamp],
        }
        component App inherits Window {
            property <[Emitter]> sources: [];
            SceneView3D { particle-emitters: root.sources; }
        }
    "#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|issue| issue["message"]
            .as_str()
            .is_some_and(|text| text.contains("3D particle-lights")
                && text.contains("float field named `x`")))
    );
}

#[test]
fn particle_trail_fields_complete_in_typed_emitter_records() {
    let items = complete_at(
        r#"struct Emitter {
            trail-segments: int, trail-duration: float, trail-end-scale: float,
        }
        component App inherits Window {
            property <Emitter> tail: Emitter { trail-seg| };
        }"#,
    );
    let segment = items.iter().find(|item| item["label"] == "trail-segments");
    let segment = segment.expect("typed segment count completion");
    assert_eq!(segment["detail"], "int");
}

#[test]
fn particle_attractor_shape_completes_and_checks_typed_records() {
    let source = r#"struct Field { affector-kind: string, attractor-shape: string }
    component Demo inherits Window {
        property <Field> field: Field { affector-kind: "attractor", attractor-shape: "cy|" };
    }"#;
    assert!(
        complete_at(source)
            .iter()
            .any(|item| item["label"] == "cylinder")
    );
    let mesh = source
        .replace("attractor-shape", "attractor-mesh")
        .replace("cy|", "primitive:rec|");
    assert!(
        complete_at(&mesh)
            .iter()
            .any(|item| item["label"] == "primitive:rectangle")
    );
    let invalid = r#"struct Field { affector-kind: string, attractor-extents: point3d }
    component Demo inherits Window {
        property <[Field]> fields: [];
        SceneView3D { particle-affectors: root.fields; }
    }"#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|text| text.contains("attractor-extents") && text.contains("vector3d"))
    }));
}

#[test]
fn scene_particle_shape_completes_and_resolves_root_and_exclusions() {
    let template = r#"struct Actor { id: string }
    struct Emitter { emitter-shape: string, emitter-scene-root: string, emitter-scene-exclude: [string] }
    component Demo inherits Window {
        property <[Actor]> objects: [Actor { id: "rig" }, Actor { id: "unrelated" }];
        SceneView3D {
            model: root.objects;
            particle-emitters: [Emitter { FIELD }];
        }
    }"#;
    let shape = template.replace("FIELD", "emitter-shape: \"sc|\"");
    assert!(
        complete_at(&shape)
            .iter()
            .any(|item| item["label"] == "scene")
    );
    for field in [
        "emitter-scene-root: \"ri|\"",
        "emitter-scene-exclude: [\"ri|\"]",
    ] {
        let source = template.replace("FIELD", field);
        let choices = complete_at(&source);
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0]["label"], "rig");
        let reference = source.replace("ri|", "ri|g");
        let definition = source
            .replace("ri|", "rig")
            .replace("id: \"rig\"", "id: \"|rig\"");
        assert_eq!(
            request_at("textDocument/definition", URI, &reference, None),
            location_at(URI, &definition, "rig"),
        );
    }
}

#[test]
fn model_blend_completes_modes_and_checks_scene_fields() {
    let source = r#"struct Actor { model-blend-mode: string, model-blend-order: string }
    component Demo inherits Window {
        property <Actor> actor: Actor { model-blend-mode: "tr|", model-blend-order: "activation" };
    }"#;
    assert!(
        complete_at(source)
            .iter()
            .any(|item| item["label"] == "transfer")
    );
    let sweep = source
        .replace("tr|", "transfer")
        .replace("\"activation\"", "\"act|\"");
    assert!(
        complete_at(&sweep)
            .iter()
            .any(|item| item["label"] == "activation")
    );
    let invalid = r#"struct Actor {
        id: string, mesh: string, x: float, y: float, z: float,
        scale-x: float, scale-y: float, scale-z: float,
        yaw: float, pitch: float, roll: float, color: color, model-blend-time: int,
    }
    component Demo inherits Window {
        property <[Actor]> rows: [];
        SceneView3D { model: root.rows; }
    }"#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|text| text.contains("model-blend-time") && text.contains("float"))
    }));
}

#[test]
fn model3d_attachment_completes_selectors_from_the_enclosing_asset() {
    let unrelated = complete_at("component Rig inherits SceneView3D { Node3D { par| } }");
    assert!(!unrelated.iter().any(|item| item["label"] == "parent-node"));
    let root = workspace_fixture("model3d-attachments");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = workspace.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (path, node) in [("panel.gltf", "Hinge"), ("other.gltf", "Hidden")] {
        let gltf = json!({
            "asset": {"version": "2.0"},
            "scenes": [{"nodes": [0]}],
            "nodes": [{"name": node}],
        });
        std::fs::write(root.join(path), gltf.to_string()).unwrap();
    }
    let template = r#"component Rig inherits SceneView3D {
        loader := MeshLoader3D { source: "panel.gltf"; }
        previous := Model3D { mesh: @mesh-url("other.gltf"); }
        panel := Model3D {
            mesh-asset <- loader.asset;
            CHILD { SELECTOR }
        }
    }"#;
    for kind in [
        "Node3D",
        "Model3D",
        "Item2D",
        "Camera3D",
        "Light3D",
        "ReflectionProbe3D",
        "ParticleSystem3D",
    ] {
        let source = template.replace("CHILD", kind);
        let properties = source.replace("SELECTOR", "par|");
        assert!(
            complete_at(&properties)
                .iter()
                .any(|item| item["label"] == "parent-node"),
            "{kind}"
        );
        for binding in [r#"parent-node: "Hi|";"#, r#"parent-node <- "Hi|";"#] {
            let marked = source.replace("SELECTOR", binding);
            let marker = marked.find('|').unwrap();
            let text = marked.replace('|', "");
            let (line, column) = analysis::Source::new(&text).coordinates(marker);
            let items = completion::complete(&text, line, column, Some(&workspace));
            assert!(
                items
                    .iter()
                    .any(|item| item["textEdit"]["newText"] == "Hinge")
                    && !items.iter().any(|item| item["label"] == "Hidden"),
                "{kind} {binding}: {items:?}",
            );
        }
    }
}

#[test]
fn completes_model3d_deformation_properties_and_asset_selectors() {
    let properties = complete_at("component App inherits SceneView3D { Model3D { | } }");
    for name in [
        "animation-layers",
        "animation-node-overrides",
        "skin-joints",
    ] {
        assert!(
            properties.iter().any(|item| item["label"] == name),
            "{name}"
        );
    }
    let root = workspace_fixture("model3d-deformation");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = workspace.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    std::fs::write(
        root.join("rig.gltf"),
        br#"{"asset":{"version":"2.0"},"scenes":[{"nodes":[0]}],"nodes":[{"name":"Hinge"}],"animations":[{"name":"Bend"}]}"#,
    )
    .unwrap();
    for (binding, expected) in [
        (r#"animation-layers <- [Layer { clip: "Be|" }];"#, "Bend"),
        (
            r#"animation-layers: [Layer { root-node: "Hi|" }];"#,
            "Hinge",
        ),
        (r#"animation-layers: [Layer { mode: "ad|" }];"#, "additive"),
        (
            r#"animation-node-overrides <- [Pose { node: "Hi|" }];"#,
            "Hinge",
        ),
    ] {
        let source = format!(
            r#"component App inherits SceneView3D {{
                property <string> asset: @mesh-url("rig.gltf");
                Model3D {{ mesh <- root.asset; {binding} }}
            }}"#,
        );
        let marker = source.find('|').unwrap();
        let source = source.replace('|', "");
        let (line, column) = analysis::Source::new(&source).coordinates(marker);
        let items = completion::complete(&source, line, column, Some(&workspace));
        assert!(
            items
                .iter()
                .any(|item| item["textEdit"]["newText"] == expected),
            "{binding}: {items:?}",
        );
    }
}

#[test]
fn declared_skin_joint_completes_and_jumps_within_its_own_viewport() {
    let source = r#"struct Joint { node: string }
    component Rig inherits SceneView3D {
        rig := Node3D {
            hinge := Node3D {}
            ribbon := Model3D { skin-joints <- [Joint { node: "rig/hi|" }]; }
        }
    }
    component Other inherits SceneView3D {
        rig := Node3D { hidden := Node3D {} }
    }"#;
    let items = complete_at(source);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["textEdit"]["newText"], "rig/hinge");
    assert_eq!(
        request_at(
            "textDocument/definition",
            URI,
            &source.replace("rig/hi|", "rig/hi|nge"),
            None,
        ),
        location_at(
            URI,
            &source
                .replace("rig/hi|", "rig/hinge")
                .replace("hinge :=", "|hinge :="),
            "hinge",
        ),
    );
}

#[test]
fn authored_skin_joint_names_complete_and_jump_to_unique_rows() {
    let source = r#"struct Joint { node: string }
    struct Actor { id: string, skin-joints: [Joint] }
    component Demo inherits Window {
        property <[Actor]> actors: [
            Actor { id: "hinge", skin-joints: [] },
            Actor { id: "hidden", skin-joints: [] },
            Actor { id: "hidden", skin-joints: [] },
            Actor { id: "skin", skin-joints: [Joint { node: "hi|" }] },
        ];
    }"#;
    let options = complete_at(source);
    assert_eq!(options.len(), 1, "{options:?}");
    assert_eq!(options[0]["label"], "hinge");
    let definition = source
        .replace("hi|", "hinge")
        .replace("id: \"hinge\"", "id: \"|hinge\"");
    assert_eq!(
        request_at(
            "textDocument/definition",
            URI,
            &source.replace("hi|", "hi|nge"),
            None
        ),
        location_at(URI, &definition, "hinge"),
    );
}

#[test]
fn node_scene_model_bindings_offer_typed_completions() {
    for kind in ["Node3D", "Model3D"] {
        let fragment = format!("component Rig inherits SceneView3D {{ {kind} {{ scene-mo| }} }}");
        let items = complete_at(&fragment);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == "scene-model" && item["detail"] == "scenemodel3d"),
            "{fragment}: {items:?}"
        );
    }
    let source = r#"
        component Cargo inherits SceneView3D { Model3D { mesh: "primitive:box"; } }
        export component App inherits Window {
            tray := Loader3D { Cargo {} }
            SceneView3D {
                Node3D { scene-model <- tray.scene-model; }
                Model3D { scene-model <- tray.scene-model; }
            }
        }
    "#;
    let valid = analysis::analyze(URI, source, None).diagnostics;
    assert!(valid.values().flatten().next().is_none(), "{valid:?}");
    let invalid = source.replace("scene-model <- tray.scene-model", "scene-model: true");
    let issues = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        issues.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("scenemodel3d"))
        }),
        "{issues:?}"
    );
}

#[test]
fn composed_scene_placement_signatures_describe_reusable_scenes() {
    let prefix = "component App inherits Window { property <scenemodel3d> scene: Scene3D.";
    for function in ["mount", "repeat", "repeat-rows"] {
        let call = format!("{prefix}{function}(");
        let help = completion::signature_help(&call, (0, call.len()), None);
        let signature = &help["signatures"][0];
        assert!(
            signature["documentation"]["value"]
                .as_str()
                .is_some_and(|doc| doc.contains("composed")),
            "{help:?}"
        );
        assert!(
            signature["label"]
                .as_str()
                .is_some_and(|label| label
                    .starts_with(&format!("Scene3D.{function}(fragment: scenemodel3d"))),
            "{help:?}"
        );
    }
    let source = r#"
        export component App inherits Window {
            private property <scenemodel3d> first;
            private property <scenemodel3d> second;
            private property <scenemodel3d> kit <- Scene3D.combine(root.first, root.second);
            out property <scenemodel3d> placed <- Scene3D.mount(root.kit, "rack", Point3D.new(0, 0, 0));
            SceneView3D { model <- root.placed; }
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.values().all(Vec::is_empty), "{diagnostics:?}");
}

#[test]
fn scene_attach_signatures_accept_live_child_scenes() {
    let prefix = "component App inherits Window { property <scenemodel3d> scene: Scene3D.";
    assert!(
        complete_at(&(prefix.to_owned() + "atta|"))
            .iter()
            .any(|item| item["label"] == "attach")
    );
    let call = prefix.to_owned() + "attach(";
    let help = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.attach(scene: scenemodel3d, parent: string, child: scenemodel3d, key: string, active?: bool) -> scenemodel3d"
    );
    assert!(
        help["signatures"][0]["documentation"]["value"]
            .as_str()
            .is_some_and(|doc| doc.contains("stable node references")),
        "{help:?}"
    );

    let source = r#"
        component Payload inherits SceneView3D { Model3D { mesh: "primitive:box"; } }
        export component App inherits Window {
            cargo := Loader3D { Payload {} }
            anchors := SceneView3D { rack := Node3D { socket := Node3D {} } }
            out property <scenemodel3d> scene <- Scene3D.attach(
                anchors.prepared-model(), "rack/socket", cargo.scene-model, "cargo", true);
        }
    "#;
    let valid = analysis::analyze(URI, source, None).diagnostics;
    assert!(valid.values().flatten().next().is_none(), "{valid:?}");
    let invalid = source.replace("cargo.scene-model", "false");
    assert!(
        analysis::analyze(URI, &invalid, None)
            .diagnostics
            .values()
            .flatten()
            .any(|issue| {
                issue["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("scenemodel3d"))
            })
    );
}

#[test]
fn model3d_render_controls_offer_typed_completions_and_diagnostics() {
    let fields = complete_at("component Room inherits SceneView3D { Model3D { | } }");
    for (name, ty) in [
        ("depth-bias", "float"),
        ("motion-vector-enabled", "bool"),
        ("motion-vector-scale", "float"),
    ] {
        assert!(
            fields
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty),
            "{name}"
        );
    }
    let source = r#"
        export component Room inherits Window {
            SceneView3D { Model3D {
                mesh: "primitive:box";
                depth-bias: -0.5;
                motion-vector-enabled: true;
                motion-vector-scale: 0.25;
            } }
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().next().is_none(),
        "{diagnostics:?}"
    );
    let invalid = source.replace("motion-vector-scale: 0.25", "motion-vector-scale: false");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("float"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn collision_debug_completes_and_named_shapes_expose_size_literals() {
    let fields = complete_at("component Room inherits SceneView3D { collision-deb| }");
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "collision-debug" && item["detail"] == "bool")
    );
    let source = r#"
    export component Demo inherits Window {
        property <vector3d> proxy-size: Vector3D.new(0.5, 2, 1);
        view := SceneView3D {
            collision-debug: true;
            barrier := Model3D {
                proxy := CollisionShape3D { size: Vector3D.new(0.5, 2, 1); }
            }
        }
    }"#;
    let valid = analysis::analyze(URI, source, None).diagnostics;
    assert!(valid.values().flatten().next().is_none(), "{valid:?}");
    let bad = source.replace("collision-debug: true", "collision-debug: 1");
    let invalid = analysis::analyze(URI, &bad, None).diagnostics;
    assert!(invalid.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("bool"))
    }));
    let selection = completion::scene_object_source(source, "Demo", Some("view"), "barrier/proxy")
        .expect("named collision shape");
    let fields = selection["fields"].as_array().expect("shape size fields");
    assert_eq!(fields.len(), 3);
    for (field, (name, value)) in
        fields
            .iter()
            .zip([("size-x", 0.5), ("size-y", 2.0), ("size-z", 1.0)])
    {
        assert_eq!(field["name"], name);
        assert_eq!(field["value"], value);
    }
    let offset = source.find("proxy :=").expect("collider declaration");
    let before = &source[..offset];
    let line = before.lines().count();
    let column = before
        .rsplit('\n')
        .next()
        .expect("declaration prefix")
        .chars()
        .count()
        + 1;
    let at_definition = completion::scene_object_source_at(source, line, column, "barrier/proxy")
        .expect("mounted collider definition");
    assert_eq!(at_definition["fields"], selection["fields"]);
    assert!(
        completion::scene_object_source_at(source, line, column + 1, "barrier/proxy").is_none()
    );
    let bound = source.replace("size: Vector3D.new(0.5, 2, 1);", "size <- root.proxy-size;");
    let selection = completion::scene_object_source(&bound, "Demo", Some("view"), "barrier/proxy")
        .expect("bound collision shape");
    assert_eq!(selection["fields"], serde_json::json!([]));
    assert_eq!(selection["bindings"], serde_json::json!(["size"]));
}

#[test]
fn spatial_colliders_complete_in_nodes_and_expose_prepared_scene_queries() {
    for kind in ["Node3D", "Model3D"] {
        let source = format!("component Room inherits SceneView3D {{ {kind} {{ Collis| }} }}");
        let fields = complete_at(&source);
        assert!(
            fields
                .iter()
                .any(|item| item["label"] == "CollisionShape3D"),
            "{fields:?}"
        );
        let settings = complete_at(&source.replace("Collis|", "coll|"));
        assert!(
            settings
                .iter()
                .any(|item| item["label"] == "collidable" && item["detail"] == "bool")
        );
    }
    let options = complete_at(
        r#"component Room inherits SceneView3D {
        wall := Model3D { CollisionShape3D { shape: "sp|here"; } }
    }"#,
    );
    assert!(options.iter().any(|item| item["label"] == "sphere"));
    let prefix = "component App inherits Window { view := SceneView3D {} property <scenemodel3d> scene: view.";
    let methods = complete_at(&(prefix.to_owned() + "prepa|"));
    assert!(methods.iter().any(|item| item["label"] == "prepared-model"));
    let call = prefix.to_owned() + "prepared-model(";
    let help = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "prepared-model() -> scenemodel3d"
    );

    let source = r#"
        export component App inherits Window {
            view := SceneView3D {
                Node3D { trigger: true; CollisionShape3D { shape: "sphere"; } }
                Model3D { collidable: true; CollisionShape3D {} }
            }
            out property <scenemodel3d> scene <- view.prepared-model();
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().next().is_none(),
        "{diagnostics:?}"
    );
    let invalid = source.replace("Model3D { collidable: true;", "Camera3D {");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|issue| {
            issue["message"].as_str().is_some_and(|message| {
                message.contains("CollisionShape3D") && message.contains("parent")
            })
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn declared_lightmaps_complete_typed_fields_and_bake_values() {
    let fields = complete_at("component Room inherits SceneView3D { Model3D { | } }");
    for (name, ty) in [
        ("lightmap", "image"),
        ("lightmap-mode", "string"),
        ("bake-role", "string"),
        ("lightmap-size", "int"),
        ("lightmap-texels-per-unit", "float"),
        ("lightmap-u", "float"),
        ("lightmap-v", "float"),
        ("lightmap-width", "float"),
        ("lightmap-height", "float"),
        ("lightmap-intensity", "float"),
    ] {
        assert!(
            fields
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty),
            "{name}"
        );
    }
    for (part, value) in [
        (r#"lightmap-mode: "mi|xed";"#, "mixed"),
        (r#"bake-role: "rece|iver";"#, "receiver"),
        (r#"bake-role: "con|tributor";"#, "contributor"),
    ] {
        let items = complete_at(&format!(
            "component Room inherits SceneView3D {{ Model3D {{ {part} }} }}"
        ));
        assert!(items.iter().any(|item| item["label"] == value), "{items:?}");
    }
    let source = r#"
        export component Room inherits Window {
            property <image> atlas;
            SceneView3D { Model3D {
                bake-role: "receiver"; lightmap-size: 24;
                lightmap <- root.atlas; lightmap-mode: "mixed"; lightmap-width: 0.25;
            } }
        }
    "#;
    assert!(
        analysis::analyze(URI, source, None)
            .diagnostics
            .values()
            .flatten()
            .next()
            .is_none()
    );
    let invalid = source.replace("lightmap-size: 24", "lightmap-size: true");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("int"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn declared_random_instances_complete_settings_and_check_count() {
    let props = complete_at("component Rig inherits SceneView3D { Model3D { random-inst| } }");
    assert!(
        props.iter().any(|item| item["label"] == "random-instances"),
        "{props:?}"
    );
    let source = r#"
        struct Scatter { count: int, color-model: string, grid-spacing: vector3d }
        export component Rig inherits Window {
            SceneView3D { Model3D { mesh: "primitive:box"; random-instances: Scatter {
                count: 4, color-model: "hsv", grid-spacing: Vector3D.new(1, 0, 0),
            }; } }
        }
    "#;
    let results = analysis::analyze(URI, source, None);
    assert!(
        results.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        results.diagnostics
    );
    let modes = complete_at(&source.replace(r#""hsv""#, r#""h|sv""#));
    for mode in ["hsv", "hsl"] {
        assert!(modes.iter().any(|item| item["label"] == mode), "{modes:?}");
    }
    let fields = complete_at(&source.replace("grid-spacing: Vector3D.new(1, 0, 0)", "grid-sp|"));
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "grid-spacing" && item["detail"] == "vector3d")
    );
    let invalid = source
        .replace("count: int", "count: bool")
        .replace("count: 4", "count: true");
    assert!(
        analysis::analyze(URI, &invalid, None)
            .diagnostics
            .values()
            .flatten()
            .any(|item| {
                item["message"].as_str().is_some_and(|message| {
                    message.contains("random-instances")
                        && message.contains("`count`")
                        && message.contains("int")
                })
            })
    );
}

#[test]
fn declared_instances_complete_prototypes_and_coordinate_roots() {
    let prototype = r#"component Rig inherits SceneView3D {
        rack := Node3D {
            prototype := Model3D { mesh: "primitive:box"; instance-template: true; }
            proxy := Model3D { mesh: "primitive:sphere"; instance-of: "rack/prototype"; }
        }
        copy := Model3D { instance-of: "rack/pro|"; }
    }"#;
    let root = r#"component Rig inherits SceneView3D {
        rack := Node3D { anchor := Node3D {} }
        copy := Model3D { instance-root <- "rack/an|"; }
    }"#;
    for (source, partial, full, name) in [
        (prototype, "rack/pro|", "rack/prototype", "prototype"),
        (root, "rack/an|", "rack/anchor", "anchor"),
    ] {
        let values = complete_at(source);
        assert_eq!(values.len(), 1, "{source}: {values:?}");
        assert_eq!(values[0]["textEdit"]["newText"], full);
        let reference =
            source.replace(partial, &format!("{partial}{}", &full[partial.len() - 1..]));
        let id = source
            .replace(partial, full)
            .replace(&format!("{name} :="), &format!("|{name} :="));
        assert_eq!(
            request_at("textDocument/definition", URI, &reference, None),
            location_at(URI, &id, name),
        );
    }
    let props = complete_at("component Rig inherits SceneView3D { Model3D { | } }");
    for (label, ty) in [
        ("instance-template", "bool"),
        ("instance-shadow-bounds-min", "vector3d"),
        ("instancing-lod-factor", "float"),
    ] {
        assert!(
            props
                .iter()
                .any(|item| item["label"] == label && item["detail"] == ty),
            "{label}"
        );
    }
    assert!(props.iter().any(|item| item["label"] == "instance-data"));
}

#[test]
fn declared_lod_references_complete_scoped_cameras_and_primary_models() {
    let camera = r#"component Rig inherits SceneView3D {
        rig := Node3D { eye := Camera3D {} }
        detail := Node3D { lod-camera <- "rig/ey|"; lod-switch: true; }
    }"#;
    let model = r#"component Rig inherits SceneView3D {
        rig := Node3D {
            trim := Model3D { mesh: "primitive:box"; }
            trim-far := Model3D { lod-of: "rig/trim"; lod-max-size: 32px; }
        }
        replacement := Model3D { lod-of: "rig/tr|"; }
    }"#;
    for (source, partial, full, declaration) in [
        (camera, "rig/ey|", "rig/eye", "eye"),
        (model, "rig/tr|", "rig/trim", "trim"),
    ] {
        let items = complete_at(source);
        assert_eq!(items.len(), 1, "{source}: {items:?}");
        assert_eq!(items[0]["textEdit"]["newText"], full);
        let reference =
            source.replace(partial, &format!("{partial}{}", &full[partial.len() - 1..]));
        let target = source
            .replace(partial, full)
            .replace(&format!("{declaration} :="), &format!("|{declaration} :="));
        assert_eq!(
            request_at("textDocument/definition", URI, &reference, None),
            location_at(URI, &target, declaration),
        );
    }
    for (kind, property, ty) in [
        ("Node3D", "lod-switch", "bool"),
        ("Model3D", "lod-max-size", "length"),
        ("Camera3D", "camera-lod-bias", "float"),
        ("Camera3D", "frustum-culling", "bool"),
    ] {
        let source = format!("component Rig inherits SceneView3D {{ {kind} {{ | }} }}");
        let items = complete_at(&source);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == property && item["detail"] == ty),
            "{items:?}"
        );
    }
}

#[test]
fn named_camera_frustum_culling_requires_a_boolean() {
    let source = "component View inherits SceneView3D { Camera3D { frustum-culling: false; } }";
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().next().is_none(),
        "{diagnostics:?}"
    );
    let wrong = analysis::analyze(URI, &source.replace("false", "12"), None).diagnostics;
    assert!(
        wrong.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("bool"))
        }),
        "{wrong:?}",
    );
}

#[test]
fn unified_scene_hit_completes_and_classifies_results() {
    let source = r#"export component App inherits Window {
        view := SceneView3D {}
        property <hit3d> sample <- view.hit-scene(Point2D.new(0px, 0px));
        out property <string> kind <- root.sample.hit-kind;
    }"#;
    let method = complete_at(&source.replace("hit-scene(Point2D.new(0px, 0px))", "hit-s|"));
    assert!(
        method.iter().any(|item| item["label"] == "hit-scene"
            && item["detail"]
                .as_str()
                .is_some_and(|detail| detail.ends_with("-> hit3d"))),
        "{method:?}",
    );
    let field = complete_at(&source.replace("sample.hit-kind", "sample.hit-k|"));
    assert!(
        field.iter().any(|item| item["label"] == "hit-kind"
            && item["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("string"))),
        "{field:?}",
    );
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().next().is_none(),
        "{diagnostics:?}"
    );
}

#[test]
fn scene_hit_lists_complete_for_screen_and_world_rays() {
    for (prefix, method, call) in [
        (
            "hit-scene-a",
            "hit-scene-all",
            "hit-scene-all(Point2D.new(0px, 0px))",
        ),
        (
            "ray-hit-scene-a",
            "ray-hit-scene-all",
            "ray-hit-scene-all(Point3D.new(0, 0, 5), Vector3D.new(0, 0, -1), 10)",
        ),
    ] {
        let source = format!(
            "export component App inherits Window {{ view := SceneView3D {{}}
               out property <[hit3d]> layers <- view.{call}; }}"
        );
        let incomplete = source.replace(call, &format!("{prefix}|"));
        let items = complete_at(&incomplete);
        assert!(
            items.iter().any(|item| item["label"] == method
                && item["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.ends_with("-> [hit3d]"))),
            "{items:?}"
        );
        let diagnostics = analysis::analyze(URI, &source, None).diagnostics;
        assert!(
            diagnostics.values().flatten().next().is_none(),
            "{diagnostics:?}"
        );
    }
}

#[test]
fn stable_instance_queries_complete_and_accept_references_from_both_pickers() {
    let source = r#"export component App inherits Window {
        view := SceneView3D {}
        property <point2d> pixel: Point2D.new(10px, 10px);
        out property <instance3d> target <- view.resolve-instance-reference(view.pick-instance-reference(root.pixel));
        out property <hit3d> hit <- view.hit-instance-reference(root.pixel,
            view.ray-pick-instance-reference(Point3D.new(0, 0, 5), Vector3D.new(0, 0, -1), 10));
    }"#;
    let options = complete_at(&source.replace(
        "view.resolve-instance-reference(view.pick-instance-reference(root.pixel))",
        "view.resolve-instance-|",
    ));
    assert!(
        options.iter().any(|item| {
            item["label"] == "resolve-instance-reference"
                && item["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.ends_with("-> instance3d"))
        }),
        "{options:?}"
    );
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().next().is_none(),
        "{diagnostics:?}"
    );
}

#[test]
fn stable_node_picking_completes_reference_properties_and_query_signatures() {
    let source = r#"export component Test inherits Window {
        view := SceneView3D { target := Model3D { mesh: "primitive:box"; } }
        property <point2d> pixel: Point2D.new(10px, 10px);
        out property <[hit3d]> result <- view.hit-node-subset(root.pixel, [target.node-reference]);
    }"#;
    let incomplete = source.replace(
        "hit-node-subset(root.pixel, [target.node-reference])",
        "hit-no|",
    );
    let options = complete_at(&incomplete);
    for name in ["hit-node", "hit-node-subset"] {
        assert!(
            options.iter().any(|item| item["label"] == name),
            "{options:?}"
        );
    }
    let property = complete_at(&source.replace("target.node-reference", "target.node-r|"));
    assert!(
        property.iter().any(|item| {
            item["label"] == "node-reference" && item["detail"] == "read-only string"
        }),
        "{property:?}"
    );
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().next().is_none(),
        "{diagnostics:?}"
    );
    let invalid = source.replace("[target.node-reference]", "[1]");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("string"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn viewport_mapping_methods_are_only_offered_for_cameras_and_their_subclasses() {
    let source = r#"
    component Lens inherits Camera3D {}
    export component Main inherits Window {
        SceneView3D {
            eye := Lens {}
            group := Node3D {}
        }
        out property <point3d> position <- eye.map-to-viewport(Point3D.new(0, 0, 0));
    }"#;
    let partial = source.replace("map-to-viewport(Point3D.new(0, 0, 0))", "map-|");
    let matches = complete_at(&partial);
    for name in ["map-to-viewport", "map-from-viewport"] {
        assert!(
            matches.iter().any(|item| {
                item["label"] == name
                    && item["detail"]
                        .as_str()
                        .is_some_and(|detail| detail.ends_with("-> point3d"))
            }),
            "{matches:?}"
        );
        assert!(
            !complete_at(&partial.replace("eye.map-|", "group.map-|"))
                .iter()
                .any(|item| item["label"] == name)
        );
    }
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().next().is_none(),
        "{diagnostics:?}"
    );
    let invalid = source.replace("eye.map-to-viewport", "group.map-to-viewport");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("requires a Camera3D"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn direct_model3d_completes_variants_camera_nodes_and_light_nodes() {
    let root = workspace_fixture("model3d-imported-overrides");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = workspace.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    std::fs::write(
        root.join("rig.gltf"),
        br#"{
            "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0,1]}],
            "nodes":[
                {"name":"RigLens","camera":0},
                {"name":"RigLamp","extensions":{"KHR_lights_punctual":{"light":0}}}
            ],
            "cameras":[{"type":"perspective","perspective":{"yfov":0.8,"znear":0.1}}],
            "extensions":{
                "KHR_lights_punctual":{"lights":[{"type":"point"}]},
                "KHR_materials_variants":{"variants":[{"name":"Copper"}]}
            }
        }"#,
    )
    .unwrap();
    for (mesh_binding, member, expected) in [
        (
            r#"mesh: @mesh-url("rig.gltf");"#,
            r#"material-variant <- "Cop|";"#,
            "Copper",
        ),
        (
            "mesh-asset <- provider.asset;",
            r#"imported-camera-overrides <- [Edit { node: "Rig|" }];"#,
            "RigLens",
        ),
        (
            r#"mesh: @mesh-url("rig.gltf");"#,
            r#"imported-light-overrides: [Edit { node: "Rig|" }];"#,
            "RigLamp",
        ),
    ] {
        let source = format!(
            r#"component App inherits Window {{
                provider := MeshLoader3D {{ source: "rig.gltf"; }}
                SceneView3D {{ Model3D {{ {mesh_binding} {member} }} }}
            }}"#,
        );
        let marker = source.find('|').unwrap();
        let text = source.replace('|', "");
        let (line, column) = analysis::Source::new(&text).coordinates(marker);
        let items = completion::complete(&text, line, column, Some(&workspace));
        assert_eq!(items.len(), 1, "{member}: {items:?}");
        assert_eq!(items[0]["textEdit"]["newText"], expected);
    }
    let choices = complete_at("component App inherits SceneView3D { Model3D { | } }");
    for key in [
        "material-variant",
        "imported-camera-overrides",
        "imported-light-overrides",
    ] {
        assert!(choices.iter().any(|item| item["label"] == key), "{key}");
    }
}

#[test]
fn declared_section_plane_completes_scene_placement_and_properties() {
    let items = complete_at("component Rig inherits SceneView3D { Node3D { SectionPl| } }");
    assert!(items.iter().any(|item| item["label"] == "SectionPlane3D"));
    let scopes =
        complete_at(r#"component Rig inherits SceneView3D { SectionPlane3D { scope: "pa|"; } }"#);
    assert!(
        scopes.iter().any(|item| item["label"] == "parent"),
        "{scopes:?}"
    );
    let items = complete_at("component Rig inherits SceneView3D { SectionPlane3D { | } }");
    for (name, ty) in [
        ("normal", "vector3d"),
        ("cap-color", "color"),
        ("scope", "string"),
        ("position", "point3d"),
        ("layers", "int"),
    ] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty),
            "{name}: {items:?}"
        );
    }
}

#[test]
fn path_followers_complete_properties_interpolations_and_scoped_references() {
    let items = complete_at("component Demo inherits SceneView3D { Path| }");
    for name in ["Path3D", "PathFollower3D"] {
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    let items = complete_at("component Demo inherits SceneView3D { PathFollower3D { | } }");
    for (name, ty) in [
        ("path", "string"),
        ("progress", "float"),
        ("path-up", "vector3d"),
    ] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty)
        );
    }
    let items =
        complete_at(r#"component Demo inherits SceneView3D { Path3D { interpolation: "cat|"; } }"#);
    assert!(
        items.iter().any(|item| item["label"] == "catmull-rom"),
        "{items:?}"
    );
    let source = r#"component Demo inherits SceneView3D {
        rail := Path3D {}
        bay := Node3D {
            rail := Path3D {}
            rail-mesh := Model3D {}
            runner := PathFollower3D { path: "ra|il"; }
        }
    }"#;
    let items = complete_at(source);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["textEdit"]["newText"], "rail");
    let expected = location_at(
        URI,
        &source
            .replace('|', "")
            .replace("            rail :=", "            |rail :="),
        "rail",
    );
    assert_eq!(
        request_at("textDocument/definition", URI, source, None),
        expected
    );
}

#[test]
fn path3d_sweep_completes_profiles_and_typed_geometry_properties() {
    let items =
        complete_at(r#"component Demo inherits SceneView3D { Path3D { sweep-profile: "tu|"; } }"#);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["textEdit"]["newText"], "tube");
    let items = complete_at("component Demo inherits SceneView3D { Path3D { | } }");
    for (name, ty) in [
        ("sweep-width", "float"),
        ("sweep-up", "vector3d"),
        ("sweep-sides", "int"),
        ("sweep-capped", "bool"),
        ("pickable", "bool"),
    ] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty),
            "{name}: {items:?}"
        );
    }
}

#[test]
fn reflected_capture_completes_only_planar_anchors() {
    let source = r#"component Demo inherits SceneView3D {
        mirror-surface := Model3D {}
        mirror-plane := PlanarReflection3D {}
        scene-captures: [Feed { name: "reflected", reflection-plane: "mi|rror-plane" }];
    }"#;
    let items = complete_at(source);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["textEdit"]["newText"], "mirror-plane");
    let expected = location_at(
        URI,
        &source
            .replace('|', "")
            .replace("mirror-plane :=", "|mirror-plane :="),
        "mirror-plane",
    );
    assert_eq!(
        request_at("textDocument/definition", URI, source, None),
        expected
    );
    let options = complete_at(
        "component Demo inherits SceneView3D { PlanarReflection3D { reflection-cl| } }",
    );
    assert!(
        options
            .iter()
            .any(|item| item["label"] == "reflection-clip-bias" && item["detail"] == "float")
    );
}

#[test]
fn decal_target_completes_and_navigates_to_receiving_models() {
    let source = r#"component Demo inherits SceneView3D {
        rack := Light3D {}
        ramp := Model3D {}
        mark := Decal3D { decal-target: "ra|mp"; }
    }"#;
    let targets = complete_at(source);
    assert_eq!(targets.len(), 1, "{targets:?}");
    assert_eq!(targets[0]["label"], "ramp");
    let expected = location_at(
        URI,
        &source.replace('|', "").replace("ramp :=", "|ramp :="),
        "ramp",
    );
    assert_eq!(
        request_at("textDocument/definition", URI, source, None),
        expected
    );
    let items = complete_at("component Demo inherits SceneView3D { Decal3D { | } }");
    for (name, ty) in [
        ("decal-target", "string"),
        ("normal-angle", "float"),
        ("size", "vector3d"),
    ] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty),
            "{name}: {items:?}"
        );
    }
}

#[test]
fn declared_fog_volume_completes_component_and_volume_settings() {
    let items = complete_at("component Rig inherits SceneView3D { FogVol| }");
    assert!(
        items.iter().any(|item| item["label"] == "FogVolume3D"),
        "{items:?}"
    );
    for source in [
        r#"component Rig inherits SceneView3D { FogVolume3D { fog-shape: "sp|here"; } }"#,
        r#"component Fog inherits FogVolume3D { fog-shape <- "sp|"#,
    ] {
        let items = complete_at(source);
        assert!(
            items
                .iter()
                .any(|item| item["textEdit"]["newText"] == "sphere"),
            "{source}: {items:?}"
        );
    }
    let items = complete_at("component Rig inherits SceneView3D { FogVolume3D { | } }");
    for (name, ty) in [
        ("size", "vector3d"),
        ("density", "float"),
        ("fog-height-enabled", "bool"),
        ("fog-noise-offset", "vector3d"),
    ] {
        let exists = items
            .iter()
            .any(|item| item["label"] == name && item["detail"] == ty);
        assert!(exists, "{name}: {items:?}");
    }
    assert!(!items.iter().any(|item| item["label"] == "parent-node"));
    let attached =
        complete_at("component Rig inherits SceneView3D { Model3D { FogVolume3D { par| } } }");
    assert!(attached.iter().any(|item| item["label"] == "parent-node"));
}

#[test]
fn reflection_probe3d_completes_capture_settings_on_direct_nodes() {
    for (source, expected) in [
        (
            r#"component Rig inherits SceneView3D {
            ReflectionProbe3D { refresh-mode: "first-f|rame"; }
        }"#,
            "first-frame",
        ),
        (
            r#"component Rig inherits SceneView3D { ReflectionProbe3D { time-slicing <- "indi|"#,
            "individual-faces",
        ),
        (
            r#"component Probe inherits ReflectionProbe3D { time-slicing: "all-|"; }"#,
            "all-faces-at-once",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items
                .iter()
                .any(|item| item["textEdit"]["newText"] == expected),
            "{items:?}"
        );
    }
    let properties =
        complete_at("component Rig inherits SceneView3D { ReflectionProbe3D { capture-| } }");
    assert!(
        properties
            .iter()
            .any(|item| item["label"] == "capture-revision" && item["detail"] == "int")
    );
}

#[test]
fn light3d_completes_lighting_settings_and_scoped_paths() {
    for (member, expected) in [
        (r#"kind: "sp|";"#, "spot"),
        (r#"shadow-filter <- "pcf1|";"#, "pcf16"),
        (r#"shadow-sampling: "blu|";"#, "blue-noise"),
        (r#"shadow-map-precision: "in|";"#, "inherit"),
        (r#"bake-mode: "ind|"#, "indirect"),
    ] {
        let source = format!("component Scene inherits SceneView3D {{ Light3D {{ {member} }} }}");
        let items = complete_at(&source);
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{source}: {items:?}"
        );
    }
    let properties = complete_at("component Scene inherits SceneView3D { Light3D { | } }");
    for (property, ty) in [
        ("scope", "string"),
        ("ambient-color", "color"),
        ("shadow-strength", "float"),
        ("shadow-map-size", "int"),
        ("shadow-lock-texels", "bool"),
        ("shadow-split-3", "float"),
        ("bake-mode", "string"),
    ] {
        assert!(
            properties
                .iter()
                .any(|item| item["label"] == property && item["detail"] == ty),
            "{property}"
        );
    }
    let source = r#"component Scene inherits Window {
        SceneView3D {
            rig := Node3D { ground := Model3D {} }
            Light3D { scope <- "rig/gr|"; }
        }
        SceneView3D { rig := Node3D { group := Node3D {} } }
    }"#;
    let items = complete_at(source);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["textEdit"]["newText"], "rig/ground");
    assert_eq!(
        request_at(
            "textDocument/definition",
            URI,
            &source.replace("gr|", "gr|ound"),
            None
        ),
        location_at(
            URI,
            &source
                .replace("gr|", "ground")
                .replace("ground :=", "|ground :="),
            "ground"
        ),
    );
}

#[test]
fn camera3d_lenses_complete_properties_and_string_values() {
    for (source, expected) in [
        (
            r#"component App inherits SceneView3D { Camera3D { camera-kind: "fr|ustum"; } }"#,
            "frustum",
        ),
        (
            r#"component App inherits SceneView3D { Camera3D { camera-fov-axis <- "hor|"#,
            "horizontal",
        ),
        (
            r#"component Lens inherits Camera3D { camera-clip-space: "open|"; }"#,
            "opengl",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items
                .iter()
                .any(|item| item["textEdit"]["newText"] == expected),
            "{source}: {items:?}"
        );
    }
    let properties = complete_at("component App inherits SceneView3D { Camera3D { | } }");
    for (property, ty) in [
        ("camera-kind", "string"),
        ("camera-reverse-depth", "bool"),
        ("orthographic-width", "float"),
        ("camera-clip-normal", "vector3d"),
    ] {
        assert!(
            properties
                .iter()
                .any(|item| item["label"] == property && item["detail"] == ty),
            "{property}"
        );
    }
    assert!(
        properties
            .iter()
            .any(|item| item["label"] == "camera-projection")
    );
    let unrelated = r#"component App inherits Window { property <string> camera-kind: "fr|"; }"#;
    assert!(complete_at(unrelated).is_empty());
}

#[test]
fn declared_look_at_resolves_paths_only_in_the_local_spatial_tree() {
    let source = r#"export component Demo inherits Window {
        SceneView3D {
            eye := Camera3D {
                look-at <- "|";
                inside := Node3D {}
            }
            rig := Model3D { beacon := Node3D {} }
            dup := Node3D { front := Node3D {} }
            dup := Node3D {}
        }
        SceneView3D { another := Node3D {} }
    }"#;
    let items = complete_at(source);
    assert_eq!(
        items
            .iter()
            .filter_map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        ["rig", "rig/beacon"],
    );
    assert_eq!(
        request_at(
            "textDocument/definition",
            URI,
            &source.replace("\"|\"", "\"rig/bea|con\""),
            None
        ),
        location_at(
            URI,
            &source
                .replace("\"|\"", "\"rig/beacon\"")
                .replace("beacon :=", "|beacon :="),
            "beacon"
        ),
    );
    let incomplete = "component A inherits SceneView3D { rig := Node3D {} Light3D { look-at: \"ri|";
    assert!(
        complete_at(incomplete)
            .iter()
            .any(|item| item["label"] == "rig")
    );
    let properties = complete_at("component A inherits SceneView3D { Camera3D { look| } }");
    assert!(
        properties
            .iter()
            .any(|item| item["label"] == "look-at" && item["detail"] == "string")
    );
    assert!(
        properties
            .iter()
            .any(|item| item["label"] == "look-at-up" && item["detail"] == "vector3d")
    );
    assert!(
        properties
            .iter()
            .any(|item| item["label"] == "look-at-point" && item["detail"] == "point3d")
    );
    let point = r#"export component Aim inherits Window {
        SceneView3D { Camera3D { look-at-point: Point3D.new(0, 0, 0); } }
    }"#;
    let diagnostics = analysis::analyze(URI, point, None).diagnostics;
    assert!(
        diagnostics.values().flatten().next().is_none(),
        "{diagnostics:?}"
    );
    let invalid = point.replace("Point3D.new", "Vector3D.new");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("point3d"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn look_at_references_complete_and_navigate_without_ambiguous_or_self_targets() {
    let source = r#"struct Actor { id: string, look-at: string }
    component Demo inherits Window {
        property <[Actor]> objects: [
            Actor { id: "lamp", look-at: "la|" },
            Actor { id: "landing", look-at: "" },
            Actor { id: "lane", look-at: "" },
            Actor { id: "lane", look-at: "" },
        ];
    }"#;
    let items = complete_at(source);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "landing");
    let definition = source
        .replace("la|", "landing")
        .replace("id: \"landing\"", "id: \"|landing\"");
    assert_eq!(
        request_at(
            "textDocument/definition",
            URI,
            &source.replace("la|", "la|nding"),
            None
        ),
        location_at(URI, &definition, "landing")
    );
}

#[test]
fn model_blend_node_references_complete_and_jump_in_their_scene() {
    let template = r#"struct Actor { id: string, model-blend-end-node: string, model-blend-activation-node: string }
    component Demo inherits Window {
        property <[Actor]> objects: [
            Actor { id: "landing", model-blend-end-node: "", model-blend-activation-node: "" },
            Actor { id: "lane", model-blend-end-node: "", model-blend-activation-node: "" },
            Actor { id: "lane", model-blend-end-node: "", model-blend-activation-node: "" },
            Actor { id: "model", FIELD: "la|" },
        ];
    }"#;
    for field in ["model-blend-end-node", "model-blend-activation-node"] {
        let source = template.replace("FIELD", field);
        let choices = complete_at(&source);
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0]["label"], "landing");
        let reference = source.replace("la|", "la|nding");
        let definition = source
            .replace("la|", "landing")
            .replace("id: \"landing\"", "id: \"|landing\"");
        assert_eq!(
            request_at("textDocument/definition", URI, &reference, None),
            location_at(URI, &definition, "landing")
        );
    }
}

#[test]
fn model3d_blend_properties_modes_and_sibling_references_complete() {
    let template = r#"
    component Rig inherits SceneView3D {
        rig := Node3D {
            landing := Node3D {}
            release-plane := Node3D {}
            fragment := Model3D {
                mesh: "primitive:box";
                model-blend-mode: "transfer";
                model-blend-order: "activation";
                model-blend-end-node: "landing";
                model-blend-activation-node: "release-plane";
                model-blend-origin: Point3D.new(0, 0, 0);
            }
        }
    }"#;
    let members = complete_at(
        &template
            .replace("model-blend-order: \"activation\";", "")
            .replace(
                "model-blend-origin: Point3D.new(0, 0, 0);",
                "model-blend-or|",
            ),
    );
    for (label, detail) in [
        ("model-blend-origin", "point3d"),
        ("model-blend-order", "string"),
        ("model-blend-orientation", "quaternion3d"),
    ] {
        assert!(
            members
                .iter()
                .any(|item| item["label"] == label && item["detail"] == detail),
            "{members:?}"
        );
    }
    for (value, partial, expected) in [
        ("transfer", "tr|", "transfer"),
        ("activation", "act|", "activation"),
        ("landing", "lan|", "landing"),
        ("landing", "rig/lan|", "rig/landing"),
        ("release-plane", "rel|", "release-plane"),
    ] {
        let source = template.replace(&format!("\"{value}\""), &format!("\"{partial}\""));
        let choices = complete_at(&source);
        assert!(
            choices.iter().any(|item| item["label"] == expected),
            "{choices:?}"
        );
    }
    for (reference, target) in [("\"la|nding\"", "landing"), ("\"rig/la|nding\"", "landing")] {
        assert_eq!(
            request_at(
                "textDocument/definition",
                URI,
                &template.replace("\"landing\"", reference),
                None,
            ),
            location_at(URI, &template.replace("landing :=", "|landing :="), target,),
        );
    }
    let diagnostics = analysis::analyze(URI, template, None).diagnostics;
    assert!(
        diagnostics.values().flatten().next().is_none(),
        "{diagnostics:?}"
    );
    let invalid = template.replace("Point3D.new(0, 0, 0)", "Vector3D.new(0, 0, 0)");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("point3d"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn particle_follow_completes_and_navigates_to_unique_source_emitter() {
    let source = r#"struct Emitter {
        position: point3d, color: color, size: float, lifetime: float,
        emitter-id: string, follow-emitter: string, follow-burst-at: string,
    }
    export component App inherits Window {
        SceneView3D {
            particle-emitters: [
                Emitter { emitter-id: "comet", follow-emitter: "" },
                Emitter { emitter-id: "conflicting", follow-emitter: "" },
                Emitter { emitter-id: "conflicting", follow-emitter: "" },
                Emitter { emitter-id: "companion", follow-emitter: "comet" },
                Emitter { emitter-id: "consumer", follow-emitter: "co|", follow-burst-at: "death" },
            ];
        }
    }"#;
    let items = complete_at(source);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["label"], "comet");
    assert_eq!(items[0]["textEdit"]["newText"], "comet");
    let death = source
        .replace("co|", "comet")
        .replace("\"death\"", "\"de|\"");
    assert!(
        complete_at(&death)
            .iter()
            .any(|item| item["label"] == "death")
    );
    let reference = source.replace("co|", "co|met");
    let target = reference
        .replace("emitter-id: \"comet\"", "emitter-id: \"|comet\"")
        .replace("co|met", "comet");
    assert_eq!(
        request_at("textDocument/definition", URI, &reference, None),
        location_at(URI, &target, "comet")
    );
}

#[test]
fn particle_trail_mapping_modes_complete_and_validate_length_units() {
    for (prefix, mode) in [("re", "relative"), ("abs", "absolute"), ("fi", "fill")] {
        let source = format!(
            r#"struct Emitter {{ trail-texcoord-mode: string }}
        component App inherits Window {{ property <Emitter> path: Emitter {{ trail-texcoord-mode: "{prefix}|"; }}; }}"#
        );
        assert!(
            complete_at(&source)
                .iter()
                .any(|item| item["label"] == mode)
        );
    }
    let source = r#"struct Emitter {
        position: point3d, color: color, size: float, lifetime: float, trail-length: length,
    }
    component App inherits Window {
        property <[Emitter]> rows: [];
        SceneView3D { particle-emitters: root.rows; }
    }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|text| text.contains("trail-length") && text.contains("float"))
    }));
    for (prefix, field) in [
        ("trail-length-delta-", "trail-length-delta-min"),
        ("trail-scale-m", "trail-scale-multiplier"),
        ("trail-alpha-", "trail-alpha-fade"),
    ] {
        let marked = format!(
            r#"struct Emitter {{ {field}: float }}
        component App inherits Window {{ property <Emitter> path: Emitter {{ {prefix}| }}; }}"#
        );
        assert!(
            complete_at(&marked)
                .iter()
                .any(|item| item["label"] == field && item["detail"] == "float")
        );
    }
    let invalid_spacing = source.replace("trail-length: length", "trail-length-delta-min: length");
    let diagnostics = analysis::analyze(URI, &invalid_spacing, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|text| text.contains("trail-length-delta-min") && text.contains("float"))
    }));
}

#[test]
fn particle_affectors_complete_list_and_typed_record_kinds() {
    let members = complete_at("component App inherits Window { SceneView3D { particle-af| } }");
    assert!(
        members
            .iter()
            .any(|item| item["label"] == "particle-affectors")
    );
    let outside = complete_at("component App inherits Window { Rectangle { particle-af| } }");
    assert!(
        !outside
            .iter()
            .any(|item| item["label"] == "particle-affectors")
    );
    let kinds = complete_at(
        r#"struct Field { affector-kind: string }
           component App inherits Window {
               property <Field> effect: Field { affector-kind: "point-|"; };
           }"#,
    );
    assert!(kinds.iter().any(|item| item["label"] == "point-rotator"));
}

#[test]
fn particle_wave_modes_complete_and_report_field_types() {
    for (field, prefix, expected) in [
        ("affector-kind", "wan", "wander"),
        ("affector-kind", "sca", "scale"),
        ("scale-mode", "abs", "abs-sine"),
        ("scale-easing", "ease-in-", "ease-in-out"),
    ] {
        let source = format!(
            "struct Field {{ {field}: string }} component App inherits Window {{
                property <Field> effect: Field {{ {field}: \"{prefix}|\"; }};
            }}"
        );
        assert!(
            complete_at(&source)
                .iter()
                .any(|item| item["label"] == expected)
        );
    }
    let source = r#"
        struct Field { affector-kind: string, global-pace: float }
        component App inherits Window {
            property <[Field]> fields: [];
            SceneView3D { particle-affectors <- root.fields; }
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|item| {
        item["message"]
            .as_str()
            .is_some_and(|text| text.contains("global-pace") && text.contains("vector3d"))
    }));
}

#[test]
fn particle_depth_sorting_completes_and_validates_depth_bias() {
    let modes = complete_at(
        r#"struct Emitter { particle-sort-mode: string }
        component App inherits Window {
            property <Emitter> row: Emitter { particle-sort-mode: "dist|"; };
        }
    "#,
    );
    assert!(modes.iter().any(|item| item["label"] == "distance"));
    let invalid = r#"struct Emitter {
            position: point3d, color: color, size: float, lifetime: float, depth-bias: color,
        }
        component App inherits Window {
            property <[Emitter]> rows: [];
            SceneView3D { particle-emitters: root.rows; }
        }
    "#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|text| text.contains("depth-bias") && text.contains("float"))
    }));
}

#[test]
fn soft_particles_complete_and_validate_depth_fade_distance() {
    let completions = complete_at(
        r#"struct Emitter { depth-fade-distance: float }
        component App inherits Window {
            property <Emitter> row: Emitter { depth-fade-| };
        }"#,
    );
    assert!(
        completions
            .iter()
            .any(|item| { item["label"] == "depth-fade-distance" && item["detail"] == "float" })
    );
    let invalid = r#"struct Emitter {
            position: point3d, color: color, size: float, lifetime: float,
            depth-fade-distance: length,
        }
        component App inherits Window {
            property <[Emitter]> rows: [];
            SceneView3D { particle-emitters: root.rows; }
        }"#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|text| text.contains("depth-fade-distance") && text.contains("float"))
    }));
}

#[test]
fn particle_fade_completes_effects_and_validates_color_channels() {
    let items = complete_at(
        r#"struct Emitter { fade-out-effect: string }
        component App inherits Window {
            property <Emitter> row: Emitter { fade-out-effect: "sc|"; };
        }
    "#,
    );
    assert!(items.iter().any(|item| item["label"] == "scale"));
    let fields = complete_at(
        r#"struct Variation { red: float, alpha: float }
        component App inherits Window {
            property <Variation> variance: Variation { al| };
        }
    "#,
    );
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "alpha" && item["detail"] == "float")
    );
    let invalid = r#"
        struct Spread { alpha: string }
        struct Emitter {
            position: point3d, color: color, size: float, lifetime: float, color-variation: Spread,
        }
        component App inherits Window {
            property <[Emitter]> rows: [];
            SceneView3D { particle-emitters: root.rows; }
        }
    "#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"].as_str().is_some_and(|text| {
            text.contains("color-variation") && text.contains("alpha") && text.contains("float")
        })
    }));
}

#[test]
fn particle_alignment_modes_complete_and_validate_world_target() {
    let items = complete_at(
        r#"struct Emitter { particle-align-mode: string }
        component App inherits Window {
            property <Emitter> row: Emitter { particle-align-mode: "start-v|"; };
        }
    "#,
    );
    assert!(items.iter().any(|item| item["label"] == "start-velocity"));
    let items = complete_at(
        r#"struct Emitter { particle-align-mode: string }
        component App inherits Window {
            property <Emitter> row: Emitter { particle-align-mode: "velo|"; };
        }
    "#,
    );
    assert!(items.iter().any(|item| item["label"] == "velocity"));
    let invalid = r#"
        struct Emitter {
            position: point3d, color: color, size: float, lifetime: float,
            particle-align-target: vector3d,
        }
        component App inherits Window {
            property <[Emitter]> rows: [];
            SceneView3D { particle-emitters: root.rows; }
        }
    "#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|text| text.contains("particle-align-target") && text.contains("point3d"))
    }));
}

#[test]
fn particle_candidate_limit_completes_and_requires_an_integer() {
    let source = r#"
        struct Emitter { position: point3d, color: color, size: float, lifetime: float, max-particles: int }
        component App inherits Window {
            SceneView3D {
                particle-emitters: [Emitter {
                    position: Point3D.new(0, 0, 0), color: #fff, size: 1, lifetime: 2,
                    max-particles: 32
                }];
            }
        }
    "#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let items = complete_at(&source.replace("max-particles: 32", "max-part|"));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "max-particles" && item["detail"] == "int")
    );
    let invalid = source.replace("max-particles: int", "max-particles: float");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("max-particles") && message.contains("int"))
    }));
}

#[test]
fn particle_birth_variations_complete_and_require_typed_fields() {
    let items = complete_at(
        r#"
        struct Emitter {
            lifetime-variation: float, size-variation: float, end-size-variation: float,
            particle-angular-velocity-variation: vector3d,
        }
        component App inherits Window {
            property <Emitter> sample: Emitter { particle-angular-velocity-var| };
        }
    "#,
    );
    assert!(items.iter().any(
        |item| item["label"] == "particle-angular-velocity-variation"
            && item["detail"] == "vector3d"
    ));
    let source = r#"
        struct Emitter {
            position: point3d, color: color, size: float, lifetime: float,
            lifetime-variation: string,
        }
        component App inherits Window {
            property <[Emitter]> rows: [];
            SceneView3D { particle-emitters <- root.rows; }
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"].as_str().is_some_and(|message| {
            message.contains("lifetime-variation") && message.contains("float")
        })
    }));
}

#[test]
fn particle_blend_values_complete_in_emitter_records() {
    let items = complete_at(
        r#"struct Emitter { particle-blend-mode: string }
           component App inherits Window {
               property <Emitter> effect: Emitter { particle-blend-mode: "mu|"; };
           }"#,
    );
    assert!(items.iter().any(|item| item["label"] == "multiply"));
}

#[test]
fn particle_shape_and_direction_complete_in_emitter_records() {
    for (field, prefix, expected) in [
        ("emitter-shape", "cy", "cylinder"),
        ("emitter-shape", "me", "mesh"),
        ("velocity-mode", "ta", "target"),
        ("velocity-mode", "norm", "normalized-vector"),
        ("velocity-mode", "sur", "surface-normal"),
        ("velocity-mode", "surface-r", "surface-reflected"),
    ] {
        let source = format!(
            "struct Emitter {{ {field}: string }} component App inherits Window {{
                property <Emitter> effect: Emitter {{ {field}: \"{prefix}|\"; }};
            }}"
        );
        assert!(
            complete_at(&source)
                .iter()
                .any(|item| item["label"] == expected)
        );
    }
}

#[test]
fn surface_follow_modes_explain_the_inherited_direction() {
    let items = complete_at(
        r#"struct Emitter { follow-emitter: string, velocity-mode: string }
        component App inherits Window {
            property <Emitter> child: Emitter { follow-emitter: "source", velocity-mode: "surface-|"; };
        }"#,
    );
    for (label, description) in [
        ("surface-normal", "source particle's normal"),
        ("surface-reflected", "source birth direction"),
    ] {
        assert!(items.iter().any(|item| {
            item["label"] == label
                && item["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.contains(description))
        }));
    }
}

#[test]
fn lightmap_modes_complete_in_model_records() {
    let source = r#"struct Object { lightmap: image, lightmap-mode: string }
        component App inherits Window {
            property <Object> item: Object { lightmap-mode: "ind|"; };
        }"#;
    let items = complete_at(source);
    assert!(items.iter().any(|item| item["label"] == "indirect"));
    let mixed = complete_at(&source.replace("ind|", "mix|"));
    assert!(mixed.iter().any(|item| item["label"] == "mixed"));
}

#[test]
fn light_bake_modes_complete_in_light_records() {
    let source = r#"
        struct Lamp { bake-mode: string }
        component App inherits Window {
            SceneView3D { lights <- [Lamp { bake-mode: "|" }]; }
        }
    "#;
    let items = complete_at(source);
    for mode in ["all", "indirect", "disabled"] {
        assert!(items.iter().any(|item| item["label"] == mode), "{items:?}");
    }
    assert!(
        complete_at(&source.replace("bake-mode: \"|\"", "bake-m|"))
            .iter()
            .any(|item| item["label"] == "bake-mode" && item["detail"] == "string")
    );
}

#[test]
fn lightmap_roles_complete_in_model_records() {
    let source = r#"
        struct Object { bake-role: string }
        component App inherits Window {
            SceneView3D { model <- [Object { bake-role: "|" }]; }
        }
    "#;
    let items = complete_at(source);
    for role in ["auto", "receiver", "contributor", "excluded"] {
        assert!(items.iter().any(|item| item["label"] == role), "{items:?}");
    }
    assert!(
        complete_at(&source.replace("bake-role: \"|\"", "bake-r|"))
            .iter()
            .any(|item| item["label"] == "bake-role" && item["detail"] == "string")
    );
}

#[test]
fn lightmap_resolution_fields_complete_with_their_numeric_types() {
    let items = complete_at(
        r#"
        struct Actor { lightmap-size: int, lightmap-texels-per-unit: float }
        component App inherits Window {
            SceneView3D { model: [Actor { lightmap-| }]; }
        }
        "#,
    );
    for (name, ty) in [
        ("lightmap-size", "int"),
        ("lightmap-texels-per-unit", "float"),
    ] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty),
            "{items:?}"
        );
    }
}

#[test]
fn bake_quality_properties_complete_in_scene_viewports() {
    let items = complete_at("component App inherits Window { SceneView3D { bake-| } }");
    let outside = complete_at("component App inherits Window { Rectangle { bake-| } }");
    for property in ["bake-denoise-passes", "bake-indirect-factor"] {
        assert!(
            items.iter().any(|item| item["label"] == property),
            "{items:?}"
        );
        assert!(!outside.iter().any(|item| item["label"] == property));
    }
}

#[test]
fn viewport_modes_complete_in_scene_viewport_string_values() {
    for (property, prefix, value) in [
        ("temporal-aa-mode", "motion-", "motion-vectors"),
        ("render-mode", "inl", "inline"),
        ("render-mode", "off", "offscreen"),
        ("render-mode", "und", "underlay"),
        ("render-mode", "ove", "overlay"),
        ("render-format", "rgba1", "rgba16f"),
        ("render-format", "rgba3", "rgba32f"),
        ("render-overrides", "dis", "disable-internal-passes"),
        ("render-overrides", "no", "none"),
    ] {
        let source = |kind| {
            format!("component App inherits Window {{ {kind} {{ {property} <- \"{prefix}|\"; }} }}")
        };
        let items = complete_at(&source("SceneView3D"));
        assert!(items.iter().any(|item| item["label"] == value), "{items:?}");
        let outside = complete_at(&source("Rectangle"));
        assert!(!outside.iter().any(|item| item["label"] == value));
    }
}

#[test]
fn reflection_probe_refresh_modes_complete_inside_record_values() {
    let source = "struct Probe { refresh-mode: string } component App inherits Window {
        property <Probe> probe: Probe { refresh-mode: \"first-f|\" };
    }";
    let items = complete_at(source);
    assert!(items.iter().any(|item| {
        item["label"] == "first-frame"
            && item["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("capture-revision"))
    }));
    let prefix = source.replace("first-f|", "on-ch|");
    assert!(
        complete_at(&prefix)
            .iter()
            .any(|item| item["label"] == "on-change")
    );
}

#[test]
fn reflection_probe_time_slicing_completes_inside_probe_records() {
    let source = "struct Probe { time-slicing: string } component App inherits Window {
        property <Probe> probe: Probe { time-slicing: \"indiv|\" };
    }";
    assert!(
        complete_at(source)
            .iter()
            .any(|item| item["label"] == "individual-faces")
    );
    assert!(
        complete_at(&source.replace("indiv|", "all-f|"))
            .iter()
            .any(|item| {
                item["label"] == "all-faces-at-once"
                    && item["detail"]
                        .as_str()
                        .is_some_and(|detail| detail.contains("each complete roughness mip"))
            })
    );
}

#[test]
fn transform3d_completes_namespace_fields_and_world_transform() {
    let funcs = complete_at(
        "component App inherits Window { property <transform3d> local <- Transform3D.from-| }",
    );
    for name in ["from-basis", "from-trs"] {
        assert!(funcs.iter().any(|item| item["label"] == name), "{funcs:?}");
    }
    let fields = complete_at(
        "component App inherits Window { property <transform3d> stored; out property <vector3d> axis <- root.stored.basis-| }",
    );
    assert!(
        fields.iter().any(|item| item["label"] == "basis-x"),
        "{fields:?}"
    );
    let world = complete_at(
        "component App inherits Window { SceneView3D { marker := Model3D {} } out property <transform3d> pose <- marker.world-tr| }",
    );
    assert!(
        world
            .iter()
            .any(|item| item["label"] == "world-transform"
                && item["detail"] == "read-only transform3d"),
        "{world:?}"
    );
    let local = r#"component App inherits Window {
        property <transform3d> affine <- Transform3D.from-trs(
            Point3D.new(2, 0, 0), Quaternion3D.identity(), Vector3D.new(1, -2, 1));
        out property <point3d> origin <- root.affine.origin;
    }"#;
    assert!(analysis::analyze(URI, local, None).diagnostics.is_empty());
}

#[test]
fn spatial_coordinate_methods_complete_and_show_optional_fallbacks() {
    let source = "component Marker inherits Model3D {} component Demo inherits Window { \
        SceneView3D { node := Marker {} } \
        out property <point3d> result <- node.map-pos| }";
    let items = complete_at(source);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "map-position-to-world")
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "map-position-from-world")
    );
    let nonspatial = source.replace("inherits Model3D", "inherits Rectangle");
    assert!(
        complete_at(&nonspatial)
            .iter()
            .all(|item| item["label"] != "map-position-to-world")
    );

    let prefix = source.replace("map-pos| }", "map-position-to-world(Point3D.new(0, 0, 0), ");
    let result = completion::signature_help(&prefix, (0, prefix.len()), None);
    assert_eq!(
        result["signatures"][0]["label"],
        "map-position-to-world(point: point3d, fallback?: point3d) -> point3d"
    );
    assert_eq!(result["activeParameter"], 1);
    let call = source.replace("map-pos|", "map-position-to-world(Point3D.new(0, 0, 0));");
    assert!(analysis::analyze(URI, &call, None).diagnostics.is_empty());
    let invalid = call.replace("Point3D.new", "Vector3D.new");
    assert!(
        analysis::analyze(URI, &invalid, None)
            .diagnostics
            .values()
            .flatten()
            .any(|item| {
                item["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("point3d"))
            })
    );
}

#[test]
fn spatial_bounds_complete_as_read_only_on_model_and_branch_references() {
    let source = r#"
        component Tile inherits Model3D { mesh: "primitive:box"; }
        export component Demo inherits Window {
            out property <bounds3d> local <- tile.bounds;
            out property <bounds3d> world <- branch.world-bounds;
            SceneView3D { branch := Node3D { tile := Tile {} } }
        }
    "#;
    let analysis = analysis::analyze(URI, source, None);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    for (from, prefix, property) in [
        ("tile.bounds", "tile.bou|", "bounds"),
        ("branch.world-bounds", "branch.world-bou|", "world-bounds"),
    ] {
        let items = complete_at(&source.replace(from, prefix));
        assert!(
            items.iter().any(|item| {
                item["label"] == property && item["detail"] == "read-only bounds3d"
            }),
            "{items:?}"
        );
    }
    let items = complete_at(&source.replace("tile.bounds", "branch.bou|"));
    assert!(items.iter().all(|item| item["label"] != "bounds"));
    let items =
        complete_at("component Demo inherits Window { SceneView3D { Model3D { world-bou| } } }");
    assert!(items.iter().all(|item| item["label"] != "world-bounds"));
}

#[test]
fn spatial_pose_properties_complete_only_for_node_references() {
    let spatial = r#"
        component Demo inherits Window {
            out property <point3d> observed <- marker.world-po|;
            SceneView3D { marker := Node3D {} }
        }
    "#;
    let items = complete_at(spatial);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "world-position" && item["detail"] == "read-only point3d"),
        "{items:?}"
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "world-pose-ready" && item["detail"] == "read-only bool"),
        "{items:?}"
    );
    let direction = complete_at(&spatial.replace("world-po|", "forw|"));
    assert!(
        direction
            .iter()
            .any(|item| item["label"] == "forward" && item["detail"] == "read-only vector3d")
    );
    let binding =
        complete_at("component Demo inherits Window { SceneView3D { Node3D { world-po| } } }");
    assert!(binding.iter().all(|item| item["label"] != "world-position"));
    let nonspatial = complete_at(&spatial.replace(
        "SceneView3D { marker := Node3D {} }",
        "marker := Rectangle {}",
    ));
    assert!(
        nonspatial
            .iter()
            .all(|item| item["label"] != "world-position")
    );

    let local = format!(
        "component Marker inherits Model3D {{}}\n{}",
        spatial.replace("marker := Node3D", "marker := Marker")
    );
    assert!(
        complete_at(&local)
            .iter()
            .any(|item| item["label"] == "world-position")
    );
    let uri = fixture_uri("poses/main.xr");
    let marker = fixture_uri("poses/marker.xr");
    let helper = fixture_uri("poses/base.xr");
    let imported = format!(
        "import {{ Marker }} from \"marker.xr\";\n{}",
        spatial.replace("marker := Node3D", "marker := Marker")
    );
    let workspace = completion::Workspace::new(
        &uri,
        [
            (
                marker.as_str(),
                "import { Base } from \"base.xr\"; export component Marker inherits Base {}",
            ),
            (helper.as_str(), "export component Base inherits Model3D {}"),
        ]
        .into_iter(),
    )
    .unwrap();
    assert!(
        complete_in(&imported, Some(&workspace))
            .iter()
            .any(|item| item["label"] == "world-position" && item["detail"] == "read-only point3d")
    );
}

#[test]
fn punctual_falloff_completes_for_spatial_and_record_lights() {
    let spatial = "component App inherits Window { SceneView3D { Light3D { FIELD| } } }";
    let record = r#"
        struct Lamp { constant-fade: float, linear-fade: float, quadratic-fade: float }
        component App inherits Window {
            SceneView3D { lights: [Lamp { FIELD| }]; }
        }
    "#;
    let imported = r#"
        struct Lamp { node: string, constant-fade: float, linear-fade: float, quadratic-fade: float }
        component App inherits Window {
            SceneView3D { Model3D { imported-light-overrides: [Lamp { FIELD| }]; } }
        }
    "#;
    for source in [spatial, record, imported] {
        for (prefix, field) in [
            ("constant-f", "constant-fade"),
            ("linear-f", "linear-fade"),
            ("quadratic-f", "quadratic-fade"),
        ] {
            let items = complete_at(&source.replace("FIELD", prefix));
            assert!(
                items
                    .iter()
                    .any(|item| item["label"] == field && item["detail"] == "float"),
                "{source}: {items:?}"
            );
        }
    }
}

#[test]
fn shadow_filter_completes_in_scene_light_records() {
    let source = r#"
        struct Lamp { ambient-color: color, shadow-filter: string, shadow-sampling: string, shadow-radius: float, shadow-strength: float, shadow-world-radius: float }
        component App inherits Window {
            SceneView3D { lights <- [Lamp { shadow-filter: "pcf|" }]; }
        }
    "#;
    let items = complete_at(source);
    for name in ["pcf4", "pcf8", "pcf16", "pcf32", "pcf64"] {
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    let ambient = complete_at(&source.replace("shadow-filter: \"pcf|\"", "ambient-c|"));
    assert!(
        ambient
            .iter()
            .any(|item| item["label"] == "ambient-color" && item["detail"] == "color"),
        "{ambient:?}"
    );
    let fields = complete_at(&source.replace("shadow-filter: \"pcf|\"", "shadow-r|"));
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "shadow-radius" && item["detail"] == "float"),
        "{fields:?}"
    );
    let sampling =
        complete_at(&source.replace("shadow-filter: \"pcf|\"", "shadow-sampling: \"blu|\""));
    assert!(
        sampling.iter().any(|item| item["label"] == "blue-noise"),
        "{sampling:?}"
    );
    let fields = complete_at(&source.replace("shadow-filter: \"pcf|\"", "shadow-w|"));
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "shadow-world-radius" && item["detail"] == "float"),
        "{fields:?}",
    );
}

#[test]
fn shadow_debug_flags_complete_as_viewport_booleans() {
    let items = complete_at("component App inherits Window { SceneView3D { shadow-| } }");
    for suffix in [
        "debug-cascades",
        "debug-light-volumes",
        "debug-casters",
        "debug-receivers",
        "debug-intersections",
        "freeze-camera",
    ] {
        let name = format!("shadow-{suffix}");
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == "bool"),
            "{name}: {items:?}"
        );
    }
}

#[test]
fn viewport_scissor_completes_property_and_rect_fields() {
    let items = complete_at("component App inherits Window { SceneView3D { scissor-r| } }");
    assert!(
        items.iter().any(|item| item["label"] == "scissor-rect"
            && item["detail"] == r#"record<"SceneScissorRect">"#),
        "{items:?}"
    );
    let fields = complete_at(
        r#"
        struct Region { x: length, y: length, width: length, height: length }
        component App inherits Window { SceneView3D { scissor-rect: Region { x: 0px, wid| }; } }
    "#,
    );
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "width" && item["detail"] == "length"),
        "{fields:?}"
    );
}

#[test]
fn depth_controls_complete_as_viewport_booleans() {
    let items = complete_at("component App inherits Window { SceneView3D { depth-| } }");
    let outside = complete_at("component App inherits Window { Rectangle { depth-| } }");
    for name in ["depth-test", "depth-prepass"] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == "bool"),
            "{items:?}"
        );
        assert!(outside.iter().all(|item| item["label"] != name));
    }
}

#[test]
fn wireframe_completes_as_a_viewport_boolean() {
    let items = complete_at("component App inherits Window { SceneView3D { debug-w| } }");
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "debug-wireframe" && item["detail"] == "bool"),
        "{items:?}"
    );
    let outside = complete_at("component App inherits Window { Rectangle { debug-w| } }");
    assert!(
        outside
            .iter()
            .all(|item| item["label"] != "debug-wireframe")
    );
}

#[test]
fn transparency_methods_complete_on_the_viewport() {
    let fields = complete_at("component App inherits Window { SceneView3D { oit-m| } }");
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "oit-method" && item["detail"] == "string"),
        "{fields:?}"
    );
    let items =
        complete_at(r#"component App inherits Window { SceneView3D { oit-method <- "|"; } }"#);
    for (name, _) in xrack_parser::builtins::SCENE_OIT_METHODS {
        assert!(
            items.iter().any(|item| item["label"] == *name),
            "{name}: {items:?}"
        );
    }
}

#[test]
fn bloom_control_properties_and_modes_complete_on_the_viewport() {
    let fields = complete_at("component App inherits Window { SceneView3D { bloom-| } }");
    for (field, ty) in [
        ("bloom-blend-mode", "string"),
        ("bloom-level-mask", "int"),
        ("bloom-soft-knee", "float"),
        ("bloom-hdr-scale", "float"),
        ("bloom-hdr-max", "float"),
        ("bloom-bleed", "float"),
        ("bloom-high-quality", "bool"),
        ("bloom-bicubic-upscale", "bool"),
    ] {
        assert!(
            fields
                .iter()
                .any(|item| item["label"] == field && item["detail"] == ty),
            "{field}: {fields:?}"
        );
    }
    let items =
        complete_at(r#"component App inherits Window { SceneView3D { bloom-blend-mode <- "| } }"#);
    for (name, _) in xrack_parser::builtins::SCENE_BLOOM_BLEND_MODES {
        assert!(
            items.iter().any(|item| item["label"] == *name),
            "{name}: {items:?}"
        );
    }
    let source = r#"export component App inherits Window {
        SceneView3D { bloom: true; bloom-blend-mode: "soft-light"; bloom-level-mask: 17; }
    }"#;
    let analysis = analysis::analyze(URI, source, None);
    assert!(
        analysis.diagnostics.get(URI).is_none_or(Vec::is_empty),
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn material_diagnostics_complete_on_the_viewport() {
    let fields = complete_at("component App inherits Window { SceneView3D { material-d| } }");
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "material-debug" && item["detail"] == "string")
    );
    let values =
        complete_at(r#"component App inherits Window { SceneView3D { material-debug <- "|"; } }"#);
    for (name, _) in xrack_parser::builtins::SCENE_MATERIAL_DEBUG_MODES {
        assert!(
            values.iter().any(|item| item["label"] == *name),
            "{name}: {values:?}"
        );
    }
    let outside =
        complete_at(r#"component App inherits Window { Rectangle { material-debug <- "|"; } }"#);
    assert!(outside.iter().all(|item| item["label"] != "normals"));
}

#[test]
fn shadow_atlas_precision_completes_as_a_property_and_string_value() {
    let property = complete_at("component App inherits Window { SceneView3D { shadow-map-p| } }");
    assert!(
        property
            .iter()
            .any(|item| item["label"] == "shadow-map-precision")
    );
    let values = complete_at(
        r#"component App inherits Window { SceneView3D { shadow-map-precision <- "dep|"; } }"#,
    );
    for value in ["depth16", "depth32"] {
        assert!(
            values.iter().any(|item| item["label"] == value),
            "{values:?}"
        );
    }
    let light = complete_at(
        r#"
        struct Lamp { shadow-map-precision: string }
        component App inherits Window { SceneView3D { lights <- [Lamp { shadow-map-precision: "|"}]; } }
    "#,
    );
    for value in ["depth16", "depth32", "inherit"] {
        assert!(light.iter().any(|item| item["label"] == value), "{light:?}");
    }
}

#[test]
fn shadow_projection_fields_complete_inside_typed_light_rows() {
    let source = r#"
        struct Lamp {
            shadow-map-far: float, shadow-map-size: int, shadow-cascades: int, shadow-lock-texels: bool,
            shadow-split-1: float, shadow-split-2: float, shadow-split-3: float,
            shadow-split-balance: float, shadow-cascade-blend: float,
        }
        component App inherits Window { SceneView3D { lights: [Lamp { shadow-| }]; } }
    "#;
    let items = complete_at(source);
    for (name, ty) in [
        ("shadow-map-far", "float"),
        ("shadow-map-size", "int"),
        ("shadow-cascades", "int"),
        ("shadow-lock-texels", "bool"),
        ("shadow-split-1", "float"),
        ("shadow-split-2", "float"),
        ("shadow-split-3", "float"),
        ("shadow-split-balance", "float"),
        ("shadow-cascade-blend", "float"),
    ] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty),
            "{name}: {items:?}"
        );
    }
    let viewport = complete_at("component App inherits Window { SceneView3D { shadow-map-| } }");
    assert!(
        viewport
            .iter()
            .all(|item| item["label"] != "shadow-map-far")
    );
}

#[test]
fn light_scope_completes_and_navigates_unique_model_nodes() {
    const SOURCE: &str = r#"
        struct Actor { id: string, mesh: string, lod-of: string }
        struct Light { scope: string }
        component App inherits Window {
            property <[Actor]> models: [
                Actor { id: "left-wing", mesh: "", lod-of: "" },
                Actor { id: "left-dupe", mesh: "", lod-of: "" },
                Actor { id: "left-dupe", mesh: "", lod-of: "" },
                Actor { id: "left-lod", mesh: "", lod-of: "left-wing" },
                Actor { id: "right-wing", mesh: "", lod-of: "" },
            ];
            SceneView3D {
                model <- root.models;
                lights <- [Light { scope: "le|" }];
            }
            SceneView3D {
                model <- [Actor { id: "left-other", mesh: "", lod-of: "" }];
            }
        }
    "#;
    let items = complete_at(SOURCE);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "left-wing");
    assert_eq!(items[0]["textEdit"]["newText"], "left-wing");
    let uri = "file:///light-scope.xr";
    assert_eq!(
        request_at(
            "textDocument/definition",
            uri,
            &SOURCE.replace("le|", "le|ft-wing"),
            None
        ),
        location_at(
            uri,
            &SOURCE
                .replace("le|", "left-wing")
                .replacen("id: \"left-wing", "id: \"|left-wing", 1),
            "left-wing"
        ),
    );
    assert!(
        request_at(
            "textDocument/definition",
            uri,
            &SOURCE.replace("le|", "le|ft-dupe"),
            None
        )
        .is_null()
    );
    let fields = complete_at(&SOURCE.replace("scope: \"le|\"", "sc|"));
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "scope" && item["detail"] == "string")
    );
}

#[test]
fn environment_orientation_and_probe_rotation_complete() {
    let properties = complete_at("component App inherits Window { SceneView3D { environment-| } }");
    for property in [
        "environment-pitch",
        "environment-roll",
        "environment-horizon",
    ] {
        assert!(
            properties.iter().any(|item| item["label"] == property),
            "{properties:?}"
        );
    }
    let record = complete_at(
        r#"
        struct Probe { position: point3d, box-size: vector3d, pitch: float, roll: float }
        component App inherits Window {
            SceneView3D { reflection-probes: [Probe { position: Point3D.new(0, 0, 0), pi| }]; }
        }
    "#,
    );
    assert!(
        record
            .iter()
            .any(|item| item["label"] == "pitch" && item["detail"] == "float"),
        "{record:?}"
    );
}

#[test]
fn independent_skybox_completes_resource_and_transform_properties() {
    let items = complete_at("component App inherits Window { SceneView3D { skybox-| } }");
    for name in [
        "skybox-source",
        "skybox-texture",
        "skybox-sky",
        "skybox-yaw",
        "skybox-pitch",
        "skybox-roll",
        "skybox-intensity",
        "skybox-blur",
    ] {
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
}

#[test]
fn procedural_sky_completes_property_and_structural_fields() {
    let items = complete_at("component App inherits Window { SceneView3D { environment-s| } }");
    assert!(items.iter().any(|item| item["label"] == "environment-sky"));
    let fields = complete_at(
        r#"
        struct Sky { sky-top-color: color, sun-latitude: float, sun-longitude: float }
        component App inherits Window {
            SceneView3D { environment-sky: Sky { sky-top-color: #acf, sun-la| }; }
        }
    "#,
    );
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "sun-latitude" && item["detail"] == "float"),
        "{fields:?}"
    );
    let fields = complete_at(
        "struct Sky { shader: string, shader-parameters: vector3d } component App inherits Window {
           SceneView3D { skybox-sky: Sky { shader-pa| } }
        }",
    );
    assert!(
        fields
            .iter()
            .any(|item| { item["label"] == "shader-parameters" && item["detail"] == "vector3d" })
    );
    let invalid = r#"struct Sky { shader: int } component App inherits Window {
        SceneView3D { environment-sky: Sky { shader: 1 }; }
    }"#;
    assert!(
        analysis::analyze(URI, invalid, None)
            .diagnostics
            .values()
            .flatten()
            .any(|issue| {
                issue["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("shader") && message.contains("string"))
            })
    );
    let frames = complete_at(
        "struct Sky { ibl-render-frames: int } component App inherits Window {
            SceneView3D { environment-sky: Sky { ibl-render-f| } }
        }",
    );
    assert!(
        frames
            .iter()
            .any(|item| { item["label"] == "ibl-render-frames" && item["detail"] == "int" })
    );
    let modes = complete_at(
        r#"struct Sky { skybox-mode: string } component App inherits Window {
            SceneView3D { skybox-sky: Sky { skybox-mode: "screen-space-|" }; }
        }"#,
    );
    for mode in [
        "screen-space-full",
        "screen-space-half",
        "screen-space-quarter",
    ] {
        assert!(modes.iter().any(|item| item["label"] == mode), "{modes:?}");
    }
    let textures = complete_at(
        "struct Input { texture: string } struct Sky { shader-textures: [Input] }
        component App inherits Window { SceneView3D { environment-sky: Sky { shader-tex| }; } }",
    );
    assert!(
        textures
            .iter()
            .any(|item| item["label"] == "shader-textures")
    );
    let uniforms = complete_at(
        "struct Uniforms { sky-gain: float } struct Sky { shader-uniforms: Uniforms }
        component App inherits Window { SceneView3D { skybox-sky: Sky { shader-uni| }; } }",
    );
    assert!(
        uniforms
            .iter()
            .any(|item| item["label"] == "shader-uniforms")
    );
    let invalid_uniform = r#"struct Uniforms { gain: string }
        struct Sky { shader-uniforms: Uniforms }
        component App inherits Window {
            SceneView3D { environment-sky: Sky { shader-uniforms: Uniforms { gain: "" } }; }
        }"#;
    assert!(
        analysis::analyze(URI, invalid_uniform, None)
            .diagnostics
            .values()
            .flatten()
            .any(|issue| {
                issue["message"].as_str().is_some_and(|message| {
                    message.contains("sky uniform `gain`") && message.contains("string")
                })
            })
    );
    let invalid_texture = r#"struct Input { data: string }
        struct Sky { shader-textures: [Input] }
        component App inherits Window {
            SceneView3D { environment-sky: Sky { shader-textures: [Input { data: "" }] }; }
        }"#;
    assert!(
        analysis::analyze(URI, invalid_texture, None)
            .diagnostics
            .values()
            .flatten()
            .any(|issue| {
                issue["message"].as_str().is_some_and(|message| {
                    message.contains("sky shader texture") && message.contains("texturedata3d")
                })
            })
    );
}

#[test]
fn fxaa_settings_complete_only_on_a_scene_view() {
    let members = complete_at("component App inherits Window { SceneView3D { fxaa-| } }");
    for setting in [
        "fxaa-strength",
        "fxaa-subpixel",
        "fxaa-edge-threshold",
        "fxaa-min-threshold",
        "fxaa-search-steps",
    ] {
        assert!(
            members.iter().any(|item| item["label"] == setting),
            "{members:?}"
        );
    }
    let nodes = complete_at("component App inherits Window { Rectangle { fxaa-| } }");
    assert!(!nodes.iter().any(|item| item["label"] == "fxaa-strength"));
}

#[test]
fn lens_flare_members_complete_on_a_scene_view() {
    let items = complete_at("component App inherits Window { SceneView3D { lens-flare-| } }");
    for expected in [
        "lens-flare-strength",
        "lens-flare-ghost-count",
        "lens-flare-distortion",
        "lens-flare-halo-width",
        "lens-flare-color-map",
        "lens-flare-dirt-map",
        "lens-flare-starburst-map",
        "lens-flare-aspect-corrected",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{expected}: {items:?}"
        );
    }
    for (name, ty) in [
        ("lens-flare-bloom-bias", "float"),
        ("lens-flare-bloom-scale", "float"),
        ("lens-flare-blur-amount", "float"),
        ("lens-flare-stretch-to-aspect", "float"),
        ("lens-flare-apply-dirt-texture", "bool"),
        ("lens-flare-apply-starburst-texture", "bool"),
        ("lens-flare-camera-direction", "vector3d"),
    ] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty),
            "{name}: {items:?}"
        );
    }
    let source =
        "export component App inherits Window { SceneView3D { lens-flare-camera-direction: 2; } }";
    assert!(
        analysis::analyze(URI, source, None)
            .diagnostics
            .values()
            .flatten()
            .any(|item| {
                item["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("vector3d"))
            })
    );
}

#[test]
fn scene_tone_map_completes_typed_curves_and_color_adjustments() {
    let members = complete_at("component App inherits Window { SceneView3D { scene-| } }");
    for expected in [
        "scene-tone-map",
        "scene-white-point",
        "scene-brightness",
        "scene-contrast",
        "scene-saturation",
        "scene-vignette-strength",
        "scene-vignette-radius",
        "scene-vignette-color",
        "scene-sharpness",
        "scene-dithering",
    ] {
        assert!(
            members.iter().any(|item| item["label"] == expected),
            "{expected}"
        );
    }
    let values = complete_at(
        "component App inherits Window { SceneView3D { scene-tone-map: SceneToneMap.| } }",
    );
    for expected in [
        "none",
        "linear",
        "reinhard",
        "aces",
        "hejl-dawson",
        "filmic",
    ] {
        assert!(
            values.iter().any(|item| item["label"] == expected),
            "{expected}"
        );
    }
}

#[test]
fn push_button_group_completion_finds_component_local_groups() {
    for kind in ["Button", "ToolButton", "RoundButton"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ choices := ButtonGroup {{}} flags := ButtonGroup {{ exclusive: false; }} command := Action {{}} picker := {kind} {{ group: | }} }}"
        ));
        for name in ["choices", "flags"] {
            assert!(
                items.iter().any(|item| item["label"] == name),
                "{kind}.{name}"
            );
        }
        assert!(!items.iter().any(|item| item["label"] == "command"));
    }
}

#[test]
fn push_buttons_complete_checkable_state_and_toggle_handler() {
    for kind in ["Button", "ToolButton", "RoundButton"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ pin := {kind} {{ | }} }}"
        ));
        for name in ["checkable", "checked", "toggled"] {
            assert!(
                items.iter().any(|item| item["label"] == name),
                "{kind}.{name}"
            );
        }
    }
}

#[test]
fn push_buttons_complete_repeat_timing_bindings() {
    for kind in ["Button", "RoundButton", "ToolButton"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ auto-re|"
        ));
        for name in ["auto-repeat", "auto-repeat-delay", "auto-repeat-interval"] {
            assert!(
                items.iter().any(|item| item["label"] == name),
                "{kind} {name}"
            );
        }
    }
    let options = complete_at("component App inherits Window { CheckBox { auto-re|");
    assert!(
        !options
            .iter()
            .any(|item| item["label"] == "auto-repeat-interval")
    );
}

#[test]
fn push_buttons_complete_press_and_hold_handler_and_interval() {
    for kind in ["Button", "RoundButton", "ToolButton", "TouchArea"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ press-and-|"
        ));
        for name in ["press-and-hold", "press-and-hold-interval"] {
            assert!(
                items.iter().any(|item| item["label"] == name),
                "{kind} {name}"
            );
        }
    }
    let options = complete_at("component App inherits Window { CheckBox { press-and-|");
    assert!(!options.iter().any(|item| item["label"] == "press-and-hold"));
}

#[test]
fn double_click_completion_includes_push_buttons_and_touch_areas() {
    for kind in ["Button", "RoundButton", "ToolButton", "TouchArea"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ target := {kind} {{ double-cl|"
        ));
        assert!(
            items.iter().any(|item| item["label"] == "double-clicked"),
            "{kind}"
        );
    }
    let items = complete_at("component App inherits Window { target := CheckBox { double-cl|");
    assert!(!items.iter().any(|item| item["label"] == "double-clicked"));
}

#[test]
fn button_pressed_completes_as_a_read_only_binding() {
    let reads = complete_at(
        "component App inherits Window { button := Button {} out property <bool> down: button.pre|",
    );
    assert!(reads.iter().any(|item| item["label"] == "pressed"));
    let writes = complete_at("component App inherits Window { button := Button { pre|");
    assert!(
        !writes
            .iter()
            .any(|item| item["label"] == "pressed" && item["kind"] == 10)
    );
}

#[test]
fn button_checked_completes_in_an_expression_and_as_a_binding() {
    for kind in ["Button", "RoundButton", "ToolButton"] {
        let reads = complete_at(&format!(
            "component App inherits Window {{ button := {kind} {{}} out property <bool> selected: button.che|"
        ));
        assert!(
            reads.iter().any(|item| item["label"] == "checked"),
            "{kind}"
        );
        let bindings = complete_at(&format!("component App inherits Window {{ {kind} {{ che|"));
        assert!(
            bindings.iter().any(|item| item["label"] == "checked"),
            "{kind}"
        );
    }
    let rows = complete_at(
        "component App inherits Window { for label in [\"item\"]: RoundButton { checkable: true; text: self.che|",
    );
    assert!(
        rows.iter().any(|item| item["label"] == "checked"),
        "{rows:?}"
    );
}

#[test]
fn range_controls_complete_normalized_positional_reads() {
    for (kind, prefix, property) in [
        ("Slider", "visual-p", "visual-position"),
        ("Dial", "pos", "position"),
        ("RangeSlider", "upper-visual-p", "upper-visual-position"),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ slider := {kind} {{}} Label {{ text: slider.{prefix}|"
        ));
        assert!(
            items.iter().any(|item| item["label"] == property
                && item["detail"] == "read-only float · normalized position"),
            "{items:?}"
        );
    }
}

#[test]
fn numeric_controls_offer_typed_committed_values() {
    for (kind, prefix, property, ty) in [
        ("Slider", "val", "value", "float"),
        ("Dial", "val", "value", "float"),
        ("SpinBox", "val", "value", "int"),
        ("RangeSlider", "upper-v", "upper-value", "float"),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ editor := {kind} {{}} Label {{ text: editor.{prefix}|"
        ));
        assert!(
            items.iter().any(
                |item| item["label"] == property && item["detail"] == format!("committed {ty}")
            ),
            "{items:?}"
        );
    }
}

#[test]
fn navigation_items_complete_actual_selection_state() {
    for (source, property) in [
        (
            "component App inherits Window { TabBar { for label in labels: TabButton { text: self.che|",
            "checked",
        ),
        (
            "component App inherits Window { TabWidget { page := Tab {} } Label { text: page.ac|",
            "active",
        ),
        (
            "component App inherits Window { SwipeView { page := SwipePage {} } Label { text: page.ac|",
            "active",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items.iter().any(|item| item["label"] == property),
            "{source}: {items:?}"
        );
    }
}

#[test]
fn radio_options_offer_checked_from_their_group_or_delegate() {
    for source in [
        "component App inherits Window { RadioGroup { choice := RadioButton {} } Label { text: choice.che|",
        "component App inherits Window { RadioGroup { for name in names: RadioButton { color: self.che|",
        "component App inherits Window { ListView { for item in rows: RadioDelegate { background: self.che|",
    ] {
        let items = complete_at(source);
        assert!(
            items.iter().any(|item| item["label"] == "checked"),
            "{source}: {items:?}"
        );
    }
}

#[test]
fn toggle_states_complete_with_their_effective_property_types() {
    for (control, property, ty) in [
        ("CheckBox", "check-state", "checkstate"),
        ("CheckBox", "checked", "bool"),
        ("Switch", "checked", "bool"),
    ] {
        let source = format!(
            "component App inherits Window {{ toggle := {control} {{}} Label {{ text: toggle.che|"
        );
        let items = complete_at(&source);
        assert!(
            items.iter().any(
                |item| item["label"] == property && item["detail"] == format!("effective {ty}")
            ),
            "{items:?}"
        );
    }
    let rows = complete_at(
        "component App inherits Window { ListView { for row in rows: CheckDelegate { toggled => { self.che|",
    );
    assert!(
        rows.iter().any(|item| item["label"] == "check-state"),
        "{rows:?}"
    );
}

#[test]
fn repeated_button_handlers_complete_toggle_and_resolve_its_signature() {
    let text = "component App inherits Window { for item in 3: Button { checkable: false; clicked => { self.";
    let items = complete_at(&format!("{text}|"));
    assert!(
        items.iter().any(|item| item["label"] == "toggle"),
        "{items:?}"
    );
    assert!(
        !items
            .iter()
            .any(|item| matches!(item["label"].as_str(), Some("click" | "animate-click")))
    );
    let call = format!("{text}toggle(");
    let signature = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(signature["signatures"][0]["label"], "toggle()");
}

#[test]
fn virtual_lists_offer_multi_select_and_the_selection_event() {
    for kind in ["ListView", "GridView", "StandardListView"] {
        let items = complete_at(&format!("component App inherits Window {{ {kind} {{ |"));
        for name in ["multi-select", "selection-changed"] {
            assert!(
                items.iter().any(|item| item["label"] == name),
                "{kind} {name}"
            );
        }
    }
}

#[test]
fn typeahead_properties_complete_on_lists_and_grids() {
    for kind in ["ListView", "StandardListView", "GridView"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ typeahead-|"
        ));
        for property in ["typeahead-field", "typeahead-enabled"] {
            assert!(
                items.iter().any(|item| item["label"] == property),
                "{kind} {property}"
            );
        }
    }
    let items = complete_at("component App inherits Window { TreeView { typeahead-|");
    assert!(!items.iter().any(|item| item["label"] == "typeahead-field"));
}

#[test]
fn list_section_properties_complete_for_both_list_views() {
    for kind in ["ListView", "StandardListView"] {
        let items = complete_at(&format!("component App inherits Window {{ {kind} {{ |"));
        for property in ["section-field", "section-height", "sticky-section-headers"] {
            assert!(
                items.iter().any(|item| item["label"] == property),
                "{kind} {property}"
            );
        }
    }
    let grid = complete_at("component App inherits Window { GridView { |");
    assert!(!grid.iter().any(|item| item["label"] == "section-field"));
}

#[test]
fn section_header_parameters_complete_inside_the_visual_template() {
    for kind in ["ListView", "StandardListView"] {
        let items = complete_at(&format!("component App inherits Window {{ {kind} {{ Sect|"));
        assert!(items.iter().any(|item| item["label"] == "SectionHeader"));
    }
    let inside = complete_at(
        "component App inherits Window { ListView { SectionHeader { Text { text: section-|",
    );
    for name in [
        "section-label",
        "section-first-index",
        "section-count",
        "section-pinned",
    ] {
        assert!(inside.iter().any(|item| item["label"] == name), "{name}");
    }
    let outside = complete_at("component App inherits Window { ListView { Text { text: section-|");
    assert!(!outside.iter().any(|item| item["label"] == "section-label"));
}

#[test]
fn repeated_tabs_offer_model_fields_and_a_read_only_count() {
    let source = r#"
        struct Document { id: string, label: string }
        component App inherits Window {
            in property <[Document]> docs;
            tabs := TabWidget {
                current-value <- "one";
                for doc in root.docs : Tab { value <- doc.id; title <- doc.label; }
            }
            PageIndicator { count <- tabs.count; }
        }
    "#;
    let analysis = analysis::analyze(URI, source, None);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let entries = complete_at(&source.replace("doc.label", "doc.|"));
    assert!(entries.iter().any(|item| item["label"] == "label"));
    let count = complete_at(&source.replace("tabs.count", "tabs.cou|"));
    assert!(count.iter().any(|item| {
        item["label"] == "count"
            && item["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("read-only int"))
    }));
    let bindings = complete_at("component App inherits Window { TabWidget { co| } }");
    assert!(!bindings.iter().any(|item| item["label"] == "count"));
}

#[test]
fn swipe_page_inherits_typed_record_completion_from_its_model() {
    let source = r#"
        struct Document { id: string, title: string }
        component App inherits Window {
            in property <[Document]> documents;
            SwipeView {
                current-value <- "initial";
                for document in root.documents : SwipePage {
                    value <- document.id;
                    Label { text <- document.title; }
                }
            }
        }
    "#;
    let analysis = analysis::analyze(URI, source, None);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let entries = complete_at(&source.replace("document.title", "document.|"));
    assert!(entries.iter().any(|item| item["label"] == "id"));
    assert!(entries.iter().any(|item| item["label"] == "title"));
}

#[test]
fn model_edits_complete_only_as_statements_with_writable_model_signatures() {
    let statement =
        complete_at("component App inherits Window { Button { clicked => { Model.| } } }");
    for method in ["append", "insert", "set", "remove", "move", "clear"] {
        assert!(
            statement.iter().any(|item| item["label"] == method),
            "{method}"
        );
    }
    let binding = complete_at("component App inherits Window { property <int> rows: Model.|; }");
    assert!(binding.iter().any(|item| item["label"] == "count"));
    assert!(!binding.iter().any(|item| item["label"] == "append"));
    let call = "component App inherits Window { Button { clicked => { Model.insert(root.rows, 1, ";
    let hint = completion::signature_help(call, (0, call.len()), None);
    assert_eq!(
        hint["signatures"][0]["label"],
        "Model.insert(model: writable [Row], index: int, value: Row)"
    );
    assert_eq!(hint["activeParameter"], 2);
}

#[test]
fn selection_gesture_completion_offers_typed_modes_and_read_only_state() {
    let options =
        complete_at("component App inherits Window { TableView { selection-gesture: |; } }");
    for mode in ["auto", "drag", "press-and-hold"] {
        assert!(options.iter().any(|item| item["label"] == mode), "{mode}");
    }
    let items = complete_at(
        "component App inherits Window { table := TableView {} Text { text: table.selection-dr|; } }",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "selection-dragging")
    );
}

#[test]
fn table_selection_handle_parts_complete_only_in_table_contexts() {
    for view in ["TableView", "StandardTableView"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {view} {{ Selection| }} }}"
        ));
        assert!(
            items
                .iter()
                .any(|item| item["label"] == "SelectionStartHandle")
        );
        assert!(
            items
                .iter()
                .any(|item| item["label"] == "SelectionEndHandle")
        );
    }
    let items = complete_at("component App inherits Window { Rectangle { Selection| } }");
    assert!(
        !items
            .iter()
            .any(|item| item["label"] == "SelectionStartHandle")
    );
}

#[test]
fn stack_layout_completes_index_and_read_only_selection_properties() {
    let bindings = complete_at("component App inherits Window { StackLayout { current-i| } }");
    assert!(
        bindings
            .iter()
            .any(|item| item["label"] == "current-index" && item["detail"] == "int")
    );
    let fields = complete_at(
        "component App inherits Window { layers := StackLayout {} Label { text: layers.active-i|; } }",
    );
    assert!(fields.iter().any(|item| item["label"] == "active-index"));
    let bindings = complete_at("component App inherits Window { StackLayout { active-i| } }");
    assert!(!bindings.iter().any(|item| item["label"] == "active-index"));
    let fields = complete_at(
        "component App inherits Window { StackLayout { page := StackItem {} Rectangle { visible: page.ac|; } } }",
    );
    assert!(fields.iter().any(|item| item["label"] == "active"));
}

#[test]
fn swipe_view_completes_an_integer_transition_duration() {
    for (control, available) in [
        ("SwipeView", true),
        ("StackView", true),
        ("TabWidget", false),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {control} {{ transition-d| }} }}"
        ));
        assert_eq!(
            items
                .iter()
                .any(|item| item["label"] == "transition-duration" && item["detail"] == "int"),
            available,
            "{control}"
        );
    }
}

#[test]
fn model_navigation_commands_offer_typed_signatures_and_moved_events() {
    for (kind, event) in [
        ("TabBar", "tab-moved"),
        ("TabWidget", "tab-moved"),
        ("SwipeView", "page-moved"),
    ] {
        let start = format!(
            "component App inherits Window {{ nav := {kind} {{}} tap := Button {{ clicked => {{ nav."
        );
        let call = complete_at(&format!("{start}move-i| }} }} }}"));
        assert!(call.iter().any(|item| item["label"] == "move-item"));
        let signature = format!("{start}move-item(0, ");
        let hint = completion::signature_help(&signature, (0, signature.len()), None);
        assert_eq!(
            hint["signatures"][0]["label"],
            "move-item(from: int, to: int)"
        );
        assert_eq!(hint["activeParameter"], 1);
        let members = complete_at(&format!(
            "component App inherits Window {{ nav := {kind} {{ {event}| }} }}"
        ));
        assert!(members.iter().any(|item| item["label"] == event));
    }
}

#[test]
fn tab_close_properties_and_handler_complete_in_both_tab_containers() {
    for (group, tab) in [("TabBar", "TabButton"), ("TabWidget", "Tab")] {
        let binding = complete_at(&format!(
            "component App inherits Window {{ tabs := {group} {{ tabs-clos| }} }}"
        ));
        assert!(
            binding
                .iter()
                .any(|item| item["label"] == "tabs-closable" && item["detail"] == "bool")
        );
        let binding = complete_at(&format!(
            "component App inherits Window {{ {group} {{ {tab} {{ clos| }} }} }}"
        ));
        assert!(
            binding
                .iter()
                .any(|item| item["label"] == "closable" && item["detail"] == "bool")
        );
        let event = complete_at(&format!(
            "component App inherits Window {{ tabs := {group} {{ tab-close-r| }} }}"
        ));
        assert!(
            event
                .iter()
                .any(|item| item["label"] == "tab-close-requested")
        );
    }
}

#[test]
fn tab_reordering_completion_and_diagnostics_use_compiler_types() {
    let widget_property = complete_at("component App inherits Window { TabWidget { reorder| } }");
    assert!(
        widget_property
            .iter()
            .any(|item| item["label"] == "reorderable" && item["detail"] == "bool")
    );
    let property = complete_at("component App inherits Window { TabBar { reorder| } }");
    assert!(
        property
            .iter()
            .any(|item| item["label"] == "reorderable" && item["detail"] == "bool")
    );
    let event = complete_at("component App inherits Window { TabBar { tab-mov| } }");
    assert!(event.iter().any(|item| item["label"] == "tab-moved"));
    let valid = r#"component App inherits Window {
        in-out property <[string]> entries: ["a", "b"];
        out property <int> last-move: 0;
        tabs := TabBar {
            reorderable <- true;
            for label in root.entries: TabButton { text <- label; }
            tab-moved(from, to) => { root.last-move = from * 10 + to; }
        }
    }"#;
    assert!(
        analysis::analyze(URI, valid, None)
            .diagnostics
            .get(URI)
            .is_none_or(Vec::is_empty)
    );
    let literal = valid.replace("root.entries:", r#"["a", "b"]:"#);
    assert!(
        analysis::analyze(URI, &literal, None).diagnostics[URI]
            .iter()
            .any(|item| {
                item["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("writable list property"))
            })
    );
}

#[test]
fn navigation_value_completion_shows_the_derived_index() {
    for group in ["TabBar", "TabWidget", "SwipeView"] {
        let values = complete_at(&format!(
            "component App inherits Window {{ {group} {{ current-v| }} }}"
        ));
        assert!(
            values
                .iter()
                .any(|item| item["label"] == "current-value" && item["detail"] == "string"),
            "{group}"
        );
        let bindings = complete_at(&format!(
            "component App inherits Window {{ {group} {{ current-value: \"a\"; current-i| }} }}"
        ));
        assert!(
            !bindings.iter().any(|item| item["label"] == "current-index"),
            "{group}"
        );
        let read = complete_at(&format!(
            "component App inherits Window {{ nav := {group} {{ current-value: \"a\"; }} Text {{ text: nav.current-i| }} }}"
        ));
        assert!(
            read.iter().any(|item| item["label"] == "current-index"
                && item["detail"]
                    .as_str()
                    .is_some_and(|text| text.contains("read-only"))),
            "{group}"
        );
    }
}

#[test]
fn path_view_completes_the_row_template_and_typed_progress() {
    let source = r#"
        struct Entry { title: string, number: int }
        component App inherits Window {
            in property <[Entry]> entries;
            PathView {
                path <- "M 0 0.5 L 1 0.5";
                model <- root.entries;
                text-role <- "title";
                item-width <- 90px;
                PathViewOption {
                    opacity <- option-progress;
                    Text { text <- option-data.title; }
                }
            }
        }
    "#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let parts = complete_at("component App inherits Window { PathView { PathViewO| } }");
    assert!(parts.iter().any(|item| item["label"] == "PathViewOption"));
    let progress = complete_at(&source.replace("option-progress", "option-pro|"));
    assert!(
        progress
            .iter()
            .any(|item| item["label"] == "option-progress"
                && item["detail"].as_str().is_some_and(|s| s.contains("float")))
    );
    let typed = complete_at(&source.replace("option-data.title", "option-data.|"));
    assert!(typed.iter().any(|item| item["label"] == "number"));
}

#[test]
fn tumbler_completes_deceleration_and_read_only_motion() {
    let bindings = complete_at("component App inherits Window { Tumbler { | } }");
    assert!(
        bindings
            .iter()
            .any(|item| item["label"] == "flick-deceleration" && item["detail"] == "float")
    );
    assert!(!bindings.iter().any(|item| item["label"] == "moving"));
    let reads = complete_at(
        "component App inherits Window { wheel := Tumbler {} Text { visible: wheel.| } }",
    );
    for property in ["moving", "dragging", "flicking"] {
        assert!(
            reads
                .iter()
                .any(|item| item["label"] == property && item["detail"] == "read-only bool")
        );
    }
    assert!(!reads.iter().any(|item| item["label"] == "rebounding"));
}

#[test]
fn tumbler_option_completes_record_fields_and_displacement() {
    let source = r#"
        struct Entry { label: string, offset: int }
        component App inherits Window {
            in property <[Entry]> entries;
            Tumbler {
                model <- root.entries;
                text-role <- "label";
                TumblerOption {
                    opacity <- Math.abs(option-displacement);
                    Text { text <- option-data.label; }
                }
            }
        }
    "#;
    let analyzed = analysis::analyze(URI, source, None);
    assert!(
        analyzed.diagnostics.is_empty(),
        "{:?}",
        analyzed.diagnostics
    );
    let part = complete_at("component App inherits Window { Tumbler { TumblerO| } }");
    assert!(part.iter().any(|item| item["label"] == "TumblerOption"));
    let record = complete_at(&source.replace("option-data.label", "option-data.|"));
    assert!(record.iter().any(|item| item["label"] == "offset"));
    let displacement = complete_at(&source.replace("option-displacement", "option-dis|"));
    assert!(displacement.iter().any(|item| {
        item["label"] == "option-displacement"
            && item["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("float"))
    }));
    let number = complete_at(
        "component App inherits Window { Tumbler { count: 12; TumblerOption { Text { text: option-dat|; } } } }",
    );
    assert!(
        number
            .iter()
            .any(|item| item["label"] == "option-data" && item["detail"] == "int")
    );
}

#[test]
fn tumbler_completion_uses_the_record_value_role_type() {
    let source = r#"
        struct Entry { label: string, key: int }
        component App inherits Window {
            in-out property <[Entry]> choices;
            in-out property <int> chosen: 2;
            wheel := Tumbler {
                model <- root.choices;
                text-role <- "label";
                value-role <- "key";
                current-value <-> root.chosen;
                value-selected(value) => { root.chosen = value; }
            }
            Text { text <- wheel.current-text; }
        }
    "#;
    let analyzed = analysis::analyze(URI, source, None);
    assert!(
        analyzed.diagnostics.is_empty(),
        "{:?}",
        analyzed.diagnostics
    );

    let detail = |items: &[Value], label| {
        items
            .iter()
            .find(|item| item["label"] == label)
            .map(|item| item["detail"].clone())
    };
    let bindings = complete_at(&source.replace("current-value <-> root.chosen;", "cur|"));
    assert_eq!(detail(&bindings, "current-value"), Some(json!("int")));
    assert_eq!(detail(&bindings, "current-text"), None);
    let usage = complete_at(&source.replace("wheel.current-text", "wheel.curr|"));
    assert_eq!(
        detail(&usage, "current-value"),
        Some(json!("effective int · model value-role"))
    );
    let handler = complete_at(&source.replace(
        "value-selected(value) => { root.chosen = value; }",
        "value-sel|",
    ));
    assert_eq!(
        detail(&handler, "value-selected"),
        Some(json!("event handler (int)"))
    );
}

#[test]
fn combo_option_data_has_model_field_completion_and_hover() {
    let source = "struct State { online: bool } struct Entry { title: string, state: State } component App inherits Window { in property <[Entry]> choices; ComboBox { model: root.choices; text-role: \"title\"; ComboOption { Label { text: option-data.| } } } }";
    let fields = complete_at(source);
    assert!(
        fields.iter().any(|item| item["label"] == "title"),
        "{fields:?}"
    );
    let nested = complete_at(&source.replace("option-data.|", "option-data.state.|"));
    assert!(
        nested.iter().any(|item| item["label"] == "online"),
        "{nested:?}"
    );
    let hover = request_at(
        "textDocument/hover",
        URI,
        &source.replace("option-data.|", "option-da|ta.title;"),
        None,
    );
    assert!(
        hover["contents"]["value"]
            .as_str()
            .is_some_and(|text| text.contains("Entry")),
        "{hover}"
    );
    let strings = complete_at(
        "component App inherits Window { ComboBox { model: [\"Hi\"]; ComboOption { Label { text: option-da|",
    );
    assert!(
        strings
            .iter()
            .any(|item| item["label"] == "option-data" && item["detail"] == "string"),
        "{strings:?}"
    );
}

#[test]
fn combo_option_completion_and_hover_use_the_template_scope() {
    assert!(
        complete_at("component App inherits Window { ComboBox { ComboOpt|")
            .iter()
            .any(|item| item["label"] == "ComboOption")
    );
    let options = complete_at(
        "component App inherits Window { ComboBox { ComboOption { Label { text: option-|",
    );
    for name in [
        "option-text",
        "option-index",
        "option-enabled",
        "option-selected",
        "option-highlighted",
    ] {
        assert!(options.iter().any(|item| item["label"] == name), "{name}");
    }
    let outside = complete_at("component App inherits Window { Label { text: option-|");
    assert!(!outside.iter().any(|item| item["label"] == "option-text"));
    let hover = request_at(
        "textDocument/hover",
        URI,
        "component App inherits Window { ComboBox { ComboOption { Label { text: option-te|xt; } } } }",
        None,
    );
    assert!(
        hover["contents"]["value"]
            .as_str()
            .is_some_and(|text| text.contains("string")),
        "{hover}"
    );
}

#[test]
fn combo_popup_commands_and_state_complete_on_the_receiver() {
    let methods = complete_at(
        "component App inherits Window { choice := ComboBox {} Button { clicked => { choice.| } } }",
    );
    for name in [
        "open-popup",
        "close-popup",
        "popup-open",
        "highlighted-index",
    ] {
        assert!(
            methods.iter().any(|item| item["label"] == name),
            "{name}: {methods:?}"
        );
    }
    let bindings = complete_at("component App inherits Window { ComboBox { highlight-| } }");
    assert!(
        !bindings
            .iter()
            .any(|item| item["label"] == "highlighted-index")
    );
}

#[test]
fn combo_popup_completes_only_supported_properties() {
    assert!(
        complete_at("component App inherits Window { ComboBox { ComboPop|")
            .iter()
            .any(|item| item["label"] == "ComboPopup")
    );
    let inside = complete_at("component App inherits Window { ComboBox { ComboPopup { |");
    for property in ["row-height", "max-height", "padding", "scroll-indicator"] {
        assert!(
            inside.iter().any(|item| item["label"] == property),
            "{property}"
        );
    }
    assert!(!inside.iter().any(|item| item["label"] == "x"));
}

#[test]
fn progress_bounds_complete_with_read_only_normalized_positions() {
    let properties = complete_at("component App inherits Window { ProgressIndicator { | } }");
    for name in ["minimum", "maximum", "progress"] {
        assert!(
            properties
                .iter()
                .any(|item| item["label"] == name && item["detail"] == "float"),
            "{name}"
        );
    }
    assert!(
        !properties
            .iter()
            .any(|item| item["label"] == "visual-position")
    );
    let members = complete_at(
        "component App inherits Window { meter := ProgressIndicator {} Label { text: meter.| } }",
    );
    for name in ["position", "visual-position"] {
        assert!(
            members.iter().any(|item| item["label"] == name
                && item["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.contains("read-only float"))),
            "{name}"
        );
    }
}

#[test]
fn content_slot_and_control_parts_offer_contextual_completion() {
    for (text, expected) in [
        (
            "component Panel inherits VerticalLayout { @ch|",
            "@children",
        ),
        (
            "component Demo inherits Window { Button { ButtonCo|",
            "ButtonContent",
        ),
        (
            "component Demo inherits Window { Slider { SliderHa|",
            "SliderHandle",
        ),
        (
            "component Demo inherits Window { ProgressIndicator { ProgressTr|",
            "ProgressTrack",
        ),
        (
            "component Demo inherits Window { ProgressIndicator { ProgressFi|",
            "ProgressFill",
        ),
        (
            "component Demo inherits Window { CheckBox { ToggleInd|",
            "ToggleIndicator",
        ),
        (
            "component Demo inherits Window { RadioGroup { RadioButton { ToggleInd|",
            "ToggleIndicator",
        ),
        (
            "component Demo inherits Window { Switch { ToggleInd|",
            "ToggleIndicator",
        ),
        (
            "component Demo inherits Window { Switch { SwitchTh|",
            "SwitchThumb",
        ),
        (
            "component Demo inherits Window { ListView { for name in [\"one\"] : SwitchDelegate { SwitchTh|",
            "SwitchThumb",
        ),
        (
            "component Demo inherits Window { SpinBox { SpinUpInd|",
            "SpinUpIndicator",
        ),
        (
            "component Demo inherits Window { ComboBox { ComboInd|",
            "ComboIndicator",
        ),
        (
            "component Demo inherits Window { ComboBox { ComboCon|",
            "ComboContent",
        ),
        (
            "component Demo inherits Window { DoubleSpinBox { SpinDownInd|",
            "SpinDownIndicator",
        ),
        (
            "component Demo inherits Window { RangeSlider { RangeLowerH|",
            "RangeLowerHandle",
        ),
        (
            "component Demo inherits Window { RangeSlider { RangeUpperH|",
            "RangeUpperHandle",
        ),
        (
            "component Demo inherits Window { TabBar { TabButton { ButtonCo|",
            "ButtonContent",
        ),
        (
            "component Demo inherits Window { TreeView { for branch in root.branches : TreeRow { TreeDisc|",
            "TreeDisclosure",
        ),
    ] {
        assert!(
            complete_at(text)
                .iter()
                .any(|item| item["label"] == expected),
            "{text}"
        );
    }
    let hover = request_at(
        "textDocument/hover",
        URI,
        "component Panel inherits VerticalLayout { @child|ren }",
        None,
    );
    assert!(
        hover["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("caller's scope")
    );
    assert!(
        !complete_at("component Demo inherits Window { CheckBox { SwitchTh|")
            .iter()
            .any(|item| item["label"] == "SwitchThumb")
    );
    assert!(
        !complete_at("component Demo inherits Window { TreeView { TreeDisc|")
            .iter()
            .any(|item| item["label"] == "TreeDisclosure")
    );
    assert!(
        !complete_at("component Demo inherits Window { ComboInd|")
            .iter()
            .any(|item| item["label"] == "ComboIndicator")
    );
    assert!(
        !complete_at("component Demo inherits Window { ComboCon|")
            .iter()
            .any(|item| item["label"] == "ComboContent")
    );
    let invalid = "component Panel inherits VerticalLayout { @children @children }";
    assert!(
        analysis::analyze(URI, invalid, None).diagnostics[URI][0]["message"]
            .as_str()
            .unwrap()
            .contains("only once")
    );
}

#[test]
fn canvas_path_transform_signature_exposes_continuation() {
    let source = "component App inherits Window { property <string> path: PathGeometry.transform(\" L 2 3\", Transform2D.identity(), ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(help["activeParameter"], 2);
    assert_eq!(
        help["signatures"][0]["label"],
        "PathGeometry.transform(path: string, transform: transform2d, continuation?: bool) -> string"
    );
}

#[test]
fn geometry_values_complete_types_namespaces_and_typed_fields() {
    for (source, expected) in [
        (
            "component Demo inherits Window { property <tra|",
            "transform2d",
        ),
        (
            "component Demo inherits Window { Rectangle { transf|",
            "transform",
        ),
        (
            "component Demo inherits Window { property <transform2d> t: Transform2D.co|",
            "compose",
        ),
        (
            "component Demo inherits Window { property <point2d> p; out property <length> x: root.p.|",
            "x",
        ),
        (
            "component Demo inherits Window { property <vector2d> v; out property <length> y: v.|",
            "y",
        ),
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| item["label"] == expected),
            "{source}"
        );
    }
    let source = "component Demo inherits Window { property <point2d> p: Point2D.new(0px, ";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        hint["signatures"][0]["label"],
        "Point2D.new(x: length, y: length) -> point2d"
    );
}

#[test]
fn scene3d_completes_viewport_properties_and_geometry() {
    for (source, expected) in [
        (
            "component App inherits Window { SceneView3D { scene-effect-st| } }",
            "scene-effect-strength",
        ),
        (
            "component App inherits Window { SceneView3D { scene-effect-d| } }",
            "scene-effect-depth",
        ),
        (
            "component App inherits Window { SceneView3D { scene-effec| } }",
            "scene-effects",
        ),
        (
            "component App inherits Window { SceneView3D { texture-in| } }",
            "texture-input",
        ),
        (
            "component App inherits Window { SceneView3D { scene-ba| } }",
            "scene-background",
        ),
        (
            "component App inherits Window { SceneView3D { camer| } }",
            "camera",
        ),
        (
            "component App inherits Window { property <string> id: Scene3D.pick-ca|; }",
            "pick-camera",
        ),
        (
            "component App inherits Window { SceneView3D { camera-| } }",
            "camera-yaw",
        ),
        (
            "component App inherits Window { SceneView3D { mo| } }",
            "model",
        ),
        (
            "component App inherits Window { SceneView3D { lig| } }",
            "lights",
        ),
        (
            "component App inherits Window { SceneView3D { ambient-| } }",
            "ambient-intensity",
        ),
        (
            "component App inherits Window { SceneView3D { ambient-oc| } }",
            "ambient-occlusion",
        ),
        (
            "component App inherits Window { SceneView3D { ao-s| } }",
            "ao-strength",
        ),
        (
            "component App inherits Window { SceneView3D { ao-d| } }",
            "ao-distance",
        ),
        (
            "component App inherits Window { SceneView3D { ao-b| } }",
            "ao-bias",
        ),
        (
            "component App inherits Window { SceneView3D { ao-di| } }",
            "ao-dither",
        ),
        (
            "component App inherits Window { SceneView3D { ao-sa| } }",
            "ao-sample-rate",
        ),
        (
            "component App inherits Window { SceneView3D { ao-so| } }",
            "ao-softness",
        ),
        (
            "component App inherits Window { SceneView3D { scene-h| } }",
            "scene-hdr",
        ),
        (
            "component App inherits Window { SceneView3D { blo| } }",
            "bloom",
        ),
        (
            "component App inherits Window { SceneView3D { bloom-str| } }",
            "bloom-strength",
        ),
        (
            "component App inherits Window { SceneView3D { bloom-thr| } }",
            "bloom-threshold",
        ),
        (
            "component App inherits Window { SceneView3D { bloom-le| } }",
            "bloom-levels",
        ),
        (
            "component App inherits Window { SceneView3D { depth-of-f| } }",
            "depth-of-field",
        ),
        (
            "component App inherits Window { SceneView3D { dof-blur-| } }",
            "dof-blur-radius",
        ),
        (
            "component App inherits Window { SceneView3D { dof-focus-d| } }",
            "dof-focus-distance",
        ),
        (
            "component App inherits Window { SceneView3D { dof-focus-r| } }",
            "dof-focus-range",
        ),
        (
            "component App inherits Window { SceneView3D { shad| } }",
            "shadows",
        ),
        (
            "component App inherits Window { SceneView3D { shadow-| } }",
            "shadow-map-size",
        ),
        (
            "component App inherits Window { SceneView3D { shadow-cas| } }",
            "shadow-cascades",
        ),
        (
            "component App inherits Window { SceneView3D { shadow-cascade-| } }",
            "shadow-cascade-blend",
        ),
        (
            "component App inherits Window { SceneView3D { shadow-dis| } }",
            "shadow-distance",
        ),
        (
            "component App inherits Window { SceneView3D { shadow-spl| } }",
            "shadow-split-balance",
        ),
        (
            "component App inherits Window { SceneView3D { environment-s| } }",
            "environment-skybox",
        ),
        (
            "component App inherits Window { SceneView3D { reflection-pr| } }",
            "reflection-probes",
        ),
        (
            "component App inherits Window { SceneView3D { reflection-fa| } }",
            "reflection-faces-per-frame",
        ),
        (
            "component App inherits Window { SceneView3D { reflection-capture-te| } }",
            "reflection-capture-texels-per-frame",
        ),
        (
            "component App inherits ApplicationWindow { reflection-capture-te| }",
            "reflection-capture-texels-per-frame",
        ),
        (
            "component App inherits Window { SceneView3D { reflection-fil| } }",
            "reflection-filter-passes-per-frame",
        ),
        (
            "component App inherits Window { SceneView3D { reflection-filter-te| } }",
            "reflection-filter-texels-per-frame",
        ),
        (
            "component App inherits Window { reflection-fa| }",
            "reflection-faces-per-frame",
        ),
        (
            "component App inherits ApplicationWindow { reflection-filter-pa| }",
            "reflection-filter-passes-per-frame",
        ),
        (
            "component App inherits Window { reflection-filter-te| }",
            "reflection-filter-texels-per-frame",
        ),
        (
            "component App inherits Window { SceneView3D { fru| } }",
            "frustum-culling",
        ),
        (
            "component App inherits Window { SceneView3D { multi| } }",
            "multisampling",
        ),
        (
            "component App inherits Window { SceneView3D { order-independent-tr| } }",
            "order-independent-transparency",
        ),
        (
            "component App inherits Window { SceneView3D { fog-c| } }",
            "fog-color",
        ),
        (
            "component App inherits Window { SceneView3D { fog-d| } }",
            "fog-density",
        ),
        (
            "component App inherits Window { SceneView3D { fog-f| } }",
            "fog-far",
        ),
        (
            "component App inherits Window { SceneView3D { fog-vol| } }",
            "fog-volumes",
        ),
        (
            "component App inherits Window { SceneView3D { fog-volume-sc| } }",
            "fog-volume-scattering",
        ),
        (
            "component App inherits Window { SceneView3D { fog-volume-sa| } }",
            "fog-volume-samples",
        ),
        (
            "component App inherits Window { SceneView3D { fog-volume-de| } }",
            "fog-volume-density-samples",
        ),
        (
            "component App inherits Window { SceneView3D { fog-volume-an| } }",
            "fog-volume-anisotropy",
        ),
        (
            "component App inherits Window { SceneView3D { fog-n| } }",
            "fog-near",
        ),
        (
            "component App inherits Window { SceneView3D { fog-depth-c| } }",
            "fog-depth-curve",
        ),
        (
            "component App inherits Window { SceneView3D { fog-depth-e| } }",
            "fog-depth-enabled",
        ),
        (
            "component App inherits Window { SceneView3D { fog-height-e| } }",
            "fog-height-enabled",
        ),
        (
            "component App inherits Window { SceneView3D { fog-height-en| } }",
            "fog-height-end",
        ),
        (
            "component App inherits Window { SceneView3D { fog-height-st| } }",
            "fog-height-start",
        ),
        (
            "component App inherits Window { SceneView3D { fog-height-c| } }",
            "fog-height-curve",
        ),
        (
            "component App inherits Window { SceneView3D { fog-transmit-e| } }",
            "fog-transmit-enabled",
        ),
        (
            "component App inherits Window { SceneView3D { fog-transmit-cu| } }",
            "fog-transmit-curve",
        ),
        (
            "component App inherits Window { property <string> id: Scene3D.pi|; }",
            "pick",
        ),
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| item["label"] == expected),
            "{source}",
        );
    }
    let source = "component App inherits Window { property <string> item: Scene3D.pick(";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        hint["signatures"][0]["label"],
        "Scene3D.pick(objects: [record] | scenemodel3d, yaw: float, pitch: float, distance: float, viewport: point2d, pointer: point2d, layer-mask?: int) -> string"
    );
    let source = "component App inherits Window { property <string> item: Scene3D.pick-camera(";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        hint["signatures"][0]["label"],
        "Scene3D.pick-camera(objects: [record] | scenemodel3d, camera: string, viewport: point2d, pointer: point2d, layer-mask?: int) -> string"
    );
}

#[test]
fn scene_projection_types_fields_and_functions_complete_in_incomplete_source() {
    for (source, expected, detail) in [
        (
            "component App inherits Window { property <point3d> aim: Point3D.ne|",
            "new",
            "point3d",
        ),
        (
            "component App inherits Window { property <point3d> aim; property <float> z: root.aim.|",
            "z",
            "float",
        ),
        (
            "component App inherits Window { property <projectedpoint3d> aim; property <length> x: root.aim.point.|",
            "x",
            "length",
        ),
        (
            "component App inherits Window { property <projectedpoint3d> aim; property <bool> visible: root.aim.in|",
            "inside",
            "bool",
        ),
        (
            "component App inherits Window { property <projectedpoint3d> aim: Scene3D.project-c|",
            "project-camera",
            "projectedpoint3d",
        ),
        (
            "component App inherits Window { property <point3d> aim: Scene3D.unpr|",
            "unproject",
            "point3d",
        ),
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| item["label"] == expected
                    && item["detail"]
                        .as_str()
                        .is_some_and(|value| value.contains(detail))),
            "{source}"
        );
    }

    let source = "component App inherits Window { property <point3d> p: Scene3D.unproject-camera(";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        hint["signatures"][0]["label"],
        "Scene3D.unproject-camera(objects: [record] | scenemodel3d, camera: string, viewport: point2d, pointer: point2d, depth: float, fallback: point3d) -> point3d"
    );
}

#[test]
fn quaternion_types_members_and_signatures_complete() {
    let types = complete_at("component App inherits Window { property <quater| ");
    assert!(types.iter().any(|item| item["label"] == "quaternion3d"));
    let functions = complete_at(
        "component App inherits Window { property <quaternion3d> rotation: Quaternion3D.from-a|",
    );
    assert!(
        functions
            .iter()
            .any(|item| item["label"] == "from-axis-angle")
    );
    let fields = complete_at(
        "component App inherits Window { property <quaternion3d> rotation; property <float> scalar: root.rotation.w| }",
    );
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "w" && item["detail"] == "float")
    );
    let text = "component App inherits Window { property <quaternion3d> q: Quaternion3D.slerp(";
    let help = completion::signature_help(text, (0, text.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Quaternion3D.slerp(from: quaternion3d, to: quaternion3d, progress: float) -> quaternion3d"
    );
}

#[test]
fn ground_grid_properties_complete_and_validate_in_scene_viewports() {
    let items = complete_at(r#"component App inherits Window { SceneView3D { scene-gri| } }"#);
    for name in [
        "scene-grid",
        "scene-grid-axes",
        "scene-grid-color",
        "scene-grid-height",
        "scene-grid-spacing",
    ] {
        assert!(items.iter().any(|item| item["label"] == name), "{name}");
    }
    let source = r#"component App inherits Window {
        SceneView3D { scene-grid: true; scene-grid-spacing: 0.5; scene-grid-color: #9db8dcac; }
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let invalid = source.replace("scene-grid-spacing: 0.5", "scene-grid-spacing: 20px");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn custom_camera_completes_projection_modes_and_validates_the_matrix_schema() {
    for (source, label) in [
        (
            r#"struct Lens { camera-kind: string }
           component App inherits Window { property <Lens> lens: Lens { camera-kind: "cus|" }; }"#,
            "custom",
        ),
        (
            r#"struct Lens { camera-clip-space: string }
           component App inherits Window { property <Lens> lens: Lens { camera-clip-space: "op|" }; }"#,
            "opengl",
        ),
        (
            r#"struct Lens { camera-fov-axis: string }
           component App inherits Window { property <Lens> lens: Lens { camera-fov-axis: "hor| }; }"#,
            "horizontal",
        ),
        (
            r#"struct Lens { camera-fov-axis: string }
           component App inherits Window { property <Lens> lens: Lens { camera-fov-axis: "ver|tical" }; }"#,
            "vertical",
        ),
        (
            "struct Matrix { m11: float } struct Lens { camera-projection: Matrix }
           component App inherits Window { property <Lens> lens: Lens { camera-pro| }; }",
            "camera-projection",
        ),
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| item["label"] == label),
            "{label}"
        );
    }
    let source = r#"
        struct Matrix { m11: float }
        struct Actor {
            id: string, mesh: string, x: float, y: float, z: float,
            scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
            color: color, camera-kind: string, camera-projection: Matrix,
        }
        export component App inherits Window {
            property <[Actor]> actors;
            out property <scenemodel3d> scene <- Scene3D.prepare(root.actors);
        }
    "#;
    let analysis = analysis::analyze(URI, source, None);
    assert!(analysis.diagnostics.values().flatten().any(|issue| {
        issue["message"].as_str().is_some_and(|text| {
            text.contains("camera-projection requires a float field named `m12`")
        })
    }));
}

#[test]
fn aim_functions_complete_and_check_camera_up_type() {
    let items = complete_at(
        "component App inherits Window { property <quaternion3d> pose: Quaternion3D.look-|",
    );
    for member in ["look-at", "look-rotation"] {
        assert!(items.iter().any(|item| item["label"] == member));
    }
    let text =
        "component App inherits Window { property <quaternion3d> pose: Quaternion3D.look-at(";
    let signature = completion::signature_help(text, (0, text.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Quaternion3D.look-at(from: point3d, target: point3d, up?: vector3d) -> quaternion3d"
    );
    let bad = r#"
        struct Actor {
            id: string, x: float, y: float, z: float,
            scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
            color: color, camera-up: point3d,
        }
        export component App inherits Window {
            property <[Actor]> actors;
            out property <scenemodel3d> scene <- Scene3D.prepare(root.actors);
        }
    "#;
    let analysis = analysis::analyze(URI, bad, None);
    assert!(analysis.diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|text| text.contains("requires a vector3d field named `camera-up`"))
    }));
}

#[test]
fn rotation_tracks_complete_and_report_bad_key_types() {
    for (source, label) in [
        (
            "component App inherits Window { property <rotationtr|",
            "rotationtrack3d",
        ),
        (
            "component App inherits Window { property <rotationtrack3d> track: Quaternion3D.tr|",
            "track",
        ),
        (
            "component App inherits Window { property <rotationtrack3d> track; property <float> secs: root.track.du| }",
            "duration",
        ),
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| item["label"] == label)
        );
    }
    let text = "component App inherits Window { property <quaternion3d> pose: Quaternion3D.sample(";
    let help = completion::signature_help(text, (0, text.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Quaternion3D.sample(track: rotationtrack3d, time: float) -> quaternion3d"
    );
    let invalid = r#"
        struct BadKey { time: float, orientation: vector3d }
        export component App inherits Window {
            property <[BadKey]> keys;
            out property <rotationtrack3d> track <- Quaternion3D.track(root.keys);
        }
    "#;
    let result = analysis::analyze(URI, invalid, None);
    assert!(result.diagnostics.values().flatten().any(|issue| {
        issue["message"].as_str().is_some_and(|message| {
            message.contains("requires a quaternion3d field named `orientation`")
        })
    }));
}

#[test]
fn volume_texture_completes_the_constructor_and_depth() {
    for (source, label) in [
        (
            "component App inherits Window { property <texturedata3|",
            "texturedata3d",
        ),
        (
            "component App inherits Window { property <texturedata3d> density <- TextureData3D.rgb|",
            "rgba8",
        ),
        (
            "component App inherits Window { property <texturedata3d> density; property <int> d <- root.density.de| }",
            "depth",
        ),
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| item["label"] == label),
            "{source}"
        );
    }
    let source =
        "component App inherits Window { property <texturedata3d> density <- TextureData3D.rgba8(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "TextureData3D.rgba8(width: int, height: int, depth: int, voxels: [int]) -> texturedata3d"
    );
    let invalid = r#"
        export component App inherits Window {
            property <texturedata3d> density <- TextureData3D.rgba8(1, 2, 3, true);
        }
    "#;
    assert!(
        analysis::analyze(URI, invalid, None)
            .diagnostics
            .values()
            .flatten()
            .any(|issue| {
                issue["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("expected intlist, found bool"))
            })
    );
}

#[test]
fn volume_sampler_completes_depth_addressing_and_validates_the_field_type() {
    let source = r#"
        struct Volume { data: texturedata3d, wrap-w: string, mip-filter: string }
        struct Pass { shader: string, buffers: [Volume] }
        component Demo inherits Window {
            property <texturedata3d> voxels;
            SceneView3D { scene-effects: [Pass {
                shader: "", buffers: [Volume { data: root.voxels, wrap-w: "mirror", mip-filter: "linear" }],
            }]; }
        }
    "#;
    let items = complete_at(&source.replace(r#""mirror""#, r#""mi|""#));
    assert!(
        items.iter().any(|item| item["label"] == "mirror"),
        "{items:?}"
    );
    let items = complete_at(&source.replace(r#"wrap-w: "mirror""#, "wrap-|"));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "wrap-w" && item["detail"] == "string"),
        "{items:?}"
    );
    let valid = analysis::analyze(URI, source, None);
    assert!(valid.diagnostics.get(URI).is_none_or(Vec::is_empty));
    let bad = source
        .replace("wrap-w: string", "wrap-w: int")
        .replace(r#"wrap-w: "mirror""#, "wrap-w: 1");
    assert!(
        analysis::analyze(URI, &bad, None)
            .diagnostics
            .values()
            .flatten()
            .any(|entry| {
                entry["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("wrap-w"))
            })
    );
}

#[test]
fn procedural_texture_types_complete_and_validate_pixel_models() {
    for (source, label) in [
        (
            "component App inherits Window { property <textureda|",
            "texturedata2d",
        ),
        (
            "component App inherits Window { property <texturedata2d> image: TextureData2D.rgb|",
            "rgba8",
        ),
        (
            "component App inherits Window { property <texturedata2d> image; property <int> w: root.image.wi| }",
            "width",
        ),
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| item["label"] == label),
            "{label}: {source}"
        );
    }
    let text =
        "component App inherits Window { property <texturedata2d> image: TextureData2D.rgba8(";
    let help = completion::signature_help(text, (0, text.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "TextureData2D.rgba8(width: int, height: int, pixels: [int]) -> texturedata2d"
    );
    let source = r#"
        export component App inherits Window {
            property <[int]> pixels: [10, 20, 30, 255];
            property <texturedata2d> image: TextureData2D.rgba8(1, 1, root.pixels);
            out property <bool> valid: root.image.valid;
        }
    "#;
    assert!(
        analysis::analyze(URI, source, None)
            .diagnostics
            .values()
            .all(Vec::is_empty)
    );
    let broken = source.replace("root.pixels);", "true);");
    assert!(
        analysis::analyze(URI, &broken, None)
            .diagnostics
            .values()
            .flatten()
            .any(|issue| {
                issue["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("expected intlist, found bool"))
            })
    );
}

#[test]
fn scene_instance_completions_include_the_address_and_affine_fields() {
    for (source, label, detail) in [
        (
            "component App inherits Window { property <instance3d> selection: Scene3D.instance-c|",
            "instance-camera",
            "instance3d",
        ),
        (
            "component App inherits Window { property <instance3d> selection; property <point3d> p: root.selection.o|",
            "origin",
            "point3d",
        ),
        (
            "component App inherits Window { property <instance3d> selection; property <vector3d> p: root.selection.axis-|",
            "axis-x",
            "vector3d",
        ),
        (
            "component App inherits Window { property <instance3d> selection; property <float> w: root.selection.data-|",
            "data-w",
            "float",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items.iter().any(|item| item["label"] == label
                && item["detail"]
                    .as_str()
                    .is_some_and(|value| value.contains(detail))),
            "{items:?}"
        );
    }
    let call = "component App inherits Window { property <instance3d> i: Scene3D.instance(";
    let hints = completion::signature_help(call, (0, call.len()), None);
    assert_eq!(
        hints["signatures"][0]["label"],
        "Scene3D.instance(objects: [record] | scenemodel3d, row-index: int, mesh-node-index: int, instance-index: int) -> instance3d"
    );
}

#[test]
fn hit3d_completion_exposes_world_local_and_nested_fields() {
    for (source, expected, detail) in [
        (
            "component App inherits Window { property <hit3d> hit: Scene3D.hit-c|",
            "hit-camera",
            "hit3d",
        ),
        (
            "component App inherits Window { property <hit3d> hit; property <string> id: root.hit.obj|",
            "object-id",
            "string",
        ),
        (
            "component App inherits Window { property <hit3d> hit; property <float> z: root.hit.normal.|",
            "z",
            "float",
        ),
        (
            "component App inherits Window { property <hit3d> hit; property <point3d> position: root.hit.loc|",
            "local-position",
            "point3d",
        ),
        (
            "component App inherits Window { property <vector3d> direction: Vector3D.ne|",
            "new",
            "vector3d",
        ),
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| item["label"] == expected
                    && item["detail"]
                        .as_str()
                        .is_some_and(|value| value.contains(detail))),
            "{source}"
        );
    }
    let source = "component App inherits Window { property <hit3d> p: Scene3D.ray-hit(";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        hint["signatures"][0]["label"],
        "Scene3D.ray-hit(objects: [record] | scenemodel3d, origin: point3d, direction: vector3d, max-distance: float, layer-mask?: int) -> hit3d"
    );
}

#[test]
fn hit_list_completion_and_signature_help_are_typed() {
    let type_template = "component App inherits Window { property <[hit3d]> hits: []; BODY";
    for (use_site, label, detail) in [
        (
            "out property <[hit3d]> picked: Scene3D.hit-all-c|",
            "hit-all-camera",
            "[hit3d]",
        ),
        (
            "VerticalLayout { for contact in root.hits: Text { text: contact.row-|",
            "row-index",
            "int",
        ),
        (
            "VerticalLayout { for contact in root.hits: Text { text: contact.instance-|",
            "instance-index",
            "int",
        ),
        (
            "VerticalLayout { for contact in root.hits: Text { text: contact.mesh-node-|",
            "mesh-node-index",
            "int",
        ),
        (
            "VerticalLayout { for contact in root.hits: Text { text: contact.ent|",
            "entering",
            "bool",
        ),
        (
            "out property <walkresult3d> movement: Scene3D.capsule-walk-r|",
            "capsule-walk-result",
            "walkresult3d",
        ),
        (
            "VerticalLayout { for contact in root.hits: Text { text: contact.normal.|",
            "z",
            "float",
        ),
    ] {
        let items = complete_at(&type_template.replace("BODY", use_site));
        assert!(
            items.iter().any(|item| item["label"] == label
                && item["detail"]
                    .as_str()
                    .is_some_and(|ty| ty.contains(detail))),
            "{items:?}"
        );
    }
    let source = "component App inherits Window { property <[hit3d]> hits: Scene3D.ray-hit-all(";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        hint["signatures"][0]["label"],
        "Scene3D.ray-hit-all(objects: [record] | scenemodel3d, origin: point3d, direction: vector3d, max-distance: float, layer-mask?: int) -> [hit3d]"
    );
}

#[test]
fn scene_hierarchy_record_fields_complete_with_their_types() {
    for (prefix, field, ty) in [
        ("par", "parent", "string"),
        ("vis", "visible", "bool"),
        ("opac", "opacity", "float"),
        ("pivot-", "pivot-x", "float"),
        ("camera-look-", "camera-look-at", "string"),
        ("camera-look-at-p", "camera-look-at-point", "point3d"),
        ("camera-u", "camera-up", "vector3d"),
        ("camera-clip-n", "camera-clip-normal", "vector3d"),
        ("camera-rev", "camera-reverse-depth", "bool"),
        ("camera-w", "camera-width", "float"),
        ("camera-le", "camera-left", "float"),
        ("camera-ri", "camera-right", "float"),
        ("camera-bo", "camera-bottom", "float"),
        ("camera-to", "camera-top", "float"),
        ("ani", "animation", "string"),
        ("animation-t", "animation-time", "float"),
        ("animation-l", "animation-loop", "bool"),
        ("animation-t", "animation-to", "string"),
        ("animation-to-t", "animation-to-time", "float"),
        ("animation-to-l", "animation-to-loop", "bool"),
        ("animation-b", "animation-blend", "float"),
        ("lod-o", "lod-of", "string"),
        ("lod-s", "lod-switch", "bool"),
        ("lod-max", "lod-max-size", "length"),
        ("lod-min", "lod-min-distance", "float"),
        ("camera-lod-", "camera-lod-bias", "float"),
        ("morph-w", "morph-weights", "PanelWeights"),
    ] {
        let source = format!("struct PanelWeights {{ extend: float }} struct Actor {{ parent: string, visible: bool, opacity: float, pivot-x: float, camera-look-at: string, camera-look-at-point: point3d, camera-up: vector3d, camera-clip-normal: vector3d, camera-reverse-depth: bool, camera-width: float, camera-left: float, camera-right: float, camera-bottom: float, camera-top: float, animation: string, animation-time: float, animation-loop: bool, animation-to: string, animation-to-time: float, animation-to-loop: bool, animation-blend: float, lod-switch: bool, lod-of: string, lod-max-size: length, lod-min-distance: float, camera-lod-bias: float, morph-weights: PanelWeights }} component App inherits Window {{
            property <Actor> node: Actor {{ {prefix}| }}
        }}");
        let items = complete_at(&source);
        let item = items
            .iter()
            .find(|item| item["label"] == field)
            .unwrap_or_else(|| panic!("missing {field}: {items:?}"));
        assert!(
            item["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains(ty)),
            "{item}"
        );
    }
}

#[test]
fn completes_authored_camera_kinds_in_partial_string_literals() {
    for source in [
        "struct Actor { camera-kind: string } component App { property <Actor> eye: Actor { camera-kind: \"fr|",
        "struct Actor { camera-kind: string } component App { property <Actor> eye: Actor { camera-kind: \"fr|ustum\" }; }",
    ] {
        let items = complete_at(source);
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["label"], "frustum");
        assert_eq!(items[0]["textEdit"]["newText"], "frustum");
    }
    assert!(complete_at("component App { property <string> camera-kind: \"fr|\"; }").is_empty());
}

#[test]
fn completes_a_partially_typed_named_morph_target() {
    let items = complete_at(
        "struct Weights { extend: float, target-0: float }
         struct Actor { morph-weights: Weights }
         component App inherits Window {
             property <Actor> model: Actor { morph-weights: Weights { ext| } };
         }",
    );
    assert!(items.iter().any(|item| {
        item["label"] == "extend"
            && item["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("float"))
    }));
}

#[test]
fn particle_instance_bindings_complete_named_sources_from_their_view() {
    for (links, binding) in [
        ("", r#"[Link { emitter: "sp|", model: root.empty }]"#),
        (
            r#"property <[Link]> links: [Link { emitter: "sp|", model: root.empty }];"#,
            "root.links",
        ),
    ] {
        let source = format!(
            r#"
            struct Emitter {{ emitter-id: string }}
            struct Link {{ emitter: string, model: scenemodel3d }}
            component App inherits Window {{
                property <scenemodel3d> empty;
                property <[Emitter]> emitters: [
                    Emitter {{ emitter-id: "sparks" }},
                    Emitter {{ emitter-id: "spin" }},
                    Emitter {{ emitter-id: "spin" }},
                    Emitter {{ emitter-id: "dust" }},
                ];
                {links}
                SceneView3D {{
                    particle-emitters: root.emitters;
                    particle-instance-models: {binding};
                }}
            }}
        "#
        );
        let items = complete_at(&source);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["label"], "sparks");
        assert_eq!(items[0]["textEdit"]["newText"], "sparks");
        let reference = source.replace("sp|", "sp|arks");
        let target = reference
            .replace("emitter-id: \"sparks\"", "emitter-id: \"|sparks\"")
            .replace("sp|arks", "sparks");
        assert_eq!(
            request_at("textDocument/definition", URI, &reference, None),
            location_at(URI, &target, "sparks")
        );
    }
}

#[test]
fn completes_the_prepared_scene_field_of_a_model_particle() {
    let items = complete_at(
        "struct Emitter { particle-model: string, particle-model-scene: scenemodel3d }
         component App inherits Window {
             property <Emitter> emitter: Emitter { particle-model-sc| };
         }",
    );
    assert!(items.iter().any(|item| {
        item["label"] == "particle-model-scene"
            && item["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("scenemodel3d"))
    }));
}

#[test]
fn async_geometry_status_and_options_are_visible_in_completion() {
    let scene = "component App inherits Window { property <string> status: Scene3D.geometry-st|; }";
    assert!(
        complete_at(scene)
            .iter()
            .any(|item| item["label"] == "geometry-status")
    );
    let shape = r#"struct Geometry { shape: string, text: string, asynchronous: bool }
        component App inherits Window {
            property <Geometry> geom: Geometry { shape: "text", asy| };
        }"#;
    assert!(
        complete_at(shape)
            .iter()
            .any(|item| item["label"] == "asynchronous" && item["detail"] == "bool")
    );
}

#[test]
fn completes_text_geometry_shape_and_its_scale_field() {
    let prefix = r#"struct Geometry { shape: string, text: string, font: Font, text-scale: float }
         component App inherits Window {
             property <Geometry> material: Geometry { "#;
    let shape = format!("{prefix}shape: \"te|\" }}; }}");
    assert!(
        complete_at(&shape)
            .iter()
            .any(|item| item["label"] == "text")
    );
    let field = format!("{prefix}text-sc| }}; }}");
    assert!(
        complete_at(&field)
            .iter()
            .any(|item| item["label"] == "text-scale" && item["detail"] == "float")
    );
}

#[test]
fn path_geometry_completes_shape_fields_and_named_surfaces() {
    let source = r##"
struct Outline { shape: string, path: string, path-scale: float, even-odd: bool }
struct Finish { base-color: color, slot: string }
struct Finishes { surface: Finish }
component App inherits Window {
    SceneView3D {
        Model3D {
            geometry: Outline { shape: SHAPE, path: "M 0 0 L 1 0 L 1 1 Z", FIELD };
            material-slots: Finishes { surface: Finish { base-color: #fff, slot: SLOT } };
        }
    }
}
"##;
    let source = |shape: &str, field: &str, slot: &str| {
        source
            .replace("SHAPE", shape)
            .replace("FIELD", field)
            .replace("SLOT", slot)
    };
    assert!(
        complete_at(&source("\"pa|\"", "path-scale: 1", "\"front\""))
            .iter()
            .any(|item| item["label"] == "path")
    );
    for (input, label, ty) in [
        ("path-sc", "path-scale", "float"),
        ("even-o", "even-odd", "bool"),
    ] {
        let items = complete_at(&source("\"path\"", &format!("{input}|"), "\"front\""));
        assert!(
            items
                .iter()
                .any(|item| item["label"] == label && item["detail"] == ty),
            "{items:?}"
        );
    }
    let items = complete_at(&source("\"path\"", "path-scale: 1", "\"|\""));
    for slot in ["front", "back", "side"] {
        assert!(items.iter().any(|item| item["label"] == slot), "{items:?}");
    }
    let input = source("\"path\"", "path-scale: 1, even-odd: true", "\"front\"");
    assert!(analysis::analyze(URI, &input, None).diagnostics.is_empty());
    let invalid = input
        .replace("path-scale: float", "path-scale: string")
        .replace("path-scale: 1", "path-scale: \"\"");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|diagnostic| {
            let message = diagnostic["message"].as_str().unwrap_or_default();
            message.contains("path-scale") && message.contains("float")
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn completes_authored_morph_delta_fields_and_types() {
    for (prefix, name, ty) in [
        ("ta", "target", "string"),
        ("ve", "vertex", "int"),
        ("po", "position", "vector3d"),
        ("no", "normal", "vector3d"),
        ("tan", "tangent", "vector3d"),
        ("bin", "binormal", "vector3d"),
        ("u", "u1", "float"),
        ("color-", "color-a", "float"),
    ] {
        let items = complete_at(&format!(
            "struct Vertex {{ position: point3d, tangent: vector3d }}
             struct Delta {{ target: string, vertex: int, position: vector3d, normal: vector3d, tangent: vector3d, binormal: vector3d, u1: float, color-a: float }}
             struct Geometry {{ vertices: [Vertex], morph-deltas: [Delta] }}
             component App inherits Window {{
                 property <Geometry> geo: Geometry {{ vertices: [], morph-deltas: [Delta {{ {prefix}| }}] }};
             }}"
        ));
        assert!(items.iter().any(|item| {
            item["label"] == name
                && item["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.contains(ty))
        }));
    }
}

#[test]
fn fog_volume_shapes_complete_in_record_literals() {
    let items = complete_at(
        r#"struct Mist { fog-shape: string }
        component App inherits Window {
            property <Mist> mist: Mist { fog-shape: "sp|" };
        }"#,
    );
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["label"], "sphere");
    assert_eq!(items[0]["textEdit"]["newText"], "sphere");
}

#[test]
fn fog_volume_records_complete_height_orientation_and_attachment_fields() {
    let source = r#"struct Mist {
            position: point3d, size: vector3d, density: float, color: color,
            yaw: float, pitch: float, roll: float,
            parent: string, parent-node: string,
            fog-height-enabled: bool, fog-height-start: float, fog-height-end: float,
        }
        component App inherits Window {
            property <Mist> mist: Mist { PREFIX };
        }"#;
    for (prefix, field, ty) in [
        ("fog-height-st|", "fog-height-start", "float"),
        ("fog-height-e|", "fog-height-enabled", "bool"),
        ("rol|", "roll", "float"),
        ("par|", "parent", "string"),
        ("parent-n|", "parent-node", "string"),
    ] {
        let items = complete_at(&source.replace("PREFIX", prefix));
        assert!(
            items
                .iter()
                .any(|item| item["label"] == field && item["detail"] == ty),
            "{field}: {items:?}"
        );
    }
}

#[test]
fn fog_volume_records_complete_spatial_noise_with_types() {
    let source = r#"struct Mist {
            position: point3d, size: vector3d, density: float, color: color,
            fog-noise-amount: float, fog-noise-scale: float, fog-noise-offset: vector3d,
        }
        component App inherits Window {
            property <Mist> mist: Mist { PREFIX };
        }"#;
    for (prefix, field, ty) in [
        ("fog-noise-a|", "fog-noise-amount", "float"),
        ("fog-noise-s|", "fog-noise-scale", "float"),
        ("fog-noise-o|", "fog-noise-offset", "vector3d"),
    ] {
        let items = complete_at(&source.replace("PREFIX", prefix));
        assert!(
            items
                .iter()
                .any(|item| item["label"] == field && item["detail"] == ty),
            "{field}: {items:?}"
        );
    }
}

#[test]
fn built_in_primitive_keys_and_material_slots_complete() {
    for field in ["mesh", "emitter-mesh", "particle-model"] {
        let source = format!(
            r#"struct Actor {{ FIELD: string }} component App inherits Window {{
                property <Actor> actor: Actor {{ FIELD: "primitive:c|" }};
            }}"#,
        )
        .replace("FIELD", field);
        let candidates = complete_at(&source);
        assert!(
            candidates
                .iter()
                .any(|item| item["label"] == "primitive:cylinder")
        );
        assert!(
            candidates
                .iter()
                .any(|item| item["label"] == "primitive:cone")
        );
    }
    let directory = workspace_fixture("primitive-slots");
    let file = directory.join("main.xr");
    let uri = workspace_file_uri(&file);
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let marked = r#"component App inherits Window { property <Actor> object: Actor {
        mesh: "primitive:cylinder",
        material-slots: Palette { cap: Style { slot: "t|" } }
    } }"#;
    let source = marked.replace('|', "");
    let (line, column) = analysis::Source::new(&source).coordinates(marked.find('|').unwrap());
    let values = completion::complete(&source, line, column, Some(&workspace));
    assert!(values.iter().any(|item| item["label"] == "top"));
}

#[test]
fn material_slot_selector_completion_uses_the_enclosing_mesh() {
    let directory =
        std::env::temp_dir().join(format!("xrack-material-slots-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("sample.gltf"),
        r##"{
        "asset":{"version":"2.0"},
        "materials":[{"name":"Trim"},{"name":"Body finish"},{"name":"#custom"}],
        "meshes":[{"primitives":[{"material":1},{}]}]
    }"##,
    )
    .unwrap();
    let file = directory.join("app.xr");
    let uri = workspace_file_uri(&file);
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let prefix = r#"component App inherits Window { property <Actor> model: Actor {
        mesh: @mesh-url("sample.gltf"),
        material-slots: Palette { paint: Style { slot: ""#;
    let options = completion::complete(
        prefix,
        2,
        prefix.lines().last().unwrap().len(),
        Some(&workspace),
    );
    for expected in ["#0", "#1", "#default", "Body finish", "name:#custom"] {
        assert!(
            options.iter().any(|item| item["label"] == expected),
            "{expected}: {options:?}"
        );
    }
    let asset_cursor =
        analysis::Source::new(prefix).coordinates(prefix.find("sample.gltf").unwrap());
    let hover = completion::query(
        "textDocument/hover",
        &uri,
        prefix,
        Some(asset_cursor),
        Some(&workspace),
    );
    let details = hover["contents"]["value"].as_str().unwrap();
    assert!(details.contains("#1  Body finish") && details.contains("#default  implicit material"));
    let independent = r#"component App inherits Window { property <Style> chosen: Style { slot: ""#;
    assert!(completion::complete(independent, 0, independent.len(), Some(&workspace)).is_empty());
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn authored_texture_maps_complete_wrapping_and_sampler_filtering() {
    let source = r#"struct Map { source: string, wrap-u: string, mip-filter: string, uv-set: int }
        struct Material { base-color-map: Map }
        component App inherits Window {
            property <Material> style: Material { base-color-map: Map { PREFIX } };
        }"#;
    for field in [
        "base-color-map",
        "metalness-map",
        "roughness-map",
        "specular-reflection-map",
        "height-map",
        "iridescence-map",
        "iridescence-thickness-map",
        "sheen-color-map",
        "sheen-roughness-map",
    ] {
        let source = source.replace("base-color-map", field);
        let wrapping = complete_at(&source.replace("PREFIX", r#"wrap-u: "mi|""#));
        assert!(
            wrapping.iter().any(|item| item["label"] == "mirror"),
            "{field}"
        );
        let filtering = complete_at(&source.replace("PREFIX", r#"mip-filter: "no|""#));
        assert!(
            filtering.iter().any(|item| item["label"] == "none"),
            "{field}"
        );
        let uv = complete_at(&source.replace("PREFIX", "uv-set: |"));
        assert!(uv.iter().any(|item| item["label"] == "0"), "{field}");
        assert!(uv.iter().any(|item| item["label"] == "1"), "{field}");
    }
    let live = source.replace("base-color-map", "base-item");
    let uv = complete_at(&live.replace("PREFIX", "uv-set: 1|"));
    assert_eq!(uv[0]["textEdit"]["newText"], "1");
    let expression = "component App inherits Window { property <string> map: @texture-url(";
    let help = completion::signature_help(expression, (0, expression.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "@texture-url(path: string literal, generate-mipmaps (optional)) -> string"
    );
}

#[test]
fn authored_scene_material_uses_typed_fields_and_alpha_options() {
    let source = r#"struct SurfaceStyle { roughness: float, alpha-mode: string }
        struct Actor { material: SurfaceStyle }
        component App inherits Window {
            property <Actor> model: Actor { material: SurfaceStyle { PREFIX } };
        }"#;
    let fields = complete_at(&source.replace("PREFIX", "roug|"));
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "roughness" && item["detail"] == "float")
    );
    let modes = complete_at(&source.replace("PREFIX", r#"alpha-mode: "bl|""#));
    assert!(modes.iter().any(|item| item["label"] == "blend"));
    let modes = complete_at(&source.replace("PREFIX", r#"alpha-mode: "def|""#));
    assert!(modes.iter().any(|item| item["label"] == "default"));
}

#[test]
fn filtered_picking_completes_row_and_subset_signatures() {
    let items =
        complete_at("component App inherits Window { property <hit3d> hit: Scene3D.hit-|; }");
    for name in [
        "hit-row",
        "hit-row-camera",
        "hit-subset",
        "hit-subset-camera",
    ] {
        assert!(items.iter().any(|item| item["label"] == name));
    }
    let source = "component App inherits Window { property <[hit3d]> hits: Scene3D.ray-hit-subset(";
    let signature = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Scene3D.ray-hit-subset(objects: [record] | scenemodel3d, origin: point3d, direction: vector3d, max-distance: float, rows: [int], layer-mask?: int) -> [hit3d]"
    );
}

#[test]
fn rectangle_picking_completes_both_camera_variants() {
    let items =
        complete_at("component App inherits Window { property <[int]> rows: Scene3D.pick-in-|; }");
    for name in ["pick-in-rect", "pick-in-rect-camera"] {
        assert!(items.iter().any(|item| item["label"] == name));
    }
    let source =
        "component App inherits Window { property <[int]> rows: Scene3D.pick-in-rect-camera(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.pick-in-rect-camera(objects: [record] | scenemodel3d, camera: string, viewport: point2d, start: point2d, end: point2d, layer-mask?: int) -> [int]"
    );
}

#[test]
fn closest_point_queries_offer_signatures_with_target_and_radius() {
    let items =
        complete_at("component App inherits Window { property <hit3d> hit: Scene3D.closest-|; }");
    for (member, target) in [
        ("closest-point", ""),
        ("closest-point-on", "object-id: string, "),
    ] {
        assert!(items.iter().any(|item| item["label"] == member));
        let source =
            format!("component App inherits Window {{ property <hit3d> hit: Scene3D.{member}(");
        let signature = completion::signature_help(&source, (0, source.len()), None);
        assert_eq!(
            signature["signatures"][0]["label"],
            format!(
                "Scene3D.{member}(objects: [record] | scenemodel3d, {target}origin: point3d, radius: float, layer-mask?: int) -> hit3d"
            )
        );
    }
}

#[test]
fn sphere_queries_complete_and_show_radius_and_layer_signatures() {
    let items =
        complete_at("component App inherits Window { property <hit3d> hit: Scene3D.sphere-|; }");
    for expected in ["sphere-cast", "sphere-overlap"] {
        assert!(items.iter().any(|item| item["label"] == expected));
    }
    let source = "component App inherits Window { property <hit3d> hit: Scene3D.sphere-cast(";
    let signature = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Scene3D.sphere-cast(objects: [record] | scenemodel3d, origin: point3d, direction: vector3d, max-distance: float, radius: float, layer-mask?: int) -> hit3d"
    );
}

#[test]
fn sphere_slide_completion_describes_displacement_and_returned_center() {
    let items = complete_at(
        "component App inherits Window { property <point3d> moved: Scene3D.sphere-s|; }",
    );
    assert!(items.iter().any(|item| item["label"] == "sphere-slide"));
    let source = "component App inherits Window { property <point3d> moved: Scene3D.sphere-slide(";
    let signature = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Scene3D.sphere-slide(objects: [record] | scenemodel3d, origin: point3d, displacement: vector3d, radius: float, layer-mask?: int) -> point3d"
    );
}

#[test]
fn sphere_walk_completion_describes_step_snap_and_slope() {
    let items = complete_at(
        "component App inherits Window { property <point3d> moved: Scene3D.sphere-w|; }",
    );
    assert!(items.iter().any(|item| item["label"] == "sphere-walk"));
    let source = "component App inherits Window { property <point3d> moved: Scene3D.sphere-walk(";
    let signature = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Scene3D.sphere-walk(objects: [record] | scenemodel3d, origin: point3d, displacement: vector3d, radius: float, step-height: float, snap-distance: float, max-slope: float, layer-mask?: int) -> point3d"
    );
}

#[test]
fn capsule_completion_offers_queries_and_segment_height() {
    let items = complete_at(
        "component App inherits Window { property <point3d> moved: Scene3D.capsule-|; }",
    );
    for name in [
        "capsule-cast",
        "capsule-overlap",
        "capsule-slide",
        "capsule-walk",
    ] {
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    let source = "component App inherits Window { property <point3d> moved: Scene3D.capsule-walk(";
    let signature = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Scene3D.capsule-walk(objects: [record] | scenemodel3d, origin: point3d, displacement: vector3d, radius: float, segment-height: float, step-height: float, snap-distance: float, max-slope: float, layer-mask?: int) -> point3d"
    );
}

#[test]
fn walk_result_completion_exposes_position_crossings_and_contacts() {
    for (source, name, detail) in [
        (
            "component App inherits Window { property <walkres|",
            "walkresult3d",
            "",
        ),
        (
            "component App inherits Window { property <walkresult3d> movement; property <float> z: root.movement.position.|",
            "z",
            "float",
        ),
        (
            "component App inherits Window { property <walkresult3d> movement; property <[hit3d]> events: root.movement.cr|",
            "crossings",
            "[hit3d]",
        ),
        (
            "component App inherits Window { property <walkresult3d> movement; property <bool> on-floor: root.movement.gro|",
            "grounded",
            "bool",
        ),
        (
            "component App inherits Window { property <walkresult3d> movement; property <bool> wall: root.movement.hit-w|",
            "hit-wall",
            "bool",
        ),
        (
            "component App inherits Window { property <walkresult3d> movement; property <bool> ceiling: root.movement.hit-c|",
            "hit-ceiling",
            "bool",
        ),
        (
            "component App inherits Window { property <walkresult3d> movement; property <[hit3d]> hits: root.movement.cont|",
            "contacts",
            "[hit3d]",
        ),
        (
            "component App inherits Window { property <walkresult3d> movement; property <hit3d> ground: root.movement.sup|",
            "support",
            "hit3d",
        ),
        (
            "component App inherits Window { property <walkresult3d> movement; property <vector3d> up: root.movement.support.no|",
            "normal",
            "vector3d",
        ),
        (
            "component App inherits Window { property <walkresult3d> movement: Scene3D.capsule-walk-w|",
            "capsule-walk-with-contacts",
            "walkresult3d",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items.iter().any(|item| item["label"] == name
                && (detail.is_empty()
                    || item["detail"]
                        .as_str()
                        .is_some_and(|ty| ty.contains(detail)))),
            "{items:?}"
        );
    }
    for name in ["capsule-walk-result", "capsule-walk-with-contacts"] {
        let source = format!(
            "component App inherits Window {{ property <walkresult3d> movement: Scene3D.{name}("
        );
        let signature = completion::signature_help(&source, (0, source.len()), None);
        assert_eq!(
            signature["signatures"][0]["label"],
            format!(
                "Scene3D.{name}(objects: [record] | scenemodel3d, origin: point3d, displacement: vector3d, radius: float, segment-height: float, step-height: float, snap-distance: float, max-slope: float, layer-mask?: int) -> walkresult3d"
            )
        );
    }
}

#[test]
fn capsule_supports_completes_the_column_probe_signature() {
    let items = complete_at(
        "component App inherits Window { property <[hit3d]> floors: Scene3D.capsule-sup|; }",
    );
    assert!(items.iter().any(|item| item["label"] == "capsule-supports"));
    let source =
        "component App inherits Window { property <[hit3d]> floors: Scene3D.capsule-supports(";
    let signature = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Scene3D.capsule-supports(objects: [record] | scenemodel3d, origin: point3d, depth: float, radius: float, segment-height: float, max-slope: float, limit: int, layer-mask?: int) -> [hit3d]"
    );
}

#[test]
fn capsule_trigger_completion_describes_a_continuous_segment() {
    let items = complete_at(
        "component App inherits Window { property <[hit3d]> hits: Scene3D.capsule-trigger-|; }",
    );
    for name in ["capsule-trigger-overlap", "capsule-trigger-crossings"] {
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    let source = "component App inherits Window { property <[hit3d]> hits: Scene3D.capsule-trigger-crossings(";
    let signature = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Scene3D.capsule-trigger-crossings(objects: [record] | scenemodel3d, from: point3d, to: point3d, radius: float, segment-height: float, layer-mask?: int) -> [hit3d]"
    );
}

#[test]
fn texture_url_completes_the_cubemap_mip_option() {
    let text = r#"component App inherits Window { SceneView3D {
        skybox-texture: @texture-url("sky_%p.png", generate-mip|);
    } }"#;
    let items = complete_at(text);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["textEdit"]["newText"], "generate-mipmaps");
}

#[test]
fn mesh_url_completes_automatic_lod_option() {
    let items = complete_at(
        r#"component App inherits Window { property <string> key: @mesh-url("model.glb", au|); }"#,
    );
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["textEdit"]["newText"], "auto-lod");
}

#[test]
fn mesh_url_completes_the_chart_option_after_lod() {
    let complete = |tail: &str| {
        complete_at(&format!(
            r#"component App inherits Window {{ property <string> key <- @mesh-url("model.glb", {tail}); }}"#
        ))
    };
    let options = complete("|");
    assert!(options.iter().any(|item| item["label"] == "lightmap-uv"));
    let after_lod = complete("auto-lod, lig|");
    assert_eq!(after_lod.len(), 1);
    assert_eq!(after_lod[0]["textEdit"]["newText"], "lightmap-uv");
    let after_chart = complete("lightmap-uv, |");
    assert_eq!(after_chart.len(), 1);
    assert_eq!(after_chart[0]["textEdit"]["newText"], "auto-lod");
}

#[test]
fn cubemap_face_paths_complete_and_link_independently() {
    let root = workspace_fixture("cubemap-faces");
    let directory = root.join("faces");
    std::fs::create_dir_all(&directory).unwrap();
    let names = xrack_parser::texture_source::CUBE_FACE_NAMES.map(|face| format!("sky_{face}.png"));
    for name in &names {
        std::fs::write(directory.join(name), []).unwrap();
    }
    let entry = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = entry.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let template = r#"component App inherits Window { SceneView3D { skybox-texture: @texture-url("SOURCE"); } }"#;
    let pattern = template.replace("SOURCE", "faces/sky_%p");
    let cursor = pattern.find("%p").unwrap() + 2;
    let items = completion::complete(&pattern, 0, cursor, Some(&workspace));
    assert!(
        items.iter().any(|item| item["label"] == "sky_%p.png"),
        "{items:?}"
    );

    let parts = names.each_ref().map(|name| format!("faces/{name}"));
    let list = template.replace("SOURCE", &parts.join(";"));
    let links = completion::document_links(&list, &workspace);
    assert_eq!(links.as_array().unwrap().len(), 6);
    for (link, name) in links.as_array().unwrap().iter().zip(&names) {
        assert_eq!(
            link["target"],
            workspace.uri(&directory.join(name)).unwrap()
        );
    }
    let cursor = list.find("sky_negx").unwrap() + "sky_neg".len();
    let end = list[cursor..].find(';').unwrap() + cursor;
    let items = completion::complete(&list, 0, cursor, Some(&workspace));
    let face = items
        .iter()
        .find(|item| item["label"] == "sky_negx.png")
        .unwrap();
    assert_eq!(face["textEdit"]["range"]["end"]["character"], end);
    let links =
        completion::document_links(&template.replace("SOURCE", "faces/sky_%p.png"), &workspace);
    assert_eq!(
        links[0]["target"],
        workspace.uri(&directory.join(&names[0])).unwrap()
    );
    std::fs::remove_file(directory.join(&names[5])).unwrap();
    let items = completion::complete(
        &pattern,
        0,
        cursor.min(pattern.find("%p").unwrap() + 2),
        Some(&workspace),
    );
    assert!(!items.iter().any(|item| item["label"] == "sky_%p.png"));
}

#[test]
fn scene_asset_urls_complete_and_link_local_resources() {
    let root = workspace_fixture("mesh-paths");
    let models = root.join("models");
    std::fs::create_dir_all(&models).unwrap();
    for file in [
        "room.glb",
        "roof.gltf",
        "room.bin",
        "room.obj",
        "room.hdr",
        "cube.ktx",
        "cube.ktx2",
        "room.wgsl",
        "room.png",
        "room.svg",
        "tile.webp",
    ] {
        std::fs::write(models.join(file), []).unwrap();
    }
    let uris = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = uris.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let shader =
        r#"component App inherits Window { SceneView3D { scene-effect: @shader-url("models/ro"#;
    let shaders = completion::complete(shader, 0, shader.len(), Some(&workspace));
    assert_eq!(shaders.len(), 1);
    assert_eq!(shaders[0]["textEdit"]["newText"], "room.wgsl");
    let complete_shader = shader.to_owned() + r#"om.wgsl"); } }"#;
    let links = completion::document_links(&complete_shader, &workspace);
    assert_eq!(
        links[0]["target"],
        workspace.uri(&models.join("room.wgsl")).unwrap()
    );
    let source = r#"component App inherits Window { property <string> mesh: @mesh-url("models/ro"#;
    let items = completion::complete(source, 0, source.len(), Some(&workspace));
    assert_eq!(
        items
            .iter()
            .map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        [
            Some("roof.gltf"),
            Some("room.glb"),
            Some("room.obj"),
            Some("room.png")
        ]
    );
    assert_eq!(items[1]["textEdit"]["newText"], "room.glb");
    let emitter = r#"struct Emitter { emitter-mesh: string } component App inherits Window { property <Emitter> emitter: Emitter { emitter-mesh: @mesh-url("models/ro"#;
    let items = completion::complete(emitter, 0, emitter.len(), Some(&workspace));
    assert!(items.iter().any(|item| item["label"] == "room.glb"));
    let model = emitter.replace("emitter-mesh", "particle-model");
    let items = completion::complete(&model, 0, model.len(), Some(&workspace));
    assert!(items.iter().any(|item| item["label"] == "room.glb"));
    let texture =
        r#"component App inherits Window { property <string> map: @texture-url("models/ro"#;
    let textures = completion::complete(texture, 0, texture.len(), Some(&workspace));
    assert_eq!(textures.len(), 1);
    assert_eq!(textures[0]["textEdit"]["newText"], "room.png");
    let complete_texture = texture.to_owned() + r#"om.png"); }"#;
    let links = completion::document_links(&complete_texture, &workspace);
    assert_eq!(
        links[0]["target"],
        workspace.uri(&models.join("room.png")).unwrap()
    );
    let webp = texture.replace("models/ro", "models/ti");
    let candidates = completion::complete(&webp, 0, webp.len(), Some(&workspace));
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0]["textEdit"]["newText"], "tile.webp");
    let complete_webp = webp + r#"le.webp"); }"#;
    assert_eq!(
        completion::document_links(&complete_webp, &workspace)[0]["target"],
        workspace.uri(&models.join("tile.webp")).unwrap()
    );
    for field in [
        "specular-map",
        "specular-color-map",
        "thickness-map",
        "anisotropy-map",
    ] {
        let source = format!(
            r#"struct Finish {{ {field}: string }} component App inherits Window {{
                property <Finish> finish: Finish {{ {field}: @texture-url("models/ro"#
        );
        let cursor = source.lines().last().unwrap().len();
        let items = completion::complete(&source, 1, cursor, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == "room.png"),
            "{field}: {items:?}"
        );
    }
    let source =
        r#"component App inherits Window { SceneView3D { environment: @environment-url("models/ro"#;
    let items = completion::complete(source, 0, source.len(), Some(&workspace));
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["textEdit"]["newText"], "room.hdr");
    let complete = source.to_owned() + r#"om.hdr"); } }"#;
    let links = completion::document_links(&complete, &workspace);
    assert_eq!(
        links[0]["target"],
        workspace.uri(&models.join("room.hdr")).unwrap()
    );
    let material = r#"struct Finish { light-probe: string } component App inherits Window {
        property <Finish> finish: Finish { light-probe: @environment-url("models/ro"#;
    let cursor = material.lines().last().unwrap().len();
    let items = completion::complete(material, 1, cursor, Some(&workspace));
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["textEdit"]["newText"], "room.hdr");
    let files = r#"component App inherits Window { SceneView3D { skybox-source: @environment-url("models/cu"#;
    let cubes = completion::complete(files, 0, files.len(), Some(&workspace));
    assert_eq!(cubes.len(), 2);
    for name in ["cube.ktx", "cube.ktx2"] {
        assert!(cubes.iter().any(|item| item["label"] == name));
        let completed = files.to_owned() + &name[2..] + r#""); } }"#;
        let links = completion::document_links(&completed, &workspace);
        assert_eq!(
            links[0]["target"],
            workspace.uri(&models.join(name)).unwrap()
        );
    }
    let skybox_texture =
        r#"component App inherits Window { SceneView3D { skybox-texture: @texture-url("models/"#;
    let items = completion::complete(skybox_texture, 0, skybox_texture.len(), Some(&workspace));
    assert_eq!(
        items
            .iter()
            .map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        [Some("cube.ktx"), Some("cube.ktx2")]
    );
    let linked_sky = skybox_texture.to_owned() + r#"cube.ktx2"); } }"#;
    assert_eq!(
        completion::document_links(&linked_sky, &workspace)[0]["target"],
        workspace.uri(&models.join("cube.ktx2")).unwrap()
    );
    let shader_texture = r#"struct Input { texture: string } component App inherits Window { property <Input> input: Input { texture: @texture-url("models/cu"#;
    let items = completion::complete(shader_texture, 0, shader_texture.len(), Some(&workspace));
    assert_eq!(
        items
            .iter()
            .map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        [Some("cube.ktx"), Some("cube.ktx2")]
    );
    let probe_texture = r#"struct Probe { position: point3d, box-size: vector3d, texture: string } component App inherits Window { SceneView3D { reflection-probes: [Probe { texture: @texture-url("models/"#;
    let probes = completion::complete(probe_texture, 0, probe_texture.len(), Some(&workspace));
    assert_eq!(
        probes
            .iter()
            .map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        [Some("cube.ktx"), Some("cube.ktx2")]
    );
    let linked_probe = probe_texture.to_owned() + r#"cube.ktx2") }]; } }"#;
    assert_eq!(
        completion::document_links(&linked_probe, &workspace)[0]["target"],
        workspace.uri(&models.join("cube.ktx2")).unwrap()
    );
    let linked_texture = shader_texture.to_owned() + r#"be.ktx2"); } }"#;
    assert_eq!(
        completion::document_links(&linked_texture, &workspace)[0]["target"],
        workspace.uri(&models.join("cube.ktx2")).unwrap()
    );
    let source =
        r#"component App inherits Window { SceneView3D { scene-lut: @image-url("models/ro"#;
    let items = completion::complete(source, 0, source.len(), Some(&workspace));
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["textEdit"]["newText"], "room.png");
    let complete = source.to_owned() + r#"om.png"); } }"#;
    let links = completion::document_links(&complete, &workspace);
    assert_eq!(
        links[0]["target"],
        workspace.uri(&models.join("room.png")).unwrap()
    );
    let members = complete_at("component App inherits Window { SceneView3D { scene-lut| } }");
    for expected in ["scene-lut", "scene-lut-size", "scene-lut-strength"] {
        assert!(
            members.iter().any(|item| item["label"] == expected),
            "{expected}"
        );
    }

    let source = r#"struct Emitter { sprite: image } component App inherits Window { property <Emitter> effect: Emitter { sprite: @image-url("models/ro"#;
    let items = completion::complete(source, 0, source.len(), Some(&workspace));
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["textEdit"]["newText"], "room.png");
    let complete = source.to_owned() + r#"om.png") }; }"#;
    let links = completion::document_links(&complete, &workspace);
    assert_eq!(
        links[0]["target"],
        workspace.uri(&models.join("room.png")).unwrap()
    );
    let source = source.replace("sprite", "color-table");
    let items = completion::complete(&source, 0, source.len(), Some(&workspace));
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["textEdit"]["newText"], "room.png");
}

#[test]
fn png_mesh_resource_links_and_displays_heightfield_dimensions() {
    let root = workspace_fixture("heightfield-hover");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = workspace.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let mut header = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    header.extend(64u32.to_be_bytes());
    header.extend(32u32.to_be_bytes());
    header.extend([16, 0, 0, 0, 0]);
    let png = root.join("ridge.png");
    std::fs::write(&png, header).unwrap();
    let source = r#"component App inherits Window { title <- @mesh-url("ridge.png"); }"#;
    let offset = source.find("ridge").unwrap();
    let hover = completion::query(
        "textDocument/hover",
        &uri,
        source,
        Some(analysis::Source::new(source).coordinates(offset)),
        Some(&workspace),
    );
    assert!(
        hover["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("64 × 32 samples · 16-bit grayscale")
    );
    let links = completion::document_links(source, &workspace);
    assert_eq!(links[0]["target"], workspace.uri(&png).unwrap());
}

#[test]
fn host_mesh_asset_type_completes_and_is_checked_as_a_scene_field() {
    let completed = complete_at("component App inherits Window { in property <mesha|> asset; }");
    assert!(completed.iter().any(|item| item["label"] == "meshasset3d"));
    let source = r#"struct Actor {
        id: string, x: float, y: float, z: float,
        scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
        color: color, mesh-asset: meshasset3d,
    }
    export component App inherits Window {
        in property <meshasset3d> asset;
        SceneView3D {
            model <- [Actor {
                id: "asset", x: 0, y: 0, z: 0, scale-x: 1, scale-y: 1, scale-z: 1,
                yaw: 0, pitch: 0, roll: 0, color: #fff, mesh-asset: root.asset,
            }];
        }
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let invalid = source
        .replace("mesh-asset: meshasset3d", "mesh-asset: string")
        .replace("root.asset", r#""""#);
    let errors = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        errors.values().flatten().any(|error| {
            let message = error["message"].as_str().unwrap_or_default();
            message.contains("mesh-asset") && message.contains("meshasset3d")
        }),
        "{errors:?}"
    );
}

#[test]
fn ktx_asset_hover_distinguishes_2d_images_from_cubemaps() {
    let root = workspace_fixture("ktx-asset-hover");
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (name, resource, version, faces, expected) in [
        (
            "card.ktx",
            "@texture-url",
            1,
            1,
            "KTX 2D texture · 16 × 16 · 3 authored mip levels · GPU blocks",
        ),
        (
            "room.ktx2",
            "@environment-url",
            2,
            6,
            "KTX2 cubemap · 16 × 16 · 3 authored mip levels · Zstandard",
        ),
    ] {
        let mut bytes = [0; 64];
        let (signature, offsets) = if version == 1 {
            bytes[12..16].copy_from_slice(&[4, 3, 2, 1]);
            (b"\xABKTX 11\xBB\r\n\x1A\n", [36, 40, 52, 56])
        } else {
            bytes[12..16].copy_from_slice(&37u32.to_le_bytes());
            bytes[44..48].copy_from_slice(&2u32.to_le_bytes());
            (b"\xABKTX 20\xBB\r\n\x1A\n", [20, 24, 36, 40])
        };
        bytes[..12].copy_from_slice(signature);
        for (offset, value) in offsets.into_iter().zip([16u32, 16, faces, 3]) {
            let word = if version == 1 {
                value.to_be_bytes()
            } else {
                value.to_le_bytes()
            };
            bytes[offset..offset + 4].copy_from_slice(&word);
        }
        std::fs::write(root.join(name), bytes).unwrap();
        let syntax = format!(
            "component App inherits Window {{ property <string> source: {resource}(\"{name}\"); }}"
        );
        let position = analysis::Source::new(&syntax).coordinates(syntax.find(name).unwrap());
        let hover = completion::query(
            "textDocument/hover",
            &uri,
            &syntax,
            Some(position),
            Some(&workspace),
        );
        assert_eq!(hover["contents"]["value"], expected);
    }
}

#[test]
fn obj_asset_links_hover_and_material_slot_completion() {
    let root = workspace_fixture("obj-hover");
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let obj = root.join("panel.obj");
    std::fs::write(&obj, "\u{feff}v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\nusemtl Trim\nf 1 2 3 # comment\nusemtl Unused\n").unwrap();
    let complete =
        r#"component App inherits Window { property <string> mesh <- @mesh-url("panel.obj"); }"#;
    let hover = completion::query(
        "textDocument/hover",
        &uri,
        complete,
        Some(analysis::Source::new(complete).coordinates(complete.find("panel.obj").unwrap())),
        Some(&workspace),
    );
    let description = hover["contents"]["value"].as_str().unwrap();
    assert!(description.contains("3 vertices · 2 faces"));
    assert!(description.contains("#0  Trim"));
    assert!(description.contains("#default  implicit material"));
    assert!(!description.contains("Unused"));
    assert_eq!(
        completion::document_links(complete, &workspace)[0]["target"],
        workspace.uri(&obj).unwrap()
    );

    let partial = r#"component App inherits Window { property <Actor> model: Actor {
        mesh: @mesh-url("panel.obj"), material-slots: Palette { paint: Style { slot: ""#;
    let options = completion::complete(
        partial,
        1,
        partial.lines().last().unwrap().len(),
        Some(&workspace),
    );
    for label in ["#0", "#default", "Trim"] {
        assert!(
            options.iter().any(|item| item["label"] == label),
            "{label}: {options:?}"
        );
    }
    assert!(!options.iter().any(|item| item["label"] == "Unused"));
}

#[test]
fn names_glb_animation_clips_in_record_bindings() {
    let root = workspace_fixture("mesh-clip-values");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = workspace.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let mut json =
        br#"{"animations":[{"name":"Slide"},{"name":"Step"},{},{"name":"Step"},{"name":"Morph","channels":[{"target":{"path":"weights"}}]}]}"#.to_vec();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let mut bytes = b"glTF".to_vec();
    bytes.extend(2u32.to_le_bytes());
    bytes.extend((20u32 + json.len() as u32).to_le_bytes());
    bytes.extend((json.len() as u32).to_le_bytes());
    bytes.extend(b"JSON");
    bytes.extend(json);
    std::fs::write(root.join("rig.glb"), bytes).unwrap();
    let source = r#"component App inherits Window { property <Actor> mesh <- Actor {
        animation: "S|", mesh: @mesh-url("rig.glb")
    }; }"#;
    let marker = source.find('|').unwrap();
    let source = source.replace('|', "");
    let (line, column) = analysis::Source::new(&source).coordinates(marker);
    let items = completion::complete(&source, line, column, Some(&workspace));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["textEdit"]["newText"], "Slide");
    let mut source = source;
    source.replace_range(marker - 1..marker, "M");
    let items = completion::complete(&source, line, column, Some(&workspace));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["textEdit"]["newText"], "Morph");
    source.replace_range(marker - 1..marker, "#");
    let (line, column) = analysis::Source::new(&source).coordinates(marker);
    let items = completion::complete(&source, line, column, Some(&workspace));
    assert_eq!(
        items
            .iter()
            .filter_map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        ["#1", "#2", "#3"]
    );
    let incomplete = r#"component App inherits Window { property <Actor> mesh: Actor {
        mesh: @mesh-url("rig.glb"), animation-to: "Sl"#;
    let (line, column) = analysis::Source::new(incomplete).coordinates(incomplete.len());
    let items = completion::complete(incomplete, line, column, Some(&workspace));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["textEdit"]["newText"], "Slide");
}

#[test]
fn camera_selector_completion_uses_the_rig_in_the_current_component() {
    let root = workspace_fixture("mesh-camera-values");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = workspace.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (file, name) in [("first.gltf", "Hero"), ("second.gltf", "Other")] {
        std::fs::write(
            root.join(file),
            serde_json::json!({
                "nodes": [{"camera":0, "name":name}], "cameras": [{"type":"perspective"}]
            })
            .to_string(),
        )
        .unwrap();
    }
    let marked = r#"
        component Other inherits Window {
            property <[Actor]> scene <- [Actor { id: "rig", mesh: @mesh-url("second.gltf") }];
        }
        component App inherits Window {
            property <[Actor]> scene <- [Actor { id: "rig", mesh: @mesh-url("first.gltf") }];
            SceneView3D { model <- root.scene; camera <- "rig/|"; }
        }
    "#;
    let text = marked.replace('|', "");
    let (line, column) = analysis::Source::new(&text).coordinates(marked.find('|').unwrap());
    let items = completion::complete(&text, line, column, Some(&workspace));
    assert_eq!(
        items
            .iter()
            .filter_map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        ["rig/#0", "rig/Hero"]
    );
    assert_eq!(items[1]["textEdit"]["newText"], "rig/Hero");
}

#[test]
fn glb_hover_lists_texture_samplers_and_material_metadata_without_binary_data() {
    let root = workspace_fixture("mesh-morph-hover");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = workspace.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();

    let mut json = br#"{"extensionsUsed":["KHR_texture_transform"],"nodes":[{"camera":0,"name":"Hero"},{"camera":1},{"camera":1}],"cameras":[{"type":"perspective"},{"type":"orthographic","name":"Duplicate"}],"extensions":{"KHR_lights_punctual":{"lights":[{"type":"point","name":"Fill"},{"type":"spot"}]}},"materials":[
        {"extensions":{"KHR_materials_clearcoat":{},"KHR_materials_unknown":{}}},
        {"extensions":{"KHR_materials_clearcoat":{},"KHR_materials_emissive_strength":{},"KHR_materials_ior":{},"KHR_materials_specular":{},"KHR_materials_transmission":{},"KHR_materials_volume":{},"KHR_materials_dispersion":{},"KHR_materials_iridescence":{},"KHR_materials_sheen":{}}}
    ],"meshes":[
        {"primitives":[{"targets":[{},{}]}],"extras":{"targetNames":["extend","retract"]}},
        {"primitives":[{"targets":[{},{}]}],"extras":{"targetNames":["blink","blink"]}},
        {"primitives":[{"targets":[{}]}],"extras":[123]}
    ],"textures":[{"sampler":0},{"sampler":1},{}],
    "samplers":[{"minFilter":9985},{"minFilter":9728}]}"#
        .to_vec();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let size: u32 = 24 * 1024 * 1024;
    let mesh = root.join("face.glb");
    let mut bytes = b"glTF".to_vec();
    bytes.extend(2u32.to_le_bytes());
    bytes.extend(size.to_le_bytes());
    bytes.extend((json.len() as u32).to_le_bytes());
    bytes.extend(b"JSON");
    bytes.extend(json);
    std::fs::write(&mesh, bytes).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(mesh)
        .unwrap()
        .set_len(size.into())
        .unwrap();

    let marked = r#"component App inherits Window { title <- @mesh-url("fac|e.glb"); }"#;
    let text = marked.replace('|', "");
    let cursor = analysis::Source::new(&text).coordinates(marked.find('|').unwrap());
    let hover = completion::query(
        "textDocument/hover",
        &uri,
        &text,
        Some(cursor),
        Some(&workspace),
    );
    assert_eq!(hover["contents"]["kind"], "plaintext");
    assert_eq!(
        hover["contents"]["value"],
        "glTF morph targets for morph-weights\n\nMesh #0\ntarget-0  extend\ntarget-1  retract\n\nMesh #1\ntarget-0\ntarget-1\n\nMesh #2\ntarget-0\n\nglTF material extensions\nKHR_materials_clearcoat\nKHR_materials_emissive_strength\nKHR_materials_ior\nKHR_materials_specular\nKHR_materials_transmission\nKHR_materials_volume\nKHR_materials_dispersion\nKHR_materials_iridescence\nKHR_materials_sheen\n\nglTF texture coordinates\nKHR_texture_transform (offset, rotation, scale, UV set)\n\nglTF camera nodes (use row-id/selector)\n#0  perspective  Hero\n#1  orthographic\n#2  orthographic\n\nglTF punctual lights\nLight #0  point  Fill\nLight #1  spot\n\nglTF texture minification\nTexture #0  LINEAR_MIPMAP_NEAREST\nTexture #1  NEAREST\nTexture #2  LINEAR_MIPMAP_LINEAR (XRack default)"
    );
}

#[test]
fn standard_library_completion_and_signature_help_use_the_shared_catalog() {
    for &namespace in xrack_parser::builtins::NAMESPACES {
        let items = complete_at(&format!(
            "component App inherits Window {{ title: {namespace}.|"
        ));
        for function in xrack_parser::builtins::FUNCTIONS
            .iter()
            .filter(|function| function.namespace == namespace && function.result.is_some())
        {
            assert!(
                items.iter().any(|item| item["label"] == function.member
                    && item["detail"] == function.signature()),
                "missing {}.{}",
                function.namespace,
                function.member
            );
        }
    }

    let source =
        "component App inherits Window { title: Strings.format(\"{}\", Math.clamp(2px, 0px, ";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        hint["signatures"][0]["label"],
        "Math.clamp(value: T, min: T, max: T) -> T"
    );
    assert_eq!(hint["activeParameter"], 2);

    let source = "component App inherits Window { background: Colors.rgba(255, 0, 32, ";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        hint["signatures"][0]["label"],
        "Colors.rgba(red: int, green: int, blue: int, alpha: float) -> color"
    );
    assert_eq!(hint["activeParameter"], 3);

    let source = "component App inherits Window { width: I18n.parse-number(root.input, ";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        hint["signatures"][0]["label"],
        "I18n.parse-number(text: string, fallback: float) -> float"
    );
    assert_eq!(hint["activeParameter"], 1);

    let source = "component App inherits Window { out property <Date> result: Dates.add-months(root.input, -1, ";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        hint["signatures"][0]["label"],
        "Dates.add-months(date: Date, months: int, fallback: Date) -> Date"
    );
    assert_eq!(hint["activeParameter"], 2);

    let weekday = request_at(
        "textDocument/hover",
        URI,
        "component App inherits Window { out property <int> weekday: Dates.week|day(Date { year: 2024, month: 2, day: 29 }); }",
        None,
    );
    assert!(
        weekday["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("Monday (1) through Sunday (7)")
    );

    let invalid =
        "component App inherits Window { out property <bool> valid <- Dates.is-valid(2); }";
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(
        diagnostics[URI][0]["message"]
            .as_str()
            .unwrap()
            .contains("expected date, found int")
    );

    let locale = request_at(
        "textDocument/hover",
        URI,
        "component App inherits Window { title: I18n.lo|cale(); }",
        None,
    );
    assert!(
        locale["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("negotiated catalog locale")
    );

    let invalid = "component App inherits Window { title <- I18n.locale(1); }";
    let diagnostic = &analysis::analyze(URI, invalid, None).diagnostics[URI][0];
    let start = invalid.find("I18n.locale").unwrap();
    assert_eq!(
        diagnostic["range"],
        analysis::Source::new(invalid).range(start, start + "I18n.locale".len())
    );
    assert!(
        diagnostic["message"]
            .as_str()
            .unwrap()
            .contains("expects 0 arguments")
    );

    let hover = request_at(
        "textDocument/hover",
        URI,
        "component App inherits Window { title: Strings.character-co|unt(\"👩‍💻\"); }",
        None,
    );
    assert!(
        hover["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("Unicode grapheme")
    );

    let argument = complete_at(
        "component App inherits Window { button := Button { clicked => { Log.write((LogLe|",
    );
    assert!(argument.iter().any(|item| item["label"] == "LogLevel"));
    let shadowed =
        complete_at("component App inherits Window { Model := Rectangle {} title: Model.|");
    assert!(!shadowed.iter().any(|item| item["label"] == "count"));
}

#[test]
fn element_receivers_shadow_builtin_namespaces() {
    let source = r#"component Operations inherits Rectangle {
        pure callback round(value: int) -> int;
        round(value) => { value + 1 }
    }
    export component App inherits Window {
        Math := Operations {}
        title <- Strings.format("{}", Math.round(2));
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    assert_eq!(
        request_at(
            "textDocument/definition",
            URI,
            &source.replace("Math.round", "Math.ro|und"),
            None,
        ),
        location_at(
            URI,
            &source.replace("callback round", "callback |round"),
            "round"
        ),
    );
    let items = complete_at(&source.replace("Math.round(2)", "Math.|"));
    assert!(items.iter().any(|item| item["label"] == "round"));
    assert!(!items.iter().any(|item| item["label"] == "pi"));
    let offset = source.find("Math.round(2)").unwrap() + "Math.round(".len();
    let hint = completion::signature_help(
        source,
        analysis::Source::new(source).coordinates(offset),
        None,
    );
    assert_eq!(hint["signatures"][0]["label"], "round(value: int) -> int");
    let invalid = source.replace("Math.round(2)", "Math.pi");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn builtin_signatures_work_in_incomplete_buffers_and_diagnostics_cover_function_names() {
    for (call, parameter, signature) in [
        (
            "Log.write(LogLevel.debug, ",
            1,
            "Log.write(level: LogLevel, message: string)",
        ),
        (
            "Log.debug(Strings.format(\"{}\", ",
            1,
            "Strings.format(template: string literal, values...) -> string",
        ),
        ("Log.info(", 0, "Log.info(message: string)"),
        ("Math.round(", 0, "Math.round(value: int | float) -> int"),
        (
            "Math.bit-and(1, ",
            1,
            "Math.bit-and(left: int, right: int) -> int",
        ),
        (
            "Math.bit-or(",
            0,
            "Math.bit-or(left: int, right: int) -> int",
        ),
        (
            "@tr(\"welcome\", ",
            1,
            "@tr(id: string literal, named arguments...) -> string",
        ),
        (
            "@linear-gradient(90deg, ",
            1,
            "@linear-gradient(angle: degrees, color stops...) -> brush",
        ),
        (
            "@image-url(",
            0,
            "@image-url(path: string literal, nine-slice(...) (optional)) -> image",
        ),
        (
            "@mesh-url(",
            0,
            "@mesh-url(path: string literal, auto-lod (optional), lightmap-uv (optional)) -> string",
        ),
        (
            "@environment-url(",
            0,
            "@environment-url(path: string literal) -> string",
        ),
        (
            "@shader-url(",
            0,
            "@shader-url(path: string literal) -> string",
        ),
        (
            "@sky-shader-url(",
            0,
            "@sky-shader-url(path: string literal) -> string",
        ),
    ] {
        let text =
            format!("component Demo inherits Window {{ button := Button {{ clicked => {{ {call}");
        let source = analysis::Source::new(&text);
        let hint = completion::signature_help(&text, source.coordinates(text.len()), None);
        assert_eq!(hint["signatures"][0]["label"], signature);
        assert_eq!(hint["activeParameter"], parameter);
        assert_eq!(hint["signatures"][0]["documentation"]["kind"], "markdown");
        if call == "@shader-url(" {
            let help = hint["signatures"][0]["documentation"]["value"].to_string();
            assert!(
                help.contains("scene_effect_vertex")
                    && help.contains("XrEffectVertex")
                    && help.contains("effect_uniforms")
                    && help.contains("scene_effect_frame")
                    && help.contains("scene_effect_delta_time")
                    && help.contains("scene-effect-uniforms")
                    && help.contains("scene_surface")
                    && help.contains("scene_buffer_world_position")
                    && help.contains("scene_view_matrix")
                    && help.contains("scene_projection_matrix")
                    && help.contains("scene_inverse_projection_matrix"),
                "{help}"
            );
        }
    }

    for (call, expected) in [
        (
            r#"Log.write("missing level");"#,
            "expects a level and a message",
        ),
        (r#"Log.unknown("message");"#, "unknown built-in function"),
    ] {
        let text = format!(
            "component Demo inherits Window {{ button := Button {{ clicked => {{ {call} }} }} }}"
        );
        let diagnostic = &analysis::analyze(URI, &text, None).diagnostics[URI][0];
        let start = text.find("Log.").unwrap();
        let end = start + call.find('(').unwrap();
        assert_eq!(diagnostic["code"], "semantic");
        assert_eq!(
            diagnostic["range"],
            analysis::Source::new(&text).range(start, end)
        );
        assert!(diagnostic["message"].as_str().unwrap().contains(expected));
    }
}

#[test]
fn definition_respects_scope_and_keeps_working_before_the_file_parses() {
    const SOURCE: &str = concat!(
        "component Demo inherits Window {\r\n",
        "  property <int> count: 0;\r\n",
        "  callback change(count: int);\r\n",
        "  change(count) => { root.count += count; }\r\n",
        "  for item[index] in root.count : row := Text { text: \"中🙂\" + index + item; }\r\n",
        "  Text { text: row.text + root.count + ",
    );
    for (reference, declaration, name) in [
        ("root.|count +", "<int> |count: 0", "count"),
        ("+= co|unt;", "change(|count) =>", "count"),
        ("+ |index +", "item[|index]", "index"),
        ("+ it|em;", "for |item", "item"),
        ("ro|w.text", ": |row :=", "row"),
        ("  ch|ange(count) =>", "callback |change(", "change"),
    ] {
        let clean = reference.replace('|', "");
        let target = SOURCE.replace(&declaration.replace('|', ""), declaration);
        assert_eq!(
            request_at(
                "textDocument/definition",
                URI,
                &SOURCE.replacen(&clean, reference, 1),
                None
            ),
            location_at(URI, &target, name),
            "{reference}"
        );
    }
    let hover = request_at(
        "textDocument/hover",
        URI,
        &SOURCE.replace("+ index +", "+ in|dex +"),
        None,
    );
    assert!(
        hover["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("index: int")
    );
    let highlights = request_at(
        "textDocument/documentHighlight",
        URI,
        &SOURCE.replace("+= count;", "+= co|unt;"),
        None,
    );
    assert_eq!(highlights.as_array().unwrap().len(), 2);
}

#[test]
fn definition_follows_import_aliases_inheritance_and_nested_record_fields() {
    let uri = fixture_uri("entry.xr");
    let card_uri = fixture_uri("Card%20%E4%B8%AD.xr");
    let base_uri = fixture_uri("base.xr");
    let card = concat!(
        "import { Parent } from \"base.xr\";\n",
        "export struct CardData { address: Address }\n",
        "struct Address { city: string }\n",
        "export component Card inherits Parent { in property <CardData> data; }",
    );
    let base = "export component Parent inherits Rectangle { in property <int> points; property <int> hidden; callback reset; }";
    let workspace = completion::Workspace::new(
        &uri,
        [(card_uri.as_str(), card), (base_uri.as_str(), base)].into_iter(),
    )
    .unwrap();
    let prefix = "import { Card as Tile, CardData as Data } from \"Card 中.xr\";\n";
    for (line, target, name) in [
        (
            "component Demo inherits Ti|le {",
            location_at(
                &card_uri,
                &card.replace("component Card", "component |Card"),
                "Card",
            ),
            "Tile",
        ),
        (
            "component Demo inherits Window { item := Tile {} Text { text: item.po|ints;",
            location_at(&base_uri, &base.replace("> points", "> |points"), "points"),
            "points",
        ),
        (
            "component Demo inherits Window { property <[Da|ta]> items;",
            location_at(
                &card_uri,
                &card.replace("struct CardData", "struct |CardData"),
                "CardData",
            ),
            "Data",
        ),
        (
            "component Demo inherits Window { item := Tile {} Text { text: item.data.address.ci|ty;",
            location_at(&card_uri, &card.replace("{ city:", "{ |city:"), "city"),
            "city",
        ),
        (
            "component Demo inherits Window { item := Tile {} Button { clicked => { item.re|set();",
            location_at(
                &base_uri,
                &base.replace("callback reset", "callback |reset"),
                "reset",
            ),
            "reset",
        ),
    ] {
        assert_eq!(
            request_at(
                "textDocument/definition",
                &uri,
                &format!("{prefix}{line}"),
                Some(&workspace)
            ),
            target,
            "{name}"
        );
    }
    assert_eq!(
        request_at(
            "textDocument/definition",
            &uri,
            &format!(
                "{prefix}component Demo inherits Window {{ item := Tile {{}} Text {{ text: item.hid|den;"
            ),
            Some(&workspace),
        ),
        Value::Null
    );
    assert_eq!(
        request_at(
            "textDocument/definition",
            &uri,
            &prefix.replace("as Tile", "as Ti|le"),
            Some(&workspace)
        ),
        location_at(
            &card_uri,
            &card.replace("component Card", "component |Card"),
            "Card"
        ),
    );
}

#[test]
fn semantic_tokens_report_context_and_utf16_deltas() {
    let text = concat!(
        "struct address { city: string }\n",
        "component Demo inherits Window {\r\n",
        "  property <[address]> people;\n",
        "  pure callback format(value: address) -> string;\n",
        "  format(value) => { \"🙂\" + value.city }\n",
        "  Text { wrap: TextWrap.word-wrap; text: \"people\"; } // Window\n",
        "  Button { clicked => { Log.write(LogLevel.info, Strings.format(\"{}\", 1)); } }\n",
        "  SceneView3D { probe := Model3D {} }\n",
        "  out property <string> reference <- probe.node-reference;\n",
    );
    let legend = completion::legend();
    let response = completion::query("textDocument/semanticTokens/full", URI, text, None, None);
    let data = response["data"].as_array().unwrap();
    let mut previous = (0, 0);
    let source = analysis::Source::new(text);
    let tokens: Vec<_> = data
        .chunks_exact(5)
        .map(|token| {
            let number = |i: usize| token[i].as_u64().unwrap() as usize;
            previous.0 += number(0);
            previous.1 = if number(0) == 0 {
                previous.1 + number(1)
            } else {
                number(1)
            };
            let start = source.offset_at(previous.0, previous.1).unwrap();
            let end = source
                .offset_at(previous.0, previous.1 + number(2))
                .unwrap();
            (
                &text[start..end],
                legend["tokenTypes"][number(3)].as_str().unwrap(),
                number(4),
            )
        })
        .collect();
    for expected in [
        ("address", "struct", 1),
        ("address", "struct", 0),
        ("string", "type", 4),
        ("Window", "class", 4),
        ("people", "property", 1),
        ("format", "function", 1),
        ("value", "parameter", 1),
        ("value", "parameter", 0),
        ("city", "property", 0),
        ("TextWrap", "enum", 4),
        ("word-wrap", "enumMember", 4),
        ("write", "function", 4),
        ("format", "function", 4),
        ("LogLevel", "enum", 4),
        ("info", "enumMember", 4),
        ("node-reference", "property", 6),
    ] {
        assert!(
            tokens.contains(&expected),
            "missing {expected:?}: {tokens:?}"
        );
    }
    assert_eq!(tokens.iter().filter(|token| token.0 == "people").count(), 1);
    assert_eq!(tokens.iter().filter(|token| token.0 == "Window").count(), 1);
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

#[test]
fn signature_help_tracks_nested_calls_and_imported_unsaved_callbacks() {
    let root = workspace_fixture("signature-help");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let library = workspace.uri(&root.join("math.xr")).unwrap();
    let implementation = workspace.uri(&root.join("implementation.xr")).unwrap();
    let app = workspace.uri(&root.join("app.xr")).unwrap();
    let marked = r#"import { Math as Helper } from "math.xr";
component App inherits Window {
    math := Helper {}
    pure callback convert(input: int, scale: int) -> int;
    pure callback local <-> root.convert;
    property <int> first: math.sum(root.local(1, /*inner*/2), /*outer*/3);
    property <int> second: math.sum(4, /*incomplete*/
}"#;
    let hint = |id, marker: &str| {
        let offset = marked.find(marker).unwrap() + marker.len();
        let (line, character) = analysis::Source::new(marked).coordinates(offset);
        json!({"jsonrpc":"2.0","id":id,"method":"textDocument/signatureHelp","params":{
            "textDocument":{"uri":app},"position":{"line":line,"character":character}
        }})
    };
    let open = |uri: &str, text: &str| {
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":uri,"version":1,"text":text}
        }})
    };
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        open(
            &implementation,
            "export component Implementation inherits Rectangle { pure callback add(left: int, right: int) -> int; }",
        ),
        open(
            &library,
            "import { Implementation } from \"implementation.xr\"; export component Math inherits Rectangle { service := Implementation {} pure callback sum <-> service.add; }",
        ),
        open(&app, marked),
        hint(2, "/*inner*/"),
        hint(3, "/*outer*/"),
        hint(4, "/*incomplete*/"),
        hint(5, "convert("),
    ]);
    let response = |id| &messages.iter().find(|message| message["id"] == id).unwrap()["result"];
    assert_eq!(
        response(1)["capabilities"]["signatureHelpProvider"]["triggerCharacters"],
        json!(["(", ","])
    );
    assert_eq!(
        response(2)["signatures"][0]["label"],
        "local(input: int, scale: int) -> int"
    );
    for id in 3..=4 {
        assert_eq!(
            response(id)["signatures"][0]["label"],
            "sum(left: int, right: int) -> int"
        );
        assert_eq!(
            response(id)["signatures"][0]["parameters"][1]["label"],
            "right: int"
        );
    }
    for id in 2..=4 {
        assert_eq!(response(id)["activeParameter"], 1);
    }
    assert!(response(5).is_null());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn import_paths_expose_document_links_and_definition_targets() {
    let root = workspace_fixture("import-links");
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let library = workspace.uri(&root.join("ui 部件.xr")).unwrap();
    let font_path = root.join("body.ttf");
    std::fs::write(&font_path, []).unwrap();
    let font = workspace.uri(&font_path).unwrap();
    let app = workspace.uri(&root.join("app.xr")).unwrap();
    let source = concat!(
        "/*🙂*/ import { Card } from \"ui 部件.xr\";\r\n",
        "import \"body.ttf\";\r\n",
        "import { Missing } from \"missing.xr\";\r\n",
        "component App inherits Window { title <- \"ui 部件.xr\"; }",
    );
    let start = source.find("ui 部件.xr").unwrap();
    let coords = analysis::Source::new(source);
    let (line, character) = coords.coordinates(start + 1);
    let open = |uri: &str, text: &str| {
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":uri,"version":1,"text":text}
        }})
    };
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        open(&library, "export component Card inherits Rectangle {}"),
        open(&app, source),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/documentLink","params":{"textDocument":{"uri":app}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"textDocument/definition","params":{
            "textDocument":{"uri":app},"position":{"line":line,"character":character}
        }}),
    ]);
    let response = |id| &messages.iter().find(|message| message["id"] == id).unwrap()["result"];
    let links = response(2).as_array().unwrap();
    assert_eq!(links.len(), 2);
    assert_eq!(links[0]["target"], library);
    assert_eq!(links[1]["target"], font);
    assert_eq!(
        links[0]["range"],
        coords.range(start, start + "ui 部件.xr".len())
    );
    assert_eq!(response(3)["uri"], library);
    assert_eq!(
        response(3)["range"]["start"],
        json!({"line":0,"character":0})
    );
    std::fs::remove_dir_all(root).unwrap();
}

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
fn document_formatting_preserves_comments_strings_and_utf16_ranges() {
    let source = concat!(
        "\u{feff}// file 🙂\r\n",
        "import{Card as Tile}from\"widgets.xr\"; // keep\r\n",
        "/* block\r\n  keep 🙂 */\r\n",
        "component Demo inherits Window{property < int > count:2;\r\n",
        "Tile{width:5 px;text:\"中🙂 // /* literal */\";}\r\n",
        "if count<3:Button{clicked()=>{root.count+=-1;}}\r\n",
        "} // end 🙂",
    );
    let expected = concat!(
        "\u{feff}// file 🙂\r\n",
        "import { Card as Tile } from \"widgets.xr\"; // keep\r\n",
        "/* block\r\n  keep 🙂 */\r\n",
        "component Demo inherits Window {\r\n",
        "  property <int> count: 2;\r\n",
        "  Tile {\r\n",
        "    width: 5px;\r\n",
        "    text: \"中🙂 // /* literal */\";\r\n",
        "  }\r\n",
        "  if count < 3: Button {\r\n",
        "    clicked() => {\r\n",
        "      root.count += -1;\r\n",
        "    }\r\n",
        "  }\r\n",
        "} // end 🙂\r\n",
    );
    let open = |uri: &str, text: &str| {
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":uri,"version":1,"text":text}
        }})
    };
    let request = |id, uri: &str| {
        json!({"jsonrpc":"2.0","id":id,"method":"textDocument/formatting","params":{
            "textDocument":{"uri":uri},"options":{"tabSize":2,"insertSpaces":true}
        }})
    };
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        open(URI, source),
        request(2, URI),
        open("untitled:formatted.xr", expected),
        request(3, "untitled:formatted.xr"),
        open(
            "untitled:incomplete.xr",
            "component Demo inherits Window { Text { text: \"missing",
        ),
        request(4, "untitled:incomplete.xr"),
    ]);
    let response = |id| &messages.iter().find(|message| message["id"] == id).unwrap()["result"];
    assert_eq!(
        response(1)["capabilities"]["documentFormattingProvider"],
        true
    );
    let edits = response(2).as_array().unwrap();
    assert_eq!(edits.len(), 1, "{response:?}", response = response(2));
    assert_eq!(edits[0]["newText"], expected);
    assert_eq!(
        edits[0]["range"]["end"],
        json!({"line":7,"character":"} // end 🙂".encode_utf16().count()})
    );
    assert_eq!(response(3), &json!([]));
    assert_eq!(response(4), &json!([]));
}

#[test]
fn formatting_keeps_xrack_grammar_and_honors_indentation_options() {
    let source = r#"struct Entry{label:string, count:int}
component Demo inherits Window{
property<[Entry]> rows:[Entry{label:"a",count:1}];
property<float> ratio <- root.count%2+1.5e-2;
property<brush> ink <- @linear-gradient(-90 deg,#111 0%,#fff);
button:=Button{clicked=>{Log.write(LogLevel.info,Strings.format("{{{}}}",1));}}
for row[i] in root.rows:Text{text <- i>0?row.label:"🙂";}
states[active when true:{width:20 px;in{animate width{duration:2 ms;}}}]
}"#;
    let options = json!({"tabSize":8,"insertSpaces":false,"insertFinalNewline":false});
    let edits = formatting::edits(source, &options);
    let formatted = edits[0]["newText"]
        .as_str()
        .unwrap_or_else(|| panic!("{edits}"));
    assert!(
        formatted.contains("\n\tlabel: string,\n\tcount: int\n}"),
        "{formatted}"
    );
    assert!(
        formatted.contains("\n\tproperty <[Entry]> rows: [Entry { label: \"a\", count: 1 }];"),
        "{formatted}"
    );
    assert!(formatted.contains("root.count % 2 + 1.5e-2"), "{formatted}");
    assert!(
        formatted.contains("@linear-gradient(-90deg, #111 0%, #fff)"),
        "{formatted}"
    );
    assert!(
        formatted
            .contains("for row[i] in root.rows: Text {\n\t\ttext <- i > 0 ? row.label : \"🙂\";"),
        "{formatted}"
    );
    assert!(
        formatted.contains("\n\tstates [\n\t\tactive when true: {"),
        "{formatted}"
    );
    assert!(
        formatted.contains(r#"Log.write(LogLevel.info, Strings.format("{{{}}}", 1));"#),
        "{formatted}"
    );
    assert!(!formatted.ends_with('\n'));
    assert_eq!(formatting::edits(formatted, &options), json!([]));
}

#[test]
fn record_update_base_supports_diagnostics_navigation_and_completion() {
    let source = r#"struct User { name: string, age: int }
component Demo inherits Window {
    property <User> original: User { name: "old", age: 27 };
    property <User> changed <- User {name:"new",.. root.original};
}"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let edits = formatting::edits(source, &json!({}));
    let formatted = edits[0]["newText"].as_str().unwrap();
    assert!(
        formatted.contains("User { name: \"new\", ..root.original }"),
        "{formatted}"
    );
    assert_eq!(
        request_at(
            "textDocument/definition",
            URI,
            &source.replace("root.original", "root.ori|ginal"),
            None,
        ),
        location_at(
            URI,
            &source.replace("> original", "> |original"),
            "original"
        ),
    );

    for (marker, expected) in [(".. ro|", "root"), ("..root.ori|", "original")] {
        let items = complete_at(&source.replace(".. root.original};", marker));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let wrong_type = source.replace("root.original", "42");
    let diagnostics = analysis::analyze(URI, &wrong_type, None).diagnostics;
    assert!(
        diagnostics
            .values()
            .flatten()
            .any(|diagnostic| diagnostic["message"]
                .as_str()
                .is_some_and(|message| message.contains("type mismatch"))),
        "{diagnostics:?}"
    );
}

#[test]
fn callback_control_flow_supports_loop_scope_and_incomplete_branches() {
    let source = r#"struct LoopEntry { label: string }
component Demo inherits Window {
    property <[LoopEntry]> rows: [LoopEntry { label: "a" }];
    property <string> output;
    callback run(bool);
    run(go)=>{if go{for row[index] in root.rows{root.output = row.label;}}
    else{root.output = "";}}
}"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let edits = formatting::edits(source, &json!({}));
    let formatted = edits[0]["newText"].as_str().unwrap();
    assert!(
        formatted.contains("for row[index] in root.rows {"),
        "{formatted}"
    );
    assert!(formatted.contains("} else {"), "{formatted}");
    assert_eq!(
        request_at(
            "textDocument/definition",
            URI,
            &source.replace("row.label", "ro|w.label"),
            None
        ),
        location_at(URI, &source.replace("for row", "for |row"), "row"),
    );
    let items = complete_at(&source.replace("row.label;", "row.la|"));
    assert!(
        items.iter().any(|item| item["label"] == "label"),
        "{items:?}"
    );
    let items = complete_at(&source.replace("else{root.output = \"\";}", "el|"));
    assert!(
        items.iter().any(|item| item["label"] == "else"),
        "{items:?}"
    );
    let items = complete_at(&source.replace("root.output = row.label;", "i|"));
    for expected in ["if", "index"] {
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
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

#[test]
fn virtual_item_delegate_completes_its_action_binding() {
    let items = complete_at(
        "component App inherits Window { run := Action {} ListView { for label in [\"A\"]: ItemDelegate { | } } }",
    );
    assert!(items.iter().any(|item| item["label"] == "action"));
}

#[test]
fn media_player_completion_and_seek_signature() {
    let receiver = "component App inherits Window { movie := MediaPlayer {} Button { clicked => { movie.| } } }";
    let items = complete_at(receiver);
    for expected in [
        "seek",
        "pause",
        "play",
        "stop",
        "duration",
        "position",
        "ready",
        "status",
        "seekable",
        "live",
        "seek-start",
        "seek-end",
        "at-live-edge",
        "go-live",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{expected}: {items:?}"
        );
    }
    let binding = complete_at("component App inherits Window { MediaPlayer { | } }");
    assert!(binding.iter().any(|item| item["label"] == "volume"));
    assert!(
        binding
            .iter()
            .any(|item| item["label"] == "network-bandwidth")
    );
    assert!(!binding.iter().any(|item| item["label"] == "duration"));
    assert!(!binding.iter().any(|item| item["label"] == "seek-start"));
    let line =
        "component App inherits Window { movie := MediaPlayer {} Button { clicked => { movie.seek(";
    let signature = completion::signature_help(line, (0, line.len()), None);
    assert_eq!(signature["signatures"][0]["label"], "seek(position: float)");
    let line = line.replace("movie.seek(", "movie.go-live(");
    let signature = completion::signature_help(&line, (0, line.len()), None);
    assert_eq!(signature["signatures"][0]["label"], "go-live()");
}

#[test]
fn sound_effect_completes_its_bindings_and_playback_signatures() {
    let root = complete_at("component App inherits Window { chime := Sou| }");
    assert!(root.iter().any(|item| item["label"] == "SoundEffect"));
    for invalid in [
        "component App inherits Sou|",
        "component App inherits Window { Sou| }",
        "component App inherits Window { VerticalLayout { chime := Sou| } }",
        "component App inherits Window { if true: chime := Sou| }",
    ] {
        assert!(
            !complete_at(invalid)
                .iter()
                .any(|item| item["label"] == "SoundEffect")
        );
    }
    let bindings = complete_at("component App inherits Window { chime := SoundEffect { | } }");
    for expected in [
        "source",
        "volume",
        "muted",
        "loops",
        "spatial",
        "spatial-mode",
        "position-2d",
        "listener-position-2d",
        "listener-right-2d",
        "emitter-forward-2d",
        "reference-distance-2d",
        "distance-cutoff-2d",
        "position",
        "listener-position",
        "listener-right",
        "emitter-forward",
        "reference-distance",
        "distance-cutoff",
        "distance-model",
        "manual-attenuation",
        "directivity",
        "directivity-order",
        "occlusion-attenuation",
        "low-pass-cutoff",
    ] {
        assert!(
            bindings.iter().any(|item| item["label"] == expected),
            "{expected}: {bindings:?}"
        );
    }
    for unavailable in [
        "ready",
        "status",
        "loops-remaining",
        "width",
        "autoplay",
        "Button",
    ] {
        assert!(!bindings.iter().any(|item| item["label"] == unavailable));
    }
    let modes = complete_at(
        r#"component App inherits Window { chime := SoundEffect { spatial-mode: "2|" } }"#,
    );
    assert!(modes.iter().any(|item| item["label"] == "2d"), "{modes:?}");
    let source = "component App inherits Window { chime := SoundEffect { listener-position-2d: Point3D.new(0, 0, 0); } }";
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|message| message.contains("point2d"))
        }),
        "{diagnostics:?}"
    );
    let models = complete_at(
        r#"component App inherits Window { chime := SoundEffect { distance-model: "li|" } }"#,
    );
    assert!(
        models.iter().any(|item| item["label"] == "linear"),
        "{models:?}"
    );
    let source = "component App inherits Window { chime := SoundEffect { spatial: true; listener-position: 1; } }";
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|message| message.contains("point3d"))
        }),
        "{diagnostics:?}"
    );
    let source =
        r#"component App inherits Window { chime := SoundEffect { low-pass-cutoff: "muffled"; } }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|message| message.contains("float"))
        }),
        "{diagnostics:?}"
    );
    let items = complete_at(
        "component App inherits Window { chime := SoundEffect {} button := Button { clicked => { chime.| } } }",
    );
    for expected in [
        "play",
        "stop",
        "ready",
        "playing",
        "status",
        "error",
        "loops-remaining",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{expected}: {items:?}"
        );
    }
    assert!(!items.iter().any(|item| item["label"] == "seek"));
    let line = "component App inherits Window { chime := SoundEffect {} button := Button { clicked => { chime.play(";
    let signature = completion::signature_help(line, (0, line.len()), None);
    assert_eq!(signature["signatures"][0]["label"], "play()");
    let line = line.replace("chime.play(", "chime.stop(");
    let signature = completion::signature_help(&line, (0, line.len()), None);
    assert_eq!(signature["signatures"][0]["label"], "stop()");
}

#[test]
fn combo_box_completes_submission_rules_and_read_only_status() {
    let items = complete_at("component App inherits Window { ComboBox { | } }");
    for property in [
        "input-type",
        "minimum-length",
        "maximum-length",
        "submit-when",
        "minimum-value",
        "maximum-value",
        "decimals",
        "decimal-separator",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == property),
            "{property}"
        );
    }
    assert!(!items.iter().any(|item| item["label"] == "acceptable-input"));
    let status = complete_at(
        "component App inherits Window { amount := ComboBox {} Button { enabled: amount.acceptable-|",
    );
    assert!(
        status
            .iter()
            .any(|item| item["label"] == "acceptable-input"),
        "{status:?}"
    );
}

#[test]
fn combo_box_completes_effective_selection_and_editor_state() {
    let items = complete_at(
        "component App inherits Window { choice := ComboBox {} Text { text: choice.| } }",
    );
    for (name, detail) in [
        ("count", "effective int"),
        ("current-index", "effective int"),
        ("current-text", "effective string"),
        ("current-value", "effective value · model value-role"),
        ("edit-text", "effective string"),
    ] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == detail),
            "{name}: {items:?}"
        );
    }
}

#[test]
fn editing_finished_completion_offers_the_typed_handler() {
    for kind in ["TextInput", "LineEdit", "TextEdit", "TextArea", "ComboBox"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ editing-f| }} }}"
        ));
        let handler = items
            .iter()
            .find(|item| item["label"] == "editing-finished")
            .unwrap();
        assert_eq!(handler["detail"], "event handler (string, bool)");
    }
    let items = complete_at("component App inherits Window { Rectangle { editing-f| } }");
    assert!(!items.iter().any(|item| item["label"] == "editing-finished"));
}

#[test]
fn expander_offers_the_boolean_property_and_expansion_handler() {
    let items = complete_at("component App inherits Window { detail := Expander { expanded| } }");
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "expanded" && item["detail"] == "bool")
    );
    assert!(items.iter().any(|item| item["label"] == "expanded-changed"));
}

#[test]
fn time_field_helpers_and_popup_bounds_are_available_in_lsp() {
    for (prefix, name) in [
        ("par", "parse-iso"),
        ("is-", "is-valid-iso"),
        ("for", "format-iso"),
        ("in-", "in-range"),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ out property <bool> allowed: Times.{prefix}| }}"
        ));
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    let items = complete_at("component App inherits Window { TimePickerPopup { maximum-t| } }");
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "maximum-time" && item["detail"] == "time")
    );
}

#[test]
fn date_field_builtins_complete_under_dates() {
    for (prefix, name) in [("par", "parse-iso"), ("is-s", "is-selectable")] {
        let items = complete_at(&format!(
            "component App inherits Window {{ out property <bool> allowed: Dates.{prefix}| }}"
        ));
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
}

#[test]
fn date_range_properties_and_day_cell_inputs_complete_with_types() {
    let items = complete_at("component App inherits Window { MonthGrid { highlight-| } }");
    for name in ["highlight-start", "highlight-end"] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == "date"),
            "{items:?}"
        );
    }
    let items =
        complete_at("component App inherits Window { MonthGrid { DayCell { visible: cell-| } } }");
    for name in ["cell-in-range", "cell-range-start", "cell-range-end"] {
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
}

#[test]
fn calendar_browsing_offers_typed_month_functions_and_grid_mode() {
    let items =
        complete_at("component App inherits Window { out property <[Date]> months: Dates.mon| }");
    for name in ["months", "month-index"] {
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    let items = complete_at("component App inherits Window { MonthGrid { fixed-| } }");
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "fixed-month" && item["detail"] == "bool")
    );
}

#[test]
fn only_date_selection_controls_offer_disabled_dates_and_weekdays() {
    for (kind, expected) in [
        ("Calendar", true),
        ("MonthGrid", true),
        ("DatePickerPopup", true),
        ("DayOfWeekRow", false),
        ("WeekNumberColumn", false),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ disabled-| }} }}"
        ));
        for (name, detail) in [
            ("disabled-weekdays", "intlist"),
            ("disabled-dates", "datelist"),
        ] {
            let item = items.iter().find(|item| item["label"] == name);
            assert_eq!(item.is_some(), expected, "{kind}: {items:?}");
            if let Some(item) = item {
                assert_eq!(item["detail"], detail);
            }
        }
    }
}

#[test]
fn editor_insets_and_placeholder_colors_complete_with_correct_types() {
    for kind in [
        "TextInput",
        "LineEdit",
        "TextArea",
        "SearchField",
        "ComboBox",
    ] {
        let padded = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ padding-| }} }}"
        ));
        for side in ["left", "right", "top", "bottom"] {
            let property = format!("padding-{side}");
            assert!(
                padded
                    .iter()
                    .any(|item| item["label"] == property && item["detail"] == "length"),
                "{kind}: {padded:?}"
            );
        }
        let ink = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ placeholder-text-c| }} }}"
        ));
        assert!(
            ink.iter()
                .any(|item| item["label"] == "placeholder-text-color" && item["detail"] == "color"),
            "{kind}: {ink:?}"
        );
    }
    let invalid =
        complete_at("component App inherits Window { Rectangle { placeholder-text-c| } }");
    assert!(
        !invalid
            .iter()
            .any(|item| item["label"] == "placeholder-text-color")
    );
}

#[test]
fn password_presentation_is_typed_and_limited_to_single_line_editors() {
    for (kind, available) in [
        ("TextInput", true),
        ("LineEdit", true),
        ("ComboBox", true),
        ("TextArea", false),
        ("SearchField", false),
        ("Rectangle", false),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ password-| }} }}"
        ));
        for (property, ty) in [
            ("password-character", "string"),
            ("password-mask-delay", "int"),
        ] {
            assert_eq!(
                items
                    .iter()
                    .any(|item| item["label"] == property && item["detail"] == ty),
                available,
                "{kind} {property}: {items:?}"
            );
        }
    }
}

#[test]
fn single_line_text_editors_complete_the_string_input_mask() {
    for (kind, available) in [
        ("TextInput", true),
        ("LineEdit", true),
        ("TextArea", false),
        ("ComboBox", true),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ input-m| }} }}"
        ));
        assert_eq!(
            items
                .iter()
                .any(|item| item["label"] == "input-mask" && item["detail"] == "string"),
            available,
            "{items:?}",
        );
    }
}

#[test]
fn keyboard_assistance_completes_and_checks_editor_properties() {
    for source in [
        "component App inherits Window { TextArea { keyboard-capitalization: |",
        "component App inherits Window { LineEdit { keyboard-capitalization: KeyboardCapitalization.|",
    ] {
        let values = complete_at(source);
        for mode in ["auto", "none", "words", "sentences", "characters"] {
            assert!(
                values.iter().any(|item| item["label"] == mode),
                "{values:?}"
            );
        }
    }
    let props = complete_at("component App inherits Window { SearchField { |");
    for name in ["auto-correct", "spell-check"] {
        assert!(
            props
                .iter()
                .any(|item| item["label"] == name && item["detail"] == "bool"),
            "{props:?}"
        );
    }
    let source = "component App inherits Window { TextArea { keyboard-capitalization <- words; auto-correct <- false; spell-check <- true; } }";
    let report = analysis::analyze(URI, source, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = source.replace("TextArea", "Rectangle");
    let report = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(report[URI].iter().any(|item| {
        item["message"]
            .as_str()
            .is_some_and(|message| message.contains("keyboard-capitalization"))
    }));
}

#[test]
fn keyboard_navigation_completes_only_on_text_editors() {
    for (kind, available) in [
        ("TextArea", true),
        ("SearchField", true),
        ("Rectangle", false),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ keyboard-n|"
        ));
        assert_eq!(
            items
                .iter()
                .any(|item| item["label"] == "keyboard-navigation" && item["detail"] == "bool"),
            available,
            "{items:?}"
        );
    }

    let source = "component App inherits Window { TextArea { keyboard-navigation <- true; } }";
    let report = analysis::analyze(URI, source, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = source.replace("true", "3");
    let report = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(!report[URI].is_empty());
}

#[test]
fn return_key_hints_complete_with_or_without_enum_qualification() {
    for source in [
        "component App inherits Window { LineEdit { return-key: |",
        "component App inherits Window { TextInput { return-key: ReturnKey.|",
    ] {
        let values = complete_at(source);
        for mode in ["auto", "next", "done"] {
            assert!(
                values.iter().any(|item| item["label"] == mode),
                "{values:?}"
            );
        }
    }
    let valid = "component App inherits Window { LineEdit { return-key <- ReturnKey.next; } }";
    let report = analysis::analyze(URI, valid, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = valid.replace("LineEdit", "TextArea");
    let report = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(report[URI].iter().any(|item| {
        item["message"]
            .as_str()
            .is_some_and(|message| message.contains("return-key"))
    }));
}

#[test]
fn accessible_heading_level_completes_only_on_text_and_label() {
    for (kind, expected) in [("Text", true), ("Label", true), ("Button", false)] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ accessible-h|"
        ));
        assert_eq!(
            items.iter().any(|item| {
                item["label"] == "accessible-heading-level" && item["detail"] == "int"
            }),
            expected
        );
    }
    let source = "component App inherits Window { Label { accessible-heading-level <- 2; } }";
    let report = analysis::analyze(URI, source, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = source.replace("2", "true");
    let report = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(!report[URI].is_empty());
}

#[test]
fn accessible_live_completion_is_scoped_to_plain_text() {
    for (kind, expected) in [("Text", true), ("Label", true), ("Button", false)] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ accessible-l|"
        ));
        assert_eq!(
            items.iter().any(|item| item["label"] == "accessible-live"),
            expected
        );
    }
    for value in ["|", "AccessibleLive.|"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ Label {{ accessible-live: {value}"
        ));
        for priority in ["off", "polite", "assertive"] {
            assert!(items.iter().any(|item| item["label"] == priority));
        }
    }
    let source = "component App inherits Window { Label { accessible-live <- polite; } }";
    let report = analysis::analyze(URI, source, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = source.replace("polite", "urgent");
    let report = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(!report[URI].is_empty());
}

#[test]
fn drag_auto_scroll_completes_only_on_list_and_grid_views() {
    for (kind, expected) in [("ListView", true), ("GridView", true), ("DragArea", false)] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ drag-auto-|"
        ));
        assert_eq!(
            items
                .iter()
                .any(|item| item["label"] == "drag-auto-scroll" && item["detail"] == "bool"),
            expected
        );
    }
}

#[test]
fn touch_drag_delay_completes_only_on_drag_sources() {
    for (kind, expected) in [("DragArea", true), ("DropArea", false), ("ListView", false)] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ touch-drag-|"
        ));
        assert_eq!(
            items
                .iter()
                .any(|item| { item["label"] == "touch-drag-delay" && item["detail"] == "int" }),
            expected
        );
    }
    let source = "component App inherits Window { DragArea { touch-drag-delay <- 420; } }";
    let report = analysis::analyze(URI, source, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = source.replace("420", "true");
    let report = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(!report[URI].is_empty());
}

#[test]
fn keyboard_dismissal_on_drag_completes_only_on_viewports() {
    for (kind, expected) in [
        ("ScrollView", true),
        ("Flickable", true),
        ("ListView", true),
        ("LineEdit", false),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ dismiss-key|"
        ));
        assert_eq!(
            items.iter().any(|item| {
                item["label"] == "dismiss-keyboard-on-drag" && item["detail"] == "bool"
            }),
            expected
        );
    }
    let source =
        "component App inherits Window { ScrollView { dismiss-keyboard-on-drag <- true; } }";
    let report = analysis::analyze(URI, source, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = source.replace("true", "\"true\"");
    let report = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(!report[URI].is_empty());
}

#[test]
fn pull_to_refresh_completion_and_diagnostics_follow_scrollable_elements() {
    for kind in ["ScrollView", "ListView", "Flickable"] {
        let props = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ pull-to-r|"
        ));
        assert!(
            props
                .iter()
                .any(|item| item["label"] == "pull-to-refresh" && item["detail"] == "bool")
        );
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ refre|"
        ));
        assert!(
            items
                .iter()
                .any(|item| item["label"] == "refresh-requested")
        );
        assert!(
            items
                .iter()
                .any(|item| item["label"] == "refreshing" && item["detail"] == "bool")
        );
    }
    let items = complete_at("component App inherits Window { Button { refre|");
    assert!(
        !items
            .iter()
            .any(|item| item["label"] == "refresh-requested")
    );
    let valid = r#"component App inherits Window {
        list := ListView {
            pull-to-refresh <- true;
            refresh-requested() => {}
            for row in ["item"] : Label { text <- row; }
        }
    }"#;
    let report = analysis::analyze(URI, valid, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
}

#[test]
fn cache_rendering_hint_completes_and_checks_visual_properties() {
    let props = complete_at("component App inherits Window { Rectangle { cache-r|");
    assert!(
        props
            .iter()
            .any(|item| item["label"] == "cache-rendering-hint" && item["detail"] == "bool")
    );
    let valid = r#"
        component Panel inherits Rectangle {}
        component App inherits Window {
            Panel { cache-rendering-hint <- true; }
        }
    "#;
    let report = analysis::analyze(URI, valid, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    for invalid in [
        "component App inherits Window { Rectangle { cache-rendering-hint <- 5; } }",
        "component App inherits Window { Timer { cache-rendering-hint <- true; } }",
    ] {
        let report = analysis::analyze(URI, invalid, None).diagnostics;
        assert!(report.get(URI).is_some_and(|items| !items.is_empty()));
    }
}

#[test]
fn repeated_styled_text_links_complete_and_validate_as_strings() {
    let completions = complete_at(
        "component App inherits Window { for title in [\"path\"] : StyledText { link-act|",
    );
    assert!(completions.iter().any(|item| {
        item["label"] == "link-activated" && item["detail"] == "event handler (string)"
    }));
    let valid = r#"component App inherits Window {
        out property <string> target;
        for title in ["file"] : StyledText {
            text <- @markdown("[file](src/main.rs)");
            link-activated(path) => { root.target = title + path; }
        }
    }"#;
    let diagnostics = analysis::analyze(URI, valid, None).diagnostics;
    assert!(
        diagnostics.get(URI).is_none_or(Vec::is_empty),
        "{diagnostics:?}"
    );
    let invalid = valid.replace("<string>", "<int>");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(!diagnostics[URI].is_empty());
}

#[test]
fn file_drop_failure_handler_completes_with_a_string_argument() {
    let items = complete_at("component App inherits Window { DropArea { files-f|");
    assert!(items.iter().any(|item| {
        item["label"] == "files-failed" && item["detail"] == "event handler (string)"
    }));
    let items = complete_at("component App inherits Window { Button { files-f|");
    assert!(!items.iter().any(|item| item["label"] == "files-failed"));
    let valid = r#"component App inherits Window {
        out property <string> message;
        inbox := DropArea {
            accept-files <- true;
            files-failed(reason) => { root.message = reason; }
        }
    }"#;
    let report = analysis::analyze(URI, valid, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = valid.replace("<string>", "<[string]>");
    let report = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(!report[URI].is_empty());
}

#[test]
fn file_export_completes_the_source_property_and_result_handler() {
    let values = complete_at("component App inherits Window { picker := FileDialog { export-|");
    assert!(
        values
            .iter()
            .any(|item| item["label"] == "export-source" && item["detail"] == "string"),
        "{values:?}"
    );
    let values = complete_at("component App inherits Window { picker := FileDialog { exporte|");
    assert!(
        values.iter().any(|item| item["label"] == "exported"),
        "{values:?}"
    );
    let source = r#"component App inherits Window {
        picker := FileDialog { mode: save-file; export-source: "/tmp/note.txt"; exported => {} }
        button := Button { clicked => { picker.open(); } }
    }"#;
    let report = analysis::analyze(URI, source, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = source.replace("exported =>", "exported(path) =>");
    assert!(!analysis::analyze(URI, &invalid, None).diagnostics[URI].is_empty());
}

#[test]
fn input_purpose_completion_and_diagnostics_follow_single_line_editors() {
    let property = complete_at("component App inherits Window { LineEdit { input-pu|");
    assert!(
        property
            .iter()
            .any(|item| item["label"] == "input-purpose" && item["detail"] == "inputpurpose")
    );
    for source in [
        "component App inherits Window { LineEdit { input-purpose: |",
        "component App inherits Window { ComboBox { editable: true; input-purpose: InputPurpose.|",
    ] {
        let values = complete_at(source);
        for purpose in [
            "auto",
            "username",
            "current-password",
            "new-password",
            "one-time-code",
            "email",
            "tel",
            "name",
            "given-name",
            "middle-name",
            "family-name",
            "street-address",
            "address-line1",
            "address-line2",
            "address-city",
            "address-region",
            "postal-code",
            "country-name",
            "address-sublocality",
        ] {
            assert!(
                values.iter().any(|item| item["label"] == purpose),
                "{source}: {values:?}"
            );
        }
    }
    let valid = "component App inherits Window { LineEdit { input-type <- email; input-purpose <- email; } }";
    let report = analysis::analyze(URI, valid, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
    let invalid = valid
        .replace("LineEdit", "TextArea")
        .replace("input-type <- email;", "");
    let report = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(report[URI].iter().any(|item| {
        item["message"]
            .as_str()
            .is_some_and(|message| message.contains("input-purpose"))
    }));
}

#[test]
fn contact_input_modes_complete_in_both_enum_forms() {
    for source in [
        "component App inherits Window { LineEdit { input-type: |",
        "component App inherits Window { TextInput { input-type: InputType.|",
        "component App inherits Window { ComboBox { editable: true; input-type: |",
    ] {
        let values = complete_at(source);
        for mode in ["email", "url", "tel"] {
            assert!(
                values.iter().any(|item| item["label"] == mode),
                "{source}: {values:?}"
            );
        }
    }
    let source = "component App inherits Window { LineEdit { input-type <- email; } TextInput { input-type <- InputType.url; } LineEdit { input-type <- tel; } }";
    let report = analysis::analyze(URI, source, None).diagnostics;
    assert!(report.get(URI).is_none_or(Vec::is_empty), "{report:?}");
}

#[test]
fn input_validity_is_completed_as_a_read_only_enum() {
    let property = complete_at(
        "component App inherits Window { editor := LineEdit {} out property <InputValidity> status: editor.input-v| }",
    );
    assert!(property.iter().any(
        |item| item["label"] == "input-validity" && item["detail"] == "read-only InputValidity"
    ));
    let values = complete_at(
        "component App inherits Window { in property <InputValidity> status: InputValidity.| }",
    );
    for expected in ["invalid", "intermediate", "acceptable"] {
        assert!(
            values.iter().any(|item| item["label"] == expected),
            "{values:?}"
        );
    }
    let binding = complete_at("component App inherits Window { TextArea { input-v| } }");
    assert!(!binding.iter().any(|item| item["label"] == "input-validity"));
}

#[test]
fn pattern_validation_completes_the_binding_and_reports_bad_patterns() {
    for kind in ["TextInput", "LineEdit", "TextArea", "TextEdit", "ComboBox"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ input-pa| }} }}"
        ));
        assert!(
            items
                .iter()
                .any(|item| item["label"] == "input-pattern" && item["detail"] == "string"),
            "{kind}: {items:?}"
        );
    }
    let source = r#"component App inherits Window { LineEdit { input-pattern <- "["; } }"#;
    let report = analysis::analyze(URI, source, None).diagnostics;
    assert!(report[URI].iter().any(|diagnostic| {
        diagnostic["message"]
            .as_str()
            .is_some_and(|message| message.contains("invalid input-pattern"))
    }));
}

#[test]
fn text_editing_commands_complete_with_typed_arguments() {
    let prefix = "component App inherits Window { editor := LineEdit {} button := Button { clicked => { editor.";
    let items = complete_at(&format!("{prefix}replace-t|"));
    assert!(items.iter().any(|item| item["label"] == "replace-text"));
    let line = format!("{prefix}replace-text(0, 3, ");
    let signature = completion::signature_help(&line, (0, line.len()), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "replace-text(start: int, end: int, text: string)"
    );
    let rich = complete_at(&format!("{prefix}replace-t|").replace("LineEdit", "StyledText"));
    assert!(!rich.iter().any(|item| item["label"] == "replace-text"));
}

#[test]
fn selection_colors_complete_as_colors_on_text_selection_controls() {
    for (kind, supported) in [
        ("LineEdit", true),
        ("TextArea", true),
        ("SearchField", true),
        ("ComboBox", true),
        ("StyledText", true),
        ("Label", false),
    ] {
        for property in ["selection-color", "selected-text-color"] {
            let items = complete_at(&format!(
                "component App inherits Window {{ {kind} {{ {property}| }} }}"
            ));
            assert_eq!(
                items
                    .iter()
                    .any(|item| item["label"] == property && item["detail"] == "color"),
                supported,
                "{kind}.{property}: {items:?}",
            );
        }
    }
}

#[test]
fn styled_text_completes_read_only_selection_operations() {
    let props = complete_at("component App inherits Window { StyledText { selecta| } }");
    assert!(
        props
            .iter()
            .any(|item| item["label"] == "selectable" && item["detail"] == "bool")
    );
    let methods = complete_at(
        "component App inherits Window { doc := StyledText {} button := Button { clicked => { doc.|",
    );
    for expected in ["select-word", "copy", "selected-text"] {
        assert!(
            methods.iter().any(|item| item["label"] == expected),
            "{expected}: {methods:?}"
        );
    }
    assert!(
        !methods
            .iter()
            .any(|item| item["label"] == "cut" || item["label"] == "paste")
    );
}

#[test]
fn persistent_selection_completes_on_text_editors() {
    for (kind, supported) in [
        ("TextArea", true),
        ("LineEdit", true),
        ("ComboBox", true),
        ("Label", false),
    ] {
        let choices = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ persistent-sel| }} }}"
        ));
        assert_eq!(
            choices
                .iter()
                .any(|item| item["label"] == "persistent-selection" && item["detail"] == "bool"),
            supported
        );
    }
}

#[test]
fn editors_offer_overwrite_and_select_word_with_signature() {
    let properties = complete_at("component Demo inherits Window { TextArea { overwr| } }");
    assert!(
        properties
            .iter()
            .any(|item| item["label"] == "overwrite-mode" && item["detail"] == "bool")
    );
    let other = complete_at("component Demo inherits Window { Button { overwr| } }");
    assert!(!other.iter().any(|item| item["label"] == "overwrite-mode"));
    let line = "component Demo inherits Window { editor := TextEdit {} Button { clicked => { editor.select-w";
    let items = complete_at(&format!("{line}|"));
    assert!(items.iter().any(|item| item["label"] == "select-word"));
    let call = format!("{line}ord(");
    let help = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(help["signatures"][0]["label"], "select-word()");
}

#[test]
fn text_editors_complete_mouse_selection_modes() {
    for kind in [
        "TextInput",
        "LineEdit",
        "TextEdit",
        "TextArea",
        "SearchField",
        "ComboBox",
        "Button",
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ mouse-sel| }} }}"
        ));
        assert_eq!(
            items
                .iter()
                .any(|item| item["label"] == "mouse-selection-mode"),
            kind != "Button",
            "{kind}: {items:?}"
        );
    }
    for qualifier in ["", "MouseSelectionMode."] {
        let variants = complete_at(&format!(
            "component App inherits Window {{ LineEdit {{ mouse-selection-mode: {qualifier}| }} }}"
        ));
        for variant in ["characters", "words", "caret"] {
            assert!(
                variants.iter().any(|item| item["label"] == variant),
                "{variants:?}"
            );
        }
    }
}

#[test]
fn text_submission_completes_rules_and_read_only_status() {
    let items = complete_at("component App inherits Window { entry := LineEdit { | } }");
    for property in ["minimum-length", "submit-when"] {
        assert!(
            items.iter().any(|item| item["label"] == property),
            "{items:?}"
        );
    }
    assert!(!items.iter().any(|item| item["label"] == "acceptable-input"));

    let items = complete_at(
        "component App inherits Window { entry := LineEdit {} Button { enabled: entry.| } }",
    );
    let status = items
        .iter()
        .find(|item| item["label"] == "acceptable-input")
        .unwrap();
    assert!(
        status["detail"]
            .as_str()
            .unwrap()
            .contains("read-only bool")
    );

    let items = complete_at("component App inherits Window { Rectangle { | } }");
    assert!(!items.iter().any(|item| item["label"] == "submit-when"));
}

#[test]
fn single_line_editors_complete_numeric_validation_bindings() {
    let items = complete_at("component App inherits Window { TextInput { | } }");
    for (property, ty) in [
        ("minimum-value", "float"),
        ("maximum-value", "float"),
        ("decimals", "int"),
    ] {
        let binding = items.iter().find(|item| item["label"] == property).unwrap();
        assert_eq!(binding["detail"], ty);
    }
    let items = complete_at("component App inherits Window { TextArea { | } }");
    assert!(
        !items
            .iter()
            .any(|item| item["label"] == "minimum-value" || item["label"] == "decimals")
    );
}

#[test]
fn editor_selection_completions_offer_read_only_offsets_and_text() {
    let items = complete_at(
        "component App inherits Window { entry := LineEdit {} Text { text: entry.| } }",
    );
    for (property, ty) in [
        ("cursor-offset", "int"),
        ("selection-start-offset", "int"),
        ("selection-end-offset", "int"),
        ("selected-text", "string"),
    ] {
        let item = items.iter().find(|item| item["label"] == property).unwrap();
        assert_eq!(item["detail"], format!("read-only {ty}"));
    }
    let items = complete_at("component App inherits Window { LineEdit { | } }");
    assert!(!items.iter().any(|item| item["label"] == "selected-text"));
}

#[test]
fn editor_command_availability_completes_as_read_only() {
    let items = complete_at(
        "component App inherits Window { entry := TextEdit {} Button { enabled: entry.| } }",
    );
    for property in ["can-undo", "can-redo", "can-copy", "can-cut"] {
        let item = items.iter().find(|item| item["label"] == property).unwrap();
        assert_eq!(item["detail"], "read-only bool");
    }
    let items = complete_at("component App inherits Window { TextEdit { | } }");
    assert!(!items.iter().any(|item| item["label"] == "can-undo"));
}

#[test]
fn virtual_views_complete_source_and_projected_row_counts_as_read_only() {
    let items = complete_at(
        "component App inherits Window { rows := ListView { for item in 1 : Text {} } Label { text: rows.| } }",
    );
    for property in ["row-count", "source-row-count"] {
        let item = items.iter().find(|item| item["label"] == property).unwrap();
        assert_eq!(item["detail"], "read-only int");
    }
    let items = complete_at("component App inherits Window { ListView { | } }");
    assert!(!items.iter().any(|item| item["label"] == "row-count"));
}

#[test]
fn empty_state_is_suggested_inside_data_views() {
    for kind in [
        "ListView",
        "GridView",
        "StandardListView",
        "TableView",
        "StandardTableView",
        "TreeView",
    ] {
        let source = format!("component App inherits Window {{ {kind} {{ | }} }}");
        let items = complete_at(&source);
        assert!(
            items.iter().any(|item| item["label"] == "EmptyState"),
            "{kind}: {items:?}"
        );
    }
    let items = complete_at("component App inherits Window { Rectangle { | } }");
    assert!(!items.iter().any(|item| item["label"] == "EmptyState"));
}

#[test]
fn list_selection_key_bindings_are_available_on_the_three_list_controls() {
    for kind in ["ListView", "GridView", "StandardListView"] {
        let completion = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ | }} }}"
        ));
        for (name, ty) in [("row-key-field", "string"), ("current-key", "int")] {
            let item = completion
                .iter()
                .find(|item| item["label"] == name)
                .unwrap();
            assert_eq!(item["detail"], ty);
        }
    }
}

#[test]
fn keyed_navigation_completes_and_shows_scroll_signature() {
    let members = complete_at(
        "component App inherits Window { rows := GridView {} Button { clicked => { rows.| } } }",
    );
    for name in ["selected-view-index", "select-key", "position-view-at-key"] {
        assert!(
            members.iter().any(|item| item["label"] == name),
            "{name}: {members:?}"
        );
    }
    let source = "component App inherits Window { rows := GridView {} Button { clicked => { rows.position-view-at-key(";
    let info = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        info["signatures"][0]["label"],
        "position-view-at-key(key: int, alignment: ScrollAlignment)"
    );
}

#[test]
fn layout_direction_completes_direction_names_for_nested_bindings() {
    let items = complete_at("component App inherits Window { HorizontalLayout { | } }");
    let item = items
        .iter()
        .find(|item| item["label"] == "layout-direction")
        .unwrap();
    assert_eq!(item["detail"], "layoutdirection");
    let items = complete_at("component App inherits Window { layout-direction: | }");
    for name in ["left-to-right", "right-to-left"] {
        assert!(
            items.iter().any(|item| item["label"] == name),
            "{name}: {items:?}"
        );
    }
}

#[test]
fn editors_offer_logical_and_physical_horizontal_alignment() {
    let items =
        complete_at("component App inherits Window { LineEdit { horizontal-alignment: | } }");
    for alignment in ["start", "end", "left", "center", "right"] {
        assert!(
            items.iter().any(|item| item["label"] == alignment),
            "{alignment}: {items:?}"
        );
    }
}

#[test]
fn scroll_visual_metrics_complete_as_read_only_values() {
    let items = complete_at(
        "component App inherits Window { bar := ScrollIndicator {} Label { text: bar.| } }",
    );
    for name in ["visual-position", "visual-size"] {
        assert!(items.iter().any(|item| {
            item["label"] == name
                && item["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.contains("read-only float"))
        }));
    }
    let bindings = complete_at("component App inherits Window { ScrollBar { | } }");
    assert!(!bindings.iter().any(|item| matches!(
        item["label"].as_str(),
        Some("visual-size" | "visual-position")
    )));
}

#[test]
fn scroll_artwork_completes_only_inside_scroll_controls() {
    for kind in ["ScrollBar", "ScrollIndicator"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ Scroll| }} }}"
        ));
        for element in ["ScrollTrack", "ScrollThumb"] {
            assert!(items.iter().any(|item| item["label"] == element));
        }
    }
    let unrelated = complete_at("component App inherits Window { Rectangle { Scroll| } }");
    assert!(
        !unrelated
            .iter()
            .any(|item| matches!(item["label"].as_str(), Some("ScrollTrack" | "ScrollThumb")))
    );
}

#[test]
fn scroll_interaction_completion_matches_the_scroll_control_kind() {
    for (kind, expected) in [
        ("ScrollBar", &["active", "pressed", "hovered"][..]),
        ("ScrollIndicator", &["active"][..]),
    ] {
        let values = complete_at(&format!(
            "component App inherits Window {{ bar := {kind} {{}} property <bool> state: bar.| }}"
        ));
        let bindings = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ | }} }}"
        ));
        for name in ["active", "pressed", "hovered"] {
            assert_eq!(
                values.iter().any(|item| item["label"] == name
                    && item["detail"]
                        .as_str()
                        .unwrap_or_default()
                        .contains("read-only bool")),
                expected.contains(&name),
                "{kind}.{name}: {values:?}"
            );
            assert!(!bindings.iter().any(|item| item["label"] == name));
        }
    }
}

#[test]
fn scroll_commands_offer_targeted_completion_and_parameters() {
    for (kind, method, signature) in [
        ("ScrollBar", "increase", "increase()"),
        ("ScrollBar", "decrease", "decrease()"),
        (
            "ScrollView",
            "scroll-by",
            "scroll-by(dx: length, dy: length)",
        ),
    ] {
        let prefix = format!(
            "component App inherits Window {{ target := {kind} {{}} button := Button {{ clicked => {{ target."
        );
        assert!(
            complete_at(&format!("{prefix}| }} }} }}"))
                .iter()
                .any(|item| item["label"] == method),
            "{kind}.{method}"
        );
        let source = format!("{prefix}{method}(");
        let help = completion::signature_help(&source, (0, source.len()), None);
        assert_eq!(help["signatures"][0]["label"], signature);
    }
    let items = complete_at(
        "component App inherits Window { target := ScrollIndicator {} button := Button { clicked => { target.| } } }",
    );
    assert!(!items.iter().any(|item| matches!(
        item["label"].as_str(),
        Some("increase" | "decrease" | "scroll-by")
    )));
}

#[test]
fn scroll_view_reservation_and_read_only_bar_extent_complete_in_context() {
    let bindings = complete_at("component App inherits Window { ScrollView { | } }");
    assert!(
        bindings
            .iter()
            .any(|item| item["label"] == "reserve-scroll-bar-space" && item["detail"] == "bool")
    );
    let values = complete_at(
        "component App inherits Window { view := ScrollView {} property <length> inset: view.| }",
    );
    for metric in ["effective-scroll-bar-width", "effective-scroll-bar-height"] {
        assert!(
            values
                .iter()
                .any(|item| item["label"] == metric && item["detail"] == "read-only length")
        );
        assert!(!bindings.iter().any(|item| item["label"] == metric));
    }
    let other = complete_at("component App inherits Window { Flickable { | } }");
    assert!(
        !other
            .iter()
            .any(|item| item["label"] == "reserve-scroll-bar-space")
    );
}

#[test]
fn scroll_focus_reveal_completes_on_content_viewports() {
    for kind in ["ScrollView", "Flickable", "Rectangle"] {
        let items = complete_at(&format!(
            "component App inherits Window {{ {kind} {{ | }} }}"
        ));
        assert_eq!(
            items
                .iter()
                .any(|item| item["label"] == "auto-reveal-focus" && item["detail"] == "bool"),
            kind != "Rectangle"
        );
    }
}

#[test]
fn position_child_completes_and_resolves_only_viewport_descendants() {
    let source = r#"
        export component App inherits Window {
            view := ScrollView { Rectangle { item := Rectangle {} } }
            elsewhere := Rectangle {}
            go := Button {
                clicked => { view.position-view-at-child(item, center, contain); }
            }
        }
    "#;
    let items = complete_at(&source.replace("item, center", "|, center"));
    assert!(items.iter().any(|item| item["label"] == "item"));
    assert!(
        !items
            .iter()
            .any(|item| matches!(item["label"].as_str(), Some("view" | "elsewhere")))
    );
    let definition = request_at(
        "textDocument/definition",
        URI,
        &source.replace("child(item", "child(|item"),
        None,
    );
    assert_eq!(
        definition,
        location_at(URI, &source.replace("item :=", "|item :="), "item")
    );
    let hint = "component App inherits Window { view := ScrollView {} go := Button { clicked => { view.position-view-at-child(";
    let help = completion::signature_help(hint, (0, hint.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "position-view-at-child(child: element, horizontal: ScrollAlignment, vertical: ScrollAlignment)"
    );
}

#[test]
fn completes_enum_variants_and_callback_local_bindings() {
    let source = r#"enum Phase { Idle, Running }
component Demo inherits Window {
    property <Phase> phase: Phase::Idle;
    callback start();
    start => {
        let next-phase = Phase::Running;
        root.phase = next-phase;
    }
}"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let variants = complete_at(&source.replace("Phase::Idle", "Phase::Ru|"));
    assert!(
        variants.iter().any(|item| item["label"] == "Running"),
        "{variants:?}"
    );
    let locals = complete_at(&source.replace("= next-phase;", "= next-|"));
    assert!(
        locals.iter().any(|item| item["label"] == "next-phase"),
        "{locals:?}"
    );
    let edits = formatting::edits(&source.replace("Phase::Idle", "Phase :: Idle"), &json!({}));
    assert!(
        edits[0]["newText"]
            .as_str()
            .unwrap()
            .contains("Phase::Idle")
    );
}

#[test]
fn completes_named_slots_and_typed_function_parameters() {
    let source = r#"struct Item { title: string }
component Card inherits VerticalLayout {
    @slot(toolbar);
    pure function caption(item: Item) -> string { item.title }
}
component Demo inherits Window { Card { slot toolbar {} } }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let slots = complete_at(&source.replace("slot toolbar {}", "slot to|"));
    assert!(
        slots.iter().any(|item| item["label"] == "toolbar"),
        "{slots:?}"
    );
    let fields = complete_at(&source.replace("item.title", "item.ti|"));
    assert!(
        fields.iter().any(|item| item["label"] == "title"),
        "{fields:?}"
    );
}

#[test]
fn payload_enum_completion_and_match_binding_definition() {
    let source = r#"enum Job {
    Pending,
    Failed { reason: string, retryable: bool },
    Ready(string),
}
component Demo inherits Window {
    in property <Job> work: Job::Ready("ok");
    out property <string> status <- match root.work {
        Pending => "pending",
        Failed { reason: message, retryable: _ } => message,
        Ready(text) => text,
    };
}"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let items = complete_at(&source.replace("Job::Ready", "Job::|"));
    for name in ["Pending", "Failed", "Ready"] {
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    for field in ["reason", "retryable", "string", "bool"] {
        assert!(
            !items.iter().any(|item| item["label"] == field),
            "{items:?}"
        );
    }
    let uri = "untitled:enum-payload.xr";
    let offset = source.find("=> message").unwrap() + 4;
    let (line, character) = analysis::Source::new(source).coordinates(offset);
    let replies = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":uri,"version":1,"text":source}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/definition","params":{
            "textDocument":{"uri":uri},"position":{"line":line,"character":character}}}),
    ]);
    let reply = replies.iter().find(|reply| reply["id"] == 2).unwrap();
    assert_eq!(
        reply["result"],
        location_at(
            uri,
            &source.replace("reason: message", "reason: |message"),
            "message"
        ),
    );
}

#[test]
fn custom_render_completes_renderer_inputs() {
    let items = complete_at("component App inherits Window { CustomRender { | } }");
    for name in [
        "renderer",
        "data",
        "revision",
        "fragment-shader",
        "texture-input",
        "texture-inputs",
        "shader-uniforms",
    ] {
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    let source = r#"component App inherits Window {
        CustomRender {
            renderer <- "waveform"; data <- "samples"; revision <- 1;
            texture-input: "drawing";
            fragment-shader: "";
        }
    }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let items = complete_at(
        r#"
        import { Canvas } from "canvas.xr";
        component App inherits Window {
            Canvas { output-texture: "drawing"; }
            CustomRender { texture-input: "draw|"; }
        }
    "#,
    );
    assert!(
        items.iter().any(|item| item["label"] == "drawing"),
        "{items:?}"
    );
    let items = complete_at(
        r#"
        import { Canvas } from "canvas.xr";
        component App inherits Window {
            Canvas { output-texture: "drawing"; }
            CustomRender { texture-inputs: ["", "draw|"]; }
        }
    "#,
    );
    assert!(
        items.iter().any(|item| item["label"] == "drawing"),
        "{items:?}"
    );
}

#[test]
fn model_lookup_completes_with_a_literal_field_path() {
    let source = r#"struct Entry { owner: string, label: string }
        export component Demo inherits Window {
            in property <[Entry]> rows: [];
            out property <[Entry]> selected <- Model.lookup(root.rows, "owner", "group");
        }"#;
    let items = complete_at(&source.replace("Model.lookup", "Model.loo|"));
    assert!(
        items.iter().any(|item| item["label"] == "lookup"),
        "{items:?}"
    );
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn mesh_catalog_completes_variant_clip_and_texture_selectors() {
    let dir = workspace_fixture("mesh-catalog-selectors");
    std::fs::write(
        dir.join("catalog.gltf"),
        r#"{"asset":{"version":"2.0"},"animations":[{"name":"Slide"}],
        "textures":[{"name":"coat\"Gloss"},{"name":"Repeated"},{"name":"Repeated"}],
        "extensions":{"KHR_materials_variants":{"variants":[{"name":"Blue"}]}}}"#,
    )
    .unwrap();
    let uri = workspace_file_uri(&dir.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"component App inherits Window {
            property <[string]> slots: Scene3D.mesh-material-slots(@mesh-url("catalog.gltf"), "Bl|" );
            }"#,
            "Blue",
        ),
        (
            r#"component App inherits Window {
            importer := MeshLoader3D { source: "catalog.gltf"; }
            property <float> duration: Scene3D.mesh-animation-duration(importer.asset, "Sli|");
            }"#,
            "Slide",
        ),
        (
            r#"component App inherits Window {
            importer := MeshLoader3D { source: "catalog.gltf"; }
            property <texturedata2d> map: Scene3D.mesh-texture(importer.asset, "co|");
            }"#,
            "coat\"Gloss",
        ),
        (
            r##"component App inherits Window {
            property <texturedata2d> map: Scene3D.mesh-texture(@mesh-url("catalog.gltf"), "#2|");
            }"##,
            "#2",
        ),
    ] {
        let cursor = source.find('|').unwrap();
        let source = source.replace('|', "");
        let (line, column) = analysis::Source::new(&source).coordinates(cursor);
        let options = completion::complete(&source, line, column, Some(&workspace));
        assert!(
            options.iter().any(|item| item["label"] == label),
            "{options:?}"
        );
    }
    let options =
        complete_at("component App { property <[string]> items: Scene3D.mesh-animation-c|");
    assert!(
        options
            .iter()
            .any(|item| item["label"] == "mesh-animation-clips")
    );
}

#[test]
fn gltf_material_variant_selectors_complete_and_hover_inside_scene_rows() {
    let directory = workspace_fixture("material-variant-selectors");
    std::fs::write(
        directory.join("sample.gltf"),
        r##"{"asset":{"version":"2.0"},"extensions":{"KHR_materials_variants":{"variants":[
            {"name":"Copper"},{"name":"Cool Silver"},{"name":"Repeat"},{"name":"Repeat"},{"name":"#1"}
        ]}}}"##,
    )
    .unwrap();
    let file = directory.join("app.xr");
    let uri = workspace_file_uri(&file);
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let prefix = r#"component App inherits Window { property <Actor> model: Actor {
        mesh: @mesh-url("sample.gltf", auto-lod),
        material-variant: ""#;
    let complete = |source: &str, cursor: usize| {
        let (line, column) = analysis::Source::new(source).coordinates(cursor);
        completion::complete(source, line, column, Some(&workspace))
    };
    let candidates = complete(prefix, prefix.len());
    let labels = candidates
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        labels,
        ["#0", "Copper", "#1", "Cool Silver", "#2", "#3", "#4"]
    );
    let complete_source = format!("{prefix}Co\" }}; }}");
    let candidates = complete(&complete_source, prefix.len() + 2);
    assert_eq!(candidates.len(), 2);
    assert!(
        candidates
            .iter()
            .any(|item| item["textEdit"]["newText"] == "Cool Silver")
    );
    let asset_cursor =
        analysis::Source::new(prefix).coordinates(prefix.find("sample.gltf").unwrap());
    let hover = completion::query(
        "textDocument/hover",
        &uri,
        prefix,
        Some(asset_cursor),
        Some(&workspace),
    );
    let details = hover["contents"]["value"].as_str().unwrap();
    assert!(details.contains("glTF material variants (material-variant)"));
    assert!(details.contains("#0  Copper"));
}

#[test]
fn mesh_asset_hover_reports_point_line_and_triangle_modes() {
    let directory = workspace_fixture("gltf-primitive-topology-hover");
    std::fs::write(
        directory.join("modes.gltf"),
        r#"{"asset":{"version":"2.0"},"extensionsRequired":["KHR_mesh_quantization","EXT_meshopt_compression"],
            "extensionsUsed":["KHR_meshopt_compression","KHR_draco_mesh_compression","EXT_texture_webp","KHR_texture_basisu"],"meshes":[{"primitives":[
            {"mode":0},{"mode":1},
            {"mode":2,"attributes":{"NORMAL":8}},
            {"mode":3,"attributes":{"NORMAL":8,"TANGENT":9}},
            {},{"mode":4},{"mode":5},{"mode":6}
        ]}]}"#,
    )
    .unwrap();
    let uri = workspace_file_uri(&directory.join("main.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let source =
        r#"component App inherits Window { property <string> mesh <- @mesh-url("modes.gltf"); }"#;
    let cursor = analysis::Source::new(source).coordinates(source.find("modes.gltf").unwrap());
    let hover = completion::query(
        "textDocument/hover",
        &uri,
        source,
        Some(cursor),
        Some(&workspace),
    );
    let details = hover["contents"]["value"].as_str().unwrap();
    assert!(details.contains("glTF quantized mesh attributes (KHR_mesh_quantization)"));
    assert!(details.contains("glTF meshopt-compressed buffer views (EXT_meshopt_compression)"));
    assert!(details.contains("glTF meshopt-compressed buffer views (KHR_meshopt_compression)"));
    assert!(details.contains("glTF Draco-compressed primitives (KHR_draco_mesh_compression)"));
    assert!(details.contains("glTF WebP material textures (EXT_texture_webp)"));
    assert!(details.contains("glTF Basis Universal material textures (KHR_texture_basisu)"));
    assert!(details.contains("glTF primitive topology"));
    for label in [
        "POINTS",
        "LINES",
        "LINE_LOOP",
        "LINE_STRIP",
        "TRIANGLE_STRIP",
        "TRIANGLE_FAN",
    ] {
        assert!(details.contains(&format!("{label}  1")));
    }
    assert!(details.contains("Viewport picking uses point size and line width."));
    assert!(details.contains("TRIANGLES  2"));
    assert!(details.contains("Base color + emission (no NORMAL)  2"));
    assert!(details.contains("Vertex lighting (NORMAL only)  1"));
    assert!(details.contains("Authored tangent frame (NORMAL + TANGENT)  1"));
}

#[test]
fn mesh_asset_hover_reports_gpu_instance_groups_and_accessors() {
    let directory = workspace_fixture("gltf-instanced-asset-hover");
    std::fs::write(
        directory.join("forest.gltf"),
        r#"{"asset":{"version":"2.0"},"nodes":[{},{
        "name":"Forest","extensions":{"EXT_mesh_gpu_instancing":{"attributes":{"TRANSLATION":0,"ROTATION":1,"_COLOR_0":2,"_INSTANCE_DATA":3}}}
        }],"accessors":[{"count":128},{"count":128},{"count":128},{"count":128}]}"#,
    )
    .unwrap();
    let uri = workspace_file_uri(&directory.join("main.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let source = r#"component App inherits Window { property <string> forest <- @mesh-url("forest.gltf"); }"#;
    let cursor = analysis::Source::new(source).coordinates(source.find("forest.gltf").unwrap());
    let hover = completion::query(
        "textDocument/hover",
        &uri,
        source,
        Some(cursor),
        Some(&workspace),
    );
    let details = hover["contents"]["value"].as_str().unwrap();
    assert!(details.contains("EXT_mesh_gpu_instancing"));
    assert!(details.contains("Node #1  Forest  128 instances"));
    assert!(details.contains("_COLOR_0 → instance tint"));
    assert!(details.contains("_INSTANCE_DATA → WGSL input.instance_data"));
}

#[test]
fn authored_instance_prototypes_complete_from_the_same_table() {
    let source = r#"struct Actor { id: string, mesh: string, instance-of: string, instance-template: bool }
        component App inherits Window {
            property <[Actor]> other: [Actor { id: "sh-outside", mesh: "primitive:box" }];
            property <[Actor]> world <- [
                Actor { id: "sh-duplicate", mesh: "primitive:box" },
                Actor { id: "shape", mesh: "primitive:box", instance-template: true },
                Actor { id: "sh-duplicate", mesh: "primitive:sphere" },
                Actor { id: "sh-empty", mesh: "" },
                Actor { id: "sh-copy", mesh: "primitive:sphere", instance-of: "shape" },
                Actor { id: "sh-self", mesh: "primitive:box", instance-of: "sh|" },
                Actor { id: "sh-asset", mesh: @mesh-url("house.glb") }
            ];
        }"#;
    let items = complete_at(source);
    let candidates = items
        .iter()
        .map(|item| item["label"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(candidates, ["sh-asset", "shape"]);
    assert_eq!(items[1]["textEdit"]["newText"], "shape");
    let partial = r#"component App inherits Window {
        property <[Actor]> rows: [Actor { id: "prototype", mesh: "primitive:box" }, Actor { instance-of: "pr|"#;
    assert!(
        complete_at(partial)
            .iter()
            .any(|item| item["label"] == "prototype")
    );
}

#[test]
fn instance_root_completes_unique_coordinate_nodes_in_its_table() {
    let source = r#"struct Actor {
        id: string, parent: string, mesh: string,
        instance-root: string, instance-of: string, lod-of: string,
    }
    component App inherits Window {
        property <[Actor]> outside: [Actor { id: "stage-outside", mesh: "" }];
        property <[Actor]> world: [
            Actor { id: "stage-reference", mesh: "" },
            Actor { id: "stage-duplicate", mesh: "" },
            Actor { id: "stage-duplicate", mesh: "" },
            Actor { id: "stage-alternative", lod-of: "stage-reference", mesh: "primitive:box" },
            Actor { id: "stage-prototype", mesh: "primitive:sphere" },
            Actor { id: "stage-self", instance-of: "stage-prototype", instance-root: "stage-|" },
        ];
    }"#;
    let items = complete_at(source);
    let labels = items
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(labels, ["stage-prototype", "stage-reference"]);
    assert_eq!(items[1]["detail"], "Scene instance coordinate root");
    assert_eq!(items[1]["textEdit"]["newText"], "stage-reference");
}

#[test]
fn instance_picking_completion_and_signature_expose_the_full_address() {
    let partial =
        "component App inherits Window { property <hit3d> result: Scene3D.hit-instance-c|";
    let items = complete_at(partial);
    assert!(items.iter().any(|item| {
        item["label"] == "hit-instance-camera"
            && item["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("-> hit3d"))
    }));

    let call = "component App inherits Window { property <hit3d> result: Scene3D.ray-hit-instance(";
    let help = completion::signature_help(call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.ray-hit-instance(objects: [record] | scenemodel3d, origin: point3d, direction: vector3d, max-distance: float, row-index: int, mesh-node-index: int, instance-index: int, layer-mask?: int) -> hit3d"
    );
}

#[test]
fn material_blend_modes_complete_in_record_values() {
    let template = r#"struct Finish { blend-mode: string }
        component App inherits Window { property <Finish> finish: Finish { blend-mode: VALUE } }"#;
    for (prefix, expected) in [("sc", "screen"), ("mul", "multiply"), ("so", "source-over")] {
        let text = template.replace("VALUE", &format!("\"{prefix}|\""));
        let items = complete_at(&text);
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
}

#[test]
fn material_depth_modes_complete_in_record_values() {
    let template = r#"struct Finish { depth-draw-mode: string }
        component App inherits Window { property <Finish> finish: Finish { depth-draw-mode: VALUE } }"#;
    for (prefix, expected) in [
        ("opaque-o", "opaque-only"),
        ("opaque-p", "opaque-prepass"),
        ("al", "always"),
        ("ne", "never"),
    ] {
        let text = template.replace("VALUE", &format!("\"{prefix}|\""));
        let items = complete_at(&text);
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
}

#[test]
fn material_cull_modes_complete_in_record_values() {
    let template = r#"struct Finish { cull-mode: string }
        component App inherits Window { property <Finish> finish: Finish { cull-mode: VALUE } }"#;
    for (prefix, expected) in [("ba", "back"), ("fr", "front"), ("no", "none")] {
        let text = template.replace("VALUE", &format!("\"{prefix}|\""));
        let items = complete_at(&text);
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
}

#[test]
fn material_texture_channels_complete_for_color_and_scalar_maps() {
    let template = r#"struct Finish { FIELD: string }
        component App inherits Window { property <Finish> finish: Finish { FIELD: "|"} }"#;
    for (field, rgb) in xrack_parser::builtins::SCENE_MATERIAL_CHANNEL_FIELDS {
        let items = complete_at(&template.replace("FIELD", field));
        for channel in ["r", "g", "b", "a"] {
            assert!(
                items.iter().any(|item| item["label"] == channel),
                "{field}: {items:?}"
            );
        }
        assert_eq!(
            items.iter().any(|item| item["label"] == "rgb"),
            *rgb,
            "{field}: {items:?}"
        );
    }
}

#[test]
fn vertex_color_mask_options_complete_for_full_and_partial_values() {
    let template = r#"struct Finish { FIELD: string }
        component App inherits Window { property <Finish> finish: Finish { FIELD: "VALUE"} }"#;
    for field in xrack_parser::builtins::SCENE_VERTEX_MASK_FIELDS {
        let source = template.replace("FIELD", field);
        let items = complete_at(&source.replace("VALUE", "|"));
        for channel in ["none", "r", "g", "b", "a"] {
            assert!(
                items.iter().any(|item| item["label"] == channel),
                "{field}: {items:?}"
            );
        }
        let partial = source.replace("VALUE\"", "no|");
        let items = complete_at(&partial);
        assert!(
            items.iter().any(|item| item["label"] == "none"),
            "{field}: {items:?}"
        );
    }
}

#[test]
fn primitive_sizes_complete_and_accept_only_float_material_fields() {
    let source = r##"
struct PointFinish { WIDTH: float }
struct Actor {
    id: string, mesh: string, x: float, y: float, z: float,
    scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
    color: color, material: PointFinish,
}
export component Points inherits Window {
    property <PointFinish> finish: PointFinish { FIELD };
    SceneView3D { model: [
        Actor {
            id: "shape", mesh: "primitive:rectangle", x: 0, y: 0, z: 0,
            scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0,
            color: #fff, material: root.finish,
        }
    ]; }
}
"##;
    for field in ["point-size", "line-width"] {
        let source = source.replace("WIDTH", field);
        let items = complete_at(&source.replace("FIELD", &format!("{}|", &field[..6])));
        assert!(items.iter().any(|item| item["label"] == field));
        let valid = source.replace("FIELD", &format!("{field}: 5"));
        assert!(analysis::analyze(URI, &valid, None).diagnostics.is_empty());
        let cursor = analysis::Source::new(&valid).coordinates(valid.rfind(field).unwrap());
        let hover = completion::query("textDocument/hover", URI, &valid, Some(cursor), None);
        assert!(
            hover["contents"]["value"]
                .as_str()
                .is_some_and(|text| text.contains(&format!("{field}: float"))),
            "{hover:?}"
        );
        let invalid = valid
            .replace(&format!("{field}: float"), &format!("{field}: length"))
            .replace(&format!("{field}: 5"), &format!("{field}: 5px"));
        assert!(
            analysis::analyze(URI, &invalid, None)
                .diagnostics
                .values()
                .flatten()
                .any(|item| item["message"]
                    .as_str()
                    .is_some_and(|message| message.contains(field) && message.contains("float")))
        );
    }
}

#[test]
fn fresnel_fields_offer_record_completion_hover_and_types() {
    let fields = r##"
struct Finish {
    fresnel-power: float, fresnel-bias: float,
    clearcoat-fresnel-power: float, clearcoat-fresnel-scale-bias-enabled: bool,
}
struct Actor {
    id: string, mesh: string, x: float, y: float, z: float,
    scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
    color: color, material: Finish,
}
export component FresnelScene inherits Window {
    property <Finish> finish: Finish { FIELD };
    SceneView3D { model: [
        Actor {
            id: "panel", mesh: "primitive:rectangle", x: 0, y: 0, z: 0,
            scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0,
            color: #fff, material: root.finish,
        }
    ]; }
}
"##;
    let items = complete_at(&fields.replace("FIELD", "clearcoat-fresnel-sc|"));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "clearcoat-fresnel-scale-bias-enabled"),
        "{items:?}"
    );
    let valid = fields.replace("FIELD",
        "fresnel-power: 5.0, fresnel-bias: 0.15, clearcoat-fresnel-power: 3.0, clearcoat-fresnel-scale-bias-enabled: true");
    let diagnostics = analysis::analyze(URI, &valid, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let source = analysis::Source::new(&valid);
    let cursor = source.coordinates(valid.rfind("clearcoat-fresnel-power").unwrap());
    let hover = completion::query("textDocument/hover", URI, &valid, Some(cursor), None);
    assert!(
        hover["contents"]["value"]
            .as_str()
            .is_some_and(|value| value.contains("clearcoat-fresnel-power: float")),
        "{hover:?}"
    );
    let invalid = valid
        .replace(
            "clearcoat-fresnel-power: float",
            "clearcoat-fresnel-power: string",
        )
        .replace(
            "clearcoat-fresnel-power: 3.0",
            "clearcoat-fresnel-power: \"wrong\"",
        );
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            let message = item["message"].as_str().unwrap_or_default();
            message.contains("clearcoat-fresnel-power") && message.contains("float")
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn material_light_probe_fields_are_completed_and_type_checked() {
    let source = r#"
        struct Surface { light-probe: string }
        struct Actor {
            id: string, mesh: string, x: float, y: float, z: float,
            scale-x: float, scale-y: float, scale-z: float,
            yaw: float, pitch: float, roll: float, color: color, material: Surface,
        }
        export component App inherits Window {
            property <Surface> finish: Surface { light-probe: "" };
            property <[Actor]> actors;
            SceneView3D { model <- root.actors; }
        }
    "#;
    let items = complete_at(&source.replace("light-probe: \"\"", "light-pr|"));
    assert!(
        items.iter().any(|item| item["label"] == "light-probe"),
        "{items:?}"
    );
    let valid = analysis::analyze(URI, source, None);
    assert!(valid.diagnostics.is_empty(), "{:?}", valid.diagnostics);
    let invalid = source
        .replace("light-probe: string", "light-probe: bool")
        .replace("light-probe: \"\"", "light-probe: true");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|item| {
        item["message"]
            .as_str()
            .is_some_and(|message| message.contains("light-probe") && message.contains("string"))
    }));
}

#[test]
fn parametric_geometry_completes_shapes_and_checks_field_types() {
    let template = r##"
struct Shape { shape: string, segments: int, grid-xy: bool }
struct Actor {
    id: string, x: float, y: float, z: float, yaw: float, pitch: float, roll: float,
    scale-x: float, scale-y: float, scale-z: float, color: color, geometry: Shape,
}
export component Demo inherits Window {
    SceneView3D {
        model <- [Actor { id: "shape", x: 0, y: 0, z: 0, yaw: 0, pitch: 0, roll: 0,
            scale-x: 1, scale-y: 1, scale-z: 1, color: #fff,
            geometry: Shape { shape: KIND, segments: VALUE, grid-xy: true },
        }];
    }
}
"##;
    for (prefix, shape) in [
        ("to", "torus"),
        ("axis-", "axis-grid"),
        ("ca", "capsule"),
        ("sp", "sphere"),
        ("cy", "cylinder"),
    ] {
        let items = complete_at(
            &template
                .replace("KIND", &format!("\"{prefix}|\""))
                .replace("VALUE", "16"),
        );
        assert!(items.iter().any(|item| item["label"] == shape), "{items:?}");
    }
    let good = template
        .replace("KIND", "\"axis-grid\"")
        .replace("VALUE", "16");
    let wrong_plane_type = good
        .replace("grid-xy: bool", "grid-xy: int")
        .replace("grid-xy: true", "grid-xy: 1");
    let diagnostics = analysis::analyze(URI, &wrong_plane_type, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"].as_str().is_some_and(|message| {
                message.contains("3D geometry")
                    && message.contains("grid-xy")
                    && message.contains("bool")
            })
        }),
        "{diagnostics:?}"
    );
    assert!(analysis::analyze(URI, &good, None).diagnostics.is_empty());
    let bad = good
        .replace("segments: int", "segments: float")
        .replace("segments: 16", "segments: 16.5");
    let diagnostics = analysis::analyze(URI, &bad, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            let message = item["message"].as_str().unwrap_or_default();
            message.contains("3D geometry")
                && message.contains("segments")
                && message.contains("int")
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn physics_world_completion_and_mutation_diagnostics() {
    let source =
        "export component Demo inherits Window { property <physicsworld3d> world: Physics3D.ne|; }";
    let items = complete_at(source);
    assert!(items.iter().any(|item| item["label"] == "new"), "{items:?}");
    let source = "component Demo inherits Window { property <physicsworld3d> world; callback run(); run() => { Physics3D.add-b|";
    let items = complete_at(source);
    assert!(
        items.iter().any(|item| item["label"] == "add-box"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { property <physicsworld3d> world; callback run(); run() => { Physics3D.add-sphere(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.add-sphere(world: physicsworld3d, center: point3d, radius: float, mass: float, friction: float, restitution: float) -> int"
    );

    let source = "component Demo inherits Window { property <physicsworld3d> world; callback run(); run() => { Physics3D.set-kin|";
    let items = complete_at(source);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "set-kinematic-target"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { property <physicsworld3d> world; callback run(); run() => { Physics3D.set-kinematic-target(root.world, 1, ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-kinematic-target(world: physicsworld3d, body: int, center: point3d, rotation: vector3d) -> bool"
    );
    assert_eq!(help["activeParameter"], 2);

    let source = "component Demo inherits Window { property <physicsworld3d> world; property <[int]> entered: Physics3D.trigger-en|";
    let items = complete_at(source);
    assert!(
        items.iter().any(|item| item["label"] == "trigger-entered"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { property <physicsworld3d> world; property <[int]> entered: Physics3D.trigger-entered(root.world, ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.trigger-entered(world: physicsworld3d, trigger: int) -> [int]"
    );
    let source = "component Demo inherits Window { property <physicsworld3d> world; callback run(); run() => { Physics3D.set-coll|";
    let items = complete_at(source);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "set-collision-filter"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { property <physicsworld3d> world; callback run(); run() => { Physics3D.set-collision-filter(root.world, 1, 2, ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-collision-filter(world: physicsworld3d, body: int, group: int, ignore-groups: int) -> bool"
    );
    assert_eq!(help["activeParameter"], 3);

    let source = "component Demo inherits Window { property <physicsworld3d> world; callback run(); run() => { Physics3D.add-revo|";
    let items = complete_at(source);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "add-revolute-joint"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { property <physicsworld3d> world; property <float> angle: Physics3D.joint-position(root.world, ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.joint-position(world: physicsworld3d, joint: int) -> float"
    );
    assert_eq!(help["activeParameter"], 1);

    let rejected = "export component Demo inherits Window { property <physicsworld3d> world; property <bool> invalid <- Physics3D.set-collision-filter(root.world, 1, 2, 0); }";
    let diagnostics = analysis::analyze(URI, rejected, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|message| message.contains("impure callback"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn physics_character_options_complete_and_report_parameter_types() {
    let items = complete_at(
        "component Demo inherits Window { callback run(); run() => { Physics3D.set-character-o|",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "set-character-options"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { callback run(); run() => { Physics3D.set-character-options(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-character-options(world: physicsworld3d, body: int, step-height: float, snap-distance: float, max-slope: float, push-mass: float) -> bool"
    );
    let resized = complete_at(
        "component Demo inherits Window { callback run(); run() => { Physics3D.set-character-sh| } }",
    );
    assert!(
        resized
            .iter()
            .any(|item| item["label"] == "set-character-shape")
    );
    let source = "component Demo inherits Window { callback run(); run() => { Physics3D.set-character-shape(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-character-shape(world: physicsworld3d, body: int, radius: float, segment-height: float) -> bool"
    );
    let climbing = complete_at(
        "component Demo inherits Window { callback run(); run() => { Physics3D.set-character-cli| } }",
    );
    assert!(
        climbing
            .iter()
            .any(|item| item["label"] == "set-character-climbing")
    );
    let source = "component Demo inherits Window { callback run(); run() => { Physics3D.set-character-climbing(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-character-climbing(world: physicsworld3d, body: int, enabled: bool) -> bool"
    );
}

#[test]
fn kinematic_contact_modes_have_typed_completions_and_require_callbacks() {
    let items = complete_at(
        "component Demo inherits Window { callback edit(); edit() => { Physics3D.set-kinematic-contact-|",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "set-kinematic-contact-reports"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { callback edit(); edit() => { Physics3D.set-kinematic-contact-reports(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-kinematic-contact-reports(world: physicsworld3d, static-kinematic: bool, kinematic-kinematic: bool) -> bool"
    );
    let invalid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            out property <bool> edited <- Physics3D.set-kinematic-contact-reports(root.world, true, false);
        }
    "#;
    let result = analysis::analyze(URI, invalid, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|item| item["message"]
                .as_str()
                .is_some_and(|message| message.contains("requires an impure callback"))),
        "{:?}",
        result.diagnostics,
    );
}

#[test]
fn physics_body_declarations_offer_completions_and_check_record_shapes() {
    let items = complete_at(
        "component Demo inherits Window { callback edit(); edit() => { Physics3D.sync-|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "sync-bodies"),
        "{items:?}"
    );
    let source =
        "component Demo inherits Window { callback edit(); edit() => { Physics3D.sync-bodies(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.sync-bodies(world: physicsworld3d, bodies: [record]) -> bool"
    );
    let kinds = complete_at(
        r#"struct Body { body-kind: string } component Demo inherits Window { property <Body> body: Body { body-kind: "kin|" } }"#,
    );
    assert!(
        kinds.iter().any(|item| item["label"] == "kinematic"),
        "{kinds:?}"
    );
    let invalid = r#"
        struct Shape { shape: bool }
        struct Body { id: string, body-kind: string, position: point3d, shapes: [Shape] }
        export component Demo inherits Window {
            property <physicsworld3d> world;
            property <[Body]> bodies;
            callback sync();
            sync() => { Physics3D.sync-bodies(root.world, root.bodies); }
        }
    "#;
    let result = analysis::analyze(URI, invalid, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|item| item["message"]
                .as_str()
                .is_some_and(|message| message
                    .contains("collision-shapes field `shape` requires type string"))),
        "{:?}",
        result.diagnostics,
    );
}

#[test]
fn physics_joint_break_limits_expose_thresholds_and_report_queries() {
    let items = complete_at(
        "component Demo inherits Window { callback arm(); arm() => { Physics3D.set-joint-br|",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "set-joint-break-impulse"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { property <physicsworld3d> world; callback arm(); arm() => { Physics3D.set-joint-break-impulse(root.world, 1, 0.5, ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-joint-break-impulse(world: physicsworld3d, joint: int, linear-limit: float, angular-limit: float) -> bool"
    );
    assert_eq!(help["activeParameter"], 3);
    let source = "component Demo inherits Window { property <physicsworld3d> world; out property <[int]> broken <- Physics3D.broken-joints(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.broken-joints(world: physicsworld3d) -> [int]"
    );
    let invalid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            out property <bool> accepted <- Physics3D.set-joint-break-impulse(root.world, 1, 0.5, 0);
        }
    "#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| item["message"]
            .as_str()
            .is_some_and(|message| message.contains("requires an impure callback"))),
        "{diagnostics:?}"
    );
}

#[test]
fn physics_position_motor_completes_and_requires_a_mutating_callback() {
    let items = complete_at(
        "component Demo inherits Window { callback drive(); drive() => { Physics3D.set-joint-pos|",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "set-joint-position-motor"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { property <physicsworld3d> world; callback drive(); drive() => { Physics3D.set-joint-position-motor(root.world, 1, 62, ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-joint-position-motor(world: physicsworld3d, joint: int, target: float, stiffness: float, damping: float, max-force: float) -> bool"
    );
    assert_eq!(help["activeParameter"], 3);

    let invalid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            out property <bool> accepted <- Physics3D.set-joint-position-motor(root.world, 1, 62, 100, 18, 55);
        }
    "#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| item["message"]
            .as_str()
            .is_some_and(|message| message.contains("requires an impure callback"))),
        "{diagnostics:?}"
    );
}

#[test]
fn physics_world_settings_have_typed_completions_and_runtime_effects() {
    let items = complete_at(
        "component Demo inherits Window { callback edit(); edit() => { Physics3D.set-ccd|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "set-ccd-substeps"),
        "{items:?}"
    );
    let source =
        "component Demo inherits Window { callback edit(); edit() => { Physics3D.set-soft-ccd(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-soft-ccd(world: physicsworld3d, body: int, distance: float) -> bool"
    );
    let invalid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            out property <bool> edited <- Physics3D.set-gravity(root.world, Vector3D.new(0, -10, 0));
        }
    "#;
    let result = analysis::analyze(URI, invalid, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|item| item["message"]
                .as_str()
                .is_some_and(|message| message.contains("requires an impure callback"))),
        "{:?}",
        result.diagnostics,
    );
}

#[test]
fn scene_physics_debug_properties_complete_and_type_check() {
    let items = complete_at("component Demo inherits Window { SceneView3D { physics-|");
    for label in ["physics-world", "physics-debug", "physics-debug-body"] {
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let valid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            SceneView3D { physics-world <- root.world; physics-debug <- true; physics-debug-body <- 3; }
        }
    "#;
    let result = analysis::analyze(URI, valid, None);
    assert!(
        result.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        result.diagnostics
    );
    let invalid = valid.replace(
        "physics-world <- root.world",
        "physics-world: \"not a world\"",
    );
    let result = analysis::analyze(URI, &invalid, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|item| item["message"]
                .as_str()
                .is_some_and(|message| message.contains("physicsworld3d"))),
        "{:?}",
        result.diagnostics,
    );
}

#[test]
fn scene_random_instances_check_count_and_complete_settings() {
    let source = r#"
        struct Scatter { count: int, position-min: vector3d }
        struct Actor {
            id: string, mesh: string, x: float, y: float, z: float,
            scale-x: float, scale-y: float, scale-z: float,
            yaw: float, pitch: float, roll: float, color: color, random-instances: Scatter,
        }
        export component App inherits Window {
            SceneView3D {
                model <- [Actor {
                    id: "cube", mesh: "primitive:box", x: 0, y: 0, z: 0,
                    scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0, color: #fff,
                    random-instances: Scatter { count: 4, position-min: Vector3D.new(0, 0, 0) },
                }];
            }
        }
    "#;
    let items = complete_at(&source.replace(
        "random-instances: Scatter { count: 4, position-min: Vector3D.new(0, 0, 0) }",
        "random-inst|",
    ));
    let completes = items.iter().any(|item| item["label"] == "random-instances");
    assert!(completes, "{items:?}");
    let valid = analysis::analyze(URI, source, None);
    assert!(
        valid.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        valid.diagnostics
    );
    let bad = source
        .replace("count: int", "count: bool")
        .replace("count: 4", "count: true");
    let invalid = analysis::analyze(URI, &bad, None);
    let rejects = invalid.diagnostics.values().flatten().any(|item| {
        item["message"].as_str().is_some_and(|message| {
            message.contains("random-instances")
                && message.contains("`count`")
                && message.contains("int")
        })
    });
    assert!(rejects, "{:?}", invalid.diagnostics);
    let modes = complete_at(
        r#"
        struct Scatter { count: int, color-model: string }
        component App inherits Window {
            property <instancetable3d> table <- Scene3D.random-instance-table(
                Scatter { count: 16, color-model: "h|" });
        }
    "#,
    );
    assert!(modes.iter().any(|item| item["label"] == "hsv"));
    assert!(modes.iter().any(|item| item["label"] == "hsl"));

    let prefix = "component App inherits Window { property <instancetable3d> table: Scene3D.";
    let items = complete_at(&(prefix.to_owned() + "random-instance-t|"));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "random-instance-table")
    );
    let call = prefix.to_owned() + "random-instance-table(";
    let help = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.random-instance-table(settings: record) -> instancetable3d"
    );
    let invalid = analysis::analyze(
        URI,
        r#"
        struct Scatter { count: bool }
        export component App inherits Window {
            out property <instancetable3d> table <- Scene3D.random-instance-table(Scatter { count: true });
        }
    "#,
        None,
    );
    assert!(invalid.diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("`count` requires type int"))
    }));
}

#[test]
fn instance_start_index_completes_as_an_integer() {
    let source = r#"
        struct Actor {
            id: string, mesh: string, color: color, x: float, y: float, z: float,
            scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
            instance-start-index: int, instance-count-override: int
        }
        component Demo inherits Window {
            property <[Actor]> items: [];
            SceneView3D { model <- root.items; }
            property <Actor> authored-actor: Actor {
                id: "box", mesh: "primitive:box", color: #fff, x: 0, y: 0, z: 0,
                scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0,
                instance-start-index: 2, instance-count-override: 4
            };
        }
    "#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let candidates = complete_at(&source.replace("instance-start-index: 2", "instance-st|"));
    assert!(
        candidates
            .iter()
            .any(|item| item["label"] == "instance-start-index" && item["detail"] == "int")
    );
    let invalid = source.replace("instance-start-index: int", "instance-start-index: bool");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn scene_instance_data_completes_and_checks_vector_fields() {
    let source = r#"
        struct Channels { x: float, y: float, z: float, w: float }
        struct Actor {
            id: string, mesh: string, x: float, y: float, z: float,
            scale-x: float, scale-y: float, scale-z: float,
            yaw: float, pitch: float, roll: float, color: color, instance-data: Channels,
        }
        export component App inherits Window {
            SceneView3D {
                model <- [Actor {
                    id: "panel", mesh: "primitive:box", x: 0, y: 0, z: 0,
                    scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0,
                    color: #ffffff, instance-data: Channels { x: 1, y: 0, z: 0, w: 0.2 },
                }];
            }
        }
    "#;
    let items = complete_at(&source.replace(
        "instance-data: Channels { x: 1, y: 0, z: 0, w: 0.2 }",
        "instance-da|",
    ));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "instance-data"
                && item["detail"] == r#"record<"Channels">"#),
        "{items:?}"
    );
    let valid = analysis::analyze(URI, source, None);
    assert!(
        valid.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        valid.diagnostics
    );

    let invalid = source
        .replace("z: float, w: float }", "z: float, w: bool }")
        .replace("w: 0.2", "w: true");
    let result = analysis::analyze(URI, &invalid, None);
    let rejects_type = result.diagnostics.values().flatten().any(|item| {
        item["message"].as_str().is_some_and(|message| {
            message.contains("instance-data")
                && message.contains("`w`")
                && message.contains("float")
        })
    });
    assert!(rejects_type, "{:?}", result.diagnostics);
}

#[test]
fn scene_model_render_fields_complete_and_type_check() {
    let source = r#"
        struct Actor {
            id: string, mesh: string, x: float, y: float, z: float, instance-root: string,
            scale-x: float, scale-y: float, scale-z: float,
            yaw: float, pitch: float, roll: float, color: color, depth-bias: float,
            motion-vector-enabled: bool, motion-vector-scale: float, instance-has-transparency: bool,
            instance-depth-sorting: bool,
            instance-shadow-bounds-min: vector3d, instance-shadow-bounds-max: vector3d,
            instancing-lod-min: float, instancing-lod-max: float, instancing-lod-factor: float,
        }
        export component App inherits Window {
            SceneView3D {
                model <- [Actor {
                    id: "panel", mesh: "primitive:box", x: 0, y: 0, z: 0,
                    scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0,
                    color: #ffffff, depth-bias: -0.5, instance-root: "base",
                    motion-vector-enabled: false, motion-vector-scale: 0.5, instance-has-transparency: true,
                    instance-depth-sorting: false,
                    instance-shadow-bounds-min: Vector3D.new(-1, -1, -1),
                    instance-shadow-bounds-max: Vector3D.new(1, 1, 1),
                    instancing-lod-min: 2, instancing-lod-max: 24, instancing-lod-factor: 0.8,
                }];
            }
        }
    "#;
    let fields = [
        (
            "instance-shadow-bounds-min",
            "Vector3D.new(-1, -1, -1)",
            "vector3d",
            "instance-shadow-bounds-mi|",
            "bool",
            "true",
        ),
        (
            "instance-shadow-bounds-max",
            "Vector3D.new(1, 1, 1)",
            "vector3d",
            "instance-shadow-bounds-ma|",
            "bool",
            "true",
        ),
        (
            "instance-depth-sorting",
            "false",
            "bool",
            "instance-depth-s|",
            "float",
            "1.0",
        ),
        (
            "instance-has-transparency",
            "true",
            "bool",
            "instance-has-t|",
            "float",
            "1.0",
        ),
        ("depth-bias", "-0.5", "float", "depth-b|", "bool", "true"),
        (
            "motion-vector-enabled",
            "false",
            "bool",
            "motion-vector-e|",
            "float",
            "0.3",
        ),
        (
            "motion-vector-scale",
            "0.5",
            "float",
            "motion-vector-s|",
            "bool",
            "true",
        ),
        (
            "instancing-lod-min",
            "2",
            "float",
            "instancing-lod-mi|",
            "bool",
            "false",
        ),
        (
            "instancing-lod-max",
            "24",
            "float",
            "instancing-lod-ma|",
            "bool",
            "true",
        ),
        (
            "instancing-lod-factor",
            "0.8",
            "float",
            "instancing-lod-fa|",
            "bool",
            "true",
        ),
        (
            "instance-root",
            r#""base""#,
            "string",
            "instance-ro|",
            "bool",
            "true",
        ),
    ];
    let valid = analysis::analyze(URI, source, None);
    assert!(
        valid.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        valid.diagnostics
    );
    for (field, value, ty, prefix, wrong_type, wrong_value) in fields {
        let items = complete_at(&source.replace(&format!("{field}: {value}"), prefix));
        let completes = items
            .iter()
            .any(|item| item["label"] == field && item["detail"] == ty);
        assert!(completes, "{field} {items:?}");

        let invalid = source
            .replace(&format!("{field}: {ty}"), &format!("{field}: {wrong_type}"))
            .replace(
                &format!("{field}: {value}"),
                &format!("{field}: {wrong_value}"),
            );
        let result = analysis::analyze(URI, &invalid, None);
        let rejects_type = result.diagnostics.values().flatten().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|message| message.contains(field) && message.contains(ty))
        });
        assert!(rejects_type, "{:?}", result.diagnostics);
    }
}

#[test]
fn material_workflow_and_glossiness_channel_complete_and_type_check() {
    let items = complete_at(
        r#"struct Finish { material-workflow: string } component App inherits Window {
            property <Finish> finish: Finish { material-workflow: "spec|" }
        }"#,
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "specular-glossiness"),
        "{items:?}"
    );
    let items = complete_at(
        r#"struct Finish { glossiness-channel: string } component App inherits Window {
            property <Finish> finish: Finish { glossiness-channel: "|" }
        }"#,
    );
    assert!(items.iter().any(|item| item["label"] == "a"));
    assert!(!items.iter().any(|item| item["label"] == "rgb"));
    let items = complete_at(
        r#"struct Finish { opacity-channel: string } component App inherits Window {
            property <Finish> finish: Finish { opacity-channel: "|" }
        }"#,
    );
    for channel in ["r", "g", "b", "a"] {
        assert!(
            items.iter().any(|item| item["label"] == channel),
            "{items:?}"
        );
    }
    assert!(!items.iter().any(|item| item["label"] == "rgb"));
    let fields = complete_at(
        r#"struct Finish { invert-opacity-map-value: bool } component App inherits Window {
            property <Finish> finish: Finish { invert-op| }
        }"#,
    );
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "invert-opacity-map-value" && item["detail"] == "bool")
    );
    let source = r#"
        struct Finish { glossiness: string }
        struct Actor {
            id: string, mesh: string, x: float, y: float, z: float,
            scale-x: float, scale-y: float, scale-z: float,
            yaw: float, pitch: float, roll: float, color: color, material: Finish,
        }
        export component App inherits Window {
            property <[Actor]> actors;
            SceneView3D { model <- root.actors; }
        }
    "#;
    let result = analysis::analyze(URI, source, None);
    let invalid_glossiness = result.diagnostics.values().flatten().any(|item| {
        item["message"]
            .as_str()
            .is_some_and(|message| message.contains("glossiness") && message.contains("float"))
    });
    assert!(invalid_glossiness, "{:?}", result.diagnostics);
    let invalid = source.replace("glossiness: string", "opacity: bool");
    let result = analysis::analyze(URI, &invalid, None);
    assert!(result.diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("opacity") && message.contains("float"))
    }));
    for field in [
        "opacity-map",
        "metalness-map",
        "roughness-map",
        "specular-reflection-map",
        "height-map",
    ] {
        let invalid = source.replace("glossiness: string", &format!("{field}: bool"));
        let result = analysis::analyze(URI, &invalid, None);
        assert!(result.diagnostics.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains(field))
        }));
    }
    let valid = source.replace("glossiness: string", "invert-opacity-map-value: bool");
    let result = analysis::analyze(URI, &valid, None);
    assert!(
        result.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        result.diagnostics
    );
    let invalid = valid.replace(
        "invert-opacity-map-value: bool",
        "invert-opacity-map-value: float",
    );
    let result = analysis::analyze(URI, &invalid, None);
    assert!(result.diagnostics.values().flatten().any(|issue| {
        issue["message"].as_str().is_some_and(|message| {
            message.contains("invert-opacity-map-value") && message.contains("bool")
        })
    }));
    let hints = complete_at(
        r#"struct Finish { height-channel: string } component App inherits Window {
            property <Finish> finish: Finish { height-channel: "|" }
        }"#,
    );
    assert!(hints.iter().any(|item| item["label"] == "r"));
    assert!(!hints.iter().any(|item| item["label"] == "rgb"));
    let invalid = source.replace("glossiness: string", "max-height-map-samples: float");
    let result = analysis::analyze(URI, &invalid, None);
    assert!(result.diagnostics.values().flatten().any(|issue| {
        issue["message"].as_str().is_some_and(|message| {
            message.contains("max-height-map-samples") && message.contains("int")
        })
    }));
    for (member, expected, wrong) in [
        ("specular-tint", "float", "color"),
        ("emissive-factor", "vector3d", "color"),
        ("iridescence-factor", "float", "bool"),
        ("iridescence-index-of-refraction", "float", "bool"),
        ("iridescence-thickness-minimum", "float", "bool"),
        ("iridescence-thickness-maximum", "float", "bool"),
        ("iridescence-channel", "string", "bool"),
        ("iridescence-thickness-channel", "string", "bool"),
        ("sheen-color", "color", "string"),
        ("sheen-roughness", "float", "bool"),
        ("sheen-roughness-channel", "string", "bool"),
    ] {
        let complete = format!(
            r#"struct Finish {{ {member}: {expected} }} component App inherits Window {{
            property <Finish> finish: Finish {{ {}| }}
        }}"#,
            &member[..member.len() - 2]
        );
        assert!(
            complete_at(&complete)
                .iter()
                .any(|item| item["label"] == member && item["detail"] == expected)
        );
        let invalid = source.replace("glossiness: string", &format!("{member}: {wrong}"));
        let result = analysis::analyze(URI, &invalid, None);
        assert!(result.diagnostics.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains(member) && message.contains(expected))
        }));
    }
}

#[test]
fn authored_physics_scene_completes_local_joint_declarations() {
    let source =
        "component App inherits Window { callback install(); install() => { Physics3D.sync-scene(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.sync-scene(world: physicsworld3d, bodies: [record], joints: [record]) -> bool"
    );
    let kinds = complete_at(
        r#"struct Joint { joint-kind: string } component App inherits Window { property <Joint> hinge: Joint { joint-kind: "revo|" } }"#,
    );
    assert!(
        kinds.iter().any(|item| item["label"] == "revolute"),
        "{kinds:?}"
    );
    let invalid = r#"
        struct Shape { shape: string }
        struct Body { id: string, body-kind: string, position: point3d, shapes: [Shape] }
        struct Joint {
            id: string, joint-kind: string, first: string, second: string,
            first-anchor: float, second-anchor: point3d,
        }
        export component Demo inherits Window {
            property <physicsworld3d> world;
            property <[Body]> bodies;
            property <[Joint]> joints;
            callback install();
            install() => { Physics3D.sync-scene(root.world, root.bodies, root.joints); }
        }
    "#;
    let result = analysis::analyze(URI, invalid, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|issue| issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("point3d field named `first-anchor`"))),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn solid_contact_event_commands_expose_typed_list_reads() {
    let items =
        complete_at("component App inherits Window { property <[int]> hits: Physics3D.contact-en|");
    assert!(
        items.iter().any(|item| item["label"] == "contact-entered"),
        "{items:?}"
    );
    let call = "component App inherits Window { property <[int]> hits: Physics3D.contact-entered(";
    let help = completion::signature_help(call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.contact-entered(world: physicsworld3d, body: int) -> [int]"
    );
    let impure = r#"
        export component App inherits Window {
            property <physicsworld3d> world;
            property <bool> track <- Physics3D.set-contact-events(root.world, 1, true);
        }
    "#;
    let result = analysis::analyze(URI, impure, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|issue| issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("requires an impure callback"))),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn combine_completes_with_typed_scenes_and_resolves_both_camera_lists() {
    let source = r#"
        struct Actor {
            id: string, mesh: string, camera-kind: string, x: float, y: float, z: float,
            scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
            color: color, lod-switch: bool, lod-camera: string, lod-fade-distance: float,
        }
        component Demo inherits Window {
            property <Actor> defaults: Actor {
                id: "", mesh: "", camera-kind: "", x: 0, y: 0, z: 5,
                scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0, color: #fff,
                lod-switch: false, lod-camera: "", lod-fade-distance: 0,
            };
            property <scenemodel3d> shared: Scene3D.prepare([
                Actor { id: "base-eye", camera-kind: "perspective", ..root.defaults },
            ]);
            property <scenemodel3d> local: Scene3D.prepare([
                Actor { id: "local-eye", camera-kind: "orthographic", ..root.defaults },
                Actor { id: "group", lod-switch: true, lod-camera: "base-eye", ..root.defaults },
            ]);
            property <scenemodel3d> combined: Scene3D.combine(root.shared, root.local);
            SceneView3D { model: root.combined; camera: "local-eye"; }
        }
    "#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let candidates = complete_at(&source.replace("Scene3D.combine", "Scene3D.comb|"));
    assert!(candidates.iter().any(|item| item["label"] == "combine"));
    let offset = source.find("combine(").unwrap() + "combine(".len();
    let help = completion::signature_help(
        source,
        analysis::Source::new(source).coordinates(offset),
        None,
    );
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.combine(shared: scenemodel3d, local: scenemodel3d) -> scenemodel3d"
    );
    let cameras = complete_at(&source.replace("camera: \"local-eye\"", "camera: \"|\""));
    for camera in ["base-eye", "local-eye"] {
        assert!(
            cameras.iter().any(|item| item["label"] == camera),
            "{cameras:?}"
        );
    }
    let cameras = complete_at(&source.replace("lod-camera: \"base-eye\"", "lod-camera: \"|\""));
    let names: Vec<_> = cameras
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert_eq!(names, ["base-eye", "local-eye"]);
    assert_eq!(
        request_at(
            "textDocument/definition",
            URI,
            &source.replace("lod-camera: \"base-eye\"", "lod-camera: \"base-|eye\""),
            None
        ),
        location_at(
            URI,
            &source.replace("id: \"base-eye\"", "id: \"|base-eye\""),
            "base-eye"
        )
    );
    let fields = complete_at(&source.replace("lod-camera: \"base-eye\",", "lod-fade-d|"));
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "lod-fade-distance" && item["detail"] == "float")
    );
}

#[test]
fn prepared_scene_uses_a_builtin_type_and_typed_prepare_signature() {
    let items = complete_at("component Demo inherits Window { property <scenem|");
    assert!(
        items.iter().any(|item| item["label"] == "scenemodel3d"),
        "{items:?}"
    );
    let items = complete_at(
        "component Demo inherits Window { property <scenemodel3d> scene: Scene3D.prep|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "prepare"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { property <scenemodel3d> scene: Scene3D.prepare(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.prepare(objects: [record], world?: physicsworld3d) -> scenemodel3d"
    );
    let invalid = r#"
        export component Demo inherits Window {
            property <scenemodel3d> scene;
            property <scenemodel3d> nested <- Scene3D.prepare(root.scene);
        }
    "#;
    let result = analysis::analyze(URI, invalid, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|issue| issue["message"]
                .as_str()
                .is_some_and(|message| message
                    .contains("Scene3D.prepare requires a scene object record list"))),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn instance_table_windows_complete_and_check_signature() {
    let prefix = "component App inherits Window { property <instancetable3d> table: Scene3D.";
    let items = complete_at(&(prefix.to_owned() + "slice-inst|"));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "slice-instance-table")
    );
    let call = prefix.to_owned() + "slice-instance-table(";
    let help = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.slice-instance-table(table: instancetable3d, start: int, count: int) -> instancetable3d"
    );
    let source = r#"
        export component App inherits Window {
            property <instancetable3d> pool;
            out property <instancetable3d> window <- Scene3D.slice-instance-table(root.pool, 2, -1);
        }
    "#;
    assert!(
        analysis::analyze(URI, source, None)
            .diagnostics
            .values()
            .flatten()
            .next()
            .is_none()
    );
    let invalid = source.replace("root.pool, 2", "root.pool, false");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|issue| {
            issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("int"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn authored_instance_table_signature_and_schema_diagnostics() {
    let prefix = "component App inherits Window { property <instancetable3d> table: Scene3D.";
    let items = complete_at(&(prefix.to_owned() + "instance-ta|"));
    assert!(items.iter().any(|item| item["label"] == "instance-table"));
    let call = prefix.to_owned() + "instance-table(";
    let help = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.instance-table(rows: [record]) -> instancetable3d"
    );
    let prefix = "component App inherits Window { property <instance3d> item: Scene3D.";
    let items = complete_at(&(prefix.to_owned() + "table-i|"));
    assert!(items.iter().any(|item| item["label"] == "table-instance"));
    let call = prefix.to_owned() + "table-instance(";
    let help = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.table-instance(table: instancetable3d, index: int) -> instance3d"
    );
    let items = complete_at(
        "component App inherits Window { property <instancetable3d> table; property <instance3d> item: Scene3D.table-instance(root.table, 0); property <vector3d> axis: root.item.axis-| }",
    );
    assert!(items.iter().any(|item| item["label"] == "axis-x"));
    let invalid = r#"
        struct Placement { scale: float }
        export component App inherits Window {
            property <[Placement]> rows;
            property <instancetable3d> table <- Scene3D.instance-table(root.rows);
        }
    "#;
    let result = analysis::analyze(URI, invalid, None);
    assert!(result.diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("requires a vector3d field named `scale`"))
    }));
}

#[test]
fn scene_repeat_rows_signature_and_schema() {
    let prefix = "component App inherits Window { property <scenemodel3d> scene: Scene3D.";
    let items = complete_at(&(prefix.to_owned() + "repeat-r|"));
    assert!(items.iter().any(|item| item["label"] == "repeat-rows"));
    let call = prefix.to_owned() + "repeat-rows(";
    let help = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.repeat-rows(fragment: scenemodel3d, rows: [record]) -> scenemodel3d"
    );
    let source = r#"
        struct Placement { position: point3d, active: int }
        export component Demo inherits Window {
            property <scenemodel3d> fragment;
            property <[Placement]> placements;
            property <scenemodel3d> scene <- Scene3D.repeat-rows(root.fragment, root.placements);
        }
    "#;
    let invalid = analysis::analyze(URI, source, None);
    assert!(invalid.diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("requires a bool field named `active`"))
    }));
    let valid = analysis::analyze(URI, &source.replace("active: int", "active: bool"), None);
    assert!(
        valid.diagnostics.values().all(Vec::is_empty),
        "{:?}",
        valid.diagnostics
    );
}

#[test]
fn scene_model_body_attachment_completes_and_checks_its_type() {
    let source = r#"
        struct BodyVisual {
            id: string, mesh: string, x: float, y: float, z: float, scale-x: float, scale-y: float,
            scale-z: float, yaw: float, pitch: float, roll: float, color: color,
            physics-body: string,
        }
        export component Demo inherits Window {
            property <physicsworld3d> world;
            SceneView3D {
                physics-world <- root.world;
                model <- [BodyVisual {
                    id: "visual", mesh: "primitive:box", x: 0, y: 0, z: 0, scale-x: 1, scale-y: 1, scale-z: 1,
                    yaw: 0, pitch: 0, roll: 0, color: #ffffff, physics-body: "mover",
                }];
            }
        }
    "#;
    let items = complete_at(&source.replace("physics-body: \"mover\"", "physics-b|"));
    assert!(
        items.iter().any(|item| item["label"] == "physics-body"),
        "{items:?}"
    );
    let valid = analysis::analyze(URI, source, None);
    assert!(
        valid.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        valid.diagnostics
    );
    let invalid = source
        .replace("physics-body: string", "physics-body: int")
        .replace("physics-body: \"mover\"", "physics-body: 3");
    let result = analysis::analyze(URI, &invalid, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|issue| issue["message"].as_str().is_some_and(
                |message| message.contains("requires a string field named `physics-body`")
            )),
        "{:?}",
        result.diagnostics,
    );
}

#[test]
fn frame_animation_completes_its_type_handler_and_commands() {
    let items = complete_at("component App inherits Window { driver := FrameAnim|");
    assert!(
        items.iter().any(|item| item["label"] == "FrameAnimation"),
        "{items:?}"
    );
    let items = complete_at("component App inherits Window { driver := FrameAnimation { trig|");
    assert!(
        items.iter().any(|item| item["label"] == "triggered"
            && item["detail"]
                == "triggered(frame-time: float, elapsed-time: float, current-frame: int)"),
        "{items:?}"
    );
    let items = complete_at(
        "component App inherits Window { driver := FrameAnimation {} Button { clicked => { driver.re|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "restart"),
        "{items:?}"
    );
    let source = "component App inherits Window { driver := FrameAnimation {} Button { clicked => { driver.restart(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(help["signatures"][0]["label"], "restart()");
    let source = r#"
        export component App inherits Window {
            out property <float> last;
            driver := FrameAnimation {
                running <- true;
                triggered(delta, elapsed, index) => { root.last = delta; }
            }
        }
    "#;
    let valid = analysis::analyze(URI, source, None);
    assert!(
        valid.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        valid.diagnostics
    );
    let invalid = analysis::analyze(URI, &source.replace("delta, elapsed, index", "delta"), None);
    assert!(
        invalid
            .diagnostics
            .values()
            .flatten()
            .any(|issue| issue["message"]
                .as_str()
                .is_some_and(|message| message.contains("frame-time: float"))),
        "{:?}",
        invalid.diagnostics
    );
}

#[test]
fn physics_clock_exposes_typed_commands_and_interpolated_reads() {
    let items = complete_at(
        "component Demo inherits Window { callback tick(); tick() => { Physics3D.advan|",
    );
    for label in ["advance", "advance-realtime"] {
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = "component Demo inherits Window { callback seek(); seek() => { Physics3D.advance(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.advance(world: physicsworld3d, elapsed: float, max-steps: int) -> int"
    );
    let valid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            out property <point3d> drawn <- Physics3D.interpolated-position(root.world, 1);
        }
    "#;
    let result = analysis::analyze(URI, valid, None);
    assert!(
        result.diagnostics.values().flatten().next().is_none(),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn physics_kinematic_handoff_and_pivot_target_have_typed_signatures() {
    let items = complete_at(
        "component Demo inherits Window { callback change(); change() => { Physics3D.set-kinematic|",
    );
    for label in [
        "set-kinematic",
        "set-kinematic-target",
        "set-kinematic-target-with-pivot",
    ] {
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = "component Demo inherits Window { callback edit(); edit() => { Physics3D.set-kinematic-target-with-pivot(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-kinematic-target-with-pivot(world: physicsworld3d, body: int, position: point3d, rotation: vector3d, pivot: vector3d) -> bool"
    );
    let invalid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            out property <bool> changed <- Physics3D.set-kinematic(root.world, 1, true);
        }
    "#;
    let result = analysis::analyze(URI, invalid, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|item| item["message"]
                .as_str()
                .is_some_and(|message| message.contains("requires an impure callback"))),
        "{:?}",
        result.diagnostics,
    );
}

#[test]
fn physics_mass_properties_share_completion_signatures_and_effects() {
    let items = complete_at(
        "component Demo inherits Window { callback change(); change() => { Physics3D.set-mass|",
    );
    for label in ["set-mass", "set-mass-properties"] {
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = "component Demo inherits Window { callback edit(); edit() => { Physics3D.set-inertia-matrix(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-inertia-matrix(world: physicsworld3d, body: int, mass: float, local-center: point3d, column-x: vector3d, column-y: vector3d, column-z: vector3d) -> bool"
    );
    let invalid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            out property <bool> edited <- Physics3D.set-default-density(root.world, 2);
        }
    "#;
    let result = analysis::analyze(URI, invalid, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|item| item["message"]
                .as_str()
                .is_some_and(|message| message.contains("requires an impure callback"))),
        "{:?}",
        result.diagnostics,
    );
}

#[test]
fn physics_character_jump_request_exposes_both_windows_and_requires_a_callback() {
    let items = complete_at(
        "component Demo inherits Window { callback jump(); jump() => { Physics3D.request-character-j|",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "request-character-jump"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { callback jump(); jump() => { Physics3D.request-character-jump(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.request-character-jump(world: physicsworld3d, body: int, speed: float, buffer-seconds: float, coyote-seconds: float) -> bool"
    );
    let count = complete_at(
        "component Demo inherits Window { out property <int> count <- Physics3D.character-jump-c|",
    );
    assert!(
        count
            .iter()
            .any(|item| item["label"] == "character-jump-count"),
        "{count:?}"
    );
    let invalid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            out property <bool> jumped <- Physics3D.request-character-jump(root.world, 1, 4, 0.1, 0.1);
        }
    "#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| item["message"]
            .as_str()
            .is_some_and(|message| message.contains("requires an impure callback"))),
        "{diagnostics:?}"
    );
}

#[test]
fn physics_materials_expose_signatures_and_require_mutable_callbacks() {
    let items = complete_at(
        "component Demo inherits Window { callback change(); change() => { Physics3D.set-mat|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "set-material"),
        "{items:?}"
    );
    let source =
        "component Demo inherits Window { callback edit(); edit() => { Physics3D.set-material(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-material(world: physicsworld3d, body: int, static-friction: float, dynamic-friction: float, restitution: float) -> bool"
    );
    let invalid = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            out property <bool> edited <- Physics3D.set-material(root.world, 1, 0.9, 0.3, 0);
        }
    "#;
    let result = analysis::analyze(URI, invalid, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|item| item["message"]
                .as_str()
                .is_some_and(|message| message.contains("requires an impure callback"))),
        "{:?}",
        result.diagnostics,
    );
}

#[test]
fn physics_shape_queries_complete_and_share_collider_record_types() {
    let items = complete_at(
        "component Demo inherits Window { out property <physicshit3d> hit: Physics3D.shape-|",
    );
    for label in ["shape-cast", "shape-cast-all", "shape-overlap"] {
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source =
        "component Demo inherits Window { out property <[int]> bodies: Physics3D.shape-overlap(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.shape-overlap(world: physicsworld3d, center: point3d, rotation: vector3d, shapes: [record], group-mask?: int, ignore-body?: int, include-sensors?: bool) -> [int]"
    );
    let source = r#"
        struct BadShape { shape: float }
        export component Demo inherits Window {
            property <physicsworld3d> world;
            property <[BadShape]> shapes;
            property <[int]> inside <-
                Physics3D.shape-overlap(root.world, Point3D.new(0, 0, 0), Vector3D.new(0, 0, 0), root.shapes);
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|message| message.contains("shape") && message.contains("string"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn physics_ray_queries_complete_with_filters_and_hit_fields() {
    let items = complete_at(
        "component Demo inherits Window { out property <physicshit3d> hit: Physics3D.ray-c|",
    );
    for label in ["ray-cast", "ray-cast-all"] {
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = "component Demo inherits Window { out property <[physicshit3d]> hits: Physics3D.ray-cast-all(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.ray-cast-all(world: physicsworld3d, origin: point3d, direction: vector3d, max-distance: float, group-mask?: int, ignore-body?: int, include-sensors?: bool) -> [physicshit3d]"
    );
    let items = complete_at(
        "component Demo inherits Window { property <physicshit3d> result; out property <float> distance: root.result.dis|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "distance"),
        "{items:?}"
    );
}

#[test]
fn physics_character_hit_reports_complete_and_return_typed_contacts() {
    let items = complete_at(
        "component Demo inherits Window { callback run(); run() => { Physics3D.set-character-hit-r|",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "set-character-hit-reports"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { property <[physicscontact3d]> hits: Physics3D.character-hits(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.character-hits(world: physicsworld3d, body: int) -> [physicscontact3d]"
    );
}

#[test]
fn physics_body_control_completion_shows_world_space_point() {
    let items = complete_at(
        "component Demo inherits Window { callback run(); run() => { Physics3D.apply-force-a|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "apply-force-at"),
        "{items:?}"
    );
    let source =
        "component Demo inherits Window { callback run(); run() => { Physics3D.apply-force-at(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.apply-force-at(world: physicsworld3d, body: int, force: vector3d, point: point3d) -> bool"
    );
    let rejected = r#"
        export component Demo inherits Window {
            property <physicsworld3d> world;
            property <bool> invalid <- Physics3D.set-gravity-scale(root.world, 1, 0);
        }
    "#;
    let diagnostics = analysis::analyze(URI, rejected, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|message| message.contains("requires an impure callback"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn physics_contact_type_completion_exposes_report_fields() {
    let items = complete_at(
        "component Demo inherits Window { callback run(); run() => { Physics3D.set-contact-r|",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "set-contact-reports"),
        "{items:?}"
    );
    let source = r#"
        export component Demo inherits Window {
            property <physicscontact3d> latest;
            property <float> strength: root.latest.normal-i|;
        }
    "#;
    let items = complete_at(source);
    assert!(
        items.iter().any(|item| item["label"] == "normal-impulse"),
        "{items:?}"
    );
    let source = "export component Demo inherits Window { property <[physicscontact3d]> recent: Physics3D.contacts(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.contacts(world: physicsworld3d, body: int) -> [physicscontact3d]"
    );
}

#[test]
fn physics_shape_records_complete_and_validate() {
    let source =
        "component Demo inherits Window { callback run(); run() => { Physics3D.add-kinematic-b|";
    let items = complete_at(source);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "add-kinematic-body"),
        "{items:?}"
    );
    let source =
        "component Demo inherits Window { callback run(); run() => { Physics3D.add-trigger(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.add-trigger(world: physicsworld3d, center: point3d, rotation: vector3d, shapes: [record]) -> int"
    );
    let inline = r#"
        struct Collider { shape: string }
        component Demo inherits Window {
            property <physicsworld3d> world;
            callback run();
            run() => {
                Physics3D.add-body(root.world, Point3D.new(0, 0, 0), Vector3D.new(0, 0, 0),
                    [Collider { shape: "|" }], 0, 0, 0);
            }
        }
    "#;
    let items = complete_at(inline);
    assert!(
        items.iter().any(|item| item["label"] == "plane"),
        "{items:?}"
    );
    assert!(
        items.iter().any(|item| item["label"] == "capsule"),
        "{items:?}"
    );
    for name in ["mesh", "convex-mesh", "heightfield"] {
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    let trigger = inline
        .replace("Physics3D.add-body", "Physics3D.add-trigger")
        .replace("}], 0, 0, 0);", "}]);");
    let items = complete_at(&trigger);
    assert!(
        items.iter().any(|item| item["label"] == "convex-mesh"),
        "{items:?}"
    );
    for name in ["mesh", "heightfield", "plane"] {
        assert!(!items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    let source = r#"
        struct Collider { shape: string, size: float }
        export component Demo inherits Window {
            property <physicsworld3d> world;
            callback run();
            run() => {
                Physics3D.add-trigger(root.world, Point3D.new(0, 0, 0), Vector3D.new(0, 0, 0),
                    [Collider { shape: "box", size: 1 }]);
            }
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"].as_str().is_some_and(|message| {
                message.contains("collision-shapes field `size` requires type vector3d")
            })
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn compound_collision_shapes_complete_and_validate_without_a_visual_mesh() {
    let template = r##"
struct Shape { shape: string, position: point3d, size: vector3d }
struct Actor {
    id: string, x: float, y: float, z: float, yaw: float, pitch: float, roll: float,
    scale-x: float, scale-y: float, scale-z: float, color: color, collision-shapes: [Shape],
}
export component Demo inherits Window {
    SceneView3D {
        model <- [Actor { id: "body", x: 0, y: 0, z: 0, yaw: 0, pitch: 0, roll: 0,
            scale-x: 1, scale-y: 1, scale-z: 1, color: #fff,
            collision-shapes: [Shape { shape: KIND, position: Point3D.new(1, 0, 0), size: Vector3D.new(1, 2, 3) }],
        }];
    }
}
"##;
    let items = complete_at(&template.replace("KIND", r#""cy|""#));
    assert!(
        items.iter().any(|item| item["label"] == "cylinder"),
        "{items:?}"
    );
    for (prefix, name) in [("ca", "capsule"), ("me", "mesh")] {
        let items = complete_at(&template.replace("KIND", &format!(r#""{prefix}|""#)));
        assert!(items.iter().any(|item| item["label"] == name), "{items:?}");
    }
    let options = complete_at(&template.replace("KIND", r#""|""#));
    assert!(
        !options.iter().any(|item| item["label"] == "torus"),
        "{options:?}"
    );
    let good = template.replace("KIND", r#""box""#);
    assert!(analysis::analyze(URI, &good, None).diagnostics.is_empty());
    let bad = good
        .replace("size: vector3d", "size: float")
        .replace("size: Vector3D.new(1, 2, 3)", "size: 2");
    let diagnostics = analysis::analyze(URI, &bad, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            let message = item["message"].as_str().unwrap_or_default();
            message.contains("collision-shapes")
                && message.contains("size")
                && message.contains("vector3d")
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn triangle_mesh_records_complete_nested_fields_and_validate_vertex_types() {
    let source = r##"
struct Vertex { position: point3d, normal: vector3d, u: float, v: float }
struct MeshData { vertices: [Vertex], indices: [int] }
struct Actor {
    id: string, x: float, y: float, z: float, yaw: float, pitch: float, roll: float,
    scale-x: float, scale-y: float, scale-z: float, color: color, geometry: MeshData,
}
export component App inherits Window {
    in property <[Vertex]> points: [];
    SceneView3D { model: [
        Actor { id: "panel", x: 0, y: 0, z: 0, yaw: 0, pitch: 0, roll: 0,
            scale-x: 1, scale-y: 1, scale-z: 1, color: #fff,
            geometry: MeshData { FIELD },
        },
    ]; }
}
"##;
    let items = complete_at(&source.replace("FIELD", "ver|"));
    assert!(
        items.iter().any(|item| item["label"] == "vertices"),
        "{items:?}"
    );
    let good = source.replace("FIELD", "vertices: root.points, indices: [0, 1, 2]");
    assert!(analysis::analyze(URI, &good, None).diagnostics.is_empty());
    let bad = good.replace("position: point3d", "position: vector3d");
    let diagnostics = analysis::analyze(URI, &bad, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            let message = item["message"].as_str().unwrap_or_default();
            message.contains("3D vertex")
                && message.contains("position")
                && message.contains("point3d")
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn authored_mesh_topology_completes_fields_values_and_types() {
    let source = r##"
struct Vertex { position: point3d }
struct MeshData { vertices: [Vertex], topology: string }
struct Actor {
    id: string, x: float, y: float, z: float, yaw: float, pitch: float, roll: float,
    scale-x: float, scale-y: float, scale-z: float, color: color, geometry: MeshData,
}
export component App inherits Window {
    property <MeshData> edge: MeshData { vertices: [], FIELD };
    SceneView3D { model <- [
        Actor { id: "edge", x: 0, y: 0, z: 0, yaw: 0, pitch: 0, roll: 0,
            scale-x: 1, scale-y: 1, scale-z: 1, color: #fff, geometry: root.edge },
    ]; }
}
"##;
    let fields = complete_at(&source.replace("FIELD", "topo|"));
    assert!(fields.iter().any(|item| item["label"] == "topology"));
    for prefix in ["topology: \"line-|\"", "topology: \"line-|"] {
        let modes = complete_at(&source.replace("FIELD", prefix));
        for label in ["line-strip", "line-loop"] {
            assert!(modes.iter().any(|item| item["label"] == label), "{modes:?}");
        }
    }
    let valid = source.replace("FIELD", "topology: \"line-loop\"");
    assert!(analysis::analyze(URI, &valid, None).diagnostics.is_empty());
    let invalid = source
        .replace("FIELD", "topology: 4")
        .replace("topology: string", "topology: int");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics
            .values()
            .flatten()
            .any(|item| item["message"]
                .as_str()
                .is_some_and(|message| message.contains("3D geometry")
                    && message.contains("topology")
                    && message.contains("string")))
    );
}

#[test]
fn authored_mesh_slot_completion_uses_literal_subset_names() {
    let source = r##"
struct Vertex { position: point3d, u1: float, v1: float }
struct Subset { offset: int, count: int, name: string }
struct MeshData { vertices: [Vertex], subsets: [Subset] }
struct Finish { base-color: color, slot: string }
struct Slots { face: Finish }
struct Actor {
    id: string, x: float, y: float, z: float, yaw: float, pitch: float, roll: float,
    scale-x: float, scale-y: float, scale-z: float, color: color,
    geometry: MeshData, material-slots: Slots,
}
export component App inherits Window {
    SceneView3D { model <- [
        Actor { id: "panel", x: 0, y: 0, z: 0, yaw: 0, pitch: 0, roll: 0,
            scale-x: 1, scale-y: 1, scale-z: 1, color: #fff,
            geometry: MeshData { vertices: [], subsets: [
                Subset { offset: 0, count: 6, name: "edge" },
                Subset { offset: 6, count: 6, name: "#trim" },
            ] },
            material-slots: Slots { face: Finish { base-color: #fff, slot: SLOT } },
        },
    ]; }
}
"##;
    let items = complete_at(&source.replace("SLOT", "\"|\""));
    for slot in ["edge", "name:#trim", "surface"] {
        assert!(items.iter().any(|item| item["label"] == slot), "{items:?}");
    }
    let items = complete_at(&source.replace("SLOT", "\"ed|\""));
    assert_eq!(
        items
            .iter()
            .map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        [Some("edge")]
    );
    let valid = source.replace("SLOT", "\"edge\"");
    assert!(analysis::analyze(URI, &valid, None).diagnostics.is_empty());
    let invalid = valid
        .replace("count: int", "count: float")
        .replace("count: 6", "count: 6.0");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            let message = item["message"].as_str().unwrap_or_default();
            message.contains("3D subset") && message.contains("count") && message.contains("int")
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn scene_node_coordinate_mapping_has_typed_completion_and_signature_help() {
    for (member, input, kind) in [
        ("map-position", "position", "point3d"),
        ("map-direction", "direction", "vector3d"),
    ] {
        let partial =
            format!("component Demo inherits Window {{ property <{kind}> p: Scene3D.map-|");
        assert!(
            complete_at(&partial)
                .iter()
                .any(|item| item["label"] == member)
        );
        let call = format!(
            "component Demo inherits Window {{ property <{kind}> p: Scene3D.{member}(root.nodes, \"rig\", "
        );
        let help = completion::signature_help(&call, (0, call.len()), None);
        assert_eq!(help["activeParameter"], 2);
        assert_eq!(
            help["signatures"][0]["label"],
            format!(
                "Scene3D.{member}(objects: [record] | scenemodel3d, from: string, to: string, {input}: {kind}, fallback: {kind}) -> {kind}"
            )
        );
    }
}

#[test]
fn scene_path_queries_complete_signatures_and_viewport_path_ids() {
    let items =
        complete_at("component Demo inherits Window { property <point3d> p: Scene3D.path-| }");
    for member in ["path-length", "path-position", "path-tangent"] {
        assert!(
            items.iter().any(|item| item["label"] == member),
            "{member}: {items:?}"
        );
    }

    let call = r#"component Demo inherits Window { property <point3d> p: Scene3D.path-position(root.model, "rail", "#;
    let help = completion::signature_help(call, (0, call.len()), None);
    assert_eq!(help["activeParameter"], 2);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.path-position(model: scenemodel3d, path: string, progress: float, fallback: point3d) -> point3d",
    );

    let source = r#"component Demo inherits Window {
        left := SceneView3D {
            bay := Node3D {
                rail := Path3D {}
                rack := Model3D {}
            }
        }
        right := SceneView3D { bay := Node3D { race := Path3D {} } }
        property <float> distance <- Scene3D.path-length(left.prepared-model(), "bay/ra|il");
    }"#;
    let paths = complete_at(source);
    assert_eq!(paths.len(), 1, "{paths:?}");
    assert_eq!(paths[0]["textEdit"]["newText"], "bay/rail");
    let target = location_at(
        URI,
        &source.replace('|', "").replace("rail :=", "|rail :="),
        "rail",
    );
    assert_eq!(
        request_at("textDocument/definition", URI, source, None),
        target
    );
}

#[test]
fn scene_material_completes_live_texture_sources_in_the_current_component() {
    let property = complete_at("component App inherits Window { Rectangle { texture-so| } }");
    assert!(
        property
            .iter()
            .any(|item| item["label"] == "texture-source")
    );
    let mode = complete_at("component App inherits Window { Rectangle { texture-o| } }");
    assert!(mode.iter().any(|item| item["label"] == "texture-only"));
    let mipmaps = complete_at("component App inherits Window { Rectangle { texture-mi| } }");
    assert!(
        mipmaps
            .iter()
            .any(|item| item["label"] == "texture-mipmaps")
    );
    let items = complete_at(
        r#"
struct Finish { base-item: string, }
component Other inherits Window {
    Rectangle { texture-source: "dashboard-other"; }
}
component App inherits Window {
    Rectangle { texture-source: "dashboard"; }
    Rectangle { texture-source: "dial"; }
    property <Finish> finish: Finish { base-item: "dash|"; };
}
"#,
    );
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "dashboard");
    let property = complete_at("component App inherits Window { SceneView3D { texture-so| } }");
    assert!(
        property
            .iter()
            .any(|item| item["label"] == "texture-source")
    );
    let viewport = complete_at(
        r#"
        struct Finish { base-item: string }
        component App inherits Window {
            SceneView3D { texture-source: "security-feed"; }
            property <Finish> finish: Finish { base-item: "secur|"; };
        }
        "#,
    );
    assert_eq!(viewport.len(), 1, "{viewport:?}");
    assert_eq!(viewport[0]["label"], "security-feed");
    let sampler = r#"
        struct PanelMap { source: string, uv-flip-u: bool }
        struct Finish { base-item: PanelMap }
        component Other inherits Window { Rectangle { texture-source <- "dashboard-other"; } }
        component App inherits Window {
            Rectangle { texture-source <- "dashboard"; }
            property <Finish> finish: Finish {
                base-item: PanelMap { source: "dash|", uv-flip-u: true },
            };
        }
        "#;
    for field in ["base-item", "specular-reflection-item"] {
        let mapped = complete_at(&sampler.replace("base-item", field));
        assert_eq!(mapped.len(), 1, "{mapped:?}");
        assert_eq!(mapped[0]["label"], "dashboard");
    }
    let image_names = complete_at(
        r#"
        component App inherits Window {
            SceneView3D { texture-source <- "security-feed"; }
            Image { texture-input <- "secur|"; }
        }
        "#,
    );
    assert_eq!(image_names.len(), 1, "{image_names:?}");
    assert_eq!(image_names[0]["label"], "security-feed");
}

#[test]
fn native_texture_prefix_completes_for_images_and_scene_materials() {
    for source in [
        r#"component App inherits Window { Image { texture-input: "nat|"; } }"#,
        r#"struct Finish { base-item: string }
           component App inherits Window { property <Finish> finish: Finish { base-item: "nat|" }; }"#,
    ] {
        let items = complete_at(source);
        let item = items
            .iter()
            .find(|item| item["label"] == "native:")
            .expect("native texture completion");
        assert_eq!(item["textEdit"]["newText"], "native:");
        assert_eq!(item["detail"], "Host GPU texture source");
    }
}

#[test]
fn capture_texture_completion_follows_the_viewport_capture_and_attachment() {
    let source = r#"
        struct Capture { name: string, enabled: bool }
        component Other inherits Window { SceneView3D { texture-source: "outside"; } }
        component App inherits Window {
            SceneView3D {
                texture-source: "surface-view";
                scene-captures: [Capture { name: "surface", enabled: true }];
            }
            Image { texture-input: "CURSOR"; }
        }
    "#;
    for (typed, expected) in [
        ("cap|", "capture:"),
        ("capture:sur|", "capture:surface-view/"),
        ("capture:surface-view/su|", "capture:surface-view/surface/"),
        (
            "capture:surface-view/surface/no|",
            "capture:surface-view/surface/normal-roughness",
        ),
    ] {
        let items = complete_at(&source.replace("CURSOR", typed));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    assert!(complete_at(&source.replace("CURSOR", "capture:out|")).is_empty());
    let shared = source
        .replace("component App inherits Window {", "component App inherits Window { property <[Capture]> passes: [Capture { name: \"surface\", enabled: true }];")
        .replace("scene-captures: [Capture { name: \"surface\", enabled: true }];", "scene-captures <- root.passes;")
        .replace("CURSOR", "capture:surface-view/surface/de|");
    assert!(
        complete_at(&shared)
            .iter()
            .any(|item| item["label"] == "capture:surface-view/surface/depth")
    );
}

#[test]
fn published_composite_inputs_complete_only_the_required_attachment() {
    let source = r#"
        struct Pass {
            name: string, color-source: string, depth-source: string,
            stencil-source: string, multisample-count: int,
        }
        component App inherits Window {
            SceneView3D {
                texture-source: "producer";
                scene-captures: [Pass { name: "surface", multisample-count: 4 }];
            }
            SceneView3D { texture-source: "consumer"; BODY }
        }
    "#;
    for (binding, attachment) in [
        ("scene-color-capture: VALUE;", "color"),
        ("scene-depth-capture: VALUE;", "depth"),
        (
            "scene-captures: [Pass { name: \"pass\", color-source: VALUE }];",
            "color",
        ),
        (
            "scene-captures: [Pass { name: \"pass\", depth-source: VALUE }];",
            "depth",
        ),
        (
            "scene-captures: [Pass { name: \"pass\", stencil-source: VALUE, multisample-count: 4 }];",
            "stencil",
        ),
    ] {
        let text = source.replace("BODY", binding);
        let complete = |value: &str| complete_at(&text.replace("VALUE", value));
        let prefix = complete("\"cap|\"");
        assert!(prefix.iter().any(|item| item["label"] == "capture:"));
        let producers = complete("\"capture:|\"");
        assert_eq!(producers.len(), 1, "{producers:?}");
        assert_eq!(producers[0]["label"], "capture:producer/");
        let items = complete("\"capture:producer/surface/|\"");
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(
            items[0]["label"],
            format!("capture:producer/surface/{attachment}")
        );
    }
}

#[test]
fn named_capture_effects_complete_local_passes_and_scene_attachments() {
    let source = r#"
        component App inherits Window {
            SceneView3D { scene-captures: [
                Feed { name: "raw-input" },
                Feed { name: "filtered", effects: [
                    Effect { output: "first-filter" },
                    Effect { FIELD },
                    Effect { output: "future-filter" },
                ] },
            ]; }
        }
    "#;
    let prior = complete_at(&source.replace("FIELD", "input: \"first-|\""));
    assert_eq!(prior.len(), 1, "{prior:?}");
    assert_eq!(prior[0]["label"], "first-filter");
    let capture = complete_at(&source.replace("FIELD", "buffers: [Input { capture: \"raw-|\" }]"));
    assert_eq!(capture.len(), 1, "{capture:?}");
    assert_eq!(capture[0]["label"], "raw-input");
}

#[test]
fn scene_effect_buffer_completion_uses_only_earlier_outputs_in_the_chain() {
    for request in [
        r#"input: "so|", buffers: []"#,
        r#"buffers: [BufferInput { name: "so|" }]"#,
    ] {
        let source = r#"
            component Demo inherits Window {
                SceneView3D { scene-effects: [
                    Effect { output: "soft-unrelated" }
                ]; }
                SceneView3D { scene-effects: [
                    Effect { output: "soft-main", buffers: [BufferInput { output: "soft-nested" }] },
                    Effect { output: "soft-current", CURSOR },
                    Effect { output: "soft-later" }
                ]; }
            }
        "#.replace("CURSOR", request);
        let items = complete_at(&source);
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["label"], "soft-main");
        assert_eq!(items[0]["textEdit"]["newText"], "soft-main");
    }
}

#[test]
fn previous_frame_effect_inputs_complete_persistent_outputs_including_self() {
    let source = r#"
        component Demo inherits Window {
            SceneView3D { scene-effects <- [
                Effect { output: "trail-temporary", history: false },
                Effect { output: "trail-self", history: true,
                    buffers: [Buffer { previous-frame: true, name: "trail-|" }]
                },
                Effect { output: "trail-later", history: true }
            ]; }
        }
    "#;
    let items = complete_at(source);
    assert_eq!(
        items
            .iter()
            .filter_map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        ["trail-later", "trail-self"]
    );
    for property in ["scene-effect-history-revision", "scene-effect-animate"] {
        let items =
            complete_at("component Demo inherits Window { SceneView3D { scene-effect-| } }");
        assert!(
            items.iter().any(|item| item["label"] == property),
            "{property}"
        );
    }
}

#[test]
fn scene_effect_buffers_complete_formats_and_sampling_options() {
    for (field, expected) in [
        (r#"output-format: "rg1|""#, "rg16f"),
        (r#"buffers: [Read { filter: "nea|" }]"#, "nearest"),
        (r#"buffers: [Read { wrap-u: "mir|" }]"#, "mirror"),
    ] {
        let source = r#"
            struct Read { name: string, filter: string, wrap-u: string }
            struct Pass { shader: string, output-format: string, buffers: [Read] }
            component App inherits Window { SceneView3D { scene-effects: [Pass { FIELD }]; } }
        "#
        .replace("FIELD", field);
        let items = complete_at(&source);
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
}

#[test]
fn scene_effect_texture_inputs_complete_panel_names_and_color_space() {
    let layout = r#"
        struct TextureInput { item: string, texture: string, color-space: string }
        struct Effect { shader: string, buffers: [TextureInput] }
        component App inherits Window {
            Rectangle { texture-source: "live-swatch"; }
            SceneView3D { scene-effects: [Effect { buffers: [TextureInput { FIELD }] }]; }
        }
    "#;
    for (field, expected) in [
        (r#"item: "live-|""#, "live-swatch"),
        (r#"color-space: "sr|""#, "srgb"),
    ] {
        let items = complete_at(&layout.replace("FIELD", field));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
}

#[test]
fn scene_effect_named_uniform_property_completes() {
    let completions =
        complete_at("component Demo inherits Window { SceneView3D { scene-effect-uni| } }");
    assert!(
        completions
            .iter()
            .any(|item| item["label"] == "scene-effect-uniforms"),
        "{completions:?}"
    );
}

#[test]
fn effect_shader_uniform_diagnostics_cover_single_chain_and_capture_bindings() {
    let root = tempfile::tempdir().unwrap();
    let entry = root.path().join("effect.xr");
    let shader = root.path().join("typed.wgsl");
    std::fs::write(
        &shader,
        "struct EffectUniforms { tone_gain: f32 }\nfn scene_effect(uv: vec2<f32>) -> vec4<f32> { return vec4(effect_uniforms().tone_gain); }",
    )
    .unwrap();
    let uri = workspace_file_uri(&entry);
    for layout in [
        "scene-effect <- root.program; scene-effect-uniforms: Settings { tone-gain: true };",
        "scene-effects <- root.passes;",
        r#"scene-color-capture: "feed";
           scene-captures: [Capture { name: "feed", effects: root.passes }];"#,
    ] {
        let text = format!(
            r#"struct Settings {{ tone-gain: bool }}
               struct Pass {{ shader: string, uniforms: Settings }}
               struct Capture {{ name: string, effects: [Pass] }}
               export component Demo inherits Window {{
                   property <string> program <- @shader-url("typed.wgsl");
                   property <[Pass]> passes <- [Pass {{
                       shader: root.program, uniforms: Settings {{ tone-gain: true }}
                   }}];
                   SceneView3D {{ {layout} }}
               }}"#
        );
        let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
        let report = analysis::analyze(&uri, &text, Some(&workspace));
        let messages = &report.diagnostics[&uri];
        assert_eq!(messages.len(), 1, "{layout}: {messages:?}");
        let error = &messages[0];
        assert_eq!(error["code"], "shader-uniform");
        assert_eq!(
            error["message"],
            r#"3D shader uniform "tone-gain" expects Float, got bool"#
        );
        let value = text.rfind("true").unwrap();
        let (line, column) = analysis::Source::new(&text).coordinates(value);
        assert_eq!(
            error["range"]["start"],
            json!({"line": line, "character": column})
        );
        assert!(report.inputs.contains_key(&shader.canonicalize().unwrap()));
    }
}

#[test]
fn effect_shader_uniform_diagnostics_follow_imports_and_refresh_after_shader_changes() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path();
    let entry = base.join("main.xr");
    let panel = base.join("fx/panel.xr");
    let shader = base.join("fx/typed.wgsl");
    std::fs::create_dir_all(panel.parent().unwrap()).unwrap();

    let bad = r#"struct Settings { gain: bool }
        export component Panel inherits Window {
            SceneView3D {
                scene-effect: @shader-url("typed.wgsl");
                scene-effect-uniforms: Settings { gain: true };
            }
        }"#;
    let stale_disk = bad
        .replace("gain: bool", "gain: float")
        .replace("gain: true", "gain: 1.0");
    std::fs::write(&panel, stale_disk).unwrap();
    let wgsl = "struct EffectUniforms { gain: f32 }\nfn scene_effect(uv: vec2<f32>) -> vec4<f32> { return vec4(1.0); }";
    std::fs::write(&shader, wgsl).unwrap();

    let uri = workspace_file_uri(&entry);
    let panel_uri = workspace_file_uri(&panel);
    let workspace =
        completion::Workspace::new(&uri, [(panel_uri.as_str(), bad)].into_iter()).unwrap();
    let source = r#"import { Panel } from "fx/panel.xr"; export component Demo inherits Panel {}"#;
    let before = analysis::analyze(&uri, source, Some(&workspace));
    assert!(
        before.diagnostics[&panel_uri][0]["message"]
            .as_str()
            .unwrap()
            .contains(r#"shader uniform "gain" expects Float, got bool"#)
    );
    assert_eq!(
        before.diagnostics[&uri][0]["relatedInformation"][0]["location"]["uri"],
        panel_uri
    );

    let unchanged = analysis::reanalyze(&uri, source, Some(&workspace), &before.shaders);
    let key = shader.canonicalize().unwrap();
    assert!(std::sync::Arc::ptr_eq(
        &before.shaders[&key],
        &unchanged.shaders[&key]
    ));
    std::fs::write(&shader, wgsl.replace("gain: f32", "gain: bool")).unwrap();
    let corrected = analysis::reanalyze(&uri, source, Some(&workspace), &unchanged.shaders);
    assert!(
        corrected.diagnostics.is_empty(),
        "{:?}",
        corrected.diagnostics
    );
    assert!(corrected.inputs.contains_key(&key));
}

#[test]
fn ordinary_list_repeater_completes_instance_table_roles() {
    let source = r#"
        component App inherits Window {
            property <instancetable3d> table;
            ListView {
                for row[index] in root.table: Text { text <- row.| }
            }
        }
    "#;
    let items = complete_at(source);
    for field in [
        "origin",
        "orientation",
        "scale",
        "color",
        "data-x",
        "instance-index",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == field),
            "{field}: {items:?}"
        );
    }
}

#[test]
fn material_shader_inputs_complete_panel_names_and_sampling() {
    let layout = r#"
        struct TextureInput { item: string, texture: string, filter: string, color-space: string }
        struct Style { shader-textures: [TextureInput] }
        component App inherits Window {
            Rectangle { texture-source: "live-swatch"; }
            property <Style> style: Style { shader-textures: [TextureInput { FIELD }] };
        }
    "#;
    for (field, expected) in [
        (r#"item: "live-|""#, "live-swatch"),
        (r#"color-space: "sr|""#, "srgb"),
        (r#"filter: "nea|""#, "nearest"),
    ] {
        let items = complete_at(&layout.replace("FIELD", field));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
}

#[test]
fn text_file_completes_stage_paths_and_links_to_the_asset() {
    let root = workspace_fixture("text-file-path");
    let asset = root.join("courtyard.xrstage");
    std::fs::write(&asset, "S . G\n").unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let opening = "component App inherits Window { property <string> stage: @text-file(";
    let hints = completion::signature_help(opening, (0, opening.len()), Some(&workspace));
    assert_eq!(
        hints["signatures"][0]["label"],
        "@text-file(path: string literal) -> string",
    );
    let prefix = opening.to_owned() + r#""courty"#;
    let items = completion::complete(&prefix, 0, prefix.len(), Some(&workspace));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "courtyard.xrstage")
    );
    let links = completion::document_links(&(prefix + "ard.xrstage\"); }"), &workspace);
    assert_eq!(links[0]["target"], workspace.uri(&asset).unwrap());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn particle_shape_asset_completes_cbor_paths_and_links() {
    let root = workspace_fixture("particle-shape-path");
    std::fs::write(root.join("orbits.cbor"), []).unwrap();
    std::fs::write(root.join("orbits.png"), []).unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let opening = "component App inherits Window { property <string> points: @particle-shape-url(";
    let hints = completion::signature_help(opening, (0, opening.len()), Some(&workspace));
    assert_eq!(
        hints["signatures"][0]["label"],
        "@particle-shape-url(path: string literal) -> string",
    );
    let prefix = opening.to_owned() + r#""orbits."#;
    let items = completion::complete(&prefix, 0, prefix.len(), Some(&workspace));
    let names: Vec<_> = items
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert_eq!(names, ["orbits.cbor"]);
    let links = completion::document_links(&(prefix + "cbor\"); }"), &workspace);
    assert_eq!(
        links[0]["target"],
        workspace.uri(&root.join("orbits.cbor")).unwrap()
    );
}

#[test]
fn instance_table_assets_complete_paths_and_typed_metadata() {
    let root = workspace_fixture("instance-table-path");
    std::fs::write(root.join("rows.xml"), "<InstanceTable/>").unwrap();
    std::fs::write(root.join("rows.bin"), "").unwrap();
    std::fs::write(root.join("rows.png"), "").unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let opening =
        "component App inherits Window { property <instancetable3d> table: @instance-table-url(";
    let hints = completion::signature_help(opening, (0, opening.len()), Some(&workspace));
    assert_eq!(
        hints["signatures"][0]["label"],
        "@instance-table-url(path: string literal) -> instancetable3d"
    );
    assert!(
        hints["signatures"][0]["documentation"]["value"]
            .as_str()
            .is_some_and(|help| help.contains("Negative scale can mirror an instance"))
    );
    let prefix = opening.to_owned() + r#""rows."#;
    let results = completion::complete(&prefix, 0, prefix.len(), Some(&workspace));
    let names = results
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, ["rows.bin", "rows.xml"]);
    let items = complete_at(
        "component App inherits Window { property <instancetable3d> table; property <int> n: root.table.co|",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "count" && item["detail"] == "int")
    );
    let completed = prefix + "xml\"); }";
    let links = completion::document_links(&completed, &workspace);
    assert_eq!(
        links[0]["target"],
        workspace.uri(&root.join("rows.xml")).unwrap()
    );
}

#[test]
fn material_shader_files_have_signature_path_completion_and_links() {
    let root = workspace_fixture("material-shader-path");
    std::fs::write(root.join("surface.wgsl"), "").unwrap();
    std::fs::write(root.join("surface.png"), "").unwrap();
    let workspace = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty()).unwrap();
    let uri = workspace.uri(&root.join("app.xr")).unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let opening = "component App inherits Window { property <string> shader: @material-shader-url(";
    let hints = completion::signature_help(opening, (0, opening.len()), Some(&workspace));
    assert_eq!(
        hints["signatures"][0]["label"],
        "@material-shader-url(path: string literal) -> string"
    );
    let help = hints["signatures"][0]["documentation"].to_string();
    assert!(
        help.contains("scene_vertex")
            && help.contains("shader-displacement")
            && help.contains("scene_light")
            && help.contains("scene_ambient"),
        "{help}"
    );
    assert!(help.contains("material_texture_world_position"), "{help}");
    for field in ["instance_index", "instance_color", "instance_transform"] {
        assert!(help.contains(field), "{help}");
    }
    let prefix = opening.to_owned() + "\"sur";
    let completions = completion::complete(&prefix, 0, prefix.len(), Some(&workspace));
    assert_eq!(completions.len(), 1, "{completions:?}");
    assert_eq!(completions[0]["textEdit"]["newText"], "surface.wgsl");
    let completed = prefix + "face.wgsl\"); }";
    let links = completion::document_links(&completed, &workspace);
    assert_eq!(
        links[0]["target"],
        workspace.uri(&root.join("surface.wgsl")).unwrap()
    );
}

#[test]
fn named_scene_capture_completion_stays_within_the_view_and_offers_cameras() {
    let source = r#"
        component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "detail-other" }]; }
            SceneView3D {
                model <- [
                    Object { id: "side-eye", camera-kind: "orthographic" },
                    Object { id: "side-mesh", mesh: "primitive:box" }
                ];
                scene-captures <- [
                    Feed { name: "detail-main", camera: "CAMERA" },
                    Feed { name: "detail-disabled", enabled: false }
                ];
                scene-effects <- [Pass { buffers: [Input { capture: "CAPTURE" }] }];
            }
        }
    "#;
    for (text, expected) in [
        (source.replace("CAPTURE", "detail-|"), "detail-main"),
        (source.replace("CAMERA", "side-|"), "side-eye"),
    ] {
        let items = complete_at(&text);
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["label"], expected);
    }
}

#[test]
fn shader_texture_capture_completion_uses_the_owning_viewport() {
    let items = complete_at(
        r#"
        component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "source-other" }]; }
            SceneView3D {
                scene-captures <- [
                    Feed { name: "source-main" },
                    Feed { name: "source-off", enabled: false }
                ];
                model <- [Object { material-slots: Slots {
                    body: Style { shader-textures: [Input { capture: "source-|" }] }
                } }];
            }
        }
    "#,
    );
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "source-main");
    let items = complete_at(
        r#"
        component App inherits Window {
            property <Style> screen: Style { shader-textures: [Input { capture: "source-|" }] };
            SceneView3D { scene-captures <- [Feed { name: "source-main" }]; }
        }
    "#,
    );
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "source-main");
}

#[test]
fn capture_shader_constants_complete_and_navigate_in_unsaved_wgsl() {
    let uri = fixture_uri("capture/main.xr");
    let shader_uri = fixture_uri("capture/passes.wgsl");
    let material_uri = fixture_uri("capture/material.wgsl");
    let shader = "@id(17) override PASS_GAIN: f32 = 1.0;\n// override PASS_COMMENT: f32 = 0.0;";
    let material = "override MATERIAL_SHIFT: f32 = 0.0;";
    let workspace = completion::Workspace::new(
        &uri,
        [
            (shader_uri.as_str(), shader),
            (material_uri.as_str(), material),
        ]
        .into_iter(),
    )
    .unwrap();
    let source = r#"
        component Demo inherits Window {
            property <Material> paint: Material { material-shader: @material-shader-url("material.wgsl") };
            SceneView3D {
                Node3D { Model3D { material <- root.paint; } }
                scene-captures: [Feed {
                augment-shader: @material-shader-url("passes.wgsl"),
                subpasses: [Part { shader-constants: [Constant { name: "PASS_|GAIN", value: 2 }] }],
            }]; }
        }
    "#;
    let items = complete_in(source, Some(&workspace));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "PASS_GAIN");
    assert_eq!(
        request_at("textDocument/definition", &uri, source, Some(&workspace)),
        location_at(
            &shader_uri,
            &shader.replacen("PASS_GAIN", "|PASS_GAIN", 1),
            "PASS_GAIN"
        )
    );
    let source = source.replace("PASS_|GAIN", "MATERIAL_|SHIFT");
    let items = complete_in(&source, Some(&workspace));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "MATERIAL_SHIFT");
    assert_eq!(
        request_at("textDocument/definition", &uri, &source, Some(&workspace)),
        location_at(
            &material_uri,
            &material.replacen("MATERIAL_SHIFT", "|MATERIAL_SHIFT", 1),
            "MATERIAL_SHIFT"
        )
    );
}

#[test]
fn named_depth_and_stencil_completions_respect_attachment_type() {
    let source = r#"
        component App inherits Window {
            property <Names> outputs: Names {
                depth-name: root.renamed ? "hidden_depth" : "surface_depth", stencil-name: "surface_stencil",
            };
            SceneView3D {
                texture-source: "render/source";
                scene-captures: [Feed { name: "shape", multisample-count: 4, depth-stencil-attachment: root.outputs },
                    Feed { name: "paint", FIELD: "REF" }];
            }
            SceneView3D {
                scene-depth-capture: "capture:render/source/shape/surface_depth";
                scene-captures: [Feed { name: "remote", stencil-source: "REMOTE" }];
            }
        }
    "#;
    for (field, reference, expected) in [
        ("depth-source", "shape/surface_|", "shape/surface_depth"),
        ("stencil-source", "shape/surface_|", "shape/surface_stencil"),
    ] {
        let items = complete_at(&source.replace("FIELD", field).replace("REF", reference));
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["label"], expected);
    }
    let remote = source
        .replace("FIELD", "depth-source")
        .replace("REF", "shape")
        .replace("REMOTE", "capture:render/source/shape/surface_|");
    let items = complete_at(&remote);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(
        items[0]["label"],
        "capture:render/source/shape/surface_stencil"
    );
    let local = source
        .replace("FIELD", "stencil-source")
        .replace("REF", "shape/surface_st|encil");
    let declaration = local
        .replace("surface_st|encil", "surface_stencil")
        .replacen(
            "stencil-name: \"surface_stencil\"",
            "stencil-name: \"|surface_stencil\"",
            1,
        );
    assert_eq!(
        request_at("textDocument/definition", URI, &local, None),
        location_at(URI, &declaration, "surface_stencil")
    );

    let depth = source
        .replace("FIELD", "depth-source")
        .replace("REF", "shape")
        .replace(
            "capture:render/source/shape/surface_depth",
            "capture:render/source/shape/surface_|",
        );
    let items = complete_at(&depth);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(
        items[0]["label"],
        "capture:render/source/shape/surface_depth"
    );
    let usage = depth.replace("surface_|", "surface_de|pth");
    let declaration = usage
        .replacen("surface_de|pth", "surface_depth", 1)
        .replacen(
            r#""hidden_depth" : "surface_depth""#,
            r#""hidden_depth" : "|surface_depth""#,
            1,
        );
    assert_eq!(
        request_at("textDocument/definition", URI, &usage, None),
        location_at(URI, &declaration, "surface_depth")
    );
}

#[test]
fn published_primary_color_alias_completes_in_color_only_inputs() {
    let source = r#"
        component App inherits Window {
            SceneView3D { scene-color-capture: "capture:feed/paint/out_|lit"; }
            SceneView3D {
                texture-source: "feed";
                scene-captures: [Capture { name: "paint", color-attachments: [
                    Output { name: "out_lit", main: true },
                    Output { name: "out_mask", main: false },
                ] }];
            }
        }
    "#;
    let items = complete_at(&source.replace("out_|lit", "out_|"));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "capture:feed/paint/out_lit");
    let expected = source.replace("out_|lit", "out_lit").replacen(
        "name: \"out_lit\"",
        "name: \"|out_lit\"",
        1,
    );
    assert_eq!(
        request_at("textDocument/definition", URI, source, None),
        location_at(URI, &expected, "out_lit")
    );
}

#[test]
fn published_color_attachment_paths_complete_and_navigate_to_the_producer() {
    let source = r#"
        component App inherits Window {
            Image { texture-input: "capture:studio/source/main/edge_|mask"; }
            SceneView3D {
                scene-effects: [Effect { buffers: [Input {
                    capture: "capture:studio/source/main/edge_mask", attachment: "edge_mask",
                }] }];
            }
            SceneView3D {
                texture-source: "studio/source";
                scene-captures: [Feed { name: "main", color-attachments: [Target { name: "edge_mask", format: "r16f" }] }];
            }
            SceneView3D {
                texture-source: "studio/other";
                scene-captures: [Feed { name: "main", color-attachments: [Target { name: "edge_other", format: "r16f" }] }];
            }
        }
    "#;
    let items = complete_at(&source.replace("edge_|mask", "edge_|"));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "capture:studio/source/main/edge_mask");
    let expected = source.replace("edge_|mask", "edge_mask").replacen(
        "name: \"edge_mask\"",
        "name: \"|edge_mask\"",
        1,
    );
    assert_eq!(
        request_at("textDocument/definition", URI, source, None),
        location_at(URI, &expected, "edge_mask")
    );

    let typed_path = source.replace("edge_|mask", "edge_mask").replace(
        "capture: \"capture:studio/source/main/edge_mask\"",
        "capture: \"capture:studio/source/main/edge_|mask\"",
    );
    assert_eq!(
        request_at("textDocument/definition", URI, &typed_path, None),
        location_at(URI, &expected, "edge_mask")
    );
    let attachment = source
        .replace("edge_|mask", "edge_mask")
        .replace("attachment: \"edge_mask\"", "attachment: \"edge_|\"");
    let items = complete_at(&attachment);
    assert!(
        items.iter().any(|item| item["label"] == "edge_mask"),
        "{items:?}"
    );
}

#[test]
fn named_color_attachment_completes_and_navigates_inside_its_capture() {
    let source = r#"
        component App inherits Window {
            SceneView3D {
                scene-captures: [
                    Feed {
                        name: "main", multisample-count: 4, combine-attachments: true,
                        color-attachments: [Target { name: "edge_mask", format: "r16f" }],
                    },
                    Feed { name: "other", color-attachments: [Target { name: "edge_depth", format: "r16f" }] },
                ];
                scene-effects: [Effect { buffers: [Input { capture: "main", attachment: "edge_|mask" }] }];
            }
        }
    "#;
    let items = complete_at(&source.replace("edge_|mask", "edge_|"));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "edge_mask");
    let expected = source.replace("edge_|mask", "edge_mask").replacen(
        "name: \"edge_mask\"",
        "name: \"|edge_mask\"",
        1,
    );
    assert_eq!(
        request_at("textDocument/definition", URI, source, None),
        location_at(URI, &expected, "edge_mask")
    );
    let formats = complete_at(&source.replace("edge_|mask", "edge_mask").replacen(
        "format: \"r16f\"",
        "format: \"rg16|\"",
        1,
    ));
    assert!(
        formats.iter().any(|item| item["label"] == "rg16f"),
        "{formats:?}"
    );
}

#[test]
fn named_capture_attachment_completion_works_in_effects_and_materials() {
    let source = r#"
        component App inherits Window {
            SceneView3D { FIELD }
        }
    "#;
    for (field, expected) in [
        (
            r#"scene-effects: [Pass { buffers: [Input { capture: "data", attachment: "dep|" }] }];"#,
            "depth",
        ),
        (
            r#"model: [Actor { material: Style { shader-textures: [Input { capture: "data", attachment: "norm|" }] } }];"#,
            "normal-roughness",
        ),
        (
            r#"scene-effects: [Pass { buffers: [Input { capture: "data", attachment: "base-col|" }] }];"#,
            "base-color-metalness",
        ),
        (
            r#"model: [Actor { material: Style { shader-textures: [Input { capture: "data", attachment: "emiss|" }] } }];"#,
            "emissive-occlusion",
        ),
    ] {
        let items = complete_at(&source.replace("FIELD", field));
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["label"], expected);
    }
}

#[test]
fn scene_capture_sources_complete_active_captures_from_the_same_view() {
    for (prefix, property) in [
        ("scene-color-cap", "scene-color-capture"),
        ("scene-depth-cap", "scene-depth-capture"),
        ("input-cap", "input-capture"),
    ] {
        let properties = complete_at(&format!(
            "component App inherits Window {{ SceneView3D {{ {prefix}| }} }}"
        ));
        assert!(properties.iter().any(|item| item["label"] == property));
        let source = r#"
        component App inherits Window {
            SceneView3D {
                scene-captures <- [
                    Feed { name: "stage-live", enabled: true },
                    Feed { name: "stage-disabled", enabled: false },
                ];
                FIELD <- "stage-|";
            }
            SceneView3D { scene-captures <- [Feed { name: "stage-other" }]; }
        }
    "#;
        let items = complete_at(&source.replace("FIELD", property));
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["label"], "stage-live");
    }
}

#[test]
fn input_capture_navigates_to_the_local_capture_definition() {
    let source = r#"
        component App inherits Window {
            SceneView3D {
                scene-captures: [Feed { name: "feed" }];
                input-capture <- root.active ? "fe|ed" : "";
            }
            SceneView3D { scene-captures: [Feed { name: "feed" }]; }
        }
    "#;
    let expected = source
        .replace("fe|ed", "feed")
        .replacen("name: \"feed\"", "name: \"|feed\"", 1);
    assert_eq!(
        request_at("textDocument/definition", URI, source, None),
        location_at(URI, &expected, "feed")
    );
    let items = complete_at(&source.replace("fe|ed", "fe|"));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "feed");
}

#[test]
fn capture_input_names_complete_other_enabled_feeds_in_the_owning_view() {
    let source = r#"
        struct Feed { name: string, color-source: string, depth-source: string, enabled: bool }
        component App inherits Window {
            SceneView3D {
                scene-captures <- [
                    Feed { name: "stage-output", FIELD: "stage-|" },
                    Feed { name: "stage-lighting", enabled: true },
                    Feed { name: "stage-depth", enabled: true },
                    Feed { name: "stage-disabled", enabled: false },
                ];
            }
            SceneView3D { scene-captures <- [Feed { name: "stage-other" }]; }
        }
    "#;
    for field in ["color-source", "depth-source"] {
        let items = complete_at(&source.replace("FIELD", field));
        assert_eq!(items.len(), 2, "{items:?}");
        assert_eq!(items[0]["label"], "stage-depth");
        assert_eq!(items[1]["label"], "stage-lighting");
    }
}

#[test]
fn capture_renderables_completes_transparent_mode() {
    let items = complete_at(
        r#"component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "glass", renderables: "tran|" }]; }
        }"#,
    );
    assert_eq!(
        items
            .iter()
            .map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        [Some("transparent"), Some("transparent-3d")],
    );
}

#[test]
fn capture_override_shader_textures_use_the_owning_view() {
    let items = complete_at(
        r#"
        component App inherits Window {
            SceneView3D {
                scene-captures <- [
                    Feed { name: "scene-color" },
                    Feed { name: "mask", override-material: Mat { shader-textures: [Input { capture: "scene-|" }] } },
                ];
            }
            SceneView3D { scene-captures <- [Feed { name: "scene-other" }]; }
        }
    "#,
    );
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "scene-color");
}

#[test]
fn capture_pipeline_state_completes_depth_comparison_and_blend() {
    for (field, expected) in [
        (r#"depth-compare: "greater-e|""#, "greater-equal"),
        (r#"blend-mode: "add|""#, "additive"),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ SceneView3D {{ scene-captures: [Feed {{ name: \"glass\", pipeline-state: State {{ {field} }} }}]; }} }}"
        ));
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["label"], expected);
    }
}

#[test]
fn viewport_and_scissor_complete_typed_rectangle_fields() {
    for field in ["viewport", "scissor"] {
        let source = format!(
            r#"
            struct Bounds {{ x: float, y: float, width: float, height: float }}
            struct State {{ {field}: Bounds }}
            struct Feed {{ name: string, pipeline-state: State }}
            component App inherits Window {{
                SceneView3D {{ scene-captures: [Feed {{ name: "window", pipeline-state: State {{
                    {field}: Bounds {{ wid| }}
                }} }}]; }}
            }}
        "#
        );
        let items = complete_at(&source);
        assert!(
            items.iter().any(|item| item["label"] == "width"),
            "{items:?}"
        );
    }
}

#[test]
fn capture_record_completes_native_extension_fields() {
    let items = complete_at(
        r#"struct Feed { name: string, render-extensions: [string], render-extension-revision: int }
        component App inherits Window {
            SceneView3D { scene-captures: [Feed { name: "scene", render-ex| }]; }
        }"#,
    );
    for (name, ty) in [
        ("render-extensions", "[string]"),
        ("render-extension-revision", "int"),
    ] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty),
            "{items:?}"
        );
    }
}

#[test]
fn capture_record_completes_depth_clear_field() {
    let items = complete_at(
        r#"
        struct Feed { name: string, depth-clear: float }
        component App inherits Window {
            SceneView3D { scene-captures: [Feed { name: "scene", depth-cl| }]; }
        }
    "#,
    );
    assert!(
        items.iter().any(|item| item["label"] == "depth-clear"),
        "{items:?}"
    );
}

#[test]
fn stencil_source_and_operations_complete_inside_named_captures() {
    let sources = complete_at(
        r#"
        component App inherits Window {
            SceneView3D { scene-captures <- [
                Feed { name: "mask-inner" },
                Feed { name: "panel", stencil-source: "mask-|" },
            ]; }
            SceneView3D { scene-captures <- [Feed { name: "mask-other" }]; }
        }
    "#,
    );
    assert_eq!(sources.len(), 1, "{sources:?}");
    assert_eq!(sources[0]["label"], "mask-inner");
    for (field, expected) in [
        (r#"depth-fail: "increment-w|""#, "increment-wrap"),
        (r#"compare: "less-e|""#, "less-equal"),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ SceneView3D {{ scene-captures: [Feed {{ pipeline-state: Pass {{ stencil: Mask {{ {field} }} }} }}]; }} }}"
        ));
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["label"], expected);
    }
}

#[test]
fn capture_polygon_mode_completes_wireframe_values() {
    let items = complete_at(
        r#"
        component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "edges", pipeline-state: State {
                polygon-mode: "li|"
            } }]; }
        }
    "#,
    );
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["label"], "line");
}

#[test]
fn capture_target_blend_completes_operations_and_factors() {
    for (field, expected) in [
        (r#"destination-color: "one-minus-d|" "#, "one-minus-dst"),
        (r#"source-alpha: "cons|" "#, "constant"),
        (r#"alpha-operation: "rev|" "#, "reverse-subtract"),
        (r#"color-operation: "ma|" "#, "max"),
    ] {
        let items = complete_at(&format!(
            "component App inherits Window {{ SceneView3D {{ scene-captures: [Feed {{ pipeline-state: Pass {{ target-blend: Blend {{ {field} }} }} }}]; }} }}"
        ));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
    let items = complete_at(
        r#"component App inherits Window { property <Style> style: Style { alpha-operation: "r|" }; }"#,
    );
    assert!(items.iter().all(|item| item["label"] != "reverse-subtract"));
}

#[test]
fn capture_color_format_completes_linear_attachment_formats() {
    let items = complete_at(
        r#"
        component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "mask", color-format: "rg|" }]; }
        }
        "#,
    );
    let labels: Vec<_> = items
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    for format in ["rg8", "rg16f", "rg32f", "rgba8", "rgba16f", "rgba32f"] {
        assert!(labels.contains(&format), "{labels:?}");
    }
    assert!(!labels.contains(&"r16f"), "{labels:?}");
}

#[test]
fn typed_capture_record_completes_attachment_merge_flag() {
    let items = complete_at(
        r#"
        struct Feed { name: string, color-format: string, combine-attachments: bool }
        component App inherits Window {
            SceneView3D { scene-captures: [Feed { name: "surface", combine-| }]; }
        }
        "#,
    );
    assert!(
        items
            .iter()
            .any(|item| { item["label"] == "combine-attachments" && item["detail"] == "bool" }),
        "{items:?}"
    );
}

#[test]
fn capture_record_completes_render_target_fields() {
    let source = r#"
        struct Feed {
            name: string, preserve-color: bool, preserve-depth-stencil: bool, discard-depth-stencil: bool,
            attachment-reset-revision: int, skybox: bool, multisample-count: int,
            combine-attachments: bool,
        }
        component App inherits Window {
            SceneView3D { scene-captures: [Feed { name: "surface", PREFIX| }]; }
        }
    "#;
    for (prefix, field, ty) in [
        ("preserve-c", "preserve-color", "bool"),
        ("preserve-d", "preserve-depth-stencil", "bool"),
        ("discard-d", "discard-depth-stencil", "bool"),
        ("attachment-r", "attachment-reset-revision", "int"),
        ("multisample-c", "multisample-count", "int"),
        ("combine-a", "combine-attachments", "bool"),
        ("sky", "skybox", "bool"),
    ] {
        let items = complete_at(&source.replace("PREFIX", prefix));
        assert!(
            items
                .iter()
                .any(|item| item["label"] == field && item["detail"] == ty),
            "{items:?}"
        );
    }
}

#[test]
fn reflection_probe_completes_debug_and_capture_background_fields() {
    let declared =
        complete_at("component Rig inherits SceneView3D { ReflectionProbe3D { capture-sec| } }");
    assert!(
        declared
            .iter()
            .any(|item| item["label"] == "capture-sections" && item["detail"] == "bool")
    );
    let text = r#"
        struct Probe {
            position: point3d, box-size: vector3d, debug-view: bool,
            clear-color: color, capture-skybox: bool, capture-sections: bool, capture-size: int, texture: string,
        }
        component App inherits Window {
            SceneView3D { reflection-probes: [Probe { PREFIX| }]; }
        }
        "#;
    for (prefix, field, ty) in [
        ("debug-", "debug-view", "bool"),
        ("tex", "texture", "string"),
        ("clear-c", "clear-color", "color"),
        ("capture-sky", "capture-skybox", "bool"),
        ("capture-sec", "capture-sections", "bool"),
        ("capture-si", "capture-size", "int"),
    ] {
        let items = complete_at(&text.replace("PREFIX", prefix));
        assert!(
            items
                .iter()
                .any(|item| item["label"] == field && item["detail"] == ty),
            "{items:?}",
        );
    }
}

#[test]
fn texture_map_completes_sampling_and_transform_fields() {
    let template = r#"struct Map {
            source: string, max-anisotropy: int, uv-pivot-u: float, uv-pivot-v: float,
            uv-flip-u: bool, uv-flip-v: bool,
        }
        struct Material { base-color-map: Map }
        component App inherits Window {
            property <Material> structure: Material {
                base-color-map: Map { source: "", PREFIX| },
            };
        }"#;
    for (prefix, expected) in [
        ("max-an", &[("max-anisotropy", "int")][..]),
        ("uv-pi", &[("uv-pivot-u", "float"), ("uv-pivot-v", "float")]),
        ("uv-fl", &[("uv-flip-u", "bool"), ("uv-flip-v", "bool")]),
    ] {
        let items = complete_at(&template.replace("PREFIX", prefix));
        for (name, ty) in expected {
            assert!(
                items
                    .iter()
                    .any(|item| item["label"] == *name && item["detail"] == *ty),
                "{items:?}"
            );
        }
    }
}

#[test]
fn capture_completes_the_mipmap_option_and_filter() {
    let record = complete_at(
        r#"struct Feed { name: string, mipmaps: bool }
        component App inherits Window {
            SceneView3D { scene-captures: [Feed { name: "surface", mip| }]; }
        }"#,
    );
    assert!(
        record
            .iter()
            .any(|item| item["label"] == "mipmaps" && item["detail"] == "bool")
    );
    let filter = complete_at(
        r#"component App inherits Window {
            SceneView3D { scene-effects <- [Pass { buffers: [Input { capture: "feed", mip-filter: "li|" }] }]; }
        }"#,
    );
    assert!(filter.iter().any(|item| item["label"] == "linear"));

    for property in ["min-filter", "mag-filter"] {
        let candidates = complete_at(&format!(
            r#"component App inherits Window {{ SceneView3D {{
                scene-effects <- [Pass {{ buffers: [Input {{ capture: "feed", {property}: "ne|" }}] }}];
            }} }}"#,
        ));
        assert!(candidates.iter().any(|item| item["label"] == "nearest"));
    }

    let anisotropy = complete_at(
        r#"struct Input { capture: string, max-anisotropy: int }
        struct Pass { buffers: [Input], shader: string }
        component App inherits Window {
            SceneView3D { scene-effects: [Pass { buffers: [Input { capture: "feed", max-a| }] }]; }
        }"#,
    );
    assert!(
        anisotropy
            .iter()
            .any(|item| item["label"] == "max-anisotropy" && item["detail"] == "int")
    );
}

#[test]
fn capture_augment_inputs_complete_upstream_names_without_their_own_capture() {
    let prefix = r#"component App inherits Window {
        SceneView3D { scene-captures <- [
            Feed { name: "first" },
            Feed { name: "second", augment-textures: [Input { capture: "|", attachment: "depth" }] },
        ]; }
    }"#;
    let candidates = complete_at(prefix);
    assert!(candidates.iter().any(|item| item["label"] == "first"));
    assert!(candidates.iter().all(|item| item["label"] != "second"));

    let attachments = complete_at(
        &prefix
            .replace(r#"capture: "|""#, r#"capture: "first""#)
            .replace(r#"attachment: "depth""#, r#"attachment: "de|""#),
    );
    assert!(attachments.iter().any(|item| item["label"] == "depth"));
}

#[test]
fn capture_material_data_completes_attachment_and_format() {
    let attachment = complete_at(
        r#"
        component App inherits Window {
            SceneView3D { scene-effects <- [Pass {
                shader: "", buffers: [Input { capture: "surface", attachment: "material-|" }],
            }]; }
        }
        "#,
    );
    assert!(
        attachment
            .iter()
            .any(|item| item["label"] == "material-data"),
        "{attachment:?}"
    );
    let formats = complete_at(
        r#"
        component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "surface", material-data-format: "rg16|" }]; }
        }
        "#,
    );
    assert_eq!(formats.len(), 1, "{formats:?}");
    assert_eq!(formats[0]["label"], "rg16f");
    assert!(
        attachment
            .iter()
            .any(|item| item["label"] == "material-data-1")
    );
    assert!(
        attachment
            .iter()
            .any(|item| item["label"] == "material-data-2")
    );
    let indexed = complete_at(
        r#"component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "surface", material-data-2-format: "rgba32|" }]; }
        }"#,
    );
    assert_eq!(indexed[0]["label"], "rgba32f");

    let augmentation = complete_at(
        r#"struct Tone { gain: float }
        struct Feed { name: string, augment-shader: string, augment-parameters: vector3d, augment-uniforms: Tone }
        component App inherits Window {
            SceneView3D { scene-captures: [Feed { name: "surface", augment-| }]; }
        }"#,
    );
    for (name, ty) in [
        ("augment-shader", "string"),
        ("augment-parameters", "vector3d"),
        ("augment-uniforms", r#"record<"Tone">"#),
    ] {
        assert!(
            augmentation
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty)
        );
    }

    let high_precision = complete_at(
        r#"component App inherits Window {
            SceneView3D { scene-effects <- [Pass { output-format: "r32|" }]; }
        }"#,
    );
    assert!(high_precision.iter().any(|item| item["label"] == "r32f"));
}

#[test]
fn capture_depth_attachment_completes_hardware_formats() {
    let items = complete_at(
        r#"struct Attachment { format: string }
        struct Feed { name: string, depth-stencil-attachment: Attachment }
        component Demo inherits Window {
            SceneView3D { scene-captures: [Feed {
                name: "paint", depth-stencil-attachment: Attachment { format: "depth2|" },
            }]; }
        }"#,
    );
    assert_eq!(
        items
            .iter()
            .map(|item| item["label"].as_str())
            .collect::<Vec<_>>(),
        [Some("depth24"), Some("depth24-stencil8")],
    );
}

#[test]
fn capture_subpass_completes_named_uniform_record() {
    let source = r#"
        struct Tone { gain: float, tint: color }
        struct Pass { augment-uniforms: Tone }
        struct Feed { name: string, subpasses: [Pass] }
        component Demo inherits Window {
            SceneView3D { scene-captures: [Feed {
                name: "paint", subpasses: [Pass { POSITION }],
            }]; }
        }
    "#;
    let field = complete_at(&source.replace("POSITION", "augment-u|"));
    assert!(
        field.iter().any(
            |item| item["label"] == "augment-uniforms" && item["detail"] == r#"record<"Tone">"#
        )
    );
    let member = complete_at(&source.replace("POSITION", "augment-uniforms: Tone { ga| }"));
    assert!(
        member
            .iter()
            .any(|item| item["label"] == "gain" && item["detail"] == "float")
    );
}

#[test]
fn declarative_mesh_loader_completes_fields_and_paths_and_validates_read_only_outputs() {
    let source = "component App inherits Window { asset := MeshLoader3D { ";
    let items = completion::complete(source, 0, source.len(), None);
    for name in [
        "source",
        "active",
        "revision",
        "auto-lod",
        "lightmap-uv",
        "instance-table",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == name),
            "{name}: {items:?}"
        );
    }

    let source = "component App inherits Window { importer := MeshLoader3D {} out property <meshasset3d> model: importer.";
    let items = completion::complete(source, 0, source.len(), None);
    for name in ["asset", "scene-model", "bounds", "status", "error"] {
        assert!(
            items.iter().any(|item| item["label"] == name),
            "{name}: {items:?}"
        );
    }
    assert!(items.iter().any(|item| {
        item["label"] == "scene-model"
            && item["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("scenemodel3d"))
    }));
    let mount = r#"component App inherits Window {
        loader := MeshLoader3D { instance-table <- root.rows; }
        property <instancetable3d> rows;
        SceneView3D { Node3D { scene-model <- loader.scene-model; } }
    }"#;
    assert!(analysis::analyze(URI, mount, None).diagnostics.is_empty());

    let invalid = r#"component App inherits Window {
        importer := MeshLoader3D {}
        button := Button { clicked => { importer.scene-model = importer.scene-model; } }
    }"#;
    let diagnostic = &analysis::analyze(URI, invalid, None).diagnostics[URI][0]["message"];
    assert!(
        diagnostic.as_str().unwrap().contains("read-only"),
        "{diagnostic:?}"
    );
    let invalid = r#"component App inherits Window { Rectangle { nested := MeshLoader3D {} } }"#;
    let diagnostic = &analysis::analyze(URI, invalid, None).diagnostics[URI][0]["message"];
    assert!(
        diagnostic.as_str().unwrap().contains("component root"),
        "{diagnostic:?}"
    );

    let root = workspace_fixture("mesh-loader-source");
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let obj = root.join("mesh.obj");
    std::fs::write(&obj, b"").unwrap();
    let incomplete = r#"component App inherits Window { loader := MeshLoader3D { source: "mes"#;
    let items = completion::complete(incomplete, 0, incomplete.len(), Some(&workspace));
    assert!(items.iter().any(|item| item["label"] == "mesh.obj"));
    let complete =
        r#"component App inherits Window { loader := MeshLoader3D { source <- "mesh.obj"; } }"#;
    assert!(
        analysis::analyze(&uri, complete, Some(&workspace))
            .diagnostics
            .is_empty()
    );
    assert_eq!(
        completion::document_links(complete, &workspace)[0]["target"],
        workspace.uri(&obj).unwrap()
    );
}

#[test]
fn mesh_loader_output_hover_reports_the_shared_type() {
    for (ty, output) in [
        ("meshasset3d", "as|set"),
        ("bounds3d", "bou|nds"),
        ("string", "sta|tus"),
        ("string", "er|ror"),
    ] {
        let source = format!(
            "component App inherits Window {{
                loader := MeshLoader3D {{}}
                out property <{ty}> result <- loader.{output};
            }}"
        );
        let hover = request_at("textDocument/hover", URI, &source, None);
        let spelling = output.replace('|', "");
        assert!(
            hover["contents"]["value"]
                .as_str()
                .is_some_and(|text| text.contains(&spelling) && text.contains(ty)),
            "{hover}"
        );
    }
}

#[test]
fn scene_bounds_completes_fields_loader_output_and_camera_fit() {
    let type_completion = complete_at("component App inherits Window { property <boun|> box; }");
    assert!(
        type_completion
            .iter()
            .any(|item| item["label"] == "bounds3d")
    );

    let members = complete_at(
        "component App inherits Window { loader := MeshLoader3D {} out property <point3d> center: loader.bounds.|; }",
    );
    for name in ["valid", "min", "max", "center", "size"] {
        assert!(
            members.iter().any(|item| item["label"] == name),
            "{members:?}"
        );
    }
    let members = complete_at(
        "component App inherits Window { property <meshasset3d> file; out property <bounds3d> result: root.file.bo|; }",
    );
    assert!(members.iter().any(|item| item["label"] == "bounds"));
    let fields = complete_at(
        "component App inherits Window { SceneView3D { camera: \"eye\"; camera-fi| Camera3D {} } }",
    );
    for name in ["camera-fit", "camera-fit-margin"] {
        assert!(
            fields.iter().any(|item| item["label"] == name),
            "{fields:?}"
        );
    }
    let function =
        complete_at("component App inherits Window { property <bounds3d> box: Scene3D.bou|; }");
    assert!(
        function.iter().any(|item| item["label"] == "bounds"),
        "{function:?}"
    );

    let invalid = r#"component App inherits Window { SceneView3D { camera-fit <- "box"; } }"#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|text| text.contains("bounds3d"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn scene_section_source_resolves_literal_rows_and_checks_the_live_plane() {
    let text = r#"
struct Plane { point: point3d, normal: vector3d }
export component App inherits Window {
    in-out property <[Plane]> cuts: [
        Plane { point: Point3D.new(0, 0, 0), normal: Vector3D.new(0, 0, 0) },
        Plane { point: Point3D.new(- 0.2, 3, 0), normal: Vector3D.new(5, 0, 0) },
    ];
    view := SceneView3D {
        section-point: Point3D.new(0, 0, 0.4);
        section-normal: Vector3D.new(0, 0, -1);
        section-planes <- root.cuts;
    }
}
"#;
    let side = [1.0, 0.0, 0.0, f64::from(0.2_f32)];
    let result =
        completion::scene_section_source(text, Some("App"), Some("view"), None, Some(1), side)
            .expect("authored side row");
    assert_eq!(result["normal"], json!([1.0, 0.0, 0.0]));
    assert_eq!(result["offset"], -0.2);
    assert_eq!(result["fields"][0]["literal"], "- 0.2");
    assert_eq!(result["fields"][1]["value"], 3.0);

    let front = [0.0, 0.0, -1.0, f64::from(0.4_f32)];
    let legacy =
        completion::scene_section_source(text, Some("App"), Some("view"), None, None, front)
            .expect("authored legacy plane");
    assert_eq!(legacy["offset"], -0.4);
    assert_eq!(legacy["fields"][2]["literal"], "0.4");

    let location =
        analysis::Source::new(text).coordinates(text.find("view :=").expect("viewport id"));
    let foreign = completion::scene_section_source(
        text,
        Some("UnrelatedRoot"),
        Some("view"),
        Some((location.0 + 1, location.1 + 1)),
        Some(1),
        side,
    )
    .expect("source location selects the definition");
    assert_eq!(foreign, result);

    let changed = text.replace("- 0.2, 3, 0", "0.5, 3, 0");
    let stale =
        completion::scene_section_source(&changed, Some("App"), Some("view"), None, Some(1), side)
            .expect("stale live value can still navigate");
    assert_eq!(stale["fields"], json!([]));
    assert!(stale.get("offset").is_none());

    let computed = text.replace("- 0.2, 3, 0", "root.offset, 3, 0");
    let read_only =
        completion::scene_section_source(&computed, Some("App"), Some("view"), None, Some(1), side)
            .expect("computed point can still navigate");
    assert_eq!(read_only["fields"], json!([]));
    assert!(
        completion::scene_section_source(text, Some("App"), Some("view"), None, Some(0), side,)
            .expect("zero normal declaration")
            .get("offset")
            .is_none()
    );

    let inline = text.replace(
        "section-planes <- root.cuts;",
        "section-planes: [Plane { point: Point3D.new(-0.2, 3, 0), normal: Vector3D.new(1, 0, 0) }];",
    );
    let inline_row =
        completion::scene_section_source(&inline, Some("App"), Some("view"), None, Some(0), side)
            .expect("inline plane");
    assert_eq!(inline_row["fields"][0]["value"], -0.2);
    let mixed = inline.replace(
        "section-planes: [Plane",
        "section-planes: [root.computed-plane, Plane",
    );
    assert!(
        completion::scene_section_source(&mixed, Some("App"), Some("view"), None, Some(0), side,)
            .is_none()
    );
}

#[test]
fn scene_section_properties_complete_and_validate_their_types() {
    let items = complete_at("component App inherits Window { SceneView3D { section-| } }");
    for (name, detail) in [
        ("section-point", "point3d"),
        ("section-normal", "vector3d"),
        ("section-cap-color", "color"),
        ("section-planes", r#"recordlist<"SectionPlane3D">"#),
    ] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == detail),
            "{items:?}"
        );
    }
    let valid = r#"
struct ClipPlane { point: point3d, normal: vector3d, cap-color: color }
export component App inherits Window {
    property <float> offset: 0;
    SceneView3D {
        section-point <- Point3D.new(root.offset, 0, 0);
        section-normal: Vector3D.new(0, 1, 0);
        section-cap-color: #ffa550;
        section-planes: [ClipPlane { point: Point3D.new(0, 1, 0), normal: Vector3D.new(0, -1, 0), cap-color: #64c9ef }];
    }
}
"#;
    assert!(analysis::analyze(URI, valid, None).diagnostics.is_empty());
    let fields = complete_at(&valid.replace("cap-color: #64c9ef", "cap-co|"));
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "cap-color" && item["detail"] == "color")
    );
    let hits = complete_at(
        "component App inherits Window { in property <hit3d> sample; out property <int> plane: root.sample.section-plane-|; }",
    );
    assert!(
        hits.iter()
            .any(|item| item["label"] == "section-plane-index" && item["detail"] == "int")
    );
    let wrong_row = valid
        .replace("normal: vector3d,", "normal: point3d,")
        .replace(
            "normal: Vector3D.new(0, -1, 0)",
            "normal: Point3D.new(0, -1, 0)",
        );
    let diagnostics = analysis::analyze(URI, &wrong_row, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"].as_str().is_some_and(|message| {
                message.contains("section planes")
                    && message.contains("normal")
                    && message.contains("vector3d")
            })
        }),
        "{diagnostics:?}"
    );
    for (source, field, expected) in [
        (
            valid.replace("#ffa550", "true"),
            "section-cap-color",
            "color",
        ),
        (
            valid.replace("Point3D.new", "Vector3D.new"),
            "section-point",
            "point3d",
        ),
        (
            valid.replace("Vector3D.new", "Point3D.new"),
            "section-normal",
            "vector3d",
        ),
    ] {
        let diagnostics = analysis::analyze(URI, &source, None).diagnostics;
        let line = source.lines().position(|line| line.contains(field));
        assert!(
            diagnostics.values().flatten().any(|item| {
                let message = item["message"].as_str().unwrap_or_default();
                let reported = item["range"]["start"]["line"]
                    .as_u64()
                    .map(|line| line as usize);
                reported == line && message.contains(expected)
            }),
            "{diagnostics:?}"
        );
    }
}

#[test]
fn scene_camera_pixel_scale_exposes_typed_signatures() {
    for method in ["world-units-per-pixel", "input-world-units-per-pixel"] {
        let source = format!(
            "component App inherits Window {{ view := SceneView3D {{}} out property <float> units <- view.{method}(Point3D.new(0,0,0)); }}"
        );
        assert!(analysis::analyze(URI, &source, None).diagnostics.is_empty());
        let at = source.find("Point3D.new").unwrap();
        let signature = completion::signature_help(&source, (0, at), None);
        assert_eq!(
            signature["signatures"][0]["label"],
            format!("{method}(world: point3d) -> float")
        );
        let invalid = source.replace("Point3D.new(0,0,0)", "Point2D.new(0px, 0px)");
        assert!(
            !analysis::analyze(URI, &invalid, None)
                .diagnostics
                .is_empty()
        );
    }
}

#[test]
fn scene_view_queries_complete_and_report_argument_types() {
    let items = complete_at(
        "component App inherits Window { view := SceneView3D {} out property <hit3d> result: view.|; }",
    );
    for method in [
        "project",
        "project-bounds",
        "point-visible",
        "screen-ray",
        "input-ray",
        "world-units-per-pixel",
        "input-world-units-per-pixel",
        "unproject",
        "pick",
        "hit",
        "hit-all",
        "hit-row",
        "hit-subset",
        "hit-instance",
        "ray-hit",
        "ray-hit-all",
        "ray-hit-row",
        "ray-hit-subset",
        "ray-hit-instance",
        "closest-point",
        "closest-point-row",
        "pick-in-rect",
        "pick-nodes-in-rect",
        "pick-visible-in-rect",
        "pick-visible-nodes-in-rect",
    ] {
        assert!(
            items.iter().any(|item| item["label"] == method),
            "{method}: {items:?}"
        );
    }
    let source = r#"component App inherits Window {
        view := SceneView3D {}
        out property <point3d> result <- view.unproject(Point2D.new(0px, 0px), 2, Point3D.new(0, 0, 0));
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let position = analysis::Source::new(source)
        .coordinates(source.find("unproject(").unwrap() + "unproject(".len());
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":URI,"version":1,"text":source}
        }}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/signatureHelp","params":{
            "textDocument":{"uri":URI},"position":{"line":position.0,"character":position.1}
        }}),
    ]);
    let result = &messages.iter().find(|result| result["id"] == 2).unwrap()["result"];
    assert_eq!(
        result["signatures"][0]["label"],
        "unproject(point: point2d, depth: float, fallback: point3d) -> point3d"
    );
    for (method, parameters) in [
        ("closest-point", "origin: point3d, radius: float"),
        (
            "closest-point-row",
            "origin: point3d, radius: float, row: int",
        ),
    ] {
        let partial = format!(
            "component App inherits Window {{ view := SceneView3D {{}} out property <hit3d> result: view.{method}("
        );
        let signature = completion::signature_help(&partial, (0, partial.len()), None);
        let signature = &signature["signatures"][0];
        assert_eq!(
            signature["label"],
            format!("{method}({parameters}) -> hit3d")
        );
        assert!(
            signature["documentation"]["value"]
                .as_str()
                .is_some_and(|text| text.contains("section plane")),
            "{signature:?}"
        );
    }
    for (method, result) in [
        ("pick-visible-in-rect", "[int]"),
        ("pick-visible-nodes-in-rect", "[string]"),
    ] {
        let partial = format!(
            "component App inherits Window {{ view := SceneView3D {{}} out property <{result}> selected: view.{method}("
        );
        let signature = completion::signature_help(&partial, (0, partial.len()), None);
        assert_eq!(
            signature["signatures"][0]["label"],
            format!("{method}(start: point2d, end: point2d) -> {result}")
        );
    }
    let wrong = source.replace("Point2D.new(0px, 0px)", r#""bad""#);
    let diagnostics = analysis::analyze(URI, &wrong, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|message| message.contains("point2d"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn world_transform_queries_complete_and_show_their_geometry_types() {
    for (method, result, parameters) in [
        (
            "node-position",
            "point3d",
            "node: string, fallback: point3d",
        ),
        (
            "node-orientation",
            "quaternion3d",
            "node: string, fallback: quaternion3d",
        ),
        ("node-scale", "vector3d", "node: string, fallback: vector3d"),
        (
            "map-vector",
            "vector3d",
            "from: string, to: string, vector: vector3d, fallback: vector3d",
        ),
    ] {
        let before =
            format!("component App inherits Window {{ property <{result}> value: Scene3D.");
        let completion = complete_at(&format!("{before}|; }}"));
        assert!(
            completion.iter().any(|item| item["label"] == method),
            "{method}"
        );
        let call = format!("{before}{method}(");
        let signature = completion::signature_help(&call, (0, call.len()), None);
        assert_eq!(
            signature["signatures"][0]["label"],
            format!("Scene3D.{method}(objects: [record] | scenemodel3d, {parameters}) -> {result}")
        );
    }
}

#[test]
fn point_visibility_query_has_a_typed_editor_signature() {
    let source = "component App inherits Window { view := SceneView3D {} out property <bool> lit <- view.point-visible(Point3D.new(0,0,0), 0.01); }";
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let (start, _) = source.split_once(", 0.01").unwrap();
    let partial = format!("{start}, ");
    let signature = completion::signature_help(&partial, (0, partial.len()), None);
    assert_eq!(signature["activeParameter"], 1);
    assert_eq!(
        signature["signatures"][0]["label"],
        "point-visible(world: point3d, bias: float) -> bool"
    );
    let wrong = source.replace("0.01", "5px");
    assert!(
        analysis::analyze(URI, &wrong, None)
            .diagnostics
            .values()
            .flatten()
            .any(|d| {
                d["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("float"))
            })
    );
}

#[test]
fn projected_bounds_expose_typed_fields_and_signature() {
    let code = "component App inherits Window { view := SceneView3D {} property <bounds3d> box; out property <bounds2d> overlay <- view.project-bounds(root.box); out property <length> width-px <- root.overlay.width; }";
    assert!(analysis::analyze(URI, code, None).diagnostics.is_empty());
    let opening = code.find("view.project-bounds(").unwrap() + "view.project-bounds(".len();
    let signature = completion::signature_help(code, (0, opening), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "project-bounds(bounds: bounds3d) -> bounds2d"
    );
    let bounds_type = complete_at("component App inherits Window { property <bounds2|> overlay; }");
    assert!(bounds_type.iter().any(|item| item["label"] == "bounds2d"));
    let fields = complete_at(
        "component App inherits Window { property <bounds2d> overlay; property <length> width-px <- root.overlay.wid|; }",
    );
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "width" && item["detail"] == "length")
    );
    let feedback = code.replace(
        "SceneView3D {}",
        "SceneView3D { width <- root.overlay.width; }",
    );
    assert!(
        analysis::analyze(URI, &feedback, None)
            .diagnostics
            .values()
            .flatten()
            .any(|d| {
                d["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("layout feedback"))
            })
    );
}

#[test]
fn view_rays_expose_fields_and_an_analytic_plane_hit_signature() {
    let code = "component App inherits Window { view := SceneView3D {} property <viewray3d> ray <- view.input-ray(Point2D.new(10px, 20px)); out property <hit3d> ground <- Scene3D.plane-hit(root.ray, Point3D.new(0,0,0), Vector3D.new(0,1,0)); }";
    assert!(analysis::analyze(URI, code, None).diagnostics.is_empty());
    let start = code.find("root.ray,").unwrap();
    let signature = completion::signature_help(code, (0, start), None);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Scene3D.plane-hit(ray: viewray3d, plane-point: point3d, normal: vector3d) -> hit3d"
    );
    let fields = complete_at(
        "component App inherits Window { property <viewray3d> ray; property <float> far <- root.ray.far-dis|; }",
    );
    assert!(
        fields
            .iter()
            .any(|item| item["label"] == "far-distance" && item["detail"] == "float")
    );
    let ty = complete_at("component App inherits Window { property <viewray|> ray; }");
    assert!(ty.iter().any(|item| item["label"] == "viewray3d"));
}

#[test]
fn subtree_bounds_completes_and_reports_scene_target_types() {
    let partial = "component App inherits Window { property <scenemodel3d> model; property <bounds3d> output <- Scene3D.subtree-bo|; }";
    let items = complete_at(partial);
    assert!(items.iter().any(|item| item["label"] == "subtree-bounds"));
    let code = "component App inherits Window { property <scenemodel3d> model; property <bounds3d> output <- Scene3D.subtree-bounds(root.model, \"rig\", 3); }";
    assert!(analysis::analyze(URI, code, None).diagnostics.is_empty());
    let start = code.find("\"rig\"").unwrap();
    let signature = completion::signature_help(code, (0, start), None);
    assert_eq!(signature["activeParameter"], 1);
    assert_eq!(
        signature["signatures"][0]["label"],
        "Scene3D.subtree-bounds(objects: [record] | scenemodel3d, target: string, layer-mask?: int) -> bounds3d"
    );
    let wrong = code.replace("\"rig\"", "8px");
    assert!(
        analysis::analyze(URI, &wrong, None)
            .diagnostics
            .values()
            .flatten()
            .any(|d| {
                d["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("string"))
            })
    );
}

#[test]
fn effective_texture_dimensions_complete_as_read_only_viewport_integers() {
    let source = r#"component App inherits Window {
        view := SceneView3D {}
        other := Rectangle {}
        out property <int> extent: view.effective-texture-width;
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let candidates = complete_at(&source.replace("effective-texture-width", "effective-texture-|"));
    for property in ["effective-texture-width", "effective-texture-height"] {
        assert!(
            candidates.iter().any(|item| {
                item["label"] == property
                    && item["detail"]
                        .as_str()
                        .is_some_and(|detail| detail.contains("read-only int"))
            }),
            "{candidates:?}"
        );
    }
    let unrelated =
        complete_at(&source.replace("view.effective-texture-width", "other.effective-|"));
    assert!(
        !unrelated
            .iter()
            .any(|item| item["label"] == "effective-texture-width")
    );
    let bindings = complete_at(&source.replace("SceneView3D {}", "SceneView3D { effective-| }"));
    assert!(
        !bindings
            .iter()
            .any(|item| item["label"] == "effective-texture-width")
    );
}

#[test]
fn scene_render_stats_type_and_readout_fields_complete() {
    let source = r#"component Demo inherits Window {
        view := SceneView3D { render-stats-revision: 1; particle-budget: 80; }
        property <renderstats3d> sample: view.render-stats();
        out property <int> draws: root.sample.mesh-draws;
        out property <int> calls: root.sample.draw-calls;
        out property <bool> counted: root.sample.commands-complete;
        out property <int> texture-bytes: root.sample.cached-texture-bytes;
        out property <string> backend: root.sample.graphics-backend;
        out property <int> cadence: root.sample.frames-per-second;
        out property <bool> presented: root.sample.presentation-timing-valid;
        out property <int> particle-count: root.sample.particle-candidates;
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    for (input, label) in [
        (
            source.replace("view.render-stats()", "view.render-s|"),
            "render-stats",
        ),
        (
            source.replace("root.sample.mesh-draws", "root.sample.mesh-|"),
            "mesh-draws",
        ),
        (
            source.replace("root.sample.draw-calls", "root.sample.draw-|"),
            "draw-vertex-references",
        ),
        (
            source.replace("root.sample.commands-complete", "root.sample.commands-|"),
            "commands-complete",
        ),
        (
            source.replace(
                "root.sample.cached-texture-bytes",
                "root.sample.cached-tex|",
            ),
            "cached-texture-bytes",
        ),
        (
            source.replace("root.sample.graphics-backend", "root.sample.graphics-|"),
            "graphics-backend",
        ),
        (
            source.replace("root.sample.frames-per-second", "root.sample.frames-per-|"),
            "frames-per-second",
        ),
        (
            source.replace(
                "root.sample.presentation-timing-valid",
                "root.sample.presentation-timing-|",
            ),
            "presentation-timing-valid",
        ),
        (
            source.replace("render-stats-revision: 1;", "render-stats-r|"),
            "render-stats-revision",
        ),
        (
            source.replace("particle-budget: 80;", "particle-bu|"),
            "particle-budget",
        ),
        (
            source.replace("root.sample.particle-candidates", "root.sample.particle-c|"),
            "particle-candidates",
        ),
    ] {
        let candidates = complete_at(&input);
        assert!(
            candidates.iter().any(|item| item["label"] == label),
            "{candidates:?}"
        );
    }
}

#[test]
fn view_camera_queries_offer_zero_argument_signatures() {
    let source = r#"component Demo inherits Window {
        view := SceneView3D { auto-camera: true; }
        out property <string> selected: view.active-camera();
        out property <int> selected-row: view.active-camera-row();
        out property <bool> ready: view.has-active-camera();
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let completion = complete_at(&source.replace("view.active-camera()", "view.active-c|"));
    for method in ["active-camera", "active-camera-row", "active-camera-node"] {
        assert!(
            completion.iter().any(|item| item["label"] == method),
            "{completion:?}"
        );
    }
    let argument = source.find("active-camera-row(").unwrap() + "active-camera-row(".len();
    let help = completion::signature_help(
        source,
        analysis::Source::new(source).coordinates(argument),
        None,
    );
    assert_eq!(help["signatures"][0]["label"], "active-camera-row() -> int");
}

#[test]
fn scene_rectangle_selection_has_typed_editor_methods() {
    for method in [
        "pick-scene-nodes-in-rect",
        "pick-visible-scene-nodes-in-rect",
    ] {
        let call = format!("{method}(Point2D.new(0px, 0px), Point2D.new(3px, 5px))");
        let source = format!(
            "export component App inherits Window {{ view := SceneView3D {{}}
               out property <[string]> picked <- view.{call}; }}"
        );
        let prefix = &method[..method.len() - 3];
        let items = complete_at(&source.replace(&call, &format!("{prefix}|")));
        assert!(
            items.iter().any(|item| item["label"] == method
                && item["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.ends_with("-> [string]"))),
            "{items:?}"
        );
        let argument = source.find(&call).unwrap() + method.len() + 1;
        let help = completion::signature_help(
            &source,
            analysis::Source::new(&source).coordinates(argument),
            None,
        );
        assert_eq!(
            help["signatures"][0]["label"],
            format!("{method}(start: point2d, end: point2d) -> [string]")
        );
        assert!(analysis::analyze(URI, &source, None).diagnostics.is_empty());
    }
}

#[test]
fn viewport_item_hit_completes_and_exposes_typed_results() {
    let source = r#"component App inherits Window {
        view := SceneView3D { texture-input: true; }
        property <hit3d> hit: view.hit-item(Point2D.new(1px, 2px));
        property <point2d> local: root.hit.item-position;
        property <string> panel: root.hit.item-source;
        property <bool> accepts-touch: root.hit.item-input;
        property <string> child-id: root.hit.item-child-id;
        property <string> child-kind: root.hit.item-child-kind;
        property <point2d> child-position: root.hit.item-child-position;
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let method = complete_at(&source.replace("view.hit-item", "view.hit-i|"));
    assert!(method.iter().any(|item| item["label"] == "hit-item"));
    for (name, ty) in [
        ("item-source", "string"),
        ("item-position", "point2d"),
        ("item-input", "bool"),
        ("item-child-id", "string"),
        ("item-child-kind", "string"),
        ("item-child-position", "point2d"),
    ] {
        let fields = complete_at(&source.replace(&format!("root.hit.{name}"), "root.hit.item-|"));
        assert!(fields.iter().any(|item| {
            item["label"] == name
                && item["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.contains(ty))
        }));
    }
    let call = source.find("hit-item(").unwrap() + "hit-item(".len();
    let signature = completion::signature_help(
        source,
        analysis::Source::new(source).coordinates(call),
        None,
    );
    assert_eq!(
        signature["signatures"][0]["label"],
        "hit-item(point: point2d) -> hit3d"
    );
}

#[test]
fn hit_touchpoint_completion_and_signature_use_the_hit_value() {
    let source = r#"component App inherits Window {
        view := SceneView3D { texture-input: true; }
        callback probe();
        probe => {
            let hit = view.hit-item(Point2D.new(10px, 12px));
            view.set-hit-touchpoint(hit, 7, true);
        }
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let methods = complete_at(&source.replace("view.set-hit-touchpoint", "view.set-hit-t|"));
    assert!(
        methods
            .iter()
            .any(|item| item["label"] == "set-hit-touchpoint")
    );
    let arguments = source.find("set-hit-touchpoint(").unwrap() + "set-hit-touchpoint(".len();
    let signature = completion::signature_help(
        source,
        analysis::Source::new(source).coordinates(arguments),
        None,
    );
    assert_eq!(
        signature["signatures"][0]["label"],
        "set-hit-touchpoint(hit: hit3d, id: int, pressed: bool)"
    );
    let invalid = source.replace("set-hit-touchpoint(hit,", "set-hit-touchpoint(42,");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn scene_touchpoint_completion_shows_the_effect_command_signature() {
    let source = r#"component App inherits Window {
        view := SceneView3D { texture-input: true; }
        callback probe();
        probe => { view.set-touchpoint("panel", Point2D.new(1px,2px), 1, true); }
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let methods = complete_at(&source.replace("view.set-touchpoint", "view.set-t|"));
    assert!(methods.iter().any(|item| item["label"] == "set-touchpoint"));
    let arguments = source.find("set-touchpoint(").unwrap() + "set-touchpoint(".len();
    let signature = completion::signature_help(
        source,
        analysis::Source::new(source).coordinates(arguments),
        None,
    );
    assert_eq!(
        signature["signatures"][0]["label"],
        "set-touchpoint(source: string, position: point2d, id: int, pressed: bool)"
    );
    let documentation = signature["signatures"][0]["documentation"]["value"]
        .as_str()
        .unwrap();
    assert!(documentation.contains("RangeSlider"));
    assert!(documentation.contains("Dial"));
    assert!(documentation.contains("Item2D"));
    for control in ["CheckBox", "RadioButton", "Switch"] {
        assert!(
            documentation.contains(control),
            "{control}: {documentation}"
        );
    }
    let wrong = source.replace("Point2D.new(1px,2px)", "Point3D.new(1,2,0)");
    let diagnostics = analysis::analyze(URI, &wrong, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("point2d"))
    }));
}

#[test]
fn viewport_ray_item_hit_completes_with_world_arguments() {
    let source = r#"component App inherits Window {
        view := SceneView3D { texture-input: true; }
        property <hit3d> hit: view.ray-hit-item(Point3D.new(0,0,5), Vector3D.new(0,0,-1), 6);
        property <point2d> local: root.hit.item-position;
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let methods = complete_at(&source.replace("view.ray-hit-item", "view.ray-hit-i|"));
    assert!(methods.iter().any(|item| item["label"] == "ray-hit-item"));
    let arguments = source.find("ray-hit-item(").unwrap() + "ray-hit-item(".len();
    let signature = completion::signature_help(
        source,
        analysis::Source::new(source).coordinates(arguments),
        None,
    );
    assert_eq!(
        signature["signatures"][0]["label"],
        "ray-hit-item(origin: point3d, direction: vector3d, max-distance: float) -> hit3d"
    );
    let wrong = source.replace("Point3D.new(0,0,5)", "Point2D.new(0px,0px)");
    let diagnostics = analysis::analyze(URI, &wrong, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("point3d"))
    }));
}

#[test]
fn viewport_world_query_signatures_reject_pixel_coordinates() {
    let source = r#"component App inherits Window {
        view := SceneView3D {}
        out property <hit3d> hit <- view.ray-hit(Point3D.new(0, 1, 2), Vector3D.new(0, -1, 0), 10);
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let position = analysis::Source::new(source)
        .coordinates(source.find("ray-hit(").unwrap() + "ray-hit(".len());
    let responses = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":URI,"version":1,"text":source}
        }}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/signatureHelp","params":{
            "textDocument":{"uri":URI},"position":{"line":position.0,"character":position.1}
        }}),
    ]);
    let signatures = &responses
        .iter()
        .find(|response| response["id"] == 2)
        .unwrap()["result"]["signatures"];
    assert_eq!(
        signatures[0]["label"],
        "ray-hit(origin: point3d, direction: vector3d, max-distance: float) -> hit3d"
    );
    let wrong = source.replace("Vector3D.new(0, -1, 0)", "Point2D.new(0px, 0px)");
    let diagnostics = analysis::analyze(URI, &wrong, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|item| {
        item["message"]
            .as_str()
            .is_some_and(|text| text.contains("vector3d"))
    }));
}

#[test]
fn imported_override_completion_filters_node_roles_and_preserves_ambiguity() {
    let root = workspace_fixture("imported-light-selectors");
    std::fs::write(
        root.join("lights.gltf"),
        r#"{
            "asset":{"version":"2.0"},"scene":0,
            "scenes":[{"nodes":[0]}],
            "cameras":[{"type":"perspective","perspective":{"yfov":1,"znear":0.1}}],
            "extensions":{"KHR_lights_punctual":{"lights":[{"type":"point"}]}},
            "nodes":[
                {"name":"Rig","children":[1,2,3,4]},
                {"name":"Lamp","extensions":{"KHR_lights_punctual":{"light":0}}},
                {"name":"Lamp"},
                {"name":"Fill","extensions":{"KHR_lights_punctual":{"light":0}}},
                {"name":"Hero","camera":0}
            ]
        }"#,
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let source = r#"component App inherits Window {
        property <[Actor]> rows: [Actor {
            mesh: @mesh-url("lights.gltf"),
            imported-light-overrides: [Edit { node: "|" }],
        }];
    }"#;
    let offset = source.find('|').unwrap();
    let text = source.replace('|', "");
    let (line, column) = analysis::Source::new(&text).coordinates(offset);
    let items = completion::complete(&text, line, column, Some(&workspace));
    for expected in ["#1", "#3", "Fill", "/Rig/Fill"] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == expected && item["detail"] == "glTF light node"),
            "{expected}: {items:?}"
        );
    }
    for invalid in ["#0", "#2", "#4", "Lamp", "Rig", "/Rig/Lamp"] {
        assert!(
            !items.iter().any(|item| item["label"] == invalid),
            "{invalid}: {items:?}"
        );
    }
    let source = source.replace("imported-light-overrides", "imported-camera-overrides");
    let offset = source.find('|').unwrap();
    let text = source.replace('|', "");
    let (line, column) = analysis::Source::new(&text).coordinates(offset);
    let items = completion::complete(&text, line, column, Some(&workspace));
    assert_eq!(items.len(), 3, "{items:?}");
    for expected in ["#4", "Hero", "/Rig/Hero"] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == expected && item["detail"] == "glTF camera node")
        );
    }
    let source = r#"component App inherits Window {
        property <scenemodel3d> rig <- Scene3D.prepare([
            Actor { id: "rig", mesh: @mesh-url("lights.gltf") },
        ]);
        property <scenemodel3d> models <- Scene3D.prepare([
            Actor { id: "group", lod-switch: true, lod-camera: "rig/|" },
        ]);
        SceneView3D { model <- Scene3D.combine(root.rig, root.models); }
    }"#;
    let offset = source.find('|').unwrap();
    let text = source.replace('|', "");
    let (line, column) = analysis::Source::new(&text).coordinates(offset);
    let items = completion::complete(&text, line, column, Some(&workspace));
    let names: Vec<_> = items
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert_eq!(names, ["rig/#4", "rig/Hero"]);
}

#[test]
fn imported_optical_material_fields_complete() {
    for (prefix, expected) in [
        ("index-of-", "index-of-refraction"),
        ("transm", "transmission"),
        ("attenuation-", "attenuation-distance"),
        ("clearcoat-", "clearcoat-roughness"),
        ("iridescence-thickness-", "iridescence-thickness-maximum"),
    ] {
        let source = format!(
            "component Demo inherits Window {{ in property <meshmaterial3d> glass; property <float> value <- root.glass.{prefix}"
        );
        let items = completion::complete(&source, 0, source.len(), None);
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{items:?}"
        );
    }
}

#[test]
fn reusable_material_calls_show_signatures_and_typed_record_fields() {
    let marked = r#"struct Finish { roughness: float, clearcoat: float }
        component App inherits Window {
            property <meshmaterial3d> source <- Scene3D.material(Finish { roughness: 0.4, clearcoat: 0.2 });
            property <meshmaterial3d> edited <- Scene3D.with-material(root.source, Finish { rou| });
        }"#;
    let complete = complete_at(marked);
    assert!(
        complete.iter().any(|item| item["label"] == "roughness"),
        "{complete:?}"
    );
    let prefix = "component App inherits Window { property <meshmaterial3d> edited <- Scene3D.with-material(";
    let help = completion::signature_help(prefix, (0, prefix.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.with-material(material: meshmaterial3d, overrides: record) -> meshmaterial3d"
    );
    let items = complete_at(
        "component App inherits Window { property <meshmaterial3d> created <- Scene3D.mater| }",
    );
    assert!(items.iter().any(|item| item["label"] == "material"));
}

#[test]
fn imported_material_map_roles_and_uv_metadata_complete() {
    for (marked, required) in [
        (
            r#"Scene3D.material-map(root.finish, "clear|")"#,
            &["clearcoat-map", "clearcoat-normal-map"][..],
        ),
        (
            r#"Scene3D.with-material-map(root.finish, "clear|", root.atlas)"#,
            &["clearcoat-map", "clearcoat-normal-map"],
        ),
        (
            r#"Scene3D.without-material-map(root.finish, "diffuse-transmission|")"#,
            &["diffuse-transmission-map", "diffuse-transmission-color-map"],
        ),
        ("root.atlas.uv-|", &["uv-set", "uv-transform"]),
        ("root.atlas.mag-|", &["mag-filter"]),
    ] {
        let text = format!(
            r#"component App inherits Window {{
            in property <meshmaterial3d> finish;
            in property <texturedata2d> atlas;
            property <texturedata2d> output <- {marked};
        }}"#
        );
        let index = text.find('|').unwrap();
        let clean = text.replace('|', "");
        let (line, column) = analysis::Source::new(&clean).coordinates(index);
        let items = completion::complete(&clean, line, column, None);
        for label in required {
            assert!(
                items.iter().any(|item| item["label"] == *label),
                "{marked}: {items:?}"
            );
        }
    }
}

#[test]
fn imported_material_completion_uses_the_selected_layout_and_snapshot_type() {
    let root = workspace_fixture("gltf-material-inspector");
    std::fs::write(root.join("fixture.gltf"), r##"{
        "scenes":[{"nodes":[0]}], "nodes":[{"mesh":0},{"mesh":1}],
        "materials":[{"name":"Body"},{"name":"Copper shell"},{"name":"Twin"},{"name":"Twin"},{"name":"#paint"},{"name":"Unused"}],
        "meshes":[
            {"primitives":[
                {"material":0,"extensions":{"KHR_materials_variants":{"mappings":[{"material":1,"variants":[0]}]}}},
                {"material":2},{"material":3},{"material":4},{}
            ]},
            {"primitives":[{"material":5}]}
        ],
        "extensions":{"KHR_materials_variants":{"variants":[{"name":"Copper"}]}}
    }"##).unwrap();
    std::fs::write(
        root.join("mesh-only.gltf"),
        r#"{"materials":[{"name":"Standalone"}],"meshes":[{"primitives":[{"material":0}]}]}"#,
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let complete = |expression: &str| {
        let text = format!(
            r#"component App inherits Window {{
            importer := MeshLoader3D {{ source: "fixture.gltf"; }}
            property <meshmaterial3d> material <- {expression};
        }}"#
        );
        let index = text.find('|').unwrap();
        let text = text.replace('|', "");
        let (line, column) = analysis::Source::new(&text).coordinates(index);
        completion::complete(&text, line, column, Some(&workspace))
            .into_iter()
            .filter_map(|item| item["label"].as_str().map(str::to_owned))
            .collect::<Vec<_>>()
    };
    let original = complete(r#"Scene3D.mesh-material(@mesh-url("fixture.gltf"), "|")"#);
    for value in ["#default", "Body", "#0", "#2", "#3", "name:#paint"] {
        assert!(original.iter().any(|label| label == value), "{original:?}");
    }
    for value in ["Copper shell", "Twin", "Unused"] {
        assert!(!original.iter().any(|label| label == value), "{original:?}");
    }
    let mesh_only = complete(r#"Scene3D.mesh-material(@mesh-url("mesh-only.gltf"), "Stand|")"#);
    assert_eq!(mesh_only, ["Standalone"]);
    let variant = complete(r#"Scene3D.mesh-material(importer.asset, "|", "Copper")"#);
    assert!(
        variant.iter().any(|label| label == "Copper shell"),
        "{variant:?}"
    );
    assert!(!variant.iter().any(|label| label == "Body"), "{variant:?}");
    let variant_selectors = complete(r##"Scene3D.mesh-material(importer.asset, "#1", "Cop|")"##);
    assert_eq!(variant_selectors, ["Copper"]);
    let fields = complete("root.material.base-|");
    assert!(
        fields.iter().any(|label| label == "base-color-map"),
        "{fields:?}"
    );
    let function = complete("Scene3D.mesh-mat|");
    assert!(
        function.iter().any(|label| label == "mesh-material"),
        "{function:?}"
    );
}

#[test]
fn mesh_node_completion_uses_selected_scene_paths_and_literal_loader_sources() {
    let root = workspace_fixture("gltf-node-selector");
    let path = root.join("fixture.gltf");
    std::fs::write(
        &path,
        r#"{
        "scene":1,
        "scenes":[{"nodes":[5]}, {"nodes":[0]}],
        "animations":[{"name":"Turn"}, {"name":"Slide"}],
        "nodes":[
            {"name":"Room","children":[1,3]},
            {"name":"Door/Leaf","children":[2]},
            {"name":"Pivot"},
            {"name":"Cabinet","children":[4]},
            {"name":"Pivot"},
            {"name":"Unused"}
        ]
    }"#,
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for asset in [
        r#"@mesh-url("fixture.gltf")"#,
        "importer.asset",
        "root.mesh-key",
    ] {
        let source = format!(
            r#"component App inherits Window {{
            property <meshnode3d> queried <- Scene3D.mesh-node({asset}, "/Room|");
            property <string> mesh-key <- @mesh-url("fixture.gltf");
            importer := MeshLoader3D {{ source <- "fixture.gltf"; }}
        }}"#
        );
        let index = source.find('|').unwrap();
        let mut text = source;
        text.remove(index);
        let point = analysis::Source::new(&text).coordinates(index);
        let items = completion::complete(&text, point.0, point.1, Some(&workspace));
        for label in ["/Room/Door~1Leaf/Pivot", "/Room/Cabinet/Pivot"] {
            assert!(
                items.iter().any(|item| item["label"] == label),
                "{asset}: {items:?}"
            );
        }
        assert!(!items.iter().any(|item| item["label"] == "/Unused"));
    }
    for (call, label) in [
        (
            r#"Scene3D.mesh-animation-node(importer.asset, "Sli|", 0.25, "/Room")"#,
            "Slide",
        ),
        (
            r#"Scene3D.mesh-animation-node(importer.asset, "Slide", Math.min(1.0, 0.25), "/Room|")"#,
            "/Room/Cabinet/Pivot",
        ),
    ] {
        let draft = format!(
            r#"component App inherits Window {{
                importer := MeshLoader3D {{ source: "fixture.gltf"; }}
                property <meshnode3d> sampled <- {call};
            }}"#,
        );
        let cursor = draft.find('|').unwrap();
        let source = draft.replace('|', "");
        let point = analysis::Source::new(&source).coordinates(cursor);
        let items = completion::complete(&source, point.0, point.1, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let call = "component App inherits Window { property <meshnode3d> node <- Scene3D.mesh-animation-node(";
    let help = completion::signature_help(call, (0, call.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.mesh-animation-node(asset: meshasset3d | string, clip: string, time: float, selector: string) -> meshnode3d"
    );
    let mount = r#"component App inherits Window {
        property <[Actor]> rows <- [
            Actor { id: "badge", parent: "carrier", parent-node: "/Room|" },
            Actor { id: "carrier", mesh: @mesh-url("fixture.gltf") },
        ];
    }"#;
    let index = mount.find('|').unwrap();
    let mount = mount.replace('|', "");
    let point = analysis::Source::new(&mount).coordinates(index);
    let items = completion::complete(&mount, point.0, point.1, Some(&workspace));
    for label in ["/Room/Door~1Leaf/Pivot", "/Room/Cabinet/Pivot"] {
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let with_loader = mount
        .replace(
            "property <[Actor]> rows <-",
            "importer := MeshLoader3D { source: \"fixture.gltf\"; } property <[Actor]> rows <-",
        )
        .replace(
            r#"mesh: @mesh-url("fixture.gltf")"#,
            "mesh-asset: importer.asset",
        );
    let cursor = with_loader.find("parent-node: \"/Room").unwrap() + "parent-node: \"/Room".len();
    let point_with_loader = analysis::Source::new(&with_loader).coordinates(cursor);
    let items = completion::complete(
        &with_loader,
        point_with_loader.0,
        point_with_loader.1,
        Some(&workspace),
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "/Room/Cabinet/Pivot")
    );
    let duplicate = mount.replace(
        r#"Actor { id: "carrier", mesh: @mesh-url("fixture.gltf") },"#,
        r#"Actor { id: "carrier", mesh: @mesh-url("fixture.gltf") }, Actor { id: "carrier" },"#,
    );
    let items = completion::complete(&duplicate, point.0, point.1, Some(&workspace));
    assert!(
        !items
            .iter()
            .any(|item| item["label"] == "/Room/Cabinet/Pivot")
    );
    for (selector, expected) in [
        ("clip: \"Tu|\"", "Turn"),
        ("root-node: \"/Room|\"", "/Room/Cabinet/Pivot"),
        ("mode: \"add|\"", "additive"),
    ] {
        let load = format!(
            r#"component App inherits Window {{
                property <[Actor]> rows: [Actor {{
                    mesh: @mesh-url("fixture.gltf"),
                    animation-layers: [Layer {{ {selector} }}],
                }}];
            }}"#
        );
        let offset = load.find('|').unwrap();
        let load = load.replace('|', "");
        let (line, column) = analysis::Source::new(&load).coordinates(offset);
        let items = completion::complete(&load, line, column, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{selector}: {items:?}"
        );
    }
    let edit = r#"component App inherits Window {
        property <[Actor]> rows: [Actor {
            mesh: @mesh-url("fixture.gltf"),
            animation-node-overrides: [PoseEdit { node: "/Room|" }],
        }];
    }"#;
    let offset = edit.find('|').unwrap();
    let edit = edit.replace('|', "");
    let (line, column) = analysis::Source::new(&edit).coordinates(offset);
    let items = completion::complete(&edit, line, column, Some(&workspace));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "/Room/Cabinet/Pivot"),
        "{items:?}"
    );
    let particle = r#"component App inherits Window {
        property <[Actor]> rows <- [
            Actor { id: "carrier", mesh: @mesh-url("fixture.gltf") },
            Actor { id: "cart", mesh: "" },
            Actor { id: "cart", mesh: "" },
        ];
        property <scenemodel3d> prepared <- Scene3D.prepare(root.rows);
        SceneView3D {
            model <- root.prepared;
            particle-emitters <- [Emitter { parent: "carrier", parent-node: "/Room|" }];
        }
    }"#;
    let offset = particle.find('|').unwrap();
    let text = particle.replace('|', "");
    let (line, column) = analysis::Source::new(&text).coordinates(offset);
    let items = completion::complete(&text, line, column, Some(&workspace));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "/Room/Cabinet/Pivot"),
        "{items:?}"
    );
    let parent = particle
        .replace("parent: \"carrier\"", "parent: \"ca|\"")
        .replace("/Room|", "");
    let items = complete_at(&parent);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["label"], "carrier");
    let uri = "file:///particles.xr";
    assert_eq!(
        request_at(
            "textDocument/definition",
            uri,
            &parent.replace("ca|", "ca|rrier"),
            None
        ),
        location_at(
            uri,
            &parent
                .replace("ca|", "carrier")
                .replacen("id: \"carrier", "id: \"|carrier", 1),
            "carrier"
        )
    );
    let mounted_field = particle.replace(
        r#"particle-emitters <- [Emitter { parent: "carrier", parent-node: "/Room|" }];"#,
        r#"particle-emitters: [Emitter { particle-group: "sparks" }, Emitter { particle-group: "dust" }];
           particle-affectors: [Field { parent: "carrier", parent-node: "/Room|", particle-group: "" }];"#,
    );
    let offset = mounted_field.find('|').unwrap();
    let text = mounted_field.replace('|', "");
    let (line, column) = analysis::Source::new(&text).coordinates(offset);
    let items = completion::complete(&text, line, column, Some(&workspace));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "/Room/Cabinet/Pivot"),
        "{items:?}"
    );
    let group = text.replace(r#"particle-group: """#, r#"particle-group: "sp|""#);
    let items = complete_at(&group);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["label"], "sparks");
    let fog = particle
        .replace(
            "SceneView3D {",
            r#"property <[Volume]> air <- [Volume { parent: "carrier", parent-node: "/Room|" }];
            SceneView3D { model <- root.prepared; fog-volumes <- root.air; }
            SceneView3D {"#,
        )
        .replace(
            r#"particle-emitters <- [Emitter { parent: "carrier", parent-node: "/Room|" }];"#,
            "fog-volumes <- root.air;",
        );
    let offset = fog.find('|').unwrap();
    let text = fog.replace('|', "");
    let (line, column) = analysis::Source::new(&text).coordinates(offset);
    let items = completion::complete(&text, line, column, Some(&workspace));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "/Room/Cabinet/Pivot"),
        "{items:?}"
    );
    let fog_parent = fog
        .replace(r#"parent: "carrier""#, r#"parent: "ca|""#)
        .replace("/Room|", "");
    let items = complete_at(&fog_parent);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["label"], "carrier");
    assert_eq!(
        request_at(
            "textDocument/definition",
            uri,
            &fog_parent.replace("ca|", "ca|rrier"),
            None
        ),
        location_at(
            uri,
            &fog_parent
                .replace("ca|", "carrier")
                .replacen("id: \"carrier", "id: \"|carrier", 1),
            "carrier"
        )
    );
    let probe = fog.replace("fog-volumes", "reflection-probes");
    let offset = probe.find('|').unwrap();
    let text = probe.replace('|', "");
    let (line, column) = analysis::Source::new(&text).coordinates(offset);
    let items = completion::complete(&text, line, column, Some(&workspace));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "/Room/Cabinet/Pivot")
    );
    let probe_parent = fog_parent.replace("fog-volumes", "reflection-probes");
    assert_eq!(complete_at(&probe_parent)[0]["label"], "carrier");
    assert_eq!(
        request_at(
            "textDocument/definition",
            uri,
            &probe_parent.replace("ca|", "ca|rrier"),
            None
        ),
        location_at(
            uri,
            &probe_parent
                .replace("ca|", "carrier")
                .replacen("id: \"carrier", "id: \"|carrier", 1),
            "carrier"
        )
    );
    for (selector, expected) in [
        ("clip: \"Tu|\"", "Turn"),
        ("node: \"/Room|\"", "/Room/Cabinet/Pivot"),
    ] {
        let emitter = format!(
            r#"component App inherits Window {{
              SceneView3D {{
                particle-emitters: [Emitter {{
                   emission-animation: Source {{ mesh: @mesh-url("fixture.gltf"), {selector} }},
                }}];
              }}
            }}"#
        );
        let offset = emitter.find('|').unwrap();
        let emitter = emitter.replace('|', "");
        let (line, column) = analysis::Source::new(&emitter).coordinates(offset);
        let items = completion::complete(&emitter, line, column, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{selector}: {items:?}"
        );
    }
    let kinds = complete_at(
        "component App inherits Window { property <[int]> ids <- Scene3D.mesh-node-indices(\"\", \"li|\"); }",
    );
    assert!(kinds.iter().any(|item| item["label"] == "light"));
}

#[test]
fn scene_node_completion_and_selector_diagnostics_follow_builtin_signature() {
    let prefix = "component App inherits Window { property <meshnode3d> mount: Scene3D.";
    let items = complete_at(&(prefix.to_owned() + "scene-no|"));
    assert!(items.iter().any(|item| item["label"] == "scene-node"));
    let call = prefix.to_owned() + "scene-node(";
    let help = completion::signature_help(&call, (0, call.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Scene3D.scene-node(objects: [record] | scenemodel3d, object: string, selector: string | int) -> meshnode3d"
    );
    let source = r#"
        export component App inherits Window {
            property <scenemodel3d> model;
            property <meshnode3d> mount <- Scene3D.scene-node(root.model, "rig", true);
        }
    "#;
    let result = analysis::analyze(URI, source, None);
    assert!(result.diagnostics.values().flatten().any(|diagnostic| {
        diagnostic["message"]
            .as_str()
            .is_some_and(|message| message.contains("expected a node name, path or integer index"))
    }));
}

#[test]
fn scene_animation_layer_diagnostics_check_the_nested_record_schema() {
    let source = r#"
        struct Layer { clip: int, mode: string }
        struct Actor {
            id: string, mesh: string, animation-layers: [Layer],
            x: float, y: float, z: float, yaw: float, pitch: float, roll: float,
            scale-x: float, scale-y: float, scale-z: float, color: color,
        }
        export component App inherits Window {
            property <[Actor]> rows: [];
            property <scenemodel3d> scene <- Scene3D.prepare(root.rows);
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|issue| {
        issue["message"].as_str().is_some_and(|message| {
            message.contains("animation-layers field `clip` requires type string")
        })
    }));
}

#[test]
fn particle_emission_loop_uses_boolean_binding_and_completion() {
    let editable = r#"
        struct Emitter { position: point3d, color: color, lifetime: float, size: float, emission-loop: bool }
        export component App inherits Window {
            SceneView3D {
                particle-emitters: [Emitter {
                    position: Point3D.new(0, 0, 0), color: #fff, size: 1, lifetime: 2,
                    emission-l|,
                }];
            }
        }
    "#;
    let items = complete_at(editable);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "emission-loop" && item["detail"] == "bool"),
        "{items:?}"
    );
    let invalid = editable
        .replace("emission-loop: bool", "emission-loop: int")
        .replace("emission-l|", "emission-loop: 1");
    let result = analysis::analyze(URI, &invalid, None);
    assert!(result.diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("requires a bool field named `emission-loop`"))
    }));
}

#[test]
fn particle_emission_track_validates_its_nested_keys_and_completes_fields() {
    let source = r#"
        struct BirthKey { time: string, position: point3d, orientation: quaternion3d }
        struct Emitter { emission-track: [BirthKey], position: point3d, color: color, lifetime: float, size: float }
        export component App inherits Window {
            property <[Emitter]> emitters: [];
            SceneView3D { particle-emitters <- root.emitters; }
        }
    "#;
    let result = analysis::analyze(URI, source, None);
    assert!(result.diagnostics.values().flatten().any(|issue| {
        issue["message"].as_str().is_some_and(|message| {
            message.contains("emission-track requires a float field named `time`")
        })
    }));
    let editable = r#"
        struct BirthKey { time: float, position: point3d, orientation: quaternion3d }
        struct Emitter { emission-track: [BirthKey], position: point3d, color: color, lifetime: float, size: float }
        export component App inherits Window {
            SceneView3D {
                particle-emitters: [Emitter {
                    emission-track: [BirthKey { time: 0, position: Point3D.new(0, 0, 0), ori| }],
                    position: Point3D.new(0, 0, 0), color: #fff, size: 1, lifetime: 2,
                }];
            }
        }
    "#;
    let items = complete_at(editable);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "orientation" && item["detail"] == "quaternion3d"),
        "{items:?}"
    );
}

#[test]
fn positioned_particle_bursts_complete_rotation_and_require_a_world_position() {
    let source = r#"
        struct Burst { time: float, count: int, position: point3d, orientation: quaternion3d, seed: int }
        struct Emitter { bursts: [Burst], position: point3d, color: color, lifetime: float, size: float }
        component App inherits Window {
            property <[Emitter]> emitters: [];
            SceneView3D { particle-emitters: root.emitters; }
            property <Burst> sample: Burst { time: 0, count: 1, ori| };
        }
    "#;
    let items = complete_at(source);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "orientation" && item["detail"] == "quaternion3d")
    );
    let invalid = source
        .replace(", position: point3d, orientation:", ", orientation:")
        .replace("ori|", "orientation: Quaternion3D.identity(), seed: 0");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|item| {
        item["message"]
            .as_str()
            .is_some_and(|text| text.contains("burst orientation requires a world position"))
    }));
}

#[test]
fn particle_bursts_validate_event_types_and_complete_record_fields() {
    let editable = r#"
        struct Burst { time: float, count: int, duration: float }
        struct Emitter { bursts: [Burst], position: point3d, color: color, lifetime: float, size: float }
        export component App inherits Window {
            SceneView3D {
                particle-emitters: [Emitter {
                    bursts: [Burst { time: 0.25, count: 2, dur| }],
                    position: Point3D.new(0, 0, 0), color: #fff, size: 1, lifetime: 2,
                }];
            }
        }
    "#;
    let items = complete_at(editable);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "duration" && item["detail"] == "float"),
        "{items:?}"
    );
    let source = editable
        .replace("count: int", "count: bool")
        .replace("count: 2, dur|", "count: true, duration: 0.25");
    let result = analysis::analyze(URI, &source, None);
    assert!(result.diagnostics.values().flatten().any(|issue| {
        issue["message"]
            .as_str()
            .is_some_and(|message| message.contains("bursts requires a int field named `count`"))
    }));
}

#[test]
fn initializers_format_and_formulas_report_read_only_writes() {
    let source = r#"export component Demo inherits Window {
    property <string> draft: "A";
    out property <string> title-text <- root.draft;
    callback rename();
    rename => { root.draft = "B"; }
}"#;
    let report = analysis::analyze(URI, source, None);
    assert!(report.diagnostics.get(URI).is_none_or(Vec::is_empty));
    let invalid = source.replace("root.draft = ", "root.title-text = ");
    let report = analysis::analyze(URI, &invalid, None);
    let diagnostic = &report.diagnostics[URI][0];
    assert_eq!(diagnostic["code"], "semantic");
    assert!(
        diagnostic["message"]
            .as_str()
            .unwrap()
            .contains("read-only")
    );

    let unformatted = source.replace("title-text <- root.draft", "title-text< -root.draft");
    let edits = formatting::edits(&unformatted, &json!({}));
    let formatted = edits[0]["newText"].as_str().unwrap();
    assert!(formatted.contains("title-text <- root.draft;"));
    assert!(
        complete_at("component Demo inherits Window { property <int> count <- ro| }")
            .iter()
            .any(|item| item["label"] == "root")
    );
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
fn formatting_supports_view_blocks_and_inline_callbacks() {
    let source = r#"export component App inherits Window{
callback rename(name:string)=>{let label:string=name;root.title=label;}
if true { Text{text <- if false {"a"} else {"b"};} } else {for item[i] in 2 {Text{text <- i+" "+item;}}}
}"#;
    let edits = formatting::edits(source, &json!({}));
    let formatted = edits[0]["newText"]
        .as_str()
        .unwrap_or_else(|| panic!("{edits}"));
    for expected in [
        "callback rename(name: string) => {\n        let label: string = name;",
        "if true {\n        Text {",
        "text <- if false {\n                \"a\"\n            } else {",
        "} else {\n        for item[i] in 2 {",
    ] {
        assert!(formatted.contains(expected), "{formatted}");
    }
    assert_eq!(formatting::edits(formatted, &json!({})), json!([]));
}

#[test]
fn layout_anchors_complete_and_diagnose_invalid_references() {
    for (marker, label, detail) in [
        ("anch|", "anchor-left", "string"),
        ("anch|", "anchor-margin", "length"),
        ("anchor-left-m|", "anchor-left-margin", "length"),
        ("anchor-right-m|", "anchor-right-margin", "length"),
        ("anchor-top-m|", "anchor-top-margin", "length"),
        ("anchor-bottom-m|", "anchor-bottom-margin", "length"),
        ("anchor-left: pane.|", "right", "anchor line"),
        ("anchor-top: |", "parent", "layout parent"),
        ("anchor-center-in: |", "pane", "anchor target"),
    ] {
        let source = format!(
            "component App inherits Window {{ pane := Rectangle {{}} Rectangle {{ {marker} }} }}"
        );
        assert!(
            complete_at(&source)
                .iter()
                .any(|item| item["label"] == label && item["detail"] == detail),
            "{source}"
        );
    }
    let source = "component App inherits Window { pane := Rectangle {} Rectangle { anchor-left: pane.right; anchor-bottom: parent.bottom; } }";
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let margins = "component App inherits Window { Rectangle { anchor-fill: parent; anchor-left-margin: 0px; anchor-right-margin: -2px; } }";
    assert!(analysis::analyze(URI, margins, None).diagnostics.is_empty());
    let invalid_margin = margins.replace("0px", "\"wide\"");
    assert!(
        !analysis::analyze(URI, &invalid_margin, None)
            .diagnostics
            .is_empty()
    );
    let invalid = source.replace("pane.right", "pane.bottom");
    assert!(
        analysis::analyze(URI, &invalid, None).diagnostics[URI][0]["message"]
            .as_str()
            .unwrap()
            .contains("same axis")
    );
    let managed =
        "component App inherits Window { VerticalLayout { Button { anchor-fill: parent; } } }";
    assert!(
        analysis::analyze(URI, managed, None).diagnostics[URI][0]["message"]
            .as_str()
            .unwrap()
            .contains("absolute placement slot")
    );
    assert!(
        !complete_at("component App inherits Window { VerticalLayout { Button { anch| } } }")
            .iter()
            .any(|item| item["label"] == "anchor-fill")
    );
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
fn mesh_preload_completes_for_window_and_viewport_only() {
    for source in [
        "component App inherits Window { preload-me| }",
        "component App inherits ApplicationWindow { preload-me| }",
        "component App inherits Window { SceneView3D { preload-me| } }",
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| { item["label"] == "preload-meshes" && item["detail"] == "[string]" })
        );
    }
    assert!(
        complete_at("component App inherits Window { Rectangle { preload-me| } }")
            .iter()
            .all(|item| item["label"] != "preload-meshes")
    );
    let source = r#"component App inherits Window {
        in-out property <[string]> meshes: ["primitive:box"];
        preload-meshes <- root.meshes;
        out property <bool> ready <- root.preload-ready;
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let invalid = source.replace("preload-meshes <- root.meshes", "preload-meshes: [3]");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn texture_preload_completes_on_viewports_and_window_roots() {
    for source in [
        "component App inherits Window { preload-t| }",
        "component App inherits ApplicationWindow { preload-t| }",
        "component App inherits Window { SceneView3D { preload-t| } }",
    ] {
        let items = complete_at(source);
        assert!(
            items.iter().any(|item| item["label"] == "preload-textures"),
            "{items:?}"
        );
    }
    assert!(
        !complete_at("component App inherits Window { Rectangle { preload-t| } }")
            .iter()
            .any(|item| item["label"] == "preload-textures")
    );
    let source = r#"
        struct Texture { volume-data: texturedata3d }
        component App inherits Window {
            property <[Texture]> textures: [];
            preload-textures <- root.textures;
        }
    "#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let invalid = source.replace("volume-data: texturedata3d", "volume-data: color");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|item| {
        item["message"]
            .as_str()
            .is_some_and(|msg| msg.contains("volume-data") && msg.contains("texturedata3d"))
    }));
}

#[test]
fn scene_distance_fade_completes_as_a_float() {
    let items = complete_at("component App inherits Window { SceneView3D { lod-fade-d| } }");
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "lod-fade-distance" && item["detail"] == "float")
    );
    let valid = "component App inherits Window { SceneView3D { lod-fade-distance: 2; } }";
    assert!(analysis::analyze(URI, valid, None).diagnostics.is_empty());
    assert!(
        !analysis::analyze(URI, &valid.replace("2;", "2px;"), None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn scene_fragments_node_references_and_window_preload_complete() {
    let functions = complete_at(
        "component App inherits Window { property <scenemodel3d> scene <- Scene3D.|; }",
    );
    for name in [
        "node-reference",
        "resolve-node",
        "fragment",
        "mount",
        "attach",
        "repeat",
    ] {
        assert!(functions.iter().any(|item| item["label"] == name), "{name}");
    }
    let methods = complete_at(
        "component App inherits Window { view := SceneView3D {} out property <string> ref <- view.pick-n|; }",
    );
    assert!(methods.iter().any(|item| item["label"] == "pick-node"));
    let hover = request_at(
        "textDocument/hover",
        URI,
        "component App inherits Window { view := SceneView3D {} out property <string> ref <- view.pick-n|ode(Point2D.new(0px, 0px)); }",
        None,
    );
    let documentation = hover["contents"].to_string();
    assert!(
        documentation.contains("target later hit queries"),
        "{hover:?}"
    );
    assert!(
        documentation.contains("select models in a capture"),
        "{hover:?}"
    );
    let properties = complete_at("component App inherits Window { preloa| }");
    assert!(
        properties
            .iter()
            .any(|item| item["label"] == "preload-model" && item["detail"] == "scenemodel3d"),
    );
    let source =
        "component App inherits Window { out property <bool> ready <- root.preload-ready; }";
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
}

#[test]
fn custom_item_and_baseline_are_available_to_declarative_controls() {
    let source = r#"component App inherits Window {
        label := Label { text: "level"; }
        meter := CustomItem {
            implementation: "level-meter";
            anchor-baseline: label.baseline;
            pointer-event(event) => { let local = event.x; }
            key-pressed(event) => { EventResult.reject }
        }
        out property <length> baseline <- meter.baseline-offset;
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let members = complete_at("component App inherits Window { CustomItem { implem| } }");
    assert!(
        members
            .iter()
            .any(|item| item["label"] == "implementation" && item["detail"] == "string")
    );
    let anchors = complete_at(
        "component App inherits Window { label := Label {} CustomItem { anchor-baseline: label.base|; } }",
    );
    assert!(anchors.iter().any(|item| item["label"] == "baseline"));
}

#[test]
fn spatial_transform_animations_complete_and_validate_typed_properties() {
    let source = r#"export component App inherits Window {
        SceneView3D { Model3D {
            position: Point3D.new(0, 0, 0);
            orientation: Quaternion3D.identity();
            scale: Vector3D.new(1, 1, 1);
            animate position, orientation, scale { duration: 200ms; }
        } }
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let state = source.replace(
        "animate position, orientation, scale { duration: 200ms; }",
        "states [turn when true: { orientation: Quaternion3D.from-axis-angle(Vector3D.new(0, 1, 0), 90); in-out { animate orientation { duration: 200ms; } } }]",
    );
    assert!(analysis::analyze(URI, &state, None).diagnostics.is_empty());
    let incomplete = source.replace("position, orientation, scale { duration: 200ms; }", "|");
    let items = complete_at(&incomplete);
    for (name, detail) in [
        ("position", "point3d"),
        ("orientation", "quaternion3d"),
        ("scale", "vector3d"),
    ] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == detail),
            "{name}: {items:?}"
        );
    }
    assert!(!items.iter().any(|item| item["label"] == "world-position"));
}

#[test]
fn scene_mount_completions_share_group_properties_for_loaders_and_repeaters() {
    for (kind, body) in [
        ("Loader3D", "Tile {}"),
        ("Repeater3D", "for row in [1]: Tile {}"),
        ("MeshLoader3D", "source: \"tile.gltf\";"),
    ] {
        let source = format!(
            r#"
            component Tile inherits SceneView3D {{ Model3D {{ mesh: "primitive:box"; }} }}
            export component Demo inherits Window {{
                group := {kind} {{ {body} PROPERTY }}
                SceneView3D {{ model <- group.scene-model; }}
            }}
        "#
        );
        for (name, typed, ty, value) in [
            ("position", "pos", "point3d", "Point3D.new(1, 2, 3)"),
            (
                "orientation",
                "orie",
                "quaternion3d",
                "Quaternion3D.identity()",
            ),
            ("scale", "scal", "vector3d", "Vector3D.new(2, 2, 1)"),
            ("pivot", "piv", "point3d", "Point3D.new(0, 0, 0)"),
            ("opacity", "opac", "float", "0.5"),
            ("visible", "visi", "bool", "false"),
        ] {
            let snippet = source.replace("PROPERTY", &format!("{typed}|"));
            assert!(
                complete_at(&snippet)
                    .iter()
                    .any(|item| { item["label"] == name && item["detail"] == ty }),
                "{kind}.{name}"
            );
            let reference = source.replace("PROPERTY", "").replace(
                "SceneView3D { model <- group.scene-model; }",
                &format!("out property <{ty}> reading <- group.{typed}|;"),
            );
            assert!(
                complete_at(&reference)
                    .iter()
                    .any(|item| item["label"] == name && item["detail"] == ty),
                "{kind}.{name} reference"
            );
            let full = source.replace("PROPERTY", &format!("{name}: {value};"));
            assert!(
                analysis::analyze(URI, &full, None).diagnostics.is_empty(),
                "{full}"
            );
        }
        let invalid = source.replace("PROPERTY", "opacity: false;");
        assert!(
            !analysis::analyze(URI, &invalid, None)
                .diagnostics
                .is_empty()
        );
        let animation = source.replace("PROPERTY", "animate opac|");
        assert!(
            !complete_at(&animation)
                .iter()
                .any(|item| item["label"] == "opacity")
        );
    }
    let outputs = complete_at(
        "component Demo inherits Window { asset-loader := MeshLoader3D {} out property <bounds3d> b <- asset-loader.world-bou|; }",
    );
    assert!(
        outputs.iter().any(|item| {
            item["label"] == "world-bounds" && item["detail"] == "read-only bounds3d"
        })
    );
}

#[test]
fn spatial_attachment_opacity_is_available_in_properties_and_state_timings() {
    let source = r#"export component App inherits Window {
        SceneView3D { Node3D {
            opacity: 1;
            states [hidden when true: {
                opacity: 0;
                in-out { animate opacity { duration: 200ms; } }
            }]
            Item2D { width: 20px; height: 20px; opacity: 0.8; }
        } }
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    for input in [
        source.replace("opacity: 1;", "opac|"),
        source.replace("animate opacity { duration: 200ms; }", "animate opac|"),
    ] {
        assert!(
            complete_at(&input)
                .iter()
                .any(|item| { item["label"] == "opacity" && item["detail"] == "float" }),
            "{input}"
        );
    }
}

#[test]
fn camera_lens_properties_complete_and_diagnose_state_animations() {
    let source = r#"export component App inherits Window {
        SceneView3D { Camera3D {
            camera-kind: "orthographic";
            orthographic-width: 3;
            states [wide when true: {
                orthographic-width: 6;
                in-out { animate orthographic-width { duration: 200ms; } }
            }]
        } }
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let invalid = source.replace("orthographic-width: 6", "orthographic-width: false");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
    let items = complete_at(&source.replace(
        "animate orthographic-width { duration: 200ms; }",
        "animate orthographic-w|",
    ));
    assert!(
        items
            .iter()
            .any(|item| { item["label"] == "orthographic-width" && item["detail"] == "float" }),
        "{items:?}"
    );
    let clip_normal = source
        .replace(
            "orthographic-width: 3",
            "camera-clip-normal: Vector3D.new(0, 0, -1)",
        )
        .replace(
            "orthographic-width: 6",
            "camera-clip-normal: Vector3D.new(0.3, 0, -1)",
        )
        .replace("animate orthographic-width", "animate camera-clip-normal");
    assert!(
        analysis::analyze(URI, &clip_normal, None)
            .diagnostics
            .is_empty()
    );
    let items = complete_at(&clip_normal.replace(
        "animate camera-clip-normal { duration: 200ms; }",
        "animate camera-clip-n|",
    ));
    assert!(
        items
            .iter()
            .any(|item| { item["label"] == "camera-clip-normal" && item["detail"] == "vector3d" }),
        "{items:?}"
    );
}

#[test]
fn spatial_nodes_complete_children_and_typed_properties() {
    for (body, label, detail) in [
        ("Nod|", "Node3D", ""),
        ("Node3D { Cam| }", "Camera3D", ""),
        ("Node3D { pos| }", "position", "point3d"),
        (
            "Camera3D { orthographic-| }",
            "orthographic-height",
            "float",
        ),
        ("Item2D { units-| }", "units-per-pixel", "float"),
        ("Item2D { controller-| }", "controller-input", "bool"),
        ("Item2D { picka| }", "pickable", "bool"),
    ] {
        let source = format!("component App inherits Window {{ SceneView3D {{ {body} }} }}");
        let items = complete_at(&source);
        assert!(
            items.iter().any(|item| {
                item["label"] == label && (detail.is_empty() || item["detail"] == detail)
            }),
            "{body}: {items:?}"
        );
    }
}

#[test]
fn spatial_repeat_templates_complete_and_resolve_row_variables() {
    let source = r#"component App inherits SceneView3D {
        Node3D {
            for tile in 4 : Model3D {
                mesh: "primitive:box";
                position <- Point3D.new(tile, 0, 0);
            }
        }
    }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(
        request_at(
            "textDocument/definition",
            URI,
            &source.replace("Point3D.new(tile", "Point3D.new(ti|le"),
            None,
        ),
        location_at(URI, &source.replace("for tile", "for |tile"), "tile"),
    );
    let items = complete_at(&source.replace("position <-", "po| <-"));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "position" && item["detail"] == "point3d"),
        "{items:?}"
    );
}

#[test]
fn item2d_billboard_completes_properties_and_values() {
    let items = complete_at("component App inherits SceneView3D { Item2D { | } }");
    for (name, ty) in [("billboard-mode", "string"), ("panel-origin", "point2d")] {
        assert!(
            items
                .iter()
                .any(|item| item["label"] == name && item["detail"] == ty),
            "{name}: {items:?}"
        );
    }
    for (source, value) in [
        (
            r#"component App inherits SceneView3D { Item2D { billboard-mode: "scre|en-aligned"; } }"#,
            "screen-aligned",
        ),
        (
            r#"component App inherits SceneView3D { Item2D { billboard-mode <- "upr|"#,
            "upright",
        ),
        (
            r#"component App inherits SceneView3D { Item2D { billboard-mode: "screen-pi|"; } }"#,
            "screen-pixels",
        ),
        (
            r#"component App inherits SceneView3D { Item2D { billboard-mode: "screen-pixels-cl|"; } }"#,
            "screen-pixels-clamped",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items
                .iter()
                .any(|item| item["textEdit"]["newText"] == value),
            "{items:?}"
        );
    }
    let source = r#"component App inherits SceneView3D {
        Item2D {
            billboard-mode: "screen-pixels-clamped";
            panel-origin: Point2D.new(20px, 10px);
            pickable: false;
        }
    }"#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
}

#[test]
fn mounted_spatial_controls_keep_scene_and_widget_completion() {
    for (body, label, detail) in [
        ("ControlPanel|", "ControlPanel", ""),
        ("Node3D { scene-| }", "scene-model", "scenemodel3d"),
        ("Item2D { units-| }", "units-per-pixel", "float"),
        ("Item2D { Button { click| } }", "clicked", ""),
    ] {
        let source = if label == "ControlPanel" {
            format!(
                "component ControlPanel inherits SceneView3D {{ Item2D {{}} }} component Demo inherits Window {{ Loader3D {{ {body} }} }}"
            )
        } else {
            format!("component ControlPanel inherits SceneView3D {{ {body} }}")
        };
        let items = complete_at(&source);
        assert!(
            items.iter().any(|item| {
                item["label"] == label && (detail.is_empty() || item["detail"] == detail)
            }),
            "{source}: {items:?}"
        );
    }
}

#[test]
fn spatial_source_targets_nested_literal_transform_components() {
    let source = r#"
      component Demo inherits Window {
        view := SceneView3D {
          rig := Node3D {
            position: Point3D.new(0, 0, 2);
            object := Model3D {
              position: Point3D.new(-1.5, root.y, 2);
              orientation: Quaternion3D.from-euler(Vector3D.new(0, 10, 0));
              scale: Vector3D.new(1, 2, 3);
              mesh: @mesh-url("car.glb");
            }
          }
        }
      }
    "#;
    let result = completion::scene_object_source(source, "Demo", Some("view"), "rig/object")
        .expect("declarative model");
    let fields = result["fields"].as_array().unwrap();
    let field = |name| fields.iter().find(|field| field["name"] == name);
    assert_eq!(field("x").unwrap()["literal"], "-1.5");
    assert!(field("y").is_none());
    assert_eq!(field("yaw").unwrap()["value"], 10.0);
    assert_eq!(field("scale-z").unwrap()["value"], 3.0);
    assert_eq!(result["asset"]["path"], "car.glb");
    assert!(completion::scene_object_source(source, "Demo", Some("view"), "rig").is_some());
    assert!(completion::scene_object_source(source, "Demo", Some("view"), "object").is_none());
}

#[test]
fn model_numeric_query_completions_include_parameter_types() {
    for (prefix, name, result) in [
        ("min-f", "min-field", "float"),
        ("max-f", "max-field", "float"),
        ("nearest-i", "nearest-index", "int"),
        ("index-o", "index-of", "int"),
    ] {
        let source = format!(
            "component App inherits Window {{ out property <{result}> value <- Model.{prefix}|"
        );
        let items = complete_at(&source);
        let item = items
            .iter()
            .find(|item| item["label"] == name)
            .unwrap_or_else(|| panic!("missing {name} in {items:?}"));
        assert!(item["detail"].as_str().unwrap().contains("field: string"));
    }
}

#[test]
fn standard_table_completes_model_columns_and_the_field_lookup() {
    let items =
        complete_at("component Report inherits Window { StandardTableView { columns-m| } }");
    assert!(items.iter().any(|item| item["label"] == "columns-model"));
    let items = complete_at(
        "component Report inherits Window { report := StandardTableView {} out property <int> column <- report.column-index-f|; }",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "column-index-for-field")
    );
}

#[test]
fn imported_scene_node_source_requires_exact_authored_location() {
    let source = r#"export component Panel inherits Rectangle {
    view := SceneView3D {
        object := Model3D {
            mesh: @mesh-url("relative.glb");
            position: Point3D.new(1, 2, 3);
            orientation <- Quaternion3D.from-euler(Vector3D.new(0, root.turn, 0));
        }
    }
}"#;
    let found = completion::scene_object_source_at(source, 3, 9, "group/object")
        .expect("matching imported declaration");
    assert_eq!(found["asset"]["path"], "relative.glb");
    assert_eq!(found["bindings"], serde_json::json!(["orientation"]));
    let fields = found["fields"].as_array().expect("editable fields");
    assert!(
        fields
            .iter()
            .any(|field| field["name"] == "x" && field["value"] == 1.0)
    );
    assert!(!fields.iter().any(|field| field["name"] == "yaw"));
    for (line, column, name) in [(3, 10, "object"), (4, 13, "object"), (3, 9, "other")] {
        assert!(completion::scene_object_source_at(source, line, column, name).is_none());
    }
}

#[test]
fn declared_model3d_and_shared_view_environment_complete() {
    for (source, expected) in [
        (
            "component App inherits Window { SceneView3D { Model3D { geome| } } }",
            "geometry",
        ),
        (
            "component App inherits Window { SceneView3D { Model3D { instance-tab| } } }",
            "instance-table",
        ),
        (
            "component App inherits Window { SceneView3D { Model3D { animation-tim| } } }",
            "animation-time",
        ),
        (
            "component App inherits Window { SceneView3D { Model3D { morph-weig| } } }",
            "morph-weights",
        ),
        (
            "component App inherits Window { SceneView3D { environment-sett| } }",
            "environment-settings",
        ),
    ] {
        assert!(
            complete_at(source)
                .iter()
                .any(|item| item["label"] == expected),
            "missing {expected}"
        );
    }
}

#[test]
fn spatial_physics_completes_parented_items_and_typed_bindings() {
    for (body, label, detail) in [
        ("SceneView3D { Rig| }", "RigidBody3D", ""),
        ("SceneView3D { tether := Phys| }", "PhysicsJoint3D", ""),
        (
            "SceneView3D { RigidBody3D { Coll| } }",
            "CollisionShape3D",
            "",
        ),
        (
            "SceneView3D { RigidBody3D { restitu| } }",
            "restitution",
            "float",
        ),
        (
            "SceneView3D { RigidBody3D { gravity-e| } }",
            "gravity-enabled",
            "bool",
        ),
        (
            "SceneView3D { RigidBody3D { gravity-s| } }",
            "gravity-scale",
            "float",
        ),
        (
            "SceneView3D { RigidBody3D { linear-d| } }",
            "linear-damping",
            "float",
        ),
        (
            "SceneView3D { RigidBody3D { angular-d| } }",
            "angular-damping",
            "float",
        ),
        (
            "SceneView3D { RigidBody3D { linear-a| } }",
            "linear-axis-lock",
            "int",
        ),
        (
            "SceneView3D { RigidBody3D { angular-a| } }",
            "angular-axis-lock",
            "int",
        ),
        (
            "SceneView3D { PhysicsJoint3D { first-an| } }",
            "first-anchor",
            "point3d",
        ),
        (
            r#"SceneView3D { RigidBody3D { CollisionShape3D { shape: "sphere|"; } } }"#,
            "sphere",
            "",
        ),
    ] {
        let source = format!("component App inherits Window {{ {body} }}");
        let items = complete_at(&source);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == label
                    && (detail.is_empty() || item["detail"] == detail)),
            "{body}: {items:?}"
        );
    }
    let items = complete_at(
        r#"
        component App inherits Window {
            SceneView3D {
                anchor := RigidBody3D {}
                PhysicsJoint3D { first: "an|"; }
            }
            SceneView3D { another-view := RigidBody3D {} }
        }
    "#,
    );
    assert!(items.iter().any(|item| item["label"] == "anchor"));
    assert!(!items.iter().any(|item| item["label"] == "another-view"));
    let items = complete_at("component App inherits Window { Coll| }");
    assert!(!items.iter().any(|item| item["label"] == "CollisionShape3D"));
    let valid = "component App inherits Window { SceneView3D { RigidBody3D { gravity-enabled: false; gravity-scale: -0.5; linear-axis-lock: 3; angular-axis-lock: 2; linear-damping: 4; angular-damping: 0.5; CollisionShape3D {} } } }";
    assert!(analysis::analyze(URI, valid, None).diagnostics.is_empty());
    let invalid = valid.replace("linear-axis-lock: 3", "linear-axis-lock: false");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn authored_rigid_body_mass_modes_complete_and_validate_inertia_columns() {
    let source = r#"
        struct BodyInertia { column-x: vector3d, column-y: vector3d, column-z: vector3d }
        component App inherits Window {
            SceneView3D { RigidBody3D {
                mass-mode: "inertia-matrix";
                inertia-matrix: BodyInertia {
                    column-x: Vector3D.new(2, 0, 0),
                    column-y: Vector3D.new(0, 3, 0),
                    column-z: Vector3D.new(0, 0, 4),
                };
                CollisionShape3D {}
            } }
        }
    "#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let mode_items =
        complete_at(&source.replace("mass-mode: \"inertia-matrix\"", "mass-mode: \"inertia-|\""));
    for mode in ["inertia-matrix", "inertia-tensor"] {
        assert!(mode_items.iter().any(|item| item["label"] == mode));
    }
    let field_items =
        complete_at(&source.replace("mass-mode: \"inertia-matrix\";", "center-of-mass-or|"));
    assert!(field_items.iter().any(|item| {
        item["label"] == "center-of-mass-orientation" && item["detail"] == "quaternion3d"
    }));
    let invalid = source
        .replace("column-z: vector3d", "column-z: float")
        .replace("column-z: Vector3D.new(0, 0, 4)", "column-z: 4");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|item| {
        item["message"].as_str().is_some_and(|message| {
            message.contains("inertia-matrix") && message.contains("column-z")
        })
    }));
    let invalid = source.replace("mass-mode: \"inertia-matrix\"", "mass-mode: \"unknown\"");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn authored_physics_body_settings_complete_and_validate_materials() {
    for (body, prefix, property, ty) in [
        ("RigidBody3D", "physics-ma", "physics-material", ""),
        ("RigidBody3D", "filter-ig", "filter-ignore-groups", "int"),
        ("Trigger3D", "filter-gr", "filter-group", "int"),
        (
            "CharacterController3D",
            "simulation-en",
            "simulation-enabled",
            "bool",
        ),
    ] {
        let source =
            format!("component App inherits Window {{ SceneView3D {{ {body} {{ {prefix}| }} }} }}");
        let items = complete_at(&source);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == property && (ty.is_empty() || item["detail"] == ty)),
            "{items:?}"
        );
    }
    let source = r#"
        struct Surface { dynamic-friction: float }
        component App inherits Window { SceneView3D {
            RigidBody3D { filter-group: 1; physics-material: Surface { dynamic-friction: 0.4 }; CollisionShape3D {} }
            Trigger3D { filter-ignore-groups: 2; simulation-enabled: false; CollisionShape3D {} }
            CharacterController3D { physics-material: Surface { dynamic-friction: 0.5 }; }
        } }
    "#;
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let invalid = source
        .replace("dynamic-friction: float", "dynamic-friction: bool")
        .replace("dynamic-friction: 0.4", "dynamic-friction: true")
        .replace("dynamic-friction: 0.5", "dynamic-friction: true");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(diagnostics.values().flatten().any(|item| {
        item["message"].as_str().is_some_and(|message| {
            message.contains("physics-material") && message.contains("dynamic-friction")
        })
    }));
}

#[test]
fn loader3d_accepts_and_completes_a_scene_view_component() {
    let source = r#"
        component Mechanism inherits SceneView3D {
            RigidBody3D { CollisionShape3D {} }
        }
        export component App inherits Window {
            mechanism := Loader3D { Mechanism {} }
            SceneView3D { model <- mechanism.scene-model; }
        }
    "#;
    let report = analysis::analyze(URI, source, None);
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);

    let partial = source.replace("Mechanism {}", "Mec|");
    let items = complete_at(&partial);
    assert!(items.iter().any(|item| item["label"] == "Mechanism"));
}

#[test]
fn spatial_particle_members_complete_properties_and_local_follow_targets() {
    for (body, label, detail) in [
        ("ParticleSys|", "ParticleSystem3D", ""),
        (
            "ParticleSystem3D { ParticleEmit| }",
            "ParticleEmitter3D",
            "",
        ),
        (
            "ParticleSystem3D { ParticleAff| }",
            "ParticleAffector3D",
            "",
        ),
        ("ParticleSystem3D { ti| }", "time", "float"),
        (
            "ParticleSystem3D { ParticleEmitter3D { velocity-sp| } }",
            "velocity-spread",
            "vector3d",
        ),
        (
            r#"ParticleSystem3D { ParticleAffector3D { affector-kind: "grav|" } }"#,
            "gravity",
            "",
        ),
    ] {
        let source = format!("component App inherits Window {{ SceneView3D {{ {body} }} }}");
        let items = complete_at(&source);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == label
                    && (detail.is_empty() || item["detail"] == detail)),
            "{body}: {items:?}"
        );
    }
    let source = r#"
       component Demo inherits Window {
           SceneView3D {
               ParticleSystem3D {
                   plasma := ParticleEmitter3D { rate: 8; }
                   trail := ParticleEmitter3D { follow-emitter <- "pla|sma"; }
               }
               ParticleSystem3D { plasma-other := ParticleEmitter3D { rate: 8; } }
           }
       }
    "#;
    let items = complete_at(source);
    assert!(items.iter().any(|item| item["label"] == "plasma"));
    assert!(!items.iter().any(|item| item["label"] == "plasma-other"));
    let destination = location_at(
        URI,
        &source.replace('|', "").replace("plasma :=", "|plasma :="),
        "plasma",
    );
    let definition = request_at("textDocument/definition", URI, source, None);
    assert_eq!(definition, destination);
}

#[test]
fn character_controls_and_kinematic_targets_complete_with_spatial_types() {
    for (body, label, ty) in [
        ("CharacterCon|", "CharacterController3D", ""),
        ("CharacterController3D { move| }", "movement", "vector3d"),
        (
            "CharacterController3D { segment-| }",
            "segment-height",
            "float",
        ),
        (
            "CharacterController3D { mid-air-| }",
            "mid-air-control",
            "bool",
        ),
        (
            "CharacterController3D { inherit-platform-| }",
            "inherit-platform-velocity",
            "bool",
        ),
        (
            "CharacterController3D { wall-slide-sp| }",
            "wall-slide-speed",
            "float",
        ),
        (
            "CharacterController3D { wall-jump-lock| }",
            "wall-jump-lock-seconds",
            "float",
        ),
        ("RigidBody3D { target-pos| }", "target-position", "point3d"),
        (
            "RigidBody3D { target-orien| }",
            "target-orientation",
            "quaternion3d",
        ),
        ("RigidBody3D { target-piv| }", "target-pivot", "vector3d"),
        ("RigidBody3D { is-kin| }", "is-kinematic", "bool"),
    ] {
        let source = format!("component App inherits Window {{ SceneView3D {{ {body} }} }}");
        let items = complete_at(&source);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == label && (ty.is_empty() || item["detail"] == ty)),
            "{body}: {items:?}"
        );
    }
    let invalid = "export component App inherits Window { CharacterController3D {} }";
    let report = analysis::analyze(URI, invalid, None);
    assert!(
        report.diagnostics[URI][0]["message"]
            .as_str()
            .is_some_and(|message| message.contains("3D nodes require")
                || message.contains("direct SceneView3D"))
    );
    let valid = "component App inherits Window { SceneView3D { RigidBody3D { is-kinematic: true; target-pivot: Vector3D.new(1, 0, 0); CollisionShape3D {} } } }";
    assert!(analysis::analyze(URI, valid, None).diagnostics.is_empty());
    let bad_pivot = valid.replace("Vector3D.new(1, 0, 0)", "Point3D.new(1, 0, 0)");
    assert!(
        !analysis::analyze(URI, &bad_pivot, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn platform_velocity_inheritance_completes_in_physics_callbacks() {
    let source = "component Demo inherits Window { callback enable() => { Physics3D.set-character-inherit-plat|";
    let items = complete_at(source);
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "set-character-inherit-platform-velocity"),
        "{items:?}"
    );
    let source = "component Demo inherits Window { callback enable() => { Physics3D.set-character-inherit-platform-velocity(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-character-inherit-platform-velocity(world: physicsworld3d, body: int, enabled: bool) -> bool"
    );
}

#[test]
fn character_wall_options_expose_typed_configuration_and_wall_normal() {
    let source = "component App inherits Window { callback configure() => { Physics3D.set-character-wall-options(";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(
        help["signatures"][0]["label"],
        "Physics3D.set-character-wall-options(world: physicsworld3d, body: int, slide-speed: float, jump-speed: float, lock-seconds: float) -> bool"
    );
    let items = complete_at(
        "component App inherits Window { property <vector3d> normal <- Physics3D.character-wall-nor|",
    );
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "character-wall-normal"),
        "{items:?}"
    );
}

#[test]
fn declarative_physics_reports_complete_with_typed_payloads() {
    for (prefix, label, detail) in [
        ("send-contact-re|", "send-contact-reports", "bool"),
        ("receive-trigger-re|", "receive-trigger-reports", "bool"),
        (
            "entered-trigger-bo|",
            "entered-trigger-body",
            "entered-trigger-body(body: int)",
        ),
        (
            "body-cont|",
            "body-contact",
            "body-contact(body: int, contacts: [physicscontact3d])",
        ),
        (
            "shape-hi|",
            "shape-hit",
            "shape-hit(body: int, position: point3d, impulse: vector3d, normal: vector3d)",
        ),
    ] {
        let source = format!(
            "component App inherits Window {{ SceneView3D {{ CharacterController3D {{ {prefix} }} }} }}"
        );
        let items = complete_at(&source);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == label && item["detail"] == detail),
            "{items:?}"
        );
    }
    let source = r#"
        component App inherits Window {
            out property <int> count: 0;
            SceneView3D { actor := RigidBody3D {
                receive-contact-reports: true;
                receive-trigger-reports: true;
                CollisionShape3D {}
                body-contact(body, points) => { root.count += Model.count(points); }
                entered-trigger-body(trigger) => { root.count += trigger; }
            } }
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let invalid = source.replace("body-contact(body, points)", "body-contact(body)");
    assert!(
        !analysis::analyze(URI, &invalid, None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn game_actions_complete_and_validate_the_focus_scope_contract() {
    let base = r#"struct KeyBinding { action: string, key: string }
        export component App inherits Window {
            out property <int> direction <- inputs.action-axis("west", "east");
            inputs := FocusScope {
                game-actions: [KeyBinding { action: "east", key: "ArrowRight" }];
                game-key-capture: true;
            }
        }"#;
    let diagnostics = analysis::analyze(URI, base, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let items = complete_at("component App inherits Window { FocusScope { game-act|");
    assert!(
        items.iter().any(|item| item["label"] == "game-actions"),
        "{items:?}"
    );
    let items = complete_at(
        "component App inherits Window { input := FocusScope {} out property <int> axis <- input.action-a|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "action-axis"),
        "{items:?}"
    );
    let signature = "component App inherits Window { input := FocusScope {} out property <int> axis <- input.action-axis(";
    let help = completion::signature_help(signature, (0, signature.len()), None);
    assert!(
        help["signatures"][0]["label"].as_str().is_some_and(
            |label| label.starts_with("action-axis(negative: string, positive: string)")
        ),
        "{help:?}"
    );
    for invalid in [
        base.replace("key: string", "key: bool")
            .replace("key: \"ArrowRight\"", "key: true"),
        base.replace("action-axis(\"west\", \"east\")", "action-axis(\"west\")"),
        base.replace("game-key-capture: true", "game-key-capture: 1"),
    ] {
        assert!(
            !analysis::analyze(URI, &invalid, None)
                .diagnostics
                .is_empty(),
            "{invalid}"
        );
    }
}

#[test]
fn gamepad_events_complete_on_windows_with_typed_parameters() {
    let items = complete_at("component App inherits Window { gamepad-ch|");
    let event = items
        .iter()
        .find(|item| item["label"] == "gamepad-changed")
        .unwrap();
    assert_eq!(
        event["detail"],
        "gamepad-changed(device: int, connected: bool, left-stick: vector3d, right-stick: vector3d, buttons: int, left-trigger: float, right-trigger: float)"
    );
    assert!(
        event["textEdit"]["newText"]
            .as_str()
            .is_some_and(|text| text.contains("left-stick") && text.contains("right-trigger"))
    );
    assert!(
        complete_at("component Panel inherits Rectangle { gamepad-ch|")
            .iter()
            .all(|item| item["label"] != "gamepad-changed")
    );
    let source = r#"export component App inherits Window {
        out property <float> x-axis: 0;
        gamepad-changed(device, connected, left, right, buttons, lt, rt) => {
            root.x-axis = connected ? left.x + rt : 0;
        }
    }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert!(
        !analysis::analyze(URI, &source.replace(", lt, rt", ""), None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn camera_2d_completes_viewport_properties_and_coordinate_queries() {
    for (source, label) in [
        (
            "component App inherits Window { eye := Camera2|",
            "Camera2D",
        ),
        (
            "component App inherits Window { Camera2D { limit-mi|",
            "limit-min",
        ),
        (
            "component App inherits Window { eye := Camera2D {} out property <point2d> pos <- eye.map-to-|",
            "map-to-world",
        ),
        (
            "component App inherits Window { eye := Camera2D {} out property <point2d> pos <- eye.screen-ce|",
            "screen-center",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"export component App inherits Window {
        out property <point2d> pos <- eye.map-to-world(eye.map-from-world(Point2D.new(1px, 2px)));
        out property <point2d> midpoint <- eye.screen-center;
        eye := Camera2D { width: 90px; height: 60px; center: Point2D.new(32px, 32px); zoom: 2; }
    }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for invalid in [
        source.replace(
            "map-from-world(Point2D.new(1px, 2px))",
            "map-from-world(42)",
        ),
        source.replace("zoom: 2", "zoom: true"),
        source.replace("zoom: 2", "screen-center: Point2D.new(0px, 0px)"),
    ] {
        assert!(
            !analysis::analyze(URI, &invalid, None)
                .diagnostics
                .is_empty(),
            "{invalid}"
        );
    }
}

#[test]
fn area_2d_completes_filters_and_typed_overlap_handlers() {
    for (source, label, detail) in [
        (
            "component App inherits Window { pickup := Are|",
            "Area2D",
            None,
        ),
        (
            "component App inherits Window { pickup := Area2D { collision-ma|",
            "collision-mask",
            Some("int"),
        ),
        (
            "component App inherits Window { pickup := Area2D { area-ent|",
            "area-entered",
            Some("area-entered(other: string, handle: int)"),
        ),
        (
            "component App inherits Window { pickup := Area2D { area-ex|",
            "area-exited",
            Some("area-exited(other: string, handle: int)"),
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == label
                    && detail.is_none_or(|value| item["detail"] == value)),
            "{source}: {items:?}"
        );
    }
    let source = r#"export component App inherits Window {
        out property <string> tag: "";
        out property <int> actor: 0;
        pickup := Area2D {
            width: 24px; height: 24px;
            collision-layer: 2; collision-mask: 1;
            area-entered(other, handle) => { root.tag = other; root.actor = handle; }
        }
    }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for invalid in [
        source.replace("area-entered(other, handle)", "area-entered(other)"),
        source.replace("collision-mask: 1", "collision-mask: false"),
        source.replace("Area2D", "Rectangle"),
    ] {
        assert!(
            !analysis::analyze(URI, &invalid, None)
                .diagnostics
                .is_empty(),
            "{invalid}"
        );
    }
}

#[test]
fn navigation3d_completes_and_checks_structural_records() {
    let completion = complete_at(
        "component App inherits Window { out property <[int]> route <- Navigation3D.find-pa|",
    );
    assert!(
        completion.iter().any(|item| item["label"] == "find-path"),
        "{completion:?}"
    );
    let source =
        "component App inherits Window { out property <[int]> route <- Navigation3D.find-path(";
    let help = completion::signature_help(source, (0, source.len()), None);
    let label = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(
        label.contains("points: [record]") && label.ends_with("[int]"),
        "{help:?}"
    );
    let projection = complete_at(
        "component App inherits Window { out property <int> node <- Navigation3D.nearest-re|",
    );
    assert!(
        projection
            .iter()
            .any(|item| item["label"] == "nearest-reachable"),
        "{projection:?}"
    );
    let source = "component App inherits Window { out property <int> node <- Navigation3D.nearest-reachable(";
    let help = completion::signature_help(source, (0, source.len()), None);
    let label = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(
        label.contains("target: point3d") && label.contains("max-distance: float"),
        "{help:?}"
    );
    let valid = r#"
        struct Vertex { position: point3d }
        struct Edge { from-node: int, to-node: int }
        export component App inherits Window {
            property <[Vertex]> points;
            property <[Edge]> links;
            out property <[int]> route <- Navigation3D.find-path(root.points, root.links, 0, 1);
            out property <int> nearest <- Navigation3D.nearest-reachable(root.points, root.links, 0, Point3D.new(0, 1, 2), 3);
        }
    "#;
    let diagnostics = analysis::analyze(URI, valid, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for invalid in [
        valid.replace("position: point3d", "position: point2d"),
        valid.replace("to-node: int", "to-node: string"),
        valid.replace("to-node: int", "to-node: int, two-way: string"),
        valid.replace("Point3D.new(0, 1, 2), 3", "Point2D.new(0px, 1px), 3"),
    ] {
        assert!(
            !analysis::analyze(URI, &invalid, None)
                .diagnostics
                .is_empty(),
            "{invalid}"
        );
    }
}

#[test]
fn tile_navigation_completes_with_typed_route_diagonals_and_costs() {
    let items = complete_at(
        "component App inherits Window { out property <[int]> route <- Tiles2D.find-pa|",
    );
    assert!(
        items.iter().any(|item| item["label"] == "find-path"),
        "{items:?}"
    );
    let source = "component App inherits Window { out property <[int]> route <- Tiles2D.find-path(";
    let help = completion::signature_help(source, (0, source.len()), None);
    let label = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(
        label.contains("diagonal?: bool")
            && label.contains("costs?: [int]")
            && label.ends_with("[int]"),
        "{help:?}"
    );
    let valid = r#"export component App inherits Window {
        in-out property <[int]> tiles: [0, 1, 0, 0];
        out property <int> cell <- Tiles2D.cell-index(root.tiles, 2, 16px, 16px, Point2D.new(8px, 8px));
        out property <[int]> route <- Tiles2D.find-path(root.tiles, 2, root.cell, 3, [1], true, [1, 1, 2, 1]);
    }"#;
    let diagnostics = analysis::analyze(URI, valid, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for invalid in [
        valid.replace("[1], true, [1, 1, 2, 1]", "[1], 1"),
        valid.replace("[1], true, [1, 1, 2, 1]", "true"),
        valid.replace("[1, 1, 2, 1]", "[\"sand\"]"),
        valid.replace("16px, 16px, Point2D.new", "16, 16px, Point2D.new"),
    ] {
        assert!(
            !analysis::analyze(URI, &invalid, None)
                .diagnostics
                .is_empty(),
            "{invalid}"
        );
    }
}

#[test]
fn tile_visibility_completes_imported_lights_fog_and_sensors() {
    let source =
        "component App inherits Window { out property <string> path <- Tiles2D.visibility-path(";
    let help = completion::signature_help(source, (0, source.len()), None);
    let label = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(
        label.contains("source: point2d")
            && label.contains("radius: length")
            && label.ends_with("string"),
        "{help:?}"
    );

    let root = workspace_fixture("tile-lighting");
    std::fs::write(
        root.join("tile_lighting.xr"),
        include_str!("../../xrack/ui/tile_lighting.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("tile_exploration.xr"),
        include_str!("../../xrack/ui/tile_exploration.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("tile_sight.xr"),
        include_str!("../../xrack/ui/tile_sight.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("canvas.xr"),
        include_str!("../../xrack/ui/canvas.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { TileLight2D as Lamp } from "tile_lighting.xr"; component App inherits Window { Lamp { radi| } }"#,
            "radius",
        ),
        (
            r#"import { TileLight2D as Lamp } from "tile_lighting.xr"; component App inherits Window { lamp := Lamp {} out property <string> path <- lamp.visibility-pa|; }"#,
            "visibility-path",
        ),
        (
            r#"import { TileFog2D as Fog } from "tile_exploration.xr"; component App inherits Window { Fog { remembered-col| } }"#,
            "remembered-color",
        ),
        (
            r#"import { TileExploration2D as Map } from "tile_exploration.xr"; component App inherits Window { explorer := Map {} out property <int> count <- explorer.explored-c|; }"#,
            "explored-count",
        ),
        (
            r#"import { TileSightSensor2D as Sensor } from "tile_sight.xr"; component App inherits Window { Sensor { field-of-v| } }"#,
            "field-of-view",
        ),
        (
            r#"import { TileSightSensor2D as Sensor } from "tile_sight.xr"; component App inherits Window { guard := Sensor {} out property <point2d> point <- guard.last-se|; }"#,
            "last-seen",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn character_air_jump_configuration_completes_spatial_controls_and_state() {
    for (source, label, detail) in [
        (
            "component Demo inherits SceneView3D { CharacterController3D { air-jum| } }",
            "air-jumps",
            "int",
        ),
        (
            "component Demo inherits SceneView3D { CharacterController3D { air-jump-sp| } }",
            "air-jump-speed",
            "float",
        ),
        (
            "component Demo inherits SceneView3D { pilot := CharacterController3D {} out property <int> left <- pilot.air-jumps-l|; }",
            "air-jumps-left",
            "read-only int",
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == label && item["detail"] == detail),
            "{source}: {items:?}"
        );
    }
    let source = "component App inherits Window { callback config() => { Physics3D.set-character-air-jumps(root.world, 1, ";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(hint["activeParameter"], 2);
    assert_eq!(
        hint["signatures"][0]["parameters"][2]["label"],
        "count: int"
    );
    let source =
        "component Demo inherits SceneView3D { CharacterController3D { air-jumps: 1.5; } }";
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|diagnostic| {
            diagnostic["message"]
                .as_str()
                .is_some_and(|message| message.contains("int") && message.contains("float"))
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn jump_release_completes_controls_and_shows_fixed_step_parameters() {
    let root = workspace_fixture("jump-release");
    for (name, library) in [
        ("game2d.xr", include_str!("../../xrack/ui/game2d.xr")),
        (
            "crowd_motion.xr",
            include_str!("../../xrack/ui/crowd_motion.xr"),
        ),
        (
            "animation_timeline.xr",
            include_str!("../../xrack/ui/animation_timeline.xr"),
        ),
    ] {
        std::fs::write(root.join(name), library).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let items = complete_in(
        r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { jump-cut-f| } }"#,
        Some(&workspace),
    );
    assert!(
        items
            .iter()
            .any(|item| { item["label"] == "jump-cut-factor" && item["detail"] == "float" }),
        "{items:?}"
    );
    let items = complete_in(
        r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { air-jump-sp| } }"#,
        Some(&workspace),
    );
    assert!(
        items
            .iter()
            .any(|item| { item["label"] == "air-jump-speed" && item["detail"] == "length" }),
        "{items:?}"
    );
    let source = r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { actor := Runner {} Button { clicked => { actor.step-input(0.1, 0, 0, true, "#;
    let hint = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(hint["activeParameter"], 4);
    assert_eq!(
        hint["signatures"][0]["parameters"][4]["label"],
        "jump-released: bool"
    );
    let source = "component App inherits Window { callback finish() => { Physics3D.release-character-jump(root.world, 1, ";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(hint["activeParameter"], 2);
    assert_eq!(
        hint["signatures"][0]["parameters"][2]["label"],
        "factor: float"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn grapples_complete_imported_controls_and_describe_joint_endpoints() {
    let root = workspace_fixture("grapple");
    std::fs::write(
        root.join("grapple.xr"),
        include_str!("../../xrack/ui/grapple.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label, detail) in [
        (
            r#"import { Grap| } from "grapple.xr"; component App inherits Window {}"#,
            "Grapple3D",
            "",
        ),
        (
            r#"import { Grapple2D as Winch } from "grapple.xr"; component App inherits Window { Winch { reel-| } }"#,
            "reel-speed",
            "length",
        ),
        (
            r#"import { Grapple3D as Winch } from "grapple.xr"; component App inherits Window { cable := Winch {} property <point3d> at <- cable.anchor-pos|; }"#,
            "anchor-position",
            "point3d",
        ),
        (
            "component App inherits Window { property <point3d> at <- Physics3D.joint-an|; }",
            "joint-anchor",
            "",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| {
                item["label"] == label && (detail.is_empty() || item["detail"] == detail)
            }),
            "{items:?}"
        );
    }
    let source = "component App inherits Window { property <point3d> x <- Physics3D.joint-anchor(root.world, 1, ";
    let hint = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(hint["activeParameter"], 2);
    assert_eq!(
        hint["signatures"][0]["parameters"][2]["label"],
        "endpoint: int"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn physics_portals_complete_aliases_mouths_and_warp_signatures() {
    let root = workspace_fixture("physics-portals");
    let module = include_str!("../../xrack/ui/physics_portal.xr");
    std::fs::write(root.join("physics_portal.xr"), module).unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { PhysicsPo| } from "physics_portal.xr"; component App inherits Window {}"#,
            "PhysicsPortal2D",
        ),
        (
            r#"import { CharacterPortal3D as Gate } from "physics_portal.xr"; component App inherits Window { Gate { segment-he| } }"#,
            "segment-height",
        ),
        (
            r#"import { PortalPassage2D as Passage } from "physics_portal.xr"; component App inherits Window { callback choose(p: Passage) -> point2d => { p.dest| } }"#,
            "destination",
        ),
        (
            r#"import { PhysicsPortal3D as Gate } from "physics_portal.xr"; component App inherits Window { Gate { aperture-m| } }"#,
            "aperture-margin",
        ),
        (
            r#"import { PortalMouth3D as Mouth } from "physics_portal.xr"; component App inherits Window { property <Mouth> gate: Mouth { orient| }; }"#,
            "orientation",
        ),
        (
            r#"import { PortalTransit as Transit } from "physics_portal.xr"; component App inherits Window { property <Transit> result: Transit::Rev|; }"#,
            "Reverse",
        ),
        (
            "component App inherits Window { callback start() => { Physics3D.warp-|; } }",
            "warp-body",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let module = analysis::analyze(URI, module, None);
    assert!(module.diagnostics.is_empty(), "{:?}", module.diagnostics);
    let source = r#"import { PhysicsPortal2D as Gate } from "physics_portal.xr"; component App inherits Window { gate := Gate {} callback run() => { gate.observe("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(help["signatures"][0]["label"], "observe() -> PortalTransit");
    let source = r#"import { CharacterPortal2D as Gate } from "physics_portal.xr"; component App inherits Window { gate := Gate {} callback run() => { gate.observe("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "observe(tick: int) -> PortalTransit"
    );
    let source = "component App inherits Window { callback run() => { Physics3D.warp-body(root.world, 1, Point3D.new(0,0,0), ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(help["activeParameter"], 3);
    assert_eq!(
        help["signatures"][0]["parameters"][3]["label"],
        "rotation-delta: quaternion3d"
    );
    assert_eq!(
        help["signatures"][0]["parameters"][4]["label"],
        "arrival?: point3d"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn force_fields_complete_through_aliases_and_diagnose_invalid_records() {
    let root = workspace_fixture("force-fields");
    let module = include_str!("../../xrack/ui/force_fields.xr");
    std::fs::write(root.join("force_fields.xr"), module).unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { ForceF| } from "force_fields.xr"; component App inherits Window {}"#,
            "ForceFields2D",
        ),
        (
            r#"import { ForceField3D as Field } from "force_fields.xr"; component App inherits Window { property <Field> zone: Field { replace-gr| }; }"#,
            "replace-gravity",
        ),
        (
            "component App inherits Window { callback start() => { Physics3D.set-force-f|; } }",
            "set-force-fields",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = r#"import { ForceFields2D as Fields } from "force_fields.xr"; component App inherits Window { fields := Fields {} callback start() => { fields.configure("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "configure(fields: [ForceField2D]) -> bool"
    );
    let source = "component App inherits Window { callback start() => { Physics3D.set-force-fields(root.world, ";
    let help = completion::signature_help(source, (0, source.len()), None);
    assert_eq!(help["activeParameter"], 1);
    assert_eq!(
        help["signatures"][0]["parameters"][1]["label"],
        "fields: [record]"
    );

    let module = analysis::analyze(URI, module, None);
    assert!(module.diagnostics.is_empty(), "{:?}", module.diagnostics);
    let invalid = r#"struct Field {
        center: point3d, size: vector3d, rotation: vector3d, radius: float, acceleration: vector3d,
        attraction: float, drag: float, group-mask: int, priority: int, replace-gravity: int
    }
    component App inherits Window {
        property <physicsworld3d> world;
        property <[Field]> fields;
        callback start() -> bool => { Physics3D.set-force-fields(root.world, root.fields) }
    }"#;
    let diagnostics = analysis::analyze(URI, invalid, None).diagnostics;
    assert!(
        diagnostics.values().flatten().any(|diagnostic| {
            diagnostic["message"].as_str().is_some_and(|message| {
                message.contains("replace-gravity") && message.contains("bool")
            })
        }),
        "{diagnostics:?}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn buoyancy_completes_component_properties_and_verifies_the_sample_schema() {
    let root = workspace_fixture("buoyancy");
    std::fs::write(
        root.join("buoyancy.xr"),
        include_str!("../../xrack/ui/buoyancy.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { Buoy| } from "buoyancy.xr"; component App inherits Window {}"#,
            "Buoyancy3D",
        ),
        (
            r#"import { Buoyancy2D as Pool } from "buoyancy.xr"; component App inherits Window { Pool { den| } }"#,
            "density",
        ),
        (
            r#"import { Buoyancy3D as Pool } from "buoyancy.xr"; component App inherits Window { pool := Pool {} property <float> ratio <- pool.sub|; }"#,
            "submerged",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let call = "Physics3D.apply-buoyancy(root.world, 1, Point3D.new(0,0,0), Vector3D.new(2,2,2), 1, 2, Vector3D.new(0,0,0), ";
    let source = format!("component App inherits Window {{ callback run() => {{ {call}");
    let hint = completion::signature_help(&source, (0, source.len()), None);
    assert_eq!(hint["activeParameter"], 7);
    assert_eq!(
        hint["signatures"][0]["parameters"][7]["label"],
        "samples: [record]"
    );
    let source = format!(
        "struct Sample {{ position: point3d, height: float, volume: float }}
         component App inherits Window {{ property <physicsworld3d> world; property <[Sample]> samples;
         callback run() -> float => {{ {call}root.samples) }} }}"
    );
    let valid = analysis::analyze(URI, &source, None).diagnostics;
    assert!(valid.is_empty(), "{valid:?}");
    let invalid = source.replace("volume: float", "volume: string");
    let diagnostics = analysis::analyze(URI, &invalid, None).diagnostics;
    assert!(
        diagnostics
            .values()
            .flatten()
            .any(|diagnostic| diagnostic["message"]
                .as_str()
                .is_some_and(|message| message.contains("volume") && message.contains("float"))),
        "{diagnostics:?}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn sight_exposure_requires_position_and_weight() {
    let source = r#"struct Sample { position: point3d, weight: float }
        component Probe inherits Window {
            property <physicsworld3d> world;
            property <[Sample]> samples;
            out property <float> exposure <- Physics3D.sight-exposure(root.world, Point3D.new(0,0,0),
                Vector3D.new(0,0,1), 90, 8, root.samples, 1, 0, 0);
        }"#;
    let valid = analysis::analyze(URI, source, None).diagnostics;
    assert!(valid.is_empty(), "{valid:?}");
    let invalid = source.replace("weight: float", "weight: string");
    let result = analysis::analyze(URI, &invalid, None);
    assert!(
        result
            .diagnostics
            .values()
            .flatten()
            .any(|item| item["message"]
                .as_str()
                .is_some_and(|message| message.contains("weight") && message.contains("float"))),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn tile_line_of_sight_signature_preserves_exact_endpoint_types() {
    let source =
        "component App inherits Window { out property <bool> visible <- Tiles2D.line-of-sight(";
    let help = completion::signature_help(source, (0, source.len()), None);
    let label = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(
        label.contains("source: point2d, target: point2d") && label.ends_with("bool"),
        "{help:?}"
    );
}
#[test]
fn tile_map_completes_grid_bindings_and_collision_queries() {
    for (source, label) in [
        (
            "component App inherits Window { board := TileMap|",
            "TileMap2D",
        ),
        (
            "component App inherits Window { TileMap2D { map-col|",
            "map-columns",
        ),
        (
            "component App inherits Window { TileMap2D { tile-w|",
            "tile-width",
        ),
        (
            "component App inherits Window { TileMap2D { tile-tr|",
            "tile-transforms",
        ),
        (
            "component App inherits Window { property <point2d> center <- Tiles2D.mo|",
            "move-box",
        ),
        (
            "component App inherits Window { property <int> floor <- Tiles2D.contact-c|",
            "contact-cell",
        ),
    ] {
        let items = complete_at(source);
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = r#"export component App inherits Window {
        in-out property <[int]> cells: [0, -1, 1, 0];
        out property <int> first <- Tiles2D.cell(root.cells, 2, 0, 0);
        out property <point2d> stopped <- Tiles2D.move-box(root.cells, 2, 16px, 16px,
            Point2D.new(8px, 8px), Vector2D.new(2px, 2px), Vector2D.new(64px, 0px), [1]);
        out property <int> contact <- Tiles2D.contact-cell(root.cells, 2, 16px, 16px,
            Point2D.new(8px, 14px), Vector2D.new(2px, 2px), Vector2D.new(0px, 1px), [1]);
        TileMap2D { map-columns: 2; tile-width: 16px; tiles <- root.cells; tile-transforms: [0, 6]; }
    }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for invalid in [
        source.replace("map-columns: 2", "map-columns: true"),
        source.replace(
            "Tiles2D.cell(root.cells, 2, 0, 0)",
            "Tiles2D.cell(root.cells, 2, 0)",
        ),
        source.replace("Vector2D.new(64px, 0px)", "Point2D.new(64px, 0px)"),
    ] {
        assert!(
            !analysis::analyze(URI, &invalid, None)
                .diagnostics
                .is_empty(),
            "{invalid}"
        );
    }
}

#[test]
fn platform_tile_queries_advertise_the_optional_surface_arguments() {
    for name in ["move-box", "contact-cell"] {
        let source =
            format!("component App inherits Window {{ property <int> cell <- Tiles2D.{name}(");
        let help = completion::signature_help(&source, (0, source.len()), None);
        let label = help["signatures"][0]["label"].as_str().unwrap_or_default();
        assert!(
            label.contains("one-way?: [int]") && label.contains("ignored-platform-row?: int"),
            "{help:?}"
        );
    }
    let source = r#"export component App inherits Window {
        property <[int]> tiles: [2];
        out property <int> support <- Tiles2D.contact-cell(root.tiles, 1, 16px, 16px,
            Point2D.new(8px, -4px), Vector2D.new(3px, 4px), Vector2D.new(0px, 1px), [], [2], -1);
    }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert!(
        !analysis::analyze(URI, &source.replace("[2], -1", "[2], true"), None)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn game2d_module_completes_exports_properties_and_controls() {
    let root = workspace_fixture("game2d-module-completion");
    std::fs::write(
        root.join("crowd_motion.xr"),
        include_str!("../../xrack/ui/crowd_motion.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("animation_timeline.xr"),
        include_str!("../../xrack/ui/animation_timeline.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("game2d.xr"),
        include_str!("../../xrack/ui/game2d.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { TileCrowdSteer| } from "game2d.xr"; component App inherits Window {}"#,
            "TileCrowdSteering2D",
        ),
        (
            r#"import { TileCrowdSteering2D as Crowd } from "game2d.xr"; component App inherits Window { Crowd { blocki| } }"#,
            "blocking",
        ),
        (
            r#"import { TileCrowdSteering2D as Crowd } from "game2d.xr"; component App inherits Window { crowd := Crowd {} Button { clicked => { crowd.pla| } } }"#,
            "plan",
        ),
        (
            r#"import { TileNavigationAg| } from "game2d.xr"; component App inherits Window {}"#,
            "TileNavigationAgent2D",
        ),
        (
            r#"import { VirtualJoyst| } from "game2d.xr"; component App inherits Window {}"#,
            "VirtualJoystick2D",
        ),
        (
            r#"import { VirtualJoystick2D as Stick } from "game2d.xr"; component App inherits Window { Stick { dead-zo| } }"#,
            "dead-zone",
        ),
        (
            r#"import { VirtualJoystick2D as Stick } from "game2d.xr"; component App inherits Window { stick := Stick {} property <float> x-axis <- stick.horiz|; }"#,
            "horizontal",
        ),
        (
            r#"import { TouchActionButton2D as Action } from "game2d.xr"; component App inherits Window { Action { relea| } }"#,
            "released",
        ),
        (
            r#"import { TouchActionButton2D as Action } from "game2d.xr"; component App inherits Window { boost := Action {} property <int> presses <- boost.press-co|; }"#,
            "press-count",
        ),
        (
            r#"import { TileTrafficGa| } from "game2d.xr"; component App inherits Window {}"#,
            "TileTrafficGate2D",
        ),
        (
            r#"import { TileTrafficGate2D as Gate } from "game2d.xr"; component App inherits Window { gate := Gate {} Button { clicked => { gate.req| } } }"#,
            "request",
        ),
        (
            r#"import { TileNavigationAgent2D as Agent } from "game2d.xr"; component App inherits Window { Agent { allow-trans| } }"#,
            "allow-transition",
        ),
        (
            r#"import { TileNavigationAgent2D } from "game2d.xr"; component App inherits Window { agent := TileNavigationAgent2D {} property <bool> queued <- agent.waiting-for-tr|; }"#,
            "waiting-for-transit",
        ),
        (
            r#"import { TileNavigationAgent2D as Courier } from "game2d.xr"; component App inherits Window { Courier { destin| } }"#,
            "destination",
        ),
        (
            r#"import { TileNavigationAgent2D as Courier } from "game2d.xr"; component App inherits Window { courier := Courier {} property <bool> gate-busy <- courier.occupies-ce|; }"#,
            "occupies-cell",
        ),
        (
            r#"import { TileRouteState2D as Route } from "game2d.xr"; component App inherits Window { property <Route> move: Route::Repl|; }"#,
            "Replanning",
        ),
        (
            r#"import { PhysicsWorld| } from "game2d.xr"; component App inherits Window {}"#,
            "PhysicsWorld2D",
        ),
        (
            r#"import { RigidBody2D as Body } from "game2d.xr"; component App inherits Window { Body { body-w| } }"#,
            "body-width",
        ),
        (
            r#"import { PhysicsWorld2D as World } from "game2d.xr"; component App inherits Window { physics := World {} Button { clicked => { physics.add-ci| } } }"#,
            "add-circle",
        ),
        (
            r#"import { PhysicsTrans| } from "game2d.xr"; component App inherits Window {}"#,
            "PhysicsTransitions2D",
        ),
        (
            r#"import { PhysicsHi| } from "game2d.xr"; component App inherits Window {}"#,
            "PhysicsHit2D",
        ),
        (
            r#"import { PhysicsHit2D, PhysicsWorld2D as World } from "game2d.xr"; component App inherits Window { physics := World {} property <PhysicsHit2D> hit <- physics.ray-ca|; }"#,
            "ray-cast",
        ),
        (
            r#"import { PhysicsHit2D, PhysicsWorld2D as World } from "game2d.xr"; component App inherits Window { physics := World {} property <PhysicsHit2D> hit <- physics.sweep-ci|; }"#,
            "sweep-circle",
        ),
        (
            r#"import { PhysicsWorld2D as World } from "game2d.xr"; component App inherits Window { physics := World {} Button { clicked => { physics.sweep-circle-a| } } }"#,
            "sweep-circle-all",
        ),
        (
            r#"import { PhysicsWorld2D as World } from "game2d.xr"; component App inherits Window { physics := World {} property <[int]> hits <- physics.overlap-b|; }"#,
            "overlap-box",
        ),
        (
            r#"import { PhysicsJoi| } from "game2d.xr"; component App inherits Window {}"#,
            "PhysicsJoint2D",
        ),
        (
            r#"import { PhysicsJoint2D as Joint } from "game2d.xr"; component App inherits Window { property <Joint> gate: Joint::Hi|; }"#,
            "Hinge",
        ),
        (
            r#"import { PhysicsWorld2D as World } from "game2d.xr"; component App inherits Window { physics := World {} Button { clicked => { physics.drive-sl| } } }"#,
            "drive-slider",
        ),
        (
            r#"import { PhysicsWorld2D as World } from "game2d.xr"; component App inherits Window { World { stepp| } }"#,
            "stepped",
        ),
        (
            r#"import { AcousticOcclusion2| } from "game2d.xr"; component App inherits Window {}"#,
            "AcousticOcclusion2D",
        ),
        (
            r#"import { AcousticOcclusion2D as Occlusion } from "game2d.xr"; component App inherits Window { Occlusion { blocked-cu| } }"#,
            "blocked-cutoff",
        ),
        (
            r#"import { PhysicsWorld2D as World } from "game2d.xr"; component App inherits Window { physics := World {} Button { clicked => { physics.add-box-se| } } }"#,
            "add-box-sensor",
        ),
        (
            r#"import { PhysicsWorld2D } from "game2d.xr"; component App inherits Window { physics := PhysicsWorld2D { stepped => { let changes = physics.sensor-changes(1); let n = Model.count(changes.en|); } } }"#,
            "entered",
        ),
        (
            r#"import { PhysicsWorld2D } from "game2d.xr"; component App inherits Window { physics := PhysicsWorld2D {} property <point2d> at <- physics.po|; }"#,
            "pose",
        ),
        (
            r#"import { TileChar| } from "game2d.xr"; component App inherits Window {}"#,
            "TileCharacter2D",
        ),
        (
            r#"import { Ladde| } from "game2d.xr"; component App inherits Window {}"#,
            "Ladder2D",
        ),
        (
            r#"import { Ladder2D as Rungs } from "game2d.xr"; component App inherits Window { ladder := Rungs { ladder-he| } }"#,
            "ladder-height",
        ),
        (
            r#"import { Ladder2D as Rungs, LadderRegion2D as Region } from "game2d.xr"; component App inherits Window { ladder := Rungs {} property <Region> bounds <- ladder.reg|; }"#,
            "region",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { actor := Runner { climb-sp| } }"#,
            "climb-speed",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { actor := Runner {} property <string> on <- actor.climbing-la|; }"#,
            "climbing-ladder",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { actor := Runner {} Button { clicked => { actor.step-ax| } } }"#,
            "step-axis",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { body-w| } }"#,
            "body-width",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { jump-buf| } }"#,
            "jump-buffer-seconds",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { coyot| } }"#,
            "coyote-seconds",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { jumpe| } }"#,
            "jumped",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { actor := Runner {} property <bool> pending <- actor.jump-pen|; }"#,
            "jump-pending",
        ),
        (
            r#"import { TileCharacter2D } from "game2d.xr"; component App inherits Window { actor := TileCharacter2D {} property <bool> grounded <- actor.on-fl|; }"#,
            "on-floor",
        ),
        (
            r#"import { TileCharacter2D } from "game2d.xr"; component App inherits Window { actor := TileCharacter2D {} Button { clicked => { actor.telep| } } }"#,
            "teleport",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { one-wa| } }"#,
            "one-way",
        ),
        (
            r#"import { TileCharacter2D } from "game2d.xr"; component App inherits Window { actor := TileCharacter2D {} Button { clicked => { actor.drop-th| } } }"#,
            "drop-through",
        ),
        (
            r#"import { TileCharacter2D } from "game2d.xr"; component App inherits Window { actor := TileCharacter2D {} property <bool> platform <- actor.on-one-w|; }"#,
            "on-one-way",
        ),
        (
            r#"import { MovingPlat| } from "game2d.xr"; component App inherits Window {}"#,
            "MovingPlatform2D",
        ),
        (
            r#"import { MovingPlatform2D as Lift } from "game2d.xr"; component App inherits Window { Lift { platform-wi| } }"#,
            "platform-width",
        ),
        (
            r#"import { MovingPlatform2D } from "game2d.xr"; component App inherits Window { lift := MovingPlatform2D {} Button { clicked => { lift.move-t| } } }"#,
            "move-to",
        ),
        (
            r#"import { TileCharacter2D } from "game2d.xr"; component App inherits Window { actor := TileCharacter2D {} property <string> ride <- actor.supporting-pl|; }"#,
            "supporting-platform",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { inherit-platform-| } }"#,
            "inherit-platform-velocity",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { wall-slide-sp| } }"#,
            "wall-slide-speed",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { Runner { wall-jumpe| } }"#,
            "wall-jumped",
        ),
        (
            r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { runner := Runner {} property <int> side <- runner.wall-si|; }"#,
            "wall-side",
        ),
        (
            r#"import { FollowCam| } from "game2d.xr"; component App inherits Window {}"#,
            "FollowCamera2D",
        ),
        (
            r#"import { FollowCamera2D as Rig } from "game2d.xr"; component App inherits Window { Rig { look-ahead-li| } }"#,
            "look-ahead-limit",
        ),
        (
            r#"import { FollowCamera2D } from "game2d.xr"; component App inherits Window { rig := FollowCamera2D {} Button { clicked => { rig.sha| } } }"#,
            "shake",
        ),
        (
            r#"import { FollowCamera2D } from "game2d.xr"; component App inherits Window { rig := FollowCamera2D {} property <point2d> settled <- rig.follow-cent|; }"#,
            "follow-center",
        ),
        (
            r#"import { AnimatedSpr| } from "game2d.xr"; component App inherits Window {}"#,
            "AnimatedSprite2D",
        ),
        (
            r#"import { SpriteCli| } from "game2d.xr"; component App inherits Window {}"#,
            "SpriteClip2D",
        ),
        (
            r#"import { AnimatedSprite2D as Actor } from "game2d.xr"; component App inherits Window { Actor { auto-cl| } }"#,
            "auto-clock",
        ),
        (
            r#"import { AnimatedSprite2D, SpriteClip2D } from "game2d.xr"; component App inherits Window { AnimatedSprite2D { clips: [SpriteClip2D { fra| }]; } }"#,
            "frames",
        ),
        (
            r#"import { AnimatedSprite2D } from "game2d.xr"; component App inherits Window { actor := AnimatedSprite2D {} button := Button { clicked => { actor.adva| } } }"#,
            "advance",
        ),
        (
            r#"import { AnimatedSprite2D } from "game2d.xr"; component App inherits Window { actor := AnimatedSprite2D { loop| } }"#,
            "looped",
        ),
        (
            r#"import { SpriteMark| } from "game2d.xr"; component App inherits Window {}"#,
            "SpriteMarker2D",
        ),
        (
            r#"import { AnimatedSprite2D as Actor } from "game2d.xr"; component App inherits Window { Actor { marker-r| } }"#,
            "marker-reached",
        ),
        (
            r#"import { AnimatedSprite2D as Actor } from "game2d.xr"; component App inherits Window { Actor { marker-reached(mark) => { debug(mark.fra|); } } }"#,
            "frame",
        ),
        (
            r#"import { ParticleEmi| } from "game2d.xr"; component App inherits Window {}"#,
            "ParticleEmitter2D",
        ),
        (
            r#"import { ParticleEmitter2D as Emitter } from "game2d.xr"; component App inherits Window { Emitter { continuous-st| } }"#,
            "continuous-style",
        ),
        (
            r#"import { ParticleStyle2D } from "game2d.xr"; component App inherits Window { property <ParticleStyle2D> spark: ParticleStyle2D { lifeti| }; }"#,
            "lifetime-variation",
        ),
        (
            r#"import { ParticleEmitter2D } from "game2d.xr"; component App inherits Window { effect := ParticleEmitter2D {} button := Button { clicked => { effect.bur| } } }"#,
            "burst",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { TileCharacter2D as Runner } from "game2d.xr"; component App inherits Window { actor := Runner {} Button { clicked => { actor.step-axis("#;
    let signature = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        signature["signatures"][0]["label"],
        "step-axis(seconds: float, horizontal: float, vertical: float, jump: bool)"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn navigation_character_completes_link_actions_and_route_methods() {
    let root = workspace_fixture("navigation-character");
    for (name, source) in [
        (
            "navigation_character.xr",
            include_str!("../../xrack/ui/navigation_character.xr"),
        ),
        (
            "navigation_jump.xr",
            include_str!("../../xrack/ui/navigation_jump.xr"),
        ),
        (
            "navigation_mesh.xr",
            include_str!("../../xrack/ui/navigation_mesh.xr"),
        ),
        (
            "ladder_motion.xr",
            include_str!("../../xrack/ui/ladder_motion.xr"),
        ),
        (
            "physics_portal.xr",
            include_str!("../../xrack/ui/physics_portal.xr"),
        ),
        ("game3d.xr", include_str!("../../xrack/ui/game3d.xr")),
        (
            "crowd_motion.xr",
            include_str!("../../xrack/ui/crowd_motion.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { NavigationCharacter3D as Pilot } from "navigation_character.xr"; component App inherits Window { Pilot { climb-sp| } }"#,
            "climb-speed",
        ),
        (
            r#"import { NavigationCharacterAction3D as Action } from "navigation_character.xr"; component App inherits Window { property <Action> action: Action::Lad|; }"#,
            "Ladder",
        ),
        (
            r#"import { NavigationCharacterAction3D as Action } from "navigation_character.xr"; component App inherits Window { property <Action> action: Action::Por|; }"#,
            "Portal",
        ),
        (
            r#"import { NavigationCharacterPortal3D as Gate } from "navigation_character.xr"; component App inherits Window { property <Gate> gate: Gate { aperture-m| }; }"#,
            "aperture-margin",
        ),
        (
            r#"import { NavigationCharacter3D as Pilot } from "navigation_character.xr"; component App inherits Window { Pilot { portal-ti| } }"#,
            "portal-timeout",
        ),
        (
            r#"import { NavigationCharacterLink3D as Link } from "navigation_character.xr"; component App inherits Window { property <Link> link: Link { reverse-su| }; }"#,
            "reverse-support",
        ),
        (
            r#"import { NavigationCharacter3D as Pilot } from "navigation_character.xr"; component App inherits Window { pilot := Pilot {} property <int> ticket <- pilot.failed-tra|.ticket; }"#,
            "failed-transfer",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { NavigationCharacter3D as Pilot } from "navigation_character.xr"; component App inherits Window { rider := Pilot {} Button { clicked => { rider.follow-route("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "follow-route(route: NavigationRoute3D) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn navigation_jump_completes_constraints_and_the_ticketed_begin_signature() {
    let root = workspace_fixture("navigation-jump");
    for (name, source) in [
        (
            "navigation_jump.xr",
            include_str!("../../xrack/ui/navigation_jump.xr"),
        ),
        (
            "navigation_mesh.xr",
            include_str!("../../xrack/ui/navigation_mesh.xr"),
        ),
        ("game3d.xr", include_str!("../../xrack/ui/game3d.xr")),
        (
            "crowd_motion.xr",
            include_str!("../../xrack/ui/crowd_motion.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { NavigationJump3D as Jumper } from "navigation_jump.xr"; component App inherits Window { Jumper { apex-cl| } }"#,
            "apex-clearance",
        ),
        (
            r#"import { NavigationJumpIssue3D as Issue } from "navigation_jump.xr"; component App inherits Window { property <Issue> issue: Issue::WrongL|; }"#,
            "WrongLanding",
        ),
        (
            "component App inherits Window { property <float> dt <- Physics3D.times|; }",
            "timestep",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { NavigationJump3D as Jumper } from "navigation_jump.xr"; component App inherits Window { jump := Jumper {} Button { clicked => { jump.begin("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "begin(request: NavigationTraversal3D, landing-body: int) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn platform_navigation_completes_the_planner_actions_and_route_signature() {
    let root = workspace_fixture("platform-navigation");
    for (name, contents) in [
        (
            "platform_navigation.xr",
            include_str!("../../xrack/ui/platform_navigation.xr"),
        ),
        (
            "physics_portal.xr",
            include_str!("../../xrack/ui/physics_portal.xr"),
        ),
        ("game2d.xr", include_str!("../../xrack/ui/game2d.xr")),
        ("game3d.xr", include_str!("../../xrack/ui/game3d.xr")),
        (
            "crowd_motion.xr",
            include_str!("../../xrack/ui/crowd_motion.xr"),
        ),
        (
            "animation_timeline.xr",
            include_str!("../../xrack/ui/animation_timeline.xr"),
        ),
    ] {
        std::fs::write(root.join(name), contents).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { PlatformNav| } from "platform_navigation.xr"; component App inherits Window {}"#,
            "PlatformNavigator2D",
        ),
        (
            r#"import { PlatformNavigator2D as Planner } from "platform_navigation.xr"; component App inherits Window { graph := Planner { max-leg-| } }"#,
            "max-leg-ticks",
        ),
        (
            r#"import { PlatformNavigator2D as Planner } from "platform_navigation.xr"; component App inherits Window { graph := Planner { lift-l| } }"#,
            "lift-links",
        ),
        (
            r#"import { PlatformNavigator2D as Planner } from "platform_navigation.xr"; component App inherits Window { graph := Planner { portal-l| } }"#,
            "portal-links",
        ),
        (
            r#"import { PlatformRouteExclusions2D as Exclusions } from "platform_navigation.xr"; component App inherits Window { property <Exclusions> skip: Exclusions { por| }; }"#,
            "portals",
        ),
        (
            r#"import { PlatformNavigator2D as Planner } from "platform_navigation.xr"; component App inherits Window { graph := Planner {} Button { clicked => { graph.begin-plan-av| } } }"#,
            "begin-plan-avoiding",
        ),
        (
            r#"import { PlatformLegKind2D as Motion } from "platform_navigation.xr"; component App inherits Window { property <Motion> kind: Motion::Por|; }"#,
            "Portal",
        ),
        (
            r#"import { PlatformPortalLink2D as Gate } from "platform_navigation.xr"; component App inherits Window { property <Gate> link: Gate { exit-of| }; }"#,
            "exit-offset",
        ),
        (
            r#"import { PlatformLegKind2D as Motion } from "platform_navigation.xr"; component App inherits Window { property <Motion> kind: Motion::Cl|; }"#,
            "Climb",
        ),
        (
            r#"import { PlatformLegKind2D as Motion } from "platform_navigation.xr"; component App inherits Window { property <Motion> kind: Motion::Li|; }"#,
            "Lift",
        ),
        (
            r#"import { PlatformLegKind2D as Motion } from "platform_navigation.xr"; component App inherits Window { property <Motion> kind: Motion::Dou|; }"#,
            "DoubleJump",
        ),
        (
            r#"import { PlatformDoubleJump2D as Arc } from "platform_navigation.xr"; component App inherits Window { property <Arc> arc: Arc { second-ti| }; }"#,
            "second-tick",
        ),
        (
            r#"import { PlatformNavigator2D as Planner } from "platform_navigation.xr"; component App inherits Window { Planner { double-j| } }"#,
            "double-jump-enabled",
        ),
        (
            r#"import { PlatformLiftLink2D as Connection } from "platform_navigation.xr"; component App inherits Window { property <Connection> link: Connection { travel-| }; }"#,
            "travel-ticks",
        ),
        (
            r#"import { PlatformNavigator2D as Planner } from "platform_navigation.xr"; component App inherits Window { graph := Planner { world-rev| } }"#,
            "world-revision",
        ),
        (
            r#"import { PlatformPlanState2D as State } from "platform_navigation.xr"; component App inherits Window { property <State> state: State::Inval|; }"#,
            "Invalidated",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { PlatformNavigator2D as Planner } from "platform_navigation.xr"; component App inherits Window { graph := Planner {} Button { clicked => { graph.plan("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "plan(from: point2d, destination: point2d) -> PlatformRoute2D"
    );
    let source = r#"import { PlatformNavigator2D as Planner } from "platform_navigation.xr"; component App inherits Window { graph := Planner {} Button { clicked => { graph.begin-plan-avoiding("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "begin-plan-avoiding(from: point2d, destination: point2d, avoiding: PlatformRouteExclusions2D) -> int"
    );
    let source = r#"import { PlatformPortalMotion2D as Gate } from "platform_navigation.xr"; component App inherits Window { gate := Gate {} Button { clicked => { gate.begin("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "begin(trip: PlatformPortalTrip2D) -> bool"
    );
    let source = r#"import { PlatformNavigator2D as Planner } from "platform_navigation.xr"; component App inherits Window { graph := Planner {} Button { clicked => { graph.advance-plan("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "advance-plan(ticket: int, budget: int) -> bool"
    );
    let source = r#"import { PlatformRouteMotion2D as Motion } from "platform_navigation.xr"; component App inherits Window { property <point2d> start; property <point2d> goal; property <int> tick; out property <bool> jump <- Motion.input-at(root.start, root.goal, "#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(help["activeParameter"], 2);
    assert_eq!(help["signatures"][0]["parameters"][5]["label"], "tick: int");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_interaction_completes_aims_targets_and_an_activation_signature() {
    let root = workspace_fixture("game-interaction");
    std::fs::write(
        root.join("interaction.xr"),
        include_str!("../../xrack/ui/interaction.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameIntera| } from "interaction.xr"; component App inherits Window {}"#,
            "GameInteraction",
        ),
        (
            r#"import { GameInteraction as Use } from "interaction.xr"; component App inherits Window { Use { field-of-v| } }"#,
            "field-of-view",
        ),
        (
            r#"import { InteractionAim } from "interaction.xr"; component App inherits Window { property <InteractionAim> aim: InteractionAim::In3|; }"#,
            "In3D",
        ),
        (
            r#"import { GameInteraction } from "interaction.xr"; component App inherits Window { use := GameInteraction {} Button { clicked => { debug(use.target.hold-t|); } } }"#,
            "hold-time",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameInteraction as Use } from "interaction.xr"; component App inherits Window { picker := Use {} Button { clicked => { picker.advance("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "advance(seconds: float) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_animation_graph_completes_trigger_variants_playback_and_ticket_signature() {
    let root = workspace_fixture("game-animation-graph");
    std::fs::write(
        root.join("animation_graph.xr"),
        include_str!("../../xrack/ui/animation_graph.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameAnimationGr| } from "animation_graph.xr"; component App inherits Window {}"#,
            "GameAnimationGraph",
        ),
        (
            r#"import { AnimationTransitionOn as When } from "animation_graph.xr"; component App inherits Window { property <When> trigger: When::Fin|; }"#,
            "Finished",
        ),
        (
            r#"import { GameAnimationGraph as Graph } from "animation_graph.xr"; component App inherits Window { graph := Graph {} property <int> active <- graph.playback.ti|; }"#,
            "ticket",
        ),
        (
            r#"import { AnimationTransition, GameAnimationGraph } from "animation_graph.xr"; component App inherits Window { GameAnimationGraph { transitions: [AnimationTransition { pri| }]; } }"#,
            "priority",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameAnimationGraph as Graph } from "animation_graph.xr"; component App inherits Window { graph := Graph {} Button { clicked => { graph.complete("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "complete(ticket: int) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn navigation_traversal_completes_link_configuration_and_route_following() {
    let root = workspace_fixture("navigation-traversal");
    for (name, source) in [
        (
            "navigation_mesh.xr",
            include_str!("../../xrack/ui/navigation_mesh.xr"),
        ),
        ("game3d.xr", include_str!("../../xrack/ui/game3d.xr")),
        (
            "crowd_motion.xr",
            include_str!("../../xrack/ui/crowd_motion.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { NavigationMeshLi| } from "navigation_mesh.xr"; component App inherits Window {}"#,
            "NavigationMeshLink3D",
        ),
        (
            r#"import { NavigationMeshLink3D } from "navigation_mesh.xr"; component App inherits Window { property <NavigationMeshLink3D> link: NavigationMeshLink3D { two-| }; }"#,
            "two-way",
        ),
        (
            r#"import { NavigationMesh3D as Mesh } from "navigation_mesh.xr"; component App inherits Window { map := Mesh { traversal-co| } }"#,
            "traversal-costs",
        ),
        (
            r#"import { NavigationMesh3D as Mesh } from "navigation_mesh.xr"; component App inherits Window { map := Mesh {} callback route() => { map.plan-av| } }"#,
            "plan-avoiding",
        ),
        (
            r#"import { NavigationMeshLinkCost3D as LinkCost } from "navigation_mesh.xr"; component App inherits Window { property <LinkCost> entry: LinkCost { co| }; }"#,
            "cost",
        ),
        (
            r#"import { NavigationRoute3D } from "navigation_mesh.xr"; component App inherits Window { property <NavigationRoute3D> route; property <bool> result <- Model.count(root.route.trans|) > 0; }"#,
            "transfers",
        ),
        (
            r#"import { NavigationPathFollower3D as Follower } from "navigation_mesh.xr"; component App inherits Window { pilot := Follower {} property <bool> reverse <- pilot.traversal.transfer.rev|; }"#,
            "reversed",
        ),
        (
            r#"import { NavigationGroundFol| } from "navigation_mesh.xr"; component App inherits Window {}"#,
            "NavigationGroundFollower3D",
        ),
        (
            r#"import { NavigationGroundFollower3D as Walker } from "navigation_mesh.xr"; component App inherits Window { walker := Walker {} Button { clicked => { walker.ground-st| } } }"#,
            "ground-steer",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { NavigationPathFollower3D as Follower } from "navigation_mesh.xr"; component App inherits Window { pilot := Follower {} Button { clicked => { pilot.complete-transfer("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "complete-transfer(ticket: int) -> bool"
    );
    let source = r#"import { NavigationGroundFollower3D as Walker } from "navigation_mesh.xr"; component App inherits Window { walker := Walker {} Button { clicked => { walker.complete-transfer("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "complete-transfer(ticket: int, actual: point3d) -> bool"
    );
    let source = r#"import { NavigationMesh3D as Mesh } from "navigation_mesh.xr"; component App inherits Window { map := Mesh {} callback route() => { map.plan-avoiding("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "plan-avoiding(from: point3d, to: point3d, tolerance: float, avoiding: [string]) -> NavigationRoute3D"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn navigation_terrain_completes_height_samples_geometry_and_plan_cells() {
    let root = workspace_fixture("navigation-terrain");
    for (name, source) in [
        (
            "navigation_terrain.xr",
            include_str!("../../xrack/ui/navigation_terrain.xr"),
        ),
        (
            "navigation_mesh.xr",
            include_str!("../../xrack/ui/navigation_mesh.xr"),
        ),
        ("game3d.xr", include_str!("../../xrack/ui/game3d.xr")),
        (
            "crowd_motion.xr",
            include_str!("../../xrack/ui/crowd_motion.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { NavigationTerrain3D as Terrain } from "navigation_terrain.xr"; component App inherits Window { grid := Terrain {} callback route() => { grid.plan-cells-av| } }"#,
            "plan-cells-avoiding",
        ),
        (
            r#"import { NavigationTer| } from "navigation_terrain.xr"; component App inherits Window {}"#,
            "NavigationTerrain3D",
        ),
        (
            r#"import { NavigationTerrainHeight3D as Sample } from "navigation_terrain.xr"; component App inherits Window { property <Sample> height: Sample { off| }; }"#,
            "offset",
        ),
        (
            r#"import { NavigationTerrain3D } from "navigation_terrain.xr"; component App inherits Window { terrain := NavigationTerrain3D {} property <[int]> faces <- terrain.geometry.ind|; }"#,
            "indices",
        ),
        (
            r#"import { NavigationTerrainIssue as Issue } from "navigation_terrain.xr"; component App inherits Window { property <Issue> state: Issue::InvalidHei|; }"#,
            "InvalidHeights",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { NavigationTerrain3D } from "navigation_terrain.xr"; component App inherits Window { terrain := NavigationTerrain3D {} Button { clicked => { terrain.plan-cells("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "plan-cells(from: int, to: int) -> NavigationRoute3D"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn navigation_mesh_completes_triangle_fields_route_fields_and_locate_signature() {
    let root = workspace_fixture("navigation-mesh");
    for (name, source) in [
        (
            "navigation_mesh.xr",
            include_str!("../../xrack/ui/navigation_mesh.xr"),
        ),
        ("game3d.xr", include_str!("../../xrack/ui/game3d.xr")),
        (
            "crowd_motion.xr",
            include_str!("../../xrack/ui/crowd_motion.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { NavigationMe| } from "navigation_mesh.xr"; component App inherits Window {}"#,
            "NavigationMesh3D",
        ),
        (
            r#"import { NavigationTriangle3D } from "navigation_mesh.xr"; component App inherits Window { property <NavigationTriangle3D> face: NavigationTriangle3D { ena| }; }"#,
            "enabled",
        ),
        (
            r#"import { NavigationRoute3D } from "navigation_mesh.xr"; component App inherits Window { property <NavigationRoute3D> route; property <bool> success <- root.route.fou|; }"#,
            "found",
        ),
        (
            r#"import { NavigationMeshIssue as Issue } from "navigation_mesh.xr"; component App inherits Window { property <Issue> error: Issue::NonMan|; }"#,
            "NonManifold",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { NavigationMesh3D } from "navigation_mesh.xr"; component App inherits Window { mesh := NavigationMesh3D {} Button { clicked => { mesh.locate("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "locate(point: point3d, tolerance: float) -> NavigationLocation3D"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_abilities_complete_targets_cast_fields_and_use_signature() {
    let root = workspace_fixture("game-abilities");
    std::fs::write(
        root.join("abilities.xr"),
        include_str!("../../xrack/ui/abilities.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameAbil| } from "abilities.xr"; component App inherits Window {}"#,
            "GameAbilities",
        ),
        (
            r#"import { AbilityTarget as Target } from "abilities.xr"; component App inherits Window { property <Target> aim: Target::At3|; }"#,
            "At3D",
        ),
        (
            r#"import { GameAbilities as Skills } from "abilities.xr"; component App inherits Window { book := Skills {} property <int> time <- book.casting.rem|; }"#,
            "remaining",
        ),
        (
            r#"import { AbilitySpec } from "abilities.xr"; component App inherits Window { property <AbilitySpec> link: AbilitySpec { recha| }; }"#,
            "recharge",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameAbilities as Skills } from "abilities.xr"; component App inherits Window { book := Skills {} Button { clicked => { book.use("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "use(id: string, target: AbilityTarget) -> AbilityUse"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_equipment_completes_slot_definitions_modifiers_and_equip_signature() {
    let root = workspace_fixture("game-equipment");
    for (name, source) in [
        ("equipment.xr", include_str!("../../xrack/ui/equipment.xr")),
        ("inventory.xr", include_str!("../../xrack/ui/inventory.xr")),
        (
            "status_effects.xr",
            include_str!("../../xrack/ui/status_effects.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameEquip| } from "equipment.xr"; component App inherits Window {}"#,
            "GameEquipment",
        ),
        (
            r#"import { EquipmentSlot } from "equipment.xr"; component App inherits Window { property <EquipmentSlot> slot: EquipmentSlot { ki| }; }"#,
            "kind",
        ),
        (
            r#"import { EquipmentItem } from "equipment.xr"; component App inherits Window { property <EquipmentItem> item: EquipmentItem { modi| }; }"#,
            "modifiers",
        ),
        (
            r#"import { EquipmentResult as State } from "equipment.xr"; component App inherits Window { property <State> state: State::Incomp|; }"#,
            "Incompatible",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameEquipment as Gear } from "equipment.xr"; component App inherits Window { gear := Gear {} Button { clicked => { gear.equip("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "equip(slot: string, item: string) -> EquipmentResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_command_buffer_completes_typed_steps_and_rejects_float_masks() {
    let root = workspace_fixture("game-command-buffer");
    for (name, library) in [
        (
            "input_commands.xr",
            include_str!("../../xrack/ui/input_commands.xr"),
        ),
        ("replay.xr", include_str!("../../xrack/ui/replay.xr")),
    ] {
        std::fs::write(root.join(name), library).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameCommandB| } from "input_commands.xr"; component App inherits Window {}"#,
            "GameCommandBuffer",
        ),
        (
            r#"import { GameCommandBuffer as Input } from "input_commands.xr"; component App inherits Window { Input { mat| } }"#,
            "matched",
        ),
        (
            r#"import { GameCommandStep as Step } from "input_commands.xr"; component App inherits Window { property <Step> chord: Step { pre| }; }"#,
            "pressed",
        ),
        (
            r#"component App inherits Window { property <int> mask <- Math.bit-|; }"#,
            "bit-and",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = r#"import { GameCommandBuffer as Input } from "input_commands.xr"; component App inherits Window { buffer := Input {} Button { clicked => { buffer.step("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "step(input: GameInputFrame) -> string"
    );

    let source = "component App inherits Window { property <int> mask <- Math.bit-and(1.5, 3); }";
    let analysis = analysis::analyze(&uri, source, Some(&workspace));
    assert!(
        analysis.diagnostics[&uri].iter().any(|item| {
            item["message"]
                .as_str()
                .is_some_and(|message| message.contains("int") && message.contains("float"))
        }),
        "{:?}",
        analysis.diagnostics
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_hearing_completes_effective_strength_and_noise_payloads() {
    let library = include_str!("../../xrack/ui/hearing.xr");
    let root = workspace_fixture("game-hearing");
    std::fs::write(root.join("hearing.xr"), library).unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameHear| } from "hearing.xr"; component App inherits Window {}"#,
            "GameHearing",
        ),
        (
            r#"import { GameHearing as Ears } from "hearing.xr"; component App inherits Window { Ears { transmi| } }"#,
            "transmission",
        ),
        (
            r#"import { NoiseRange as Range } from "hearing.xr"; component App inherits Window { property <Range> cue: Range::Pla|; }"#,
            "Planar",
        ),
        (
            r#"import { GameHearing as Ears } from "hearing.xr"; component App inherits Window { ears := Ears {} property <float> level <- ears.last-heard.stre|; }"#,
            "strength",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = r#"import { GameHearing as Ears } from "hearing.xr"; component App inherits Window { ears := Ears {} Button { clicked => { ears.step(0, "#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "step(seconds: float, cues: [NoiseCue]) -> bool"
    );
    assert_eq!(help["activeParameter"], 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_scene_transition_completes_phase_callbacks_and_tickets() {
    let root = workspace_fixture("game-scene-transition");
    std::fs::write(
        root.join("scene_transition.xr"),
        include_str!("../../xrack/ui/scene_transition.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameSceneTrans| } from "scene_transition.xr"; component App inherits Window {}"#,
            "GameSceneTransition",
        ),
        (
            r#"import { SceneTransitionPhase as Phase } from "scene_transition.xr"; component App inherits Window { property <Phase> current: Phase::Revea|; }"#,
            "Revealing",
        ),
        (
            r#"import { GameSceneTransition as Fade } from "scene_transition.xr"; component App inherits Window { change := Fade { covere| } }"#,
            "covered",
        ),
        (
            r#"import { GameSceneTransition as Fade } from "scene_transition.xr"; component App inherits Window { change := Fade {} property <float> alpha <- change.curtain-op|; }"#,
            "curtain-opacity",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameSceneTransition as Fade } from "scene_transition.xr"; component App inherits Window { change := Fade {} Button { clicked => { change.request("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "request(target: string) -> int"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_run_completes_restore_callbacks_results_and_signatures() {
    let root = workspace_fixture("game-run");
    std::fs::write(
        root.join("game_run.xr"),
        include_str!("../../xrack/ui/game_run.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameRu| } from "game_run.xr"; component App inherits Window {}"#,
            "GameRun",
        ),
        (
            r#"import { RunLoadResult as Status } from "game_run.xr"; component App inherits Window { property <Status> result: Status::CheckpointRej|; }"#,
            "CheckpointRejected",
        ),
        (
            r#"import { GameRun as Expedition } from "game_run.xr"; component App inherits Window { run := Expedition { rest| } }"#,
            "restored",
        ),
        (
            r#"import { GameRun as Expedition } from "game_run.xr"; component App inherits Window { run := Expedition {} property <string> stage <- run.checkpoint-i|; }"#,
            "checkpoint-id",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameRun as Expedition } from "game_run.xr"; component App inherits Window { run := Expedition {} Button { clicked => { run.load-state("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "load-state(tokens: [string]) -> RunLoadResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_player_profile_completes_restore_results_and_signatures() {
    let root = workspace_fixture("game-player-profile");
    for (name, source) in [
        ("equipment.xr", include_str!("../../xrack/ui/equipment.xr")),
        ("game_loot.xr", include_str!("../../xrack/ui/game_loot.xr")),
        (
            "game_random.xr",
            include_str!("../../xrack/ui/game_random.xr"),
        ),
        ("game_save.xr", include_str!("../../xrack/ui/game_save.xr")),
        ("inventory.xr", include_str!("../../xrack/ui/inventory.xr")),
        (
            "objectives.xr",
            include_str!("../../xrack/ui/objectives.xr"),
        ),
        (
            "player_profile.xr",
            include_str!("../../xrack/ui/player_profile.xr"),
        ),
        (
            "status_effects.xr",
            include_str!("../../xrack/ui/status_effects.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GamePlayerPr| } from "player_profile.xr"; component App inherits Window {}"#,
            "GamePlayerProfile",
        ),
        (
            r#"import { ProfileLoadResult as State } from "player_profile.xr"; component App inherits Window { property <State> state: State::InventoryRej|; }"#,
            "InventoryRejected",
        ),
        (
            r#"import { GamePlayerProfile as Player } from "player_profile.xr"; component App inherits Window { player := Player {} property <int> rng <- player.loot-st|; }"#,
            "loot-state",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GamePlayerProfile as Player } from "player_profile.xr"; component App inherits Window { player := Player {} Button { clicked => { player.load-state("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "load-state(tokens: [string]) -> ProfileLoadResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_loot_completes_table_modes_outcomes_and_pickup_signatures() {
    let root = workspace_fixture("game-loot");
    for (name, source) in [
        ("game_loot.xr", include_str!("../../xrack/ui/game_loot.xr")),
        (
            "game_random.xr",
            include_str!("../../xrack/ui/game_random.xr"),
        ),
        ("inventory.xr", include_str!("../../xrack/ui/inventory.xr")),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameLootTa| } from "game_loot.xr"; component App inherits Window {}"#,
            "GameLootTable",
        ),
        (
            r#"import { LootDrawMode as Mode } from "game_loot.xr"; component App inherits Window { property <Mode> style: Mode::Without|; }"#,
            "WithoutReplacement",
        ),
        (
            r#"import { LootOutcome } from "game_loot.xr"; component App inherits Window { property <LootOutcome> prize: LootOutcome::It|; }"#,
            "Item",
        ),
        (
            r#"import { LootRoll } from "game_loot.xr"; component App inherits Window { property <LootRoll> drop; property <int> items <- Model.count(root.drop.rew|); }"#,
            "rewards",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameLootPickup as Cache } from "game_loot.xr"; component App inherits Window { cache := Cache {} Button { clicked => { cache.claim("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "claim(ticket: int) -> LootClaim"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_crafting_completes_recipes_tools_and_quotes() {
    let root = workspace_fixture("game-crafting");
    for (name, source) in [
        ("crafting.xr", include_str!("../../xrack/ui/crafting.xr")),
        ("inventory.xr", include_str!("../../xrack/ui/inventory.xr")),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameCraf| } from "crafting.xr"; component App inherits Window {}"#,
            "GameCrafting",
        ),
        (
            r#"import { CraftRecipe as Recipe } from "crafting.xr"; component App inherits Window { property <Recipe> recipe: Recipe { to| }; }"#,
            "tools",
        ),
        (
            r#"import { CraftQuote } from "crafting.xr"; component App inherits Window { property <CraftQuote> quote; property <int> count <- Model.count(root.quote.rew|); }"#,
            "rewards",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameCrafting as Press } from "crafting.xr"; component App inherits Window { book := Press {} Button { clicked => { book.quote("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "quote(id: string, batches: int) -> CraftQuote"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_impact_events_complete_contact_details_and_deliver_signature() {
    let root = workspace_fixture("game-impact-events");
    std::fs::write(
        root.join("impact_events.xr"),
        include_str!("../../xrack/ui/impact_events.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameImpactEv| } from "impact_events.xr"; component App inherits Window {}"#,
            "GameImpactEvents",
        ),
        (
            r#"import { GameImpactEvents as Watch } from "impact_events.xr"; component App inherits Window { Watch { quiet-s| } }"#,
            "quiet-samples",
        ),
        (
            r#"import { ImpactEvent } from "impact_events.xr"; component App inherits Window { property <ImpactEvent> last; property <float> amount <- root.last.contact.normal-im|; }"#,
            "normal-impulse",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameImpactEvents as Watch } from "impact_events.xr"; component App inherits Window { watch := Watch {} Button { clicked => { watch.deliver("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(help["signatures"][0]["label"], "deliver() -> int");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_effects_complete_stacking_policy_modifier_fields_and_stat_signature() {
    let root = workspace_fixture("game-status-effects");
    std::fs::write(
        root.join("status_effects.xr"),
        include_str!("../../xrack/ui/status_effects.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameEff| } from "status_effects.xr"; component App inherits Window {}"#,
            "GameEffects",
        ),
        (
            r#"import { EffectStacking as Policy } from "status_effects.xr"; component App inherits Window { property <Policy> rule: Policy::StackAnd|; }"#,
            "StackAndRefresh",
        ),
        (
            r#"import { EffectModifier } from "status_effects.xr"; component App inherits Window { property <EffectModifier> change: EffectModifier { multi| }; }"#,
            "multiplier",
        ),
        (
            r#"import { GameEffects as Effects } from "status_effects.xr"; component App inherits Window { rules := Effects {} property <float> speed <- rules.sta|; }"#,
            "stat",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameEffects as Effects } from "status_effects.xr"; component App inherits Window { rules := Effects {} property <float> speed <- rules.stat("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "stat(id: string, base: float) -> float"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_behavior_tree_completes_node_variants_and_decision_fields() {
    let root = workspace_fixture("game-behavior-tree");
    std::fs::write(
        root.join("behavior_tree.xr"),
        include_str!("../../xrack/ui/behavior_tree.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameBehaviorTr| } from "behavior_tree.xr"; component App inherits Window {}"#,
            "GameBehaviorTree",
        ),
        (
            r#"import { BehaviorNodeKind as Kind } from "behavior_tree.xr"; component App inherits Window { property <Kind> kind: Kind::Inv|; }"#,
            "Inverter",
        ),
        (
            r#"import { GameBehaviorTree as Tree } from "behavior_tree.xr"; component App inherits Window { brain := Tree {} property <string> action <- brain.decision.ac|; }"#,
            "action",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameBehaviorTree as Tree } from "behavior_tree.xr"; component App inherits Window { brain := Tree {} Button { clicked => { brain.evaluate("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "evaluate() -> BehaviorDecision"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_audio_mix_completes_buses_duck_fields_and_gain_signature() {
    let root = workspace_fixture("game-audio-mix");
    std::fs::write(
        root.join("audio_mix.xr"),
        include_str!("../../xrack/ui/audio_mix.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameAudioMi| } from "audio_mix.xr"; component App inherits Window {}"#,
            "GameAudioMix",
        ),
        (
            r#"import { GameAudioMix as Mix } from "audio_mix.xr"; component App inherits Window { Mix { master-v| } }"#,
            "master-volume",
        ),
        (
            r#"import { AudioDuck, GameAudioMix } from "audio_mix.xr"; component App inherits Window { GameAudioMix { ducks: [AudioDuck { rele| }]; } }"#,
            "release",
        ),
        (
            r#"import { GameAudioMix } from "audio_mix.xr"; component App inherits Window { mix := GameAudioMix {} property <float> room <- mix.duck-g|; }"#,
            "duck-gain",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameAudioMix } from "audio_mix.xr"; component App inherits Window { mix := GameAudioMix {} property <float> room <- mix.gain("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(help["signatures"][0]["label"], "gain(id: string) -> float");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn formation_planner_completes_constraints_and_destinations() {
    let root = workspace_fixture("formation");
    std::fs::write(
        root.join("formation.xr"),
        include_str!("../../xrack/ui/formation.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { FormationPlan| } from "formation.xr"; component App inherits Window {}"#,
            "FormationPlanner",
        ),
        (
            r#"import { FormationShape as Layout } from "formation.xr"; component App inherits Window { property <Layout> layout: Layout::Gr|; }"#,
            "Grid",
        ),
        (
            r#"import { FormationPlanner as Planner } from "formation.xr"; component App inherits Window { Planner { allows(member, slot) => { let point = slot.posi|; true } } }"#,
            "position",
        ),
        (
            r#"import { FormationOrder } from "formation.xr"; component App inherits Window { property <FormationOrder> order; property <int> slot-index <- root.order.slot.ind|; }"#,
            "index",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { FormationPlanner as Planner } from "formation.xr"; component App inherits Window { formation := Planner {} Button { clicked => { formation.plan("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "plan(members: [FormationMember], anchor: point3d, heading: float, shape: FormationShape, spacing: float) -> FormationResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_selection_completes_rosters_and_saved_group_members() {
    let root = workspace_fixture("game-selection");
    std::fs::write(
        root.join("game_selection.xr"),
        include_str!("../../xrack/ui/game_selection.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameSelec| } from "game_selection.xr"; component App inherits Window {}"#,
            "GameSelection",
        ),
        (
            r#"import { GameSelection as Crew } from "game_selection.xr"; component App inherits Window { crew := Crew {} property <string> lead <- crew.prim|; }"#,
            "primary",
        ),
        (
            r#"import { SelectableUnit } from "game_selection.xr"; component App inherits Window { property <SelectableUnit> pilot; property <bool> can-select <- root.pilot.enabl|; }"#,
            "enabled",
        ),
        (
            r#"import { SelectionGroup } from "game_selection.xr"; component App inherits Window { property <SelectionGroup> squad; property <int> count <- Model.count(root.squad.mem|); }"#,
            "members",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameSelection as Crew } from "game_selection.xr"; component App inherits Window { crew := Crew {} Button { clicked => { crew.sync-roster("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "sync-roster(units: [SelectableUnit]) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn group_camera_completes_subjects_and_frame_fields() {
    let root = workspace_fixture("group-camera");
    std::fs::write(
        root.join("group_camera.xr"),
        include_str!("../../xrack/ui/group_camera.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GroupCam| } from "group_camera.xr"; component App inherits Window {}"#,
            "GroupCamera",
        ),
        (
            r#"import { GroupCamera as Rig } from "group_camera.xr"; component App inherits Window { rig := Rig { zoom-half-li| } }"#,
            "zoom-half-life",
        ),
        (
            r#"import { GroupCamera } from "group_camera.xr"; component App inherits Window { rig := GroupCamera {} property <float> clip <- rig.frame.far-cl|; }"#,
            "far-clip",
        ),
        (
            r#"import { CameraSubject } from "group_camera.xr"; component App inherits Window { property <CameraSubject> pilot; property <float> radius <- root.pilot.rad|; }"#,
            "radius",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GroupCamera as Rig } from "group_camera.xr"; component App inherits Window { rig := Rig {} Button { clicked => { rig.step("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "step(seconds: float) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_transit_completes_stop_requests_and_arrival_fields() {
    let root = workspace_fixture("game-transit");
    std::fs::write(
        root.join("game_transit.xr"),
        include_str!("../../xrack/ui/game_transit.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameTran| } from "game_transit.xr"; component App inherits Window {}"#,
            "GameTransit",
        ),
        (
            r#"import { GameTransit as Ferry } from "game_transit.xr"; component App inherits Window { ferry := Ferry { path-len| } }"#,
            "path-length",
        ),
        (
            r#"import { TransitRequest as Request } from "game_transit.xr"; component App inherits Window { property <Request> last: Request::AtSta|; }"#,
            "AtStation",
        ),
        (
            r#"import { GameTransit } from "game_transit.xr"; component App inherits Window { GameTransit { arrived(stop) => { let delay = stop.dwe|; } } }"#,
            "dwell",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameTransit as Ferry } from "game_transit.xr"; component App inherits Window { ferry := Ferry {} Button { clicked => { ferry.request("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "request(id: string) -> TransitRequest"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn route_motion_completes_marker_batches_and_2d_sampling() {
    let root = workspace_fixture("route-motion");
    std::fs::write(
        root.join("route_motion.xr"),
        include_str!("../../xrack/ui/route_motion.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { PolylineRou| } from "route_motion.xr"; component App inherits Window {}"#,
            "PolylineRoute2D",
        ),
        (
            r#"import { RouteMotion as Rail } from "route_motion.xr"; component App inherits Window { motion := Rail { path-len| } }"#,
            "path-length",
        ),
        (
            r#"import { RouteMode as Mode } from "route_motion.xr"; component App inherits Window { property <Mode> playback: Mode::Ping|; }"#,
            "PingPong",
        ),
        (
            r#"import { RouteMotion } from "route_motion.xr"; component App inherits Window { RouteMotion { traversed(batch) => { let repeats = batch.repeti|; } } }"#,
            "repetitions",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { PolylineRoute2D } from "route_motion.xr"; component App inherits Window { map := PolylineRoute2D {} property <point2d> sample <- map.sample("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "sample(progress: float, direction: int) -> RoutePose2D"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_time_control_completes_caps_clock_bindings_and_expiration_fields() {
    let root = workspace_fixture("game-time");
    std::fs::write(
        root.join("game_time.xr"),
        include_str!("../../xrack/ui/game_time.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameTimeCon| } from "game_time.xr"; component App inherits Window {}"#,
            "GameTimeControl",
        ),
        (
            r#"import { GameTimeControl as Time } from "game_time.xr"; component App inherits Window { time := Time { base-sc| } }"#,
            "base-scale",
        ),
        (
            r#"import { GameTimeControl } from "game_time.xr"; component App inherits Window { time := GameTimeControl {} GameClock { time-scale <- time.sc|; } }"#,
            "scale",
        ),
        (
            r#"import { GameTimeControl } from "game_time.xr"; component App inherits Window { GameTimeControl { expired(lease) => { let deadline = lease.expires-a|; } } }"#,
            "expires-at",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameTimeControl as Time } from "game_time.xr"; component App inherits Window { time := Time {} Button { clicked => { time.acquire("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "acquire(reason: string, max-scale: float, ticks: int) -> string"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn radial_pulse_completes_the_spec_and_hit_fields() {
    let root = workspace_fixture("radial-pulse");
    std::fs::write(
        root.join("radial_pulse.xr"),
        include_str!("../../xrack/ui/radial_pulse.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { PhysicsRadial| } from "radial_pulse.xr"; component App inherits Window {}"#,
            "PhysicsRadialPulse",
        ),
        (
            r#"import { RadialFalloff as Falloff } from "radial_pulse.xr"; component App inherits Window { property <Falloff> curve: Falloff::Smo|; }"#,
            "Smooth",
        ),
        (
            r#"import { RadialPulseSpec } from "radial_pulse.xr"; component App inherits Window { property <RadialPulseSpec> spec; property <int> mask <- root.spec.cover-ma|; }"#,
            "cover-mask",
        ),
        (
            r#"import { PhysicsRadialPulse as Pulse } from "radial_pulse.xr"; component App inherits Window { Pulse { reached(hit) => { let scale = hit.stre|; } } }"#,
            "strength",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { PhysicsRadialPulse as Pulse } from "radial_pulse.xr"; component App inherits Window { emitter := Pulse {} Button { clicked => { emitter.emit("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "emit(pulse: RadialPulseSpec) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn physics_breakable_completes_build_results_and_hit_state() {
    let root = workspace_fixture("physics-breakable");
    std::fs::write(
        root.join("breakable.xr"),
        include_str!("../../xrack/ui/breakable.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { PhysicsBreak| } from "breakable.xr"; component App inherits Window {}"#,
            "PhysicsBreakable",
        ),
        (
            r#"import { PhysicsBreakable as Barrier } from "breakable.xr"; component App inherits Window { gate := Barrier { dura| } }"#,
            "durability",
        ),
        (
            r#"import { PhysicsBreakable } from "breakable.xr"; component App inherits Window { gate := PhysicsBreakable {} property <int> remaining <- gate.state.integ|; }"#,
            "integrity",
        ),
        (
            r#"import { BreakableBuild } from "breakable.xr"; component App inherits Window { property <BreakableBuild> result: BreakableBuild::Occ|; }"#,
            "Occupied",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { PhysicsBreakable } from "breakable.xr"; component App inherits Window { gate := PhysicsBreakable {} Button { clicked => { gate.strike("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "strike(world: physicsworld3d, body: int, amount: int, source: string) -> BreakableHit"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn physics_trigger_zone_completes_schedule_targets_and_event_fields() {
    let root = workspace_fixture("trigger-zone");
    std::fs::write(
        root.join("trigger_zone.xr"),
        include_str!("../../xrack/ui/trigger_zone.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { PhysicsTriggerZ| } from "trigger_zone.xr"; component App inherits Window {}"#,
            "PhysicsTriggerZone",
        ),
        (
            r#"import { PhysicsTriggerZone as Zone } from "trigger_zone.xr"; component App inherits Window { watch := Zone { repeat-ti| } }"#,
            "repeat-ticks",
        ),
        (
            r#"import { TriggerZoneEvent } from "trigger_zone.xr"; component App inherits Window { property <TriggerZoneEvent> last; property <int> time <- root.last.occupant.dwell-ti|; }"#,
            "dwell-ticks",
        ),
        (
            r#"import { TriggerZoneEventKind as Kind } from "trigger_zone.xr"; component App inherits Window { property <Kind> change: Kind::Pul|; }"#,
            "Pulse",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { PhysicsTriggerZone as Zone } from "trigger_zone.xr"; component App inherits Window { zone := Zone {} Button { clicked => { zone.sample("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(help["signatures"][0]["label"], "sample() -> bool");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn trigger_events_complete_the_shared_component_and_ordered_physics_queries() {
    let root = workspace_fixture("trigger-events");
    std::fs::write(
        root.join("trigger_events.xr"),
        include_str!("../../xrack/ui/trigger_events.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { TriggerEve| } from "trigger_events.xr"; component App inherits Window {}"#,
            "TriggerEvents",
        ),
        (
            r#"import { TriggerEvents as Gate } from "trigger_events.xr"; component App inherits Window { Gate { step-c| } }"#,
            "step-count",
        ),
        (
            r#"component App inherits Window { property <[int]> events <- Physics3D.trigger-eve|; }"#,
            "trigger-events",
        ),
        (
            r#"component App inherits Window { property <int> steps <- Physics3D.step-c|; }"#,
            "step-count",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    for (source, expected) in [
        (
            r#"import { TriggerEvents as Gate } from "trigger_events.xr"; component App inherits Window { gate := Gate {} Button { clicked => { gate.deliver("#,
            "deliver() -> int",
        ),
        (
            r#"component App inherits Window { property <[int]> changes <- Physics3D.trigger-events("#,
            "Physics3D.trigger-events(world: physicsworld3d, trigger: int) -> [int]",
        ),
    ] {
        let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
        assert_eq!(help["signatures"][0]["label"], expected, "{source}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_random_module_completes_seeded_streams_and_snapshot_calls() {
    let root = workspace_fixture("game-random");
    std::fs::write(
        root.join("game_random.xr"),
        include_str!("../../xrack/ui/game_random.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameRan| } from "game_random.xr"; component App inherits Window {}"#,
            "GameRandom",
        ),
        (
            r#"import { GameRandom as Draw } from "game_random.xr"; component App inherits Window { rng := Draw { str| } }"#,
            "stream",
        ),
        (
            r#"import { GameRandom as Draw } from "game_random.xr"; component App inherits Window { rng := Draw {} Button { clicked => { rng.res| } } }"#,
            "restore",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    for (source, expected) in [
        (
            r#"import { GameRandom as Draw } from "game_random.xr"; component App inherits Window { rng := Draw {} Button { clicked => { rng.reset("#,
            "reset(seed: int)",
        ),
        (
            r#"import { GameRandom as Draw } from "game_random.xr"; component App inherits Window { rng := Draw {} Button { clicked => { rng.restore("#,
            "restore(state: int) -> bool",
        ),
    ] {
        let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
        assert_eq!(help["signatures"][0]["label"], expected, "{source}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn stage_objects_complete_pickup_events_and_sample_signature() {
    let root = workspace_fixture("stage-objects");
    for (name, source) in [
        (
            "stage_objects.xr",
            include_str!("../../xrack/ui/stage_objects.xr"),
        ),
        (
            "tile_level.xr",
            include_str!("../../xrack/ui/tile_level.xr"),
        ),
        (
            "tile_stage.xr",
            include_str!("../../xrack/ui/tile_stage.xr"),
        ),
        (
            "tile_world3d.xr",
            include_str!("../../xrack/ui/tile_world3d.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameStageOb| } from "stage_objects.xr"; component App inherits Window {}"#,
            "GameStageObjects",
        ),
        (
            r#"import { StageObjectEventKind } from "stage_objects.xr"; component App inherits Window { property <StageObjectEventKind> kind: StageObjectEventKind::Pick|; }"#,
            "PickedUp",
        ),
        (
            r#"import { StageObjectEvent } from "stage_objects.xr"; component App inherits Window { property <StageObjectEvent> event; property <string> item <- root.event.marker.ta|; }"#,
            "tag",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameStageObjects as Objects } from "stage_objects.xr"; component App inherits Window { objects := Objects {} Button { clicked => { objects.sample("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "sample(actors: [StageActorCell]) -> StageObjectStep"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tile_stage_navigator_completes_ground_motion_and_route_state() {
    let root = workspace_fixture("tile-stage-navigator");
    for (name, source) in [
        (
            "stage_player.xr",
            include_str!("../../xrack/ui/stage_player.xr"),
        ),
        (
            "stage_objects.xr",
            include_str!("../../xrack/ui/stage_objects.xr"),
        ),
        (
            "tile_stage.xr",
            include_str!("../../xrack/ui/tile_stage.xr"),
        ),
        (
            "tile_world3d.xr",
            include_str!("../../xrack/ui/tile_world3d.xr"),
        ),
        (
            "stage_navigation.xr",
            include_str!("../../xrack/ui/stage_navigation.xr"),
        ),
        (
            "navigation_mesh.xr",
            include_str!("../../xrack/ui/navigation_mesh.xr"),
        ),
        (
            "tile_level.xr",
            include_str!("../../xrack/ui/tile_level.xr"),
        ),
        ("game3d.xr", include_str!("../../xrack/ui/game3d.xr")),
        (
            "crowd_motion.xr",
            include_str!("../../xrack/ui/crowd_motion.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { TileStageNav| } from "stage_navigation.xr"; component App inherits Window {}"#,
            "TileStageNavigator3D",
        ),
        (
            r#"import { TileStageNavigator3D as Guide } from "stage_navigation.xr"; component App inherits Window { pilot := Guide {} Button { clicked => { pilot.ground-st| } } }"#,
            "ground-steer",
        ),
        (
            r#"import { TileStageTravelState3D as Travel } from "stage_navigation.xr"; component App inherits Window { property <Travel> state: Travel::Unre|; }"#,
            "Unreachable",
        ),
        (
            r#"import { TileStagePla| } from "stage_player.xr"; component App inherits Window {}"#,
            "TileStagePlayer",
        ),
        (
            r#"import { TileStagePlayer as Player } from "stage_player.xr"; component App inherits Player { atlas-mar| }"#,
            "atlas-margin",
        ),
        (
            r#"import { TileStagePlayer as Player } from "stage_player.xr"; component App inherits Player { travel-c| }"#,
            "travel-costs",
        ),
        (
            r#"import { TileStageNavigator3D as Guide } from "stage_navigation.xr"; component App inherits Window { Guide { cost-rev| } }"#,
            "cost-revision",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(items.iter().any(|item| item["label"] == label), "{items:?}");
    }
    let source = r#"import { TileStageNavigator3D } from "stage_navigation.xr"; component App inherits Window { pilot := TileStageNavigator3D {} Button { clicked => { pilot.ground-steer("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "ground-steer(feet: point3d, seconds: float) -> vector3d"
    );
    let atlas = root.join("atlas.png");
    std::fs::write(&atlas, []).unwrap();
    let source = r#"import { TileStagePlayer } from "stage_player.xr"; component ImportedStage inherits TileStagePlayer { art-atlas: @image-url("at|"); }"#;
    let items = complete_in(source, Some(&workspace));
    assert!(items.iter().any(|item| item["label"] == "atlas.png"));
    let links = completion::document_links(&source.replace("at|", "atlas.png"), &workspace);
    let atlas_uri = workspace.uri(&atlas).unwrap();
    assert!(
        links
            .as_array()
            .unwrap()
            .iter()
            .any(|link| link["target"] == atlas_uri)
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tile_stage_completes_marker_types_placement_fields_and_edit_signatures() {
    let root = workspace_fixture("tile-stage");
    for (name, source) in [
        (
            "tile_level.xr",
            include_str!("../../xrack/ui/tile_level.xr"),
        ),
        (
            "tile_stage.xr",
            include_str!("../../xrack/ui/tile_stage.xr"),
        ),
        (
            "tile_world3d.xr",
            include_str!("../../xrack/ui/tile_world3d.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { TileStageCo| } from "tile_stage.xr"; component App inherits Window {}"#,
            "TileStageCodec",
        ),
        (
            r#"import { TileStageLayerV| } from "tile_stage.xr"; component App inherits Window {}"#,
            "TileStageLayerView2D",
        ),
        (
            r#"import { TileStageLayerPlane } from "tile_stage.xr"; component App inherits Window { property <TileStageLayerPlane> layer: TileStageLayerPlane::Ab|; }"#,
            "Above",
        ),
        (
            r#"import { TileStageCom| } from "tile_stage.xr"; component App inherits Window {}"#,
            "TileStageCommand",
        ),
        (
            r#"import { TileStageCommand } from "tile_stage.xr"; component App inherits Window { property <TileStageCommand> command: TileStageCommand::PutM|; }"#,
            "PutMarker",
        ),
        (
            r#"import { TileStageCommand } from "tile_stage.xr"; component App inherits Window { property <TileStageCommand> command: TileStageCommand::PaintT|; }"#,
            "PaintTransformedLayer",
        ),
        (
            r#"import { TileStage3D as Workshop } from "tile_stage.xr"; component App inherits Window { yard := Workshop { history-lim| } }"#,
            "history-limit",
        ),
        (
            r#"import { TileMarkerKind } from "tile_stage.xr"; component App inherits Window { property <TileMarkerKind> role: TileMarkerKind::Wayp|; }"#,
            "Waypoint",
        ),
        (
            r#"import { TileStagePlacement } from "tile_stage.xr"; component App inherits Window { property <TileStagePlacement> plan; property <int> cell <- root.plan.marker.ce|; }"#,
            "cell",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { TileStage3D as Workshop } from "tile_stage.xr"; component App inherits Window { yard := Workshop {} Button { clicked => { yard.move-marker("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "move-marker(id: string, cell: int) -> TileStageEdit"
    );
    let source = r#"import { TileStage3D as Workshop } from "tile_stage.xr"; component App inherits Window { yard := Workshop {} Button { clicked => { yard.edit("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "edit(commands: [TileStageCommand]) -> TileStageEdit"
    );
    let source = r#"import { TileStageCodec } from "tile_stage.xr"; component App inherits Window { codec := TileStageCodec {} Button { clicked => { codec.encode-with-layers("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "encode-with-layers(stage: TileStage, layers: [TileStageLayer]) -> string"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tile_world_completes_physically_editable_tile_maps() {
    let root = workspace_fixture("tile-world");
    for (name, source) in [
        (
            "tile_level.xr",
            include_str!("../../xrack/ui/tile_level.xr"),
        ),
        (
            "tile_world3d.xr",
            include_str!("../../xrack/ui/tile_world3d.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { TileWorld3| } from "tile_world3d.xr"; component App inherits Window {}"#,
            "TileWorld3D",
        ),
        (
            r#"import { TileWorldResult } from "tile_world3d.xr"; component App inherits Window { property <TileWorldResult> result: TileWorldResult::RouteBlo|; }"#,
            "RouteBlocked",
        ),
        (
            r#"import { TileWorld3D as Yard } from "tile_world3d.xr"; component App inherits Window { yard := Yard {} property <[int]> route <- yard.rou|; }"#,
            "route",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { TileWorld3D as Yard } from "tile_world3d.xr"; component App inherits Window { yard := Yard {} Button { clicked => { yard.set-wall("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "set-wall(index: int, blocked: bool) -> TileWorldResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn replay_archive_completes_document_and_decode_signature() {
    let root = workspace_fixture("replay-archive");
    for (name, source) in [
        (
            "checkpoints.xr",
            include_str!("../../xrack/ui/checkpoints.xr"),
        ),
        (
            "command_replay.xr",
            include_str!("../../xrack/ui/command_replay.xr"),
        ),
        ("game_save.xr", include_str!("../../xrack/ui/game_save.xr")),
        ("inventory.xr", include_str!("../../xrack/ui/inventory.xr")),
        (
            "objectives.xr",
            include_str!("../../xrack/ui/objectives.xr"),
        ),
        (
            "replay_archive.xr",
            include_str!("../../xrack/ui/replay_archive.xr"),
        ),
        (
            "replay_audit.xr",
            include_str!("../../xrack/ui/replay_audit.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameReplayArchiveCo| } from "replay_archive.xr"; component App inherits Window {}"#,
            "GameReplayArchiveCodec",
        ),
        (
            r#"import { ReplayArchiveDocument } from "replay_archive.xr"; component App inherits Window { property <ReplayArchiveDocument> result; property <int> ticks <- root.result.archive.tape.tic|; }"#,
            "ticks",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameReplayArchiveCodec as Archive } from "replay_archive.xr"; component App inherits Window { file := Archive {} Button { clicked => { file.decode("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "decode(tokens: [string]) -> ReplayArchiveDocument"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn replay_audit_completes_status_field_and_verify_signature() {
    let root = workspace_fixture("replay-audit");
    for (name, source) in [
        (
            "checkpoints.xr",
            include_str!("../../xrack/ui/checkpoints.xr"),
        ),
        (
            "replay_audit.xr",
            include_str!("../../xrack/ui/replay_audit.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameReplayAu| } from "replay_audit.xr"; component App inherits Window {}"#,
            "GameReplayAudit",
        ),
        (
            r#"import { ReplayDifferenceKind } from "replay_audit.xr"; component App inherits Window { property <ReplayDifferenceKind> issue: ReplayDifferenceKind::ChangedFi|; }"#,
            "ChangedField",
        ),
        (
            r#"import { GameReplayAudit } from "replay_audit.xr"; component App inherits Window { audit := GameReplayAudit { diver| } }"#,
            "diverged",
        ),
        (
            r#"import { GameReplayAudit } from "replay_audit.xr"; component App inherits Window { audit := GameReplayAudit {} property <string> key <- audit.difference.ke|; }"#,
            "key",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameReplayAudit as Audit } from "replay_audit.xr"; component App inherits Window { audit := Audit {} Button { clicked => { audit.verify("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "verify(tick: int, fields: [CheckpointField]) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn command_replay_module_completes_payloads_simulation_flags_and_snapshot_signatures() {
    let root = workspace_fixture("game-command-replay-completion");
    std::fs::write(
        root.join("command_replay.xr"),
        include_str!("../../xrack/ui/command_replay.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameCommandCo| } from "command_replay.xr"; component App inherits Window {}"#,
            "GameCommandCodec",
        ),
        (
            r#"component App inherits Window { property <[string]> lines <- Strings.sp|; }"#,
            "split",
        ),
        (
            r#"component App inherits Window { property <string> joined <- Strings.jo|; }"#,
            "join",
        ),
        (
            r#"import { GameCommandR| } from "command_replay.xr"; component App inherits Window {}"#,
            "GameCommandReplay",
        ),
        (
            r#"import { GameCommandValue } from "command_replay.xr"; component App inherits Window { property <GameCommandValue> where: GameCommandValue::At3|; }"#,
            "At3D",
        ),
        (
            r#"import { GameCommandReplay as Tape } from "command_replay.xr"; component App inherits Window { tape := Tape {} Button { clicked => { tape.bra|; } } }"#,
            "branch",
        ),
        (
            r#"import { GameCommandReplay as Tape } from "command_replay.xr"; component App inherits Window { tape := Tape {} Button { clicked => { let frame = tape.step(); debug(frame.simu|); } } }"#,
            "simulate",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    for (source, expected) in [
        (
            r#"import { GameCommandReplay as Tape } from "command_replay.xr"; component App inherits Window { tape := Tape {} Button { clicked => { tape.load("#,
            "load(tape: GameCommandTape) -> bool",
        ),
        (
            r#"import { GameCommandReplay as Tape } from "command_replay.xr"; component App inherits Window { tape := Tape {} Button { clicked => { tape.branch("#,
            "branch() -> bool",
        ),
        (
            r#"import { GameCommandCodec as Codec } from "command_replay.xr"; component App inherits Window { codec := Codec {} Button { clicked => { codec.decode("#,
            "decode(text: string) -> GameCommandDocument",
        ),
        (
            r#"component App inherits Window { property <string> joined <- Strings.join("#,
            "Strings.join(fields: [string], separator: string) -> string",
        ),
    ] {
        let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
        assert_eq!(help["signatures"][0]["label"], expected, "{source}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tile_level_module_completes_map_types_codec_options_and_decode_signature() {
    let root = workspace_fixture("tile-level-completion");
    std::fs::write(
        root.join("tile_level.xr"),
        include_str!("../../xrack/ui/tile_level.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { TileLevelCo| } from "tile_level.xr"; component App inherits Window {}"#,
            "TileLevelCodec",
        ),
        (
            r#"import { TileLevelCodec as Map } from "tile_level.xr"; component App inherits Window { codec := Map { require-r| } }"#,
            "require-route",
        ),
        (
            r#"import { TileLevelIssue } from "tile_level.xr"; component App inherits Window { property <TileLevelIssue> issue: TileLevelIssue::Unr|; }"#,
            "Unreachable",
        ),
        (
            r#"import { TileLevelCodec } from "tile_level.xr"; component App inherits Window { codec := TileLevelCodec {} Button { clicked => { let map = codec.decode("S G"); debug(map.le|); } } }"#,
            "level",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { TileLevelCodec as Map } from "tile_level.xr"; component App inherits Window { codec := Map {} Button { clicked => { codec.decode("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "decode(text: string) -> TileLevelDocument"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn build_grid_completes_footprints_route_results_and_placement_signature() {
    let root = workspace_fixture("tile-build-grid-completion");
    std::fs::write(
        root.join("build_grid.xr"),
        include_str!("../../xrack/ui/build_grid.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { TileBui| } from "build_grid.xr"; component App inherits Window {}"#,
            "TileBuildGrid",
        ),
        (
            r#"import { GridBuilding } from "build_grid.xr"; component App inherits Window { property <GridBuilding> tower: GridBuilding { wid| }; }"#,
            "width",
        ),
        (
            r#"import { GridBuildResult } from "build_grid.xr"; component App inherits Window { property <GridBuildResult> result: GridBuildResult::Unrea|; }"#,
            "Unreachable",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { TileBuildGrid as Board } from "build_grid.xr"; component App inherits Window { grid := Board {} Button { clicked => { grid.place("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "place(building: GridBuilding, live-routes: [GridRoute]) -> GridBuildResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn projectile_module_completes_tracking_and_impact_callbacks() {
    let root = workspace_fixture("game-projectiles-completion");
    for (name, source) in [
        (
            "projectiles.xr",
            include_str!("../../xrack/ui/projectiles.xr"),
        ),
        ("health.xr", include_str!("../../xrack/ui/health.xr")),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameProje| } from "projectiles.xr"; component App inherits Window {}"#,
            "GameProjectiles",
        ),
        (
            r#"import { GameProjectiles as Flight } from "projectiles.xr"; component App inherits Window { Flight { target-sta| } }"#,
            "target-state",
        ),
        (
            r#"import { GameProjectiles as Flight } from "projectiles.xr"; component App inherits Window { Flight { impacted(shot) => { debug(shot.launch.tar|); } } }"#,
            "target",
        ),
        (
            r#"import { ProjectileEnd } from "projectiles.xr"; component App inherits Window { property <ProjectileEnd> reason: ProjectileEnd::Bloc|; }"#,
            "Blocked",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameProjectiles as Flight } from "projectiles.xr"; component App inherits Window { flight := Flight {} Button { clicked => { flight.launch("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "launch(spec: ProjectileLaunch) -> string"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn turret_module_completes_selectors_shot_fields_and_configuration() {
    let root = workspace_fixture("game-turrets-completion");
    for (name, source) in [
        ("turret.xr", include_str!("../../xrack/ui/turret.xr")),
        ("health.xr", include_str!("../../xrack/ui/health.xr")),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameTur| } from "turret.xr"; component App inherits Window {}"#,
            "GameTurrets",
        ),
        (
            r#"import { GameTurrets as Battery } from "turret.xr"; component App inherits Window { Battery { fired(shot) => { debug(shot.tar|); } } }"#,
            "target",
        ),
        (
            r#"import { TurretPriority } from "turret.xr"; component App inherits Window { property <TurretPriority> priority: TurretPriority::Front|; }"#,
            "Frontmost",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameTurrets as Battery } from "turret.xr"; component App inherits Window { battery := Battery {} Button { clicked => { battery.configure("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "configure(spec: TurretSpec) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn audio_zones_complete_spatial_shapes_and_zone_configuration() {
    let root = workspace_fixture("audio-zones");
    std::fs::write(
        root.join("audio_zones.xr"),
        include_str!("../../xrack/ui/audio_zones.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameAudioZo| } from "audio_zones.xr"; component App inherits Window {}"#,
            "GameAudioZones",
        ),
        (
            r#"import { AudioZoneShape } from "audio_zones.xr"; component App inherits Window { property <AudioZoneShape> shape: AudioZoneShape::Cir|; }"#,
            "Circle",
        ),
        (
            r#"import { AudioZone } from "audio_zones.xr"; component App inherits Window { property <AudioZone> zone: AudioZone { low-pass-cu| }; }"#,
            "low-pass-cutoff",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameAudioZones as Zones } from "audio_zones.xr"; component App inherits Window { zones := Zones {} Button { clicked => { zones.configure("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "configure(zones: [AudioZone]) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn chunk_world_save_completes_archive_bindings_and_encode_signature() {
    let root = workspace_fixture("chunk-save");
    for (name, source) in [
        (
            "chunk_save.xr",
            include_str!("../../xrack/ui/chunk_save.xr"),
        ),
        (
            "checkpoints.xr",
            include_str!("../../xrack/ui/checkpoints.xr"),
        ),
        ("game_save.xr", include_str!("../../xrack/ui/game_save.xr")),
        ("inventory.xr", include_str!("../../xrack/ui/inventory.xr")),
        (
            "objectives.xr",
            include_str!("../../xrack/ui/objectives.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { ChunkWorldSaveC| } from "chunk_save.xr"; component App inherits Window {}"#,
            "ChunkWorldSaveCodec",
        ),
        (
            r#"import { ChunkWorldSave as Save } from "chunk_save.xr"; component App inherits Window { property <Save> state: Save { check| }; }"#,
            "checkpoints",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { ChunkWorldSaveCodec as Archive } from "chunk_save.xr"; component App inherits Window { codec := Archive {} Button { clicked => { codec.encode("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "encode(world: string, spawn: CheckpointSpawn, checkpoints: [CheckpointSnapshot]) -> [string]"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn scene_navigation_completes_imported_planner_and_route_fields() {
    let root = workspace_fixture("scene-navigation");
    for (name, source) in [
        (
            "scene_navigation.xr",
            include_str!("../../xrack/ui/scene_navigation.xr"),
        ),
        ("game3d.xr", include_str!("../../xrack/ui/game3d.xr")),
        (
            "crowd_motion.xr",
            include_str!("../../xrack/ui/crowd_motion.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { SceneNav| } from "scene_navigation.xr"; component App inherits Window {}"#,
            "SceneNavigationGrid3D",
        ),
        (
            r#"import { SceneNavigationGrid3D as Grid } from "scene_navigation.xr"; component App inherits Window { grid := Grid { probe-| } }"#,
            "probe-depth",
        ),
        (
            r#"import { SceneNavigationGrid3D as Grid } from "scene_navigation.xr"; component App inherits Window { grid := Grid { max-fl| } }"#,
            "max-floors",
        ),
        (
            r#"import { SceneRoute3D as Route } from "scene_navigation.xr"; component App inherits Window { property <Route> route; property <bool> ready <- root.route.com|; }"#,
            "complete",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { SceneNavigationGrid3D as Grid } from "scene_navigation.xr"; component App inherits Window { grid := Grid {} Button { clicked => { grid.plan("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "plan(from: point3d, to: point3d, allow-partial: bool) -> SceneRoute3D"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn chunk_walker_completes_terrain_and_boundary_state() {
    let root = workspace_fixture("chunk-walker");
    for (name, source) in [
        (
            "chunk_walker.xr",
            include_str!("../../xrack/ui/chunk_walker.xr"),
        ),
        (
            "chunk_stream.xr",
            include_str!("../../xrack/ui/chunk_stream.xr"),
        ),
        (
            "checkpoints.xr",
            include_str!("../../xrack/ui/checkpoints.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { ChunkWalk| } from "chunk_walker.xr"; component App inherits Window {}"#,
            "ChunkWalker3D",
        ),
        (
            r#"import { ChunkWalker3D as Walker } from "chunk_walker.xr"; component App inherits Window { rider := Walker { terr| } }"#,
            "terrain",
        ),
        (
            r#"import { ChunkWalker3D as Walker } from "chunk_walker.xr"; component App inherits Window { rider := Walker {} property <bool> delayed <- rider.wait|; }"#,
            "waiting",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { ChunkWalker3D as Walker } from "chunk_walker.xr"; component App inherits Window { rider := Walker {} Button { clicked => { rider.walk("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "walk(dx: float, dz: float) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn chunk_mesh_completes_reader_bindings_revision_and_result_variants() {
    let root = workspace_fixture("chunk-mesh");
    for (name, source) in [
        (
            "chunk_mesh.xr",
            include_str!("../../xrack/ui/chunk_mesh.xr"),
        ),
        (
            "chunk_stream.xr",
            include_str!("../../xrack/ui/chunk_stream.xr"),
        ),
        (
            "checkpoints.xr",
            include_str!("../../xrack/ui/checkpoints.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { ChunkMeshSl| } from "chunk_mesh.xr"; component App inherits Window {}"#,
            "ChunkMeshSlot3D",
        ),
        (
            r#"import { ChunkMeshResult as Result } from "chunk_mesh.xr"; component App inherits Window { property <Result> outcome: Result::Re|; }"#,
            "Ready",
        ),
        (
            r#"component App inherits Window { importer := MeshLoader3D {} property <int> token <- importer.request-rev|; }"#,
            "request-revision",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { ChunkMeshSlot3D as Slot } from "chunk_mesh.xr"; component App inherits Window { loader := Slot {} Button { clicked => { loader.start("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "start(request: ChunkTicket, source: string) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn chunk_stream_completes_focus_settings_and_ticketed_plan() {
    let root = workspace_fixture("chunk-stream");
    for (name, source) in [
        (
            "chunk_stream.xr",
            include_str!("../../xrack/ui/chunk_stream.xr"),
        ),
        (
            "checkpoints.xr",
            include_str!("../../xrack/ui/checkpoints.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameChunkSt| } from "chunk_stream.xr"; component App inherits Window {}"#,
            "GameChunkStream",
        ),
        (
            r#"import { ChunkFocus as Focus } from "chunk_stream.xr"; component App inherits Window { property <Focus> target: Focus::Spa|; }"#,
            "Spatial",
        ),
        (
            r#"import { ChunkTicket } from "chunk_stream.xr"; component App inherits Window { property <ChunkTicket> request: ChunkTicket { coord| }; }"#,
            "coordinate",
        ),
        (
            r#"import { GameChunkStream as Stream } from "chunk_stream.xr"; component App inherits Window { sectors := Stream { retain-r| } }"#,
            "retain-radius",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameChunkStream as Stream } from "chunk_stream.xr"; component App inherits Window { sectors := Stream {} Button { clicked => { sectors.plan("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "plan(focus: ChunkFocus) -> ChunkPlan"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_circuit_completes_rules_pressure_thresholds_and_step_signature() {
    let root = workspace_fixture("game-circuit");
    std::fs::write(
        root.join("game_circuit.xr"),
        include_str!("../../xrack/ui/game_circuit.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameCir| } from "game_circuit.xr"; component App inherits Window {}"#,
            "GameCircuit",
        ),
        (
            r#"import { CircuitRule as Rule } from "game_circuit.xr"; component App inherits Window { property <Rule> mode: Rule::AtL|; }"#,
            "AtLeast",
        ),
        (
            r#"import { CircuitNode } from "game_circuit.xr"; component App inherits Window { property <CircuitNode> node: CircuitNode { inp| }; }"#,
            "inputs",
        ),
        (
            r#"import { PhysicsPressurePlate as Plate } from "game_circuit.xr"; component App inherits Window { plate := Plate { release-a| } }"#,
            "release-at",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameCircuit as Circuit } from "game_circuit.xr"; component App inherits Window { relay := Circuit {} Button { clicked => { relay.step("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "step(inputs: [CircuitSignal]) -> CircuitStep"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn physics_grab_completes_controls_and_typed_planar_advance() {
    let root = workspace_fixture("physics-grab");
    std::fs::write(
        root.join("physics_grab.xr"),
        include_str!("../../xrack/ui/physics_grab.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { PhysicsGrab2| } from "physics_grab.xr"; component App inherits Window {}"#,
            "PhysicsGrab2D",
        ),
        (
            r#"import { PhysicsGrab3D as Grip } from "physics_grab.xr"; component App inherits Window { hold := Grip { damp| } }"#,
            "damping-ratio",
        ),
        (
            r#"import { PhysicsGrabResult as Result } from "physics_grab.xr"; component App inherits Window { property <Result> value: Result::AlreadyD|; }"#,
            "AlreadyDriven",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { PhysicsGrab2D as Grip } from "physics_grab.xr"; component App inherits Window { hold := Grip {} Button { clicked => { hold.advance("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "advance(ticket: int, target: point2d, seconds: float) -> PhysicsGrabResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_maze_completes_typed_options_and_cross_module_generation() {
    let root = workspace_fixture("game-maze");
    for (name, source) in [
        ("game_maze.xr", include_str!("../../xrack/ui/game_maze.xr")),
        (
            "game_random.xr",
            include_str!("../../xrack/ui/game_random.xr"),
        ),
        (
            "tile_level.xr",
            include_str!("../../xrack/ui/tile_level.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameMa| } from "game_maze.xr"; component App inherits Window {}"#,
            "GameMaze",
        ),
        (
            r#"import { MazeOptions as Options } from "game_maze.xr"; component App inherits Window { property <Options> options: Options { rooms-w| }; }"#,
            "rooms-wide",
        ),
        (
            r#"import { MazeIssue } from "game_maze.xr"; component App inherits Window { property <MazeIssue> issue: MazeIssue::Dim|; }"#,
            "Dimensions",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameMaze as Maze } from "game_maze.xr"; component App inherits Window { maze := Maze {} Button { clicked => { maze.generate("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "generate(options: MazeOptions) -> MazeResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn spawn_pool_completes_requests_lifetimes_and_aliased_spawns() {
    let root = workspace_fixture("spawn-pool");
    std::fs::write(
        root.join("spawn_pool.xr"),
        include_str!("../../xrack/ui/spawn_pool.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameSpawnPo| } from "spawn_pool.xr"; component App inherits Window {}"#,
            "GameSpawnPool",
        ),
        (
            r#"import { GameSpawnRequest as Request } from "spawn_pool.xr"; component App inherits Window { property <Request> note: Request { lif| }; }"#,
            "lifetime",
        ),
        (
            r#"import { GameSpawnPool as Pool } from "spawn_pool.xr"; component App inherits Window { pool := Pool {} property <int> count <- pool.active-co|; }"#,
            "active-count",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameSpawnPool as Pool } from "spawn_pool.xr"; component App inherits Window { pool := Pool {} Button { clicked => { pool.spawn("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "spawn(request: GameSpawnRequest) -> GameSpawnHandle"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn camera_sequence_completes_typed_keyframes_and_aliased_playback() {
    let root = workspace_fixture("camera-sequence");
    std::fs::write(
        root.join("camera_sequence.xr"),
        include_str!("../../xrack/ui/camera_sequence.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameCameraSe| } from "camera_sequence.xr"; component App inherits Window {}"#,
            "GameCameraSequence",
        ),
        (
            r#"import { CameraSequenceKey } from "camera_sequence.xr"; component App inherits Window { property <CameraSequenceKey> key: CameraSequenceKey { cu| }; }"#,
            "cue",
        ),
        (
            r#"import { CameraSequenceCurve as Curve } from "camera_sequence.xr"; component App inherits Window { property <Curve> curve: Curve::Smo|; }"#,
            "Smooth",
        ),
        (
            r#"import { GameCameraSequence as Reel } from "camera_sequence.xr"; component App inherits Window { reel := Reel {} property <float> time <- reel.prog|; }"#,
            "progress",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameCameraSequence as Reel } from "camera_sequence.xr"; component App inherits Window { reel := Reel {} Button { clicked => { reel.start("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "start(keys: [CameraSequenceKey]) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_controls_complete_keyboard_bindings_and_profile_capture() {
    let root = workspace_fixture("game-controls");
    for (name, source) in [
        (
            "game_controls.xr",
            include_str!("../../xrack/ui/game_controls.xr"),
        ),
        ("game_save.xr", include_str!("../../xrack/ui/game_save.xr")),
        ("inventory.xr", include_str!("../../xrack/ui/inventory.xr")),
        (
            "objectives.xr",
            include_str!("../../xrack/ui/objectives.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameKeyboardMa| } from "game_controls.xr"; component App inherits Window {}"#,
            "GameKeyboardMapper",
        ),
        (
            r#"import { GameKeyBinding } from "game_controls.xr"; component App inherits Window { property <GameKeyBinding> binding: GameKeyBinding { ac| }; }"#,
            "action",
        ),
        (
            r#"import { GameKeyboardMapper } from "game_controls.xr"; component App inherits Window { keys := GameKeyboardMapper {} property <string> conflict <- keys.conflic|; }"#,
            "conflicting-action",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameKeyboardMapper as Keyboard } from "game_controls.xr"; component App inherits Window { keys := Keyboard {} FocusScope { capture-key-pressed(event) => { keys.capture("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "capture(event: keyevent) -> EventResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn stage_encounter_completes_named_spawn_and_admission_signatures() {
    let root = workspace_fixture("stage-encounter");
    for (name, source) in [
        ("encounter.xr", include_str!("../../xrack/ui/encounter.xr")),
        (
            "stage_encounter.xr",
            include_str!("../../xrack/ui/stage_encounter.xr"),
        ),
        (
            "tile_level.xr",
            include_str!("../../xrack/ui/tile_level.xr"),
        ),
        (
            "tile_stage.xr",
            include_str!("../../xrack/ui/tile_stage.xr"),
        ),
        (
            "tile_world3d.xr",
            include_str!("../../xrack/ui/tile_world3d.xr"),
        ),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameStageEn| } from "stage_encounter.xr"; component App inherits Window {}"#,
            "GameStageEncounter",
        ),
        (
            r#"import { StageSpawn } from "stage_encounter.xr"; component App inherits Window { property <StageSpawn> birth: StageSpawn { mark| }; }"#,
            "marker",
        ),
        (
            r#"import { GameStageEncounter } from "stage_encounter.xr"; component App inherits Window { launch := GameStageEncounter { can-sp| } }"#,
            "can-spawn",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { EncounterRetirement } from "encounter.xr"; import { GameStageEncounter as Queue } from "stage_encounter.xr"; component App inherits Window { queue := Queue {} Button { clicked => { queue.retire("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "retire(ticket: int, id: string, reason: EncounterRetirement) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn encounter_module_completes_wave_models_spawn_handlers_and_retirement() {
    let root = workspace_fixture("game-encounter-completion");
    std::fs::write(
        root.join("encounter.xr"),
        include_str!("../../xrack/ui/encounter.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameEnc| } from "encounter.xr"; component App inherits Window {}"#,
            "GameEncounter",
        ),
        (
            r#"import { EncounterWave } from "encounter.xr"; component App inherits Window { property <EncounterWave> wave: EncounterWave { spa| }; }"#,
            "spawns",
        ),
        (
            r#"import { GameEncounter as Waves } from "encounter.xr"; component App inherits Window { Waves { spaw| } }"#,
            "spawned",
        ),
        (
            r#"import { GameEncounter as Waves } from "encounter.xr"; component App inherits Window { Waves { spawned(actor) => { debug(actor.wa|); } } }"#,
            "wave",
        ),
        (
            r#"import { EncounterPosition } from "encounter.xr"; component App inherits Window { property <EncounterPosition> at: EncounterPosition::At3|; }"#,
            "At3D",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameEncounter as Waves } from "encounter.xr"; component App inherits Window { encounter := Waves {} Button { clicked => { encounter.retire("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "retire(ticket: int, id: string, reason: EncounterRetirement) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn attack_module_completes_hit_handlers_targets_and_contact_signature() {
    let root = workspace_fixture("game-attack-completion");
    for (name, source) in [
        ("attack.xr", include_str!("../../xrack/ui/attack.xr")),
        ("health.xr", include_str!("../../xrack/ui/health.xr")),
    ] {
        std::fs::write(root.join(name), source).unwrap();
    }
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameAt| } from "attack.xr"; component App inherits Window {}"#,
            "GameAttack",
        ),
        (
            r#"import { GameAttack as Swing } from "attack.xr"; component App inherits Window { Swing { hi| } }"#,
            "hit",
        ),
        (
            r#"import { GameAttack as Swing } from "attack.xr"; component App inherits Window { Swing { hit(strike) => { debug(strike.target.te|); } } }"#,
            "team",
        ),
        (
            r#"import { AttackSpec } from "attack.xr"; component App inherits Window { property <AttackSpec> config: AttackSpec { active-t| }; }"#,
            "active-time",
        ),
        (
            r#"import { GameAttack as Swing } from "attack.xr"; component App inherits Window { swing := Swing {} Button { clicked => { swing.begin-mar| } } }"#,
            "begin-marked",
        ),
        (
            r#"import { AttackMarkerTrack } from "attack.xr"; component App inherits Window { property <AttackMarkerTrack> track: AttackMarkerTrack { close-mar| }; }"#,
            "close-marker",
        ),
        (
            r#"import { AttackMarkerResult as Result } from "attack.xr"; component App inherits Window { property <Result> marker: Result::Ope|; }"#,
            "Opened",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameAttack as Swing } from "attack.xr"; component App inherits Window { swing := Swing {} Button { clicked => { swing.contact("#;
    let signature = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        signature["signatures"][0]["label"],
        "contact(ticket: int, target: AttackTarget) -> AttackContact"
    );
    for (method, expected) in [
        (
            "begin-marked",
            "begin-marked(action: AttackAction, track: AttackMarkerTrack) -> int",
        ),
        (
            "animation-marker",
            "animation-marker(ticket: int, clip: string, name: string, position: float) -> AttackMarkerResult",
        ),
    ] {
        let source = source.replace("swing.contact(", &format!("swing.{method}("));
        let signature = completion::signature_help(&source, (0, source.len()), Some(&workspace));
        assert_eq!(signature["signatures"][0]["label"], expected);
    }
    let source = r#"import { AttackPhase as Phase } from "attack.xr";
enum Move { Wait, Dash }
component App inherits Window {
    in property <Phase> phase: Phase::Active;
    in property <Move> move: Move::Dash;
    in property <Move> incomplete: Move::Unknown;
}"#;
    let tokens = completion::query(
        "textDocument/semanticTokens/full",
        &uri,
        source,
        None,
        Some(&workspace),
    );
    let legend = completion::legend();
    let positions = analysis::Source::new(source);
    let mut previous = (0, 0);
    let tokens = tokens["data"].as_array().unwrap();
    let mut resolved = Vec::new();
    for token in tokens.chunks_exact(5) {
        let number = |i: usize| token[i].as_u64().unwrap() as usize;
        let lines = number(0);
        previous.0 += lines;
        previous.1 = if lines == 0 {
            previous.1 + number(1)
        } else {
            number(1)
        };
        let start = positions.offset_at(previous.0, previous.1).unwrap();
        let end = positions
            .offset_at(previous.0, previous.1 + number(2))
            .unwrap();
        resolved.push((
            &source[start..end],
            legend["tokenTypes"][number(3)].as_str().unwrap(),
            number(4),
        ));
    }
    for expected in [
        ("Phase", "enum", 0),
        ("Active", "enumMember", 0),
        ("Dash", "enumMember", 1),
        ("Dash", "enumMember", 0),
    ] {
        assert!(resolved.contains(&expected), "{expected:?}: {resolved:?}");
    }
    assert!(
        resolved
            .iter()
            .all(|(name, kind, _)| *name != "Unknown" || *kind != "enumMember")
    );
    let variant = source.find("Phase::Active").unwrap() + "Phase::".len() + 2;
    let module = workspace.uri(&root.join("attack.xr")).unwrap();
    assert_eq!(
        completion::query(
            "textDocument/definition",
            &uri,
            source,
            Some(positions.coordinates(variant)),
            Some(&workspace),
        ),
        location_at(
            &module,
            &include_str!("../../xrack/ui/attack.xr").replace("Windup, Active", "Windup, |Active"),
            "Active"
        ),
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn health_module_completes_damage_handlers_enum_variants_and_snapshot_fields() {
    let root = workspace_fixture("game-health-completion");
    std::fs::write(
        root.join("health.xr"),
        include_str!("../../xrack/ui/health.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameHea| } from "health.xr"; component App inherits Window {}"#,
            "GameHealth",
        ),
        (
            r#"import { GameHealth as Health } from "health.xr"; component App inherits Window { Health { damag| } }"#,
            "damaged",
        ),
        (
            r#"import { GameHealth as Health } from "health.xr"; component App inherits Window { hp := Health {} out property <int> left <- hp.state.shi|; }"#,
            "shield",
        ),
        (
            r#"import { GameHealthP| } from "health.xr"; component App inherits Window {}"#,
            "GameHealthPool",
        ),
        (
            r#"import { GameHealthPool as Roster } from "health.xr"; component App inherits Window { hp := Roster {} Button { clicked => { hp.regi| } } }"#,
            "register",
        ),
        (
            r#"import { GameHealthPool as Roster } from "health.xr"; component App inherits Window { Roster { damaged(id, report) => { debug(report.remaining.shi|); } } }"#,
            "shield",
        ),
        (
            r#"import { DamageMode } from "health.xr"; component App inherits Window { property <DamageMode> mode: DamageMode::Byp|; }"#,
            "BypassShield",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameHealth as Health } from "health.xr"; component App inherits Window { hp := Health {} Button { clicked => { hp.apply-damage("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "apply-damage(amount: int, mode: DamageMode, source: string) -> DamageReport"
    );
    let source = source.replace("GameHealth as Health", "GameHealthPool as Health");
    let help = completion::signature_help(&source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "apply-damage(id: string, amount: int, mode: DamageMode, source: string) -> DamageReport"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn campaign_module_completes_level_types_and_ticketed_events() {
    let root = workspace_fixture("campaign-module-completion");
    std::fs::write(
        root.join("campaign.xr"),
        include_str!("../../xrack/ui/campaign.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameLe| } from "campaign.xr"; component App inherits Window {}"#,
            "GameLevel",
        ),
        (
            r#"import { GameCampaign as Flow } from "campaign.xr"; component App inherits Window { Flow { enter| } }"#,
            "entered",
        ),
        (
            r#"import { GameCampaign as Flow } from "campaign.xr"; component App inherits Window { Flow { level-cl| } }"#,
            "level-cleared",
        ),
        (
            r#"import { GameCampaign as Flow } from "campaign.xr"; component App inherits Window { flow := Flow {} Button { clicked => { flow.comple| } } }"#,
            "complete",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game_save_module_completes_sections_and_codecs() {
    let root = workspace_fixture("game-save-completion");
    for (file, source) in [
        ("game_save.xr", include_str!("../../xrack/ui/game_save.xr")),
        ("inventory.xr", include_str!("../../xrack/ui/inventory.xr")),
        (
            "objectives.xr",
            include_str!("../../xrack/ui/objectives.xr"),
        ),
    ] {
        std::fs::write(root.join(file), source).unwrap();
    }
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GameSaveSec| } from "game_save.xr"; component App inherits Window {}"#,
            "GameSaveSection",
        ),
        (
            r#"import { GameSaveCodec as Save } from "game_save.xr"; component App inherits Window { save := Save {} Button { clicked => { save.decode-in| } } }"#,
            "decode-inventory",
        ),
        (
            r#"import { GameSaveCodec as Save } from "game_save.xr"; component App inherits Window { save := Save {} Button { clicked => { let bundle = save.decode([]); debug(bundle.val|); } } }"#,
            "valid",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameSaveCodec as Save } from "game_save.xr"; component App inherits Window { save := Save {} go := Button { clicked => { save.encode("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "encode(sections: [GameSaveSection]) -> [string]"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn dialogue_module_completes_options_events_and_ticketed_signatures() {
    let root = workspace_fixture("game-dialogue-completion");
    std::fs::write(
        root.join("dialogue.xr"),
        include_str!("../../xrack/ui/dialogue.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { DialogueCho| } from "dialogue.xr"; component App inherits Window {}"#,
            "DialogueChoice",
        ),
        (
            r#"import { DialogueResult as Result } from "dialogue.xr"; component App inherits Window { property <Result> state: Result::NeedsCh|; }"#,
            "NeedsChoice",
        ),
        (
            r#"import { GameDialogue as Talk } from "dialogue.xr"; component App inherits Window { Talk { transitioned(change) => { debug(change.act|); } } }"#,
            "action",
        ),
        (
            r#"import { GameDialogue as Talk } from "dialogue.xr"; component App inherits Window { talk := Talk {} Button { clicked => { talk.choo| } } }"#,
            "choose",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameDialogue as Talk } from "dialogue.xr"; component App inherits Window { talk := Talk {} go := Button { clicked => { talk.choose("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "choose(ticket: int, id: string) -> DialogueResult"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn objectives_module_completes_events_states_and_record_signature() {
    let root = workspace_fixture("game-objectives-completion");
    std::fs::write(
        root.join("objectives.xr"),
        include_str!("../../xrack/ui/objectives.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { ObjectiveDef| } from "objectives.xr"; component App inherits Window {}"#,
            "ObjectiveDefinition",
        ),
        (
            r#"import { ObjectiveState as Status } from "objectives.xr"; component App inherits Window { property <Status> state: Status::Act|; }"#,
            "Active",
        ),
        (
            r#"import { GameObjectives as Quest } from "objectives.xr"; component App inherits Window { log := Quest {} Button { clicked => { log.recor| } } }"#,
            "record",
        ),
        (
            r#"import { GameObjectives as Quest } from "objectives.xr"; component App inherits Window { Quest { recorded(progress) => { debug(progress.tar|); } } }"#,
            "target",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameObjectives as Quest } from "objectives.xr"; component App inherits Window { log := Quest {} go := Button { clicked => { log.record("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    let signature = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(
        signature.contains("ticket: int") && signature.contains("key: string"),
        "{help}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn inventory_module_completes_stack_types_results_and_exchange_signature() {
    let root = workspace_fixture("game-inventory-completion");
    std::fs::write(
        root.join("inventory.xr"),
        include_str!("../../xrack/ui/inventory.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { InventorySt| } from "inventory.xr"; component App inherits Window {}"#,
            "InventoryStack",
        ),
        (
            r#"import { InventoryResult as Result } from "inventory.xr"; component App inherits Window { property <Result> status: Result::NoSp|; }"#,
            "NoSpace",
        ),
        (
            r#"import { GameInventory as Pack } from "inventory.xr"; component App inherits Window { pack := Pack {} Button { clicked => { pack.exch| } } }"#,
            "exchange",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameInventory as Pack } from "inventory.xr"; component App inherits Window { pack := Pack {} go := Button { clicked => { pack.exchange("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    let signature = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(
        signature.contains("costs: [InventoryStack]")
            && signature.contains("rewards: [InventoryStack]"),
        "{help}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn checkpoints_module_completes_snapshot_types_and_restore_callbacks() {
    let root = workspace_fixture("checkpoints-module-completion");
    std::fs::write(
        root.join("checkpoints.xr"),
        include_str!("../../xrack/ui/checkpoints.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { CheckpointSnap| } from "checkpoints.xr"; component App inherits Window {}"#,
            "CheckpointSnapshot",
        ),
        (
            r#"import { CheckpointSpawn as Spawn } from "checkpoints.xr"; component App inherits Window { property <Spawn> start: Spawn::At3|; }"#,
            "At3D",
        ),
        (
            r#"import { GameCheckpoint as Save } from "checkpoints.xr"; component App inherits Window { Save { restore| } }"#,
            "restored",
        ),
        (
            r#"import { GameCheckpoint as Save } from "checkpoints.xr"; component App inherits Window { save := Save {} Button { clicked => { save.cap| } } }"#,
            "capture",
        ),
        (
            r#"import { GameCheckpoint as Save } from "checkpoints.xr"; component App inherits Window { save := Save {} Button { clicked => { save.save-st| } } }"#,
            "save-state",
        ),
        (
            r#"import { GameCheckpoint as Save } from "checkpoints.xr"; component App inherits Window { save := Save {} Button { clicked => { save.load-st| } } }"#,
            "load-state",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn replay_module_completes_typed_tapes_and_the_advance_signature() {
    let root = workspace_fixture("replay-module-completion");
    std::fs::write(
        root.join("replay.xr"),
        include_str!("../../xrack/ui/replay.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { GamepadBut| } from "replay.xr"; component App inherits Window {}"#,
            "GamepadButtons",
        ),
        (
            r#"import { GamepadButtons as Pad } from "replay.xr"; component App inherits Window { property <int> south <- Pad.sou|; }"#,
            "south",
        ),
        (
            r#"import { GamepadInputMap| } from "replay.xr"; component App inherits Window {}"#,
            "GamepadInputMapper",
        ),
        (
            r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad { move| } }"#,
            "movement-mode",
        ),
        (
            r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad {} Button { clicked => { pad.configure-but| } } }"#,
            "configure-buttons",
        ),
        (
            r#"import { GamepadProfi| } from "replay.xr"; component App inherits Window {}"#,
            "GamepadProfile",
        ),
        (
            r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad {} property <float> dz <- pad.active-profile.dead-zo|; }"#,
            "dead-zone",
        ),
        (
            r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad {} Button { clicked => { pad.load-prof| } } }"#,
            "load-profile",
        ),
        (
            r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad {} Button { clicked => { pad.begin-reb| } } }"#,
            "begin-rebind",
        ),
        (
            r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad { button-reb| } }"#,
            "button-rebound",
        ),
        (
            r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad {} property <int> conflict <- pad.conflicting-bu|; }"#,
            "conflicting-button",
        ),
        (
            r#"import { GamepadPlayerRou| } from "replay.xr"; component App inherits Window {}"#,
            "GamepadPlayerRouter",
        ),
        (
            r#"import { GamepadPlayerRouter as Slots } from "replay.xr"; component App inherits Window { slots := Slots { player-inp| } }"#,
            "player-input",
        ),
        (
            r#"import { GamepadPlayerRouter as Slots } from "replay.xr"; component App inherits Window { slots := Slots {} property <int> p <- slots.device-fo|; }"#,
            "device-for",
        ),
        (
            r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad {} Button { clicked => { pad.cons| } } }"#,
            "consume",
        ),
        (
            r#"import { GameInputMix| } from "replay.xr"; component App inherits Window {}"#,
            "GameInputMixer",
        ),
        (
            r#"import { GameInputMixer as Input } from "replay.xr"; component App inherits Window { input := Input {} Button { clicked => { input.submi| } } }"#,
            "submit",
        ),
        (
            r#"import { GameInputMixer as Input } from "replay.xr"; component App inherits Window { input := Input {} property <string> axis <- input.movement-so|; }"#,
            "movement-source",
        ),
        (
            r#"import { GameRepl| } from "replay.xr"; component App inherits Window {}"#,
            "GameReplay",
        ),
        (
            r#"import { GameInputFra| } from "replay.xr"; component App inherits Window {}"#,
            "GameInputFrame",
        ),
        (
            r#"import { GameReplay as Tape } from "replay.xr"; component App inherits Window { Tape { steps-per-s| } }"#,
            "steps-per-second",
        ),
        (
            r#"import { GameReplay } from "replay.xr"; component App inherits Window { tape := GameReplay {} button := Button { clicked => { tape.adva| } } }"#,
            "advance",
        ),
        (
            r#"import { GameReplay } from "replay.xr"; component App inherits Window { tape := GameReplay {} button := Button { clicked => { tape.pau| } } }"#,
            "pause",
        ),
        (
            r#"import { GameReplay } from "replay.xr"; component App inherits Window { tape := GameReplay {} button := Button { clicked => { tape.ste| } } }"#,
            "step",
        ),
        (
            r#"import { GameReplayRun } from "replay.xr"; component App inherits Window { property <GameReplayRun> run: GameReplayRun { inp| }; }"#,
            "input",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { GameReplay } from "replay.xr"; component App inherits Window { tape := GameReplay {} button := Button { clicked => { tape.advance("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    let signature = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(
        signature.contains("GameInputFrame") && signature.contains("GameReplaySample"),
        "{help:?}"
    );
    let source = r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad {} Button { clicked => { pad.configure-buttons("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    let signature = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(signature.contains("[GamepadButtonBinding]"), "{help:?}");
    let source = r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad {} Button { clicked => { pad.configure-profile("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    let signature = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(signature.contains("profile: GamepadProfile"), "{help:?}");
    let source = r#"import { GamepadInputMapper as Pad } from "replay.xr"; component App inherits Window { pad := Pad {} Button { clicked => { pad.begin-rebind("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    let signature = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(signature.contains("action: int"), "{help:?}");
    let source = r#"import { GamepadPlayerRouter as Slots } from "replay.xr"; component App inherits Window { slots := Slots {} Button { clicked => { slots.submit-gamepad("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    let signature = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(signature.contains("snapshot: GamepadSnapshot"), "{help:?}");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn game3d_module_completes_with_import_aliases() {
    let root = workspace_fixture("game3d-module-completion");
    std::fs::write(
        root.join("crowd_motion.xr"),
        include_str!("../../xrack/ui/crowd_motion.xr"),
    )
    .unwrap();
    std::fs::write(
        root.join("game3d.xr"),
        include_str!("../../xrack/ui/game3d.xr"),
    )
    .unwrap();
    let uri = completion::Workspace::new(&fixture_uri("app.xr"), std::iter::empty())
        .unwrap()
        .uri(&root.join("app.xr"))
        .unwrap();
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { NavigationGr| } from "game3d.xr"; component App inherits Window {}"#,
            "NavigationGrid3D",
        ),
        (
            r#"import { NavigationGrid3D as Grid } from "game3d.xr"; component App inherits Window { Grid { ground-ma| } }"#,
            "ground-mask",
        ),
        (
            r#"import { NavigationGrid3D as Grid } from "game3d.xr"; component App inherits Window { mesh := Grid {} Button { clicked => { mesh.bak| } } }"#,
            "bake",
        ),
        (
            r#"import { NavigationGrid3D as Grid } from "game3d.xr"; component App inherits Window { mesh := Grid {} property <int> index <- mesh.node-a|; }"#,
            "node-at",
        ),
        (
            r#"import { CrowdSteer| } from "game3d.xr"; component App inherits Window {}"#,
            "CrowdSteering3D",
        ),
        (
            r#"import { CrowdSteering3D as Group } from "game3d.xr"; component App inherits Window { Group { looka| } }"#,
            "lookahead",
        ),
        (
            r#"import { CrowdSteering3D as Group } from "game3d.xr"; component App inherits Window { group := Group {} Button { clicked => { group.pla| } } }"#,
            "plan",
        ),
        (
            r#"import { CrowdMove3D } from "game3d.xr"; component App inherits Window { callback move(); move => { let rover: CrowdMove3D = CrowdMove3D { id: "dock", velocity: Vector3D.new(0, 0, 0), diverted: true }; debug(rover.vel|); } }"#,
            "velocity",
        ),
        (
            r#"import { AcousticOccl| } from "game3d.xr"; component App inherits Window {}"#,
            "AcousticOcclusion3D",
        ),
        (
            r#"import { Projectil| } from "game3d.xr"; component App inherits Window {}"#,
            "Projectile3D",
        ),
        (
            r#"import { Projectile3D as Orb } from "game3d.xr"; component App inherits Window { Orb { impac| } }"#,
            "impacted",
        ),
        (
            r#"import { Projectile3D as Orb } from "game3d.xr"; component App inherits Window { orb := Orb {} Button { clicked => { orb.lau| } } }"#,
            "launch",
        ),
        (
            r#"import { ProjectileState3D as State } from "game3d.xr"; component App inherits Window { property <State> phase: State::Fly|; }"#,
            "Flying",
        ),
        (
            r#"import { AcousticOcclusion3D as Screen } from "game3d.xr"; component App inherits Window { Screen { blocked-cut| } }"#,
            "blocked-cutoff",
        ),
        (
            r#"import { AcousticOcclusion3D as Screen } from "game3d.xr"; component App inherits Window { acoustic := Screen {} effect := SoundEffect { low-pass-cutoff <- acoustic.low-pass-cu|; } }"#,
            "low-pass-cutoff",
        ),
        (
            r#"import { PatrolAg| } from "game3d.xr"; component App inherits Window {}"#,
            "PatrolAgent3D",
        ),
        (
            r#"import { PatrolAgent3D as Guard } from "game3d.xr"; component App inherits Window { Guard { projection-ra| } }"#,
            "projection-radius",
        ),
        (
            r#"import { PatrolAgent3D as Guard } from "game3d.xr"; component App inherits Window { Guard { state-ch| } }"#,
            "state-changed",
        ),
        (
            r#"import { PatrolState3D as State } from "game3d.xr"; component App inherits Window { property <State> behavior: State::Inv|; }"#,
            "Investigating",
        ),
        (
            r#"import { SightSen| } from "game3d.xr"; component App inherits Window {}"#,
            "SightSensor3D",
        ),
        (
            r#"import { SightSensor3D as Eye } from "game3d.xr"; component App inherits Window { Eye { acquire-de| } }"#,
            "acquire-delay",
        ),
        (
            r#"import { SightSensor3D as Eye } from "game3d.xr"; component App inherits Window { Eye { minimum-exp| } }"#,
            "minimum-exposure",
        ),
        (
            r#"import { SightSample| } from "game3d.xr"; component App inherits Window {}"#,
            "SightSample3D",
        ),
        (
            r#"import { SightSensor3D as Eye } from "game3d.xr"; component App inherits Window { Eye { acq| } }"#,
            "acquired",
        ),
        (
            r#"import { SightState3D as State } from "game3d.xr"; component App inherits Window { property <State> scan: State::Rem|; }"#,
            "Remembering",
        ),
        (
            r#"import { SightSensor3D } from "game3d.xr"; component App inherits Window { sight := SightSensor3D {} property <point3d> trace <- sight.last-se|; }"#,
            "last-seen",
        ),
        (
            r#"import { SpringAr| } from "game3d.xr"; component App inherits Window {}"#,
            "SpringArm3D",
        ),
        (
            r#"import { SpringArm3D as Boom } from "game3d.xr"; component App inherits Window { Boom { ignore-b| } }"#,
            "ignore-body",
        ),
        (
            r#"import { SpringArm3D as Boom } from "game3d.xr"; component App inherits Window { arm := Boom {} property <quaternion3d> view <- arm.eye-ori|; }"#,
            "eye-orientation",
        ),
        (
            r#"import { FollowCamera| } from "game3d.xr"; component App inherits Window {}"#,
            "FollowCamera3D",
        ),
        (
            r#"import { FollowCamera3D as Rig } from "game3d.xr"; component App inherits Window { arm := Rig { return-half| } }"#,
            "return-half-life",
        ),
        (
            r#"import { FollowCamera3D as Rig } from "game3d.xr"; component App inherits Window { arm := Rig {} property <vector3d> walk <- arm.planar-for|; }"#,
            "planar-forward",
        ),
        (
            r#"import { FollowCamera3D as Rig } from "game3d.xr"; component App inherits Window { arm := Rig {} property <bool> blocked <- arm.pivot-bl|; }"#,
            "pivot-blocked",
        ),
        (
            r#"import { NavigationAg| } from "game3d.xr"; component App inherits Window {}"#,
            "NavigationAgent3D",
        ),
        (
            r#"import { NavigationAgent3D as Agent } from "game3d.xr"; component App inherits Window { agent := Agent {} property <int> next <- agent.next-no|; }"#,
            "next-node",
        ),
        (
            r#"import { NavigationLink3D } from "game3d.xr"; component App inherits Window { property <NavigationLink3D> gate: NavigationLink3D { two-w| }; }"#,
            "two-way",
        ),
        (
            r#"import { CapsulePathPr| } from "game3d.xr"; component App inherits Window {}"#,
            "CapsulePathProbe3D",
        ),
        (
            r#"import { CapsulePathProbe3D as Probe } from "game3d.xr"; component App inherits Window { Probe { segment-he| } }"#,
            "segment-height",
        ),
        (
            r#"import { NavigationAgent3D } from "game3d.xr"; component App inherits Window { agent := NavigationAgent3D {} step := Button { clicked => { agent.ground-st| } } }"#,
            "ground-steer",
        ),
        (
            r#"import { NavigationAgent3D } from "game3d.xr"; component App inherits Window { agent := NavigationAgent3D {} step := Button { clicked => { agent.observe-gr| } } }"#,
            "observe-ground",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let complete_source = r#"import { SpringArm3D as Boom } from "game3d.xr"; component App inherits Window { arm := Boom { radius: 0.25; } property <point3d> eye <- arm.eye-position; }"#;
    let diagnostics = analysis::analyze(&uri, complete_source, Some(&workspace)).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let source = r#"import { FollowCamera3D as Rig } from "game3d.xr"; component App inherits Window { arm := Rig {} Button { clicked => { arm.advance("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(help["signatures"][0]["label"], "advance(seconds: float)");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn ladder_motion_completes_regions_climbing_state_and_input() {
    let root = workspace_fixture("ladder-motion");
    std::fs::write(
        root.join("ladder_motion.xr"),
        include_str!("../../xrack/ui/ladder_motion.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { LadderMot| } from "ladder_motion.xr"; component App inherits Window {}"#,
            "LadderMotion3D",
        ),
        (
            r#"import { LadderRegion3D as Region } from "ladder_motion.xr"; component App inherits Window { property <Region> stop: Region { grab-ra| }; }"#,
            "grab-radius",
        ),
        (
            r#"import { LadderState3D as State } from "ladder_motion.xr"; component App inherits Window { property <State> phase: State::Ali|; }"#,
            "Aligning",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { LadderMotion3D as Motion } from "ladder_motion.xr"; component App inherits Window { climb := Motion {} Button { clicked => { climb.prepare("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "prepare(axis: float, seconds: float) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn capsule_stance_completes_crouching_and_the_apply_signature() {
    let root = workspace_fixture("capsule-stance");
    std::fs::write(
        root.join("capsule_stance.xr"),
        include_str!("../../xrack/ui/capsule_stance.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { CapsuleSta| } from "capsule_stance.xr"; component App inherits Window {}"#,
            "CapsuleStance3D",
        ),
        (
            r#"import { CapsuleStance3D as Body } from "capsule_stance.xr"; component App inherits Window { Body { crouched-seg| } }"#,
            "crouched-segment-height",
        ),
        (
            r#"import { CapsuleStanceKind3D as Pose } from "capsule_stance.xr"; component App inherits Window { property <Pose> kind: Pose::Cro|; }"#,
            "Crouched",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { CapsuleStance3D as Body } from "capsule_stance.xr"; component App inherits Window { body := Body {} Button { clicked => { body.apply("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "apply(center: point3d, kind: CapsuleStanceKind3D, seconds: float) -> CapsuleStanceUpdate3D"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn capsule_vault_completes_the_profile_state_and_begin_signature() {
    let root = workspace_fixture("capsule-vault");
    std::fs::write(
        root.join("capsule_vault.xr"),
        include_str!("../../xrack/ui/capsule_vault.xr"),
    )
    .unwrap();
    let uri = workspace_file_uri(&root.join("app.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    for (source, label) in [
        (
            r#"import { CapsuleVa| } from "capsule_vault.xr"; component App inherits Window {}"#,
            "CapsuleVault3D",
        ),
        (
            r#"import { CapsuleVault3D as Vault } from "capsule_vault.xr"; component App inherits Window { Vault { landing-dr| } }"#,
            "landing-drop",
        ),
        (
            r#"import { VaultIssue3D as Issue } from "capsule_vault.xr"; component App inherits Window { property <Issue> status: Issue::NoLa|; }"#,
            "NoLanding",
        ),
    ] {
        let items = complete_in(source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = r#"import { CapsuleVault3D as Vault } from "capsule_vault.xr"; component App inherits Window { vault := Vault {} Button { clicked => { vault.begin("#;
    let help = completion::signature_help(source, (0, source.len()), Some(&workspace));
    assert_eq!(
        help["signatures"][0]["label"],
        "begin(start: point3d, forward: vector3d) -> bool"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn sprite_atlas_completes_its_frame_properties() {
    for (source, label, detail) in [
        (
            "component App inherits Window { ship := Spri|",
            "Sprite2D",
            None,
        ),
        (
            "component App inherits Window { Sprite2D { frame-co|",
            "frame-columns",
            Some("int"),
        ),
        (
            "component App inherits Window { Sprite2D { flip-|",
            "flip-x",
            Some("bool"),
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items.iter().any(|item| item["label"] == label
                && detail.is_none_or(|detail| item["detail"] == detail)),
            "{items:?}"
        );
    }
    let source = r#"export component App inherits Window {
        in-out property <int> frame: 0;
        ship := Sprite2D {
            width: 32px; height: 32px;
            frame-columns: 2; frame-rows: 1;
            frame-spacing-x: 1;
            frame-index <- root.frame;
            flip-x: true;
        }
    }"#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for malformed in [
        source.replace("frame-columns: 2", "frame-columns: true"),
        source.replace("frame-spacing-x: 1", "frame-spacing-x: 1px"),
        source.replace("Sprite2D", "Image"),
    ] {
        assert!(
            !analysis::analyze(URI, &malformed, None)
                .diagnostics
                .is_empty(),
            "{malformed}"
        );
    }
}

#[test]
fn game_clock_completes_fixed_step_controls_and_parameter_types() {
    for (source, label, detail) in [
        (
            "component App inherits Window { sim := GameClo|",
            "GameClock",
            None,
        ),
        (
            "component App inherits Window { sim := GameClock { steps-per-se|",
            "steps-per-second",
            Some("int"),
        ),
        (
            "component App inherits Window { sim := GameClock { time-sc|",
            "time-scale",
            Some("float"),
        ),
        (
            "component App inherits Window { sim := GameClock { ste|",
            "step",
            Some("step(delta: float, elapsed: float, tick: int)"),
        ),
        (
            "component App inherits Window { sim := GameClock {} Button { clicked => { sim.re|",
            "restart",
            None,
        ),
    ] {
        let items = complete_at(source);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == label
                    && detail.is_none_or(|value| item["detail"] == value)),
            "{items:?}"
        );
    }
    let source = r#"export component App inherits Window {
        in-out property <bool> active: true;
        in property <float> speed: 0.5;
        out property <int> steps: 0;
        out property <float> time: 0;
        sim := GameClock {
            running <-> root.active;
            steps-per-second: 60;
            max-steps-per-frame: 4;
            time-scale <- root.speed;
            step(delta, elapsed, tick) => { root.steps = tick; root.time = elapsed + delta; }
        }
        go := Button { clicked => { sim.restart(); } }
    }"#;
    let result = analysis::analyze(URI, source, None);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    for malformed in [
        source.replace("step(delta, elapsed, tick)", "step(delta, elapsed)"),
        source.replace("steps-per-second: 60", "steps-per-second: true"),
        source.replace("time-scale <- root.speed", "time-scale: false"),
        source.replace(
            "max-steps-per-frame: 4",
            "max-steps-per-frame: 4; Rectangle {}",
        ),
    ] {
        assert!(
            !analysis::analyze(URI, &malformed, None)
                .diagnostics
                .is_empty(),
            "{malformed}"
        );
    }
}

#[test]
fn character_state_is_read_only_and_scoped_to_character_controllers() {
    let source = r#"
        export component App inherits Window {
            out property <int> mask <- walker.collisions;
            out property <bool> on-ground <- walker.grounded;
            SceneView3D {
                walker := CharacterController3D {
                    shape-hit(body, position, impulse, normal) => {
                        let own: int = walker.body-handle;
                        let support: int = walker.support-body;
                        let forward: float = position.x + impulse.x + normal.x;
                    }
                }
            }
        }
    "#;
    let diagnostics = analysis::analyze(URI, source, None).diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let items = complete_at(&source.replace("walker.collisions", "walker.colli|"));
    assert!(
        items
            .iter()
            .any(|item| item["label"] == "collisions" && item["detail"] == "read-only int"),
        "{items:?}"
    );
    for invalid in [
        source.replace(
            "shape-hit(body, position, impulse, normal)",
            "shape-hit(body)",
        ),
        source.replace(
            "walker := CharacterController3D {",
            "walker := CharacterController3D { grounded: true;",
        ),
        source.replace("CharacterController3D", "Model3D"),
    ] {
        assert!(
            !analysis::analyze(URI, &invalid, None)
                .diagnostics
                .is_empty()
        );
    }
}

#[test]
fn physics_transition_handlers_complete_with_a_body_handle() {
    for (body, label, detail) in [
        ("Trig|", "Trigger3D", ""),
        ("Trigger3D { Collis| }", "CollisionShape3D", ""),
        (
            "gate := Trigger3D { trigger-ent| }",
            "trigger-entered",
            "trigger-entered(body: int)",
        ),
        (
            "pad := RigidBody3D { contact-ex| }",
            "contact-exited",
            "contact-exited(body: int)",
        ),
    ] {
        let source = format!("component App inherits Window {{ SceneView3D {{ {body} }} }}");
        let items = complete_at(&source);
        assert!(
            items
                .iter()
                .any(|item| item["label"] == label
                    && (detail.is_empty() || item["detail"] == detail)),
            "{body}: {items:?}"
        );
    }
    let source = r#"
      export component App inherits Window {
          out property <int> seen: 0;
          SceneView3D {
              gate := Trigger3D {
                  CollisionShape3D {}
                  trigger-entered(body) => { root.seen = body; }
                  trigger-exited(body) => { root.seen = 0; }
              }
          }
      }
    "#;
    let report = analysis::analyze(URI, source, None);
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    let wrong = source.replace("trigger-entered(body)", "contact-entered(body)");
    assert!(!analysis::analyze(URI, &wrong, None).diagnostics.is_empty());
}
