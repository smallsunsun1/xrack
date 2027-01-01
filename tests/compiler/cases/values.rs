use crate::*;

#[test]
fn aot_emits_exact_math_constants_without_rounding_nearby_literals() {
    let source = r#"
        component Orbit inherits Window {
            out property <float> half-turn: Math.pi;
            out property <float> turn: Math.tau;
            out property <float> rate: Math.e;
            out property <float> near: 3.141592653589794;
            out property <float> quarter: Math.pi / 2.0;
            out property <float> offset: 3.14;
            out property <float> diagonal: 0.7071067811865476;
            out property <float> adjacent: 0.7071067811865475;
            out property <vector3d> angles: Vector3D.new(-Math.pi, 0, Math.tau);
        }
    "#;
    let rust = compile(source, "orbit.xr")
        .unwrap()
        .rust
        .to_string()
        .replace(' ', "");
    for name in ["PI", "TAU", "E", "FRAC_PI_2", "FRAC_1_SQRT_2"] {
        assert!(
            rust.contains(&format!("::core::f64::consts::{name}")),
            "{name}"
        );
    }
    for decimal in ["3.141592653589794", "3.14", "0.7071067811865475"] {
        let bits = decimal.parse::<f64>().unwrap().to_bits();
        assert!(
            rust.contains(&format!("f64::from_bits({bits}u64)")),
            "{decimal}"
        );
    }
    assert!(!rust.contains("3.141592653589793f64"));
}

#[test]
fn web_bindings_preserve_types_visibility_and_callable_kinds() {
    fn generate(source: &str) -> Result<String, String> {
        let preview = xrack_compiler::prepare_preview(source, "host.xr", Default::default())
            .map_err(|error| error.to_string())?;
        let schema = xrack_compiler::host_interface(&preview.module)?;
        xrack_compiler::codegen::generate_web_bindings(&schema)
    }
    let bindings = generate(
        r#"
        export struct Entry { full-name: string, tags: [string] }
        export enum ResultState { Empty, Success(Entry), Failure { fields: int, message: string } }
        export global Settings { in-out property <string> locale-name: "en"; }
        export component App inherits Window {
            property <int> hidden-counter: 0;
            in-out property <[Entry]> rows: [];
            in-out property <ResultState> state: ResultState::Empty;
            out property <int> count <- Model.count(root.rows);
            signal selected(row: Entry);
            public function choose(row: Entry) { root.selected.emit(row); }
        }
        "#,
    )
    .unwrap();
    for signature in [
        "fullName: string",
        "tags: Array<string>",
        "values: [Entry]",
        "fields: bigint",
        "set_rows",
        "get_count",
        "onSelected",
        "settingsLocaleName",
        "invoke_choose",
        "payload0",
    ] {
        assert!(bindings.contains(signature), "missing {signature}");
    }
    for hidden in ["set_count", "hiddenCounter", "onChoose"] {
        assert!(!bindings.contains(hidden), "exposed {hidden}");
    }
    let collision = generate(
        r#"export component Form inherits Window {
        in-out property <string> free: "";
    }"#,
    )
    .unwrap_err();
    assert!(
        collision.contains("reserved browser binding"),
        "{collision}"
    );
}

#[test]
fn builtin_kinds_are_typed_and_legacy_names_are_normalized() {
    let compiled = compile(
        "component App inherits Window { ComboBox {} }",
        "item-kind.xr",
    )
    .unwrap();
    let typed = "kind = #xr.item_kind<ComboBox>";
    assert!(compiled.mlir.contains(typed));

    let legacy = compiled.mlir.replace(typed, "kind = \"ComboBox\"");
    let normalized = mlir::Module::parse(&legacy).unwrap().to_mlir();
    assert!(normalized.contains(typed));
    assert!(!normalized.contains("kind = \"ComboBox\""));

    let invalid = legacy.replace("kind = \"ComboBox\"", "kind = \"NotAnXRackItem\"");
    let error = mlir::Module::parse(&invalid).unwrap_err();
    assert!(
        error.contains("unknown element kind `NotAnXRackItem`"),
        "{error}"
    );
}

