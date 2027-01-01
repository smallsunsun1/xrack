use crate::*;

#[test]
fn push_button_press_and_hold_is_a_typed_zero_argument_event() {
    for kind in ["Button", "RoundButton", "ToolButton"] {
        let source = format!(
            r#"
            component App inherits Window {{
                in-out property <int> holds: 0;
                target := {kind} {{
                    press-and-hold-interval <- 550;
                    press-and-hold => {{ root.holds += 1; }}
                }}
            }}
        "#
        );
        let compiled = compile(&source, "button-hold.xr").unwrap();
        assert!(compiled.mlir.contains("name = \"press-and-hold-interval\""));
        assert!(compiled.mlir.contains("name = \"press-and-hold\""));
        assert!(compiled.rust.to_string().contains("press_and_hold_handler"));
        for (from, to) in [
            (
                "press-and-hold-interval <- 550",
                "press-and-hold-interval: 550px",
            ),
            ("press-and-hold =>", "press-and-hold(key) =>"),
        ] {
            assert!(compile(&source.replace(from, to), "button-hold.xr").is_err());
        }
        let invalid = compiled.mlir.replace(
            &format!("kind = #xr.item_kind<{kind}>"),
            "kind = #xr.item_kind<CheckBox>",
        );
        assert_ne!(invalid, compiled.mlir);
        assert!(mlir::Module::parse(&invalid).is_err());
    }
}

#[test]
fn push_buttons_accept_zero_argument_double_click_handlers() {
    for kind in ["Button", "RoundButton", "ToolButton"] {
        let source = format!(
            r#"
            component App inherits Window {{
                command := Action {{}}
                target := {kind} {{ action <- command; double-clicked => {{}} }}
            }}
        "#
        );
        let compiled = compile(&source, "button-double-click.xr").unwrap();
        assert!(compiled.mlir.contains("name = \"double-clicked\""));
        assert!(
            compile(
                &source.replace("double-clicked =>", "double-clicked(value) =>"),
                "button-double-click.xr"
            )
            .is_err()
        );
        let invalid = compiled.mlir.replace(
            &format!("kind = #xr.item_kind<{kind}>"),
            "kind = #xr.item_kind<CheckBox>",
        );
        assert_ne!(compiled.mlir, invalid);
        assert!(mlir::Module::parse(&invalid).is_err());
    }
}

#[test]
fn push_button_pressed_is_a_typed_read_only_state_property() {
    let source = r#"
        component App inherits Window {
            out property <bool> down <- button.pressed;
            button := Button {}
        }
    "#;
    let compiled = compile(source, "pressed.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.button_pressed\""));
    assert!(compiled.rust.to_string().contains("button_press_handle"));
    for invalid in [
        source.replace("Button {}", "Button { pressed: true; }"),
        source.replace("Button {}", "Label {}"),
    ] {
        assert!(compile(&invalid, "pressed.xr").is_err());
    }
    let invalid = compiled.mlir.replace(
        "kind = #xr.item_kind<Button>",
        "kind = #xr.item_kind<Label>",
    );
    assert!(mlir::Module::parse(&invalid).is_err());
}

#[test]
fn programmatic_button_click_is_a_verified_effect() {
    let source = r#"
        export component App inherits Window {
            callback run();
            target := ToolButton {}
            run => { target.click(); }
        }
    "#;
    let compiled = compile(source, "button-click.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.button_click\""));
    let animated = compile(
        &source.replace("target.click()", "target.animate-click()"),
        "button-click.xr",
    )
    .unwrap();
    assert!(animated.mlir.contains("animated = \"true\""));
    for (from, to) in [
        ("target.click()", "target.click(1)"),
        ("target.click()", "target.animate-click(1)"),
        ("callback run();", "pure callback run();"),
        ("target := ToolButton", "target := Rectangle"),
    ] {
        assert!(compile(&source.replace(from, to), "button-click.xr").is_err());
    }
}

