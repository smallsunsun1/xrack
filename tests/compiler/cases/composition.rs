use crate::*;

#[test]
fn mobile_bindings_follow_the_host_interface_and_bundle_replacement()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{fs, path::PathBuf};
    use xrack_compiler::{MobileBindings, pack_runtime_bundle_with_bindings};

    let work = std::env::var_os("TEST_TMPDIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(format!("xrack-mobile-bindings-{}", std::process::id()));
    let source = work.join("UI");
    let entry = source.join("main.xr");
    let output = work.join("bundle");
    fs::create_dir_all(&source)?;
    fs::write(
        &entry,
        r#"
        export struct Entry { caption: string, tags: [string] }
        export enum Status { Empty, Ready(Entry) }
        export global Preferences {
            in property <ColorScheme> scheme: ColorScheme.system;
            in property <Date> delivery;
            in property <[Date]> blocked-days: [];
            in property <Time> pickup;
            in-out property <[Entry]> recent: [];
            out property <int> total <- Model.count(root.recent);
            private property <string> secret;
            callback remember(value: Entry);
            signal updated(value: Entry);
        }
        export component App inherits Window {
            in-out property <[Entry]> rows: [];
            out property <[Entry]> visible-rows <- root.rows;
            in-out property <Status> state: Status::Empty;
            in-out property <length> gutter: 12.5px;
            in-out property <color> highlight: #fa332280;
            out property <int> count <- Model.count(root.rows);
            pure callback echo(Entry) -> Entry;
            echo(value) => { value }
            signal aimed(point: point3d);
            public function aim(point: point2d) {
                root.aimed.emit(Point3D.new(point.x / 1px, 0, point.y / 1px));
            }
        }
        "#,
    )?;
    pack_runtime_bundle_with_bindings(
        &entry,
        None,
        &output,
        None,
        None,
        Some(&MobileBindings::Swift),
    )?;
    let swift = fs::read_to_string(output.join("XRackUI.swift"))?;
    assert!(swift.contains("public func globalPreferences() -> Preferences"));
    assert!(swift.contains("func observeTotal(emitInitial: Swift.Bool = true"));
    assert!(swift.contains("func bindTotal() throws -> XRackProperty<Swift.Int64>"));
    assert!(swift.contains("func bindRecent() throws -> XRackMutableProperty<[XRackUI.Entry]>"));
    assert!(swift.contains("func bindCount() throws -> XRackProperty<Swift.Int64>"));
    assert!(!swift.contains("func bindSecret("));
    assert!(swift.contains(
        "func watchTotal(emitInitial: Swift.Bool = true) -> XRackPropertyChanges<Swift.Int64>"
    ));
    assert!(swift.contains("func watchVisibleRows(") && swift.contains("func watchRecent("));
    assert!(swift.contains("XRackPropertyChanges<[XRackUI.Entry]>"));
    assert!(!swift.contains("func watchSecret("));
    assert!(swift.contains("func observeVisibleRows(") && swift.contains("func observeRecent("));
    assert!(!swift.contains("func observeSecret("));
    assert!(swift.contains("func setScheme(_ value: XRackColorScheme)"));
    assert!(swift.contains("XRackValue.colorScheme(value)"));
    assert!(swift.contains("func getDelivery() throws -> Foundation.DateComponents"));
    assert!(swift.contains("func getBlockedDays() throws -> [Foundation.DateComponents]"));
    assert!(swift.contains("func getPickup() throws -> Foundation.DateComponents"));
    assert!(swift.contains("private let component: XRackComponent.Global"));
    assert!(swift.contains("func modelRecent()") && swift.contains("func connectUpdated("));
    assert!(swift.contains("func onRemember(") && swift.contains("func invokeRemember("));
    assert!(!swift.contains("func setTotal(") && !swift.contains("func getSecret("));
    assert!(!swift.contains("exportedName: \"Preferences\""));
    assert!(swift.contains("expectedInterface: XRackUI.hostInterface"));
    assert!(swift.contains("private static let hostInterface = "));
    assert!(swift.contains("public func getCount() throws -> Swift.Int64"));
    assert!(swift.contains("func connectAimed(") && swift.contains("func invokeAim("));
    assert!(!swift.contains("func onAim(") && !swift.contains("func invokeAimed("));
    assert!(!swift.contains("func setCount("));
    assert!(swift.contains("getGutter() throws -> XRackLength"));
    assert!(swift.contains("getHighlight() throws -> XRackColor"));
    assert!(swift.contains("public func setRows(_ value: [XRackUI.Entry])"));
    assert!(swift.contains("modelRows() throws -> XRackMutableRecordModel<XRackUI.Entry>"));
    assert!(swift.contains("modelVisibleRows() throws -> XRackReadOnlyRecordModel<XRackUI.Entry>"));
    assert!(swift.contains("case ready(value0: XRackUI.Entry)"));
    assert!(swift.contains(
        "public func onEcho(_ handler: @escaping (XRackUI.Entry) throws -> XRackUI.Entry)"
    ));
    assert!(output.join("ui.mlir").is_file());
    assert!(output.join("ui.json").is_file());

    let kotlin = MobileBindings::Kotlin("dev.xrack.testing".into());
    pack_runtime_bundle_with_bindings(&entry, None, &output, None, None, Some(&kotlin))?;
    let source = fs::read_to_string(output.join("XRackUI.kt"))?;
    assert!(source.contains("public fun globalPreferences(): Preferences"));
    assert!(source.contains("fun observeTotal(emitInitial: kotlin.Boolean = true"));
    assert!(source.contains("fun bindTotal(): dev.xrack.platform.XRackProperty<kotlin.Long>"));
    assert!(source.contains("fun bindRecent(): dev.xrack.platform.XRackMutableProperty<kotlin.collections.List<XRackUI.Entry>>"));
    assert!(source.contains("fun bindCount(): dev.xrack.platform.XRackProperty<kotlin.Long>"));
    assert!(!source.contains("fun bindSecret("));
    assert!(source.contains("fun watchTotal(emitInitial: kotlin.Boolean = true): kotlinx.coroutines.flow.Flow<kotlin.Long>"));
    assert!(source.contains("fun watchVisibleRows(") && source.contains("fun watchRecent("));
    assert!(
        source.contains("kotlinx.coroutines.flow.Flow<kotlin.collections.List<XRackUI.Entry>>")
    );
    assert!(!source.contains("fun watchSecret("));
    assert!(source.contains("fun observeVisibleRows(") && source.contains("fun observeRecent("));
    assert!(!source.contains("fun observeSecret("));
    assert!(source.contains("fun setScheme(value: dev.xrack.platform.XRackColorScheme)"));
    assert!(source.contains("fun getDelivery(): java.time.LocalDate"));
    assert!(source.contains("fun getBlockedDays(): kotlin.collections.List<java.time.LocalDate>"));
    assert!(source.contains("fun getPickup(): java.time.LocalTime"));
    assert!(source.contains("private val view: XRackSurfaceView.Global"));
    assert!(source.contains("fun modelRecent()") && source.contains("fun connectUpdated("));
    assert!(source.contains("fun onRemember(") && source.contains("fun invokeRemember("));
    assert!(!source.contains("fun setTotal(") && !source.contains("fun getSecret("));
    assert!(!source.contains("view.open(module, \"Preferences\""));
    assert!(source.contains("package dev.xrack.testing"));
    assert!(source.contains("restoring, XRackUI.hostInterface)"));
    assert!(source.contains("private val hostInterface = buildString"));
    assert!(source.contains("public fun getCount(): kotlin.Long"));
    assert!(!source.contains("fun setCount("));
    assert!(source.contains("getGutter(): dev.xrack.platform.XRackLength"));
    assert!(source.contains("getHighlight(): dev.xrack.platform.XRackColor"));
    assert!(source.contains("public fun setRows(value: kotlin.collections.List<XRackUI.Entry>)"));
    assert!(source.contains("fun connectAimed(") && source.contains("fun invokeAim("));
    assert!(!source.contains("fun onAim(") && !source.contains("fun invokeAimed("));
    assert!(source.contains("public data class Ready(public val value0: XRackUI.Entry)"));
    assert!(
        source.contains("modelRows(): dev.xrack.platform.XRackMutableRecordModel<XRackUI.Entry>")
    );
    assert!(source.contains(
        "modelVisibleRows(): dev.xrack.platform.XRackReadOnlyRecordModel<XRackUI.Entry>"
    ));
    assert!(!output.join("XRackUI.swift").exists());

    let invalid = MobileBindings::Kotlin("not.a-valid.package".into());
    let result =
        pack_runtime_bundle_with_bindings(&entry, None, &output, None, None, Some(&invalid));
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("invalid Kotlin package name")
    );
    assert_eq!(fs::read_to_string(output.join("XRackUI.kt"))?, source);
    Ok(())
}

