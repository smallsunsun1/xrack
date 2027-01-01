use crate::*;

#[test]
fn integer_arithmetic_matches_before_and_after_optimization() {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use xrack_interpreter::Error;

    let source = include_str!("../../../language/expressions.xr");
    let raw = xrack_compiler::mlir::lower_module(
        &xrack_compiler::parse(source).unwrap(),
        "expressions.xr",
    )
    .unwrap();
    let interpret = |module: &xrack_compiler::mlir::Module| {
        Program::from_module(module)
            .unwrap()
            .create("IntegerArithmeticParity")
            .unwrap()
    };
    let unoptimized = interpret(&raw);
    let optimized = raw.optimize().unwrap();
    let instances = [unoptimized, interpret(&optimized)];
    let mut generated = expressions_ui::IntegerArithmeticParity::new();
    let check = |name, actual: Value, expected: Value| {
        assert_eq!(actual, expected, "generated {name}");
        for ui in &instances {
            assert_eq!(ui.get(name), Ok(expected.clone()), "interpreted {name}");
        }
    };

    for (name, value, expected) in [
        ("fixed-sum", generated.get_fixed_sum(), i64::MIN),
        (
            "fixed-difference",
            generated.get_fixed_difference(),
            i64::MAX,
        ),
        ("fixed-product", generated.get_fixed_product(), i64::MIN),
        ("fixed-negated", generated.get_fixed_negated(), i64::MIN),
        ("sum", generated.get_sum(), i64::MIN),
    ] {
        check(name, value.into(), expected.into());
    }
    for ui in &instances {
        ui.set("left", i64::MIN.into()).unwrap();
    }
    generated.set_left(i64::MIN);
    check(
        "difference",
        generated.get_difference().into(),
        i64::MAX.into(),
    );
    check("negated", generated.get_negated().into(), i64::MIN.into());
    for ui in &instances {
        ui.set("right", (-1_i64).into()).unwrap();
    }
    generated.set_right(-1);
    check("product", generated.get_product().into(), i64::MIN.into());

    let check_failure = |name, message: &str, call: &dyn Fn()| {
        let panic = catch_unwind(AssertUnwindSafe(call)).unwrap_err();
        let actual = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied());
        assert_eq!(actual, Some(message));
        for ui in &instances {
            assert_eq!(ui.get(name), Err(Error::Evaluation(message.into())));
        }
    };
    for denominator in [-1, 0] {
        for ui in &instances {
            ui.set("right", denominator.into()).unwrap();
        }
        generated.set_right(denominator);
        check_failure("quotient", "invalid integer division", &|| {
            generated.get_quotient();
        });
        check_failure("remainder", "invalid integer remainder", &|| {
            generated.get_remainder();
        });
    }
    for ui in &instances {
        ui.set("left", (-17_i64).into()).unwrap();
        ui.set("right", 5.into()).unwrap();
    }
    generated.set_left(-17);
    generated.set_right(5);
    check("quotient", generated.get_quotient().into(), (-3_i64).into());
    check(
        "remainder",
        generated.get_remainder().into(),
        (-2_i64).into(),
    );

    check("guarded", generated.get_guarded().into(), 42.into());
    check("short-and", generated.get_short_and().into(), false.into());
    check("short-or", generated.get_short_or().into(), true.into());
    for ui in &instances {
        ui.set("evaluate-right", true.into()).unwrap();
    }
    generated.set_evaluate_right(true);
    check_failure("guarded", "invalid integer division", &|| {
        generated.get_guarded();
    });
    check_failure("short-and", "invalid integer division", &|| {
        generated.get_short_and();
    });
    check_failure("short-or", "invalid integer remainder", &|| {
        generated.get_short_or();
    });
}