#[test]
fn source_index_queries_are_typed_and_reject_projection_cycles() {
    let source = r#"
        component App inherits Window {
            in property <int> source: 3;
            out property <int> shown <- list.view-index-for-source(root.source);
            out property <int> original <- table.source-index-for-view(root.shown);
            list := ListView { for item in 5 : Text {} }
            table := TableView {
                TableColumn {}
                for item in 5 : TableRow { Text {} }
            }
            callback select();
            select => {
                list.select-source-index(root.source);
                table.select-source-cell(root.source, 0);
            }
        }
    "#;
    compile(source, "source-index.xr").unwrap();
    let raw = lower(source, "source-index.xr");
    for name in ["xr.view_index", "xr.source_selection"] {
        assert!(raw.contains(name));
    }
    let invalid = source.replace("table.select-source-cell", "list.select-source-cell");
    assert!(compile(&invalid, "source-index.xr").is_err());
    let invalid = source.replace("callback select();", "pure callback select();");
    assert!(
        compile(&invalid, "source-index.xr")
            .err()
            .unwrap()
            .contains("pure callback")
    );
    let invalid = source.replace(
        "list.view-index-for-source(root.source)",
        "list.view-index-for-source(true)",
    );
    assert!(compile(&invalid, "source-index.xr").is_err());
    let invalid = raw.replace(
        "value = \"source-index-for-view\"",
        "value = \"invalid-index-method\"",
    );
    assert_ne!(invalid, raw);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires view-index-for-source or source-index-for-view")
    );
    let invalid = source.replace("for item in 5 : Text", "for item in root.shown : Text");
    let error = compile(&invalid, "source-index.xr").err().unwrap();
    assert!(error.contains("cyclic"), "{error}");
}

#[test]
fn states_use_scoped_selectors_and_reject_invalid_property_changes() {
    let source = r#"export component App inherits Window {
        in property <bool> open: false;
        panel := Rectangle { width <- 48px; visible <- true; }
        states [ expanded when root.open: {
            panel.width: 96px;
            panel.visible: false;
            in-out { animate * { duration: 160ms; } }
        } ]
    }"#;
    let compiled = compile(source, "states.xr").unwrap();
    assert_eq!(compiled.mlir.matches("\"xr.state_select\"").count(), 1);
    assert_eq!(compiled.mlir.matches("\"xr.state_set\"").count(), 2);
    assert_eq!(compiled.mlir.matches("\"xr.state_timing\"").count(), 2);
    let invalid_case =
        lower(source, "states.xr").replace("case_index = 0 : i64", "case_index = 4 : i64");
    assert!(
        mlir::process(&invalid_case)
            .unwrap_err()
            .contains("state case")
    );
    for (invalid, diagnostic) in [
        (
            source.replace("panel.width: 96px", "panel.width: false"),
            "type mismatch",
        ),
        (
            source.replace("panel.width: 96px", "missing.width: 96px"),
            "unknown state target",
        ),
        (
            source.replace("animate *", "animate panel.visible"),
            "animatable property",
        ),
        (
            source.replace("width <- 48px;", ""),
            "requires a base binding",
        ),
        (
            source.replace(
                "width <- 48px;",
                "width: 48px; animate width { duration: 10ms; }",
            ),
            "already has a property animation",
        ),
    ] {
        let error = compile(&invalid, "states.xr").err().unwrap();
        assert!(error.contains(diagnostic), "{error}");
    }
    let two_way = r#"component App inherits Window {
        in-out property <string> value;
        editor := LineEdit { text <-> root.value; }
        states [ alert when true: { editor.text: "alert"; } ]
    }"#;
    assert!(
        compile(two_way, "states.xr")
            .err()
            .unwrap()
            .contains("cannot override two-way property")
    );
}

#[test]
fn grouped_animation_has_typed_timing_and_an_enabled_operand() {
    let source = r#"export component App inherits Window {
        in property <bool> motion: true;
        Rectangle {
            x <- 20px; width <- 120px;
            animate x, width { duration: 400ms; delay: 120ms; easing: cubic-bezier(0.2, -0.3, 0.8, 1.2); enabled: root.motion; }
        }
    }"#;
    let compiled = compile(source, "animation.xr").unwrap();
    assert_eq!(compiled.mlir.matches("\"xr.animate\"").count(), 2);
    assert!(compiled.mlir.contains("curve = array<f64:"));
    assert!(compiled.mlir.contains("delay = 120 : i64"));
    assert!(compiled.rust.to_string().contains("Animation :: new"));
    let raw = lower(source, "animation.xr");
    let invalid = raw.replace("delay = 120 : i64", "delay = 60001 : i64");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires a delay")
    );
    let invalid = raw.replace("curve = array<f64: ", "curve = array<f64: 1.1, ");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("curve coordinates")
    );
    for (invalid, diagnostic) in [
        (
            source.replace("enabled: root.motion", "enabled: 1"),
            "type mismatch",
        ),
        (
            source.replace("delay: 120ms", "duration: 120ms"),
            "duplicate animation option",
        ),
        (
            source.replace("animate x, width", "animate x, x"),
            "duplicate animation for",
        ),
        (
            source.replace("0.8, 1.2", "1.1, 1.2"),
            "x coordinates in [0, 1]",
        ),
    ] {
        assert!(
            compile(&invalid, "animation.xr")
                .err()
                .unwrap()
                .contains(diagnostic)
        );
    }
}