#[test]
fn window_application_state_is_typed_and_read_only() {
    let source = r#"
        export component LifecyclePage inherits Window {
            out property <ApplicationState> current <- root.application-state;
            out property <int> changes: 0;
            application-state-changed(state) => {
                if state == ApplicationState.active { root.changes += 1; }
            }
        }
    "#;
    let compilation = compile(source, "lifecycle.xr").unwrap();
    assert!(compilation.mlir.contains("xr.window_application_state"));
    assert!(compilation.mlir.contains("!xr.applicationstate"));
    let invalid = source.replace(
        "application-state-changed(state)",
        "application-state-changed()",
    );
    assert!(compile(&invalid, "lifecycle.xr").is_err());
    let readonly = "export component LifecyclePage inherits Window { application-state: ApplicationState.active; }";
    assert!(compile(readonly, "lifecycle.xr").is_err());

    let legacy = r#"export component OldPage inherits Window {
        in property <string> application-state: "old";
        out property <string> state <- root.application-state;
    }"#;
    let old = compile(legacy, "legacy-lifecycle.xr").unwrap();
    assert!(!old.mlir.contains("xr.window_application_state"));
}

#[test]
fn secondary_windows_require_a_window_component_and_typed_visibility() {
    let source = r#"
        component Content inherits Window { title <- "Inspector"; }
        component Panel inherits Rectangle {}
        export component App inherits Window {
            in-out property <bool> inspecting: false;
            inspector := SecondaryWindow { visible <-> root.inspecting; Content {} }
            open := Button { clicked => { inspector.show(); } }
        }
    "#;
    let compiled = compile(source, "secondary.xr").unwrap();
    assert!(compiled.mlir.contains("xr.secondary_window_command"));
    assert!(compiled.rust.to_string().contains("SecondaryWindowSlot"));
    let raw = lower(source, "secondary.xr");
    let wrong_root = raw.replace("component = @Content", "component = @Panel");
    assert!(
        mlir::process(&wrong_root)
            .unwrap_err()
            .contains("SecondaryWindow requires a component rooted in Window")
    );
    let wrong_command = raw.replace("command = \"show\"", "command = \"raise\"");
    assert!(
        mlir::process(&wrong_command)
            .unwrap_err()
            .contains("requires show, hide, or close")
    );
    assert!(compile(&source.replace("Content {}", "Panel {}"), "secondary.xr").is_err());
    assert!(
        compile(
            &source.replace("Content {}", "Content { width: 200px; }"),
            "secondary.xr"
        )
        .is_err()
    );
}