#[test]
fn swipe_gestures_lower_typed_metrics_and_cancel_effects() {
    let source = r#"component App inherits Window {
        out property <length> distance <- swipe.current-x - swipe.pressed-x;
        out property <bool> active <- swipe.swiping;
        callback stop();
        stop() => { swipe.cancel(); }
        swipe := SwipeGestureHandler {
            handle-swipe-left <- true;
            moved() => { }
            swiped() => { }
            cancelled() => { }
        }
    }"#;
    let compiled = compile(source, "swipe-gesture.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.swipe_read\""));
    assert!(compiled.mlir.contains("\"xr.swipe_cancel\""));
    assert!(compiled.rust.to_string().contains("SwipeHandle"));
    for (from, to, expected) in [
        (
            "handle-swipe-left <- true",
            "handle-swipe-left: 3",
            "type mismatch",
        ),
        ("handle-swipe-left <- true", "current-x: 20px", "read-only"),
        ("swipe.cancel()", "swipe.cancel(1)", "takes no arguments"),
        (
            "moved() => { }",
            "moved() => { swipe.swiping = false; }",
            "read-only",
        ),
    ] {
        let error = compile(&source.replace(from, to), "swipe-gesture.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "swipe-gesture.xr");
    let invalid = raw.replace(
        "\"xr.swipe_cancel\"() <{owner = \"swipe\"}>",
        "\"xr.swipe_cancel\"() <{owner = \"root\"}>",
    );
    assert_ne!(raw, invalid);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("statically addressed swipe handler")
    );
}

