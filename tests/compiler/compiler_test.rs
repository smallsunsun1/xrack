#![cfg(test)]

mod cases;

mod compiler_navigation;

use xrack_compiler::{Compilation, CompilerError, ir, mlir, parse, semantic};

fn compile(source: &str, filename: &str) -> Result<Compilation, String> {
    xrack_compiler::compile(source, filename).map_err(|error| error.to_string())
}

fn analyze(source: &str) -> Result<ir::Module, String> {
    let ast = parse(source).map_err(|e| format!("{e:?}"))?;
    semantic::analyze(&ast).map_err(|e| format!("{e:?}"))
}

#[test]
fn compiler_errors_retain_source_diagnostics() {
    let Err(CompilerError::Diagnostics {
        filename,
        diagnostics,
    }) = xrack_compiler::compile("component App inherits Window { width <- true; }", "bad.xr")
    else {
        panic!("expected a compiler diagnostic");
    };
    assert_eq!(filename, "bad.xr");
    assert_eq!(diagnostics[0].span.line, 1);
    assert!(diagnostics[0].message.contains("type mismatch"));
}

#[test]
fn pull_to_refresh_has_boolean_properties_and_a_zero_argument_handler() {
    let source = r#"
        export component App inherits Window {
            out property <int> requests: 0;
            feed := ScrollView {
                content-height <- 320px;
                pull-to-refresh <- true;
                refreshing <- root.requests > 0;
                refresh-requested() => { root.requests += 1; }
            }
        }
    "#;
    let compiled = compile(source, "refresh.xr").unwrap();
    for name in ["pull-to-refresh", "refreshing", "refresh-requested"] {
        assert!(compiled.mlir.contains(name), "{name}");
    }
    let invalid = source.replace("pull-to-refresh <- true", "pull-to-refresh: 1");
    assert!(compile(&invalid, "refresh.xr").is_err());
    let invalid = source.replace("refresh-requested()", "refresh-requested(reason)");
    assert!(compile(&invalid, "refresh.xr").is_err());
    let wrong_parent = r#"export component App inherits Window {
        trigger := Button { refresh-requested() => {} }
    }"#;
    assert!(compile(wrong_parent, "refresh.xr").is_err());
    let raw = lower(source, "refresh.xr");
    let invalid = raw.replace("name = \"content-height\"", "name = \"pull-to-refresh\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("pull-to-refresh properties require booleans")
    );
}

fn lower(source: &str, filename: &str) -> String {
    mlir::lower(&parse(source).unwrap(), filename).unwrap()
}

#[test]
fn reports_both_lexer_and_recovered_parser_errors() {
    for source in [
        "component A inherits Window { @ }",
        "component A inherits Window { width: ; }",
        "component A inherits Window {} trailing",
        "component A inherits Window { title: \"broken; }",
        "",
    ] {
        let errors = parse(source).unwrap_err();
        assert!(!errors.is_empty(), "{source}");
        assert!(errors[0].span.line >= 1);
        assert!(errors[0].span.column >= 1);
    }
}

#[test]
fn rejects_invalid_ui_programs_before_codegen() {
    let cases = [
        ("property <int> a: true;", "type mismatch"),
        ("property <int> _;", "reserved identifier"),
        ("property <int> a: missing;", "unknown property"),
        ("property <int> a: b; property <int> b: a;", "cyclic"),
        ("property <int> a; property <int> a;", "duplicate"),
        (
            "property <int> foo-bar; property <int> foo_bar;",
            "duplicate",
        ),
        ("width: 5;", "type mismatch"),
        (
            "MenuBar { Menu { MenuItem { shortcut: 1; } } }",
            "type mismatch",
        ),
        ("wrong: 5;", "unknown property"),
        ("width: 5px; width: 6px;", "duplicate binding"),
        ("property <bool> a: 1 && true;", "invalid operands"),
        ("property <color> c: #12;", "colors require"),
        (
            "property <int> a: 999999999999999999999999999;",
            "i64 range",
        ),
        ("property <float> a: 1e999;", "non-finite"),
        ("property <string> a: \"\\uD800\";", "invalid string"),
        ("property <int> a: other.count;", "unknown element id"),
        ("foo := Text {} foo := Text {}", "duplicate element"),
        ("Unknown {}", "unknown element"),
        ("ListView { Text {} }", "requires exactly one for element"),
        (
            "TableColumn { title: \"stray\"; }",
            "must be a direct child of TableView",
        ),
        (
            "TableView { TableColumn {} }",
            "requires at least one TableColumn and one repeated TableRow",
        ),
        (
            "TableView { TableColumn {} TableColumn {} for row in 3 : TableRow { Text {} } }",
            "one cell element per column",
        ),
        (
            "TableView { for col in 3 : TableColumn {} for row in 3 : TableRow { Text {} } }",
            "requires static TableColumn",
        ),
        (
            "TableView { resizable-columns: 1; TableColumn {} for row in 3 : TableRow { Text {} } }",
            "type mismatch",
        ),
        (
            "TableView { multi-select: \"yes\"; TableColumn {} for row in 3 : TableRow { Text {} } }",
            "type mismatch",
        ),
        (
            "TableView { selection-target: 1; TableColumn {} for row in 3 : TableRow { Text {} } }",
            "type mismatch",
        ),
        (
            "TableCell { text: \"outside\"; }",
            "must be a direct cell of TableRow",
        ),
        (
            "TableView { TableColumn {} for item in [\"one\"] : TableRow { TableCell { text <-> item; } } }",
            "requires the repeated item of a writable [string] property",
        ),
        (
            "in property <[string]> rows; TableView { TableColumn {} for item in rows : TableRow { TableCell { text <-> item; } } }",
            "requires the repeated item of a writable [string] property",
        ),
        (
            "property <[string]> rows; TableView { TableColumn {} for item[index] in rows : TableRow { TableCell { text <-> index; } } }",
            "requires the repeated item of a writable [string] property",
        ),
        (
            "ListView { for row in 3 : Text {} Text {} }",
            "requires exactly one for element",
        ),
        (
            "for row in 3 : ListView { for item in 4 : Text {} }",
            "repeat templates require anonymous display elements",
        ),
        (
            "Text { callback hit(); callback hit(); }",
            "duplicate or conflicting member",
        ),
        ("Button { clicked() => {} }", "require an id"),
        ("callback hit(step: int); hit() => {}", "expects 1"),
        ("callback hit(a: int, a: int);", "duplicate parameter"),
        (
            "callback hit(); hit() => { root.missing = 1; }",
            "unknown property",
        ),
    ];
    for (body, expected) in cases {
        let source = format!("component App inherits Window {{ {body} }}");
        let error = analyze(&source).unwrap_err();
        assert!(error.contains(expected), "expected {expected}: {error}");
    }
}