#[test]
fn window_palette_is_typed_in_xr_and_mlir() {
    let source = r#"
        export component App inherits Window {
            in-out property <ColorScheme> scheme: ColorScheme.light;
            color-scheme <- root.scheme;
            accent-color <- #c36728;
            Button { text <- "Preview"; }
        }
    "#;
    let output = compile(source, "theme.xr").unwrap();
    assert!(output.mlir.contains("!xr.colorscheme"));
    assert!(output.rust.to_string().contains("ColorScheme :: Light"));
    let raw = lower(source, "theme.xr");
    let bad_binding = raw.replace("name = \"accent-color\"", "name = \"color-scheme\"");
    assert!(
        mlir::process(&bad_binding)
            .unwrap_err()
            .contains("incorrect window palette property or type")
    );
    let bad_variant = raw.replace("value = \"light\"", "value = \"sepia\"");
    assert!(mlir::process(&bad_variant).is_err());
    let bad_owner = source.replace(
        "Button { text <- \"Preview\"; }",
        "Button { color-scheme: dark; }",
    );
    assert!(compile(&bad_owner, "theme.xr").is_err());
}

#[test]
fn component_instances_resolve_and_verify_typed_property_references() {
    let source = r#"
        export component App inherits Window {
            out property <int> result <- child.result;
            child := Child { input <- 3; max-width <- 140px; }
        }
        component Child inherits Rectangle {
            in property <int> input;
            out property <int> result <- local.value + input;
            local := Text { property <int> value <- root.input + 2; text <- "" + self.value; }
        }
    "#;
    let compilation = compile(source, "instances.xr").unwrap();
    assert!(compilation.mlir.contains("\"xr.instance\""));
    assert!(compilation.mlir.contains("\"xr.layout_bind\""));
    assert!(compilation.mlir.contains("component = @Child"));
    assert!(compilation.mlir.contains("owner = \"child\""));
    assert!(compilation.mlir.contains("owner = \"local\""));
    let parsed = mlir::process(&compilation.mlir).unwrap();
    assert_eq!(
        xrack_compiler::codegen::generate(&parsed)
            .unwrap()
            .to_string(),
        compilation.rust.to_string(),
    );
    for (from, to, expected) in [
        (
            "component = @Child",
            "component = @Missing",
            "unknown component",
        ),
        (
            "owner = \"child\"",
            "owner = \"missing\"",
            "unknown property owner",
        ),
        (
            "value = \"result\"",
            "value = \"missing\"",
            "unknown property",
        ),
        (
            "name = \"max-width\"",
            "name = \"bogus-width\"",
            "unknown instance layout property",
        ),
    ] {
        let err = mlir::process(&compilation.mlir.replace(from, to)).unwrap_err();
        assert!(err.contains(expected), "{err}");
    }
    let private = source.replace(
        "out property <int> result <- local",
        "private property <int> result: local",
    );
    assert!(analyze(&private).unwrap_err().contains("private"));
    let read_only = source.replace("input <- 3", "result: 3");
    assert!(analyze(&read_only).unwrap_err().contains("read-only"));
}

