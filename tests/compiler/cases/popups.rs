use crate::*;

#[test]
fn date_picker_popup_verifies_date_binding_and_modal_events() {
    let source = r#"
        export component App inherits Window {
            in-out property <Date> selected: Date { year: 2024, month: 2, day: 29 };
            in-out property <bool> picker-open: true;
            out property <int> day: 0;
            picker := DatePickerPopup {
                open <-> root.picker-open;
                date <-> root.selected;
                minimum-date <- Date { year: 2024, month: 2, day: 5 };
                accepted(chosen) => { root.day = chosen.day; }
                canceled() => { root.day = 0; }
            }
        }
    "#;
    let output = compile(source, "date-picker.xr").unwrap();
    assert!(
        output
            .mlir
            .contains("kind = #xr.item_kind<DatePickerPopup>")
    );
    assert!(output.rust.to_string().contains("DatePopupState"));
    let raw = lower(source, "date-picker.xr");
    assert!(
        mlir::process(&raw.replace("name = \"accepted\"", "name = \"changed\""))
            .unwrap_err()
            .contains("invalid picker event or signature")
    );
    assert!(
        mlir::process(&raw.replace("name = \"minimum-date\"", "name = \"week-start\""))
            .unwrap_err()
            .contains("incorrect Calendar property type")
    );
    assert!(
        compile(
            &source.replace("accepted(chosen)", "accepted(chosen, extra)"),
            "date-picker.xr"
        )
        .err()
        .unwrap()
        .contains("expects one date parameter")
    );
}

#[test]
fn file_dialog_open_and_result_signatures_are_verified() {
    let source = r#"
        export component App inherits Window {
            out property <[string]> paths: [];
            callback choose;
            choose => { picker.open(); }
            picker := FileDialog {
                mode <- open-files;
                name-filters <- ["Text files (*.txt)"];
                accepted(files) => { root.paths = files; }
            }
            export-dialog := FileDialog {
                mode <- save-file;
                export-source <- "/tmp/draft.txt";
                exported => { root.paths = []; }
            }
        }
    "#;
    let compiled = compile(source, "files.xr").unwrap();
    assert!(compiled.mlir.contains("xr.native_dialog_open"));
    assert!(compiled.mlir.contains("!xr.filedialogmode"));
    assert!(compiled.rust.to_string().contains("NativeDialogSlot"));
    assert!(compiled.rust.to_string().contains("FileExported"));
    assert!(compiled.mlir.contains("export-source"));
    assert!(compiled.mlir.contains("exported"));
    let raw = lower(source, "files.xr");
    assert!(mlir::process(&raw.replace("xr.native_dialog_open", "xr.file_dialog_open")).is_ok());
    let wrong_owner = raw.replace("owner = \"picker\"", "owner = \"root\"");
    assert!(
        mlir::process(&wrong_owner)
            .unwrap_err()
            .contains("requires a native dialog owner")
    );
    let bad_event = raw.replace("name = \"accepted\"", "name = \"failed\"");
    assert!(
        mlir::process(&bad_event)
            .unwrap_err()
            .contains("FileDialog requires accepted([string])")
    );
    let bad_export = source.replace("exported =>", "exported(output) =>");
    assert!(compile(&bad_export, "files.xr").is_err());
    let pure = source.replace("callback choose;", "pure callback choose;");
    assert!(
        compile(&pure, "files.xr")
            .err()
            .unwrap()
            .contains("FileDialog.open() is not allowed in a pure callback")
    );
}

#[test]
fn native_dialog_result_properties_are_typed_and_read_only() {
    let source = r#"
        component App inherits Window {
            out property <[string]> folders <- picker.selected-files;
            out property <string> first <- picker.selected-file;
            out property <bool> pending <- picker.pending || prompt.pending;
            callback choose;
            choose => { picker.open(); }
            picker := FileDialog { mode <- select-folders; }
            prompt := MessageDialog { text <- "Done"; }
        }
    "#;
    let compiled = compile(source, "file-state.xr").unwrap();
    assert!(compiled.mlir.contains("xr.native_dialog_read"));
    assert!(compiled.rust.to_string().contains("SelectFolders"));
    let raw = lower(source, "file-state.xr");
    let wrong_type = raw.replace("value = \"selected-files\"", "value = \"pending\"");
    assert!(
        mlir::process(&wrong_type)
            .unwrap_err()
            .contains("requires a typed native dialog result property")
    );
    let write = source.replace("picker.open();", "picker.selected-file = \"bad\";");
    assert!(
        compile(&write, "file-state.xr")
            .err()
            .unwrap()
            .contains("read-only")
    );
    let wrong_dialog = source.replace("picker.selected-file;", "prompt.selected-file;");
    assert!(compile(&wrong_dialog, "file-state.xr").is_err());
}