#[test]
fn parses_comments_unicode_and_operator_precedence() {
    let source = r#"/* banner */ export component App inherits Window {
        in-out property <int> count: 1 + 2 * 3;
        property <string> name: "你好\n\"XRack\"";
        property <color> color: #abc;
        title <- name;
        Text { text <- count > 2 && true ? "yes" : "no"; color <- root.color; }
    }"#;
    let model = analyze(source).unwrap();
    let e = &model.components[0].properties[0].init;
    assert_eq!(e.value, "+");
    assert_eq!(e.args[1].value, "*");
    assert_eq!(model.components[0].properties[1].ty.name(), "string");
    assert_eq!(
        model.components[0].root.children[0].bindings[1]
            .value
            .ty
            .name(),
        "color"
    );
}

#[test]
fn callback_calls_enforce_signatures_and_purity() {
    for (body, expected) in [
        (
            "callback count() -> int; property <int> value: count();",
            "impure callback",
        ),
        (
            "pure callback count(int) -> int; property <int> value: count();",
            "expects 1 arguments",
        ),
        (
            "pure callback count(int) -> int; property <int> value: count(true);",
            "expected int",
        ),
        (
            "pure callback ping; property <int> value: ping();",
            "no return value",
        ),
        (
            "property <int> n; pure callback ping; ping => { root.n = 3; }",
            "assignment is not allowed in a pure callback",
        ),
        (
            "pure callback count() -> int; count => { root.n } property <int> n: count();",
            "cyclic property binding or callback call",
        ),
        (
            "callback ping; ping => { root.pong() } callback pong; pong => { root.ping(); }",
            "cyclic property binding or callback call",
        ),
    ] {
        let source = format!("component Demo inherits Window {{ {body} }}");
        let error = compile(&source, "calls.xr").err().unwrap();
        assert!(error.contains(expected), "{error}");
    }

    let source = r#"export component Demo inherits Window {
        pure callback number(int) -> int;
        pure callback text(string) -> string;
        callback read-number(int) -> int;
        out property <int> result <- number(3);
    }"#;
    let compilation = compile(source, "calls.xr").unwrap();
    assert!(compilation.mlir.contains("\"xr.call\""));
    assert!(
        compilation
            .mlir
            .contains("owner = \"root\", value = \"number\"")
    );
    for (target, expected) in [
        ("text", "incorrect argument type"),
        ("read-number", "impure callback in a pure context"),
        ("missing", "unknown callback"),
    ] {
        let corrupted = compilation.mlir.replace(
            "owner = \"root\", value = \"number\"",
            &format!("owner = \"root\", value = \"{target}\""),
        );
        let error = mlir::process(&corrupted).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }

    let cross_instance_cycle = r#"component Child inherits Rectangle {
        in property <int> input: 0;
        pure callback value() -> int;
        value => { input }
    }
    export component Demo inherits Window {
        property <int> result <- child.value();
        child := Child { input <- root.result; }
    }"#;
    let error = compile(cross_instance_cycle, "calls.xr").err().unwrap();
    assert!(
        error.contains("cyclic property binding or callback call"),
        "{error}"
    );
}

#[test]
fn alias_inputs_detect_duplicate_and_recursive_initializers_at_the_leaf() {
    let source = r#"
        component Leaf inherits Rectangle {
            in-out property <string> a <-> entry.text;
            in-out property <string> b <-> entry.text;
            entry := LineEdit {}
        }
        component Wrapper inherits Rectangle {
            in-out property <string> label-a <-> child.a;
            in-out property <string> label-b <-> child.b;
            child := Leaf {}
        }
        component App inherits Window {
            editor := Wrapper { label-a <- "left"; }
        }
    "#;
    compile(source, "alias-inputs.xr").unwrap();
    let duplicate = source.replace(
        "label-a <- \"left\";",
        "label-a: \"left\"; label-b: \"right\";",
    );
    assert!(
        compile(&duplicate, "alias-inputs.xr")
            .err()
            .unwrap()
            .contains("multiple inputs to the same property")
    );
    let cycle = source.replace("label-a <- \"left\";", "label-a: editor.label-b;");
    assert!(
        analyze(&cycle)
            .unwrap_err()
            .contains("cyclic property binding")
    );
}