#[test]
fn mouse_drag_pan_is_a_boolean_viewport_binding() {
    let source =
        "component Demo inherits Window { ScrollView { mouse-drag-pan-enabled <- true; } }";
    let compiled = compile(source, "mouse-pan.xr").unwrap();
    assert!(compiled.mlir.contains("name = \"mouse-drag-pan-enabled\""));
    let wrong_type = source.replace("true", "12px");
    assert!(
        compile(&wrong_type, "mouse-pan.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let invalid = lower(source, "mouse-pan.xr").replace(
        "kind = #xr.item_kind<ScrollView>",
        "kind = #xr.item_kind<Rectangle>",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("mouse drag panning requires a boolean on a viewport")
    );
}

#[test]
fn wheel_enabled_requires_a_boolean_on_a_numeric_control() {
    let source = r#"
        component Demo inherits Window {
            Slider { wheel-enabled <- true; }
            RangeSlider { wheel-enabled <- true; }
            Dial { wheel-enabled <- true; }
            SpinBox { wheel-enabled <- true; }
            DoubleSpinBox { wheel-enabled <- true; }
        }
    "#;
    assert!(compile(source, "control-wheel.xr").is_ok());
    for invalid in [
        source.replace("true", "1"),
        source.replace("DoubleSpinBox", "Button"),
    ] {
        assert!(compile(&invalid, "control-wheel.xr").is_err());
    }
    let raw = lower(source, "control-wheel.xr");
    assert!(
        mlir::process(&raw.replace(
            "kind = #xr.item_kind<DoubleSpinBox>",
            "kind = #xr.item_kind<Button>"
        ))
        .unwrap_err()
        .contains("wheel-enabled requires a boolean on a numeric control")
    );
}

#[test]
fn wheel_handler_checks_payload_fields_result_and_orientation() {
    let source = r#"
        component Demo inherits Window {
            out property <length> moved;
            out property <bool> primary;
            wheel-area := WheelHandler {
                orientation <- vertical;
                wheel(event) => {
                    root.moved = event.delta-y;
                    root.primary = event.modifiers.primary;
                    accept
                }
            }
        }
    "#;
    let result = compile(source, "wheel.xr").unwrap();
    assert!(result.mlir.contains("xr.wheel_field"));
    assert!(result.mlir.contains("!xr.wheelevent"));
    for (from, to, expected) in [
        ("wheel(event)", "wheel()", "expects one"),
        ("event.delta-y", "event.missing", "has no field"),
        (
            "                    accept",
            "                    true",
            "type mismatch",
        ),
        (
            "orientation <- vertical",
            "orientation: false",
            "type mismatch",
        ),
    ] {
        let error = compile(&source.replace(from, to), "wheel.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "wheel.xr");
    let wrong_field = raw.replace("value = \"delta-y\"", "value = \"lines-y\"");
    assert!(
        mlir::process(&wrong_field)
            .unwrap_err()
            .contains("incorrect wheel event field")
    );
    let wrong_target = raw.replace(
        "kind = #xr.item_kind<WheelHandler>",
        "kind = #xr.item_kind<Rectangle>",
    );
    assert!(
        mlir::process(&wrong_target)
            .unwrap_err()
            .contains("WheelHandler requires wheel")
    );
}

#[test]
fn touch_area_multitouch_fields_are_verified() {
    let source = r#"
        component Demo inherits Window {
            out property <int> id;
            out property <int> count <- area.active-touch-count;
            area := TouchArea {
                multi-touch <- true;
                pointer-event(event) => { root.id = event.touch-finger-id; }
            }
        }
    "#;
    let compiled = compile(source, "multi-touch.xr").unwrap();
    assert!(compiled.mlir.contains("value = \"touch-finger-id\""));
    assert!(compiled.mlir.contains("value = \"active-touch-count\""));
    let error = compile(
        &source.replace("multi-touch <- true", "multi-touch: 1"),
        "multi-touch.xr",
    )
    .err()
    .unwrap();
    assert!(error.contains("type mismatch"), "{error}");
    let raw = lower(source, "multi-touch.xr");
    assert!(
        mlir::process(&raw.replace("value = \"touch-finger-id\"", "value = \"inside\""))
            .unwrap_err()
            .contains("incorrect pointer event field")
    );
}

#[test]
fn touch_area_hit_test_requires_a_read_only_typed_result() {
    let source = r#"
        component Demo inherits Window {
            in-out property <int> count: 0;
            area := TouchArea {
                hit-test(point) => { let x = point.x; x < 20px }
                clicked => { root.count += 1; }
            }
        }
    "#;
    let compiled = compile(source, "hit_test.xr").unwrap();
    assert!(compiled.rust.to_string().contains("set_pointer_hit_test"));
    assert!(!compiled.rust.to_string().contains(", \"hit-test\")"));
    for (from, to, expected) in [
        ("hit-test(point)", "hit-test()", "expects one point2d"),
        ("x < 20px", "point.x", "type mismatch"),
        (
            "x < 20px",
            "root.count += 1; point.x < 20px",
            "assignment is not allowed in a pure callback",
        ),
    ] {
        let error = analyze(&source.replace(from, to)).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn touch_area_accepted_buttons_is_a_typed_set() {
    let source = r#"
        component Demo inherits Window {
            in property <bool> right-only: true;
            out property <PointerButtons> buttons <- root.right-only ? [secondary] : [];
            area := TouchArea { accepted-buttons <- root.buttons; }
        }
    "#;
    let compiled = compile(source, "touch-buttons.xr").unwrap();
    assert!(compiled.mlir.contains("xr.pointer_buttons"));
    assert!(compiled.mlir.contains("!xr.pointerbuttons"));
    for (from, to, expected) in [
        ("[secondary]", "[true]", "expected pointerbutton"),
        ("TouchArea", "Button", "accepted-buttons"),
    ] {
        let error = compile(&source.replace(from, to), "touch-buttons.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "touch-buttons.xr");
    assert!(
        mlir::process(&raw.replace(
            "kind = #xr.item_kind<TouchArea>",
            "kind = #xr.item_kind<Button>"
        ))
        .unwrap_err()
        .contains("accepted-buttons requires PointerButtons on TouchArea")
    );
}

#[test]
fn touch_area_press_and_hold_verifies_interval_and_callback() {
    let source = r#"
        component Demo inherits Window {
            out property <length> start-x;
            area := TouchArea {
                press-and-hold-interval <- 650;
                press-and-hold() => { root.start-x = self.pressed-x; }
            }
        }
    "#;
    let compiled = compile(source, "touch-hold.xr").unwrap();
    assert!(compiled.mlir.contains("name = \"press-and-hold\""));
    assert!(compiled.mlir.contains("name = \"press-and-hold-interval\""));
    for (from, to, expected) in [
        ("650", "false", "type mismatch"),
        (
            "press-and-hold()",
            "press-and-hold(event)",
            "takes no parameters",
        ),
    ] {
        let error = compile(&source.replace(from, to), "touch-hold.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "touch-hold.xr");
    assert!(
        mlir::process(&raw.replace(
            "kind = #xr.item_kind<TouchArea>",
            "kind = #xr.item_kind<Rectangle>"
        ))
        .unwrap_err()
        .contains("press-and-hold-interval requires an integer on TouchArea")
    );
}

#[test]
fn touch_area_scroll_event_uses_the_wheel_payload_and_result() {
    let source = r#"
        component Demo inherits Window {
            out property <length> delta;
            area := TouchArea {
                scroll-event(event) => {
                    root.delta = event.delta-y;
                    event.modifiers.control ? accept : reject
                }
            }
        }
    "#;
    let compiled = compile(source, "touch-scroll.xr").unwrap();
    assert!(compiled.mlir.contains("xr.wheel_field"));
    assert!(compiled.mlir.contains("!xr.wheelevent"));
    for (from, to, expected) in [
        (
            "scroll-event(event)",
            "scroll-event()",
            "expects one wheelevent",
        ),
        (
            "event.modifiers.control ? accept : reject",
            "true",
            "type mismatch",
        ),
        (
            "event.modifiers.control ? accept : reject",
            "",
            "must return EventResult",
        ),
        ("area := TouchArea", "area := WheelHandler", "unknown event"),
    ] {
        let error = compile(&source.replace(from, to), "touch-scroll.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "touch-scroll.xr");
    let wrong_target = raw.replace(
        "kind = #xr.item_kind<TouchArea>",
        "kind = #xr.item_kind<Rectangle>",
    );
    assert!(
        mlir::process(&wrong_target)
            .unwrap_err()
            .contains("TouchArea requires scroll-event(WheelEvent)")
    );
}

#[test]
fn touch_area_reads_are_typed_read_only_and_independent_of_handlers() {
    let source = r#"
        component Demo inherits Window {
            out property <bool> held <- area.pressed && area.contains-press;
            out property <bool> hovered <- area.has-hover;
            out property <length> position <- area.mouse-x + area.pressed-y;
            area := TouchArea {}
        }
    "#;
    let compiled = compile(source, "touch-state.xr").unwrap();
    assert!(compiled.mlir.contains("xr.touch_area_read"));
    assert!(
        compile(
            &source.replace("TouchArea {}", "TouchArea { pressed: true; }"),
            "touch-state.xr",
        )
        .err()
        .unwrap()
        .contains("read-only")
    );
    let raw = lower(source, "touch-state.xr");
    assert!(
        mlir::process(&raw.replace("value = \"pressed\"", "value = \"mouse-x\""))
            .unwrap_err()
            .contains("incorrect TouchArea state property or type")
    );
    assert!(
        mlir::process(&raw.replace(
            "kind = #xr.item_kind<TouchArea>",
            "kind = #xr.item_kind<Rectangle>"
        ))
        .unwrap_err()
        .contains("requires a statically addressed TouchArea")
    );
}

#[test]
fn pointer_event_checks_payload_and_handler_type() {
    let source = r#"
        component Demo inherits Window {
            out property <length> position;
            out property <bool> secondary;
            area := TouchArea {
                pointer-event(event) => {
                    root.position = event.x;
                    root.secondary = event.kind == PointerEventKind.down
                        && event.button == PointerButton.secondary && event.modifiers.shift;
                }
            }
        }
    "#;
    let compiled = compile(source, "pointer.xr").unwrap();
    assert!(compiled.mlir.contains("xr.pointer_field"));
    assert!(compiled.mlir.contains("!xr.pointerevent"));
    for (from, to, expected) in [
        ("pointer-event(event)", "pointer-event()", "expects one"),
        ("event.x", "event.missing", "has no field"),
        ("area := TouchArea", "area := Rectangle", "pointer-event"),
    ] {
        let error = compile(&source.replace(from, to), "pointer.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "pointer.xr");
    let wrong_field = raw.replace("value = \"x\"", "value = \"inside\"");
    assert!(
        mlir::process(&wrong_field)
            .unwrap_err()
            .contains("incorrect pointer event field")
    );
    let wrong_target = raw.replace(
        "kind = #xr.item_kind<TouchArea>",
        "kind = #xr.item_kind<Rectangle>",
    );
    assert!(
        mlir::process(&wrong_target)
            .unwrap_err()
            .contains("TouchArea requires pointer-event")
    );
}

#[test]
fn hover_handler_verifies_read_only_metrics_and_passive_events() {
    let source = r#"
        component Demo inherits Window {
            out property <bool> inside <- area.hovered;
            out property <length> position <- area.hover-x;
            out property <int> entries: 0;
            area := HoverHandler {
                blocking <- true;
                entered() => { root.entries += 1; }
            }
        }
    "#;
    let output = compile(source, "hover.xr").unwrap();
    assert!(output.mlir.contains("xr.hover_read"));
    assert!(output.rust.to_string().contains("HoverHandle"));
    for (from, to, expected) in [
        ("blocking <- true", "blocking: 1", "type mismatch"),
        ("blocking <- true", "hovered: true", "read-only"),
        ("entered()", "entered(event)", "takes no parameters"),
    ] {
        let error = compile(&source.replace(from, to), "hover.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "hover.xr");
    let wrong_type = raw.replace("value = \"hovered\"", "value = \"hover-x\"");
    assert!(
        mlir::process(&wrong_type)
            .unwrap_err()
            .contains("incorrect hover metric")
    );
    let wrong_owner = raw.replace("owner = \"area\"", "owner = \"root\"");
    assert!(
        mlir::process(&wrong_owner)
            .unwrap_err()
            .contains("statically addressed HoverHandler")
    );
}

#[test]
fn drag_areas_verify_action_types_and_generate_typed_event_routes() {
    let source = r#"export component App inherits Window {
        out property <DragAction> result: none;
        source := DragArea {
            data <- "ticket"; drag-key <- "tasks"; allow-move <- true;
            drag-finished(action) => { root.result = action; }
        }
        target := DropArea {
            drop-action <- move;
            dropped(data, action) => { root.result = action; }
        }
    }"#;
    let compiled = compile(source, "drag.xr").unwrap();
    assert!(compiled.mlir.contains("!xr.dragaction"));
    assert!(
        compiled
            .rust
            .to_string()
            .contains(r#"("dropped" , :: xrack_runtime :: DragArguments :: Data"#)
    );
    let invalid = source.replace("drop-action <- move", "drop-action: true");
    assert!(
        compile(&invalid, "drag.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let raw = lower(source, "drag.xr");
    let invalid = raw.replace("name = \"drop-action\"", "name = \"keys\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("incorrect drag-and-drop property type")
    );
    let invalid = raw.replace("name = \"dropped\"", "name = \"exited\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("invalid drag-and-drop event or signature")
    );
}

#[test]
fn touch_drag_delay_requires_integer_milliseconds_on_a_drag_area() {
    let source = r#"export component App inherits Window {
        DragArea { width <- 100px; allow-move <- true; touch-drag-delay <- 420; }
    }"#;
    assert!(
        compile(source, "touch-drag.xr")
            .unwrap()
            .mlir
            .contains("touch-drag-delay")
    );
    for invalid in [
        source.replace("DragArea", "DropArea"),
        source.replace(" <- 420", ": 420px"),
    ] {
        assert!(compile(&invalid, "touch-drag.xr").is_err());
    }
    let invalid =
        lower(source, "touch-drag.xr").replace("name = \"width\"", "name = \"touch-drag-delay\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("touch-drag-delay requires integer milliseconds")
    );
}

#[test]
fn native_file_drop_uses_typed_success_and_failure_events() {
    let source = r#"export component App inherits Window {
        out property <[string]> selection: [];
        out property <string> message: "";
        inbox := DropArea {
            accept-files <- true;
            file-extensions <- ["png", "jpg"];
            files-dropped(paths) => { root.selection = paths; }
            files-failed(reason) => { root.message = reason; }
        }
    }"#;
    let compiled = compile(source, "files.xr").unwrap();
    assert!(compiled.mlir.contains("files-dropped"));
    assert!(compiled.mlir.contains("files-failed"));
    assert!(
        compiled
            .rust
            .to_string()
            .contains(r#"("files-dropped" , :: xrack_runtime :: DragArguments :: Files"#)
    );
    assert!(
        compiled
            .rust
            .to_string()
            .contains(r#"("files-failed" , :: xrack_runtime :: DragArguments :: Message"#)
    );
    let extra_parameter = source.replace("files-failed(reason)", "files-failed(reason, extra)");
    assert!(compile(&extra_parameter, "files.xr").is_err());
    let wrong_parent = r#"export component App inherits Window {
        trigger := Button { files-failed(reason) => {} }
    }"#;
    assert!(compile(wrong_parent, "files.xr").is_err());
    let invalid = source.replace("accept-files <- true", "accept-files: 1");
    assert!(
        compile(&invalid, "files.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let raw = lower(source, "files.xr");
    let invalid = raw.replace("name = \"file-extensions\"", "name = \"drop-action\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("incorrect drag-and-drop property type")
    );
    let invalid = raw.replace("name = \"files-dropped\"", "name = \"dropped\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("invalid drag-and-drop event or signature")
    );
    let invalid = raw.replace("name = \"files-failed\"", "name = \"files-entered\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("invalid drag-and-drop event or signature")
    );
}

#[test]
fn mlir_roundtrip_preserves_typed_expressions_and_unicode() {
    let source = r#"export component App inherits Window {
        in-out property <int> n: 2;
        out property <float> scale <- n + 0.5;
        title <- "你好\n\"MLIR\"";
        width <- 100px * scale;
        callback add(step: int);
        add(step) => { root.n += step; }
    }"#;
    // Both paths emit statement locations, including the source filename.
    let filename = "中文 file.xr";
    let text = lower(source, filename);
    let processed = mlir::process(&text).unwrap();
    let reparsed = mlir::process(&processed.to_mlir()).unwrap();
    let rust = compile(source, filename).unwrap().rust.to_string();
    assert_eq!(
        xrack_compiler::codegen::generate(&reparsed)
            .unwrap()
            .to_string(),
        rust,
    );
    assert!(processed.to_mlir().contains("xr.component"));
    assert!(rust.contains("pub struct App"));
    assert!(rust.contains("pub fn invoke_add"));
    assert!(rust.contains("你好"));
    assert!(rust.contains(filename));
}

#[test]
fn mouse_selection_mode_is_checked_in_source_and_mlir() {
    let source = r#"
        export component App inherits Window {
            in-out property <MouseSelectionMode> mode: MouseSelectionMode.words;
            TextInput { mouse-selection-mode <- root.mode; }
            LineEdit { mouse-selection-mode <- characters; }
            TextEdit { mouse-selection-mode <- caret; }
            TextArea { mouse-selection-mode <- root.mode; }
            SearchField { mouse-selection-mode <- root.mode; }
            ComboBox { editable <- true; mouse-selection-mode <- root.mode; }
        }
    "#;
    let output = compile(source, "mouse-selection.xr").unwrap();
    assert!(output.mlir.contains("!xr.mouseselectionmode"));
    assert!(
        output
            .rust
            .to_string()
            .contains("MouseSelectionMode :: Words")
    );
    for (from, to, expected) in [
        (
            "mouse-selection-mode <- caret",
            "mouse-selection-mode: true",
            "type mismatch",
        ),
        ("LineEdit {", "Button {", "mouse-selection-mode"),
    ] {
        let error = compile(&source.replace(from, to), "mouse-selection.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }

    let raw = lower(source, "mouse-selection.xr");
    let bad_literal = raw.replace(r#"value = "words""#, r#"value = "unknown""#);
    assert_ne!(raw, bad_literal);
    assert!(mlir::process(&bad_literal).is_err());
    let bad_control = raw.replace(
        "kind = #xr.item_kind<LineEdit>",
        "kind = #xr.item_kind<Button>",
    );
    assert_ne!(raw, bad_control);
    assert!(
        mlir::process(&bad_control)
            .unwrap_err()
            .contains("mouse-selection-mode requires")
    );
}