#[test]
fn rejects_recursive_instances_and_cross_instance_binding_cycles() {
    let recursive =
        "component A inherits Rectangle { B {} } component B inherits Rectangle { A {} }";
    assert!(
        analyze(recursive)
            .unwrap_err()
            .contains("cyclic component instantiation")
    );

    let cycle = r#"
        component App inherits Window {
            property <int> feedback <- child.result;
            child := Child { input <- root.feedback; }
        }
        component Child inherits Rectangle {
            in property <int> input;
            out property <int> result <- input;
        }
    "#;
    assert!(
        analyze(cycle)
            .unwrap_err()
            .contains("cyclic property binding")
    );
}

#[test]
fn component_links_verify_writable_matching_endpoints_and_alias_cycles() {
    let source = r#"
        component App inherits Window {
            in-out property <string> shared: "host";
            left := Editor { draft <-> root.shared; }
            right := Editor { draft <-> left.draft; }
        }
        component Editor inherits Rectangle {
            in-out property <string> draft: "child";
        }
    "#;
    let compiled = compile(source, "links.xr").unwrap();
    assert_eq!(compiled.mlir.matches("\"xr.instance_link\"").count(), 2);
    assert!(
        compiled
            .rust
            .to_string()
            .contains("InputProperty :: linked")
    );
    let raw = lower(source, "links.xr");
    let cycle = source.replace("draft <-> root.shared", "draft <-> right.draft");
    assert!(
        analyze(&cycle)
            .unwrap_err()
            .contains("cyclic property binding")
    );
    let invalid = raw.replace(
        "owner = \"root\", value = \"shared\"",
        "owner = \"right\", value = \"draft\"",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("cyclic instance property link")
    );
    let invalid = raw.replace(
        "name = \"draft\", visibility = \"in-out\"",
        "name = \"draft\", visibility = \"in\"",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("requires an in-out component property")
    );
    let read_only = source.replace(
        "in-out property <string> shared",
        "in property <string> shared",
    );
    assert!(analyze(&read_only).unwrap_err().contains("read-only"));
    let mismatch = source.replace(
        "in-out property <string> shared: \"host\"",
        "property <int> shared: 1",
    );
    assert!(
        analyze(&mismatch)
            .unwrap_err()
            .contains("requires a writable string")
    );
}