#[test]
fn selection_groups_enforce_child_structure() {
    for (body, expected) in [
        (
            "Tab { title: \"outside\"; }",
            "matching selection container",
        ),
        ("TabWidget { Button {} }", "requires static Tab children"),
        (
            "TabButton { text: \"outside\"; }",
            "matching selection container",
        ),
        ("TabBar { Tab {} }", "requires static TabButton children"),
        (
            "TabBar { TabButton { Rectangle {} } }",
            "TabButton cannot contain child elements",
        ),
        (
            "TabBar { TabButton {} for option in [\"a\"] : TabButton { text: option; } }",
            "repeated TabButton must be the only option",
        ),
        (
            "RadioGroup { if true : Button {} }",
            "requires RadioButton children",
        ),
    ] {
        let source = format!("component Demo inherits Window {{ {body} }}");
        let error = compile(&source, "groups.xr").err().unwrap();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn mlir_rejects_invalid_structure_and_unknown_operations() {
    assert!(mlir::process("this is not MLIR").is_err());
    assert!(mlir::process("module { \"xr.unknown\"() : () -> () }").is_err());
    assert!(mlir::process("module { %a = \"xr.read\"() {value = \"a\"} : () -> !xr.int\n \"xr.bind\"(%missing) {name = \"x\"} : (!xr.int) -> () }").is_err());
    let valid = lower(
        "component App inherits Window { property <int> count: 7; }",
        "test.xr",
    );
    assert!(mlir::process(&valid.replace("!xr.int", "!xr.unknown_type")).is_err());
    assert!(mlir::process(&valid.replace("name = \"count\"", "extra = \"count\"")).is_err());
    assert!(
        mlir::process(
            &valid
                .replace("value = \"7\"", "value = \"invalid\"")
                .as_str()
        )
        .unwrap_err()
        .contains("literal spelling")
    );
}

#[test]
fn multisample_count_requires_an_int_in_source_and_mlir() {
    let source = "export component App inherits Window { SceneView3D { ssr-strength: 0.5; } }";
    let invalid = source.replace("ssr-strength", "multisample-count");
    let error = compile(&invalid, "multisample-count.xr")
        .err()
        .expect("wrong multisample count type");
    assert!(error.contains("expected int"), "{error}");
    let raw = lower(source, "multisample-count.xr").replace("ssr-strength", "multisample-count");
    assert!(mlir::process(&raw).is_err());
}

#[test]
fn ao_quality_properties_are_verified_in_source_and_mlir() {
    for (property, placeholder, value) in [
        ("ao-dither", "ssgi-strength", "0.5"),
        ("ao-sample-rate", "ssgi-strength", "0.5"),
        ("ao-softness", "ambient-occlusion", "true"),
    ] {
        let source = format!(
            "export component App inherits Window {{ SceneView3D {{ {placeholder}: {value}; }} }}"
        );
        let error = compile(&source.replace(placeholder, property), "ao-quality.xr")
            .err()
            .expect("wrong property type");
        assert!(error.contains("expected"), "{error}");
        let raw = lower(&source, "ao-quality.xr").replace(placeholder, property);
        assert!(mlir::process(&raw).is_err());
    }
}

#[test]
fn cubemap_mip_option_survives_optimization_and_rejects_invalid_options() {
    let source = r#"
        export component App inherits Window {
            SceneView3D { skybox-texture: @texture-url("sky_%p.png", generate-mipmaps); }
        }
    "#;
    let raw = lower(source, "cubemap-mips.xr");
    assert!(raw.contains("xr.texture_mip_url"));
    let optimized = mlir::process(&raw).expect("verify and optimize cubemap mip option");
    assert!(optimized.to_mlir().contains("xr.texture_mip_url"));
    for (option, message) in [
        ("generate-mips", "unknown texture URL option"),
        (
            "generate-mipmaps, generate-mipmaps",
            "duplicate generate-mipmaps",
        ),
    ] {
        let error = compile(
            &source.replace("generate-mipmaps", option),
            "cubemap-mips.xr",
        )
        .err()
        .expect("expected invalid texture option");
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn rejects_writes_and_links_to_formula_properties() {
    for statement in [
        r#"callback change(); change => { root.source = "changed"; }"#,
        "in-out property <string> alias <-> root.source;",
        "TextInput { text <-> root.source; }",
    ] {
        let source = format!(
            r#"component App inherits Window {{
                in property <string> base;
                out property <string> source <- root.base;
                {statement}
            }}"#
        );
        let error = compile(&source, "formula.xr").err().unwrap();
        assert!(error.contains("read-only"), "{error}");
    }
    for member in [
        "in-out property <string> alias <-> child.source;",
        r#"callback change(); change => { child.source = "changed"; }"#,
    ] {
        let source = format!(
            r#"component Child inherits Rectangle {{ in-out property <string> source; }}
                component App inherits Window {{
                    child := Child {{ source <- "A"; }}
                    {member}
                }}"#
        );
        let error = compile(&source, "parent-owned.xr").err().unwrap();
        assert!(error.contains("read-only"), "{error}");
    }
}

#[test]
fn dependency_walk_handles_deep_chains_and_reports_the_first_cycle_in_source_order() {
    let mut edges = std::collections::BTreeMap::new();
    for i in 0..32_768 {
        edges.insert(format!("a{i:05}"), ((), vec![format!("a{:05}", i + 1)]));
    }
    // An unbound input at the end of the chain is a leaf.
    assert_eq!(semantic::dependency_cycle(&edges), None);
    edges.insert(
        "a32768".into(),
        ((), vec!["a00123".into(), "a00001".into()]),
    );
    edges.insert("z".into(), ((), vec!["z".into()]));
    assert_eq!(semantic::dependency_cycle(&edges), Some("a00123"));
    edges.remove("a32768");
    assert_eq!(semantic::dependency_cycle(&edges), Some("z"));
}

#[test]
fn selected_aot_groups_keep_dependencies_and_isolate_unrelated_changes() {
    fn emit(caption: &str, roots: &[&str]) -> String {
        let source = format!(
            r#"
            component Body inherits Rectangle {{ Text {{ text <- "shared"; }} }}
            export component First inherits Window {{ Body {{}} }}
            export component Second inherits Window {{ Body {{}} }}
            export component Unrelated inherits Window {{ Text {{ text <- "{caption}"; }} }}
        "#
        );
        let mut doc = parse(&source).unwrap();
        xrack_compiler::select_components(&mut doc, roots).unwrap();
        xrack_compiler::generate_document(&doc, "groups.xr", None)
            .unwrap()
            .to_string()
    }
    let group = emit("before", &["First", "Second"]);
    assert!(
        group.contains("struct Body ")
            && group.contains("struct First ")
            && group.contains("struct Second ")
    );
    assert!(!group.contains("struct Unrelated "));
    assert_eq!(group, emit("after", &["Second", "First"]));
    assert_ne!(
        emit("before", &["Unrelated"]),
        emit("after", &["Unrelated"])
    );
    let mut doc = parse("component Hidden inherits Rectangle {}").unwrap();
    assert!(xrack_compiler::select_components(&mut doc, &["Hidden"]).is_err());
    assert!(xrack_compiler::select_components(&mut doc, &["Unknown"]).is_err());
}

#[test]
fn projections_are_selected_by_the_receiver_declaration() {
    use xrack_compiler::ast::Type;
    let accepts = |kind, name: &str, ty: &Type| {
        let id = xrack_compiler::ir::builtin_schema::named(kind)
            .unwrap()
            .property(name)
            .unwrap()
            .id;
        xrack_compiler::ir::builtin_schema::accepts_projection(
            mlir::ItemKind::from_name(kind).unwrap(),
            id,
            false,
            ty,
        )
    };
    let record = Type::Record("Settings".into());
    let list = Type::RecordList("Lights".into());
    assert!(accepts("SceneView3D", "lights", &list));
    assert!(!accepts("SceneView3D", "lights", &record));
    assert!(accepts("SceneView3D", "model", &Type::SceneModel3D));
    assert!(!accepts("ComboBox", "model", &Type::SceneModel3D));
    assert!(!accepts("SceneView3D", "width", &record));
    assert!(accepts("Model3D", "material", &Type::MeshMaterial3D));
    assert!(!accepts("Model3D", "material-slots", &Type::MeshMaterial3D));
}
