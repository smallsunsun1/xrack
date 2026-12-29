use super::*;
use std::{collections::BTreeSet, fs};

fn run(ws: &Workspace, op: Operation, args: Value) -> Outcome {
    let entry = OPERATIONS.iter().find(|d| d.op == op).unwrap();
    ws.execute(entry, &args, "test")
}

#[test]
fn catalog_is_unique_and_closed() {
    let mut names = BTreeSet::new();
    let mut ids = BTreeSet::new();
    for descriptor in OPERATIONS {
        assert!(names.insert(descriptor.tool));
        assert!(ids.insert(descriptor.id()));
        assert_eq!(descriptor.input_schema()["additionalProperties"], false);
        assert!(
            descriptor
                .validate(&json!({"workspace":"elsewhere"}))
                .is_err()
        );
        assert_eq!(
            descriptor.validate(&json!({})).is_err(),
            descriptor.parameters.iter().any(|p| p.required)
        );
    }
    assert!(names.contains("xrack_language_check"));
    assert!(names.contains("xrack_ui_tree"));
    assert!(names.contains("xrack_scene_apply"));
}

#[test]
fn builtins_have_one_searchable_reference() {
    let temp = tempfile::tempdir().unwrap();
    let ws = Workspace::open(temp.path()).unwrap();
    let names = ws.read_resource("xrack://builtin/components").unwrap()["components"].clone();
    let list = names.as_array().unwrap();
    assert!(list.len() > 10);
    for name in list {
        let uri = format!("xrack://builtin/components/{}", name.as_str().unwrap());
        let schema = ws.read_resource(&uri).unwrap();
        assert_eq!(schema["component"], *name);
    }
    let page = run(&ws, Operation::Components, json!({"limit":1}));
    assert_eq!(page.value["data"]["nextOffset"], 1);
    assert_eq!(page.value["data"]["count"], list.len());
    let found = run(&ws, Operation::Components, json!({"query":"scENEView3D"}));
    assert_eq!(found.value["data"]["items"][0]["component"], "SceneView3D");
}

#[test]
fn query_uses_the_compilers_resolved_schema() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = Workspace::open(tmp.path()).unwrap();
    let result = run(
        &ws,
        Operation::Component,
        json!({"component":"SceneView3D"}),
    );
    assert_eq!(result.exit, 0);
    let data = &result.value["data"];
    let spec = xrack_ir::builtin_schema::named("SceneView3D").unwrap();
    assert_eq!(
        data["methods"].as_array().unwrap().len(),
        spec.methods.len()
    );
    assert!(!spec.methods.is_empty());
    assert_eq!(data["properties"]["width"]["type"], "length");
    let filtered = run(
        &ws,
        Operation::Component,
        json!({"component":"SceneView3D","member":"width"}),
    );
    assert_eq!(
        filtered.value["data"]["properties"]
            .as_object()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(filtered.value["data"]["methods"], json!([]));
    assert_eq!(
        run(
            &ws,
            Operation::Component,
            json!({"component":"SceneView3D","member":"not-a-member"})
        )
        .exit,
        3
    );
    assert_eq!(
        run(
            &ws,
            Operation::Component,
            json!({"component":"InventedControl"})
        )
        .exit,
        3
    );
}

#[test]
fn imported_utf16_diagnostics_match_the_lsp_and_survive_a_second_check() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("panels")).unwrap();
    fs::write(root.join("main.xr"),r#"import { Leaf } from "panels/leaf.xr"; export component App inherits Window { Leaf {} }"#).unwrap();
    let leaf = root.join("panels/leaf.xr");
    let source = "\u{feff}export component Leaf inherits Rectangle {\r\n  Text { text <- \"中🙂\" + missing; }\r\n}";
    fs::write(&leaf, source).unwrap();
    let ws = Workspace::open(root).unwrap();
    let first = ws.check_source("main.xr", "studio");
    let second = run(&ws, Operation::Check, json!({"entry":"main.xr"}));
    assert_eq!(first.exit, 1, "{}", first.value);
    assert_eq!(first.value["ok"], true);
    assert_eq!(first.value["source"], second.value["source"]);
    assert_eq!(first.value["data"], second.value["data"]);
    let issue = &first.value["data"]["diagnostics"][0];
    let col = "  Text { text <- \"中🙂\" + ".encode_utf16().count();
    assert_eq!(issue["path"], "panels/leaf.xr");
    assert_eq!(issue["code"], "semantic");
    assert_eq!(issue["range"]["start"], json!({"line":1,"character":col}));
    assert_eq!(issue["range"]["end"]["character"], col + 7);
    fs::write(&leaf, "export component Leaf inherits Rectangle {}").unwrap();
    let good = ws.check_source("main.xr", "next");
    assert_eq!(good.exit, 0, "{}", good.value);
    assert_eq!(good.value["data"]["summary"]["files"], 2);
    assert_ne!(
        first.value["source"]["snapshotId"],
        good.value["source"]["snapshotId"]
    );
    fs::write(&leaf, "export component Leaf inherits Rectangle {").unwrap();
    let syntax = ws.check_source("main.xr", "again");
    assert_eq!(syntax.exit, 1);
    assert_eq!(syntax.value["data"]["diagnostics"][0]["code"], "syntax");
}