#[test]
fn repeated_component_links_require_live_writable_models_and_typed_fields() {
    let source = r#"
        struct Task { title: string, rank: int }
        component App inherits Window {
            in-out property <[Task]> tasks;
            ListView {
                for row[index] in root.tasks : Editor { draft <-> row.title; }
            }
        }
        component Editor inherits Rectangle {
            in-out property <string> draft;
        }
    "#;
    let compiled = compile(source, "row-links.xr").unwrap();
    assert!(compiled.mlir.contains("\"xr.instance_link\""));
    for (from, to, expected) in [
        ("row.title", "index", "only the repeated item"),
        ("row.title", "row.rank", "requires a writable string"),
        (
            "in-out property <[Task]> tasks",
            "in property <[Task]> tasks",
            "read-only",
        ),
    ] {
        assert!(
            analyze(&source.replace(from, to))
                .unwrap_err()
                .contains(expected)
        );
    }
    let raw = lower(source, "row-links.xr");
    let invalid = raw.replace(
        "name = \"tasks\", visibility = \"in-out\"",
        "name = \"tasks\", visibility = \"in\"",
    );
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("cannot write read-only property")
    );
}

#[test]
fn callback_aliases_and_instance_handlers_share_a_verified_signature() {
    let source = r#"export component App inherits Window {
        property <int> bias: 3;
        out property <int> result <- root.compute(4);
        pure callback compute <-> worker.score;
        worker := Worker { score(input) => { input + root.bias } }
    }
    component Worker inherits Rectangle {
        pure callback score <-> body.evaluate;
        body := Rectangle {
            pure callback evaluate(int) -> int;
            evaluate(input) => { input * 2 }
        }
    }"#;
    let compiled = compile(source, "callback-aliases.xr").unwrap();
    assert!(compiled.mlir.contains("alias_owner = \"worker\""));
    assert_eq!(compiled.mlir.matches("\"xr.callback\"").count(), 4);
    for (from, to, expected) in [
        ("score(input)", "score()", "expects 1 parameters"),
        (
            "input + root.bias",
            "root.bias = input; input",
            "assignment is not allowed",
        ),
        ("input + root.bias", "\"wrong\"", "type mismatch"),
    ] {
        let error = analyze(&source.replace(from, to)).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "callback-aliases.xr");
    let bad = raw.replace("alias_name = \"score\"", "alias_name = \"missing\"");
    assert!(
        mlir::process(&bad)
            .unwrap_err()
            .contains("unknown callback target")
    );
    assert!(
        analyze(
            r#"component App inherits Window {
        callback left <-> root.right;
        callback right <-> root.left;
    }"#
        )
        .unwrap_err()
        .contains("cyclic callback alias")
    );
    assert!(
        analyze(
            r#"component App inherits Window {
        pure callback exposed <-> button.clicked;
        button := Button {}
    }"#
        )
        .unwrap_err()
        .contains("pure alias requires a pure callback")
    );
}

#[test]
fn multiple_components_forward_references_and_float_promotion() {
    let m = analyze("component A inherits Rectangle { property <int> derived <- seed * 2; property <int> seed: 4; } export component B inherits Window { property <float> scale: 1; }").unwrap();
    assert_eq!(m.components.len(), 2);
    assert_eq!(m.components[1].properties[0].init.op, "cast");
}

