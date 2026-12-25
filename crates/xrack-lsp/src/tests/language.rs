use super::*;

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

    let appearance = request_at(
        "textDocument/hover",
        URI,
        "component App inherits Window { color-scheme: System.color-|scheme(); }",
        None,
    );
    assert!(
        appearance["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("System.color-scheme() -> ColorScheme")
    );

    let incomplete = complete_at("component App inherits Window { color-scheme: System.color-| }");
    assert!(
        incomplete
            .iter()
            .any(|item| item["label"] == "color-scheme")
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
fn completes_nonvisual_templates_observers_and_predicates() {
    for (source, label) in [
        ("component Store inherits Obj|", "Object"),
        (
            "component Store inherits Object { private function reset() {} } component App inherits Window { store := Store {} callback run() => { let m| } }",
            "mut",
        ),
        (
            "component App inherits Window { cache := Map<string, int> {} callback run() => { cache.co| } }",
            "contains",
        ),
        (
            "component App inherits Window { out property <int> n <- Model.su|; }",
            "sum",
        ),
        (
            "struct RowData { score: int } component App inherits Window { in property <[RowData]> rows; out property <int> n <- Model.sum(root.rows, row => row.sc|); }",
            "score",
        ),
        ("component App inherits Window { moun| }", "mounted"),
    ] {
        let items = complete_at(source);
        assert!(
            items.iter().any(|item| item["label"] == label),
            "{source}: {items:?}"
        );
    }
    let source = "component Store inherits Object { private function reset() {} } component App inherits Window { store := Store {} callback run() => { store.re| } }";
    assert!(
        !complete_at(source)
            .iter()
            .any(|item| item["label"] == "reset")
    );
}

#[test]
fn mutable_locals_are_visible_in_loop_bodies_and_returns() {
    let source = "component Demo inherits Window { callback sum() -> int => { let mut total: int = 0; for i in 3 { total += i; } return total; } }";
    assert!(analysis::analyze(URI, source, None).diagnostics.is_empty());
    let items = complete_at(&source.replace("return total;", "return tot|"));
    assert!(
        items.iter().any(|item| item["label"] == "total"),
        "{items:?}"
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
fn signal_listeners_are_typed_and_emit_is_sender_only() {
    let source = r#"struct Hit { amount: int }
component Player inherits Object {
    signal damaged(report: Hit);
    callback adjust(value: int) -> int => { value }
    public function hit() { root.damaged.emit(Hit { amount: 3 }); }
}
component Arena inherits Window {
    out property <int> total;
    player := Player {}
    on player.damaged(hit) => { root.total += hit.amount; }
}"#;
    let result = analysis::analyze(URI, source, None);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    for (before, after, expected) in [
        ("signal damaged(report: Hit);", "sign|", "signal"),
        (
            "root.damaged.emit(Hit { amount: 3 });",
            "root.damaged.em|",
            "emit",
        ),
        ("on player.damaged(hit)", "on player.dam|", "damaged"),
        ("hit.amount;", "hit.amo|", "amount"),
        (
            "player := Player {}",
            "player := Player { dam| }",
            "damaged",
        ),
    ] {
        let items = complete_at(&source.replace(before, after));
        assert!(
            items.iter().any(|item| item["label"] == expected),
            "{expected}: {items:?}"
        );
    }
    let external = complete_at(&source.replace("hit.amount;", "player.damaged.|"));
    assert!(!external.iter().any(|item| item["label"] == "emit"));
    let hint = source.split_once("emit(").unwrap().0.to_owned() + "emit(";
    let help = completion::signature_help(
        &hint,
        analysis::Source::new(&hint).coordinates(hint.len()),
        None,
    );
    assert_eq!(help["signatures"][0]["label"], "damaged.emit(report: Hit)");
    for reference in ["player.damaged(hit)", "root.damaged.emit"] {
        let marker = source.replace(reference, &reference.replace("damaged", "dam|aged"));
        let def = request_at("textDocument/definition", URI, &marker, None);
        assert_eq!(def["range"]["start"]["line"], 2, "{def:?}");
        let hover = request_at("textDocument/hover", URI, &marker, None);
        assert!(hover.to_string().contains("signal damaged"), "{hover:?}");
    }
}

#[test]
fn imported_signals_use_the_open_sender_for_completion_definition_and_rename() {
    let root = workspace_fixture("signal-refs");
    let uri = workspace_file_uri(&root.join("game.xr"));
    let actor = workspace_file_uri(&root.join("actor.xr"));
    std::fs::write(
        root.join("actor.xr"),
        "export component Actor inherits Object {}",
    )
    .unwrap();
    let module = "export component Actor inherits Object { signal moved(delta: int); public function step() { root.moved.emit(1); } }";
    let source = r#"import { Actor as Player } from "actor.xr";
component Demo inherits Window {
    out property <int> count;
    hero := Player {}
    on hero.moved(delta) => { root.count += delta; }
}"#;
    let workspace =
        completion::Workspace::new(&uri, [(actor.as_str(), module)].into_iter()).unwrap();
    let items = complete_in(&source.replace("moved(delta)", "mov|"), Some(&workspace));
    assert!(
        items.iter().any(|item| item["label"] == "moved"),
        "{items:?}"
    );
    let def = request_at(
        "textDocument/definition",
        &uri,
        &source.replace("moved(delta)", "mo|ved(delta)"),
        Some(&workspace),
    );
    assert_eq!(def["uri"], actor);
    let open = |uri: &str, text: &str| json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"version":1,"text":text}}});
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"rootUri":workspace.uri(&root).unwrap()}}),
        open(&actor, module),
        open(&uri, source),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/rename","params":{"textDocument":{"uri":uri},"position":{"line":4,"character":14},"newName":"shifted"}}),
    ]);
    let response = messages.iter().find(|m| m["id"] == 2).unwrap();
    let changes = &response["result"]["changes"];
    assert_eq!(
        changes[&actor].as_array().map(Vec::len),
        Some(2),
        "{response}"
    );
    assert_eq!(
        changes[&uri].as_array().map(Vec::len),
        Some(1),
        "{response}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn actor_properties_and_separated_root_signals_resolve_in_the_editor_buffer() {
    let source = r#"export component ActorLogic inherits Object {
    signal group-message(name: string, value: int);
    private property <int> received: 0;
    callback travel-motion(state: int, reset-on-teleport: bool);
    public function tick(frame: int, hp: int) {}
    on root.group-message(name, value) => {
        root.received += 1;
        root.travel-motion(value, true);
    }
}"#;
    let result = analysis::analyze(URI, source, None);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    for (before, marker, line, partial, label) in [
        (
            "on root.group-message",
            "on root.group-m|essage",
            1,
            "on root.gro|",
            "group-message",
        ),
        (
            "root.received",
            "root.rec|eived",
            2,
            "root.rec|",
            "received",
        ),
        (
            "root.travel-motion",
            "root.trav|el-motion",
            3,
            "root.trav|",
            "travel-motion",
        ),
    ] {
        let definition = request_at(
            "textDocument/definition",
            URI,
            &source.replace(before, marker),
            None,
        );
        assert_eq!(definition["range"]["start"]["line"], line, "{definition:?}");
        let items = complete_at(&source.replace(before, partial));
        assert!(
            items.iter().any(|entry| entry["label"] == label),
            "{label}: {items:?}"
        );
    }
    let messages = exchange(vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":URI,"version":1,"text":source}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/rename","params":{"textDocument":{"uri":URI},"position":{"line":6,"character":16},"newName":"deliveries"}}),
    ]);
    let result = messages.iter().find(|m| m["id"] == 2).unwrap();
    assert_eq!(
        result["result"]["changes"][URI].as_array().map(Vec::len),
        Some(2),
        "{result}"
    );
}

