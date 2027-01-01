use crate::*;

#[test]
fn named_counter_controls_produce_the_same_targets_in_both_modes() {
    use xrack_layout::{Interaction, Point, Size};

    let source = include_str!("../../../../examples/counter/counter.xr");
    let preview =
        xrack_compiler::prepare_preview(source, "counter.xr", Default::default()).unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("Counter")
        .unwrap();
    let mut compiled = Counter::new();

    fn press_add(ui: &mut impl Component) -> xrack_layout::Target {
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(ui, &input, Size::new(420.0, 220.0));
        let path = [0, 2];
        let bounds = layout.at_path(&path).unwrap().bounds;
        let point = Point {
            x: bounds.x + bounds.width * 0.5,
            y: bounds.y + bounds.height * 0.5,
        };
        input.pointer_move(&scene, &layout, point);
        input.pointer_press_in_scene(&scene, &layout);
        let target = input.pointer_release_target().unwrap();
        assert_eq!(target.element_id(), Some("add"));
        assert!(ui.dispatch_at(&scene, &target.path, "clicked"));
        target
    }

    let dynamic = press_add(&mut interpreted);
    let aot = press_add(&mut compiled);
    assert_eq!(dynamic.path, aot.path);
    assert_eq!(dynamic.element_id(), aot.element_id());
    assert_eq!(dynamic.focusable, aot.focusable);
    assert_eq!(dynamic.row_key, aot.row_key);
    assert_ne!(dynamic.mounted_item(), aot.mounted_item());
    assert_same_counter(&interpreted, &compiled);
}

#[test]
fn ungrouped_ssa_visuals_and_control_defaults_preserve_callback_evaluation() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::Length;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("OperandCacheProbe")
        .unwrap();
    let mut expected = expressions_ui::OperandCacheProbe::new();
    let raw = xrack_compiler::mlir::Module::parse(&preview.module.to_mlir()).unwrap();
    let raw = Program::from_module(&raw)
        .unwrap()
        .create("OperandCacheProbe")
        .unwrap();

    fn install(ui: &Instance, name: &str, prefix: &'static str, calls: Rc<Cell<usize>>) {
        ui.on(
            name,
            Rc::new(move |arguments| {
                let [Value::String(value)] = arguments else {
                    panic!("expected a string");
                };
                calls.set(calls.get() + 1);
                Ok(Some(Value::String(format!("{prefix}{value}"))))
            }),
        )
        .unwrap();
    }
    fn counted(prefix: &'static str, calls: Rc<Cell<usize>>) -> impl Fn(String) -> String {
        move |value| {
            calls.set(calls.get() + 1);
            format!("{prefix}{value}")
        }
    }

    let calls = || std::array::from_fn::<_, 3, _>(|_| Rc::new(Cell::new(0)));
    let interpreted_calls = calls();
    let generated_calls = calls();
    let raw_calls = calls();
    for (ui, calls) in [(&actual, &interpreted_calls), (&raw, &raw_calls)] {
        install(ui, "describe", "text:", calls[0].clone());
        install(ui, "field-label", "field <- ", calls[1].clone());
        install(ui, "extra-label", "extra:", calls[2].clone());
    }
    expected.on_describe(counted("text:", generated_calls[0].clone()));
    expected.on_field_label(counted("field <- ", generated_calls[1].clone()));
    expected.on_extra_label(counted("extra:", generated_calls[2].clone()));
    let observed = |counts: &[Rc<Cell<usize>>; 3]| counts.each_ref().map(|value| value.get());
    let check = |expected: &expressions_ui::OperandCacheProbe, counts: [usize; 3]| {
        let compiled = expected.render();
        assert_same_scene(&actual.render(), &compiled);
        assert_same_scene(&raw.render(), &compiled);
        for observed_calls in [&interpreted_calls, &generated_calls, &raw_calls] {
            assert_eq!(observed(observed_calls), counts);
        }
    };

    check(&expected, [1, 1, 0]);
    for ui in [&actual, &raw] {
        ui.set("panel-width", Value::Length(Length(120.0))).unwrap();
    }
    expected.set_panel_width(Length(120.0));
    check(&expected, [1, 1, 0]);

    for ui in [&actual, &raw] {
        ui.set("payload", Value::String("second".into())).unwrap();
        ui.set("show-extra", Value::Bool(true)).unwrap();
    }
    expected.set_payload("second".into());
    expected.set_show_extra(true);
    check(&expected, [2, 2, 1]);

    for ui in [&actual, &raw] {
        ui.set("show-extra", Value::Bool(false)).unwrap();
    }
    expected.set_show_extra(false);
    check(&expected, [2, 2, 1]);
    install(
        &actual,
        "extra-label",
        "changed:",
        interpreted_calls[2].clone(),
    );
    install(&raw, "extra-label", "changed:", raw_calls[2].clone());
    expected.on_extra_label(counted("changed:", generated_calls[2].clone()));
    check(&expected, [2, 2, 1]);
    for ui in [&actual, &raw] {
        ui.set("show-extra", Value::Bool(true)).unwrap();
    }
    expected.set_show_extra(true);
    check(&expected, [2, 2, 2]);
}

#[test]
fn linked_slider_matches_generated_compositing_demo() {
    let source = include_str!("../../../../examples/layout/layout.xr");
    let preview = xrack_compiler::prepare_preview(source, "layout.xr", Default::default()).unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("CompositingDemo")
        .unwrap();
    let mut generated = layout_ui::CompositingDemo::new();

    let scene = interpreted.try_render().unwrap();
    let expected = generated.render();
    assert_same_scene(&scene, &expected);
    let action = xrack_runtime::RangeAction::SetFraction(0.75);
    assert!(interpreted.adjust_range_at(&scene, &[4], action));
    assert!(generated.adjust_range_at(&expected, &[4], action));
    assert_eq!(
        interpreted.get("fade").unwrap(),
        Value::Float(generated.get_fade())
    );
    assert_same_scene(&interpreted.try_render().unwrap(), &generated.render());
}

