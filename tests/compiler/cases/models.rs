use crate::*;

#[test]
fn capture_models_require_a_typed_filter_on_the_capture_and_subpass() {
    let source = r#"
        struct ModelFilter { include: [string], exclude: [string], scale: float, recursive: bool }
        struct Stage { models: ModelFilter }
        struct Feed { name: string, subpasses: [Stage], models: ModelFilter }
        export component Demo inherits Window {
            in property <[Feed]> feeds;
            SceneView3D { scene-captures <- root.feeds; }
        }
    "#;
    compile(source, "capture-model-selection.xr").expect("valid capture model filter");
    for (before, after, field) in [
        ("models: ModelFilter }", "models: float }", "models"),
        ("exclude: [string]", "exclude: [int]", "exclude"),
        ("recursive: bool", "recursive: int", "recursive"),
        ("scale: float", "scale: bool", "scale"),
    ] {
        let error = compile(&source.replace(before, after), "capture-model-selection.xr")
            .err()
            .expect("invalid capture model filter");
        assert!(error.contains(field), "{error}");
    }
    let raw = lower(source, "capture-model-selection.xr");
    let invalid = raw.replacen(
        r"\22name\22:\22recursive\22,\22ty\22:\22bool\22",
        r"\22name\22:\22recursive\22,\22ty\22:\22int\22",
        1,
    );
    assert_ne!(invalid, raw);
    assert!(
        mlir::Module::parse(&invalid)
            .unwrap_err()
            .contains("capture models")
    );
}

#[test]
fn viewport_model_selection_requires_a_record_and_typed_selectors() {
    let source = r#"
        struct Filter { include: [string], exclude: [string], recursive: bool }
        export component App inherits Window {
            in property <Filter> filter;
            SceneView3D { render-models <- root.filter; }
        }
    "#;
    compile(source, "viewport-model-selection.xr").expect("valid viewport model selection");
    for (invalid, expected) in [
        (source.replace("root.filter;", "10;"), "requires a record"),
        (
            source.replace("exclude: [string]", "exclude: int"),
            "exclude",
        ),
        (
            source.replace("recursive: bool", "recursive: string"),
            "recursive",
        ),
    ] {
        let error = compile(&invalid, "viewport-model-selection.xr")
            .err()
            .expect("invalid viewport model selection");
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(source, "viewport-model-selection.xr");
    let invalid = raw.replacen(
        r"\22name\22:\22recursive\22,\22ty\22:\22bool\22",
        r"\22name\22:\22recursive\22,\22ty\22:\22int\22",
        1,
    );
    assert_ne!(invalid, raw);
    assert!(
        mlir::Module::parse(&invalid)
            .unwrap_err()
            .contains("render-models")
    );
}

#[test]
fn list_visibility_projects_record_models_for_lists_and_grids() {
    let source = r#"
        struct Flags { shown: bool }
        struct Entry { label: string, flags: Flags }
        component App inherits Window {
            in property <[Entry]> entries;
            ListView {
                row-visible-field <- "flags.shown";
                for entry in root.entries : Text { text <- entry.label; }
            }
            GridView {
                row-visible-field <- "flags.shown";
                for entry in root.entries : Text { text <- entry.label; }
            }
            StandardListView {
                row-visible-field <- "flags.shown";
                text-role <- "label";
                model <- root.entries;
            }
        }
    "#;
    let output = compile(source, "list-visible.xr").unwrap();
    assert_eq!(output.rust.to_string().matches(". visible_rows").count(), 3);
    let invalid = source.replace("flags.shown", "label");
    let error = compile(&invalid, "list-visible.xr").err().unwrap();
    assert!(error.contains("row-visible-field requires a bool field"));
    let raw = lower(source, "list-visible.xr").replace("flags.shown", "label");
    assert!(
        mlir::process(&raw)
            .unwrap_err()
            .contains("row-visible-field requires a bool field")
    );
}

#[test]
fn scene_particle_model_fields_are_verified_and_passed_to_codegen() {
    let source = r#"struct Emitter {
        position: point3d, size: float, color: color, lifetime: float,
        particle-model: string, particle-model-scene: scenemodel3d, max-particles: int,
    }
    component Demo inherits Window {
        in property <[Emitter]> emitters;
        SceneView3D { particle-emitters: root.emitters; }
    }"#;
    let compiled = compile(source, "particle-scene.xr").unwrap();
    let rust = compiled.rust.to_string();
    assert!(rust.contains("particle_model_scene"));
    assert!(rust.contains("max_particles : emitter . max_particles"));
    let invalid = source.replace(
        "particle-model-scene: scenemodel3d",
        "particle-model-scene: string",
    );
    assert!(
        analyze(&invalid)
            .unwrap_err()
            .contains("particle-model-scene")
    );
    let invalid = source.replace("max-particles: int", "max-particles: float");
    assert!(analyze(&invalid).unwrap_err().contains("max-particles"));
    let raw = lower(source, "particle-scene.xr");
    let invalid_budget = raw.replace(
        r#"\22max-particles\22,\22ty\22:\22int\22"#,
        r#"\22max-particles\22,\22ty\22:\22float\22"#,
    );
    assert_ne!(raw, invalid_budget);
    assert!(
        mlir::process(&invalid_budget)
            .unwrap_err()
            .contains("max-particles")
    );
    let invalid = raw.replace(
        r#"\22particle-model-scene\22,\22ty\22:\22scenemodel3d\22"#,
        r#"\22particle-model-scene\22,\22ty\22:\22string\22"#,
    );
    assert_ne!(raw, invalid);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("particle-model-scene")
    );
}

