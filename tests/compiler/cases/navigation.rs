use crate::*;

#[test]
fn navigation_active_reads_verify_the_parent_and_reject_eligibility_cycles() {
    let source = r#"
        export component App inherits Window {
            out property <bool> state <- option.checked && page.active && slide.active;
            bar := TabBar {
                option := TabButton { text <- self.checked ? "Selected" : "Overview"; }
            }
            tabs := TabWidget { page := Tab { title <- "Page"; } }
            view := SwipeView { slide := SwipePage {} }
        }
    "#;
    let compiled = compile(source, "navigation-active.xr").unwrap();
    for group in ["bar", "tabs", "view"] {
        assert!(compiled.mlir.lines().any(|line| {
            line.contains("\"xr.navigation_active\"")
                && line.contains(&format!("value = \"{group}\""))
        }));
    }
    let invalid = compiled.mlir.replace("value = \"bar\"", "value = \"view\"");
    assert_ne!(invalid, compiled.mlir);
    let error = mlir::Module::parse(&invalid).err().unwrap();
    assert!(error.contains("owning selection control"), "{error}");
    let cycle = source.replace(
        "text <- self.checked ?",
        "enabled: !self.checked; text: self.checked ?",
    );
    let error = compile(&cycle, "navigation-active.xr")
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("cyclic"), "{error}");
}

#[test]
fn push_button_lifecycle_handlers_use_zero_arguments_and_coexist_with_action() {
    let source = r#"
        component App inherits Window {
            command := Action {}
            button := ToolButton {
                action <- command;
                pressed => {}
                released => {}
                canceled => {}
            }
        }
    "#;
    let compiled = compile(source, "button-lifecycle.xr").unwrap();
    for event in ["pressed", "released", "canceled"] {
        assert!(compiled.mlir.contains(&format!("name = \"{event}\"")));
        assert!(
            compile(
                &source.replace(&format!("{event} =>"), &format!("{event}(arg) =>")),
                "button-lifecycle.xr"
            )
            .is_err()
        );
    }
    assert!(compiled.rust.to_string().contains("button_press_handle"));
}

#[test]
fn native_window_status_and_commands_have_verified_types_and_scope() {
    let source = r#"
        export component App inherits Window {
            in property <bool> fullscreen-request: true;
            out property <bool> actual-fullscreen <- root.full-screen;
            callback update();
            update() => { root.maximize(); root.set-full-screen(root.fullscreen-request); }
            restore-button := Button { clicked => { root.restore(); } }
        }
    "#;
    let compiled = compile(source, "window-commands.xr").unwrap();
    assert_eq!(compiled.mlir.matches("\"xr.window_command\"").count(), 3);
    assert!(compiled.mlir.contains("\"xr.window_read\""));
    assert!(
        compiled
            .rust
            .to_string()
            .contains("WindowCommandMethod :: SetFullScreen")
    );
    for (from, to, expected) in [
        (
            "set-full-screen(root.fullscreen-request)",
            "set-full-screen(1)",
            "type mismatch",
        ),
        (
            "root.maximize()",
            "root.maximize(true)",
            "takes no arguments",
        ),
        (
            "callback update();",
            "pure callback update();",
            "not allowed in a pure callback",
        ),
        ("root.maximize()", "root.maximized = true", "read-only"),
        (
            "callback update();",
            "maximized: true; callback update();",
            "read-only",
        ),
    ] {
        let error = compile(&source.replace(from, to), "window-commands.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "window-commands.xr");
    let wrong_args = raw.replace("command = \"set-full-screen\"", "command = \"minimize\"");
    assert!(
        mlir::process(&wrong_args)
            .unwrap_err()
            .contains("invalid window command or arguments")
    );
    let wrong_scope = raw.replace(
        "kind = #xr.item_kind<Window>",
        "kind = #xr.item_kind<Rectangle>",
    );
    assert!(
        mlir::process(&wrong_scope)
            .unwrap_err()
            .contains("root Window")
    );
}

#[test]
fn viewport_metrics_and_scroll_commands_are_typed_and_verified() {
    let source = r#"export component Demo inherits Window {
        out property <length> offset <- view.content-y;
        view := ScrollView {}
        list := ListView { for item in 100 : Text { text <- "Row " + item; } }
        jump := Button { clicked() => {
            view.scroll-to(24px, 48px);
            list.position-view-at-index(40, ScrollAlignment.center);
        } }
    }"#;
    let compiled = compile(source, "scroll.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.viewport_read\""));
    assert!(compiled.mlir.contains("\"xr.scroll_command\""));
    assert!(compiled.mlir.contains("!xr.scrollalignment"));
    assert!(
        compiled
            .rust
            .to_string()
            .contains("ScrollCommandMethod :: Index")
    );
    for (from, to, diagnostic) in [
        (
            "view.scroll-to(24px, 48px)",
            "view.scroll-to(24, 48px)",
            "type mismatch",
        ),
        (
            "list.position-view-at-index",
            "view.position-view-at-index",
            "requires a list",
        ),
        (
            "view.scroll-to(24px, 48px)",
            "view.content-y = 48px",
            "read-only",
        ),
        (
            "view := ScrollView {}",
            "view := ScrollView { visible-height: 4px; }",
            "read-only",
        ),
    ] {
        let invalid = source.replace(from, to);
        assert!(
            compile(&invalid, "scroll.xr")
                .err()
                .unwrap()
                .contains(diagnostic)
        );
    }
    let pure = r#"component Demo inherits Window {
        view := ScrollView {}
        pure callback jump() -> int;
        jump() => { view.scroll-to(0px, 0px); 0 }
    }"#;
    assert!(
        compile(pure, "scroll.xr")
            .err()
            .unwrap()
            .contains("scroll commands are not allowed in a pure callback")
    );
    let repeated = r#"component Demo inherits Window {
        for item in 3 : ScrollView { content-width <- self.visible-width; }
    }"#;
    assert!(
        compile(repeated, "scroll.xr")
            .err()
            .unwrap()
            .contains("requires a component delegate")
    );

    let raw = lower(source, "scroll.xr");
    let invalid = raw.replace(
        "method = \"scroll-to\"",
        "method = \"position-view-at-index\"",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("position-view-at-index(int, ScrollAlignment)")
    );
    let invalid = raw.replace(
        "owner = \"view\", value = \"content-y\"",
        "owner = \"jump\", value = \"content-y\"",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires a scrollable element")
    );
}