#[test]
fn visual_input_rechecks_nonpersistent_state_predicates() {
    use std::{cell::Cell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("InputStatePredicateParity")
        .unwrap();
    let mut generated = expressions_ui::InputStatePredicateParity::new();
    let locked = Rc::new(Cell::new(false));
    actual
        .on("locked", {
            let locked = locked.clone();
            Rc::new(move |_| Ok(Some(locked.get().into())))
        })
        .unwrap();
    generated.on_locked({
        let locked = locked.clone();
        move || locked.get()
    });
    let actual_scene = actual.render_shared();
    let generated_scene = generated.render_shared();

    for value in [true, false, true] {
        locked.set(value);
        assert_eq!(
            generated.dispatch_at(&generated_scene, &[0], "clicked"),
            !value
        );
        assert_eq!(actual.dispatch_at(&actual_scene, &[0], "clicked"), !value);
    }
    assert_eq!(actual.get("clicks"), Ok(1_i64.into()));
    assert_eq!(generated.get_clicks(), 1);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn standalone_mlir_rejects_incompatible_control_event_interfaces() {
    use xrack_compiler::mlir::{Module, lower};

    let source = r#"
        export component App inherits Window {
            pure callback example(int, int) -> int;
            example(first, second) => { 1 }
            button := Button { clicked => {} }
            area := TouchArea { scroll-event(event) => { accept } }
        }
    "#;
    let document = xrack_compiler::parse(source).unwrap();
    let ir = lower(&document, "event-interface.xr").unwrap();
    let verified = Module::parse(&ir).unwrap();
    assert!(xrack_compiler::codegen::generate(&verified).is_ok());
    assert!(
        Program::from_module(&verified)
            .unwrap()
            .create("App")
            .is_ok()
    );
    for (before, after, message) in [
        (
            "kind = #xr.item_kind<Button>",
            "kind = \"Unrecognized\"",
            "unknown element kind `Unrecognized`",
        ),
        (
            "name = \"clicked\"",
            "name = \"activated\"",
            "unknown event `Button.activated`",
        ),
        (
            "name = \"clicked\", parameters = \"[]\"",
            r#"name = "clicked", parameters = "[{\22name\22:\22unused\22,\22ty\22:\22int\22}]""#,
            "event `Button.clicked` requires ()",
        ),
        (
            r#"\22event\22"#,
            r#"\22bad name\22"#,
            "invalid parameter name `bad name`",
        ),
        (
            r#"\22second\22"#,
            r#"\22first\22"#,
            "duplicate parameter `first`",
        ),
    ] {
        let text = ir.replace(before, after);
        assert_ne!(text, ir);
        let diagnostic = Module::parse(&text).unwrap_err();
        assert!(diagnostic.contains("event-interface.xr"), "{diagnostic}");
        assert!(diagnostic.contains(message), "{diagnostic}");
        assert_eq!(
            xrack_interpreter::load_mlir(&text).err(),
            Some(xrack_interpreter::Error::Invalid(diagnostic))
        );
    }
}

#[test]
fn standalone_mlir_checks_visual_property_names_and_types() {
    use xrack_compiler::mlir::{Module, lower};

    let source = r#"
        export component App inherits Window {
            in-out property <bool> narrow: false;
            button := Button { text <- "Go"; }
            panel := Rectangle {
                width <- 50%;
                background <- #aabbcc;
                states [ small when root.narrow: { width: 32px; } ]
            }
        }
    "#;
    let document = xrack_compiler::parse(source).unwrap();
    let raw = lower(&document, "visual-properties.xr").unwrap();
    let module = Module::parse(&raw).unwrap();
    let compiled = xrack_compiler::codegen::generate(&module).unwrap();
    assert!(!compiled.is_empty());
    let ui = Program::from_module(&module)
        .unwrap()
        .create("App")
        .unwrap();
    let scene = ui.try_render().unwrap();
    assert_eq!(scene.find("button").unwrap().text("text"), Some("Go"));
    assert_eq!(
        scene
            .find("panel")
            .unwrap()
            .properties
            .get("width")
            .and_then(xrack_runtime::PropertyRef::to_value)
            .unwrap(),
        Value::Percent(xrack_runtime::Percent(0.5))
    );
    ui.set("narrow", true.into()).unwrap();
    assert_eq!(
        ui.try_render()
            .unwrap()
            .find("panel")
            .unwrap()
            .length("width"),
        Some(32.0)
    );

    for (before, after, expected) in [
        (
            "name = \"text\"",
            "name = \"txet\"",
            "unknown property `Button.txet`",
        ),
        (
            "name = \"text\"",
            "name = \"width\"",
            "property `Button.width` requires length, found string",
        ),
        (
            "case_index = 0 : i64, name = \"width\"",
            "case_index = 0 : i64, name = \"visible\"",
            "property `Rectangle.visible` requires bool, found length",
        ),
    ] {
        let malformed = raw.replace(before, after);
        assert_ne!(malformed, raw);
        let diagnostic = Module::parse(&malformed).unwrap_err();
        assert!(diagnostic.contains("visual-properties.xr"), "{diagnostic}");
        assert!(diagnostic.contains(expected), "{diagnostic}");
        assert_eq!(
            xrack_interpreter::load_mlir(&malformed).err(),
            Some(xrack_interpreter::Error::Invalid(diagnostic))
        );
    }
}

#[test]
fn standalone_mlir_checks_parameter_names_and_types_in_their_scope() {
    let source = r#"
        export component ParameterScope inherits Window {
            pure callback echo(int) -> int;
            echo(callback-value) => { callback-value }
            for row[index] in ["A", "B"] : Text { text <- row + index; }
        }
        export component NestedParameterScope inherits Window {
            pure callback labels(int) -> [string];
            labels(size) => { size == 2 ? ["a", "b"] : [] }
            for count in 3 : Rectangle {
                for count in root.labels(count) : Text { text <- "inner-" + count; }
            }
        }
    "#;
    let document = xrack_compiler::parse(source).unwrap();
    let raw = xrack_compiler::mlir::lower(&document, "parameter-scope.xr").unwrap();
    let valid = xrack_compiler::mlir::Module::parse(&raw).unwrap();
    let ui = Program::from_module(&valid)
        .unwrap()
        .create("ParameterScope")
        .unwrap();
    assert_eq!(ui.invoke("echo", &[7_i64.into()]), Ok(Some(7_i64.into())));
    assert_eq!(
        ui.try_render().unwrap().children[0].children[1].text("text"),
        Some("B1")
    );
    assert!(xrack_compiler::codegen::generate(&valid).is_ok());
    for module in [valid, xrack_compiler::mlir::process(&raw).unwrap()] {
        let scene = Program::from_module(&module)
            .unwrap()
            .create("NestedParameterScope")
            .unwrap()
            .try_render()
            .unwrap();
        let outer = &scene.children[0].children;
        assert_eq!(outer.len(), 3);
        let inner = &outer[2].children[0].children;
        assert_eq!(inner.len(), 2);
        assert_eq!(inner[1].text("text"), Some("inner-b"));
        assert!(xrack_compiler::codegen::generate(&module).is_ok());
    }

    for (from, to, message) in [
        (
            "value = \"callback-value\"",
            "value = \"missing\"",
            "unknown parameter missing",
        ),
        (
            "value = \"row\"",
            "value = \"index\"",
            "parameter type mismatch for index",
        ),
        (
            "value = \"index\"",
            "value = \"row\"",
            "parameter type mismatch for row",
        ),
        (
            "value = \"row\"",
            "value = \"missing\"",
            "unknown parameter missing",
        ),
    ] {
        let malformed = raw.replacen(from, to, 1);
        assert_ne!(malformed, raw);
        let Err(diagnostic) = xrack_compiler::mlir::Module::parse(&malformed) else {
            panic!("accepted invalid parameter in standalone MLIR: {to}");
        };
        assert!(diagnostic.contains(message), "{diagnostic}");
        assert_eq!(
            xrack_interpreter::load_mlir(&malformed).err(),
            Some(xrack_interpreter::Error::Invalid(diagnostic))
        );
    }
}

#[test]
fn standalone_mlir_rejects_state_overrides_of_control_storage() {
    let source = r#"
        export component App inherits Window {
            in property <bool> active: false;
            spin := SpinBox {
                value <- 2;
                states [ marked when root.active: { font-weight: 600; } ]
            }
        }
    "#;
    let file = "state-storage.xr";
    let invalid_source = source.replace("font-weight: 600", "value: 600");
    let message = "state cannot override `SpinBox.value`";
    let error = xrack_compiler::compile(&invalid_source, file)
        .err()
        .unwrap();
    assert!(error.to_string().contains(message), "{error}");

    let document = xrack_compiler::parse(source).unwrap();
    let raw = xrack_compiler::mlir::lower(&document, file).unwrap();
    let program = xrack_interpreter::load_mlir(&raw).unwrap();
    let ui = program.create("App").unwrap();
    ui.set("active", true.into()).unwrap();
    let scene = ui.try_render().unwrap();
    let spin = &scene.children[0];
    assert_eq!(spin.int("value"), Some(2));
    assert_eq!(spin.int("font-weight"), Some(600));

    let invalid = raw.replace("name = \"font-weight\"", "name = \"value\"");
    assert_ne!(invalid, raw);
    let diagnostic = xrack_compiler::mlir::Module::parse(&invalid).unwrap_err();
    assert!(
        diagnostic.contains(file) && diagnostic.contains(message),
        "{diagnostic}"
    );
    assert_eq!(
        xrack_interpreter::load_mlir(&invalid).err(),
        Some(xrack_interpreter::Error::Invalid(diagnostic))
    );
}

#[test]
fn control_aliases_share_defaults_reset_and_callback_storage() {
    use std::{cell::Cell, rc::Rc};
    use stepper_ui::AliasDefaultsDemo;

    let mut actual = interpret_stepper_fixture("AliasDefaultsDemo");
    let mut expected = AliasDefaultsDemo::new();
    let path = [0, 1];
    let compare = |actual: &Instance, expected: &AliasDefaultsDemo| {
        let text = expected.get_document();
        assert_eq!(actual.get("document"), Ok(text.clone().into()));
        assert_eq!(
            actual.render_shared().at_path(&path).unwrap().text("text"),
            Some(text.as_str())
        );
        assert_eq!(
            actual.get("confirmations"),
            Ok(Value::Int(expected.get_confirmations()))
        );
    };
    compare(&actual, &expected);
    assert_eq!(
        actual.get("document"),
        Ok("Editor defaults".to_owned().into())
    );
    actual
        .set("document", "Host write".to_owned().into())
        .unwrap();
    expected.set_document("Host write".into());
    compare(&actual, &expected);
    assert!(actual.edit_at(&actual.render_shared(), &path, "Control write".into()));
    assert!(expected.edit_at(&expected.render_shared(), &path, "Control write".into()));
    compare(&actual, &expected);
    actual
        .set("document", "Editor defaults".to_owned().into())
        .unwrap();
    expected.set_document("Editor defaults".into());
    compare(&actual, &expected);
    assert!(actual.dispatch_at(&actual.render_shared(), &path, "accepted"));
    assert!(expected.dispatch_at(&expected.render_shared(), &path, "accepted"));
    actual.invoke("confirmed", &[]).unwrap();
    expected.invoke_confirmed();
    compare(&actual, &expected);

    let actual_calls = Rc::new(Cell::new(0));
    actual
        .on("confirmed", {
            let calls = actual_calls.clone();
            Rc::new(move |_| {
                calls.set(calls.get() + 1);
                Ok(None)
            })
        })
        .unwrap();
    let expected_calls = Rc::new(Cell::new(0));
    expected.on_confirmed({
        let calls = expected_calls.clone();
        move || calls.set(calls.get() + 1)
    });
    assert!(actual.dispatch_at(&actual.render_shared(), &path, "accepted"));
    assert!(expected.dispatch_at(&expected.render_shared(), &path, "accepted"));
    compare(&actual, &expected);
    assert_eq!((actual_calls.get(), expected_calls.get()), (1, 1));
    assert_eq!(actual.get("confirmations"), Ok(Value::Int(2)));
}

#[test]
fn standalone_mlir_uses_root_for_control_aliases_even_with_a_custom_root_id() {
    use std::{cell::Cell, rc::Rc};

    let source = r#"
        export component Editor inherits LineEdit {
            in-out property <string> value <-> root.text;
            callback submitted();
            accepted => { root.submitted(); }
        }
    "#;
    let document = xrack_compiler::parse(source).unwrap();
    let raw = xrack_compiler::mlir::lower(&document, "root-alias.xr").unwrap();
    for root in [
        r#"id = "editor", kind = #xr.item_kind<LineEdit>"#,
        r#"id = "editor", key = "custom-root", kind = #xr.item_kind<LineEdit>"#,
    ] {
        let edited = raw.replace(
            r#"id = "root", key = "root", kind = #xr.item_kind<LineEdit>"#,
            root,
        );
        assert_ne!(edited, raw);
        let module = xrack_compiler::mlir::Module::parse(&edited).unwrap();
        let rust = xrack_compiler::codegen::generate(&module).unwrap();
        assert!(rust.to_string().contains("__control_root_text"));
        let mut ui = xrack_interpreter::load_mlir(&edited)
            .unwrap()
            .create("Editor")
            .unwrap();
        let submissions = Rc::new(Cell::new(0));
        ui.on("submitted", {
            let submissions = submissions.clone();
            Rc::new(move |_| {
                submissions.set(submissions.get() + 1);
                Ok(None)
            })
        })
        .unwrap();
        let scene = ui.try_render().unwrap();
        assert_eq!(scene.element_id(), Some("editor"));
        assert_eq!(ui.get("value"), Ok(String::new().into()));
        ui.set("value", "Updated".to_owned().into()).unwrap();
        assert_eq!(ui.try_render().unwrap().text("text"), Some("Updated"));
        assert!(ui.edit_at(&ui.render_shared(), &[], "Input".into()));
        assert_eq!(ui.get("value"), Ok("Input".to_owned().into()));
        ui.reset("value").unwrap();
        assert_eq!(ui.try_render().unwrap().text("text"), Some(""));
        assert!(ui.dispatch("editor", "accepted"));
        assert_eq!(submissions.get(), 1);
        assert_eq!(ui.take_error(), None);
    }
}

#[test]
fn range_slider_property_aliases_share_storage_through_nested_components() {
    use xrack_runtime::RangeAction;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("RangeAliasParity")
        .unwrap();
    let mut generated = expressions_ui::RangeAliasParity::new();
    let check = |actual: &Instance, expected: &expressions_ui::RangeAliasParity, lower, upper| {
        assert_eq!(actual.get("lower"), Ok(Value::Float(lower)));
        assert_eq!(actual.get("upper"), Ok(Value::Float(upper)));
        assert_eq!(expected.get_lower(), lower);
        assert_eq!(expected.get_upper(), upper);
        assert_same_scene(&actual.try_render().unwrap(), &expected.render());
    };
    check(&interpreted, &generated, 10.0, 90.0);
    let from_text = xrack_interpreter::load_mlir(&preview.module.to_mlir())
        .unwrap()
        .create("RangeAliasParity")
        .unwrap();
    check(&from_text, &generated, 10.0, 90.0);

    interpreted.set("lower", 20.0.into()).unwrap();
    interpreted.set("upper", 80.0.into()).unwrap();
    generated.set_lower(20.0);
    generated.set_upper(80.0);
    check(&interpreted, &generated, 20.0, 80.0);

    for ui in [&mut interpreted as &mut dyn Component, &mut generated] {
        assert!(ui.adjust_range_at(&ui.render(), &[0, 0, 0], RangeAction::SetValue(40.0)));
        assert!(ui.adjust_range_at(&ui.render(), &[0, 0, 1], RangeAction::SetValue(70.0)));
    }
    check(&interpreted, &generated, 40.0, 70.0);

    interpreted.reset("lower").unwrap();
    interpreted.reset("upper").unwrap();
    generated.reset_lower();
    generated.reset_upper();
    check(&interpreted, &generated, 10.0, 90.0);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn instance_visibility_overrides_apply_to_root_numeric_controls() {
    use expressions_ui::InstanceRangeVisibilityParity;
    use xrack_runtime::{ControlAction, RangeAction, SpinAction};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let mut actual = program.create("InstanceRangeVisibilityParity").unwrap();
    let mut expected = InstanceRangeVisibilityParity::new();
    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    let inputs = |ui: &mut dyn Component, scene: &Node, step| {
        [
            ui.adjust_range_at(scene, &[0], RangeAction::SetValue(25.0 + step)),
            ui.adjust_range_at(scene, &[1, 1], RangeAction::SetValue(35.0 + step)),
            ui.control_at(scene, &[2], ControlAction::Spin(SpinAction::Increase)),
        ]
    };
    assert_same_scene(&actual_scene, &expected_scene);
    assert_eq!(inputs(&mut expected, &expected_scene, 0.0), [true; 3]);
    assert_eq!(inputs(&mut actual, &actual_scene, 0.0), [true; 3]);
    assert_eq!(expected.get_level(), 25.0);
    assert_eq!(expected.get_upper(), 35.0);
    assert_eq!(expected.get_amount(), 11);
    assert_eq!(actual.get("level"), Ok(expected.get_level().into()));
    assert_eq!(actual.get("upper"), Ok(expected.get_upper().into()));
    assert_eq!(actual.get("amount"), Ok(expected.get_amount().into()));

    let old_actual = actual.try_render().unwrap();
    let old_expected = expected.render_shared();
    actual.set("shown", false.into()).unwrap();
    expected.set_shown(false);
    assert_eq!(inputs(&mut actual, &old_actual, 1.0), [false; 3]);
    assert_eq!(inputs(&mut expected, &old_expected, 1.0), [false; 3]);
    assert_same_scene(&actual.try_render().unwrap(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn standalone_mlir_detects_cycles_through_equivalent_control_aliases() {
    let source = r#"
        component AliasEditor inherits LineEdit {
            in-out property <string> primary <-> root.text;
            in-out property <string> alternate <-> root.text;
        }
        component AliasWrapper inherits Rectangle {
            in-out property <string> primary <-> field.primary;
            in-out property <string> alternate <-> field.alternate;
            field := AliasEditor {}
        }
        export component AliasCycleProbe inherits Window {
            in-out property <string> input: "Initial";
            editor := AliasWrapper { primary <- root.input; }
        }
    "#;
    let document = xrack_compiler::parse(source).unwrap();
    let raw = xrack_compiler::mlir::lower(&document, "control-alias-cycle.xr").unwrap();
    let module = xrack_compiler::mlir::Module::parse(&raw).unwrap();
    assert!(xrack_compiler::codegen::generate(&module).is_ok());
    let ui = xrack_interpreter::load_mlir(&raw)
        .unwrap()
        .create("AliasCycleProbe")
        .unwrap();
    assert_eq!(
        ui.try_render().unwrap().children[0].children[0].text("text"),
        Some("Initial")
    );
    ui.set("input", "Updated".to_owned().into()).unwrap();
    assert_eq!(
        ui.try_render().unwrap().children[0].children[0].text("text"),
        Some("Updated")
    );

    let cyclic = raw.replace(
        r#"owner = "root", value = "input""#,
        r#"owner = "editor", value = "alternate""#,
    );
    assert_ne!(raw, cyclic);
    let error = xrack_compiler::mlir::Module::parse(&cyclic).unwrap_err();
    assert!(error.contains("cyclic property binding"), "{error}");
    assert_eq!(
        xrack_interpreter::load_mlir(&cyclic).err(),
        Some(xrack_interpreter::Error::Invalid(error))
    );
}

#[test]
fn pure_callback_alias_switches_reactive_dependency_to_its_override() {
    use std::rc::Rc;
    use stepper_ui::CallbackProbe;

    let actual = interpret_stepper_fixture("CallbackProbe");
    let mut expected = CallbackProbe::new();
    assert_eq!(actual.get("answer"), Ok(Value::Int(6)));
    actual.set("bias", Value::Int(8)).unwrap();
    expected.set_bias(8);
    assert_eq!(actual.get("answer"), Ok(Value::Int(expected.get_answer())));
    assert_eq!(
        actual.invoke("calculation", &[Value::Int(10)]),
        Ok(Some(Value::Int(18)))
    );
    actual
        .on(
            "calculation",
            Rc::new(|args| {
                let [Value::Int(value)] = args else {
                    unreachable!()
                };
                Ok(Some(Value::Int(value * 5)))
            }),
        )
        .unwrap();
    expected.on_calculation(|value| value * 5);
    assert_eq!(actual.get("answer"), Ok(Value::Int(expected.get_answer())));
    let cache = xrack_runtime::Property::default();
    assert_eq!(cache.get(|| actual.get("answer")), Ok(Value::Int(20)));
    actual.set("bias", Value::Int(20)).unwrap();
    assert!(!cache.is_dirty());
    assert_eq!(
        actual.invoke("calculation", &[Value::Int(10)]),
        Ok(Some(Value::Int(50)))
    );
}

#[test]
fn demo_range_controls_keep_interactive_writes_after_initialization() {
    use xrack_runtime::RangeAction;

    let mut interpreted = interpret_controls_fixture("ControlsDemo");
    let mut generated = controls_ui::ControlsDemo::new();
    for ui in [&mut interpreted as &mut dyn Component, &mut generated] {
        let initial = ui.render();
        assert_eq!(
            initial.at_path(&[6, 1]).unwrap().number("upper-value"),
            Some(70.0)
        );
        for (target, node, property, value) in [
            (&[6, 1, 1][..], &[6, 1][..], "upper-value", 80.0),
            (&[7, 4][..], &[7, 4][..], "value", 5.0),
            (&[7, 5][..], &[7, 5][..], "value", 60.0),
        ] {
            assert!(ui.adjust_range_at(&ui.render(), target, RangeAction::SetValue(value)));
            assert_eq!(
                ui.render().at_path(node).unwrap().number(property),
                Some(value)
            );
        }
    }
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn mixed_radio_options_track_business_values_and_reject_stale_slots_in_both_backends() {
    use selection_ui::MixedRadioOptionsDemo;
    use xrack_layout::{Interaction, Point, Size};
    use xrack_runtime::{ControlAction::Select, group_index, radio_value};

    fn exercise<C: Component>(
        mut ui: C,
        read: impl Fn(&C) -> (String, i64),
        add_platform: impl FnOnce(&C),
        clear_platforms: impl FnOnce(&C),
        show_custom: impl Fn(&mut C, bool),
    ) {
        let path = [0, 0];
        let selected = |node: &Node| {
            let group = node.at_path(&path).unwrap();
            let choice = group_index(group);
            for (slot, item) in group.children.iter().enumerate() {
                if let Some(indicator) = item
                    .children
                    .iter()
                    .find(|node| node.kind == ItemKind::ToggleIndicator)
                {
                    assert_eq!(
                        indicator.child_at(0).unwrap().text("text"),
                        Some(if choice == Some(slot) { "●" } else { "○" })
                    );
                }
            }
            choice.map(|slot| (slot, radio_value(group.child_at(slot).unwrap()).to_owned()))
        };
        let initial = ui.render_shared();
        assert_eq!(selected(&initial), Some((2, "desktop".to_owned())));
        assert!(!ui.control_at(&initial, &path, Select(5))); // Disabled preset.
        assert!(ui.control_at(&initial, &path, Select(4)));
        let old = ui.render_shared();
        assert_eq!(selected(&old), Some((4, "studio".to_owned())));
        assert_eq!(read(&ui), ("studio".to_owned(), 1));

        let mut input = Interaction::default();
        let size = Size::new(425.0, 360.0);
        let (pressed_scene, pressed_layout) = prepare_list(&ui, &input, size);
        let row_path = [0, 0, 2];
        let row_center = |layout: &xrack_layout::LayoutNode| {
            let bounds = layout.at_path(&row_path).unwrap().bounds;
            Point {
                x: bounds.x + bounds.width / 2.0,
                y: bounds.y + bounds.height / 2.0,
            }
        };
        input.pointer_move(&pressed_scene, &pressed_layout, row_center(&pressed_layout));
        assert_eq!(input.hovered.as_ref().unwrap().path, row_path);
        input.pointer_press_in_scene(&pressed_scene, &pressed_layout);
        add_platform(&ui);
        let (new_scene, new_layout) = prepare_list(&ui, &input, size);
        input.reconcile(&new_scene, &new_layout);
        input.pointer_move(&new_scene, &new_layout, row_center(&new_layout));
        assert_eq!(input.hovered.as_ref().unwrap().path, row_path);
        assert!(input.pointer_release_target().is_none()); // A new row occupies the pressed slot.
        assert!(!ui.control_at(&old, &path, Select(6))); // Trailing fixed option from the old screen.
        let current = ui.render_shared();
        assert_eq!(selected(&current), Some((5, "studio".to_owned())));
        assert!(ui.control_at(&current, &path, Select(7)));
        assert_eq!(read(&ui), ("offline".to_owned(), 2));

        clear_platforms(&ui);
        let current = ui.render_shared();
        assert_eq!(selected(&current), Some((4, "offline".to_owned())));
        assert!(ui.control_at(&current, &path, Select(2)));
        assert_eq!(read(&ui), ("studio".to_owned(), 3));
        assert!(ui.control_at(&ui.render_shared(), &path, Select(1)));
        assert_eq!(read(&ui), ("custom".to_owned(), 4));
        let custom = ui.render_shared();
        show_custom(&mut ui, false);
        assert_eq!(selected(&ui.render_shared()), None);
        assert_eq!(read(&ui), ("custom".to_owned(), 4));
        assert!(!ui.control_at(&custom, &path, Select(1)));
        show_custom(&mut ui, true);
        assert_eq!(
            selected(&ui.render_shared()),
            Some((1, "custom".to_owned()))
        );
        assert_eq!(read(&ui), ("custom".to_owned(), 4));
    }

    exercise(
        MixedRadioOptionsDemo::new(),
        |ui| (ui.get_target(), ui.get_selections()),
        |ui| {
            assert!(ui.model_platforms().insert(0, "embedded".into()));
        },
        |ui| {
            let model = ui.model_platforms();
            for _ in 0..3 {
                assert!(model.remove(0).is_some());
            }
        },
        MixedRadioOptionsDemo::set_show_custom,
    );
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/selection/selection.xr"),
        "selection.xr",
        Default::default(),
    )
    .unwrap();
    exercise(
        Program::from_module(&preview.module)
            .unwrap()
            .create("MixedRadioOptionsDemo")
            .unwrap(),
        |ui| {
            let Value::String(target) = ui.get("target").unwrap() else {
                unreachable!()
            };
            let Value::Int(selections) = ui.get("selections").unwrap() else {
                unreachable!()
            };
            (target, selections)
        },
        |ui| {
            assert!(
                ui.string_model("platforms")
                    .unwrap()
                    .insert(0, "embedded".into())
            );
        },
        |ui| {
            let model = ui.string_model("platforms").unwrap();
            for _ in 0..3 {
                assert!(model.remove(0).is_some());
            }
        },
        |ui, value| ui.set("show-custom", value.into()).unwrap(),
    );
}

#[test]
fn grouped_push_buttons_use_one_selection_and_join_aggregate_checks_in_both_backends() {
    use controls_ui::GroupedButtonsDemo;
    use ui_driver::UiDriver;
    use xrack_layout::{NavigationKey, Size};
    use xrack_runtime::CheckState;

    fn exercise<C: Component>(ui: C, read: impl Fn(&C) -> (String, String, bool, i64)) {
        let mut ui = UiDriver::new(ui, FixedText, Size::new(450.0, 300.0));
        ui.tab();
        assert_eq!(ui.focused(), Some("list"));
        assert!(ui.node("list").boolean("checked", false));
        ui.click("grid");
        let (value, events, _, _) = read(ui.component());
        assert_eq!(
            (value.as_str(), events.as_str()),
            ("grid", "toggle-grid selected-grid click-grid ")
        );
        assert!(ui.node("grid").boolean("checked", false));
        assert!(!ui.node("list").boolean("checked", true));
        ui.click("grid");
        assert_eq!(
            read(ui.component()).1,
            "toggle-grid selected-grid click-grid click-grid "
        );
        assert!(ui.navigate(NavigationKey::Left));
        assert_eq!(ui.focused(), Some("list"));
        let (value, events, _, _) = read(ui.component());
        assert_eq!(value, "list");
        assert!(events.ends_with("toggle-list selected-list "));
        assert!(ui.navigate(NavigationKey::End));
        assert_eq!(read(ui.component()).0, "details");
        assert!(ui.node("details").boolean("checked", false));

        ui.click("starred-filter");
        assert!(read(ui.component()).2);
        assert_eq!(
            ui.node("master").check_state(),
            CheckState::PartiallyChecked
        );
        ui.click("master");
        assert_eq!(ui.node("master").check_state(), CheckState::Checked);
        assert!(ui.node("downloaded").boolean("checked", false));
        ui.click("master");
        assert_eq!(ui.node("master").check_state(), CheckState::Unchecked);
        assert!(!ui.node("starred-filter").boolean("checked", true));
        assert!(!read(ui.component()).2);
        assert_eq!(read(ui.component()).3, 1);
    }

    exercise(GroupedButtonsDemo::new(), |ui| {
        (
            ui.get_view_mode(),
            ui.get_events(),
            ui.get_starred(),
            ui.get_filter_toggles(),
        )
    });
    exercise(interpret_controls_fixture("GroupedButtonsDemo"), |ui| {
        let Value::String(mode) = ui.get("view-mode").unwrap() else {
            unreachable!()
        };
        let Value::String(events) = ui.get("events").unwrap() else {
            unreachable!()
        };
        let Value::Int(toggles) = ui.get("filter-toggles").unwrap() else {
            unreachable!()
        };
        (mode, events, ui.get("starred") == Ok(true.into()), toggles)
    });

    let mut generated = GroupedButtonsDemo::new();
    let mut interpreted = interpret_controls_fixture("GroupedButtonsDemo");
    generated.set_filters_enabled(false);
    interpreted.set("filters-enabled", false.into()).unwrap();
    for ui in [&mut generated as &mut dyn Component, &mut interpreted] {
        assert!(!ui.dispatch("starred-filter", "clicked"));
        assert!(ui.dispatch("grid", "clicked"));
        let scene = ui.render_shared();
        assert!(scene.find("grid").unwrap().boolean("checked", false));
        assert!(
            !scene
                .find("starred-filter")
                .unwrap()
                .boolean("enabled", true)
        );
        assert!(
            !scene
                .find("starred-filter")
                .unwrap()
                .boolean("checked", true)
        );
    }
    generated.set_grid_available(false);
    interpreted.set("grid-available", false.into()).unwrap();
    for ui in [
        Box::new(generated) as Box<dyn Component>,
        Box::new(interpreted),
    ] {
        let mut driver = UiDriver::new(ui, FixedText, Size::new(450.0, 300.0));
        driver.tab();
        assert_eq!(driver.focused(), Some("list"));
        assert!(driver.navigate(NavigationKey::Right));
        assert_eq!(driver.focused(), Some("details"));
        assert!(driver.node("details").boolean("checked", false));
        assert!(!driver.node("grid").boolean("checked", true));
    }
}

#[test]
fn delay_button_uses_the_same_hold_cancellation_and_activation_as_compiled_ui() {
    use controls_ui::DelayDemo;
    use std::time::{Duration, Instant};
    use xrack_layout::{Interaction, Point, Size};
    use xrack_runtime::ControlAction;

    let mut actual = interpret_controls_fixture("DelayDemo");
    let mut expected = DelayDemo::new();
    let mut actual_input = Interaction::default();
    let mut expected_input = Interaction::default();
    let size = Size::new(400.0, 214.0);
    let started = Instant::now();
    let time = |ms| started + Duration::from_millis(ms);
    let path = [1];
    fn press(ui: &impl Component, input: &mut Interaction, size: Size, now: Instant) {
        let (scene, layout) = prepare_list(ui, input, size);
        input.pointer_move(&scene, &layout, Point { x: 90.0, y: 79.0 });
        input.pointer_press_in_scene(&scene, &layout);
        input.begin_pointer_delay(&scene, &layout, now);
    }
    press(&actual, &mut actual_input, size, started);
    press(&expected, &mut expected_input, size, started);
    for input in [&mut actual_input, &mut expected_input] {
        assert_eq!(input.delay_deadline(), Some(time(800)));
        assert!(input.pointer_release_target().is_none());
        assert!(input.delay_deadline().is_none());
    }

    press(&actual, &mut actual_input, size, time(1000));
    press(&expected, &mut expected_input, size, time(1000));
    actual.set("allow-confirm", false.into()).unwrap();
    expected.set_allow_confirm(false);
    let (scene, layout) = prepare_list(&actual, &actual_input, size);
    let (expected_scene, expected_layout) = prepare_list(&expected, &expected_input, size);
    assert!(
        actual_input
            .advance_delay(&scene, &layout, time(1800))
            .is_none()
    );
    assert!(
        expected_input
            .advance_delay(&expected_scene, &expected_layout, time(1800))
            .is_none()
    );

    actual.set("allow-confirm", true.into()).unwrap();
    expected.set_allow_confirm(true);
    press(&actual, &mut actual_input, size, time(2000));
    press(&expected, &mut expected_input, size, time(2000));
    let (scene, layout) = prepare_list(&actual, &actual_input, size);
    let (expected_scene, expected_layout) = prepare_list(&expected, &expected_input, size);
    assert!(
        actual_input
            .advance_delay(&scene, &layout, time(2799))
            .is_none()
    );
    assert!(
        expected_input
            .advance_delay(&expected_scene, &expected_layout, time(2799))
            .is_none()
    );
    let action = actual_input
        .advance_delay(&scene, &layout, time(2800))
        .unwrap();
    let expected_action = expected_input
        .advance_delay(&expected_scene, &expected_layout, time(2800))
        .unwrap();
    assert_eq!(action.action, ControlAction::DelayButton(true));
    actual.set("hold-time", 1_600_i64.into()).unwrap();
    expected.set_hold_time(1_600);
    assert!(!actual.control_at(&scene, &action.path, action.action));
    assert!(!expected.control_at(
        &expected_scene,
        &expected_action.path,
        expected_action.action
    ));
    actual.set("hold-time", 800_i64.into()).unwrap();
    expected.set_hold_time(800);
    actual.set("allow-confirm", false.into()).unwrap();
    expected.set_allow_confirm(false);
    assert!(!actual.control_at(&scene, &action.path, action.action));
    assert!(!expected.control_at(
        &expected_scene,
        &expected_action.path,
        expected_action.action
    ));
    actual.set("allow-confirm", true.into()).unwrap();
    expected.set_allow_confirm(true);
    assert!(actual.control_at(&scene, &action.path, action.action));
    assert!(expected.control_at(
        &expected_scene,
        &expected_action.path,
        expected_action.action
    ));
    assert!(actual_input.pointer_release_target().is_none());
    assert!(expected_input.pointer_release_target().is_none());
    assert_eq!(actual.get("confirmed"), Ok(expected.get_confirmed().into()));
    assert_eq!(
        actual.get("activations"),
        Ok(Value::Int(expected.get_activations()))
    );
    assert_eq!(actual.get("activations"), Ok(Value::Int(1)));
    assert!(!actual.control_at(
        &actual.render_shared(),
        &path,
        ControlAction::DelayButton(true)
    ));
    let reset_scene = actual.render_shared();
    let compiled_reset_scene = expected.render_shared();
    actual.set("hold-time", 1_600_i64.into()).unwrap();
    expected.set_hold_time(1_600);
    assert!(actual.control_at(&reset_scene, &path, ControlAction::DelayButton(false)));
    assert!(expected.control_at(
        &compiled_reset_scene,
        &path,
        ControlAction::DelayButton(false)
    ));
    assert_eq!(actual.get("confirmed"), Ok(expected.get_confirmed().into()));
    assert_eq!(actual.get("activations"), Ok(Value::Int(1)));
}

#[test]
fn delay_button_rechecks_availability_after_reading_delay() {
    use expressions_ui::DelayActivationParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::ControlAction;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("DelayActivationParity")
        .unwrap();
    let mut generated = DelayActivationParity::new();
    let scene = actual.render_shared();
    let compiled_scene = generated.render_shared();
    actual
        .on("read-delay", {
            let owner = Cell::new(Some(actual.clone()));
            Rc::new(move |_| {
                if let Some(owner) = owner.take() {
                    owner.set("allowed", false.into()).unwrap();
                }
                Ok(Some(800_i64.into()))
            })
        })
        .unwrap();
    generated.on_read_delay({
        let owner = generated.as_weak();
        move || {
            owner.upgrade().unwrap().set_allowed(false);
            800
        }
    });
    let action = ControlAction::DelayButton(true);
    assert!(!actual.control_at(&scene, &[0], action));
    assert!(!generated.control_at(&compiled_scene, &[0], action));
    assert_eq!(actual.get("allowed"), Ok(false.into()));
    assert!(!generated.get_allowed());
    assert_eq!(actual.get("confirmed"), Ok(false.into()));
    assert!(!generated.get_confirmed());
    assert_eq!(actual.get("activations"), Ok(0_i64.into()));
    assert_eq!(generated.get_activations(), 0);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn progress_and_busy_indicators_share_compiled_visual_state() {
    use controls_ui::IndicatorsDemo;

    let mut actual = interpret_controls_fixture("IndicatorsDemo");
    let mut expected = IndicatorsDemo::new();
    assert_same_scene(&actual.render_shared(), &expected.render_shared());
    actual.set("amount", Value::Float(0.3)).unwrap();
    expected.set_amount(0.3);
    assert!(actual.dispatch("running-toggle", "clicked"));
    assert!(expected.dispatch("running-toggle", "clicked"));
    assert_same_scene(&actual.render_shared(), &expected.render_shared());
    assert!(actual.dispatch("animation-toggle", "clicked"));
    assert!(expected.dispatch("animation-toggle", "clicked"));
    assert_same_scene(&actual.render_shared(), &expected.render_shared());
}

#[test]
fn native_message_buttons_and_close_guard_match_compiled_callbacks() {
    use form_ui::{CloseGuardDemo, MessageDialogDemo};
    use xrack_runtime::{
        MessageButtons, MessageLevel, NativeDialogOptions, NativeDialogQueue, NativeDialogResult,
        StandardButtonKind,
    };

    let actual = interpret_form_fixture("MessageDialogDemo");
    let mut expected = MessageDialogDemo::new();
    actual.set("confirm-enabled", Value::Bool(false)).unwrap();
    expected.set_confirm_enabled(false);
    actual.invoke("ask", &[]).unwrap();
    expected.invoke_ask();
    assert!(actual.render_shared().native_dialogs().is_empty());
    assert!(expected.render_shared().native_dialogs().is_empty());
    actual.set("confirm-enabled", Value::Bool(true)).unwrap();
    expected.set_confirm_enabled(true);

    for button in [
        StandardButtonKind::Yes,
        StandardButtonKind::No,
        StandardButtonKind::Cancel,
    ] {
        actual.invoke("ask", &[]).unwrap();
        expected.invoke_ask();
        for scene in [actual.render_shared(), expected.render_shared()] {
            let registration = scene.native_dialogs()[0].clone();
            let options = registration.options();
            let NativeDialogOptions::Message(options) = options.as_ref() else {
                panic!("expected a message dialog");
            };
            assert_eq!(options.buttons, MessageButtons::YesNoCancel);
            assert_eq!(options.level, MessageLevel::Warning);
            let mut queue = NativeDialogQueue::default();
            queue.sync(&[&registration]);
            let request = queue.begin_next().unwrap();
            assert!(!queue.complete(request.id, NativeDialogResult::Canceled));
            assert!(queue.begin_next().is_none());
            assert!(queue.complete(request.id, NativeDialogResult::Button(button)));
        }
        assert_eq!(
            actual.get("answer").unwrap(),
            Value::StandardButtonKind(button)
        );
        assert_eq!(
            actual.get("status").unwrap(),
            Value::String(expected.get_status())
        );
    }
    assert_eq!(actual.get("accepts").unwrap(), Value::Int(1));
    assert_eq!(actual.get("rejects").unwrap(), Value::Int(2));

    let mut actual = interpret_form_fixture("CloseGuardDemo");
    let mut expected = CloseGuardDemo::new();
    actual.set("dirty", Value::Bool(true)).unwrap();
    expected.set_dirty(true);
    assert!(actual.dispatch("close-window", "clicked"));
    assert!(expected.dispatch("close-window", "clicked"));
    for ui in [&mut actual as &mut dyn Component, &mut expected] {
        assert!(ui.take_window_close_request());
        assert!(!ui.take_window_close_request());
        assert!(!ui.close_requested());
        let scene = ui.render_shared();
        assert!(
            scene.native_dialogs()[0]
                .clone()
                .deliver(NativeDialogResult::Button(StandardButtonKind::Cancel))
        );
        assert!(!ui.take_window_close_request());
        assert!(!ui.close_requested());
        let scene = ui.render_shared();
        assert!(
            scene.native_dialogs()[0]
                .clone()
                .deliver(NativeDialogResult::Button(StandardButtonKind::Ok))
        );
        assert!(ui.take_window_close_request());
        assert!(ui.close_requested());
        assert!(ui.render_shared().native_dialogs().is_empty());
    }
    assert_eq!(actual.get("dirty").unwrap(), Value::Bool(false));
    assert_eq!(
        actual.get("requests").unwrap(),
        Value::Int(expected.get_requests())
    );
    assert_eq!(actual.take_error(), None);
}

#[test]
fn deferred_slider_and_release_snap_commit_identically() {
    use controls_ui::SnapSlidersDemo;
    use xrack_layout::{Interaction, Size, SliderGeometry};
    use xrack_runtime::{Orientation, RangeAction};

    let mut actual = interpret_controls_fixture("SnapSlidersDemo");
    let mut expected = SnapSlidersDemo::new();

    fn drag(ui: &mut impl Component, path: &[usize], live: bool) {
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(ui, &input, Size::new(500.0, 290.0));
        let geometry = SliderGeometry::new(
            layout.at_path(path).unwrap().bounds,
            Orientation::Horizontal,
        );
        assert!(input.range_pointer_press(&scene, &layout, geometry.position(0.2)));
        assert!(input.slider_press(&scene, &layout).is_none());
        input.pointer_move(&scene, &layout, geometry.position(0.46));
        let draft = input.slider_drag(&scene, &layout);
        if let Some(action) = draft {
            assert!(live);
            assert!(ui.adjust_range_at(&scene, &action.path, action.action));
        } else {
            assert!(!live);
            assert_eq!(
                ui.render().at_path(path).unwrap().number("value"),
                Some(20.0)
            );
        }
        let scene = ui.render_shared();
        let commit = input.slider_release(&scene, &layout).unwrap();
        assert!(matches!(commit.action, RangeAction::CommitFraction(_)));
        assert!(ui.adjust_range_at(&scene, &commit.path, commit.action));
    }

    drag(&mut actual, &[0, 3], false);
    drag(&mut expected, &[0, 3], false);
    assert_eq!(actual.get("level").unwrap(), Value::Float(50.0));
    assert_eq!(actual.get("level-changes").unwrap(), Value::Int(1));
    assert_eq!(actual.get("level-releases").unwrap(), Value::Int(1));
    actual.set("live-update", Value::Bool(true)).unwrap();
    expected.set_live_update(true);
    drag(&mut actual, &[0, 5], true);
    drag(&mut expected, &[0, 5], true);
    assert_eq!(actual.get("lower").unwrap(), Value::Float(50.0));
    assert_eq!(actual.get("band-changes").unwrap(), Value::Int(2));
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn range_inputs_reject_old_limits_and_releases_use_live_values() {
    use expressions_ui::RangeOptionsParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::RangeAction;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("RangeOptionsParity")
        .unwrap();
    let mut generated = RangeOptionsParity::new();
    let stale = actual.render_shared();
    let compiled_stale = generated.render_shared();
    actual.set("limit", 20.0.into()).unwrap();
    actual.set("amount", 40.0.into()).unwrap();
    generated.set_limit(20.0);
    generated.set_amount(40.0);
    let slider = [0];
    let dial = [1];
    let upper = [2, 1];
    for (ui, scene) in [
        (&mut actual as &mut dyn Component, &*stale),
        (&mut generated, &*compiled_stale),
    ] {
        assert!(!ui.adjust_range_at(scene, &slider, RangeAction::CommitFraction(0.75)));
        assert!(!ui.adjust_range_at(scene, &dial, RangeAction::Increase));
        assert!(!ui.adjust_range_at(scene, &upper, RangeAction::CommitFraction(0.75)));
        assert!(ui.adjust_range_at(scene, &slider, RangeAction::Release));
        assert!(ui.adjust_range_at(scene, &upper, RangeAction::Release));
    }
    assert_eq!(actual.get("changes"), Ok(0_i64.into()));
    assert_eq!(generated.get_changes(), 0);
    assert_eq!(actual.get("releases"), Ok(2_i64.into()));
    assert_eq!(generated.get_releases(), 2);
    assert_eq!(actual.get("last-release"), Ok(20.0.into()));
    assert_eq!(generated.get_last_release(), 20.0);

    actual
        .on("after-change", {
            let owner = Cell::new(Some(actual.clone()));
            Rc::new(move |_| {
                if let Some(owner) = owner.take() {
                    owner.set("limit", 5.0.into()).unwrap();
                }
                Ok(None)
            })
        })
        .unwrap();
    generated.on_after_change({
        let owner = generated.as_weak();
        move || owner.upgrade().unwrap().set_limit(5.0)
    });
    for ui in [&mut actual as &mut dyn Component, &mut generated] {
        assert!(ui.adjust_range_at(
            &ui.render_shared(),
            &slider,
            RangeAction::CommitFraction(0.5)
        ));
    }
    assert_eq!(actual.get("amount"), Ok(10.0.into()));
    assert_eq!(generated.get_amount(), 10.0);
    assert_eq!(actual.get("last-release"), Ok(5.0.into()));
    assert_eq!(generated.get_last_release(), 5.0);
    assert_eq!(actual.get("changes"), Ok(1_i64.into()));
    assert_eq!(generated.get_changes(), 1);
    assert_eq!(actual.get("releases"), Ok(3_i64.into()));
    assert_eq!(generated.get_releases(), 3);

    actual.set("limit", 100.0.into()).unwrap();
    generated.set_limit(100.0);
    actual
        .on("after-change", {
            let owner = actual.as_weak();
            Rc::new(move |_| {
                let owner = owner.upgrade().unwrap();
                owner.set("lower", 12.0.into()).unwrap();
                owner.set("limit", 15.0.into()).unwrap();
                Ok(None)
            })
        })
        .unwrap();
    generated.on_after_change({
        let owner = generated.as_weak();
        move || {
            let mut owner = owner.upgrade().unwrap();
            owner.set_lower(12.0);
            owner.set_limit(15.0);
        }
    });
    for ui in [&mut actual as &mut dyn Component, &mut generated] {
        assert!(ui.adjust_range_at(
            &ui.render_shared(),
            &upper,
            RangeAction::CommitFraction(0.5)
        ));
    }
    for (property, expected, observed) in [
        ("upper", 50.0, generated.get_upper()),
        (
            "band-changed-upper",
            50.0,
            generated.get_band_changed_upper(),
        ),
        (
            "band-released-lower",
            12.0,
            generated.get_band_released_lower(),
        ),
        ("last-release", 15.0, generated.get_last_release()),
    ] {
        assert_eq!(observed, expected, "{property}");
        assert_eq!(actual.get(property), Ok(expected.into()), "{property}");
    }
    assert_eq!(actual.get("changes"), Ok(2_i64.into()));
    assert_eq!(generated.get_changes(), 2);
    assert_eq!(actual.get("releases"), Ok(4_i64.into()));
    assert_eq!(generated.get_releases(), 4);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn button_group_samples_name_selection_and_enabled_in_order() {
    use expressions_ui::ButtonGroupRenderOrderParity;
    use std::{cell::RefCell, rc::Rc};

    let raw = xrack_compiler::mlir::lower(
        &xrack_compiler::parse(include_str!("../../../language/expressions.xr")).unwrap(),
        "expressions.xr",
    )
    .unwrap();
    let actual = xrack_interpreter::load_mlir(&raw)
        .unwrap()
        .create("ButtonGroupRenderOrderParity")
        .unwrap();
    let mut expected = ButtonGroupRenderOrderParity::new();
    let actual_reads = Rc::new(RefCell::new(Vec::new()));
    let expected_reads = Rc::new(RefCell::new(Vec::new()));
    let sample = |reads: Rc<RefCell<Vec<_>>>| {
        move |tag, revision| {
            reads.borrow_mut().push(tag);
            revision
        }
    };
    let interpreted_sample = sample(actual_reads.clone());
    actual
        .on(
            "sample",
            Rc::new(move |args| match args {
                [Value::Int(tag), Value::Int(revision)] => {
                    Ok(Some(Value::Int(interpreted_sample(*tag, *revision))))
                }
                _ => unreachable!(),
            }),
        )
        .unwrap();
    expected.on_sample(sample(expected_reads.clone()));
    for revision in [0, 1, 2] {
        actual.set("revision", revision.into()).unwrap();
        expected.set_revision(revision);
        let interpreted = actual.try_render().unwrap();
        let compiled = expected.render_shared();
        assert_eq!(expected_reads.take(), [1, 2, 3]);
        assert_eq!(actual_reads.take(), [1, 2, 3]);
        assert_same_scene(&interpreted, &compiled);
        for scene in [&interpreted, &compiled] {
            let membership = scene.children[0].button_view().group.as_ref().unwrap();
            assert_eq!(membership.group.name, format!("Options {revision}"));
            assert_eq!(membership.group.selected, Some(revision as usize));
            assert_eq!(membership.group.enabled, revision != 0);
        }
        assert!(Rc::ptr_eq(&actual.try_render().unwrap(), &interpreted));
        assert!(Rc::ptr_eq(&expected.render_shared(), &compiled));
        assert!(actual_reads.take().is_empty());
        assert!(expected_reads.take().is_empty());
    }
}

#[test]
fn distributed_groups_reject_stale_values_and_disabled_check_groups() {
    use expressions_ui::DistributedSelectionParity;
    use xrack_runtime::ControlAction::ActivateRadioOption;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("DistributedSelectionParity")
        .unwrap();
    let mut expected = DistributedSelectionParity::new();
    let scene = actual.render_shared();
    let generated = expected.render_shared();
    actual.set("label", Value::String("c".into())).unwrap();
    expected.set_label("c".into());
    assert!(!actual.control_at(&scene, &[1], ActivateRadioOption));
    assert!(!expected.control_at(&generated, &[1], ActivateRadioOption));
    assert_eq!(actual.get("choice"), Ok(Value::String("a".into())));
    assert_eq!(expected.get_choice(), "a");
    actual.set("allowed", false.into()).unwrap();
    expected.set_allowed(false);
    assert!(!actual.dispatch_at(&scene, &[2], "clicked"));
    assert!(!expected.dispatch_at(&generated, &[2], "clicked"));
    assert_eq!(actual.get("checked"), Ok(false.into()));
    assert!(!expected.get_checked());

    actual.set("allowed", true.into()).unwrap();
    expected.set_allowed(true);
    let scene = actual.render_shared();
    let generated = expected.render_shared();
    assert!(actual.control_at(&scene, &[1], ActivateRadioOption));
    assert!(expected.control_at(&generated, &[1], ActivateRadioOption));
    assert!(!actual.control_at(&scene, &[1], ActivateRadioOption));
    assert!(!expected.control_at(&generated, &[1], ActivateRadioOption));
    assert!(actual.dispatch_at(&scene, &[2], "clicked"));
    assert!(expected.dispatch_at(&generated, &[2], "clicked"));
    assert_eq!(actual.get("selected"), Ok(Value::String("c".into())));
    assert_eq!(expected.get_selected(), "c");
    assert_eq!(actual.get("toggles"), Ok(1_i64.into()));
    assert_eq!(expected.get_toggles(), 1);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn toggle_indicator_content_reads_the_live_checkbox_and_switch_state() {
    use slots_ui::ToggleIndicatorDemo;
    use xrack_runtime::CheckState;

    fn exercise<C: Component>(mut ui: C, read: impl Fn(&C) -> (CheckState, bool, bool)) {
        assert_eq!(read(&ui), (CheckState::Unchecked, false, false));
        for state in [
            CheckState::PartiallyChecked,
            CheckState::Checked,
            CheckState::Unchecked,
        ] {
            assert!(ui.dispatch("master", "clicked"));
            assert_eq!(read(&ui), (state, state == CheckState::Checked, false));
            let scene = ui.render_shared();
            assert_eq!(scene.find("master").unwrap().check_state(), state);
        }
        assert!(ui.dispatch("online", "clicked"));
        assert_eq!(read(&ui), (CheckState::Unchecked, false, true));
        assert!(
            ui.render_shared()
                .find("online")
                .unwrap()
                .boolean("checked", false)
        );
    }

    exercise(ToggleIndicatorDemo::new(), |ui| {
        (
            ui.get_observed_state(),
            ui.get_observed_checked(),
            ui.get_observed_network(),
        )
    });
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/slots/slots.xr"),
        "examples/slots/slots.xr",
        Default::default(),
    )
    .unwrap();
    let ui = Program::from_module(&preview.module)
        .unwrap()
        .create("ToggleIndicatorDemo")
        .unwrap();
    exercise(ui, |ui| {
        match (
            ui.get("observed-state"),
            ui.get("observed-checked"),
            ui.get("observed-network"),
        ) {
            (Ok(Value::CheckState(state)), Ok(Value::Bool(checked)), Ok(Value::Bool(network))) => {
                (state, checked, network)
            }
            values => panic!("unexpected state values: {values:?}"),
        }
    });
}

#[test]
fn typed_input_keeps_the_callers_availability_check() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{Property, RoutedEvent, WheelEvent};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("TypedInputAncestorParity")
        .unwrap();
    let mut compiled = expressions_ui::TypedInputAncestorParity::new();
    let path = [0, 0, 0];
    let interpreted_scene = interpreted.render_shared();
    let compiled_scene = compiled.render_shared();
    let allowed = Rc::new(Property::default());
    let compiled_checks = Rc::new(Cell::new(0));
    let interpreted_checks = Rc::new(Cell::new(0));
    interpreted
        .on("check-wheel", {
            let allowed = allowed.clone();
            let checks = interpreted_checks.clone();
            Rc::new(move |_| {
                checks.set(checks.get() + 1);
                allowed.set(false);
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    compiled.on_check_wheel({
        let allowed = allowed.clone();
        let checks = compiled_checks.clone();
        move || {
            checks.set(checks.get() + 1);
            allowed.set(false);
            true
        }
    });

    let wheel = WheelEvent::default();
    let event = RoutedEvent::Wheel(&wheel);
    for (ui, scene, checks) in [
        (
            &mut compiled as &mut dyn Component,
            &*compiled_scene,
            compiled_checks,
        ),
        (&mut interpreted, &*interpreted_scene, interpreted_checks),
    ] {
        allowed.set(true);
        let handled = event.with_input(scene, &path, |input| {
            assert!(input.available(|| allowed.get(|| false)));
            ui.route_input(scene, &path, input)
        });
        assert_eq!(checks.get(), 1);
        assert!(!allowed.get(|| false));
        assert_eq!(handled, Some(false));
    }
    assert_eq!(compiled.get_events(), "");
    assert_eq!(interpreted.get("events"), Ok("".to_owned().into()));
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn range_input_rechecks_parent_scope_through_value_preparation() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::RangeAction::SetFraction;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("RoutedRangeParity")
        .unwrap();
    let mut expected = expressions_ui::RoutedRangeParity::new();
    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    let slider = [0, 0, 0];
    let scrollbar = [0, 0, 1];
    let upper = [0, 0, 2, 1];
    let action = SetFraction(0.5);

    actual.set("opened", false.into()).unwrap();
    expected.set_opened(false);
    for path in [&slider[..], &scrollbar, &upper] {
        assert!(!actual.adjust_range_at(&actual_scene, path, action));
        assert!(!expected.adjust_range_at(&expected_scene, path, action));
    }
    actual.set("opened", true.into()).unwrap();
    expected.set_opened(true);
    for path in [&scrollbar[..], &upper] {
        assert!(actual.adjust_range_at(&actual_scene, path, action));
        assert!(expected.adjust_range_at(&expected_scene, path, action));
    }
    assert_eq!(actual.get("position"), Ok(expected.get_position().into()));
    assert_eq!(actual.get("upper"), Ok(expected.get_upper().into()));

    actual
        .on("limit", {
            let owner = Cell::new(Some(actual.clone()));
            Rc::new(move |_| {
                if let Some(owner) = owner.take() {
                    owner
                        .set("opened", false.into())
                        .map_err(|error| error.to_string())?;
                }
                Ok(Some(100.0.into()))
            })
        })
        .unwrap();
    expected.on_limit({
        let owner = expected.as_weak();
        move || {
            owner.upgrade().unwrap().set_opened(false);
            100.0
        }
    });
    assert!(!actual.adjust_range_at(&actual_scene, &slider, action));
    assert!(!expected.adjust_range_at(&expected_scene, &slider, action));
    assert_eq!(actual.get("opened"), Ok(false.into()));
    assert!(!expected.get_opened());
    assert_eq!(actual.get("amount"), Ok(20.0.into()));
    assert_eq!(expected.get_amount(), 20.0);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn render_samples_ordinary_bindings_before_controlled_values() {
    use expressions_ui::ControlRenderOrderParity;
    use std::{cell::RefCell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ControlRenderOrderParity")
        .unwrap();
    let mut generated = ControlRenderOrderParity::new();
    let actual_calls = Rc::new(RefCell::new(Vec::new()));
    let generated_calls = Rc::new(RefCell::new(Vec::new()));
    actual
        .on("sample", {
            let calls = actual_calls.clone();
            Rc::new(move |args| {
                let [Value::Int(tag)] = args else {
                    unreachable!()
                };
                calls.borrow_mut().push(*tag);
                Ok(Some((calls.borrow().len() as f64 * 10.0).into()))
            })
        })
        .unwrap();
    generated.on_sample({
        let calls = generated_calls.clone();
        move |tag| {
            calls.borrow_mut().push(tag);
            calls.borrow().len() as f64 * 10.0
        }
    });

    let compiled = generated.render_shared();
    let interpreted = actual.try_render().unwrap();
    assert_eq!(*generated_calls.borrow(), [1, 2, 3]);
    assert_eq!(*actual_calls.borrow(), [1, 2, 3]);
    assert_same_scene(&interpreted, &compiled);
    assert_eq!(interpreted.children[0].number("lower-value"), Some(20.0));
    assert_eq!(interpreted.children[0].number("upper-value"), Some(30.0));

    assert!(actual.dispatch("group", "clicked"));
    assert!(generated.dispatch("group", "clicked"));
    assert!(!generated.get_last_checked());
    assert_eq!(actual.get("last-checked"), Ok(false.into()));
    assert_same_scene(&actual.render(), &generated.render());
    assert_eq!(*actual_calls.borrow(), [1, 2, 3]);
    assert_eq!(*generated_calls.borrow(), [1, 2, 3]);
}

#[test]
fn check_box_keeps_host_state_written_during_toggle_preparation() {
    use expressions_ui::ToggleInputParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::CheckState;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = xrack_interpreter::load_mlir(&preview.module.to_mlir()).unwrap();
    for named in [false, true] {
        let mut interpreted = program.create("ToggleInputParity").unwrap();
        let mut compiled = ToggleInputParity::new();
        let interpreted_scene = interpreted.render_shared();
        let compiled_scene = compiled.render_shared();
        interpreted
            .on("read-tristate", {
                let weak = interpreted.as_weak();
                let pending = Cell::new(true);
                Rc::new(move |_| {
                    if pending.replace(false) {
                        weak.upgrade()
                            .unwrap()
                            .set("state", CheckState::Checked.into())
                            .unwrap();
                    }
                    Ok(Some(true.into()))
                })
            })
            .unwrap();
        compiled.on_read_tristate({
            let weak = compiled.as_weak();
            let pending = Cell::new(true);
            move || {
                if pending.replace(false) {
                    weak.upgrade().unwrap().set_state(CheckState::Checked);
                }
                true
            }
        });
        let click = |ui: &mut dyn Component, scene: &Node| {
            if named {
                ui.dispatch("check", "clicked")
            } else {
                ui.dispatch_at(scene, &[0], "clicked")
            }
        };
        assert!(!click(&mut interpreted, &interpreted_scene));
        assert!(!click(&mut compiled, &compiled_scene));
        assert_eq!(interpreted.get("state"), Ok(CheckState::Checked.into()));
        assert_eq!(compiled.get_state(), CheckState::Checked);
        assert_eq!(interpreted.get("changes"), Ok(0_i64.into()));
        assert_eq!(compiled.get_changes(), 0);
        for ui in [&mut interpreted as &mut dyn Component, &mut compiled] {
            let scene = ui.render_shared();
            assert!(click(ui, &scene));
        }
        assert_eq!(interpreted.get("state"), Ok(CheckState::Unchecked.into()));
        assert_eq!(compiled.get_state(), CheckState::Unchecked);
        assert_eq!(interpreted.get("changes"), Ok(1_i64.into()));
        assert_eq!(compiled.get_changes(), 1);
        assert_eq!(interpreted.take_error(), None);
    }
}

#[test]
fn form_submission_shares_validation_between_the_button_and_enter() {
    let mut interpreted = interpret_form_fixture("SubmissionValidationDemo");
    let mut compiled = form_ui::SubmissionValidationDemo::new();
    let mut expected_submissions = 0;
    for (code, accepting, valid) in [
        ("", true, false),
        ("123", true, false),
        ("0000", true, false),
        ("12a4", true, false),
        ("12345", true, false),
        ("1234", true, true),
        ("1234", false, false),
        ("5678", true, true),
    ] {
        interpreted.set("code", code.to_owned().into()).unwrap();
        interpreted.set("accepting", accepting.into()).unwrap();
        compiled.set_code(code.into());
        compiled.set_accepting(accepting);
        assert_eq!(interpreted.get("can-send"), Ok(valid.into()));
        assert_eq!(compiled.get_can_send(), valid);
        for ui in [&mut interpreted as &mut dyn Component, &mut compiled] {
            let scene = ui.render_shared();
            assert_eq!(scene.find("send").unwrap().boolean("enabled", true), valid);
            assert_eq!(ui.dispatch_at(&scene, &[0, 0], "accepted"), valid);
            assert_eq!(ui.dispatch_at(&scene, &[0, 3], "clicked"), valid);
        }
        expected_submissions += if valid { 2 } else { 0 };
        assert_eq!(
            interpreted.get("submissions"),
            Ok(expected_submissions.into())
        );
        assert_eq!(compiled.get_submissions(), expected_submissions);
    }

    let actual = interpreted.render_shared();
    let expected = compiled.render_shared();
    interpreted.set("accepting", false.into()).unwrap();
    compiled.set_accepting(false);
    assert!(!interpreted.dispatch_at(&actual, &[0, 0], "accepted"));
    assert!(!compiled.dispatch_at(&expected, &[0, 0], "accepted"));

    for (note, valid) in [("e\u{301}", false), ("e\u{301}👩‍💻", true)] {
        interpreted.set("note", note.to_owned().into()).unwrap();
        compiled.set_note(note.into());
        assert_eq!(interpreted.get("note-ready"), Ok(valid.into()));
        assert_eq!(compiled.get_note_ready(), valid);
    }
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn numeric_submission_applies_live_range_and_precision_in_both_backends() {
    use xrack_runtime::InputType;

    let mut interpreted = interpret_form_fixture("NumericValidationDemo");
    let mut compiled = form_ui::NumericValidationDemo::new();
    let editor = [0, 1];
    let button = [0, 2];

    for (draft, valid) in [
        ("-", false),
        ("-20,51", false),
        ("-20,50", true),
        ("100,25", true),
        ("100,26", false),
        ("1,005", false),
        ("1,5", true),
    ] {
        for ui in [&mut interpreted as &mut dyn Component, &mut compiled] {
            assert!(ui.edit_at(&ui.render_shared(), &editor, draft.into()));
            let scene = ui.render_shared();
            assert_eq!(scene.find("send").unwrap().boolean("enabled", true), valid);
            assert_eq!(ui.dispatch_at(&scene, &editor, "accepted"), valid);
            assert_eq!(ui.dispatch_at(&scene, &button, "clicked"), valid);
        }
        assert_eq!(compiled.get_draft(), draft);
        assert_eq!(interpreted.get("draft"), Ok(draft.to_owned().into()));
        assert_eq!(compiled.get_can_submit(), valid);
        assert_eq!(interpreted.get("can-submit"), Ok(valid.into()));
        let submitted = compiled.get_submitted();
        assert_eq!(interpreted.get("submitted"), Ok(submitted.clone().into()));
        if valid {
            assert_eq!(submitted, draft);
        }
    }

    let actual = interpreted.render_shared();
    let expected = compiled.render_shared();
    interpreted.set("fraction-digits", 0_i64.into()).unwrap();
    compiled.set_fraction_digits(0);
    assert!(!interpreted.dispatch_at(&actual, &editor, "accepted"));
    assert!(!compiled.dispatch_at(&expected, &editor, "accepted"));

    for (draft, mode, upper, valid) in [
        (
            "9007199254740993",
            InputType::Number,
            9007199254740992.0,
            false,
        ),
        (
            "9007199254740992",
            InputType::Number,
            9007199254740992.0,
            true,
        ),
        ("0", InputType::Number, -1.0, false),
        ("unrestricted", InputType::Text, -1.0, true),
    ] {
        interpreted.set("mode", mode.into()).unwrap();
        interpreted.set("upper", upper.into()).unwrap();
        interpreted.set("draft", draft.to_owned().into()).unwrap();
        compiled.set_mode(mode);
        compiled.set_upper(upper);
        compiled.set_draft(draft.to_owned());
        assert_eq!(compiled.get_can_submit(), valid);
        assert_eq!(interpreted.get("can-submit"), Ok(valid.into()));
    }
    assert_eq!(interpreted.take_error(), None);
}