#[test]
fn particle_instance_model_bindings_verify_the_model_and_emitter_types() {
    let source = r#"struct Emitter {
        position: point3d, size: float, color: color, lifetime: float, particle-instances-only: bool,
    }
    struct Link { emitter: string, model: scenemodel3d }
    component Demo inherits Window {
        in property <[Emitter]> emitters;
        in property <[Link]> links;
        SceneView3D { particle-emitters: root.emitters; particle-instance-models: root.links; }
    }"#;
    let generated = compile(source, "instance-models.xr")
        .unwrap()
        .rust
        .to_string();
    assert!(generated.contains("particle_instance_models"));
    assert!(generated.contains("particle_instances_only"));
    for invalid in [
        source.replace("emitter: string", "emitter: int"),
        source.replace("model: scenemodel3d", "model: string"),
    ] {
        assert!(
            analyze(&invalid)
                .unwrap_err()
                .contains("particle instance models")
        );
    }
    let raw = lower(source, "instance-models.xr");
    let invalid = raw.replace(
        r#"\22model\22,\22ty\22:\22scenemodel3d\22"#,
        r#"\22model\22,\22ty\22:\22string\22"#,
    );
    assert_ne!(raw, invalid);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("particle instance models")
    );
}

#[test]
fn mesh_catalog_uses_typed_results_and_fresh_model_snapshots() {
    let source = r##"component Demo inherits Window {
        in property <meshasset3d> loaded;
        out property <[string]> slots: Scene3D.mesh-material-slots(root.loaded);
        out property <[string]> variants: Scene3D.mesh-material-variants(root.loaded);
        out property <[string]> same-query: Scene3D.mesh-material-variants(root.loaded);
        out property <[string]> clips: Scene3D.mesh-animation-clips(root.loaded);
        out property <float> duration: Scene3D.mesh-animation-duration(root.loaded, "#0");
    }"##;
    let compiled = compile(source, "asset-catalog.xr").unwrap();
    assert_eq!(
        compiled
            .mlir
            .matches("\"mesh-material-variants-3d\"")
            .count(),
        2
    );
    assert!(compiled.mlir.lines().any(|line| {
        line.contains("mesh-animation-duration-3d") && line.contains("-> !xr.float")
    }));
    assert!(analyze(&source.replace("root.loaded, \"#0\"", "root.loaded, true")).is_err());
    let raw = lower(source, "asset-catalog.xr");
    let invalid = raw.replace(
        "value = \"mesh-animation-duration-3d\"",
        "value = \"mesh-material-slots-3d\"",
    );
    assert_ne!(raw, invalid);
    assert!(mlir::process(&invalid).is_err());
}

#[test]
fn scene_render_stats_read_and_field_types_survive_optimization() {
    let source = r#"component Demo inherits Window {
        in property <int> ticket: 1;
        view := SceneView3D { render-stats-revision: root.ticket; particle-budget <- root.ticket; }
        out property <renderstats3d> stats: view.render-stats();
        out property <int> draws: root.stats.particle-submitted;
        out property <string> work-name: root.stats.work;
        Text { text: root.stats.work; }
    }"#;
    let compiled = compile(source, "render-stats.xr").unwrap();
    assert!(compiled.mlir.lines().any(|line| {
        line.contains("xr.scene_view_query") && line.contains("-> !xr.renderstats3d")
    }));
    assert!(compiled.mlir.lines().any(|line| {
        line.contains("xr.render_stats3d_field") && line.contains("-> !xr.string")
    }));
    assert!(compiled.mlir.lines().any(|line| {
        line.contains("particle-budget") && line.contains("xr.update_effect = \"paint\"")
    }));
    assert!(compiled.rust.to_string().contains("with_render_stats"));
    let invalid = source.replace("particle-budget <- root.ticket", "particle-budget <- true");
    assert!(analyze(&invalid).is_err());
    let raw = lower(source, "render-stats.xr");
    let invalid = raw.replace("value = \"particle-submitted\"", "value = \"valid\"");
    assert_ne!(raw, invalid);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("invalid render statistics field")
    );
}