#[test]
fn round_button_and_tool_separator_validate_geometry_and_actions() {
    let source = r#"
        component Ring inherits RoundButton {
            radius <- 6px;
            clicked() => {}
        }
        component Demo inherits Window {
            command := Action { text <- "Grid"; }
            RoundButton { radius <- 4px; action <- command; icon-only <- true; }
            ToolSeparator { orientation <- horizontal; stroke-width <- 2px; }
        }
    "#;
    let compiled = compile(source, "round-tools.xr").unwrap();
    assert!(compiled.mlir.contains("kind = #xr.item_kind<RoundButton>"));
    assert!(
        compiled
            .mlir
            .contains("kind = #xr.item_kind<ToolSeparator>")
    );
    assert!(compiled.mlir.contains("xr.action_ref"));
    for (from, to, expected) in [
        ("radius <- 4px", "radius: false", "type mismatch"),
        ("stroke-width <- 2px;", "Button {}", "cannot contain child"),
    ] {
        let error = analyze(&source.replace(from, to)).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "round-tools.xr");
    assert!(
        mlir::process(&raw.replace(
            "kind = #xr.item_kind<RoundButton>",
            "kind = #xr.item_kind<Button>"
        ))
        .unwrap_err()
        .contains("incorrect RoundButton or ToolSeparator property type")
    );
}

#[test]
fn application_window_supports_native_commands_and_validates_its_bands() {
    let source = r#"
        component Notes inherits ApplicationWindow {
            PageFooter { height <- 20px; }
        }
        component Demo inherits ApplicationWindow {
            padding-left <- 16px;
            out property <length> content <- root.available-width;
            close-requested() => { true }
            MenuBar { Menu { title <- "File"; } }
            PageHeader { zoom := Button { clicked() => { root.maximize(); } } }
            secondary := SecondaryWindow { Notes {} }
        }
    "#;
    let result = compile(source, "application-window.xr").unwrap();
    assert!(
        result
            .mlir
            .contains("kind = #xr.item_kind<ApplicationWindow>")
    );
    assert!(result.mlir.contains("xr.window_command"));
    assert!(
        result
            .rust
            .to_string()
            .replace(' ', "")
            .contains(".set_application_window(true)")
    );
    for (from, to, expected) in [
        (
            "padding-left <- 16px",
            "padding-left: false",
            "type mismatch",
        ),
        (
            "PageHeader { zoom",
            "PageHeader {} PageHeader { zoom",
            "only one PageHeader",
        ),
        (
            "MenuBar { Menu",
            "MenuBar {} MenuBar { Menu",
            "only one MenuBar",
        ),
        (
            "PageFooter { height <- 20px; }",
            "ApplicationWindow {}",
            "requires a component root",
        ),
        (
            "padding-left <- 16px",
            "padding-left: root.available-width",
            "layout feedback",
        ),
    ] {
        let error = analyze(&source.replace(from, to)).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn focus_reads_are_read_only_and_events_have_typed_reasons() {
    let source = r#"export component App inherits Window {
        out property <bool> observing <- pane.focus-within;
        pane := FocusScope {
            background <- self.focus-within ? #fff : #000;
            focus-within-changed(active, reason) => {}
            field := LineEdit { background <- self.has-focus ? #123 : #456; }
        }
    }"#;
    let compiled = compile(source, "focus-state.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.focus_read\""));
    assert!(compiled.mlir.contains("FocusReason"));
    assert!(compiled.rust.to_string().contains("FocusHandler :: Within"));
    let bad = source.replace(
        "background <- self.focus-within ? #fff : #000;",
        "focus-within: false;",
    );
    assert!(
        compile(&bad, "focus-state.xr")
            .err()
            .unwrap()
            .contains("read-only")
    );
    let raw = lower(source, "focus-state.xr");
    let bad = raw.replace("value = \"has-focus\"", "value = \"focus-within\"");
    assert!(
        mlir::process(&bad)
            .unwrap_err()
            .contains("requires a focus state property")
    );
}

#[test]
fn focus_scope_keys_have_typed_fields_and_a_verified_result() {
    let source = r#"export component App inherits Window {
        scope := FocusScope {
            capture-key-pressed(event) => {
                event.modifiers.primary && !event.repeat && event.key == "k" ? accept : reject
            }
        }
    }"#;
    let compiled = compile(source, "keys.xr").unwrap();
    assert!(compiled.mlir.contains("!xr.keyevent"));
    assert!(compiled.mlir.contains("!xr.keymodifiers"));
    assert!(compiled.mlir.contains("!xr.eventresult"));
    assert!(
        compiled
            .rust
            .to_string()
            .contains("KeyPhase :: CapturePressed")
    );
    let invalid = source.replace("event.modifiers.primary", "event.modifiers.other");
    assert!(
        compile(&invalid, "keys.xr")
            .err()
            .unwrap()
            .contains("has no field")
    );
    let invalid = source.replace("? accept : reject", "? true : false");
    assert!(
        compile(&invalid, "keys.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let raw = lower(source, "keys.xr");
    let invalid = raw.replace("value = \"primary\"", "value = \"unknown\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("incorrect key event field")
    );
}

#[test]
fn focus_scope_commands_and_initial_targets_are_checked_in_both_stages() {
    let source = r#"export component App inherits Window {
        outside := Button {}
        pane := FocusScope {
            initial-focus <- query;
            focus-on-click <- false;
            query := LineEdit {}
        }
        jump := Button { clicked() => { pane.focus(); } }
    }"#;
    let compiled = compile(source, "focus.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.focus_target\""));
    assert!(compiled.mlir.contains("\"xr.focus_command\""));
    assert!(
        compiled
            .rust
            .to_string()
            .contains("FocusCommandMethod :: Focus")
    );
    let raw = lower(source, "focus.xr");
    let invalid = raw.replace("target = \"query\"", "target = \"outside\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires a descendant")
    );
    let invalid = source.replace("focus-on-click <- false", "focus-on-click: 5");
    assert!(
        compile(&invalid, "focus.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let invalid = source.replace("pane.focus()", "pane.focus(1)");
    assert!(
        compile(&invalid, "focus.xr")
            .err()
            .unwrap()
            .contains("takes no arguments")
    );
    let invalid = source.replace(
        "outside := Button {}",
        "pure callback helper; helper => { pane.focus(); }",
    );
    assert!(
        compile(&invalid, "focus.xr")
            .err()
            .unwrap()
            .contains("not allowed in a pure callback")
    );
}

#[test]
fn a_two_way_input_cannot_be_routed_to_an_instance_state_through_an_alias() {
    let source = r#"
        component Badge inherits Rectangle { in-out property <string> caption; }
        component Frame inherits Rectangle {
            in-out property <string> caption <-> badge.caption;
            badge := Badge { states [ active when true: { caption: "Warning"; } ] }
        }
        component App inherits Window {
            in-out property <string> caption;
            Frame { caption <-> root.caption; }
        }
    "#;
    let error = compile(source, "instance-state-link.xr").err().unwrap();
    assert!(
        error.contains("state cannot override a two-way component input"),
        "{error}"
    );
}

#[test]
fn popup_window_checks_placement_open_links_and_commands() {
    let source = r#"
        export component App inherits Window {
            in-out property <bool> shown: false;
            trigger := Button {
                clicked() => { popover.show(); }
                popover := PopupWindow {
                    open <-> root.shown;
                    placement <- below;
                    anchor-gap <- 8px;
                    close-button := Button { clicked() => { popover.close(); } }
                }
            }
        }
    "#;
    let result = compile(source, "popup.xr").unwrap();
    assert!(result.mlir.contains("!xr.popupplacement"));
    assert!(result.mlir.contains("xr.popup_command"));
    let raw = lower(source, "popup.xr");
    let invalid = raw.replace("name = \"anchor-gap\"", "name = \"placement\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("incorrect PopupWindow property type")
    );
    let invalid = raw.replace("owner = \"popover\"", "owner = \"root\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires a PopupWindow owner")
    );
    assert!(
        compile("export component App inherits PopupWindow {}", "popup.xr")
            .err()
            .unwrap()
            .contains("requires a visual owner")
    );
}

