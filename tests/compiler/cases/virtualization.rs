use crate::*;

#[test]
fn repeat_button_properties_are_typed_and_restricted_to_push_buttons() {
    for kind in ["Button", "ToolButton", "RoundButton"] {
        let source = format!(
            r#"
            component App inherits Window {{
                {kind} {{ auto-repeat <- true; auto-repeat-delay <- 200; auto-repeat-interval <- 75; }}
            }}
        "#
        );
        let compiled = compile(&source, "button-repeat.xr").unwrap();
        assert!(compiled.mlir.contains("name = \"auto-repeat-interval\""));
        for (from, to) in [
            ("auto-repeat <- true", "auto-repeat: 1"),
            ("auto-repeat-delay <- 200", "auto-repeat-delay: 2px"),
            ("auto-repeat-interval <- 75", "auto-repeat-interval: false"),
        ] {
            assert!(compile(&source.replace(from, to), "button-repeat.xr").is_err());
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
fn repeated_button_checked_is_verified_after_the_row_is_bound() {
    let source = r#"
        export component App inherits Window {
            for i in 3: Button {
                checkable <- true;
                checked <- i == 1;
                text <- self.checked ? "on" : "off";
            }
        }
    "#;
    let compiled = compile(source, "row-checked.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.button_checked\""));
    let read = compiled
        .mlir
        .lines()
        .find(|line| line.contains("\"xr.button_checked\""))
        .unwrap();
    let repeat = compiled
        .mlir
        .lines()
        .find(|line| line.contains("\"xr.repeat\""))
        .unwrap();
    let invalid = compiled
        .mlir
        .replace(&format!("{read}\n"), "")
        .replace(repeat, &format!("{read}\n{repeat}"));
    let error = mlir::Module::parse(&invalid).err().unwrap();
    assert!(error.contains("row scope"), "{error}");
}

#[test]
fn repeated_button_toggle_uses_its_row_and_verifies_the_effect_target() {
    let source = r#"
        export component App inherits Window {
            for i in 2: Button {
                checkable <- false;
                clicked => { self.toggle(); }
            }
            for j in 2: RoundButton {
                checkable <- false;
                clicked => { self.toggle(); }
            }
        }
    "#;
    let compiled = compile(source, "row-toggle.xr").unwrap();
    let toggles: Vec<_> = compiled
        .mlir
        .lines()
        .filter(|line| line.contains("\"xr.button_toggle\""))
        .collect();
    let [first, second] = toggles.as_slice() else {
        panic!("expected two row-local toggles");
    };
    assert_eq!(
        compiled.mlir.matches("toggle_storage = \"true\"").count(),
        2
    );
    let wrong_row = compiled.mlir.replacen(*first, second, 1);
    let error = mlir::Module::parse(&wrong_row).err().unwrap();
    assert!(error.contains("row scope"), "{error}");
    let invalid = source.replace("self.toggle()", "self.click()");
    let error = compile(&invalid, "row-toggle.xr")
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("statically addressed"), "{error}");
}

#[test]
fn source_scroll_commands_capture_row_keys_and_require_virtual_view_owners() {
    let source = r#"
        component App inherits Window {
            list := ListView { for item in 100 : Text {} }
            table := TableView {
                TableColumn {}
                for item in 100 : TableRow { Text {} }
            }
            jump := Button {
                clicked => {
                    list.position-view-at-source-index(4, beginning);
                    table.position-view-at-source-cell(7, 0, contain, center);
                }
            }
        }
    "#;
    let output = compile(source, "source-scroll.xr").unwrap();
    let rust = output.rust.to_string();
    assert!(rust.contains("ScrollCommandMethod :: SourceIndex"));
    assert!(rust.contains("ScrollCommandMethod :: SourceCell"));
    assert_eq!(rust.matches("ListModel :: key_at").count(), 2);
    let invalid = source.replace("list := ListView", "list := ScrollView");
    let error = compile(&invalid, "source-scroll.xr").err().unwrap();
    assert!(
        error.contains("position-view-at-source-index() requires a list, grid, tree, or table")
    );
    let raw = lower(source, "source-scroll.xr");
    let invalid = raw.replace(
        "position-view-at-source-index",
        "position-view-at-source-cell",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("position-view-at-source-cell(int, int, ScrollAlignment, ScrollAlignment)")
    );
}

#[test]
fn scroll_anchoring_is_a_boolean_for_virtual_views() {
    let source = "component Demo inherits Window { ListView { preserve-scroll-anchor <- true; for row in 3 : Rectangle {} } }";
    let compiled = compile(source, "anchor.xr").unwrap();
    assert!(compiled.mlir.contains("name = \"preserve-scroll-anchor\""));
    assert!(compiled.rust.to_string().contains("ListRowLocator"));
    let wrong = source.replace("true", "24px");
    assert!(
        compile(&wrong, "anchor.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let raw = lower(
        "component Demo inherits Window { StandardListView { preserve-scroll-anchor <- true; } }",
        "anchor.xr",
    );
    let invalid = raw.replace(
        "kind = #xr.item_kind<StandardListView>",
        "kind = #xr.item_kind<ScrollView>",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("scroll anchoring requires a boolean on a virtual view")
    );
    let wrong = "component Demo inherits Window { ScrollView { preserve-scroll-anchor <- true; } }";
    assert!(
        compile(wrong, "anchor.xr")
            .err()
            .unwrap()
            .contains("unknown property")
    );
}

#[test]
fn touch_points_repeat_with_typed_fields_and_a_read_only_source() {
    let source = r#"
        component Demo inherits Window {
            out property <[TouchPoint]> points <- area.touch-points;
            area := TouchArea {
                multi-touch <- true;
                for point in root.points : Rectangle {
                    x <- point.x;
                    y <- point.start-y;
                    visible <- point.inside;
                }
            }
        }
    "#;
    let compiled = compile(source, "touch-points.xr").unwrap();
    assert!(compiled.mlir.contains("!xr.touchpoints"));
    assert!(compiled.mlir.contains("xr.touch_point_field"));
    for (from, to, expected) in [
        ("point.start-y", "point.missing", "has no field"),
        ("multi-touch <- true;", "touch-points: [];", "read-only"),
    ] {
        let error = compile(&source.replace(from, to), "touch-points.xr")
            .err()
            .unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "touch-points.xr");
    assert!(
        mlir::process(&raw.replace("value = \"start-y\"", "value = \"id\""))
            .unwrap_err()
            .contains("incorrect touch point field or type")
    );
}

#[test]
fn full_swipe_requires_a_swipe_delegate_and_typed_handler() {
    let source = r#"
        export component App inherits Window {
            row := SwipeDelegate {
                full-swipe-right <- true;
                full-swiped(side) => { if side == SwipeSide.right {} }
                SwipeContent {}
                SwipeRight { width <- 80px; }
            }
        }
    "#;
    let compiled = compile(source, "full-swipe.xr").unwrap();
    assert!(compiled.mlir.contains("full-swipe-right"));
    assert!(compiled.mlir.contains("full-swiped"));
    let invalid_flag = source.replace("full-swipe-right <- true", "full-swipe-right <- 1");
    assert!(compile(&invalid_flag, "full-swipe.xr").is_err());
    let invalid_event = source.replace(
        "full-swiped(side) => { if side == SwipeSide.right {} }",
        "full-swiped() => {}",
    );
    assert!(compile(&invalid_event, "full-swipe.xr").is_err());
    let invalid_parent =
        lower(source, "full-swipe.xr").replace("name = \"width\"", "name = \"full-swipe-left\"");
    assert!(
        mlir::process(&invalid_parent)
            .unwrap_err()
            .contains("full-swipe flags")
    );
}

#[test]
fn swipe_delegate_checks_slots_and_the_typed_side() {
    let source = r#"
        export component App inherits Window {
            in-out property <SwipeSide> side: closed;
            row := SwipeDelegate {
                open-side <-> root.side;
                SwipeContent { Text { text <- "Item"; } }
                SwipeRight { Button { text <- "Archive"; } }
                changed(side) => { root.side = side; }
            }
        }
    "#;
    let output = compile(source, "swipe-delegate.xr").unwrap();
    assert!(output.mlir.contains("!xr.swipeside"));
    let raw = lower(source, "swipe-delegate.xr");
    let missing = raw.replace(
        "kind = #xr.item_kind<SwipeRight>",
        "kind = #xr.item_kind<SwipeContent>",
    );
    assert!(
        mlir::process(&missing)
            .unwrap_err()
            .contains("duplicate SwipeContent slot")
    );
    let invalid = source.replace("SwipeRight { Button { text <- \"Archive\"; } }", "");
    assert!(
        compile(&invalid, "swipe-delegate.xr")
            .err()
            .unwrap()
            .contains("at least one action slot")
    );
}

#[test]
fn tab_widget_repeats_pages_and_exposes_a_read_only_count() {
    let source = r#"
        component Editor inherits Rectangle { in property <string> title; Text { text <- root.title; } }
        export component App inherits Window {
            in-out property <int> selected: 1;
            out property <int> total <- tabs.count;
            tabs := TabWidget {
                current-index <-> root.selected;
                for title in ["one", "two"] : Tab {
                    title <- title;
                    Editor { title <- title; }
                }
            }
        }
    "#;
    let compiled = compile(source, "model_tabs.xr").unwrap();
    assert!(compiled.mlir.contains("xr.navigation_count"));
    assert!(
        compiled
            .rust
            .to_string()
            .contains("append_navigation_pages")
    );
    let invalid = source.replace("current-index <-> root.selected;", "count: 3;");
    assert!(
        compile(&invalid, "model_tabs.xr")
            .err()
            .unwrap()
            .to_string()
            .contains("read-only")
    );
    let mixed = source.replace(
        "current-index <-> root.selected;",
        "current-index: 0; Tab {}",
    );
    assert!(
        compile(&mixed, "model_tabs.xr")
            .err()
            .unwrap()
            .to_string()
            .contains("only option")
    );
    let cyclic = source
        .replace(r#"["one", "two"]"#, "root.total")
        .replace("title <- title;", r#"title: "Tab " + title;"#);
    assert!(
        compile(&cyclic, "model_tabs.xr")
            .err()
            .unwrap()
            .to_string()
            .contains("cycl")
    );
}

#[test]
fn stack_layout_supports_regular_children_and_checks_keyed_templates() {
    let source = r#"
        export component App inherits Window {
            in-out property <int> index: 0;
            out property <int> selected <- layers.active-index;
            out property <int> items <- layers.count;
            layers := StackLayout {
                current-index <-> root.index;
                padding <- 5px;
                Text { text <- "First"; }
                second := StackItem { Text { text <- "Second"; } }
            }
        }
    "#;
    let compiled = compile(source, "stack_layout.xr").unwrap();
    assert!(compiled.mlir.contains("xr.navigation_index"));
    assert!(compiled.mlir.contains("xr.navigation_count"));
    let keyed = source.replace(
        "current-index <-> root.index;",
        r#"current-value: "second";"#,
    );
    assert!(
        compile(&keyed, "stack_layout.xr")
            .err()
            .unwrap()
            .to_string()
            .contains("requires StackItem children")
    );
    let readonly = source.replace("padding <- 5px;", "active-index: 1;");
    assert!(
        compile(&readonly, "stack_layout.xr")
            .err()
            .unwrap()
            .to_string()
            .contains("read-only")
    );
    let cycle = "export component App inherits Window { layers := StackLayout { current-index <- layers.active-index; } }";
    assert!(
        compile(cycle, "stack_layout.xr")
            .err()
            .unwrap()
            .to_string()
            .contains("cyc")
    );
    let inline = "export component App inherits Window { ListView { for index in 2 : Rectangle { StackLayout { current-index <- index; Rectangle {} } } } }";
    assert!(
        compile(inline, "stack_layout.xr")
            .err()
            .unwrap()
            .to_string()
            .contains("requires a component delegate")
    );
}

#[test]
fn grid_view_checks_geometry_and_repeated_template_in_source_and_mlir() {
    let source = r#"
        component Tile inherits Rectangle { in property <int> index; }
        export component App inherits Window {
            in-out property <int> chosen: -1;
            grid := GridView {
                cell-width <- 100px; cell-height <- 84px; spacing <- 10px;
                current-index <-> root.chosen;
                for item in 1000 : Tile { index <- item; }
                changed(index) => { root.chosen = index; }
            }
        }
    "#;
    let output = compile(source, "grid.xr").unwrap();
    assert!(output.mlir.contains("kind = #xr.item_kind<GridView>"));
    assert!(output.mlir.contains("xr.row_scene_cache"));
    assert!(output.rust.to_string().contains("render_resolved_indices"));
    let malformed = source.replace("100px", "true");
    assert!(
        compile(&malformed, "grid.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let raw = lower(source, "grid.xr");
    assert!(
        mlir::process(&raw.replace("name = \"cell-width\"", "name = \"follow-current\""))
            .unwrap_err()
            .contains("incorrect GridView property type")
    );
    let malformed = source.replace("for item in 1000 : Tile { index <- item; }", "Rectangle {}");
    assert!(
        compile(&malformed, "grid.xr")
            .err()
            .unwrap()
            .contains("requires exactly one for element")
    );
}

#[test]
fn keyed_lists_share_typed_selection_snapshots_and_batch_commands() {
    for (kind, rows) in [
        (
            "StandardListView",
            "model: root.records; text-role: \"label\";",
        ),
        (
            "ListView",
            "for row in root.records : Text { text: row.label; }",
        ),
        (
            "GridView",
            "for row in root.records : Text { text: row.label; }",
        ),
    ] {
        let source = format!(
            r#"
            struct ListKeyRow {{ id: int, label: string }}
            export component App inherits Window {{
                in property <[ListKeyRow]> records;
                out property <[int]> saved: view.selected-keys;
                callback restore();
                restore => {{ view.select-keys(root.saved); }}
                view := {kind} {{
                    row-key-field: "id";
                    {rows}
                }}
            }}
        "#
        );
        let compiled = compile(&source, "list-key-batch.xr").unwrap();
        assert!(compiled.mlir.contains("\"xr.list_selection_keys\""));
        assert!(compiled.mlir.contains("method = \"select-keys\""));
        let unkeyed = source.replace("row-key-field: \"id\";", "");
        assert!(compile(&unkeyed, "list-key-batch.xr").is_err());
        let invalid = compiled
            .mlir
            .replace("\"xr.list_selection_keys\"", "\"xr.tree_selection_keys\"");
        assert!(mlir::Module::parse(&invalid).is_err());
    }
}

#[test]
fn virtual_lists_accept_typed_multi_selection_bindings_and_events() {
    for kind in ["ListView", "GridView", "StandardListView"] {
        let rows = if kind == "StandardListView" {
            "model: [\"one\", \"two\"];"
        } else {
            "for item in [\"one\", \"two\"] : Text { text: item; }"
        };
        let source = format!(
            r#"
            component App inherits Window {{
                out property <int> selected: 0;
                view := {kind} {{
                    {rows}
                    multi-select: true;
                    selection-changed(count) => {{ root.selected = count; }}
                }}
            }}
        "#
        );
        let compiled = compile(&source, "list-multi.xr").unwrap();
        assert!(compiled.mlir.contains("name = \"selection-changed\""));
        assert!(compiled.mlir.contains("name = \"multi-select\""));
        let invalid = source.replace("multi-select: true", "multi-select: 1");
        assert!(compile(&invalid, "list-multi.xr").is_err());
    }
}

#[test]
fn repeated_stack_routes_require_distinct_entry_arguments() {
    let source = r#"
        component Orders inherits Window {
            nav := StackView { home := StackPage {} order := StackPage {} }
            callback open() => {
                nav.reset-to(["home", "order", "order"], ["", "57", "81"]);
                nav.pop-to("order", "57");
            }
        }
    "#;
    let raw = lower(source, "entries.xr");
    assert!(mlir::process(&raw).is_ok());
    assert!(compile(source, "entries.xr").is_ok());
    let duplicate = source.replace("\"81\"", "\"57\"");
    let error = compile(&duplicate, "entries.xr").err().unwrap();
    assert!(error.contains("duplicate StackPage route"), "{error}");
    let malformed = raw.replace(r#"\2281\22"#, r#"\2257\22"#);
    assert_ne!(raw, malformed);
    assert!(
        mlir::process(&malformed)
            .unwrap_err()
            .contains("duplicate StackPage route")
    );
    let dynamic = source
        .replace(
            "callback open()",
            "in property <[string]> ids; callback open()",
        )
        .replace("[\"\", \"57\", \"81\"]", "root.ids");
    assert!(compile(&dynamic, "entries.xr").is_ok());
}

#[test]
fn repeated_component_positions_include_the_root_but_not_its_children() -> Result<(), String> {
    let source = r#"
        component ByX inherits Rectangle { x: 12px; }
        component ByY inherits Rectangle { in property <length> offset; y <- root.offset; }
        component Stacked inherits Rectangle { Rectangle { x: 10px; } }
        export component Board inherits Window {
            in property <int> count;
            for index in root.count : ByX {}
            for index in root.count : ByY { offset <- index * 8px; }
            for index in root.count : Stacked {}
            for index in root.count : Stacked { x <- index * 7px; }
        }
    "#;
    let compiled = compile(source, "repeat-origin.xr")?;
    let module = mlir::Module::parse(&compiled.mlir)?;
    let board = module
        .operations()
        .find(|op| op.attribute("sym_name") == Some("Board"))
        .ok_or("missing board")?;
    let root = board
        .children()
        .find(|op| op.name() == "xr.element")
        .ok_or("missing root")?;
    let modes = root
        .children()
        .filter(|op| op.name() == "xr.instance")
        .map(mlir::repeat_is_positioned)
        .collect::<Vec<_>>();
    assert_eq!(modes, [true, true, false, true]);
    Ok(())
}

#[test]
fn repeated_components_in_layouts_are_anonymous_and_windowless() {
    let source = r#"
        component Tile inherits Rectangle {
            in property <int> value;
            @slot(marker);
        }
        export component App inherits Window {
            VerticalLayout {
                for row in 3 : Tile {
                    value <- row;
                    slot marker { Text { text <- "Tile " + row; } }
                }
            }
        }
    "#;
    let result = compile(source, "layout-repeat.xr").unwrap();
    assert!(result.mlir.contains("\"xr.repeat\""));
    assert!(result.rust.to_string().contains("ComponentRepeater"));
    assert!(
        compile(
            &source.replace(
                "slot marker { Text { text <- \"Tile \" + row; } }",
                "Text {}"
            ),
            "layout-repeat.xr",
        )
        .is_ok()
    );
    assert!(compile(
        "component Tile inherits Rectangle {} component App inherits Window { for row in 3 : Tile {} }",
        "layout-repeat.xr",
    ).is_ok());

    for (source, expected) in [
        (
            "component Tile inherits Rectangle {} component App inherits ListView { for row in 3 : named := Tile {} }",
            "repeated component instances must be anonymous",
        ),
        (
            "component Tile inherits Window {} component App inherits Window { VerticalLayout { for row in 3 : Tile {} } }",
            "delegates cannot contain a window",
        ),
        (
            "component Tile inherits Window {} component App inherits TableView { TableColumn {} for row in 3 : TableRow { Tile {} } }",
            "delegates cannot contain a window",
        ),
    ] {
        let error = compile(source, "layout-repeat.xr").err().unwrap();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn virtual_views_can_be_instantiated_inside_component_delegates() {
    let source = r#"
        struct Entry { id: int, parent: int }
        component AlbumRow inherits Rectangle {
            in property <[Entry]> records;
            ListView { height <- 60px; for item in 1000 : Text { text <- "Row " + item; } }
            GridView { height <- 60px; for tile in 1000 : Rectangle {} }
            StandardListView { height <- 60px; model <- ["A", "B"]; }
            TableView {
                TableColumn {}
                for entry in root.records : TableRow { Text { text <- "Entry " + entry.id; } }
            }
            TreeView {
                for entry in root.records : TreeRow {
                    key <- entry.id;
                    parent-key <- entry.parent;
                    Text { text <- "Entry " + entry.id; }
                }
            }
        }
        export component App inherits ListView { for item in 1000 : AlbumRow {} }
    "#;
    let result = compile(source, "nested-lists.xr").unwrap();
    assert_eq!(
        result
            .rust
            .to_string()
            .matches("ListRowRenderer :: with_window_in_scene")
            .count(),
        6
    );
}

#[test]
fn date_lists_support_models_repeats_and_typed_calendar_bindings() {
    let source = r#"
        export component App inherits Window {
            in-out property <[Date]> holidays: [Date { year: 2024, month: 2, day: 29 }];
            out property <Date> first-holiday <- Model.at(root.holidays, 0, Date { year: 2024, month: 1, day: 1 });
            pure callback echo([Date]) -> [Date];
            echo(dates) => { dates }
            Calendar { disabled-dates <- root.holidays; }
            for holiday in root.holidays : Text { text <- "" + holiday; }
            add := Button { clicked => { Model.append(root.holidays, Date { year: 2024, month: 3, day: 1 }); } }
        }
    "#;
    let compiled = compile(source, "holidays.xr").unwrap();
    for op in [
        "!xr.datelist",
        "xr.date_array",
        "xr.model_at",
        "xr.model_edit",
        "xr.repeat",
    ] {
        assert!(compiled.mlir.contains(op), "{op}");
    }
    assert!(
        compile(
            &source.replace("disabled-dates <- root.holidays", "disabled-dates: [1]"),
            "holidays.xr"
        )
        .is_err()
    );
    let raw = lower(
        r#"export component App inherits Window { Calendar { disabled-weekdays <- [6]; } }"#,
        "holidays.xr",
    );
    let raw = raw.replace(
        r#"name = "disabled-weekdays""#,
        r#"name = "disabled-dates""#,
    );
    assert!(
        mlir::process(&raw)
            .unwrap_err()
            .contains("disabled-dates requires [Date]")
    );
}

#[test]
fn empty_state_is_a_single_static_part_of_a_virtual_view() {
    let source = r#"
        export component App inherits Window {
            ListView {
                empty := EmptyState { Text { text <- "No rows"; } }
                for index in 1 : Text { text <- "" + index; }
            }
        }
    "#;
    let compiled = compile(source, "empty_state.xr").unwrap();
    assert!(compiled.mlir.contains("kind = #xr.item_kind<EmptyState>"));
    for bad in [
        source.replace("ListView", "Rectangle"),
        source.replace("empty := EmptyState", "if true : empty := EmptyState"),
        source.replace("for index", "EmptyState {} for index"),
    ] {
        assert!(compile(&bad, "empty_state.xr").is_err(), "{bad}");
    }
    let bad_mlir = compiled.mlir.replace(
        "kind = #xr.item_kind<ListView>",
        "kind = #xr.item_kind<Rectangle>",
    );
    let error = mlir::Module::parse(&bad_mlir).err().unwrap();
    assert!(error.contains("static child of virtual view"), "{error}");
}

#[test]
fn repeater_3d_requires_a_public_typed_component_scene() {
    let missing = r#"
        component Part inherits Rectangle { }
        export component App inherits Window { group := Repeater3D { for i in 2: Part {} } }
    "#;
    let diagnostic = compile(missing, "repeater3d.xr")
        .err()
        .expect("missing scene export");
    assert!(
        diagnostic.contains("public scenemodel3d property named scene"),
        "{diagnostic}"
    );
    let unrepeated = missing.replace("for i in 2: Part {}", "Part {}");
    let diagnostic = compile(&unrepeated, "repeater3d.xr")
        .err()
        .expect("missing repeat clause");
    assert!(
        diagnostic.contains("anonymous component delegate with a for clause"),
        "{diagnostic}"
    );
}

#[test]
fn repeater_3d_handles_check_delegate_types_and_effects() {
    let source = r#"
        component Exhibit inherits Rectangle {
            out property <scenemodel3d> scene;
            in-out property <int> scale: 1;
        }
        component Other inherits Rectangle {}
        export component App inherits Window {
            instances := Repeater3D { for row in 2: Exhibit {} }
            private property <OtherHandle> unrelated;
            private property <ExhibitHandle> selected;
            callback inspect();
            inspect => { selected = instances.object-at(0); }
            callback manipulate();
            manipulate => { instances.set(selected, "scale", 2); }
        }
    "#;
    assert!(compile(source, "handle-repeater.xr").is_ok());
    for (from, to, expected) in [
        ("object-at(0)", "object-at(0.5)", "expected int"),
        ("set(selected", "set(unrelated", "expected a ExhibitHandle"),
        (
            "\"scale\", 2",
            "\"scene\", 2",
            "unavailable component property",
        ),
        (
            "callback manipulate();",
            "pure callback manipulate();",
            "effectful callback",
        ),
    ] {
        let invalid = source.replace(from, to);
        let diagnostic = compile(&invalid, "handle-repeater.xr")
            .err()
            .expect("invalid Repeater3D handle call");
        assert!(diagnostic.contains(expected), "{diagnostic}");
    }
}

#[test]
fn repeater_3d_lifecycle_handlers_require_a_typed_index_and_handle() {
    let source = r#"
        component Exhibit inherits Rectangle { out property <scenemodel3d> scene; }
        export component App inherits Window {
            private property <bool> seen: false;
            instances := Repeater3D {
                for row in 2: Exhibit {}
                object-removed(index, item) => { root.seen = instances.is-mounted(item); }
            }
        }
    "#;
    let output = compile(source, "lifecycle-repeater.xr").expect("valid lifecycle handler");
    assert!(output.mlir.contains("object-removed"));
    assert!(output.mlir.contains("ExhibitHandle"));
    let invalid = source.replace("object-removed(index, item)", "object-removed(item)");
    let diagnostic = compile(&invalid, "lifecycle-repeater.xr")
        .err()
        .expect("incorrect lifecycle event signature");
    assert!(
        diagnostic.contains("expects an int index") && diagnostic.contains("ExhibitHandle"),
        "{diagnostic}"
    );
}

#[test]
fn repeater_3d_model_access_validates_modes_and_binding_type() {
    let source = r#"
        component Exhibit inherits Rectangle { out property <scenemodel3d> scene; }
        export component App inherits Window {
            exhibits := Repeater3D {
                delegate-model-access: "read-only";
                for row in 2: Exhibit {}
            }
        }
    "#;
    let compiled = compile(source, "repeater-model-access.xr").expect("valid model access");
    assert!(compiled.mlir.contains("delegate-model-access"));
    for (replacement, expected) in [
        (
            "delegate-model-access: \"readonly\";",
            "requires read-only or read-write",
        ),
        ("delegate-model-access: true;", "expected string"),
        (
            "delegate-model-access <-> root.mode;",
            "accepts one one-way binding",
        ),
    ] {
        let invalid = source.replace("delegate-model-access: \"read-only\";", replacement);
        let error = compile(&invalid, "repeater-model-access.xr")
            .err()
            .expect("invalid access policy");
        assert!(error.contains(expected), "{error}");
    }
}