#[test]
fn native_frontend_and_mlir_are_safe_to_call_from_multiple_threads() {
    let threads: Vec<_> = (0..8)
        .map(|_| {
            std::thread::spawn(|| {
                compile(
                    "export component A inherits Window { title <- \"ok\"; }",
                    "thread.xr",
                )
                .unwrap();
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
}

#[test]
fn layout_direction_is_typed_on_windows_and_component_instances() {
    let source = r#"
        component Pair inherits HorizontalLayout { Text { text <- "item"; } }
        export component App inherits Window {
            in property <LayoutDirection> direction: right-to-left;
            layout-direction <- root.direction;
            Pair { layout-direction <- left-to-right; }
        }
    "#;
    let compiled = compile(source, "layout_direction.xr").unwrap();
    assert!(compiled.mlir.contains("!xr.layoutdirection"));
    assert!(compiled.mlir.contains("\"xr.layout_bind\""));
    assert!(
        compile(
            &source.replace("layout-direction <- root.direction", "layout-direction: 3"),
            "layout_direction.xr"
        )
        .is_err()
    );
    let raw = compiled
        .mlir
        .replace("value = \"right-to-left\"", "value = \"sideways\"");
    assert_ne!(compiled.mlir, raw);
    assert!(mlir::Module::parse(&raw).is_err());
}

#[test]
fn xr_first_native_adapters_only_expose_public_writes() {
    let source = r#"export component TestMeter inherits CustomItem {
        implementation: "test.meter";
        in property <int> goal;
        in-out property <bool> show-characters;
        signal unit-changed(show: bool, count: int);
    }"#;
    let compiled = xrack_compiler::prepare_preview(source, "meter.xr", Default::default()).unwrap();
    let api = xrack_compiler::codegen::generate_item_api(&compiled.module)
        .unwrap()
        .to_string();
    for name in [
        "TestMeterApi",
        "get_goal",
        "set_show_characters",
        "emit_unit_changed",
    ] {
        assert!(api.contains(name), "{api}");
    }
    assert!(!api.contains("set_goal"), "{api}");
}

#[test]
fn repeated_slot_links_require_writable_caller_storage() {
    let source = r#"
        struct SlotLinkRow { selected: bool }
        component Tile inherits Rectangle {}
        export component App inherits Window {
            private property <[SlotLinkRow]> rows: [SlotLinkRow { selected: false }];
            palette := Rectangle { in-out property <bool> selected: false; }
            list := ListView {
                for row in root.rows: Tile {
                    CheckBox { checked <-> palette.selected; }
                    CheckBox { checked <-> row.selected; }
                }
            }
        }"#;
    let compiled = compile(source, "repeated-slot-links.xr").unwrap();
    assert_eq!(compiled.mlir.matches("\"xr.instance_link\"").count(), 2);

    let read_only_property = source.replace(
        "in-out property <bool> selected: false",
        "out property <bool> selected <- false",
    );
    let error = compile(&read_only_property, "repeated-slot-links.xr")
        .err()
        .unwrap()
        .to_string();
    assert!(
        error.contains("palette.selected") && error.contains("read-only"),
        "{error}"
    );

    let read_only_model = source.replace(
        "private property <[SlotLinkRow]>",
        "in property <[SlotLinkRow]>",
    );
    let error = compile(&read_only_model, "repeated-slot-links.xr")
        .err()
        .unwrap()
        .to_string();
    assert!(
        error.contains("root.rows") && error.contains("read-only"),
        "{error}"
    );
}

#[test]
fn loader3d_checks_declared_candidates_and_nonvisual_interface() {
    let source = r#"
        component Prefab inherits Rectangle { out property <scenemodel3d> scene; }
        export component App inherits Window {
            room := Loader3D { Prefab {} loaded => {} }
            SceneView3D { model <- room.scene-model; }
        }
    "#;
    let output = compile(source, "loader3d.xr").expect("valid Loader3D source");
    assert!(output.mlir.contains("#xr.item_kind<Loader3D>"));
    assert!(output.mlir.contains("xr.loader_3d_scene"));
    for (invalid, expected) in [
        (
            source.replace(
                "out property <scenemodel3d>",
                "private property <scenemodel3d>",
            ),
            "candidates must expose a public scenemodel3d",
        ),
        (
            source.replace("Prefab {} loaded", "width: 10px; Prefab {} loaded"),
            "accepts loading and placement properties",
        ),
        (
            source
                .replace("room := Loader3D", "Loader3D")
                .replace("model <- room.scene-model;", ""),
            "requires a named, statically declared instance",
        ),
    ] {
        let error = compile(&invalid, "loader3d.xr")
            .err()
            .expect("invalid Loader3D source");
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn loader3d_item_checks_the_declared_candidate_contract() {
    let source = r#"
        component Room inherits Rectangle { out property <scenemodel3d> scene; }
        component Floor inherits Rectangle { out property <scenemodel3d> scene; }
        export component Demo inherits Window {
            active-room := Loader3D { room := Room {} floor := Floor {} }
            out property <RoomHandle> current <- active-room.item("Room");
        }
    "#;
    let output = compile(source, "loader-item.xr").expect("typed Loader3D candidate");
    assert!(output.mlir.contains("item:Room"));
    for (before, after, expected) in [
        (
            r#"item("Room")"#,
            "item()",
            "requires a component type when candidate types differ",
        ),
        (
            r#"item("Room")"#,
            r#"item("Demo")"#,
            "does not declare a `Demo` candidate",
        ),
        (
            r#"room := Room {} floor := Floor {}"#,
            r#"source-url: "room.xr";"#,
            "does not declare a `Room` candidate",
        ),
    ] {
        let diagnostic = compile(&source.replace(before, after), "loader-item.xr")
            .err()
            .expect("invalid Loader3D access");
        assert!(diagnostic.contains(expected), "{diagnostic}");
    }
}

#[test]
fn loader3d_keeps_static_grid_and_paint_order_plans() {
    let output = compile(
        r#"
            component Prefab inherits Rectangle { out property <scenemodel3d> scene; }
            export component Ordered inherits Window {
                Rectangle { z: 2; }
                content := Loader3D { Prefab {} }
                Rectangle { z: 1; }
            }
            export component Cells inherits Window {
                GridLayout {
                    Rectangle {}
                    content := Loader3D { Prefab {} }
                    Rectangle {}
                }
            }
        "#,
        "loader3d-layout-plans.xr",
    )
    .expect("Loader3D preserves static layout plans");
    assert!(output.mlir.contains("xr.static_grid = \"true\""));
    assert!(output.mlir.contains("xr.static_z_order = array<i64: 1, 0>"));
}

#[test]
fn large_visual_state_is_boxed_without_adding_an_allocation_to_small_components() {
    use std::fmt::Write;
    let generate = |rows: usize| {
        let mut source =
            String::from("export component Wide inherits Window { in property <int> shift;\n");
        for row in 0..rows {
            let i = row * 4;
            writeln!(source,"Rectangle {{ x <- (root.shift+{})*1px; y <- (root.shift+{})*1px; width <- (root.shift+{})*1px; height <- (root.shift+{})*1px; }}",i,i+1,i+2,i+3).unwrap();
        }
        source.push('}');
        compile(&source, "wide.xr")
            .unwrap()
            .rust
            .to_string()
            .split_whitespace()
            .collect::<String>()
    };
    let small = generate(1);
    assert!(small.contains("__visuals:__Visuals_Wide,"));
    assert!(!small.contains("__VisualBlock_Wide_"));
    let large = generate(180);
    assert!(large.contains("__visuals:::std::boxed::Box<__Visuals_Wide>,"));
    assert!(large.contains("__cache_0:::std::boxed::Box<__VisualBlock_Wide_0>"));
    assert!(large.contains("__visuals.__cache_0.__visual_127.get("));
    assert!(large.contains("__visuals.__cache_1.__visual_128.get("));
    assert!(large.contains("__visuals.__cache_5.__visual_719.get("));
}

#[test]
fn wide_aot_components_construct_child_inputs_in_independent_calls() {
    use std::fmt::Write;
    let emit = |count: usize| {
        let mut text = String::from(
            "component Child inherits Rectangle { in property <int> value; width <- root.value*1px; }\nexport component Many inherits Window { in property <int> offset;\n",
        );
        for index in 0..count {
            writeln!(
                text,
                "item{index} := Child {{ value <- root.offset+{index}; }}"
            )
            .unwrap();
        }
        text.push('}');
        compile(&text, "many.xr")
            .unwrap()
            .rust
            .to_string()
            .split_whitespace()
            .collect::<String>()
    };
    assert!(!emit(1).contains("fn__xr_build_child"));
    let generated = emit(40);
    assert_eq!(generated.matches("Self::__xr_build_child(").count(), 40);
}