#[test]
fn timer_validates_nonvisual_properties_and_effectful_commands() {
    let source = r#"
        export component App inherits Window {
            in-out property <bool> active: false;
            out property <int> hits: 0;
            timer := Timer {
                running <-> root.active;
                interval <- 80;
                triggered() => { root.hits += 1; self.stop(); }
            }
            start := Button { clicked() => { timer.restart(); } }
            callback stop-timer(bool);
            stop-timer(enabled) => {
                if enabled {
                    for tick in 2 { timer.stop(); }
                }
            }
        }
    "#;
    let output = compile(source, "timer.xr").unwrap();
    assert!(output.mlir.contains("xr.timer_command"));
    assert!(output.rust.to_string().contains("TimerSlot"));
    let raw = lower(source, "timer.xr");
    assert!(raw.contains("\"xr.if\""));
    assert!(raw.contains("\"xr.for\""));
    let pure = raw.replace(
        "name = \"stop-timer\"",
        "name = \"stop-timer\", pure = \"true\"",
    );
    assert!(
        mlir::process(&pure)
            .unwrap_err()
            .contains("timer commands are not allowed in a pure callback")
    );
    let invalid = raw.replace("command = \"restart\"", "command = \"unknown\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires start, stop, or restart")
    );
    let invalid = raw.replace(
        "kind = #xr.item_kind<Timer>",
        "kind = #xr.item_kind<Rectangle>",
    );
    assert!(mlir::process(&invalid).is_err());
    let invalid = source.replace("interval <- 80;", "width: 80px;");
    assert!(
        compile(&invalid, "timer.xr")
            .err()
            .unwrap()
            .contains("unknown property `Timer.width`")
    );
    let invalid = source.replace("timer.restart()", "timer.restart(1)");
    assert!(
        compile(&invalid, "timer.xr")
            .err()
            .unwrap()
            .contains("takes no arguments")
    );
}

