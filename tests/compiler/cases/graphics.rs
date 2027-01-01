use crate::*;

#[test]
fn frameless_window_properties_are_typed_in_source_and_mlir() {
    let source = r#"component App inherits Window {
        no-frame <- true;
        resizable <- false;
        resize-border-width <- 8px;
        WindowMoveArea { enabled <- true; Text { text <- "Header"; } }
    }"#;
    let compiled = compile(source, "frameless.xr").unwrap();
    assert!(
        compiled
            .mlir
            .contains("kind = #xr.item_kind<WindowMoveArea>")
    );
    let raw = lower(source, "frameless.xr");
    assert!(
        mlir::process(&raw.replace("name = \"no-frame\"", "name = \"resize-border-width\""))
            .unwrap_err()
            .contains("incorrect window chrome property or type")
    );
    for (from, to) in [
        ("no-frame <- true", "no-frame: 1"),
        ("resize-border-width <- 8px", "resize-border-width: 8%"),
        ("enabled <- true", "enabled: 1"),
    ] {
        let error = compile(&source.replace(from, to), "frameless.xr")
            .err()
            .unwrap();
        assert!(error.contains("type mismatch"), "{error}");
    }
}

#[test]
fn image_colorize_uses_typed_brushes_in_bindings_and_states() {
    let source = r#"export component Art inherits Window {
        in property <bool> alternate: false;
        icon := Image {
            source <- @image-url("");
            colorize <- #0af;
        }
        AnimatedImage {
            source <- @image-url("");
            colorize <- root.alternate ? @linear-gradient(90deg, #0000, #f84) : #0af;
        }
        states [ alternate when root.alternate: {
            icon.colorize: @radial-gradient(circle, #fff, #369);
        } ]
    }"#;
    let result = compile(source, "colorize.xr").unwrap();
    assert!(result.mlir.contains("name = \"colorize\""));
    assert!(result.mlir.contains("!xr.brush"));
    assert!(result.mlir.contains("\"xr.state_set\""));
    assert!(result.rust.to_string().contains("Brush :: Solid"));
    let invalid = source.replace("colorize <- #0af", "colorize: 5");
    assert!(
        compile(&invalid, "colorize.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let raw = lower(source, "colorize.xr");
    let invalid = raw.replace(
        "kind = #xr.item_kind<Image>",
        "kind = #xr.item_kind<Rectangle>",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("incorrect Image property type")
    );
}

#[test]
fn cross_file_writes_use_instance_storage_and_resolve_callback_effects() {
    let directory = std::env::current_dir().unwrap();
    let filename = directory.join("ownership-app.xr");
    let editor = r#"export component Editor inherits Rectangle {
        in-out property <string> value;
        in-out property <string> alternate <-> root.value;
        callback rename(string);
        rename(text) => { root.value = text; }
        callback rename-again(string);
        rename-again(text) => { root.rename(text); }
        callback maybe-rename(string);
        maybe-rename(text) => { if text != "" { root.value = text; } }
        callback never-rename(string);
        never-rename(text) => { if false { root.value = text; } }
    }"#;
    for (binding, statement, diagnostic) in [
        (
            "alternate <- root.source;",
            r#"editor.value = "X";"#,
            Some("cannot write read-only property `editor.value`"),
        ),
        (
            "alternate <- root.source;",
            r#"if false { editor.value = "X"; }"#,
            Some("cannot write read-only property `editor.value`"),
        ),
        (
            "value <- root.source;",
            r#"editor.rename("X");"#,
            Some("callback `editor.rename()` writes"),
        ),
        (
            "alternate <- root.source;",
            r#"editor.rename-again("X");"#,
            Some("callback `editor.rename-again()` writes"),
        ),
        ("alternate <- root.source;", r#"other.rename("X");"#, None),
        (
            "alternate <- root.source;",
            r#"editor.maybe-rename("X");"#,
            Some("callback `editor.maybe-rename()` may write"),
        ),
        (
            "alternate <- root.source;",
            r#"editor.never-rename("X");"#,
            None,
        ),
        (
            "alternate <-> root.source;",
            r#"editor.maybe-rename("X");"#,
            None,
        ),
        ("alternate <-> root.source;", r#"editor.rename("X");"#, None),
    ] {
        let source = format!(
            r#"import {{ Editor }} from "ownership-editor.xr";
            export component App inherits Window {{
                in-out property <string> source: "A";
                editor := Editor {{ {binding} }}
                other := Editor {{ value <-> root.source; }}
                callback act();
                act => {{ {statement} }}
            }}"#
        );
        let result = xrack_compiler::prepare_preview(
            &source,
            &filename.to_string_lossy(),
            [(directory.join("ownership-editor.xr"), editor.to_owned())].into(),
        );
        if let Some(diagnostic) = diagnostic {
            let error = result.err().unwrap().to_string();
            assert!(error.contains(diagnostic), "{error}");
            assert!(
                error.contains("ownership-app.xr") && error.contains("one-way input"),
                "{error}"
            );
            if diagnostic.starts_with("callback") {
                assert!(error.contains("ownership-editor.xr"), "{error}");
            }
        } else if let Err(error) = result {
            panic!("{statement}: {error}");
        }
    }
}

#[test]
fn composed_input_bindings_keep_storage_protected_in_source_and_mlir() {
    let source = r#"
        component Editor inherits Rectangle {
            in-out property <string> value;
            in-out property <string> alias <-> root.value;
            callback maybe-rename(text: string) => {
                if text != "" { root.value = text; }
            }
        }
        export component App inherits Window {
            in property <string> source: "A";
            editor := Editor {
                value <- root.source;
                Rectangle {}
            }
            other := Editor {
                value: "old";
                Rectangle {}
            }
            callback act() => { other.maybe-rename("X"); }
        }"#;
    let invalid = source.replace("other.maybe-rename", "editor.maybe-rename");
    let error = compile(&invalid, "composed-input.xr")
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("may write read-only property"), "{error}");
    assert!(error.contains("one-way input"), "{error}");

    let invalid = source.replace(r#"other.maybe-rename("X");"#, r#"editor.alias = "X";"#);
    let error = compile(&invalid, "composed-alias.xr")
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("cannot write read-only property"), "{error}");

    let raw = lower(source, "composed-input.xr");
    assert!(raw.contains(r#"mode = "bound-input""#), "{raw}");
    assert!(mlir::Module::parse(&raw).is_ok());
    let invalid: String = raw
        .lines()
        .map(|line| {
            if line.contains(r#""xr.invoke""#) && line.contains(r#"owner = "other""#) {
                line.replace(r#"owner = "other""#, r#"owner = "editor""#)
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert_ne!(raw.trim_end(), invalid);
    let error = mlir::Module::parse(&invalid).err().unwrap();
    assert!(error.contains("may write read-only property"), "{error}");
}

#[test]
fn composed_alias_inputs_preserve_the_shared_storage_and_its_write_permissions() {
    let source = r#"
        component Editor inherits Rectangle {
            private property <string> value;
            private property <string> intermediate <-> root.value;
            in-out property <string> label <-> root.intermediate;
            in-out property <string> alternate <-> root.value;
            callback rename(text: string) => { root.value = text; }
        }
        export component App inherits Window {
            in property <string> source: "A";
            editor := Editor {
                label <- root.source;
                Rectangle {}
            }
            writable := Editor {
                label: "old";
                Rectangle {}
            }
            callback act() => { writable.rename("X"); }
        }"#;
    let raw = lower(source, "composed-private-alias.xr");
    assert!(raw.contains(r#"mode = "bound-input""#), "{raw}");
    assert!(mlir::Module::parse(&raw).is_ok());

    for (from, to, diagnostic) in [
        (
            "writable.rename",
            "editor.rename",
            "its storage is supplied by a one-way input",
        ),
        (
            r#"writable.rename("X");"#,
            r#"editor.alternate = "X";"#,
            "cannot write read-only property",
        ),
        (
            "label <- root.source;",
            r#"label <- root.source; alternate: "X";"#,
            "duplicate input for storage `value`",
        ),
    ] {
        let invalid = source.replace(from, to);
        let error = compile(&invalid, "composed-private-alias.xr")
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains(diagnostic), "{error}");
    }
}
