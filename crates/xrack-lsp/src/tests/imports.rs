use super::*;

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
        // Reproduce the installed server directory, outside Bazel's runfiles.
        #[cfg(xrack_windows_allocator)]
        {
            let redirect = if cfg!(target_arch = "aarch64") {
                "mimalloc-redirect-arm64.dll"
            } else {
                "mimalloc-redirect.dll"
            };
            for dll in ["mimalloc-override.dll", redirect] {
                let source = binary.with_file_name(dll);
                std::fs::copy(&source, bin.join(dll)).unwrap_or_else(|error| {
                    panic!(
                        "cannot stage {} for the SDK probe: {error}",
                        source.display()
                    )
                });
            }
        }
        let result = std::process::Command::new(installed)
            .args([
                "--exact",
                "tests::imports::installed_sdk_imports_support_completion_diagnostics_and_navigation",
            ])
            .env(FIXTURE, root.path())
            .env_remove("XRACK_IMPORT_PATH")
            .output()
            .unwrap();
        assert!(
            result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
            "SDK import check failed ({}): {}\n{}",
            result.status,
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
fn discover_cargo_widget_from_renamed_path_without_running_a_build() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    std::fs::create_dir_all(dir.join("kit/ui")).unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("Cargo.toml"),
        "[dependencies]\nkit = { package = \"source-editor\", path = \"kit\" }\n",
    )
    .unwrap();
    let entry = dir.join("kit/ui/source-editor.xr");
    std::fs::write(
        &entry,
        r#"export component SourceEditor inherits CustomItem {
       implementation:"source.editor"; in property<string> syntax;
    }"#,
    )
    .unwrap();
    let uri = workspace_file_uri(&dir.join("src/main.xr"));
    let workspace = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let items = complete_in(
        r#"import { SourceEditor } from "source-|";"#,
        Some(&workspace),
    );
    assert!(
        items.iter().any(|item| item["label"] == "source-editor.xr"),
        "{items:?}"
    );
    let items = complete_in(
        r#"import { SourceEditor } from "source-editor.xr"; component Test inherits Window { SourceEditor { syn| } }"#,
        Some(&workspace),
    );
    assert!(
        items.iter().any(|item| item["label"] == "syntax"),
        "{items:?}"
    );
    let items = complete_in(
        "component Test inherits Window { Rectangle { content-sl| } }",
        Some(&workspace),
    );
    assert!(items.iter().any(|item| item["label"] == "content-slot"));
}

#[test]
fn item_package_aliases_resolve_unsaved_controls_and_offer_typed_members() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path();
    let kit = directory.join("vendor/kit");
    std::fs::create_dir_all(&kit).unwrap();
    std::fs::write(
        directory.join("xrack-imports.json"),
        r#"{"meter.xr":"vendor/kit/api.xr"}"#,
    )
    .unwrap();
    let entry = kit.join("api.xr");
    std::fs::write(&entry, "export component OldMeter inherits CustomItem {}").unwrap();
    let uri = workspace_file_uri(&directory.join("app.xr"));
    let target = workspace_file_uri(&entry);
    let source = r#"export component Meter inherits CustomItem {
        implementation: "vendor.meter";
        in property <int> limit: 5;
        in-out property <bool> toggled: false;
        signal unit-changed(count: int);
    }"#;
    let workspace =
        completion::Workspace::new(&uri, [(target.as_str(), source)].into_iter()).unwrap();
    let header = r#"import { Meter } from "meter.xr";"#;
    for (input, label) in [
        (r#"import { Meter } from "met|";"#.to_string(), "meter.xr"),
        (r#"import { Met| } from "meter.xr";"#.to_string(), "Meter"),
        (
            format!("{header} component Test inherits Window {{ Meter {{ lim| }} }}"),
            "limit",
        ),
        (
            format!("{header} component Test inherits Window {{ Meter {{ unit-| }} }}"),
            "unit-changed",
        ),
        (
            "component Test inherits Window { TextArea { styled-con| } }".to_owned(),
            "styled-content",
        ),
    ] {
        let items = complete_in(&input, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{input} {items:?}"
        );
    }
    let position = header.find("meter.xr").unwrap() + 1;
    assert_eq!(
        completion::import_definition(header, (0, position), &workspace).unwrap()["uri"],
        target
    );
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
fn inherited_cargo_providers_resolve_only_direct_interfaces_including_unsaved_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let app = root.join("members/app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::create_dir_all(root.join("kit/ui")).unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        r#"
[workspace]
members = ["members/app"]
[workspace.dependencies]
editor_kit = { package = "source-editor", path = "kit" }
unrelated = { path = "kit" }
"#,
    )
    .unwrap();
    std::fs::write(
        app.join("Cargo.toml"),
        "[dependencies]\neditor_kit.workspace = true\n",
    )
    .unwrap();
    std::fs::write(
        root.join("kit/ui/unrelated.xr"),
        "export component Hidden inherits Rectangle {}",
    )
    .unwrap();
    let uri = workspace_file_uri(&app.join("src/main.xr"));
    let target = workspace_file_uri(&root.join("kit/ui/source-editor.xr"));
    let api = r#"export component SourceEditor inherits CustomItem {
        implementation: "test.source";
        in property <string> syntax;
        signal selection-changed(index: int);
    }"#;
    let workspace = completion::Workspace::new(&uri, [(target.as_str(), api)].into_iter()).unwrap();
    let header = r#"import { SourceEditor as Code } from "source-editor.xr";"#;
    for (source, name) in [
        (
            r#"import { Code } from "source-|";"#.to_owned(),
            "source-editor.xr",
        ),
        (
            format!("{header} component App inherits Window {{ Code {{ syn| }} }}"),
            "syntax",
        ),
        (
            format!("{header} component App inherits Window {{ Code {{ selection-| }} }}"),
            "selection-changed",
        ),
    ] {
        let items = complete_in(&source, Some(&workspace));
        assert!(
            items.iter().any(|item| item["label"] == name),
            "{source} {items:?}"
        );
    }
    let items = complete_in(r#"import { Hidden } from "unr|";"#, Some(&workspace));
    assert!(!items.iter().any(|item| item["label"] == "unrelated.xr"));
    let offset = header.find("source-editor.xr").unwrap();
    assert_eq!(
        completion::import_definition(header, (0, offset + 1), &workspace).unwrap()["uri"],
        target
    );
}