#[test]
fn navigation_move_commands_verify_owners_writability_and_effects() {
    let source = r#"
        export component App inherits Window {
            in-out property <[string]> labels: ["a", "b"];
            callback move(int, int);
            move(from, to) => { tabs.move-item(from, to); }
            tabs := TabWidget {
                reorderable <- true;
                for label in root.labels : Tab { title <- label; }
            }
        }
    "#;
    let compiled = compile(source, "move_navigation_item.xr").unwrap();
    assert!(compiled.mlir.contains("xr.move_navigation_item"));
    assert!(compiled.rust.to_string().contains("move_row"));

    for (old, new, message) in [
        ("in-out property", "in property", "read-only"),
        ("root.labels :", r#"["a", "b"] :"#, "writable list property"),
        ("callback move", "pure callback move", "pure callback"),
        (
            "move-item(from, to)",
            "move-item(from)",
            "two int arguments",
        ),
        (
            "move-item(from, to)",
            r#"move-item(from, "last")"#,
            "expected int",
        ),
    ] {
        let error = compile(&source.replace(old, new), "move_navigation_item.xr")
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains(message), "{error}");
    }

    let raw = lower(source, "move_navigation_item.xr");
    let readonly = raw.replace(r#"visibility = "in-out""#, r#"visibility = "in""#);
    assert!(mlir::process(&readonly).unwrap_err().contains("read-only"));
    let (before, after) = raw.split_once(r#""xr.move_navigation_item""#).unwrap();
    let invalid_owner = format!(
        r#"{before}"xr.move_navigation_item"{}"#,
        after.replacen(r#"owner = "tabs""#, r#"owner = "root""#, 1)
    );
    assert_ne!(invalid_owner, raw);
    assert!(
        mlir::process(&invalid_owner)
            .unwrap_err()
            .contains("writable list model")
    );
}

#[test]
fn close_tab_properties_and_event_payload_have_verified_types() {
    let source = r#"
        export component App inherits Window {
            in-out property <string> last: "";
            tabs := TabBar {
                tabs-closable <- true;
                TabButton { text <- "Notes"; value <- "notes"; closable <- true; }
                tab-close-requested(index, value) => { root.last = value + index; }
            }
        }
    "#;
    let compiled = compile(source, "tab_close.xr").unwrap();
    assert!(
        compiled
            .rust
            .to_string()
            .contains("ControlAction :: CloseTab")
    );
    for (old, new, message) in [
        (
            "tabs-closable <- true;",
            "tabs-closable: 1;",
            "expected bool",
        ),
        ("closable <- true; }", "closable: 0; }", "expected bool"),
        (
            "tab-close-requested(index, value)",
            "tab-close-requested(index)",
            "an int index and a string value",
        ),
    ] {
        let error = compile(&source.replace(old, new), "tab_close.xr")
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains(message), "{error}");
    }
    let input = lower(source, "tab_close.xr");
    assert!(
        mlir::process(&input.replace("tab-close-requested", "tab-moved"))
            .unwrap_err()
            .contains("tab-moved(int, int)")
    );
}

#[test]
fn tab_reselection_and_scroll_to_top_have_verified_signatures() {
    let source = r#"
        export component App inherits Window {
            out property <int> revisited: -1;
            tabs := TabBar {
                TabButton { text: "Feed"; }
                tab-reselected(index) => {
                    root.revisited = index;
                    root.scroll-to-top();
                }
            }
        }
    "#;
    let compiled = compile(source, "reselect.xr").unwrap();
    let tokens = compiled.rust.to_string();
    assert!(tokens.contains("ReselectTab") && tokens.contains("ScrollToTop"));
    for (old, new, expected) in [
        (
            "tab-reselected(index)",
            "tab-reselected(index, value)",
            "one int parameter",
        ),
        (
            "root.scroll-to-top()",
            "root.scroll-to-top(1)",
            "takes no arguments",
        ),
    ] {
        let error = compile(&source.replace(old, new), "reselect.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let invalid = source
        .replace("TabBar", "SwipeView")
        .replace("TabButton { text: \"Feed\"; }", "SwipePage {}");
    assert!(analyze(&invalid).is_err());
    let pure = "component App inherits Window { pure callback check() -> int; check() => { root.scroll-to-top(); 1 } }";
    assert!(analyze(pure).unwrap_err().contains("pure callback"));
    let input = lower(source, "reselect.xr");
    assert!(
        mlir::process(&input.replace("scroll-to-top", "scroll-to-nowhere"))
            .unwrap_err()
            .contains("invalid window command")
    );
    let close = lower(
        &source.replace("tab-reselected(index)", "tab-close-requested(index, value)"),
        "close.xr",
    );
    assert!(
        mlir::process(&close.replace("tab-close-requested", "tab-reselected"))
            .unwrap_err()
            .contains("tab-reselected(int)")
    );
}

#[test]
fn navigation_value_checks_keys_conflicts_and_derived_index_reads() {
    let source = r#"
        export component App inherits Window {
            in-out property <string> selection: "draft";
            out property <int> index <- bar.current-index;
            bar := TabBar {
                current-value <-> root.selection;
                TabButton { text <- "Draft"; value <- "draft"; }
            }
        }
    "#;
    let compiled = compile(source, "value_tabs.xr").unwrap();
    assert!(compiled.mlir.contains("xr.navigation_index"));
    for (before, after, message) in [
        (r#"value <- "draft";"#, "", "requires value"),
        (
            "current-value <-> root.selection;",
            "current-value <-> root.selection; current-index: 0;",
            "either current-index or current-value",
        ),
        (r#"value <- "draft";"#, "value: 42;", "string"),
        (
            r#"value <- "draft";"#,
            r#"value: "doc" + bar.current-index;"#,
            "cycl",
        ),
    ] {
        let error = compile(&source.replace(before, after), "value_tabs.xr")
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains(message), "{error}");
    }
    let raw = lower(source, "value_tabs.xr");
    let invalid = raw.replace(r#"value = "current-index""#, r#"value = "current-value""#);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires current-index")
    );
}

#[test]
fn path_view_compiles_svg_commands_and_typed_position() {
    let source = r#"
        export component App inherits Window {
            PathView {
                path <- "M 0 0.5 Q 0.5 0 1 0.5";
                count <- 20;
                item-width <- 42px;
                item-height <- 34px;
                orientation <- horizontal;
                PathViewOption {
                    opacity <- option-progress;
                    Text { text <- "Item " + (option-data + 1); }
                }
            }
        }
    "#;
    let compiled = compile(source, "path_view.xr").unwrap();
    assert!(compiled.mlir.contains("xr.precompiled_path"));
    assert!(compiled.rust.to_string().contains("set_precompiled_path"));
    let bad_path = source.replace("M 0 0.5 Q 0.5 0 1 0.5", "not a path");
    let error = compile(&bad_path, "path_view.xr")
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("invalid PathView path"), "{error}");
    let raw = lower(source, "path_view.xr");
    let wrong_type = raw.replace("option-progress", "option-index");
    assert!(
        mlir::process(&wrong_type)
            .unwrap_err()
            .contains("PathViewOption parameter or type")
    );
    let wrong_parent = source.replace("PathView {", "Tumbler {");
    assert!(compile(&wrong_parent, "path_view.xr").is_err());
}

#[test]
fn window_close_commands_and_guard_results_are_verified() {
    let source = r#"
        export component App inherits Window {
            close-requested() => { false }
            quit := Button { clicked => { root.close(); } }
        }
    "#;
    let compiled = compile(source, "close.xr").unwrap();
    assert!(compiled.mlir.contains("xr.window_close"));
    assert!(compiled.mlir.contains("xr.return"));
    assert!(
        compiled
            .rust
            .to_string()
            .contains("take_window_close_request")
    );

    let raw = lower(source, "close.xr");
    let wrong_type = raw
        .replace("value = \"false\"", "value = \"1\"")
        .replace("!xr.bool", "!xr.int");
    assert!(
        mlir::process(&wrong_type)
            .unwrap_err()
            .contains("close-requested requires no parameters and a bool result")
    );
    let wrong_event = raw.replace("name = \"close-requested\"", "name = \"clicked\"");
    assert!(
        mlir::process(&wrong_event)
            .unwrap_err()
            .contains("only close-requested may return a value")
    );
    let missing = source.replace("{ false }", "{ }");
    assert!(
        compile(&missing, "close.xr")
            .err()
            .unwrap()
            .contains("close-requested must return a bool")
    );
}

#[test]
fn shortcut_bindings_and_action_links_are_checked_in_mlir() {
    let source = r#"
        export component App inherits Window {
            out property <int> hits: 0;
            save := Action { shortcut <- "Primary+S"; activated => { root.hits += 1; } }
            Shortcut { action <- save; sequences <- ["Primary+K, Primary+S", "F9"]; }
            Shortcut { sequence <- "F6"; activated-ambiguously => { root.hits += 2; } }
        }
    "#;
    let output = compile(source, "shortcuts.xr").unwrap();
    assert!(output.mlir.contains("kind = #xr.item_kind<Shortcut>"));
    assert!(output.rust.to_string().contains("ActivateShortcut"));
    let raw = lower(source, "shortcuts.xr");
    let bad_type = raw.replace("name = \"sequences\"", "name = \"sequence\"");
    assert!(
        mlir::process(&bad_type)
            .unwrap_err()
            .contains("incorrect Shortcut property or type")
    );
    let bad_event = raw.replace("name = \"activated-ambiguously\"", "name = \"clicked\"");
    assert!(
        mlir::process(&bad_event)
            .unwrap_err()
            .contains("Shortcut requires an activation handler")
    );
    let ambiguous_source = source.replace(
        "sequence <- \"F6\"",
        "sequence: \"F6\"; sequences: [\"F7\"]",
    );
    assert!(compile(&ambiguous_source, "shortcuts.xr").is_err());
}

#[test]
fn page_slots_have_a_unique_direct_parent_in_source_and_mlir() {
    let source = r#"
        export component App inherits Window {
            Page {
                title <- "Settings";
                PageFooter { height <- 40px; }
                Rectangle {}
                PageHeader { height <- 36px; }
            }
        }
    "#;
    assert!(compile(source, "page.xr").is_ok());
    let duplicate = source.replace("PageFooter", "PageHeader");
    assert!(
        compile(&duplicate, "page.xr")
            .err()
            .unwrap()
            .contains("only one PageHeader")
    );
    let raw = lower(source, "page.xr");
    assert!(
        mlir::process(&raw.replace(
            "kind = #xr.item_kind<PageFooter>",
            "kind = #xr.item_kind<PageHeader>"
        ))
        .unwrap_err()
        .contains("only one PageHeader")
    );
    assert!(
        mlir::process(&raw.replace(
            "kind = #xr.item_kind<Page>",
            "kind = #xr.item_kind<Rectangle>"
        ))
        .unwrap_err()
        .contains("requires a direct Page parent")
    );
    let repeated = source.replace("PageFooter {", "for n in [1, 2] : PageFooter {");
    assert!(
        compile(&repeated, "page.xr")
            .err()
            .unwrap()
            .contains("cannot repeat")
    );
}

#[test]
fn toolbar_accepts_typed_icons_and_action_references() {
    let source = r#"
        component App inherits Window {
            property <image> marker;
            grid := Action { icon <- root.marker; text <- "Grid"; }
            ToolBar {
                orientation <- vertical;
                wrap <- true;
                grid-button := ToolButton { action <- grid; icon-only <- true; icon-size <- 20px; }
            }
        }
    "#;
    assert!(compile(source, "toolbar.xr").is_ok());
    let raw = lower(source, "toolbar.xr");
    let invalid_icon = raw.replace("name = \"icon-size\"", "name = \"icon\"");
    assert!(
        mlir::process(&invalid_icon)
            .unwrap_err()
            .contains("icon requires an image")
    );
    let invalid_wrap = source.replace("wrap <- true", "wrap: 10px");
    assert!(
        compile(&invalid_wrap, "toolbar.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
}

#[test]
fn native_mlir_checks_menu_shortcut_binding_type() {
    let raw = lower(
        "export component App inherits Window { MenuBar { Menu { MenuItem { checked <- true; } } } }",
        "shortcut.xr",
    );
    let invalid = raw.replace("name = \"checked\"", "name = \"shortcut\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("menu shortcut requires a string")
    );
}

#[test]
fn action_groups_verify_membership_values_and_exclusive_state() {
    let source = r#"
        component App inherits Window {
            out property <string> last;
            modes := ActionGroup {
                normal := Action { checked <- true; }
                activated(value) => { root.last = value + modes.current-value; }
            }
            compact := Action { group <- modes; value <- "dense"; }
            Button { action <- normal; }
            Button { action <- compact; }
        }
    "#;
    let output = compile(source, "action-group.xr").unwrap();
    assert!(output.mlir.contains("xr.action_group_ref"));
    assert!(output.mlir.contains("xr.action_group_read"));
    assert!(output.mlir.contains("name = \"current-value\""));
    for (invalid, diagnostic) in [
        (
            source.replace("value <- \"dense\"", "value: \"normal\""),
            "duplicate ActionGroup value",
        ),
        (
            source.replace("group <- modes", "group: compact"),
            "requires the id of an ActionGroup",
        ),
        (
            source.replace("checked <- true;", "group <- modes;"),
            "already belongs",
        ),
        (
            source.replace("value <- \"dense\";", "checked <- true;"),
            "single initial selection",
        ),
        (
            source.replace(
                "checked <- true;",
                "checked: modes.current-value == \"normal\";",
            ),
            "requires a literal",
        ),
        (
            source.replace(
                "modes := ActionGroup {",
                "modes := ActionGroup { current-value: \"dense\";",
            ),
            "single initial selection",
        ),
        (
            source.replace(
                "modes := ActionGroup {",
                "modes := ActionGroup { exclusive: false;",
            ),
            "current-value requires an exclusive group",
        ),
    ] {
        assert!(
            compile(&invalid, "action-group.xr")
                .err()
                .unwrap()
                .contains(diagnostic)
        );
    }
    let raw = lower(source, "action-group.xr");
    let duplicate = raw.replace("value = \"dense\"", "value = \"normal\"");
    assert_ne!(raw, duplicate);
    assert!(
        mlir::process(&duplicate)
            .unwrap_err()
            .contains("duplicate ActionGroup value")
    );
}

#[test]
fn action_references_are_validated_before_and_after_lowering() {
    let source = r#"
        export component App inherits Window {
            toggle := Action { text <- "切换"; checkable <- true; }
            button := Button { action <- toggle; enabled <- true; }
        }
    "#;
    let raw = lower(source, "action.xr");
    assert!(raw.contains("xr.action_ref"));
    assert!(compile(source, "action.xr").is_ok());
    let wrong_owner = raw.replace("owner = \"toggle\"", "owner = \"button\"");
    assert!(
        mlir::process(&wrong_owner)
            .unwrap_err()
            .contains("requires an Action owner")
    );
    for (bad, diagnostic) in [
        (
            source.replace("action <- toggle", "action: button"),
            "requires the id of an Action",
        ),
        (
            source.replace("enabled <- true;", "clicked() => {}"),
            "activation handler belongs",
        ),
        (
            source.replace("toggle := Action", "Action"),
            "named static declaration",
        ),
    ] {
        assert!(
            compile(&bad, "action.xr")
                .err()
                .unwrap()
                .contains(diagnostic)
        );
    }
}

#[test]
fn drawer_checks_the_edge_and_its_open_link_in_mlir() {
    let source = r#"
        component App inherits Window {
            in-out property <bool> showing: false;
            in property <DrawerEdge> side: DrawerEdge.right;
            drawer := Drawer {
                open <-> root.showing;
                edge <- root.side;
                drag-margin <- 16px;
                opened() => {}
                closed() => {}
            }
        }
    "#;
    let raw = lower(source, "drawer.xr");
    let optimized = mlir::process(&raw).unwrap().to_mlir();
    assert!(optimized.contains("!xr.draweredge"));
    assert!(optimized.contains("xr.control_link"));
    assert!(compile(source, "drawer.xr").is_ok());
    let invalid_edge = raw.replace("value = \"right\"", "value = \"center\"");
    assert_ne!(invalid_edge, raw);
    assert!(mlir::process(&invalid_edge).is_err());
    let invalid_event = raw.replace("name = \"closed\"", "name = \"rejected\"");
    assert!(
        mlir::process(&invalid_event)
            .unwrap_err()
            .contains("requires opened() or closed()")
    );
    let invalid_margin = source.replace("drag-margin <- 16px", "drag-margin: true");
    assert!(
        compile(&invalid_margin, "drawer.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
}

#[test]
fn conditional_mobile_commands_require_an_effectful_enclosing_scope() {
    let source = r#"
        export component App inherits Window {
            in property <bool> ready: true;
            nav := StackView { home := StackPage {} detail := StackPage {} }
            chime := SoundEffect { source: "click.wav"; }
            picker := FileDialog { mode: open-files; }
            tap := Button {
                popover := PopupWindow {}
                clicked => { if root.ready { nav.push("detail"); } }
            }
            callback run();
            run => { for step in 1 { if root.ready { COMMAND } } }
        }
    "#;
    for (command, operation, error) in [
        (
            "nav.pop();",
            "xr.navigate",
            "stack navigation is not allowed",
        ),
        (
            "chime.play();",
            "xr.media_command",
            "media commands require",
        ),
        (
            "popover.show();",
            "xr.popup_command",
            "popup commands are not allowed",
        ),
        (
            "picker.open();",
            "xr.native_dialog_open",
            "native dialogs cannot be opened",
        ),
    ] {
        let sample = source.replace("COMMAND", command);
        let raw = lower(&sample, "nested-mobile.xr");
        let compiled = compile(&sample, "nested-mobile.xr").unwrap();
        assert!(compiled.mlir.contains(operation), "{command}");
        let pure = raw.replace("name = \"run\"", "name = \"run\", pure = \"true\"");
        let diagnostic = mlir::process(&pure).unwrap_err();
        assert!(diagnostic.contains(error), "{command}: {diagnostic}");
        if command == "picker.open();" {
            assert!(mlir::process(&raw.replace(operation, "xr.file_dialog_open")).is_ok());
        }
    }
}

#[test]
fn stack_navigation_uses_verified_effects_and_named_routes() {
    let source = r#"
        export component App inherits Window {
            go := Button {
                clicked() => { nav.push("detail"); }
            }
            nav := StackView {
                initial-page <- "home";
                transition-duration <- 180;
                changed(page, depth) => {}
                home := StackPage {}
                detail := StackPage {}
            }
        }
    "#;
    let raw = lower(source, "stack.xr");
    assert!(
        mlir::process(&raw)
            .unwrap()
            .to_mlir()
            .contains("xr.navigate")
    );
    assert!(compile(source, "stack.xr").is_ok());
    let bad_duration = source.replace("transition-duration <- 180", "transition-duration: true");
    assert!(
        compile(&bad_duration, "stack.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let bad_native_duration =
        raw.replace("name = \"initial-page\"", "name = \"transition-duration\"");
    assert!(
        mlir::process(&bad_native_duration)
            .unwrap_err()
            .contains("transition-duration requires an integer")
    );
    let bad_owner = raw.replace("owner = \"nav\"", "owner = \"root\"");
    assert!(
        mlir::process(&bad_owner)
            .unwrap_err()
            .contains("requires a StackView owner")
    );
    let bad_args = raw.replace("method = \"push\"", "method = \"pop\"");
    assert!(
        mlir::process(&bad_args)
            .unwrap_err()
            .contains("navigation method or arguments")
    );
    let bad_route = source.replace("push(\"detail\")", "push(\"missing\")");
    assert!(
        compile(&bad_route, "stack.xr")
            .err()
            .unwrap()
            .contains("unknown StackPage route")
    );
    let pure = source.replace(
        "go := Button {",
        "pure callback probe() -> int; probe() => { nav.pop(); 0 } go := Button {",
    );
    assert!(
        compile(&pure, "stack.xr")
            .err()
            .unwrap()
            .contains("not allowed in a pure callback")
    );
}

#[test]
fn stack_state_reads_are_typed_and_detect_initialization_cycles() {
    let source = r#"
        component App inherits Window {
            out property <int> level <- nav.depth;
            out property <[string]> saved <- nav.route-path;
            pure callback route() -> string;
            route() => { nav.current-page }
            nav := StackView {
                initial-page <- "home";
                home := StackPage {}
                next := StackPage {}
            }
            back := Button { enabled <- nav.can-go-back; }
        }
    "#;
    let raw = lower(source, "stack-read.xr");
    assert_eq!(
        mlir::process(&raw)
            .unwrap()
            .to_mlir()
            .matches("xr.stack_read")
            .count(),
        4
    );
    assert!(compile(source, "stack-read.xr").is_ok());
    let wrong_path = raw.replace("value = \"route-path\"", "value = \"depth\"");
    assert!(
        mlir::process(&wrong_path)
            .unwrap_err()
            .contains("typed StackView state property")
    );
    let write_path = source.replace("initial-page <- \"home\";", "route-path: [\"home\"];");
    assert!(
        compile(&write_path, "stack-read.xr")
            .err()
            .unwrap()
            .contains("read-only")
    );
    let invalid_type = raw.replace("value = \"depth\"", "value = \"current-page\"");
    assert!(
        mlir::process(&invalid_type)
            .unwrap_err()
            .contains("typed StackView state property")
    );
    let write = source.replace("initial-page <- \"home\";", "depth: 1;");
    assert!(
        compile(&write, "stack-read.xr")
            .err()
            .unwrap()
            .contains("read-only")
    );
    for initializer in [
        "nav.current-page",
        "nav.current-argument",
        "Model.at(nav.route-arguments, 0, \"home\")",
        "Model.at(nav.route-path, 0, \"home\")",
        "root.route()",
        "nav.depth > 0 ? \"home\" : \"next\"",
    ] {
        let cycle = source.replace(
            "initial-page <- \"home\"",
            &format!("initial-page: {initializer}"),
        );
        assert!(
            compile(&cycle, "stack-read.xr")
                .err()
                .unwrap()
                .contains("cyclic")
        );
    }
    let cross_component = r#"
        component Child inherits StackView {
            in property <string> seed: "home";
            out property <int> level <- root.depth;
            initial-page <- root.seed;
            home := StackPage {}
        }
        component App inherits Window {
            child := Child { seed <- child.level > 0 ? "home" : "home"; }
        }
    "#;
    assert!(
        compile(cross_component, "stack-cycle.xr")
            .err()
            .unwrap()
            .contains("cyclic")
    );
}

#[test]
fn stack_page_lifecycle_and_guards_are_verified_in_both_compilers() {
    let source = r#"
        component App inherits Window {
            out property <int> detail-index <- detail.stack-index;
            out property <bool> detail-active <- detail.active;
            in-out property <bool> dirty: false;
            nav := StackView {
                initial-page <- "home";
                home := StackPage {}
                detail := StackPage {
                    leave-requested(destination, removing) => { !removing || !root.dirty }
                    activated => { root.dirty = false; }
                    deactivated => { }
                    removed => { }
                }
            }
        }
    "#;
    let compiled = compile(source, "stack-lifecycle.xr").unwrap();
    assert!(compiled.mlir.contains("xr.stack_read"));
    assert!(compiled.rust.to_string().contains("navigate_guarded"));
    for (before, after, expected) in [
        (
            "leave-requested(destination, removing)",
            "leave-requested(destination)",
            "expects a string destination",
        ),
        ("!removing || !root.dirty", "", "must return a bool"),
        (
            "activated => {",
            "activated(flag) => {",
            "takes no parameters",
        ),
        (
            "detail := StackPage {",
            "detail := StackPage { stack-index: 0;",
            "read-only",
        ),
        (
            "initial-page <- \"home\"",
            "initial-page: home.active ? \"home\" : \"detail\"",
            "cyclic",
        ),
    ] {
        let invalid = source.replace(before, after);
        let error = compile(&invalid, "stack-lifecycle.xr")
            .err()
            .expect("invalid stack page compiled");
        assert!(error.contains(expected), "{error}");
    }

    let raw = lower(source, "stack-lifecycle.xr");
    for (before, after, expected) in [
        (
            "value = \"active\"",
            "value = \"stack-index\"",
            "typed StackPage state property",
        ),
        (
            "name = \"removed\"",
            "name = \"clicked\"",
            "invalid StackPage lifecycle",
        ),
        (
            "name = \"leave-requested\"",
            "name = \"clicked\"",
            "cannot return a value",
        ),
    ] {
        let invalid = raw.replace(before, after);
        assert_ne!(invalid, raw);
        let error = mlir::process(&invalid).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn stack_arguments_are_typed_and_checked_before_and_after_lowering() {
    let source = r#"
        component App inherits Window {
            out property <string> order-id <- detail.argument;
            out property <string> current-id <- nav.current-argument;
            out property <[string]> values <- nav.route-arguments;
            callback open(string);
            open(id) => {
                nav.push("detail", id);
                nav.replace("detail", "81");
                nav.reset("home", "recent");
                nav.push-pages(["detail"], [id]);
                nav.reset-to(["home", "detail"], ["recent", id]);
            }
            nav := StackView {
                home := StackPage {}
                detail := StackPage {}
            }
        }
    "#;
    let raw = lower(source, "order-arguments.xr");
    let optimized = mlir::process(&raw).unwrap().to_mlir();
    assert_eq!(optimized.matches("xr.navigate").count(), 5);
    assert_eq!(optimized.matches("xr.stack_read").count(), 3);
    compile(source, "order-arguments.xr").unwrap();
    for (from, to, diagnostic) in [
        (
            "nav.push(\"detail\", id)",
            "nav.push(\"detail\", 7)",
            "type mismatch",
        ),
        (
            "nav.push(\"detail\", id)",
            "nav.pop-to(\"detail\", id, id)",
            "expects 1 or 2",
        ),
        ("nav.push(\"detail\", id)", "nav.pop(id)", "expects 0"),
        (
            "nav.push(\"detail\", id)",
            "nav.push(\"detail\", id, id)",
            "expects 1 or 2",
        ),
        ("[\"recent\", id]", "[id]", "one argument per route"),
        (
            "detail := StackPage {}",
            "detail := StackPage { argument: \"x\"; }",
            "read-only",
        ),
        (
            "home := StackPage {}",
            "current-argument: \"x\"; home := StackPage {}",
            "read-only",
        ),
        (
            "home := StackPage {}",
            "route-arguments: []; home := StackPage {}",
            "read-only",
        ),
    ] {
        let error = compile(&source.replace(from, to), "order-arguments.xr")
            .err()
            .unwrap();
        assert!(error.contains(diagnostic), "{to}: {error}");
    }
    for (from, to, diagnostic) in [
        (
            "method = \"replace\"",
            "method = \"pop\"",
            "navigation method or arguments",
        ),
        (
            "value = \"argument\"",
            "value = \"stack-index\"",
            "typed StackPage",
        ),
        (
            "value = \"current-argument\"",
            "value = \"depth\"",
            "typed StackView",
        ),
        (
            "value = \"route-arguments\"",
            "value = \"current-page\"",
            "typed StackView",
        ),
    ] {
        let error = mlir::process(&raw.replace(from, to)).unwrap_err();
        assert!(error.contains(diagnostic), "{to}: {error}");
    }
}

#[test]
fn radio_group_has_focus_lowers_to_descendant_focus_and_allows_focus_commands() {
    let source = r#"
        export component App inherits Window {
            out property <bool> selecting <- options.has-focus;
            FocusScope {
                initial-focus <- options;
                options := RadioGroup { title <- "Options"; RadioButton { text <- "One"; } }
                enter := Button { clicked => { options.focus(); } }
                leave := Button { clicked => { options.clear-focus(); } }
            }
        }
    "#;
    let compiled = compile(source, "radio-focus.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.focus_read\""));
    assert!(compiled.mlir.contains("value = \"focus-within\""));
    assert!(compiled.mlir.contains("\"xr.focus_target\""));
    assert!(compiled.mlir.contains("action = \"clear\""));

    let invalid_binding = source.replace("title <- \"Options\";", "has-focus: true;");
    assert!(compile(&invalid_binding, "radio-focus.xr").is_err());
}

#[test]
fn radio_groups_accept_mixed_options_without_relaxing_tab_rules() {
    let source = r#"
        export component App inherits Window {
            in property <bool> optional: false;
            RadioGroup {
                RadioButton { text <- "Fixed"; }
                if root.optional: RadioButton { text <- "Extra"; }
                for label in ["A","B"]: RadioButton { text <- label; }
                for number in 2: RadioButton { text <- "Entry " + number; }
            }
        }
    "#;
    let result = compile(source, "mixed-options.xr").unwrap();
    assert_eq!(result.mlir.matches("\"xr.repeat\"").count(), 2);
    assert!(result.mlir.contains("\"xr.show_if\""));
}

#[test]
fn slider_interaction_bindings_require_boolean_live_and_a_snap_mode() {
    let source = r#"
        component App inherits Window {
            Slider { live <- false; snap-mode <- ScrollSnapMode.always; }
            RangeSlider { live <- true; snap-mode <- ScrollSnapMode.on-release; }
        }
    "#;
    let output = compile(source, "slider-snap.xr").unwrap();
    assert!(output.mlir.contains("!xr.scrollsnapmode"));
    assert!(
        compile(
            &source.replace("live <- false", "live: 1"),
            "slider-snap.xr"
        )
        .is_err()
    );
    let raw = lower(source, "slider-snap.xr");
    let malformed = raw.replace("name = \"live\"", "name = \"snap-mode\"");
    assert!(
        mlir::process(&malformed)
            .unwrap_err()
            .contains("invalid slider interaction property type")
    );
}

#[test]
fn sound_effect_verifies_nonvisual_bindings_and_playback_commands() {
    let source = r#"
        export component App inherits Window {
            out property <bool> loaded <- chime.ready;
            out property <int> remaining <- chime.loops-remaining;
            chime := SoundEffect { source <- "click.wav"; volume <- 0.5; loops <- 2; }
            confirm := Button { clicked => { chime.play(); } }
            cancel := Button { clicked => { chime.stop(); } }
        }
    "#;
    let compiled = compile(source, "sound-effect.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.media_command\""));
    assert!(compiled.mlir.contains("\"xr.media_read\""));
    assert!(compiled.mlir.contains("method = \"stop\""));
    assert!(compiled.mlir.contains("value = \"loops-remaining\""));
    for (from, to) in [
        ("volume <- 0.5", "width: 10px"),
        ("volume <- 0.5", "ready: true"),
        ("loops <- 2", "loops: true"),
        ("loops <- 2", "loops-remaining: 1"),
        ("chime.play()", "chime.seek(0)"),
        ("chime.play()", "chime.play(1)"),
        ("chime.stop()", "chime.stop(1)"),
    ] {
        assert!(
            compile(&source.replace(from, to), "sound-effect.xr").is_err(),
            "{to}"
        );
    }

    let invalid = compiled
        .mlir
        .replace("method = \"play\"", "method = \"pause\"");
    assert_ne!(compiled.mlir, invalid);
    let error = mlir::Module::parse(&invalid).err().unwrap();
    assert!(error.contains("supporting this command"), "{error}");
}

#[test]
fn key_navigation_has_typed_commands_and_read_only_selection_position() {
    let source = r#"
        struct Record { id: int, text: string }
        export component App inherits Window {
            in property <[Record]> records: [];
            out property <int> position <- rows.selected-view-index;
            rows := StandardListView { model <- root.records; row-key-field <- "id"; }
            go := Button {
                clicked => { rows.select-key(8); rows.position-view-at-key(8, center); }
            }
        }
    "#;
    let compiled = compile(source, "key_navigation.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.list_selection_read\""));
    assert!(compiled.mlir.contains("method = \"select-key\""));
    assert!(compiled.mlir.contains("method = \"position-view-at-key\""));

    for bad in [
        source.replace("row-key-field <- \"id\";", ""),
        source.replace("at-key(8, center)", "at-key(8, false)"),
        source.replace(
            "model <- root.records;",
            "model: root.records; selected-view-index: 8;",
        ),
        source
            .replace("row-key-field <- \"id\";", "current-index: root.position;")
            .replace(
                "rows.select-key(8); rows.position-view-at-key(8, center);",
                "",
            ),
    ] {
        assert!(compile(&bad, "key_navigation.xr").is_err(), "{bad}");
    }
    let raw = compiled
        .mlir
        .replace("name = \"row-key-field\"", "name = \"ignored-field\"");
    let error = mlir::Module::parse(&raw).err().unwrap();
    assert!(error.contains("with row-key-field"), "{error}");
}

#[test]
fn relative_scroll_commands_check_receivers_and_operands() {
    let source = r#"
        export component App inherits Window {
            callback move();
            move() => {
                bar.increase();
                bar.decrease();
                view.scroll-by(-12px, 36px);
            }
            bar := ScrollBar {}
            view := ScrollView {}
        }
    "#;
    let compiled = compile(source, "relative-scroll.xr").unwrap();
    for method in ["increase", "decrease", "scroll-by"] {
        assert!(compiled.mlir.contains(&format!("method = \"{method}\"")));
    }
    for (from, to, expected) in [
        ("bar.increase()", "bar.increase(3)", "takes no arguments"),
        ("-12px, 36px", "true, 36px", "expected length"),
        ("callback move()", "pure callback move()", "pure callback"),
        ("bar := ScrollBar", "bar := ScrollIndicator", "increase"),
    ] {
        let invalid = source.replace(from, to);
        let error = compile(&invalid, "relative-scroll.xr").err().unwrap();
        assert!(error.contains(expected), "{to}: {error}");
    }
    let raw = lower(source, "relative-scroll.xr");
    let original = raw
        .lines()
        .find(|line| line.contains("method = \"increase\""))
        .unwrap();
    let redirected = raw.replace(
        original,
        &original.replace("owner = \"bar\"", "owner = \"view\""),
    );
    let error = xrack_compiler::mlir::process(&redirected).unwrap_err();
    assert!(error.contains("statically addressed ScrollBar"), "{error}");
}

#[test]
fn focus_reveal_is_a_boolean_on_content_viewports() {
    let source = r#"
        export component Main inherits Window {
            ScrollView { auto-reveal-focus <- false; }
            Flickable { auto-reveal-focus <- true; }
        }
    "#;
    let compiled = compile(source, "focus-reveal.xr").unwrap();
    assert_eq!(
        compiled
            .mlir
            .matches("name = \"auto-reveal-focus\"")
            .count(),
        2
    );
    let invalid = source.replace("true;", "42px;");
    let error = compile(&invalid, "focus-reveal.xr").err().unwrap();
    assert!(error.contains("expected bool"), "{error}");
}