#[test]
fn actor_kit_completes_and_resolves_imported_wave_functions() {
    let root = workspace_fixture("actor-kit-completion");
    std::fs::write(root.join("WaveGrid.xr"),
        "export global WaveGrid { public pure function place(index:int)->int { 120 + index * 30 } }"
    ).unwrap();
    let paths = completion::Workspace::new(&fixture_uri("wave.xr"), std::iter::empty()).unwrap();
    let uri = paths.uri(&root.join("wave.xr")).unwrap();
    let source = r#"import { WaveGrid } from "WaveGrid.xr";
export component ActorLogic inherits Object {
    callback spawn-tree(x:int,y:int);
    public function tick(frame:int,hp:int) {
        for i in 20 {root.spawn-tree(WaveGrid.|, 300);}
    }
}"#;
    let ws = completion::Workspace::new(&uri, std::iter::empty()).unwrap();
    let (left, right) = source.split_once('|').unwrap();
    let (line, column) = analysis::Source::new(source).coordinates(left.len());
    let items = completion::complete(&format!("{left}{right}"), line, column, Some(&ws));
    assert!(
        items.iter().any(|item| item["label"] == "place"),
        "{items:?}"
    );
    let full = source.replace("WaveGrid.|", "WaveGrid.pl|ace(i)");
    let result = request_at("textDocument/definition", &uri, &full, Some(&ws));
    assert_eq!(result["uri"], paths.uri(&root.join("WaveGrid.xr")).unwrap());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn kit_json_offers_typed_resources_including_unsaved_changes() {
    let root = workspace_fixture("kit-resource-completion");
    let paths = completion::Workspace::new(&fixture_uri("battle.xr"), std::iter::empty()).unwrap();
    let uri = paths.uri(&root.join("battle.xr")).unwrap();
    let kit = paths.uri(&root.join("kit.json")).unwrap();
    std::fs::write(root.join("kit.json"), r#"{"resources":{}}"#).unwrap();
    let raw = r#"{"resources":{
  "strike":{"kind":"ability","damage":12,"cooldown":"500ms"},
  "warden":{"kind":"enemy","health":96,"abilities":["strike"],"behavior":"watch"},
  "watch":{"kind":"behavior","team":1,"speed":3,"sight":10,"leash":20}
}}"#;
    let ws = completion::Workspace::new(&uri, [(kit.as_str(), raw)].into_iter()).unwrap();
    let code = r#"import { GameData } from "kit.json";
export component Test inherits Window { out property <int> hp <- GameData.|; }"#;
    let (before, after) = code.split_once('|').unwrap();
    let (line, column) = analysis::Source::new(code).coordinates(before.len());
    let items = completion::complete(&format!("{before}{after}"), line, column, Some(&ws));
    assert!(items.iter().any(|i| i["label"] == "warden"), "{items:?}");
    let decl = request_at(
        "textDocument/definition",
        &uri,
        &code.replace("GameData.|", "GameData.wa|rden.health"),
        Some(&ws),
    );
    assert_eq!(decl["uri"], kit);
    assert_eq!(decl["range"]["start"]["line"], 2);
    let member = code.replace("GameData.|", "GameData.warden.|");
    let (before, after) = member.split_once('|').unwrap();
    let (line, column) = analysis::Source::new(&member).coordinates(before.len());
    let items = completion::complete(&format!("{before}{after}"), line, column, Some(&ws));
    for name in ["abilities", "behavior", "ability"] {
        assert!(items.iter().any(|i| i["label"] == name), "{items:?}");
    }
    let member = code.replace("GameData.|", "GameData.warden.ability.attack.|");
    let (before, after) = member.split_once('|').unwrap();
    let (line, column) = analysis::Source::new(&member).coordinates(before.len());
    let fields = completion::complete(&format!("{before}{after}"), line, column, Some(&ws));
    for name in ["combo-next", "hit-frame", "socket", "samples"] {
        assert!(fields.iter().any(|i| i["label"] == name), "{fields:?}");
    }
    let member = code.replace("GameData.|", "GameData.warden.ability.delivery.|");
    let (before, after) = member.split_once('|').unwrap();
    let (line, column) = analysis::Source::new(&member).coordinates(before.len());
    let fields = completion::complete(&format!("{before}{after}"), line, column, Some(&ws));
    assert!(
        fields.iter().any(|i| i["label"] == "projectile-speed"),
        "{fields:?}"
    );
    assert!(
        complete_at("component Test inherits Window { property <int> cd: Native.game-ti|; }")
            .iter()
            .any(|i| i["label"] == "game-ticks")
    );
    std::fs::remove_dir_all(root).unwrap();
}