#[test]
fn animated_image_embeds_gif_frames_and_checks_read_only_playback_state() {
    const GIF: &[u8] = include_bytes!("../../../examples/media/assets/pulse.gif");
    let dir = std::env::var_os("TEST_TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("xrack-gif-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let asset = dir.join("pulse.gif");
    std::fs::write(&asset, GIF).unwrap();
    let path = dir.join("animated.xr");
    let file = path.to_str().unwrap();
    let source = r#"export component Media inherits Window {
        out property <int> frame <- pulse.current-frame;
        out property <int> frames <- pulse.frame-count;
        pulse := AnimatedImage {
            source <- @image-url("pulse.gif");
            paused <- true;
            speed <- 2.0;
            loops <- -1;
            finished() => {}
        }
    }"#;
    let compiled = compile(source, file).unwrap();
    assert!(compiled.mlir.contains("\"xr.image_playback_read\""));
    assert!(compiled.mlir.contains("value = \"frame-count\""));
    let tokens = compiled.rust.to_string();
    for time in [80, 200, 260] {
        assert!(tokens.contains(&format!("end_ms : {time}u32")));
    }
    let invalid = source.replace("paused <- true", "current-frame: 2");
    assert!(compile(&invalid, file).err().unwrap().contains("read-only"));
    let invalid = source.replace("speed <- 2.0", "speed: true");
    assert!(
        compile(&invalid, file)
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let malformed =
        lower(source, file).replace("value = \"frame-count\"", "value = \"loop-count\"");
    assert!(
        mlir::process(&malformed)
            .unwrap_err()
            .contains("playback state property")
    );
    let invalid = source.replace("\"pulse.gif\"", "\"pulse.gif\", nine-slice(2)");
    assert!(
        compile(&invalid, file)
            .err()
            .unwrap()
            .contains("static PNG or SVG")
    );

    let mut oversized = GIF.to_vec();
    oversized[6..8].copy_from_slice(&5000_u16.to_le_bytes());
    std::fs::write(&asset, oversized).unwrap();
    let error = compile(source, file).err().unwrap();
    assert!(error.contains("image dimensions"), "{error}");
    std::fs::remove_file(asset).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn rejects_exhaustiveness_scope_and_invalid_projections() {
    let source = include_str!("../../language/expressions.xr");
    for (from, to, expected) in [
        (
            r#"Failed => "failed", Idle => "idle", Active => "active""#,
            r#"Idle => "idle", Active => "active""#,
            "non-exhaustive match",
        ),
        (
            "let sample = root.next();",
            "let sample = root.next(); sample = 0;",
            "local bindings cannot be assigned",
        ),
        (
            "slot row(item, position)",
            "slot row(item)",
            "expects 2 parameters",
        ),
        (
            r#"Model.filter(root.rows, "title", root.query)"#,
            r#"Model.filter(root.rows, "id", root.query)"#,
            "Model.filter requires a string field",
        ),
    ] {
        let error = compile(&source.replace(from, to), "expressions.xr")
            .err()
            .expect("invalid declaration should fail");
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn screen_indirect_bounce_options_are_typed_in_source_and_mlir() {
    for (property, placeholder, value) in [
        ("ray-tracing", "ssgi-strength", "0.5"),
        ("ssgi-indirect-light-enabled", "ssgi-strength", "0.5"),
        ("ssgi-simulated-bounce-enabled", "ssgi-strength", "0.5"),
        ("ssgi-simulated-bounce-factor", "ambient-occlusion", "true"),
    ] {
        let source = format!(
            "export component App inherits Window {{ SceneView3D {{ {placeholder}: {value}; }} }}"
        );
        let wrong = source.replace(placeholder, property);
        let error = compile(&wrong, "ssgi-bounce.xr")
            .err()
            .expect("wrong property type");
        assert!(error.contains("expected"), "{error}");
        let raw = lower(&source, "ssgi-bounce.xr").replace(placeholder, property);
        assert!(mlir::process(&raw).is_err());
    }
}

#[test]
fn raw_mlir_rejects_writes_through_a_second_name_for_one_way_input_storage() {
    let raw = lower(
        r#"component Editor inherits Rectangle {
            in-out property <string> value;
            in-out property <string> alternate <-> root.value;
        }
        export component App inherits Window {
            editor := Editor { alternate <- "A"; }
            other := Editor {}
            callback act();
            act => { other.value = "X"; }
        }"#,
        "alias-input.mlir",
    );
    assert!(mlir::Module::parse(&raw).is_ok());
    let invalid = raw.replace(r#"owner = "other""#, r#"owner = "editor""#);
    assert_ne!(raw, invalid);
    let error = mlir::Module::parse(&invalid).err().unwrap();
    assert!(
        error.contains("read-only property `editor.value`") && error.contains("one-way input"),
        "{error}"
    );
}

#[test]
fn raw_mlir_rejects_conditional_callback_writes_to_a_one_way_input() {
    for (condition, rejects) in [("text != \"\"", true), ("false", false)] {
        let source = format!(
            r#"component Editor inherits Rectangle {{
                in-out property <string> value;
                in-out property <string> alternate <-> root.value;
                callback maybe-rename(string);
                maybe-rename(text) => {{ if {condition} {{ root.value = text; }} }}
            }}
            export component App inherits Window {{
                in-out property <string> source: "A";
                editor := Editor {{ alternate <- root.source; }}
                other := Editor {{ value <-> root.source; }}
                callback act();
                act => {{ other.maybe-rename("X"); }}
            }}"#
        );
        let raw = lower(&source, "callback-input.mlir");
        assert!(mlir::Module::parse(&raw).is_ok());
        let redirected = raw.replace(r#"owner = "other""#, r#"owner = "editor""#);
        assert_ne!(raw, redirected);
        let r = mlir::Module::parse(&redirected);
        if rejects {
            let error = r.err().unwrap();
            assert!(
                error.contains("may write read-only property `editor.value`")
                    && error.contains("one-way input"),
                "{error}"
            );
        } else if let Err(error) = r {
            panic!("{error}");
        }
    }
}

#[test]
fn block_syntax_reports_invalid_types_and_writes() {
    for (members, diagnostic) in [
        (
            r#"callback update() => { let padding: length = "wide"; }"#,
            "type mismatch: expected length, found string",
        ),
        (
            "callback update() => { let padding: Missing = 2px; }",
            "unknown record type `Missing`",
        ),
        (
            "callback update() => { let n: int = 1; n = 2; }",
            "local bindings cannot be assigned",
        ),
        (
            "callback update(value: length) -> string => { value }",
            "type mismatch: expected string, found length",
        ),
        ("if 42 { }", "type mismatch: expected bool, found int"),
        (
            "for row in true { Text {} Text {} }",
            "repeat expects an integer or a list model",
        ),
        (
            r#"out property <string> caption <- if true { "ready" } else { 1px };"#,
            "conditional",
        ),
    ] {
        let source = format!("export component App inherits Window {{ {members} }}");
        let error = compile(&source, "blocks.xr").err().unwrap().to_string();
        assert!(error.contains(diagnostic), "{members}: {error}");
    }
}

#[test]
fn generated_intrinsic_metadata_rejects_invalid_bindings_links_and_handlers() {
    let raw = lower(
        r#"export component Probe inherits Window {
        in-out property <int> selected: 0;
        dots := PageIndicator {
            count: 3;
            current-index <-> root.selected;
            changed(index) => {}
        }
    }"#,
        "contract.xr",
    );
    mlir::Module::parse(&raw).unwrap();
    for (before, after, diagnostic) in [
        (
            "name = \"count\"",
            "name = \"unknown-count\"",
            "unknown property",
        ),
        (
            "name = \"count\"",
            "name = \"interactive\"",
            "requires bool",
        ),
        (
            "name = \"changed\"",
            "name = \"other-event\"",
            "unknown event",
        ),
    ] {
        let invalid = raw.replace(before, after);
        assert_ne!(invalid, raw, "{before}");
        let error = mlir::Module::parse(&invalid).unwrap_err();
        assert!(error.contains(diagnostic), "{error}");
    }

    // Isolate link permissions from type and duplicate-binding errors.
    let linked = lower(
        r#"export component Probe inherits Window {
        in-out property <int> selected: 0;
        dots := PageIndicator { current-index <-> root.selected; }
    }"#,
        "link.xr",
    );
    let invalid = linked.replace("name = \"current-index\"", "name = \"count\"");
    assert_ne!(invalid, linked);
    let error = mlir::Module::parse(&invalid).unwrap_err();
    assert!(error.contains("writable property reference"), "{error}");
}
