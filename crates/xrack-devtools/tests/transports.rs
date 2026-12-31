#![cfg(test)]

//! Exercise both executables using pipes. No GPU, editor or network access required.
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use xrack_devtools::Workspace;

fn binary(bazel: &str, cargo: Option<&str>) -> PathBuf {
    std::env::var_os(bazel)
        .map(PathBuf::from)
        .or_else(|| cargo.map(PathBuf::from))
        .unwrap()
        .canonicalize()
        .unwrap()
}

fn check_cli(root: &Path, entry: &str, status: i32) -> Value {
    let result = Command::new(binary(
        "XRACK_DEV_CLI",
        option_env!("CARGO_BIN_EXE_xrack-dev"),
    ))
    .arg("--workspace")
    .arg(root)
    .args([
        "language", "check", "--entry", entry, "--source", "disk", "--json",
    ])
    .output()
    .unwrap();
    assert_eq!(result.status.code(), Some(status), "{result:?}");
    serde_json::from_slice(&result.stdout).unwrap()
}

fn exchange(root: &Path, input: &str) -> Vec<Value> {
    exchange_with(root, input, &[])
}

fn exchange_with(root: &Path, input: &str, options: &[&str]) -> Vec<Value> {
    let mut child = Command::new(binary(
        "XRACK_DEV_MCP",
        option_env!("CARGO_BIN_EXE_xrack-mcp"),
    ))
    .arg("--workspace")
    .arg(root)
    .args(options)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn request(id: u32, method: &str, params: Value) -> String {
    format!(
        "{}\n",
        json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
    )
}

fn start() -> String {
    request(
        1,
        "initialize",
        json!({"protocolVersion":"2025-11-25","capabilities":{},
         "clientInfo":{"name":"contract-test","version":"1"}}),
    ) + "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n"
}

#[test]
fn same_disk_result_for_cli_mcp_and_studio_adapter() {
    let root = tempfile::tempdir().unwrap();
    let ws = Workspace::open(root.path()).unwrap();
    let entry = "项目 file.xr";
    fs::create_dir(root.path().join("controls")).unwrap();
    fs::write(
        root.path().join("controls/计数器.xr"),
        "export component Meter inherits Rectangle { in property <int> count; }",
    )
    .unwrap();
    fs::write(
        root.path().join("xrack-imports.json"),
        r#"{"meter.xr":"controls/计数器.xr"}"#,
    )
    .unwrap();
    for (source, exit) in [
        ("export component Demo inherits Window {}", 0),
        (
            r#"import { Meter } from "meter.xr"; export component Demo inherits Window { Meter { count: 2; } }"#,
            0,
        ),
        (
            "export component Demo inherits Window {\r\n Text { text <- \"中🙂\" + unknown; }\r\n}",
            1,
        ),
        ("export component Demo inherits Window {", 1),
    ] {
        fs::write(root.path().join(entry), source).unwrap();
        let cli = check_cli(root.path(), entry, exit);
        let studio = ws.check_source(entry, "studio");
        let input = start()
            + &request(2, "tools/list", json!({}))
            + &request(
                3,
                "tools/call",
                json!({"name":"xrack_language_check","arguments":{"entry":entry}}),
            );
        let replies = exchange(root.path(), &input);
        assert_eq!(replies.len(), 3);
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-11-25");
        let tools = replies[1]["result"]["tools"].as_array().unwrap();
        assert!(tools.len() >= 5);
        assert!(tools.iter().any(|t| t["name"] == "xrack_ui_tree"));
        assert!(tools.iter().all(|t| t["outputSchema"]["type"] == "object"));
        let check = tools
            .iter()
            .find(|t| t["name"] == "xrack_language_check")
            .unwrap();
        assert_eq!(
            check["outputSchema"]["properties"]["op"]["const"],
            "language.check@1"
        );
        assert!(
            !tools
                .iter()
                .any(|t| t["name"] == "xrack_ui_click" || t["name"] == "xrack_scene_apply")
        );
        assert!(
            tools
                .iter()
                .all(|t| t["annotations"]["readOnlyHint"] == true)
        );
        let result = &replies[2]["result"];
        assert_eq!(result["isError"], false);
        let report = &result["structuredContent"];
        assert_eq!(report["data"]["passed"], exit == 0);
        assert_eq!(
            serde_json::from_str::<Value>(result["content"][0]["text"].as_str().unwrap()).unwrap(),
            *report
        );
        for key in ["op", "ok", "source", "data"] {
            assert_eq!(cli[key], report[key], "{key}");
            assert_eq!(cli[key], studio.value[key], "{key}");
        }
    }
}

#[test]
fn text_view_properties_queries_and_events_agree_in_cli_mcp_and_resources() {
    let root = tempfile::tempdir().unwrap();
    let mut input = start();
    let mut expected = Vec::new();
    for (index, name) in ["TextArea", "StyledText"].into_iter().enumerate() {
        let result = Command::new(binary(
            "XRACK_DEV_CLI",
            option_env!("CARGO_BIN_EXE_xrack-dev"),
        ))
        .arg("--workspace")
        .arg(root.path())
        .args(["language", "component", "--component", name, "--json"])
        .output()
        .unwrap();
        assert!(result.status.success());
        let cli: Value = serde_json::from_slice(&result.stdout).unwrap();
        expected.push(cli["data"].clone());
        input += &request(
            2 + 2 * index as u32,
            "tools/call",
            json!({"name":"xrack_language_component","arguments":{"component":name}}),
        );
        input += &request(
            3 + 2 * index as u32,
            "resources/read",
            json!({"uri":format!("xrack://builtin/components/{name}")}),
        );
    }
    let replies = exchange(root.path(), &input);
    assert_eq!(replies.len(), 5);
    for (spec, messages) in expected.iter().zip(replies[1..].as_chunks::<2>().0) {
        let tool = &messages[0]["result"]["structuredContent"]["data"];
        let resource: Value = serde_json::from_str(
            messages[1]["result"]["contents"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(tool, spec);
        assert_eq!(&resource, spec);
        let caret = &spec["properties"]["cursor-rectangle"];
        assert_eq!(caret["type"], "bounds2d");
        assert_eq!(caret["bindable"], false);
        let props = &spec["properties"];
        for name in [
            "selection-bold",
            "selection-italic",
            "selection-underline",
            "selection-strikethrough",
            "selection-overline",
            "selection-monospace",
            "selection-superscript",
            "selection-subscript",
        ] {
            assert_eq!(props[name]["type"], "checkstate");
            assert_eq!(props[name]["bindable"], false);
        }
        assert_eq!(props["table-depth"]["type"], "int");
        assert_eq!(props["table-depth"]["bindable"], false);
        assert_eq!(props["copy-with-formatting"]["type"], "bool");
        assert_eq!(props["hovered-link"]["type"], "string");
        assert!(
            spec["methods"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["signature"] == "link-at(x: length, y: length) -> string")
        );
        assert!(
            spec["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["signature"] == "link-activated(string)")
        );
        assert!(
            spec["methods"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["signature"]
                    == "get-formatted-text(start: int, end: int) -> styled-text"
                    && m["handlerOnly"] == false)
        );
    }
    let props = &expected[0]["properties"];
    assert_eq!(props["styled-content"]["twoWay"], true);
    assert_eq!(props["paste-with-formatting"]["type"], "bool");
    assert!(
        expected[0]["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["signature"] == "styled-edited(styled-text)")
    );
    for signature in [
        "toggle-bold()",
        "toggle-overline()",
        "set-text-color(color: color)",
        "set-text-background(color: color)",
        "reset-text-background()",
        "set-font-family(family: string)",
        "set-link(destination: string)",
        "insert-table-row()",
        "remove-table-row()",
        "insert-table-column()",
        "remove-table-column()",
        "toggle-table-header()",
        "remove-table()",
        "select-previous-cell()",
        "select-next-cell()",
        "remove-link()",
        "duplicate-selection()",
        "set-font-size(size: length)",
        "reset-font-family()",
        "reset-font-size()",
        "toggle-superscript()",
        "toggle-subscript()",
        "set-heading-level(level: int)",
        "set-paragraph-space-before(space: length)",
        "set-paragraph-space-after(space: length)",
        "set-font-weight(weight: int)",
        "reset-font-weight()",
        "set-letter-spacing(spacing: length)",
        "reset-letter-spacing()",
        "set-word-spacing(spacing: length)",
        "reset-word-spacing()",
        "set-font-features(features: string)",
        "reset-font-features()",
        "set-font-variations(axes: string)",
        "reset-font-variations()",
        "merge-cell-right()",
        "merge-cell-down()",
        "split-cell()",
        "set-table-width(width: length)",
        "set-table-width-percent(width: float)",
        "reset-table-width()",
        "set-column-width(width: length)",
        "set-column-width-percent(width: float)",
        "reset-column-width()",
        "set-cell-padding(padding: length)",
        "reset-cell-padding()",
        "set-cell-spacing(spacing: length)",
        "set-cell-vertical-alignment(alignment: TextVerticalAlignment)",
        "set-table-border-width(width: length)",
        "set-table-border-color(color: color)",
        "reset-table-border-color()",
        "set-paragraph-margin-left(space: length)",
        "set-paragraph-margin-right(space: length)",
        "set-first-line-indent(distance: length)",
        "set-paragraph-line-height(height: length)",
        "set-paragraph-line-height-factor(factor: float)",
        "reset-paragraph-line-height()",
        "set-quote-depth(depth: int)",
        "set-paragraph-background(color: color)",
        "reset-paragraph-background()",
        "insert-horizontal-rule()",
        "set-paragraph-alignment(alignment: TextHorizontalAlignment)",
        "set-paragraph-direction(direction: LayoutDirection)",
        "reset-paragraph-direction()",
        "reset-paragraph-alignment()",
        "set-bulleted-list()",
        "set-task-list()",
        "set-numbered-list(start: int)",
        "toggle-task()",
        "indent-list()",
        "outdent-list()",
        "clear-list()",
        "insert-formatted-text(fragment: styled-text)",
    ] {
        assert!(
            expected[0]["methods"]
                .as_array()
                .unwrap()
                .iter()
                .any(|method| method["signature"] == signature && method["handlerOnly"] == true),
            "{signature}"
        );
        assert!(
            !expected[1]["methods"]
                .as_array()
                .unwrap()
                .iter()
                .any(|method| method["signature"] == signature)
        );
    }
    assert_eq!(props["preedit-text"]["type"], "string");
    assert_eq!(props["cursor-color"]["type"], "color");
    assert_eq!(props["cursor-visible"]["type"], "bool");
    assert_eq!(props["cursor-width"]["type"], "length");
    assert_eq!(props["selection-handle-color"]["type"], "color");
    assert_eq!(props["selection-handle-radius"]["type"], "length");
    assert_eq!(props["selection-magnification"]["type"], "float");
    assert!(
        expected[1]["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["signature"] == "link-hovered(string)")
    );
}

#[test]
fn filtered_component_and_session_metadata_match_across_transports() {
    let root = tempfile::tempdir().unwrap();
    let mut input = start();
    let mut expected = Vec::new();
    for (tool, args, flags) in [
        (
            "xrack_language_component",
            json!({"component":"SceneView3D","member":"fixed-texture-size"}),
            vec![
                "language",
                "component",
                "--component",
                "SceneView3D",
                "--member",
                "fixed-texture-size",
            ],
        ),
        (
            "xrack_project_describe",
            json!({}),
            vec!["project", "describe"],
        ),
        ("xrack_session_list", json!({}), vec!["session", "list"]),
    ] {
        let result = Command::new(binary(
            "XRACK_DEV_CLI",
            option_env!("CARGO_BIN_EXE_xrack-dev"),
        ))
        .arg("--workspace")
        .arg(root.path())
        .args(flags)
        .arg("--json")
        .output()
        .unwrap();
        assert!(result.status.success());
        let cli: Value = serde_json::from_slice(&result.stdout).unwrap();
        expected.push(cli);
        input += &request(
            expected.len() as u32 + 1,
            "tools/call",
            json!({"name":tool,"arguments":args}),
        );
    }
    let replies = exchange(root.path(), &input);
    assert_eq!(replies.len(), expected.len() + 1);
    for (reply, cli) in replies.iter().skip(1).zip(expected) {
        let result = &reply["result"]["structuredContent"];
        assert_eq!(result["source"], cli["source"]);
        assert_eq!(result["data"], cli["data"]);
    }
    let properties = &replies[1]["result"]["structuredContent"]["data"]["properties"];
    assert_eq!(properties.as_object().unwrap().len(), 1);
    assert_eq!(properties["fixed-texture-size"]["type"], "bool");
}

#[test]
fn mcp_resources_are_scoped_references_without_file_access() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = Workspace::open(tmp.path()).unwrap();
    let project = format!("xrack://workspace/{}/project", ws.id());
    let meta = json!({"io.modelcontextprotocol/protocolVersion":"2026-07-28",
                      "io.modelcontextprotocol/clientCapabilities":{}});
    let input = start()
        + &request(2, "resources/list", json!({}))
        + &request(3, "resources/templates/list", json!({}))
        + &request(4, "resources/read", json!({"uri":project}))
        + &request(
            5,
            "resources/read",
            json!({"uri":"xrack://builtin/components/Button","_meta":meta}),
        )
        + &request(6, "resources/read", json!({"uri":"file:///secret"}))
        + &request(
            7,
            "resources/read",
            json!({"uri":"xrack://builtin/components/../private","_meta":meta}),
        )
        + &request(
            8,
            "resources/read",
            json!({"uri":"xrack://workspace/another/project"}),
        )
        + &request(
            9,
            "resources/read",
            json!({"uri":"xrack://builtin/components"}),
        )
        + &request(10, "resources/list", json!({"cursor":"unknown"}));
    let result = exchange(tmp.path(), &input);
    assert_eq!(result.len(), 10);
    assert!(result[0]["result"]["capabilities"]["resources"].is_object());
    assert_eq!(result[1]["result"]["resources"][0]["uri"], project);
    assert_eq!(
        result[2]["result"]["resourceTemplates"][0]["uriTemplate"],
        "xrack://builtin/components/{component}"
    );
    for idx in [3, 4, 8] {
        let content = &result[idx]["result"]["contents"][0];
        assert_eq!(content["mimeType"], "application/json");
        let data: Value = serde_json::from_str(content["text"].as_str().unwrap()).unwrap();
        assert_eq!(
            ws.read_resource(content["uri"].as_str().unwrap()),
            Some(data)
        );
    }
    assert_eq!(result[4]["result"]["resultType"], "complete");
    assert_eq!(result[5]["error"]["code"], -32002);
    assert_eq!(result[6]["error"]["code"], -32602);
    assert_eq!(result[7]["error"]["code"], -32002);
    assert_eq!(result[9]["error"]["code"], -32602);
}

#[test]
fn per_request_discovery_and_legacy_handshakes_are_independent() {
    let tmp = tempfile::tempdir().unwrap();
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion":"2026-07-28",
        "io.modelcontextprotocol/clientCapabilities":{}
    });
    let mut bad = meta.clone();
    bad["io.modelcontextprotocol/protocolVersion"] = json!("unsupported");
    let input = request(10, "server/discover", json!({"_meta":bad}))
        + &request(11, "server/discover", json!({"_meta":meta}))
        + &request(12, "tools/list", json!({"_meta":meta}))
        + &request(
            13,
            "tools/call",
            json!({"_meta":meta,"name":"xrack_project_describe","arguments":{}}),
        )
        + &request(14, "tools/list", json!({}))
        + &start()
        + &request(15, "tools/list", json!({}));
    let rows = exchange(tmp.path(), &input);
    assert_eq!(rows.len(), 7);
    assert_eq!(rows[0]["error"]["code"], -32022);
    assert_eq!(
        rows[1]["result"]["supportedVersions"],
        json!(["2026-07-28"])
    );
    assert_eq!(rows[1]["result"]["cacheScope"], "private");
    assert_eq!(rows[2]["result"]["resultType"], "complete");
    assert_eq!(
        rows[3]["result"]["structuredContent"]["op"],
        "project.describe@1"
    );
    assert_eq!(rows[4]["error"]["code"], -32002);
    assert_eq!(rows[6]["result"]["tools"], rows[2]["result"]["tools"]);
    assert!(rows[6]["result"].get("resultType").is_none());
}

#[test]
fn bounded_stdio_recovers_and_rejects_workspace_overrides() {
    let tmp = tempfile::tempdir().unwrap();
    let input = String::from("not-json\n")
        + &"x".repeat(70000)
        + "\n"
        + &request(0, "tools/list", json!({}))
        + &start()
        + &request(2, "tools/call", json!({"name":"no_such_tool"}))
        + &request(
            3,
            "tools/call",
            json!({"name":"xrack_project_describe","arguments":{"workspace":".."}}),
        )
        + &request(
            4,
            "tools/call",
            json!({"name":"xrack_language_check","arguments":{"entry":"../outside.xr"}}),
        )
        + &request(
            5,
            "tools/call",
            json!({"name":"xrack_language_component","arguments":{"component":"Button"}}),
        )
        + &request(6, "ping", json!({}));
    let replies = exchange(tmp.path(), &input);
    assert_eq!(replies.len(), 9);
    for (n, code) in [(0, -32700), (1, -32600), (2, -32002), (4, -32602)] {
        assert_eq!(replies[n]["error"]["code"], code);
    }
    for (n, code) in [(5, "INVALID_ARGUMENT"), (6, "DENIED")] {
        let result = &replies[n]["result"];
        assert_eq!(result["isError"], true);
        assert_eq!(result["structuredContent"]["error"]["code"], code);
    }
    assert_eq!(
        replies[7]["result"]["structuredContent"]["data"]["component"],
        "Button"
    );
    assert_eq!(replies[8]["id"], 6);
    assert_eq!(
        check_cli(tmp.path(), "../outside.xr", 4)["error"]["code"],
        "DENIED"
    );
}

#[test]
fn discovery_and_draft_readiness_follow_each_clients_actual_grants() {
    use xrack_devtools_bridge::Server;
    let dir = tempfile::tempdir().unwrap();
    let capabilities = [
        "studio.selection@1",
        "scene.describe@1",
        "scene.translate.preview@1",
        "scene.apply@1",
        "scene.undo@1",
        "transaction.status@1",
    ];
    let studio = Server::start(dir.path(), "studio.local", "Draft", &capabilities, |call| {
        // An otherwise editable host can become busy even for a granted client.
        Ok(json!({"editable":call.args["offset"] != 1}))
    })
    .unwrap();
    let live = Server::start(
        dir.path(),
        "live.ui",
        "Live",
        &["ui.tree@1", "ui.click@1", "ui.fill@1"],
        |_| unreachable!(),
    )
    .unwrap();
    let project = &studio.info.session_id;
    let app = &live.info.session_id;
    let ask = |id, name: &str, args: Value| {
        request(id, "tools/call", json!({"name":name,"arguments":args}))
    };
    let input = start()
        + &ask(2, "xrack_session_list", json!({}))
        + &ask(3, "xrack_session_describe", json!({"sessionId":project}))
        + &ask(4, "xrack_session_describe", json!({"sessionId":app}))
        + &ask(5, "xrack_studio_selection", json!({"sessionId":project}))
        + &ask(6, "xrack_scene_describe", json!({"sessionId":project}))
        + &ask(
            7,
            "xrack_scene_describe",
            json!({"sessionId":project,"offset":1}),
        );
    for (edit, control) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut flags = vec![];
        if edit {
            flags.push("--allow-edit");
        }
        if control {
            flags.push("--allow-control");
        }
        let rows = exchange_with(dir.path(), &input, &flags);
        let data = |i: usize| &rows[i]["result"]["structuredContent"]["data"];
        let sessions = data(1)["sessions"].as_array().unwrap();
        for (i, id) in [(2, project), (3, app)] {
            let listed = sessions.iter().find(|s| s["sessionId"] == *id).unwrap();
            assert_eq!(listed, data(i));
        }
        let has = |i: usize, op: &str| {
            data(i)["capabilities"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s == op)
        };
        assert!(has(2, "studio.selection@1") && has(3, "ui.tree@1"));
        assert_eq!(has(2, "scene.apply@1"), edit);
        assert_eq!(has(2, "transaction.status@1"), edit);
        assert_eq!(has(3, "ui.click@1"), control);
        assert_eq!(has(3, "ui.fill@1"), control);
        assert_eq!(data(4)["editable"], edit);
        assert_eq!(data(5)["editable"], edit);
        assert_eq!(data(6)["editable"], false);
    }
}

#[test]
fn a_mismatched_host_receipt_does_not_confirm_a_draft_write() {
    use xrack_devtools_bridge::Server;
    let root = tempfile::tempdir().unwrap();
    let editor = Server::start(
        root.path(),
        "studio.local",
        "Draft",
        &["scene.apply@1", "transaction.status@1"],
        |_| Ok(json!({"transactionId":"other-tx","operationKey":"different-key"})),
    )
    .unwrap();
    let mut args = json!({"sessionId":editor.info.session_id,"epoch":editor.info.epoch,"operationKey":"my-key"});
    let status = request(
        3,
        "tools/call",
        json!({"name":"xrack_transaction_status","arguments":args}),
    );
    args["expectedRevision"] = json!("3");
    args["planId"] = json!("approved");
    let apply = request(
        2,
        "tools/call",
        json!({"name":"xrack_scene_apply","arguments":args}),
    );
    let rows = exchange_with(
        root.path(),
        &(start() + &apply + &status),
        &["--allow-edit"],
    );
    let code = |i: usize| {
        let reply = &rows[i]["result"];
        assert_eq!(reply["isError"], true);
        assert!(reply["structuredContent"].get("data").is_none());
        &reply["structuredContent"]["error"]["code"]
    };
    assert_eq!(code(1), "OUTCOME_UNKNOWN");
    assert_eq!(code(2), "PROTOCOL_MISMATCH");
}

#[test]
fn a_late_positive_observation_cannot_satisfy_an_expired_wait() {
    use std::time::Duration;
    use xrack_devtools_bridge::Server;
    let root = tempfile::tempdir().unwrap();
    let app = Server::start(root.path(), "live.ui", "Slow", &["ui.wait@1"], |call| {
        if call.args["property"] == "late" {
            std::thread::sleep(Duration::from_millis(160));
        }
        Ok(json!({"matched":true, "generation":2, "property":{"value":true}}))
    })
    .unwrap();
    let wait = |id, property: &str, timeout: u32| {
        request(
            id,
            "tools/call",
            json!({
                "name":"xrack_ui_wait","arguments":{"sessionId":app.info.session_id,
                "property":property,"equals":true,"timeoutMs":timeout}
            }),
        )
    };
    let replies = exchange(
        root.path(),
        &(start() + &wait(2, "late", 20) + &wait(3, "ready", 2000)),
    );
    let data = |i: usize| &replies[i]["result"]["structuredContent"]["data"];
    assert_eq!(data(1)["matched"], false);
    assert_eq!(data(1)["timedOut"], true);
    assert!(data(1).get("property").is_none());
    assert_eq!(data(2)["matched"], true);
    assert_eq!(data(2)["timedOut"], false);
}

#[test]
fn cli_and_mcp_share_bounded_read_only_editor_pages() {
    use xrack_devtools_bridge::{Server, inspect};
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    let project = root.clone();
    let host=Server::start(&root,"live.ui","Editor probe",&["ui.text@1"],move|call|{
        let request=inspect::query(&call.op,&call.args)?;
        let reply=if request["textNode"]=="root/#secret"{
            json!({"textFault":"DENIED"})
        }else{
            json!({"generation":3,"snapshotId":"3-41","nodeKey":request["textNode"],"kind":"TextArea",
                "documentRevision":"18","input":{"composing":true,"preeditRange":[12,15]},
                "layout":{"space":"logical-window","caret":[28,42,2,21]},
                "format":{"images":1,"links":2},"selection":{"anchor":12,"caret":4,"reversed":true},
                "items":[{"index":request["offset"],"marks":["bold"],"displayRange":[0,16]}],
                "count":9,"offset":request["offset"],"nextOffset":1,"unit":"line",
                "properties":[{"value":"not part of this projection"}],"sourceVersions":{"private":3}})
        };
        inspect::project(&project,&call.op,&call.args,reply)
    }).unwrap();
    let id = &host.info.session_id;
    let cli = Command::new(binary(
        "XRACK_DEV_CLI",
        option_env!("CARGO_BIN_EXE_xrack-dev"),
    ))
    .arg("--workspace")
    .arg(&root)
    .args([
        "ui",
        "text",
        "--session",
        id,
        "--node",
        "root/#body",
        "--generation",
        "3",
        "--limit",
        "1",
        "--json",
    ])
    .output()
    .unwrap();
    assert!(cli.status.success(), "{cli:?}");
    let expected: Value = serde_json::from_slice(&cli.stdout).unwrap();
    let ask = |num, mut args: Value| {
        args["sessionId"] = json!(id);
        request(
            num,
            "tools/call",
            json!({"name":"xrack_ui_text","arguments":args}),
        )
    };
    let stream = start()
        + &ask(2, json!({"nodeKey":"root/#body","generation":3,"limit":1}))
        + &ask(
            3,
            json!({"nodeKey":"root/#body","snapshotId":"3-40","offset":1}),
        )
        + &ask(4, json!({"nodeKey":"root/#body","generation":2}))
        + &ask(5, json!({"nodeKey":"root/#secret"}));
    let replies = exchange(&root, &stream);
    let report = |i: usize| &replies[i]["result"]["structuredContent"];
    let page = &report(1)["data"];
    assert_eq!(page, &expected["data"]);
    assert_eq!(page["selection"]["reversed"], true);
    assert_eq!(page["input"]["preeditRange"], json!([12, 15]));
    assert_eq!(page["layout"]["caret"], json!([28, 42, 2, 21]));
    assert!(page.get("properties").is_none() && page.get("sourceVersions").is_none());
    assert_eq!(report(2)["error"]["code"], "CURSOR_STALE");
    assert_eq!(report(3)["error"]["code"], "REVISION_CONFLICT");
    assert_eq!(report(4)["error"]["code"], "DENIED");
}

#[test]
fn separate_mcp_process_cannot_control_an_unapproved_session() {
    use xrack_devtools_bridge::{Server, inspect};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let project = root.clone();
    let host=Server::start(&root,"live.ui","Live contract",
        &["ui.tree@1","ui.node@1","ui.click@1","ui.wait@1","profile.read@1"],move |call| {
        if call.op=="ui.click@1" {
            return Ok(json!({"applied":true,"generation":call.args["generation"]}));
        }
        let state=json!({
            "trace":{"generation":4,"frames":[]},
            "properties":[{"name":"ready","value":true}],
            "tree":{"nodes":[{"key":"root","kind":"Window","source":{"file":project.join("app.xr")},"properties":[]}]},
            "updatePlan":{"entries":[{"component":"App","decisions":[{"renderInputs":["width"]}]}]},
            "renderSamples":[{"frame":9,"cpuMicros":513}],
            "presentedFrames":[]
        });
        inspect::project(&project,&call.op,&call.args,state)
    }).unwrap();
    let session = &host.info.session_id;
    let ask = |id: u32, name: &str, mut args: Value| {
        args["sessionId"] = json!(session);
        request(id, "tools/call", json!({"name":name,"arguments":args}))
    };
    let click = ask(
        2,
        "xrack_ui_click",
        json!({"generation":4,"epoch":host.info.epoch,"id":"submit"}),
    );
    let mut input = start() + &click;
    input += &ask(3, "xrack_ui_tree", json!({}));
    input += &ask(4, "xrack_ui_node", json!({"nodeKey":"root","generation":3}));
    input += &ask(
        5,
        "xrack_ui_wait",
        json!({"property":"ready","equals":true}),
    );
    input += &ask(6, "xrack_profile_read", json!({"inputProperty":"width"}));
    input += &ask(
        7,
        "xrack_ui_wait",
        json!({"property":"ready","equals":false,"timeoutMs":1}),
    );
    let replies = exchange(&root, &input);
    assert_eq!(replies[1]["error"]["code"], -32602);
    let report = |i: usize| &replies[i]["result"]["structuredContent"];
    assert_eq!(report(2)["data"]["nodes"][0]["source"]["file"], "app.xr");
    assert_eq!(report(2)["source"]["generation"], 4);
    assert_eq!(report(3)["error"]["code"], "REVISION_CONFLICT");
    assert_eq!(report(4)["data"]["matched"], true);
    assert_eq!(report(5)["data"]["renderSamples"][0]["frame"], 9);
    assert_eq!(report(5)["data"]["presentedFrames"], json!([]));
    assert_eq!(report(6)["data"]["matched"], false);
    let control = start()
        + &click
        + &ask(
            9,
            "xrack_ui_click",
            json!({"epoch":"stale","generation":4,"id":"submit"}),
        );
    let enabled = exchange_with(&root, &control, &["--allow-control"]);
    assert_eq!(
        enabled[1]["result"]["structuredContent"]["data"]["applied"],
        true
    );
    assert_eq!(
        enabled[2]["result"]["structuredContent"]["error"]["code"],
        "SESSION_GONE"
    );
    let other = tempfile::tempdir().unwrap();
    let foreign = exchange(
        other.path(),
        &(start() + &ask(8, "xrack_ui_tree", json!({}))),
    );
    assert_eq!(
        foreign[1]["result"]["structuredContent"]["error"]["code"],
        "SESSION_GONE"
    );
}

#[test]
fn persistent_mcp_recovers_a_receipt_only_for_the_original_identity_and_workspace() {
    use std::sync::Mutex;
    use xrack_devtools_bridge::{Fault, Server};
    let project = tempfile::tempdir().unwrap();
    let private = tempfile::tempdir().unwrap();
    let state = private.path().join("client.json");
    let another = private.path().join("other.json");
    let remembered = Mutex::new(None::<String>);
    let host = Server::start(
        project.path(),
        "studio.local",
        "Demo",
        &["scene.apply@1", "transaction.status@1"],
        move |call| {
            let mut owner = remembered.lock().unwrap();
            if call.op == "scene.apply@1" {
                *owner = Some(call.caller.clone());
            }
            if owner.as_ref() != Some(&call.caller) {
                return Err(Fault::new("OUTCOME_UNKNOWN", "No retained receipt"));
            }
            Ok(json!({"operationKey":call.args["operationKey"],"transactionId":"committed"}))
        },
    )
    .unwrap();
    let execute = |tool: &str, path: Option<&Path>| {
        let mut args = json!({"sessionId":host.info.session_id,"epoch":host.info.epoch,"operationKey":"known"});
        if tool == "xrack_scene_apply" {
            args["planId"] = json!("plan");
            args["expectedRevision"] = json!("1");
        }
        let mut flags = vec!["--allow-edit"];
        if let Some(file) = path {
            flags.extend(["--client-state", file.to_str().unwrap()]);
        }
        let input = start() + &request(2, "tools/call", json!({"name":tool,"arguments":args}));
        let reply = exchange_with(project.path(), &input, &flags);
        reply[1]["result"]["structuredContent"].clone()
    };
    let done = execute("xrack_scene_apply", Some(&state));
    assert_eq!(done["data"]["transactionId"], "committed");
    let stored: Value = serde_json::from_slice(&fs::read(&state).unwrap()).unwrap();
    assert!(!done.to_string().contains(stored["id"].as_str().unwrap()));
    let query = |path| execute("xrack_transaction_status", path);
    assert_eq!(query(Some(&state))["data"], done["data"]);
    assert_eq!(query(Some(&another))["error"]["code"], "OUTCOME_UNKNOWN");
    assert_eq!(query(None)["error"]["code"], "OUTCOME_UNKNOWN");
    let other = tempfile::tempdir().unwrap();
    assert!(
        Workspace::open(other.path())
            .unwrap()
            .for_mcp_with_state(&state)
            .is_err()
    );
    let inside = project.path().join("identity");
    assert!(
        Workspace::open(project.path())
            .unwrap()
            .for_mcp_with_state(&inside)
            .is_err()
    );
    assert!(!inside.exists());
    let user_file = private.path().join("existing");
    fs::write(&user_file, "untouched").unwrap();
    assert!(
        Workspace::open(project.path())
            .unwrap()
            .for_mcp_with_state(&user_file)
            .is_err()
    );
    assert_eq!(fs::read_to_string(user_file).unwrap(), "untouched");
}

#[test]
fn host_must_register_cases_and_tools_cannot_override_the_runner() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let config = root.join("trusted.json");
    let compiler = binary("XRACK_DEV_CLI", option_env!("CARGO_BIN_EXE_xrack-dev"));
    fs::write(
        &config,
        json!({
            "workspace":root,"compiler":compiler,
            "cases":{"local":{"kind":"ui","file":"registered.xrtest"}}
        })
        .to_string(),
    )
    .unwrap();
    let ask = |id, arguments| {
        request(
            id,
            "tools/call",
            json!({"name":"xrack_test_run","arguments":arguments}),
        )
    };
    let input = start()
        + &request(2, "tools/list", json!({}))
        + &ask(3, json!({"caseId":"other"}))
        + &ask(4, json!({"caseId":"local","executable":"other"}))
        + &ask(5, json!({"caseId":"local"}));
    let hidden = exchange(&root, &input);
    assert_eq!(hidden[2]["error"]["code"], -32602);
    let enabled = exchange_with(&root, &input, &["--tasks", config.to_str().unwrap()]);
    let tools = enabled[1]["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|d| d["name"] == "xrack_test_run"));
    assert!(!tools.iter().any(|d| d["name"] == "xrack_release_verify"));
    assert_eq!(
        enabled[2]["result"]["structuredContent"]["error"]["code"],
        "DENIED"
    );
    assert_eq!(
        enabled[3]["result"]["structuredContent"]["error"]["code"],
        "INVALID_ARGUMENT"
    );
    assert_eq!(
        enabled[4]["result"]["structuredContent"]["error"]["code"],
        "NOT_FOUND"
    );
    let other = tempfile::tempdir().unwrap();
    assert!(
        Workspace::open(other.path())
            .unwrap()
            .with_tasks(Some(&config))
            .is_err()
    );
}

#[cfg(unix)]
#[test]
fn legacy_socket_read_is_bound_to_the_project_and_cannot_send_input() {
    use std::{
        io::{BufRead, BufReader},
        os::unix::{
            fs::{DirBuilderExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
        time::{Duration, Instant},
    };
    let project = tempfile::tempdir().unwrap();
    let source = project.path().join("main.xr");
    fs::write(&source, "export component App inherits Window {}").unwrap();
    let source = source.canonicalize().unwrap();
    let pid = std::process::id();
    let stamp = &xrack_devtools_bridge::random_id().unwrap()[..12];
    let id = format!("{pid}-{stamp}");
    let dir = std::env::temp_dir().join(format!("xra-{id}"));
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    struct Sockets(PathBuf);
    impl Drop for Sockets {
        fn drop(&mut self) {
            for name in ["s", "q"] {
                let _ = fs::remove_file(self.0.join(name));
            }
            let _ = fs::remove_dir(&self.0);
        }
    }
    let _guard = Sockets(dir.clone());
    let snapshots = UnixListener::bind(dir.join("s")).unwrap();
    let models = UnixListener::bind(dir.join("q")).unwrap();
    let folder = project.path().join(".xrack-live");
    fs::create_dir(&folder).unwrap();
    let meta = folder.join(format!("{id}.json"));
    fs::write(&meta,json!({"version":1,"component":"App","pid":pid,"source":source,"socket":dir.join("s"),"querySocket":dir.join("q")}).to_string()).unwrap();
    fs::set_permissions(meta, fs::Permissions::from_mode(0o600)).unwrap();
    let accept = |listener: &UnixListener| -> UnixStream {
        listener.set_nonblocking(true).unwrap();
        let until = Instant::now() + Duration::from_secs(8);
        loop {
            if let Ok((s, _)) = listener.accept() {
                s.set_nonblocking(false).unwrap();
                s.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
                return s;
            }
            assert!(Instant::now() < until, "legacy socket was never contacted");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let versions = json!({(source.to_str().unwrap()): 112});
    let host = std::thread::spawn(move || {
        let snapshot = json!({"version":1,"sourceVersions":versions,"trace":{"generation":3},
            "tree":{"nodes":[{"key":"root","kind":"Window"}]}});
        writeln!(accept(&snapshots), "{snapshot}").unwrap();
        let mut client = accept(&models);
        let mut line = String::new();
        BufReader::new(&client).read_line(&mut line).unwrap();
        let query: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(query["property"], "items");
        assert!(query.get("input").is_none());
        let page = json!({"generation":3,"sourceVersions":versions,"count":1,"items":["one"]});
        writeln!(client, "{page}").unwrap();
        let mut foreign = snapshot;
        foreign["sourceVersions"] = json!({"/different-project/main.xr":112});
        writeln!(accept(&snapshots), "{foreign}").unwrap();
    });
    let tool = |request_id, name: &str, mut args: Value| {
        args["sessionId"] = json!(id);
        request(
            request_id,
            "tools/call",
            json!({"name":name,"arguments":args}),
        )
    };
    let input = start()
        + &tool(2, "xrack_ui_tree", json!({}))
        + &tool(
            3,
            "xrack_ui_model_read",
            json!({"generation":3,"nodeKey":"root","property":"items"}),
        )
        + &tool(
            4,
            "xrack_ui_click",
            json!({"epoch":stamp,"generation":3,"id":"do-not-send"}),
        )
        + &tool(5, "xrack_ui_text", json!({"nodeKey":"root","limit":1}))
        + &tool(6, "xrack_ui_tree", json!({}));
    let replies = exchange_with(project.path(), &input, &["--allow-control"]);
    let data = |i: usize| &replies[i]["result"]["structuredContent"];
    assert_eq!(data(1)["data"]["nodes"][0]["key"], "root", "{replies:?}");
    assert_eq!(data(2)["data"]["items"][0], "one");
    assert_eq!(data(2)["data"]["sourceVersions"], json!({"main.xr":112}));
    assert_eq!(data(3)["error"]["code"], "CAPABILITY_MISSING");
    assert_eq!(data(4)["error"]["code"], "CAPABILITY_MISSING");
    assert_eq!(data(5)["error"]["code"], "DENIED");
    host.join().unwrap();
}

// Required inputs use "!". Changing a published signature is a deliberate
// contract decision, independent of help text, ordering and Rust enum names.
const V1: &str = r#"assets_validate background caseId!
game_inspect expectedTick limit offset sessionId! worldId
game_replay background caseId! steps!
game_step background caseId! steps!
job_cancel jobId!
job_status jobId!
language_check entry! source
language_component component! member
language_components limit offset query
language_definition character! entry! file line! snapshotId
language_references character! entry! file limit line! offset snapshotId
language_symbols entry! limit offset query snapshotId
profile_read component element frame inputProperty limit sessionId!
profile_summary generation sessionId!
project_describe
project_preflight background caseId! steps!
release_verify background caseId!
scene_apply epoch! expectedRevision! operationKey! planId! sessionId!
scene_describe documentId expectedRevision limit offset sessionId!
scene_plan_status epoch! planId! sessionId!
scene_snapshot background caseId! ticks view
scene_translate_preview delta! documentId! epoch! expectedRevision! ids! selectionToken! sessionId! space!
scene_undo documentId! epoch! expectedRevision! operationKey! sessionId! transactionId!
session_describe sessionId!
session_list
studio_selection sessionId!
test_list
test_run background caseId!
transaction_status epoch! operationKey! sessionId!
ui_calls generation limit sessionId!
ui_click epoch! generation! id! sessionId!
ui_diagnostics sessionId!
ui_fill epoch! generation! id! sessionId! text!
ui_model_read generation limit modelRevision nodeKey! offset property! sessionId!
ui_node generation nodeKey! sessionId!
ui_recording sessionId!
ui_spatial generation limit offset sessionId! snapshotId viewport
ui_stack frame! generation sessionId!
ui_text generation limit nodeKey! offset sessionId! snapshotId
ui_tree generation limit offset sessionId! snapshotId
ui_wait equals! field generation nodeKey property! sessionId! timeoutMs"#;

#[test]
fn every_v1_tool_has_a_matching_cli_and_closed_wire_contract() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let cli = binary("XRACK_DEV_CLI", option_env!("CARGO_BIN_EXE_xrack-dev"));
    let registry = root.join("all.json");
    // Discovery uses approved runners but does not launch any of the cases.
    fs::write(
        &registry,
        json!({"workspace":root,"studio":cli,"compiler":cli,"cases":{
            "map":{"kind":"trial","project":"game.xrgame","input":"walk.json"},
            "media":{"kind":"audio","directory":"audio"},
            "release":{"kind":"release","index":"cook","installed":"install"},
            "ui":{"kind":"ui","file":"test.xrtest"}
        }})
        .to_string(),
    )
    .unwrap();
    let response = exchange_with(
        &root,
        &(start() + &request(2, "tools/list", json!({}))),
        &[
            "--allow-control",
            "--allow-edit",
            "--tasks",
            registry.to_str().unwrap(),
        ],
    );
    let wire = response[1]["result"]["tools"].as_array().unwrap();
    assert_eq!(wire.len(), xrack_devtools::OPERATIONS.len());
    let mut signatures = Vec::new();
    for desc in xrack_devtools::OPERATIONS {
        let found = wire.iter().find(|v| v["name"] == desc.tool).unwrap();
        let name = desc.tool.strip_prefix("xrack_").unwrap();
        assert_eq!(
            name,
            desc.id().strip_suffix("@1").unwrap().replace('.', "_")
        );
        assert_eq!(found["inputSchema"], desc.input_schema());
        assert_eq!(found["inputSchema"]["additionalProperties"], false);
        assert_eq!(found["outputSchema"], desc.output_schema());
        assert_eq!(
            found["outputSchema"]["properties"]["op"]["const"],
            desc.id()
        );
        assert_eq!(found["annotations"]["readOnlyHint"], desc.read_only());
        let result = Command::new(&cli)
            .args([desc.group, desc.verb, "--help"])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let help = String::from_utf8(result.stdout).unwrap();
        let mut args = Vec::new();
        for p in desc.parameters {
            assert!(
                help.contains(&format!("--{}", p.flag)),
                "missing {} in {help}",
                p.flag
            );
            args.push(format!("{}{}", p.key, if p.required { "!" } else { "" }));
        }
        args.sort();
        signatures.push(format!("{name} {}", args.join(" ")).trim_end().to_string());
    }
    signatures.sort();
    assert_eq!(signatures.join("\n"), V1);
}

#[test]
fn a_cancelled_foreground_wait_is_silent_and_releases_the_stdio_worker() {
    use std::{sync::mpsc, time::Duration};
    use xrack_devtools_bridge::Server;
    let root = tempfile::tempdir().unwrap();
    let (started, observed) = mpsc::sync_channel(1);
    let host = Server::start(root.path(), "live.ui", "Demo", &["ui.wait@1"], move |_| {
        let _ = started.try_send(());
        Ok(json!({"generation":4,"matched":false}))
    })
    .unwrap();
    let mut child = Command::new(binary(
        "XRACK_DEV_MCP",
        option_env!("CARGO_BIN_EXE_xrack-mcp"),
    ))
    .arg("--workspace")
    .arg(root.path())
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .spawn()
    .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let query = request(
        2,
        "tools/call",
        json!({"name":"xrack_ui_wait","arguments":{
        "sessionId":host.info.session_id,"property":"ready","equals":true,"timeoutMs":10000}}),
    );
    write!(stdin, "{}{query}", start()).unwrap();
    stdin.flush().unwrap();
    observed.recv_timeout(Duration::from_secs(8)).unwrap();
    let cancel =
        json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":2}});
    write!(stdin, "{cancel}\n{}", request(3, "ping", json!({}))).unwrap();
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let responses: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(responses.len(), 2, "{responses:?}");
    assert_eq!(responses[0]["id"], 1);
    assert_eq!(responses[1]["id"], 3);
    assert_eq!(responses[1]["result"], json!({}));
}