#[test]
fn verified_hexadecimal_literals_are_decoded_in_both_backends() {
    use xrack_runtime::Length;

    let source = r#"export component HexNumbers inherits Window {
        out property <float> scalar: 1.5;
        out property <length> distance: 2.5px;
        out property <float> zero: 3.5;
        out property <float> reciprocal <- 1.0 / root.zero;
        out property <float> smallest: 4.5;
        out property <float> folded: 6.5 * 2.0;
        ProgressIndicator { progress <- 65%; }
    }"#;
    let module =
        xrack_compiler::mlir::lower_module(&xrack_compiler::parse(source).unwrap(), "hex.xr")
            .unwrap();
    let mut text = module.to_mlir();
    for (decimal, hex) in [
        ("1.5", "0x1p-10"),
        ("2.5", "0X1.2P+3"),
        ("3.5", "-0x0p0"),
        ("4.5", "0x1p-1074"),
        ("6.5", "0x1p-10"),
        ("65", "0x1p+5"),
    ] {
        let original = format!(r#"value = "{decimal}""#);
        assert!(text.contains(&original), "missing {original}");
        text = text.replace(&original, &format!(r#"value = "{hex}""#));
    }
    let raw = xrack_compiler::mlir::Module::parse(&text).unwrap();
    let check = |module: &xrack_compiler::mlir::Module| {
        let interpreted = Program::from_module(module)
            .unwrap()
            .create("HexNumbers")
            .unwrap();
        for (name, expected) in [
            ("scalar", 1.0 / 1024.0),
            ("zero", -0.0),
            ("reciprocal", f64::NEG_INFINITY),
            ("smallest", f64::from_bits(1)),
            ("folded", 1.0 / 512.0),
        ] {
            let Value::Float(actual) = interpreted.get(name).unwrap() else {
                panic!("{name} must be a float");
            };
            assert_eq!(actual.to_bits(), expected.to_bits(), "{name}");
        }
        assert_eq!(interpreted.get("distance"), Ok(Value::Length(Length(9.0))));
        assert_eq!(
            interpreted.try_render().unwrap().children[0].number("progress"),
            Some(0.32)
        );
        let rust = xrack_compiler::codegen::generate(module)
            .unwrap()
            .to_string();
        let bits = (1.0_f64 / 1024.0).to_bits();
        assert!(
            rust.replace(' ', "")
                .contains(&format!("f64::from_bits({bits}u64)")),
            "{rust}"
        );
    };
    check(&raw);
    check(&raw.optimize().unwrap());
    assert!(xrack_compiler::mlir::Module::parse(&text.replace("0x1p-10", "0x1p+1024")).is_err());
}

#[test]
fn merged_state_cases_and_boolean_selects_keep_predicates_lazy_in_both_modes() {
    use std::{cell::RefCell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("MergedStateCases")
        .unwrap();
    let mut generated = expressions_ui::MergedStateCases::new();
    let interpreted_calls = Rc::new(RefCell::new(Vec::new()));
    let generated_calls = Rc::new(RefCell::new(Vec::new()));
    let matches = |candidate, mode| candidate == mode || (mode == 4 && candidate < 3);
    interpreted
        .on("probe", {
            let calls = interpreted_calls.clone();
            Rc::new(move |values| {
                let [Value::Int(candidate), Value::Int(mode)] = values else {
                    unreachable!()
                };
                calls.borrow_mut().push(*candidate);
                Ok(Some(Value::Bool(matches(*candidate, *mode))))
            })
        })
        .unwrap();
    generated.on_probe({
        let calls = generated_calls.clone();
        move |candidate, mode| {
            calls.borrow_mut().push(candidate);
            matches(candidate, mode)
        }
    });

    for (mode, label, predicates) in [
        (1, "Shared", &[1][..]),
        (2, "Shared", &[1, 2][..]),
        (3, "Third", &[1, 2, 3][..]),
        (4, "Shared", &[1][..]),
        (0, "Base", &[1, 2, 3][..]),
    ] {
        interpreted.set("mode", Value::Int(mode)).unwrap();
        generated.set_mode(mode);
        let actual = interpreted.try_render().unwrap();
        assert_same_scene(&actual, &generated.render());
        assert_eq!(actual.find("panel").unwrap().text("text"), Some(label));
        assert_eq!(interpreted_calls.take(), predicates);
        assert_eq!(generated_calls.take(), predicates);

        let expected = mode == 1 || mode == 4;
        assert_eq!(interpreted.get("flag").unwrap(), Value::Bool(expected));
        assert_eq!(generated.get_flag(), expected);
        let predicates: &[i64] = if mode == 1 { &[] } else { &[4] };
        assert_eq!(interpreted_calls.take(), predicates);
        assert_eq!(generated_calls.take(), predicates);
    }
}

#[test]
fn standalone_mlir_rejects_duplicate_visual_bindings_and_handlers() {
    let source = r#"
        export component App inherits Window {
            out property <int> edits;
            in-out property <string> draft: "";
            width <- 200px;
            height <- 100px;
            field := LineEdit {
                text <-> root.draft;
                placeholder-text <- "Edit";
                edited => { root.edits += 1; }
                accepted => { root.edits += 2; }
            }
        }
    "#;
    let document = xrack_compiler::parse(source).unwrap();
    let raw = xrack_compiler::mlir::lower(&document, "duplicate-members.xr").unwrap();
    for (from, to, message) in [
        (
            "name = \"height\"",
            "name = \"width\"",
            "duplicate visual binding",
        ),
        (
            "name = \"placeholder-text\"",
            "name = \"text\"",
            "duplicate visual binding text",
        ),
        (
            "name = \"accepted\"",
            "name = \"edited\"",
            "duplicate event handler",
        ),
    ] {
        let text = raw.replace(from, to);
        assert_ne!(text, raw);
        let Err(diagnostic) = xrack_compiler::mlir::Module::parse(&text) else {
            panic!("accepted duplicate member in standalone MLIR: {to}");
        };
        assert!(diagnostic.contains(message), "{diagnostic}");
        assert_eq!(
            xrack_interpreter::load_mlir(&text).err(),
            Some(xrack_interpreter::Error::Invalid(diagnostic))
        );
    }
}

#[test]
fn standalone_mlir_state_selector_can_supply_a_binding_value() {
    let raw = r#"
        module {
          "xr.component"() <{exported = "true", sym_name = "App"}> ({
            %true = "xr.literal"() <{value = "true"}> : () -> !xr.bool
            "xr.property"(%true) <{name = "active", visibility = "in-out"}> : (!xr.bool) -> ()
            "xr.element"() <{id = "root", kind = "Window"}> ({
              "xr.element"() <{id = "", kind = "Text"}> ({
                %active = "xr.read"() <{owner = "root", value = "active"}> : () -> !xr.bool
                %base = "xr.literal"() <{value = "\22inactive\22"}> : () -> !xr.string
                %text = "xr.literal"() <{value = "\22active\22"}> : () -> !xr.string
                %selected = "xr.state_select"(%active) <{names = ["active"], owner = ""}> : (!xr.bool) -> !xr.int
                "xr.bind"(%base) <{name = "text"}> : (!xr.string) -> ()
                "xr.state_set"(%selected, %text) <{case_index = 0 : i64, name = "text"}> : (!xr.int, !xr.string) -> ()
                "xr.bind"(%selected) <{name = "font-weight"}> : (!xr.int) -> ()
                "xr.end"() : () -> ()
              }) : () -> ()
              "xr.end"() : () -> ()
            }) : () -> ()
            "xr.end"() : () -> ()
          }) : () -> ()
        }
    "#;
    use xrack_compiler::mlir::{Module, process};
    let optimized = process(raw).unwrap();
    let roundtrip = Module::parse(&optimized.to_mlir()).unwrap();
    for module in [Module::parse(raw).unwrap(), optimized, roundtrip] {
        let ui = Program::from_module(&module)
            .unwrap()
            .create("App")
            .unwrap();
        for (active, text, weight) in [(true, "active", 0), (false, "inactive", -1)] {
            ui.set("active", active.into()).unwrap();
            let scene = ui.try_render().unwrap();
            let panel = scene.at_path(&[0]).unwrap();
            assert_eq!(panel.text("text"), Some(text));
            assert_eq!(panel.int("font-weight"), Some(weight));
        }
        xrack_compiler::codegen::generate(&module).unwrap();
    }
}

#[test]
fn failed_property_bindings_retry_without_an_input_change() {
    use std::{
        cell::RefCell,
        collections::BTreeSet,
        panic::{AssertUnwindSafe, catch_unwind},
        rc::Rc,
    };
    use xrack_interpreter::Error;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("RetryBindingParity")
        .unwrap();
    let mut compiled = expressions_ui::RetryBindingParity::new();
    let actual_reads = Rc::new(RefCell::new(Vec::new()));
    let compiled_reads = Rc::new(RefCell::new(Vec::new()));
    actual
        .on("source", {
            let reads = actual_reads.clone();
            let seen = RefCell::new(BTreeSet::new());
            Rc::new(move |args| {
                let [Value::Int(tag)] = args else {
                    unreachable!()
                };
                reads.borrow_mut().push(*tag);
                if seen.borrow_mut().insert(*tag) {
                    return Err(format!("sample {tag} failed"));
                }
                Ok(Some(tag.to_string().into()))
            })
        })
        .unwrap();
    compiled.on_source({
        let reads = compiled_reads.clone();
        let seen = RefCell::new(BTreeSet::new());
        move |tag| {
            reads.borrow_mut().push(tag);
            assert!(!seen.borrow_mut().insert(tag), "sample {tag} failed");
            tag.to_string()
        }
    });
    assert_eq!(
        actual.get("observed"),
        Err(Error::Evaluation("sample 1 failed".into()))
    );
    assert!(catch_unwind(AssertUnwindSafe(|| compiled.get_observed())).is_err());
    assert_eq!(actual.get("observed"), Ok("1".to_owned().into()));
    assert_eq!(compiled.get_observed(), "1");
    for tag in [2, 3] {
        assert_eq!(
            actual.try_render().unwrap_err(),
            Error::Evaluation(format!("sample {tag} failed"))
        );
        assert!(actual.scene_dirty());
        assert!(catch_unwind(AssertUnwindSafe(|| compiled.render_shared())).is_err());
    }
    let scene = actual.try_render().unwrap();
    assert_same_scene(&scene, &compiled.render_shared());
    assert_eq!(scene.children[0].text("text"), Some("2"));
    assert_eq!(scene.children[1].text("text"), Some("3"));
    assert!(!actual.scene_dirty());
    assert!(Rc::ptr_eq(&scene, &actual.try_render().unwrap()));
    assert_eq!(actual_reads.take(), [1, 1, 2, 2, 3, 3]);
    assert_eq!(compiled_reads.take(), [1, 1, 2, 2, 3, 3]);
}

#[test]
fn standalone_mlir_rejects_a_forwarded_two_way_input_with_an_inner_state() {
    let source = r#"
        component Leaf inherits Rectangle {
            in-out property <string> caption <-> field.text;
            field := LineEdit {}
        }
        component Frame inherits Rectangle {
            in-out property <string> alias <-> badge.caption;
            in property <bool> active: false;
            badge := Leaf {
                states [ warning when root.active: { caption: "Warning"; } ]
            }
        }
        export component App inherits Window {
            in-out property <string> caption: "Normal";
            in-out property <bool> active: false;
            frame := Frame { alias <- root.caption; active <- root.active; }
        }
    "#;
    let filename = "nested-state-link.xr";
    let compiled = xrack_compiler::compile(source, filename).unwrap();
    let ui = xrack_interpreter::load_mlir(&compiled.mlir)
        .unwrap()
        .create("App")
        .unwrap();
    let text = || {
        ui.try_render()
            .unwrap()
            .find("field")
            .unwrap()
            .text("text")
            .unwrap()
            .to_owned()
    };
    assert_eq!(text(), "Normal");
    ui.set("active", true.into()).unwrap();
    assert_eq!(text(), "Warning");
    ui.set("caption", "Updated".to_owned().into()).unwrap();
    assert_eq!(text(), "Warning");
    ui.set("active", false.into()).unwrap();
    assert_eq!(text(), "Updated");

    let raw =
        xrack_compiler::mlir::lower(&xrack_compiler::parse(source).unwrap(), filename).unwrap();
    let binding = raw
        .lines()
        .find(|line| line.contains("name = \"alias\"") && line.contains("\"xr.bind\""))
        .unwrap();
    let linked = raw.replace(
        binding,
        &binding.replace("\"xr.bind\"", "\"xr.instance_link\""),
    );
    let error = xrack_compiler::mlir::Module::parse(&linked).unwrap_err();
    assert!(
        error.contains("state cannot override two-way input `caption`"),
        "{error}"
    );
    assert_eq!(
        xrack_interpreter::load_mlir(&linked).err(),
        Some(xrack_interpreter::Error::Invalid(error)),
    );

    let invalid = source.replace("alias <- root.caption;", "alias <-> root.caption;");
    let error = xrack_compiler::compile(&invalid, filename).err().unwrap();
    assert!(
        error.to_string().contains("state cannot override"),
        "{error}"
    );
}

#[test]
fn typed_input_observes_live_disablement_and_delivers_cleanup() {
    use xrack_runtime::{
        DragAction, DragEvent, EventResult, FocusEvent, FocusReason, KeyEvent, KeyPhase,
        PointerEvent, PointerEventKind, WheelEvent,
    };

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("TypedInputAvailabilityParity")
        .unwrap();
    let mut generated = expressions_ui::TypedInputAvailabilityParity::new();
    let interpreted_scene = interpreted.render_shared();
    let generated_scene = generated.render_shared();
    let wheel = WheelEvent::default();
    let reason = FocusReason::LayoutChange;
    let key = KeyEvent {
        key: "x".into(),
        ..Default::default()
    };
    let down = PointerEvent {
        kind: PointerEventKind::Down,
        ..Default::default()
    };
    let cancel = PointerEvent {
        kind: PointerEventKind::Cancel,
        ..down
    };
    for (ui, scene) in [
        (&mut interpreted as &mut dyn Component, &*interpreted_scene),
        (&mut generated, &*generated_scene),
    ] {
        assert_eq!(ui.wheel_event_at(scene, &[1], &wheel), EventResult::Accept);
        assert!(ui.focus_event_at(scene, &[2], FocusEvent::Gained(reason)));
        assert_eq!(ui.wheel_event_at(scene, &[0], &wheel), EventResult::Reject);
        assert_eq!(ui.wheel_event_at(scene, &[1], &wheel), EventResult::Reject);
        assert!(!ui.focus_event_at(scene, &[2], FocusEvent::Gained(reason)));
        assert_eq!(
            ui.key_event_at(scene, &[2], KeyPhase::Pressed, &key),
            EventResult::Reject
        );
        assert!(!ui.pointer_event_at(scene, &[3], &down));
        assert!(!ui.drag_event_at(scene, &[4], &DragEvent::Started));
        assert!(ui.focus_event_at(scene, &[2], FocusEvent::Lost(reason)));
        assert!(ui.pointer_event_at(scene, &[3], &cancel));
        assert!(ui.drag_event_at(scene, &[4], &DragEvent::Finished(DragAction::Copy)));
    }
    assert_eq!(
        generated.get_events(),
        "wheel;gain;focus;loss;focus;pointer;finish;"
    );
    assert_eq!(
        interpreted.get("events"),
        Ok(Value::String(generated.get_events()))
    );
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn picker_cancel_does_not_evaluate_commit_bindings() {
    use expressions_ui::PickerCancelBindingsParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{ControlAction, Date, DialogRole};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("PickerCancelBindingsParity")
        .unwrap();
    let mut generated = PickerCancelBindingsParity::new();
    let actual_calls = Rc::new(Cell::new(0));
    let generated_calls = Rc::new(Cell::new(0));
    let actual = interpreted.render_shared();
    let compiled = generated.render_shared();
    let date = Date::new(2030, 12, 31).unwrap();
    for (name, value) in [
        ("color-alpha", Value::Bool(true)),
        ("date-maximum", date.into()),
        ("time-format", true.into()),
    ] {
        let calls = actual_calls.clone();
        interpreted
            .on(
                name,
                Rc::new(move |_| {
                    calls.set(calls.get() + 1);
                    Ok(Some(value.clone()))
                }),
            )
            .unwrap();
    }
    generated.on_color_alpha({
        let calls = generated_calls.clone();
        move || {
            calls.set(calls.get() + 1);
            true
        }
    });
    generated.on_date_maximum({
        let calls = generated_calls.clone();
        move || {
            calls.set(calls.get() + 1);
            date
        }
    });
    generated.on_time_format({
        let calls = generated_calls.clone();
        move || {
            calls.set(calls.get() + 1);
            true
        }
    });

    let cancel = ControlAction::Dialog(DialogRole::Reject);
    for path in [[0], [1], [2]] {
        assert!(interpreted.control_at(&actual, &path, cancel));
        assert!(generated.control_at(&compiled, &path, cancel));
    }
    assert_eq!([actual_calls.get(), generated_calls.get()], [0, 0]);
    assert_eq!(interpreted.get("cancels"), Ok(3_i64.into()));
    assert_eq!(generated.get_cancels(), 3);
    assert_same_scene(&interpreted.render(), &generated.render());
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn closed_picker_rejects_old_input_before_evaluating_its_options() {
    use expressions_ui::PickerCancelBindingsParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{ControlAction, DialogRole, RangeAction, SpinAction};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = xrack_interpreter::load_mlir(&preview.module.to_mlir())
        .unwrap()
        .create("PickerCancelBindingsParity")
        .unwrap();
    let mut generated = PickerCancelBindingsParity::new();
    let rendered = actual.render_shared();
    let compiled = generated.render_shared();
    let actual_calls = Rc::new(Cell::new(0));
    let generated_calls = Rc::new(Cell::new(0));
    actual
        .on("color-alpha", {
            let calls = actual_calls.clone();
            Rc::new(move |_| {
                calls.set(calls.get() + 1);
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    generated.on_color_alpha({
        let calls = generated_calls.clone();
        move || {
            calls.set(calls.get() + 1);
            true
        }
    });

    actual.set("color-open", false.into()).unwrap();
    generated.set_color_open(false);
    for (ui, scene) in [
        (&mut actual as &mut dyn Component, &rendered),
        (&mut generated as &mut dyn Component, &compiled),
    ] {
        assert!(!ui.edit_at(scene, &[0, 0, 0, 0, 1], "#12AB349A".into()));
        assert!(!ui.adjust_range_at(scene, &[0, 0, 0, 1, 1], RangeAction::SetValue(32.0)));
        assert!(!ui.control_at(
            scene,
            &[0, 0, 0, 3, 2],
            ControlAction::Spin(SpinAction::Step(2))
        ));
        assert!(!ui.control_at(scene, &[0], ControlAction::Dialog(DialogRole::Accept)));
        assert!(!ui.control_at(scene, &[0], ControlAction::Dialog(DialogRole::Reject)));
    }
    assert_eq!([actual_calls.get(), generated_calls.get()], [0, 0]);
    assert_eq!(actual.get("cancels"), Ok(0_i64.into()));
    assert_eq!(generated.get_cancels(), 0);

    actual.set("color-open", true.into()).unwrap();
    generated.set_color_open(true);
    actual
        .on("color-alpha", {
            let weak = actual.as_weak();
            let calls = actual_calls.clone();
            Rc::new(move |_| {
                calls.set(calls.get() + 1);
                weak.upgrade()
                    .unwrap()
                    .set("color-open", false.into())
                    .unwrap();
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    generated.on_color_alpha({
        let weak = generated.as_weak();
        let calls = generated_calls.clone();
        move || {
            weak.upgrade().unwrap().set_color_open(false);
            calls.set(calls.get() + 1);
            true
        }
    });
    let accept = ControlAction::Dialog(DialogRole::Accept);
    assert!(!actual.control_at(&rendered, &[0], accept));
    assert!(!generated.control_at(&compiled, &[0], accept));
    assert_eq!([actual_calls.get(), generated_calls.get()], [1, 1]);
    assert_eq!(actual.get("color-open"), Ok(false.into()));
    assert!(!generated.get_color_open());
    assert_eq!(actual.take_error(), None);
}