#[test]
fn cyclic_imports_and_unsupported_inputs_are_reported_without_building() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let ws = Workspace::open(root).unwrap();
    fs::write(
        root.join("a.xr"),
        r#"import { B } from "b.xr"; export component A inherits Rectangle {}"#,
    )
    .unwrap();
    fs::write(
        root.join("b.xr"),
        r#"import { A } from "a.xr"; export component B inherits Rectangle {}"#,
    )
    .unwrap();
    let report = ws.check_source("a.xr", "cycle");
    assert_eq!(report.exit, 1);
    let issue = &report.value["data"]["diagnostics"][0];
    assert_eq!(issue["path"], "b.xr");
    assert!(issue["message"].as_str().unwrap().contains("cyclic import"));
    fs::write(
        root.join("a.xr"),
        r#"import { B } from "lib/xrack-module.json"; export component A inherits Rectangle {}"#,
    )
    .unwrap();
    let unsupported = ws.check_source("a.xr", "external");
    assert_eq!(unsupported.exit, 1);
    assert_eq!(
        unsupported.value["data"]["diagnostics"][0]["code"],
        "import"
    );
}

#[test]
fn source_access_is_bounded_and_never_falls_back_to_an_overlay() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("app");
    fs::create_dir(&root).unwrap();
    let ws = Workspace::open(&root).unwrap();
    fs::write(tmp.path().join("private.xr"), "not-for-this-project").unwrap();
    fs::write(
        root.join("main.xr"),
        r#"import { A } from "../private.xr"; export component T inherits Window {}"#,
    )
    .unwrap();
    for path in [
        "../private.xr",
        "main.xr",
        "build.rs",
        "C:/tmp/private.xr",
        "/etc/passwd",
    ] {
        let outcome = ws.check_source(path, "test");
        assert_eq!(outcome.exit, 4, "{}", outcome.value);
        assert!(!outcome.value.to_string().contains("not-for-this-project"));
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(tmp.path().join("private.xr"), root.join("alias.xr")).unwrap();
        assert_eq!(ws.check_source("alias.xr", "test").exit, 4);
    }
    assert_eq!(
        run(
            &ws,
            Operation::Check,
            json!({"entry":"main.xr","source":"overlay"})
        )
        .exit,
        3
    );
    assert_eq!(ws.check_source("missing.xr", "test").exit, 3);
    assert_eq!(run(&ws, Operation::Check, json!({"entry":true})).exit, 2);
    fs::write(
        root.join("main.xr"),
        r#"import { A } from "missing.xr"; export component T inherits Window {}"#,
    )
    .unwrap();
    assert_eq!(
        ws.check_source("main.xr", "test").value["data"]["diagnostics"][0]["code"],
        "import"
    );
    let large = fs::File::create(root.join("large.xr")).unwrap();
    large.set_len(8 * 1024 * 1024 + 1).unwrap();
    assert_eq!(ws.check_source("large.xr", "test").exit, 2);
    assert!(!root.join(".xrack-live").exists());
}

#[test]
fn missing_or_unsupported_live_never_invents_a_session() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = Workspace::open(tmp.path()).unwrap();
    let reply = run(&ws, Operation::Sessions, json!({}));
    assert_eq!(reply.value["data"]["available"], true);
    assert_eq!(reply.value["data"]["sessions"], json!([]));
    let missing = run(&ws, Operation::Session, json!({"sessionId":"gone"}));
    assert_eq!(missing.exit, 3);
    assert_eq!(missing.value["error"]["code"], "SESSION_GONE");
}

#[cfg(unix)]
#[test]
fn unix_discovery_uses_the_private_socket_and_current_pid() {
    use std::os::unix::{fs::PermissionsExt, net::UnixListener};
    let tmp = tempfile::tempdir().unwrap();
    let ws = Workspace::open(tmp.path()).unwrap();
    let pid = std::process::id();
    let id = format!("{pid}-ff");
    let dir = tmp.path().join(".xrack-live");
    fs::create_dir(&dir).unwrap();
    let sockets = tmp.path().join(format!("xra-{id}"));
    fs::create_dir(&sockets).unwrap();
    fs::set_permissions(&sockets, fs::Permissions::from_mode(0o700)).unwrap();
    let path = sockets.join("s");
    let _listener = UnixListener::bind(&path).unwrap();
    fs::write(
        dir.join(format!("{id}.json")),
        json!({"pid":pid,"version":1,"component":"App","socket":path}).to_string(),
    )
    .unwrap();
    let found = run(&ws, Operation::Session, json!({"sessionId":id}));
    assert_eq!(found.value["data"]["component"], "App");
    assert!(found.value["data"].get("socket").is_none());
    fs::set_permissions(&sockets, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        run(&ws, Operation::Sessions, json!({})).value["data"]["sessions"],
        json!([])
    );
}