#[test]
fn nested_record_fields_are_typed_and_layouts_must_be_acyclic() {
    let source = r#"
        struct Entry { details: Details }
        struct Details { label: string, units: int }
        component App inherits Window {
            in property <[Entry]> rows: [Entry { details: Details { label: "one", units: 1 } }];
            StandardListView { model <- root.rows; text-role <- "details.label"; }
        }
    "#;
    let compiled = compile(source, "nested.xr").unwrap();
    assert!(compiled.rust.to_string().contains("details . label"));
    for (invalid, expected) in [
        (
            source.replace("details: Details", "details: Missing"),
            "unknown record type `Missing`",
        ),
        (
            source.replace("label: string, units: int", "owner: Entry"),
            "cyclic record layout",
        ),
        (
            source.replace("details.label", "details.units"),
            "requires a string field",
        ),
        (
            source.replace("details.label", "details.label."),
            "requires a string field",
        ),
    ] {
        let error = compile(&invalid, "nested.xr").err().unwrap();
        assert!(error.contains(expected), "{error}");
    }

    let raw = lower(source, "nested.xr");
    for (old, new, expected) in [
        (
            r#"\22ty\22:\22Details\22"#,
            r#"\22ty\22:\22Missing\22"#,
            "unknown record type Missing",
        ),
        (
            r#"\22ty\22:\22Details\22"#,
            r#"\22ty\22:\22Entry\22"#,
            "cyclic record layout",
        ),
        ("details.label", "details.label.", "requires a string field"),
    ] {
        assert!(raw.contains(old), "{raw}");
        let error = mlir::process(&raw.replacen(old, new, 1)).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn standard_buttons_use_a_verified_enum_and_button_box() {
    let source = r#"
        export component App inherits Window {
            in property <StandardButtonKind> primary-kind: save-all;
            out property <int> applies: 0;
            dialog := Dialog {
                open <- true;
                applied() => { root.applies += 1; }
                discarded() => { root.applies = 0; }
                DialogButtonBox {
                    StandardButton { kind <- root.primary-kind; primary <- true; }
                    StandardButton { kind <- discard; }
                    DialogButton { role <- reject; }
                }
            }
        }
    "#;
    let result = compile(source, "buttons.xr").unwrap();
    assert!(result.mlir.contains("!xr.standardbuttonkind"));
    assert!(
        result
            .mlir
            .contains("kind = #xr.item_kind<DialogButtonBox>")
    );
    assert!(
        result
            .rust
            .to_string()
            .contains("StandardButtonKind :: SaveAll")
    );
    let raw = lower(source, "buttons.xr");
    let error =
        mlir::process(&raw.replace("value = \"discard\"", "value = \"unknown\"")).unwrap_err();
    assert!(
        error.contains("literal spelling does not match result type")
            && error.contains("standardbuttonkind"),
        "{error}"
    );
    assert!(
        mlir::process(&raw.replace(
            "kind = #xr.item_kind<DialogButton>",
            "kind = #xr.item_kind<Rectangle>"
        ))
        .unwrap_err()
        .contains("requires direct button children")
    );
    assert!(
        compile(
            &source.replace("StandardButton { kind <- discard; }", "Text {}"),
            "buttons.xr"
        )
        .err()
        .unwrap()
        .contains("requires direct button children")
    );
}

#[test]
fn model_edits_verify_the_property_row_type_and_callback_effects() {
    let source = r#"
        export component App inherits Window {
            in-out property <[int]> rows: [1, 2];
            property <[int]> alias <-> root.rows;
            callback change();
            change() => { Model.append(root.alias, 3); }
        }
    "#;
    let compiled = compile(source, "model_edit.xr").unwrap();
    assert!(compiled.mlir.contains("xr.model_edit"));
    assert!(compiled.rust.to_string().contains("ModelEdit :: Append"));
    for (before, after, message) in [
        (
            "Model.append(root.alias, 3)",
            "Model.append([1, 2], 3)",
            "writable model property",
        ),
        (
            "Model.append(root.alias, 3)",
            r#"Model.append(root.alias, "wrong")"#,
            "expected int",
        ),
        (
            "Model.append(root.alias, 3)",
            "Model.append(root.alias)",
            "expects 2 arguments",
        ),
        ("callback change", "pure callback change", "pure callback"),
    ] {
        let error = compile(&source.replace(before, after), "model_edit.xr")
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains(message), "{error}");
    }

    let direct = source
        .replace("root.alias, 3", "root.rows, 3")
        .replace("property <[int]> alias <-> root.rows;", "");
    let raw = lower(&direct, "model_edit.xr");
    let bad_method = raw.replace(r#"method = "append""#, r#"method = "insert""#);
    assert!(
        mlir::process(&bad_method)
            .unwrap_err()
            .contains("argument types")
    );
    let readonly = raw.replace(r#"visibility = "in-out""#, r#"visibility = "in""#);
    assert!(mlir::process(&readonly).unwrap_err().contains("read-only"));
}

#[test]
fn tumbler_record_roles_and_selection_type_are_checked() {
    let source = r#"
        struct OptionRow { title: string, key: int }
        export component App inherits Window {
            in-out property <[OptionRow]> rows: [OptionRow { title: "One", key: 1 }];
            in-out property <int> selection: 1;
            out property <string> label <- choice.current-text;
            choice := Tumbler {
                model <- root.rows;
                text-role <- "title";
                value-role <- "key";
                current-value <-> root.selection;
                value-selected(value) => { root.selection = value; }
            }
        }
    "#;
    let compiled = compile(source, "tumbler_roles.xr").unwrap();
    assert!(compiled.mlir.contains("xr.combo_state_read"));
    assert!(compiled.rust.to_string().contains("populate_tumbler"));
    let indexed = source.replace(
        "current-value <-> root.selection;",
        "current-index: self.count - 1;",
    );
    compile(&indexed, "tumbler_roles.xr").unwrap();
    let raw = lower(source, "tumbler_roles.xr");
    let bad_role = raw.replace(r#"value = "\22key\22""#, r#"value = "\22title\22""#);
    assert!(
        mlir::process(&bad_role)
            .unwrap_err()
            .contains("Tumbler current-value requires string")
    );
    for (original, replacement, message) in [
        (
            r#"text-role <- "title";"#,
            r#"text-role: "key";"#,
            "requires a string field",
        ),
        (
            "current-value <-> root.selection;",
            r#"current-value: "wrong";"#,
            "int",
        ),
        (
            "current-value <-> root.selection;",
            "current-value <-> root.selection; current-index: 0;",
            "either current-index or current-value",
        ),
        (
            r#"text-role <- "title";"#,
            r#"text-role: "title"; current-text: "wrong";"#,
            "read-only",
        ),
    ] {
        let error = compile(&source.replace(original, replacement), "tumbler_roles.xr")
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains(message), "{error}");
    }
    let invalid = r#"export component App inherits Window {
        Tumbler { count <- 3; current-value <- "two"; }
    }"#;
    assert!(compile(invalid, "tumbler_roles.xr").is_err());
}

#[test]
fn standard_list_uses_a_verified_record_text_field() {
    let source = r#"
        export struct Entry { label: string, rank: int }
        export component App inherits Window {
            in property <[Entry]> records: [Entry { label: "one", rank: 1 }];
            in-out property <int> selected: -1;
            list := StandardListView {
                model <- root.records;
                text-role <- "label";
                current-index <-> root.selected;
                changed(index) => { root.selected = index; }
            }
        }
    "#;
    let result = compile(source, "standard-list.xr").unwrap();
    assert!(
        result
            .mlir
            .contains("kind = #xr.item_kind<StandardListView>")
    );
    assert!(result.rust.to_string().contains("standard_list_rows"));
    assert!(
        compile(
            &source.replace("text-role <- \"label\"", "text-role: \"rank\""),
            "standard-list.xr"
        )
        .err()
        .unwrap()
        .contains("string field named `rank`")
    );
    let raw = lower(source, "standard-list.xr");
    assert!(
        mlir::process(&raw.replace("name = \"text-role\"", "name = \"unknown-role\""))
            .unwrap_err()
            .contains("string field named text")
    );
    assert!(compile(
        "export component App inherits Window { StandardListView { model <- [\"one\", \"two\"]; } }",
        "strings.xr"
    ).is_ok());
}

#[test]
fn check_state_bindings_and_callbacks_use_the_typed_mlir_enum() {
    let source = r#"
        export component App inherits Window {
            in-out property <CheckState> selection: CheckState.partially-checked;
            out property <CheckState> last;
            item := CheckBox {
                check-state <-> root.selection;
                tristate <- true;
                check-state-changed(state) => { root.last = state; }
            }
        }
    "#;
    let result = compile(source, "checked.xr").unwrap();
    assert!(result.mlir.contains("!xr.checkstate"));
    assert!(result.mlir.contains("xr.control_link"));
    assert!(
        result
            .rust
            .to_string()
            .contains("CheckState :: PartiallyChecked")
    );
    let conflict = source.replace("tristate <- true;", "checked: false;");
    assert!(
        compile(&conflict, "checked.xr")
            .err()
            .unwrap()
            .contains("CheckBox accepts checked or check-state")
    );
    let raw = lower(source, "checked.xr");
    let wrong = raw.replace("value = \"partially-checked\"", "value = \"mixed\"");
    assert!(
        mlir::process(&wrong)
            .unwrap_err()
            .contains("literal spelling")
    );
}

#[test]
fn tumbler_verifies_the_model_source_and_index_link() {
    let source = r#"
        export component App inherits Window {
            in-out property <int> selected: 0;
            wheel := Tumbler {
                model <- ["one", "two"];
                current-index <-> root.selected;
                visible-item-count <- 5;
                changed(index) => { root.selected = index; }
            }
        }
    "#;
    let compilation = compile(source, "wheel.xr").unwrap();
    assert!(compilation.mlir.contains("xr.control_link"));
    assert!(compilation.rust.to_string().contains("TumblerItems :: new"));
    let invalid = source.replace("visible-item-count <- 5", "count: 5");
    assert!(
        compile(&invalid, "wheel.xr")
            .err()
            .unwrap()
            .contains("either model or count")
    );
    let raw = lower(source, "wheel.xr");
    assert!(
        mlir::process(&raw.replace("name = \"visible-item-count\"", "name = \"wrap\""))
            .unwrap_err()
            .contains("incorrect Tumbler property type")
    );
}

#[test]
fn input_purpose_has_a_typed_binding_and_a_verified_mlir_enum() {
    let source = r#"
        export component App inherits Window {
            in property <InputPurpose> account-purpose: InputPurpose.username;
            in property <InputPurpose> fallback;
            LineEdit { input-type <- email; input-purpose <- root.account-purpose; }
            TextInput { input-type <- password; input-purpose <- current-password; }
            LineEdit { input-type <- password; input-purpose <- new-password; }
            ComboBox { editable <- true; input-purpose <- one-time-code; }
            LineEdit { input-purpose <- root.fallback; }
            LineEdit { input-type <- email; input-purpose <- email; }
            LineEdit { input-type <- tel; input-purpose <- tel; }
            LineEdit { input-purpose <- name; }
            LineEdit { input-purpose <- given-name; }
            LineEdit { input-purpose <- middle-name; }
            LineEdit { input-purpose <- family-name; }
            LineEdit { input-purpose <- street-address; }
            LineEdit { input-purpose <- address-line1; }
            LineEdit { input-purpose <- address-line2; }
            LineEdit { input-purpose <- address-city; }
            LineEdit { input-purpose <- address-region; }
            LineEdit { input-purpose <- address-sublocality; }
            LineEdit { input-purpose <- postal-code; }
            ComboBox { editable <- true; input-purpose <- country-name; }
        }
    "#;
    let compilation = compile(source, "input-purpose.xr").unwrap();
    assert!(compilation.mlir.contains("!xr.inputpurpose"));
    for mode in [
        "Username",
        "CurrentPassword",
        "NewPassword",
        "OneTimeCode",
        "Auto",
        "Email",
        "Tel",
        "Name",
        "GivenName",
        "MiddleName",
        "FamilyName",
        "StreetAddress",
        "AddressLine1",
        "AddressLine2",
        "AddressCity",
        "AddressRegion",
        "AddressSublocality",
        "PostalCode",
        "CountryName",
    ] {
        assert!(
            compilation
                .rust
                .to_string()
                .contains(&format!("InputPurpose :: {mode}")),
            "{mode}"
        );
    }
    let invalid_property = source.replace("ComboBox { editable <- true;", "TextArea {");
    assert!(compile(&invalid_property, "input-purpose.xr").is_err());
    let wrong_type = source.replace(
        "input-purpose <- one-time-code",
        "input-purpose: ReturnKey.done",
    );
    assert!(compile(&wrong_type, "input-purpose.xr").is_err());
    let raw = lower(source, "input-purpose.xr");
    assert!(mlir::process(&raw.replace("\"username\"", "\"nickname\"")).is_err());
    let single_field = lower(
        "export component App inherits Window { LineEdit { input-purpose <- username; } }",
        "input-purpose.xr",
    );
    assert!(
        mlir::process(&single_field.replace(
            "kind = #xr.item_kind<LineEdit>",
            "kind = #xr.item_kind<TextArea>"
        ))
        .unwrap_err()
        .contains("input-purpose requires an InputPurpose")
    );
}

#[test]
fn search_field_checks_live_query_and_candidate_model_types() {
    let source = r#"
        export component App inherits Window {
            in-out property <string> query;
            in property <[string]> matches;
            in property <string> result-query;
            out property <string> requested;
            search := SearchField {
                text <-> root.query;
                live <- true;
                suggestions <- root.matches;
                suggestions-for <- root.result-query;
                search-triggered(query) => { root.requested = query; }
            }
        }
    "#;
    let compiled = compile(source, "search.xr").unwrap();
    assert!(compiled.mlir.contains("xr.control_link"));
    assert!(compiled.mlir.contains("search-triggered"));
    let raw = lower(source, "search.xr");
    assert!(
        mlir::process(&raw.replace("name = \"live\"", "name = \"suggestions\""))
            .unwrap_err()
            .contains("incorrect SearchField property type")
    );
    assert!(
        compile(&source.replace("live <- true", "live: 1"), "search.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
}

#[test]
fn record_fields_are_typed_through_mlir_and_rust_generation() {
    let source = r#"
        export struct Entry { name: string, count: int }
        export component App inherits Window {
            property <Entry> active: Entry { count: 2, name: "alpha" };
            in-out property <[Entry]> entries: [Entry { name: "beta", count: 3 }];
            pure callback label(Entry) -> string;
            label(value) => { value.name + value.count }
            title <- root.label(root.active);
            TableView {
                TableColumn { title <- "名称"; }
                for entry in root.entries : TableRow { TableCell { text <-> entry.name; } }
            }
        }
    "#;
    let ir = lower(source, "record.xr");
    assert!(ir.contains("\"xr.record_decl\""));
    assert!(ir.contains("\"xr.get_field\""));
    assert!(ir.contains("!xr.recordlist<\"Entry\">"));
    assert!(mlir::process(&ir).is_ok());
    let invalid = ir.replace("value = \"name\"", "value = \"missing\"");
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("unknown record field")
    );
    let invalid = source.replace("text <-> entry.name", "text <-> entry.count");
    assert!(
        compile(&invalid, "record.xr")
            .err()
            .unwrap()
            .contains("type mismatch")
    );
    let invalid = source.replace(
        "Entry { count: 2, name: \"alpha\" }",
        "Entry { name: \"alpha\" }",
    );
    assert!(
        compile(&invalid, "record.xr")
            .err()
            .unwrap()
            .contains("missing record field")
    );
    assert!(compile(source, "record.xr").is_ok());
}

#[test]
fn record_updates_check_the_base_and_all_explicit_fields() {
    let source = r#"
        struct Entry { name: string, count: int }
        struct Other { name: string, count: int }
        export component App inherits Window {
            property <Entry> active: Entry { name: "old", count: 2 };
            property <Other> other: Other { name: "other", count: 3 };
            callback edit();
            edit => { root.active = Entry { name: "new", ..root.active }; }
        }
    "#;
    let ir = lower(source, "record-update.xr");
    assert!(ir.contains("\"xr.update_record\""));
    assert!(mlir::process(&ir).is_ok());
    assert!(mlir::process(&ir.replace("fields = [\"name\"]", "fields = [\"count\"]")).is_err());
    for (value, diagnostic) in [
        ("Entry { name: \"new\", ..root.other }", "type mismatch"),
        ("Entry { name: 1, ..root.active }", "type mismatch"),
        (
            "Entry { unknown: 1, ..root.active }",
            "unknown record field",
        ),
        (
            "Entry { count: 0, count: 1, ..root.active }",
            "duplicate record field",
        ),
        ("Entry { name: \"new\" }", "missing record field"),
    ] {
        let source = source.replace("Entry { name: \"new\", ..root.active }", value);
        let error = compile(&source, "record-update.xr").err().unwrap();
        assert!(error.contains(diagnostic), "{value}: {error}");
    }
    let source = source.replace(
        "root.active = Entry { name: \"new\", ..root.active }",
        "root.active.name = \"new\"",
    );
    let error = compile(&source, "record-update.xr").err().unwrap();
    assert!(
        error.contains("unknown property `root.active.name`"),
        "{error}"
    );
}

#[test]
fn list_typeahead_roles_validate_against_record_fields() {
    let source = r#"
        struct Entry { id: int, alias: string }
        component App inherits Window {
            property <[Entry]> rows;
            property <string> field: "alias";
            GridView {
                typeahead-field <- "alias";
                typeahead-enabled <- true;
                for row in root.rows : Text { text <- row.alias; }
            }
        }
    "#;
    let compiled = compile(source, "typeahead.xr").unwrap();
    assert!(compiled.mlir.contains("name = \"typeahead-field\""));
    for (invalid, expected) in [
        ("\"id\"", "string field"),
        ("root.field", "constant string"),
    ] {
        let input = source.replace(
            "typeahead-field <- \"alias\"",
            &format!("typeahead-field: {invalid}"),
        );
        let error = compile(&input, "typeahead.xr").err().unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let raw = lower(
        &source.replace("typeahead-field <- \"alias\"", "row-key-field: \"id\""),
        "typeahead.xr",
    );
    let broken = raw.replace("name = \"row-key-field\"", "name = \"typeahead-field\"");
    assert_ne!(raw, broken);
    assert!(
        mlir::process(&broken)
            .unwrap_err()
            .contains("typeahead-field")
    );
}

#[test]
fn list_sections_require_a_constant_string_record_field() {
    let source = r#"
        struct Entry { id: int, title: string, group: string }
        component App inherits Window {
            property <[Entry]> records;
            property <string> dynamic: "group";
            StandardListView {
                model <- root.records;
                text-role <- "title";
                section-field <- "group";
                section-height <- 26px;
                sticky-section-headers <- true;
            }
            ListView {
                section-field <- "group";
                for row in root.records : Text { text <- row.title; }
            }
        }
    "#;
    let valid = compile(source, "section-list.xr").unwrap();
    assert!(valid.mlir.contains("name = \"section-field\""));
    for (bad, expected) in [
        ("section-field: \"id\"", "string field"),
        ("section-field: \"missing\"", "string field"),
        ("section-field: root.dynamic", "constant string"),
    ] {
        let broken = source.replace("section-field <- \"group\"", bad);
        let error = compile(&broken, "section-list.xr").err().unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let key_only = source.replace("section-field <- \"group\"", "row-key-field: \"id\"");
    let raw = lower(&key_only, "section-list.xr");
    let invalid = raw.replace("name = \"row-key-field\"", "name = \"section-field\"");
    assert_ne!(raw, invalid);
    assert!(
        mlir::process(&invalid)
            .unwrap_err()
            .contains("section-field")
    );
}

#[test]
fn exported_record_types_and_literals_resolve_through_import_aliases() {
    let directory = std::env::var_os("TEST_TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("xrack-record-import-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    std::fs::write(
        directory.join("types.xr"),
        "export struct Data { details: Details } export struct Details { label: string }",
    )
    .unwrap();
    let source = r#"import { Data as Row, Details as Info } from "types.xr";
        export component App inherits Window {
            in property <[Row]> rows: [Row { details: Info { label: "one" } }];
            property <Info> info: Info { label: "two" };
            out property <Info> copy <- Info { ..Info { ..root.info } };
            VerticalLayout { for item in root.rows : Text { text <- item.details.label; } }
        }
    "#;
    let filename = directory.join("app.xr");
    let result = compile(source, &filename.to_string_lossy());
    std::fs::write(
        directory.join("types.xr"),
        "export struct Data { details: Details }",
    )
    .unwrap();
    let missing = compile(
        r#"import { Data as Row } from "types.xr";
        struct Details { label: string }
        component App inherits Window { in property <[Row]> rows; }
    "#,
        &filename.to_string_lossy(),
    )
    .err()
    .unwrap();
    std::fs::remove_dir_all(directory).unwrap();
    let compiled = result.unwrap();
    assert!(compiled.mlir.matches("\"xr.get_field\"").count() >= 2);
    assert_eq!(compiled.mlir.matches("\"xr.update_record\"").count(), 2);
    assert!(
        missing.contains("types.xr:1:") && missing.contains("unknown record type `Details`"),
        "{missing}"
    );
}

#[test]
fn date_parsing_and_availability_lower_with_typed_fallback_and_models() {
    let source = r#"
        export component App inherits Window {
            in-out property <string> text: "2024-02-29";
            in property <Date> minimum: Date { year: 2024, month: 2, day: 5 };
            in property <Date> maximum: Date { year: 2024, month: 4, day: 15 };
            in-out property <[Date]> unavailable: [Date { year: 2024, month: 2, day: 29 }];
            out property <Date> parsed <- Dates.parse-iso(root.text, root.minimum);
            out property <bool> allowed <- Dates.is-selectable(root.parsed, root.minimum, root.maximum, [6, 7], root.unavailable);
        }
    "#;
    let output = compile(source, "date-text.xr").unwrap();
    for op in [
        "xr.date_parse_iso",
        "xr.date_is_selectable",
        "!xr.intlist",
        "!xr.datelist",
    ] {
        assert!(output.mlir.contains(op), "{op}");
    }
    assert!(
        compile(
            &source.replace("root.text, root.minimum", "false, root.minimum"),
            "date-text.xr"
        )
        .is_err()
    );
    assert!(
        compile(
            &source.replace("[6, 7], root.unavailable", "[6, 7], [6]"),
            "date-text.xr"
        )
        .is_err()
    );
}

#[test]
fn date_month_models_and_fixed_month_grids_have_typed_ir() {
    let source = r#"
        export component App inherits Window {
            in-out property <Date> start: Date { year: 2024, month: 2, day: 29 };
            in-out property <Date> end: Date { year: 2025, month: 3, day: 2 };
            out property <[Date]> months <- Dates.months(root.start, root.end);
            out property <int> last-index <- Dates.month-index(root.start, root.end, root.end);
            MonthGrid { fixed-month <- true; display-month <- root.start; }
        }
    "#;
    let output = compile(source, "date-months.xr").unwrap();
    for op in [
        "xr.date_months",
        "xr.date_month_index",
        "!xr.datelist",
        r#"name = "fixed-month""#,
    ] {
        assert!(output.mlir.contains(op), "{op}");
    }
    assert!(
        compile(
            &source.replace("root.start, root.end", "9, root.end"),
            "date-months.xr"
        )
        .is_err()
    );
    assert!(compile(&source.replace("MonthGrid", "Calendar"), "date-months.xr").is_err());
    let raw = lower(
        r#"export component App inherits Window { MonthGrid { week-start <- 1; } }"#,
        "date-months.xr",
    );
    let raw = raw.replace(r#"name = "week-start""#, r#"name = "fixed-month""#);
    assert!(
        mlir::process(&raw)
            .unwrap_err()
            .contains("fixed-month requires a boolean on MonthGrid")
    );
}

#[test]
fn list_selection_by_key_checks_model_field_and_control_mode() {
    let valid = r#"
        struct Record { id: int, text: string }
        export component App inherits Window {
            in-out property <int> selection: -1;
            in property <[Record]> records: [];
            StandardListView {
                current-key <-> root.selection;
                row-key-field <- "id";
                model <- root.records;
            }
        }
    "#;
    let compiled = compile(valid, "keyed_selection.xr").unwrap();
    assert!(compiled.mlir.contains("name = \"row-key-field\""));
    for invalid in [
        valid.replace("row-key-field <- \"id\";", ""),
        valid.replace("row-key-field <- \"id\";", "row-key-field: \"text\";"),
        valid.replace(
            "row-key-field <- \"id\";",
            "row-key-field: \"id\"; current-index: 0;",
        ),
    ] {
        assert!(
            compile(&invalid, "keyed_selection.xr").is_err(),
            "{invalid}"
        );
    }
}

#[test]
fn scene_effect_chain_validates_record_types_in_dsl_and_mlir() {
    let invalid = r#"
        struct Effect { shader: string, scale: length }
        export component App inherits Window {
            SceneView3D { scene-effects <- [Effect { shader: "", scale: 1px }]; }
        }
    "#;
    let error = compile(invalid, "effect-chain.xr")
        .err()
        .expect("invalid scale");
    assert!(
        error.contains("requires a float field named `scale`"),
        "{error}"
    );

    let raw = lower(
        r#"
        struct Fog { position: point3d, size: vector3d, density: float, color: color }
        export component App inherits Window {
            SceneView3D {
                fog-volumes <- [Fog { position: Point3D.new(0, 0, 0),
                    size: Vector3D.new(1, 1, 1), density: 0.4, color: #223344 }];
            }
        }
    "#,
        "effect-chain.xr",
    );
    let altered = raw.replace("name = \"fog-volumes\"", "name = \"scene-effects\"");
    assert_ne!(altered, raw);
    let error = mlir::process(&altered).expect_err("invalid shader field");
    assert!(
        error.contains("3D effect passes requires a string field named shader"),
        "{error}"
    );
}

#[test]
fn scene_effect_pass_requires_string_names_for_nested_buffer_records() {
    let source = r#"
        struct Input { name: int }
        struct Pass { shader: string, buffers: [Input] }
        export component App inherits Window {
            SceneView3D {
                scene-effects <- [Pass { shader: "", buffers: [Input { name: 4 }] }];
            }
        }
    "#;
    let error = compile(source, "named-buffer.xr")
        .err()
        .expect("invalid buffer reference");
    assert!(
        error.contains(
            "3D effect pass buffers requires a record list with a string field named `name`"
        ),
        "{error}"
    );
}

#[test]
fn material_shader_texture_inputs_require_valid_record_fields() {
    for (input_field, value, message) in [
        (
            "texture: int",
            "texture: 0",
            "string field named texture, item or capture",
        ),
        (
            "item: string, filter: int",
            "item: \"swatch\", filter: 0",
            "shader texture field `filter` requires string",
        ),
        (
            "item: string, capture: int",
            "item: \"swatch\", capture: 4",
            "shader texture field `capture` requires string",
        ),
    ] {
        let source = format!(
            r#"
            struct Input {{ {input_field} }}
            struct Style {{ shader-textures: [Input] }}
            struct Actor {{
                id: string, mesh: string, x: float, y: float, z: float,
                scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
                color: color, material: Style,
            }}
            export component App inherits Window {{
                SceneView3D {{
                    model: [Actor {{
                        id: "plate", mesh: "primitive:rectangle", x: 0, y: 0, z: 0,
                        scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0,
                        color: #fff, material: Style {{ shader-textures: [Input {{ {value} }}] }},
                    }}];
                }}
            }}
        "#
        );
        let error = compile(&source, "material-textures.xr")
            .err()
            .expect("invalid shader texture input");
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn named_scene_capture_records_are_typed_in_dsl_and_mlir() {
    let source = r#"
        struct Feed { name: string, camera: string, layers: int, scale: float, background: color }
        struct Input { capture: string }
        struct Pass { shader: string, buffers: [Input] }
        export component Demo inherits Window { SceneView3D {
            scene-captures <- [Feed { name: "detail", camera: "", layers: 2, scale: 0.5, background: #00000000 }];
            scene-effects <- [Pass { shader: "", buffers: [Input { capture: "detail" }] }];
        } }
    "#;
    let compiled = compile(source, "scene-capture.xr").unwrap();
    assert!(compiled.mlir.contains("scene-captures"));
    assert!(compiled.rust.to_string().contains("model_captures"));
    let wrong = source
        .replace("scale: float", "scale: bool")
        .replace("scale: 0.5", "scale: true");
    let error = compile(&wrong, "scene-capture.xr")
        .err()
        .expect("capture scale type");
    assert!(
        error.contains("requires a float field named `scale`"),
        "{error}"
    );
    let wrong = source
        .replace("capture: string", "capture: int")
        .replace(r#"capture: "detail""#, "capture: 4");
    let error = compile(&wrong, "scene-capture.xr")
        .err()
        .expect("capture input type");
    assert!(
        error.contains("effect pass buffers requires") && error.contains("`capture`"),
        "{error}"
    );

    let wrong = source
        .replace(
            "struct Input { capture: string }",
            "struct Input { capture: string, attachment: bool }",
        )
        .replace(
            r#"Input { capture: "detail" }"#,
            r#"Input { capture: "detail", attachment: true }"#,
        );
    let error = compile(&wrong, "scene-capture.xr")
        .err()
        .expect("capture attachment type");
    assert!(error.contains("effect pass buffers requires"), "{error}");

    let raw = lower(
        r#"
        struct Fog { position: point3d, size: vector3d, density: float, color: color }
        export component Demo inherits Window {
            SceneView3D {
                fog-volumes <- [Fog { position: Point3D.new(0, 0, 0),
                    size: Vector3D.new(1, 1, 1), density: 0.4, color: #223344 }];
            }
        }
        "#,
        "scene-capture.xr",
    );
    let invalid_mlir = raw.replace("name = \"fog-volumes\"", "name = \"scene-captures\"");
    assert_ne!(invalid_mlir, raw);
    let error = mlir::process(&invalid_mlir).expect_err("capture name type");
    assert!(
        error.contains("3D scene captures requires a string field named name"),
        "{error}"
    );
}

#[test]
fn capture_pipeline_state_enforces_field_types_in_source_and_mlir() {
    let source = r#"
        struct Pipeline { marker: int }
        struct Feed { name: string, pipeline-state: Pipeline }
        export component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "glass", pipeline-state: Pipeline { marker: 1 } }]; }
        }
    "#;
    let raw = lower(source, "capture-pipeline.xr");
    for field in [
        "depth-test",
        "depth-write",
        "cull-mode",
        "depth-compare",
        "blend-mode",
    ] {
        let invalid = source.replace("marker", field);
        let diagnostic = compile(&invalid, "capture-pipeline.xr")
            .err()
            .expect("invalid pipeline field");
        assert!(diagnostic.contains(field), "{diagnostic}");
        let invalid = raw.replace("marker", field);
        let diagnostic = mlir::process(&invalid).expect_err("verify pipeline state");
        assert!(diagnostic.contains(field), "{diagnostic}");
    }
}

#[test]
fn capture_target_blend_validates_the_record_in_source_and_mlir() {
    let source = r#"
        struct Blend { marker: float }
        struct Pipeline { target-blend: Blend, spare: int }
        struct Feed { name: string, pipeline-state: Pipeline }
        export component App inherits Window {
            SceneView3D { scene-captures <- [Feed { name: "overlay", pipeline-state: Pipeline {
                target-blend: Blend { marker: 0.5 }, spare: 0,
            } }]; }
        }
    "#;
    let raw = lower(source, "capture-blend.xr");
    for field in [
        "write-mask",
        "source-color",
        "alpha-operation",
        "constant",
        "blend-enabled",
    ] {
        let invalid = source.replace("marker", field);
        let diagnostic = compile(&invalid, "capture-blend.xr")
            .err()
            .expect("invalid target blend field");
        assert!(diagnostic.contains(field), "{diagnostic}");
        let invalid = raw.replace("marker", field);
        let diagnostic = mlir::process(&invalid).expect_err("verify target blend field");
        assert!(diagnostic.contains(field), "{diagnostic}");
    }
    let rename = |source: &str| {
        source
            .replace("target-blend", "former-blend")
            .replace("spare", "target-blend")
    };
    let diagnostic = compile(&rename(source), "capture-blend.xr")
        .err()
        .expect("target blend must be a record");
    assert!(diagnostic.contains("target-blend"), "{diagnostic}");
    let diagnostic = mlir::process(&rename(&raw)).expect_err("verify target blend record");
    assert!(diagnostic.contains("target-blend"), "{diagnostic}");
}

#[test]
fn model_bake_fields_are_typed_in_source_and_mlir() {
    let source = r#"
        struct Actor {
            id: string, mesh: string, x: float, y: float, z: float, scale-x: float, scale-y: float,
            scale-z: float, yaw: float, pitch: float, roll: float, color: color, marker: bool,
        }
        export component App inherits Window {
            SceneView3D {
                model <- [Actor {
                    id: "actor", mesh: "primitive:box", x: 0, y: 0, z: 0, scale-x: 1, scale-y: 1, scale-z: 1,
                    yaw: 0, pitch: 0, roll: 0, color: #ffffff, marker: true,
                }];
            }
        }
    "#;
    let raw = lower(source, "bake-model.xr");
    for field in ["bake-role", "lightmap-size", "lightmap-texels-per-unit"] {
        let diagnostic = compile(&source.replace("marker", field), "bake-model.xr")
            .err()
            .expect("model bake field type");
        assert!(diagnostic.contains(field), "{diagnostic}");
        let diagnostic =
            mlir::process(&raw.replace("marker", field)).expect_err("model bake field MLIR type");
        assert!(diagnostic.contains(field), "{diagnostic}");
    }
}

#[test]
fn spatial_traffic_checks_both_record_shapes_and_the_optional_budget_in_mlir() {
    let source = r#"
        struct Mark { position: point3d }
        struct Track { from-node: int, to-node: int, enabled: bool }
        export component Yard inherits Window {
            in property <[Mark]> points;
            in property <[Track]> links;
            out property <[int]> route <- Navigation3D.plan-traffic(root.points, root.links, [0], [1], 8, 0.5);
        }
    "#;
    for spacing in ["0.5", "0.5, 1000"] {
        let compiled = compile(&source.replace("0.5", spacing), "traffic.xr").unwrap();
        assert!(
            compiled
                .rust
                .to_string()
                .contains("plan_navigation_traffic")
        );
        assert!(compiled.mlir.contains("plan-navigation-traffic-3d"));
        let round_trip = mlir::Module::parse(&compiled.mlir).unwrap().to_mlir();
        for invalid in [
            round_trip.replace("from-node", "other-node"),
            round_trip.replace("position", "location"),
            round_trip.replace("plan-navigation-traffic-3d", "find-navigation-path-3d"),
        ] {
            assert!(mlir::Module::parse(&invalid).is_err(), "{invalid}");
        }
    }
    for invalid in [
        source.replace("0.5", "false"),
        source.replace("[0]", "0"),
        source.replace("enabled: bool", "enabled: string"),
        source.replace("position: point3d", "position: point2d"),
    ] {
        assert!(analyze(&invalid).is_err(), "{invalid}");
    }
}

#[test]
fn native_calls_use_checked_nominal_adapters_for_aliased_records() {
    let source = r#"
        struct HealthAlias { protection: float, max-health: int, health: int, max-shield: int, shield: int }
        export component Demo inherits Window {
            private property <HealthAlias> empty;
            public pure function spawn(value: int) -> HealthAlias {
                Native.spawn-health(value, 3, root.empty)
            }
        }
    "#;
    let rust = compile(source, "adapter.xr")
        .unwrap()
        .rust
        .to_string()
        .replace(' ', "");
    assert!(rust.contains("::native::game::spawn_health("));
    assert!(rust.contains("::world::GameHealthState"));
    assert!(!rust.contains("::world::bridge::evaluate"));
    assert!(compile(&source.replace("shield: int", "shield: bool"), "invalid.xr").is_err());
}