#[test]
fn message_dialog_has_typed_buttons_levels_and_results() {
    let source = r#"
        export component App inherits Window {
            out property <StandardButtonKind> button;
            callback ask;
            ask => { prompt.open(); }
            prompt := MessageDialog {
                level <- warning;
                buttons <- MessageButtons.yes-no-cancel;
                text <- "Replace settings?";
                finished(answer) => { root.button = answer; }
            }
        }
    "#;
    let compiled = compile(source, "message.xr").unwrap();
    assert!(compiled.mlir.contains("!xr.messagebuttons"));
    assert!(compiled.mlir.contains("!xr.messagelevel"));
    let rust = compiled.rust.to_string();
    assert!(rust.contains("MessageDialogOptions :: read_bindings"));
    assert!(rust.contains("NativeDialogEvent :: MessageFinished"));
    let raw = lower(source, "message.xr");
    let bad_type = raw.replace("name = \"buttons\"", "name = \"level\"");
    assert!(
        mlir::process(&bad_type)
            .unwrap_err()
            .contains("incorrect MessageDialog property or type")
    );
    let bad_event = raw.replace("name = \"finished\"", "name = \"canceled\"");
    assert!(
        mlir::process(&bad_event)
            .unwrap_err()
            .contains("invalid MessageDialog result handler or signature")
    );
}

#[test]
fn color_popup_verifies_control_links_and_callback_types() {
    let source = r#"
        export component App inherits Window {
            in-out property <color> selected: #124380a0;
            in-out property <bool> shown: false;
            out property <color> accepted-color;
            picker := ColorPickerPopup {
                open <-> root.shown;
                color <-> root.selected;
                show-alpha <- true;
                show-color-plane <- true;
                accepted(value) => { root.accepted-color = value; }
            }
        }
    "#;
    let raw = lower(source, "color.xr");
    assert!(raw.contains("!xr.color"));
    let compiled = compile(source, "color.xr").unwrap();
    let rust = compiled.rust.to_string();
    assert!(rust.contains("ColorPopupState"));
    assert!(rust.contains("edit_hex"));
    assert!(rust.contains("adjust_plane"));
    let invalid_plane = source.replace("show-color-plane <- true", "show-color-plane: 1");
    assert!(
        compile(&invalid_plane, "color.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let bad_binding = raw.replace("name = \"show-alpha\"", "name = \"color\"");
    assert!(
        mlir::process(&bad_binding)
            .unwrap_err()
            .contains("incorrect color picker property type")
    );
    let bad_event = raw.replace("name = \"accepted\"", "name = \"canceled\"");
    assert!(
        mlir::process(&bad_event)
            .unwrap_err()
            .contains("invalid picker event or signature")
    );
    let bad_source = source.replace("color <-> root.selected", "color <-> root.shown");
    assert!(compile(&bad_source, "color.xr").is_err());
}

#[test]
fn tooltip_requires_one_attachment_and_exclusive_content() {
    let source = r#"component App inherits Window {
        Button { text <- "Save"; Tooltip { text <- "Saves the document"; delay <- 20; timeout <- 100; } }
        Rectangle { Tooltip { VerticalLayout { Text { text <- "Details"; } } } }
    }"#;
    let ir = lower(source, "tooltip.xr");
    assert!(mlir::process(&ir).is_ok());
    assert!(compile(source, "tooltip.xr").is_ok());
    let wrong_type = ir.replace("name = \"delay\"", "name = \"text\"");
    assert!(
        mlir::process(&wrong_type)
            .unwrap_err()
            .contains("incorrect Tooltip property type")
    );
    for (source, expected) in [
        (
            "component A inherits Tooltip {}",
            "Tooltip requires a visual owner",
        ),
        (
            "component A inherits Window { Rectangle { Tooltip {} Tooltip {} } }",
            "at most one Tooltip",
        ),
        (
            "component A inherits Window { Rectangle { Tooltip { text <- \"A\"; Text {} } } }",
            "Tooltip requires text or a single content child",
        ),
        (
            "component A inherits Window { Rectangle { for index in 3 : Tooltip {} } }",
            "Tooltip cannot be a repeated child",
        ),
        (
            "component Popup inherits Dialog {} component A inherits Window { Rectangle { Tooltip { Popup {} } } }",
            "Tooltip content cannot be a popup or virtual view",
        ),
    ] {
        assert!(
            compile(source, "tooltip.xr")
                .err()
                .unwrap()
                .contains(expected)
        );
    }
}

#[test]
fn dialog_open_and_button_role_are_typed() {
    let source = r#"export component Confirm inherits Dialog {
        in-out property <bool> showing: false;
        open <-> root.showing;
        accepted() => { }
        DialogButton { role <- DialogRole.accept; }
    }"#;
    let result = compile(source, "dialog.xr").unwrap();
    assert!(result.mlir.contains("!xr.dialogrole"));
    assert!(result.mlir.contains("xr.control_link"));
    assert!(
        compile(&source.replace("DialogRole.accept", "true"), "dialog.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    assert!(
        compile(
            &source.replace("accepted()", "accepted(value)"),
            "dialog.xr"
        )
        .err()
        .unwrap()
        .contains("takes no parameters")
    );
}