#[test]
fn mapped_controls_keep_navigation_and_snapshot_identity_in_sync() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ui = root.join("ui");
    fs::create_dir(&ui).unwrap();
    let map = ui.join("xrack-imports.json");
    let source = r#"import { Meter } from "meter.xr";
export component Demo inherits Window {
    Meter { caption: "雪"; }
}"#;
    fs::write(ui.join("main.xr"), source).unwrap();
    let control = "export component Meter inherits Rectangle { in property <string> caption; }";
    for filename in ["original.xr", "next.xr"] {
        fs::write(root.join(filename), control).unwrap();
    }
    fs::write(&map, r#"{"meter.xr":"../original.xr"}"#).unwrap();
    let ws = Workspace::open(root).unwrap().for_mcp().unwrap();
    let entry = "ui/main.xr";
    let initial = ws.check_source(entry, "before");
    assert_eq!(initial.exit, 0, "{}", initial.value);
    assert_eq!(initial.value["data"]["summary"]["files"], 2);
    let mut args = json!({"entry":entry,"line":2,"character":15,"snapshotId":initial.value["source"]["snapshotId"]});
    let definition = run(&ws, Operation::Definition, args.clone());
    assert_eq!(
        definition.value["data"]["definition"]["path"], "original.xr",
        "{}",
        definition.value
    );
    let site = &definition.value["data"]["definition"]["range"]["start"];
    let refs = run(
        &ws,
        Operation::References,
        json!({"entry":entry,"file":"original.xr","line":site["line"],"character":site["character"]}),
    );
    assert_eq!(
        refs.value["data"]["items"][0]["path"], entry,
        "{}",
        refs.value
    );
    // A mapping-only edit must invalidate the old cursor, even if it points
    // at the same source bytes after the edit.
    fs::write(&map, r#"{ "meter.xr": "../original.xr" }"#).unwrap();
    assert_eq!(
        run(&ws, Operation::Definition, args.clone()).value["error"]["code"],
        "CURSOR_STALE"
    );
    fs::write(&map, r#"{"meter.xr":"../next.xr"}"#).unwrap();
    args.as_object_mut().unwrap().remove("snapshotId");
    assert_eq!(
        run(&ws, Operation::Definition, args).value["data"]["definition"]["path"],
        "next.xr"
    );
    let symbols = run(
        &ws,
        Operation::Symbols,
        json!({"entry":entry,"query":"Meter"}),
    );
    assert_eq!(
        symbols.value["data"]["items"][0]["path"], "next.xr",
        "{}",
        symbols.value
    );
}

#[test]
fn semantic_navigation_resolves_exact_sites_and_checks_snapshot() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = Workspace::open(tmp.path()).unwrap();
    let path = tmp.path().join("main.xr");
    let text = "export component Demo inherits Window {\r\n  in property <string> caption: \"ok\";\r\n  Text { text <- \"中🙂\" + root.caption; }\r\n  Text { text <- root.caption; }\r\n}";
    fs::write(&path, text).unwrap();
    let symbols = run(
        &ws,
        Operation::Symbols,
        json!({"entry":"main.xr","query":"demo"}),
    );
    assert_eq!(symbols.value["data"]["items"][0]["name"], "Demo");
    let mut request = json!({"entry":"main.xr","line":2,"character":"  Text { text <- \"中🙂\" + root.".encode_utf16().count(),
        "snapshotId":symbols.value["source"]["snapshotId"]});
    let definition = run(&ws, Operation::Definition, request.clone());
    assert_eq!(definition.exit, 0, "{}", definition.value);
    let position = &definition.value["data"]["definition"]["range"]["start"];
    assert_eq!(position["line"], 1);
    request["line"] = position["line"].clone();
    request["character"] = position["character"].clone();
    let refs = run(&ws, Operation::References, request.clone());
    assert_eq!(refs.value["data"]["count"], 2, "{}", refs.value);
    fs::write(path, text.replace("ok", "new")).unwrap();
    assert_eq!(
        run(&ws, Operation::References, request).value["error"]["code"],
        "CURSOR_STALE"
    );
}
