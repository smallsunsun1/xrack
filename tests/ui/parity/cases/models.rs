use crate::*;

#[test]
fn scalar_enum_and_default_literals_match_generated_rust() {
    use xrack_runtime::{
        Color, Length, MessageButtons, PointerEvent, StandardButtonKind, TouchPoint,
    };

    let source = include_str!("../../../language/expressions.xr");
    let raw = xrack_compiler::mlir::lower_module(
        &xrack_compiler::parse(source).unwrap(),
        "expressions.xr",
    )
    .unwrap();
    let interpret = |module: &xrack_compiler::mlir::Module| {
        Program::from_module(module)
            .unwrap()
            .create("LiteralDecodingParity")
            .unwrap()
    };
    let unoptimized = interpret(&raw);
    let optimized = interpret(&raw.optimize().unwrap());
    let generated = expressions_ui::LiteralDecodingParity::new();
    for interpreted in [unoptimized, optimized] {
        for (name, actual, expected) in [
            (
                "integer",
                Value::Int(generated.get_integer()),
                Value::Int(i64::MAX),
            ),
            (
                "fraction",
                Value::Float(generated.get_fraction()),
                Value::Float(0.125),
            ),
            (
                "extent",
                Value::Length(generated.get_extent()),
                Value::Length(Length(125.0)),
            ),
            (
                "tint",
                Value::Color(generated.get_tint()),
                Value::Color(Color(0xaabb0099)),
            ),
            (
                "caption",
                Value::String(generated.get_caption()),
                Value::String("版\n\"A\"".into()),
            ),
            (
                "button",
                Value::StandardButtonKind(generated.get_button()),
                Value::StandardButtonKind(StandardButtonKind::YesToAll),
            ),
            (
                "buttons",
                Value::MessageButtons(generated.get_buttons()),
                Value::MessageButtons(MessageButtons::YesNoCancel),
            ),
            (
                "pointer",
                Value::PointerEvent(generated.get_pointer()),
                Value::PointerEvent(PointerEvent::default()),
            ),
            (
                "touch",
                Value::TouchPoint(generated.get_touch()),
                Value::TouchPoint(TouchPoint::default()),
            ),
        ] {
            assert_eq!(actual, expected, "generated {name}");
            assert_eq!(interpreted.get(name), Ok(expected), "interpreted {name}");
        }
        let Value::Float(zero) = interpreted.get("signed-zero").unwrap() else {
            panic!("expected a float");
        };
        assert_eq!(zero.to_bits(), (-0.0_f64).to_bits());
        assert_eq!(generated.get_signed_zero().to_bits(), zero.to_bits());
    }
}

#[test]
fn input_literals_and_record_defaults_match_generated_runtime_types() {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("InputDefaultsParity")
        .unwrap();
    let generated = expressions_ui::InputDefaultsParity::new();
    for (name, value) in [
        ("key", Value::KeyEvent(generated.get_key())),
        ("wheel", Value::WheelEvent(generated.get_wheel())),
        ("modifiers", Value::KeyModifiers(generated.get_modifiers())),
    ] {
        assert_eq!(actual.get(name), Ok(value));
    }
    let Value::Record(record) = actual.get("snapshot").unwrap() else {
        panic!("expected a record");
    };
    let expected = generated.get_snapshot();
    for (name, value) in [
        ("key", Value::KeyEvent(expected.key)),
        ("wheel", Value::WheelEvent(expected.wheel)),
        ("modifiers", Value::KeyModifiers(expected.modifiers)),
        ("pointer", Value::PointerEvent(expected.pointer)),
        ("point", Value::TouchPoint(expected.point)),
        ("buttons", Value::PointerButtons(expected.buttons)),
        ("kind", Value::PointerEventKind(expected.kind)),
        ("response", Value::EventResult(expected.response)),
        ("image", Value::ImageAsset(expected.image.into())),
        ("label", Value::StyledText(expected.label)),
    ] {
        assert_eq!(record.field(name), Some(&value), "{name}");
    }
}

#[test]
fn record_updates_preserve_fields_and_evaluation_order_in_both_backends() {
    use expressions_ui::{RecordUpdateParity, UpdateDetails, UpdateRecord};
    use std::{cell::RefCell, rc::Rc};
    use xrack_runtime::RecordValue;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("RecordUpdateParity")
        .unwrap();
    let mut generated = RecordUpdateParity::new();
    let interpreted_calls = Rc::new(RefCell::new(Vec::new()));
    let aot_calls = Rc::new(RefCell::new(Vec::new()));
    actual
        .on("mark", {
            let calls = interpreted_calls.clone();
            Rc::new(move |args| {
                let Value::Int(value) = args[0] else {
                    panic!("expected an integer marker");
                };
                calls.borrow_mut().push(value);
                Ok(Some(Value::Int(value)))
            })
        })
        .unwrap();
    generated.on_mark({
        let calls = aot_calls.clone();
        move |value| {
            calls.borrow_mut().push(value);
            value
        }
    });
    let assert_summary = |actual: &Instance, generated: &RecordUpdateParity, expected: &str| {
        assert_eq!(actual.get("summary"), Ok(Value::String(expected.into())));
        assert_eq!(generated.get_summary(), expected);
    };
    assert_summary(&actual, &generated, "original:30");
    assert_eq!(
        actual.invoke("next", &[Value::Bool(false)]),
        Ok(Some(actual.get("record").unwrap()))
    );
    assert_eq!(generated.invoke_next(false), generated.get_record());
    assert!(interpreted_calls.borrow().is_empty());
    assert!(aot_calls.borrow().is_empty());

    actual.invoke("edit", &[]).unwrap();
    generated.invoke_edit();
    assert_eq!(&*interpreted_calls.borrow(), &[2, 1, 3]);
    assert_eq!(&*aot_calls.borrow(), &[2, 1, 3]);
    assert_summary(&actual, &generated, "original:3");
    let Value::Record(record) = actual.get("record").unwrap() else {
        panic!("expected the updated record");
    };
    assert_eq!(record.field("first"), Some(&Value::Int(1)));
    assert_eq!(record.field("second"), Some(&Value::Int(2)));
    assert_eq!(generated.get_record().first, 1);
    assert_eq!(generated.get_record().second, 2);

    let details = RecordValue::new(
        "UpdateDetails",
        [("label".into(), Value::String("changed".into()))].into(),
    );
    let Value::Record(source) = actual.get("source").unwrap() else {
        panic!("expected a record on the source property");
    };
    let source = source
        .with_field(&["details".into()], Value::Record(details))
        .unwrap();
    actual.set("source", Value::Record(source)).unwrap();
    generated.set_source(UpdateRecord {
        details: UpdateDetails {
            label: "changed".into(),
        },
        ..generated.get_source()
    });
    assert_summary(&actual, &generated, "original:3");
    actual.invoke("restore-record", &[]).unwrap();
    generated.invoke_restore_record();
    assert_summary(&actual, &generated, "changed:30");
}

#[test]
fn callback_control_flow_matches_aot_with_model_edits_and_nested_bindings() {
    use std::{cell::RefCell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("HandlerControlFlowParity")
        .unwrap();
    let mut aot = expressions_ui::HandlerControlFlowParity::new();
    let interpreted_calls = Rc::new(RefCell::new(Vec::new()));
    let aot_calls = Rc::new(RefCell::new(Vec::new()));
    actual
        .on("selected", {
            let calls = interpreted_calls.clone();
            Rc::new(move |args| {
                let Value::Int(mode) = args[0] else {
                    panic!("expected integer mode")
                };
                calls.borrow_mut().push(format!("select {mode}"));
                Ok(Some(Value::Bool(mode == 1)))
            })
        })
        .unwrap();
    actual
        .on("touched", {
            let calls = interpreted_calls.clone();
            Rc::new(move |args| {
                let Value::String(label) = &args[0] else {
                    panic!("expected row label")
                };
                calls.borrow_mut().push(label.clone());
                Ok(None)
            })
        })
        .unwrap();
    aot.on_selected({
        let calls = aot_calls.clone();
        move |mode| {
            calls.borrow_mut().push(format!("select {mode}"));
            mode == 1
        }
    });
    aot.on_touched({
        let calls = aot_calls.clone();
        move |label| calls.borrow_mut().push(label)
    });

    for (mode, expected_trace, expected_total, expected_rows) in
        [(1, "0A!", 0, 3), (2, "0A!", 7, 3), (0, "skip", 7, 3)]
    {
        assert_eq!(
            actual.invoke("run", &[Value::Int(mode)]),
            Ok(Some(Value::String(expected_trace.into())))
        );
        assert_eq!(aot.invoke_run(mode), expected_trace);
        assert_eq!(actual.get("total"), Ok(Value::Int(expected_total)));
        assert_eq!(aot.get_total(), expected_total);
        assert_eq!(
            actual.record_model("rows").unwrap().model().len(),
            expected_rows
        );
        assert_eq!(aot.get_rows().len(), expected_rows);
    }
    assert_eq!(
        &*interpreted_calls.borrow(),
        &["select 1", "A", "select 2", "select 0"]
    );
    assert_eq!(*aot_calls.borrow(), *interpreted_calls.borrow());
}

#[test]
fn list_equality_keeps_scene_cached_and_tracks_live_models() {
    use expressions_ui::ListEqualityBindings;
    use std::rc::Rc;
    use xrack_runtime::{PointerEvent, PointerEventKind, PointerHandle};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ListEqualityBindings")
        .unwrap();
    let mut generated = ListEqualityBindings::new();
    let pointer = PointerHandle::default();
    actual
        .set("points", Value::TouchPoints(pointer.touch_points()))
        .unwrap();
    generated.bind_model_points(pointer.touch_points());

    let scene_text = |text| {
        let actual_scene = actual.try_render().unwrap();
        let generated_scene = generated.render_shared();
        assert_same_scene(&actual_scene, &generated_scene);
        assert_eq!(actual_scene.children[0].text("text"), Some(text));
        assert!(!actual.scene_dirty());
        assert!(!generated.scene_dirty());
        assert!(Rc::ptr_eq(&actual_scene, &actual.try_render().unwrap()));
        assert!(Rc::ptr_eq(&generated_scene, &generated.render_shared()));
    };
    scene_text("true/false/true");

    assert!(
        actual
            .string_model("strings")
            .unwrap()
            .set_row(0, "edited".into())
    );
    assert!(generated.model_strings().set_row(0, "edited".into()));
    scene_text("false/false/true");

    let Value::RecordList(rows) = actual.get("rows").unwrap() else {
        panic!("expected a record model");
    };
    let row = rows
        .model()
        .row(0)
        .unwrap()
        .with_field(&["text".into()], "edited".to_owned().into())
        .unwrap();
    assert!(rows.model().set_row(0, row));
    let mut row = generated.model_rows().row(0).unwrap();
    row.text = "edited".into();
    assert!(generated.model_rows().set_row(0, row));
    scene_text("false/true/true");

    pointer.publish_event(&PointerEvent {
        kind: PointerEventKind::Down,
        is_touch: true,
        touch_finger_id: 1,
        ..Default::default()
    });
    scene_text("false/true/false");

    let valid = rows.model().row(0).unwrap();
    let invalid = valid
        .with_field(&["text".into()], Value::Bool(false))
        .unwrap();
    assert!(rows.model().set_row(0, invalid));
    assert!(
        actual
            .try_render()
            .unwrap_err()
            .to_string()
            .contains("model CallbackSnapshotRow[0].text")
    );
    assert!(rows.model().set_row(0, valid));
    scene_text("false/true/false");
}

#[test]
fn callback_lists_capture_values_in_argument_order_and_detach_returned_models() {
    use expressions_ui::CallbackModelSnapshots;
    use std::rc::Rc;
    use xrack_runtime::{PointerEvent, PointerEventKind, PointerHandle, RecordList};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("CallbackModelSnapshots")
        .unwrap();
    let mut generated = CallbackModelSnapshots::new();
    let rows = |ui: &Instance, name| match ui.get(name).unwrap() {
        Value::RecordList(rows) => rows,
        _ => panic!("expected record rows"),
    };
    let actual_strings = actual.string_model("strings").unwrap();
    let actual_rows = rows(&actual, "rows");
    let generated_strings = generated.model_strings();
    let generated_rows = generated.model_rows();
    let change_row = |rows: &RecordList, text: &str| {
        let model = rows.model();
        let row = model
            .row(0)
            .unwrap()
            .with_field(&["text".into()], Value::String(text.into()))
            .unwrap();
        assert!(model.set_row(0, row));
    };
    actual
        .on("change-models", {
            let strings = actual_strings.clone();
            let rows = actual_rows.clone();
            Rc::new(move |_| {
                assert!(strings.set_row(0, "changed".into()));
                change_row(&rows, "changed");
                Ok(Some(Value::Bool(true)))
            })
        })
        .unwrap();
    generated.on_change_models({
        let strings = generated_strings.clone();
        let rows = generated_rows.clone();
        move || {
            assert!(strings.set_row(0, "changed".into()));
            let mut row = rows.row(0).unwrap();
            row.text = "changed".into();
            assert!(rows.set_row(0, row));
            true
        }
    });

    actual.invoke("run", &[]).unwrap();
    generated.invoke_run();
    assert!(generated.get_saw_original());
    assert_eq!(actual.get("saw-original"), Ok(true.into()));

    assert!(actual_strings.set_row(0, "later".into()));
    change_row(&actual_rows, "later");
    assert!(generated_strings.set_row(0, "later".into()));
    let mut row = generated_rows.row(0).unwrap();
    row.text = "later".into();
    assert!(generated_rows.set_row(0, row));
    assert_eq!(generated.get_saved_strings(), ["changed"]);
    assert_eq!(
        actual.get("saved-strings"),
        Ok(Value::StringList(generated.get_saved_strings()))
    );
    let saved = rows(&actual, "saved-rows").model().row(0).unwrap();
    let generated_saved = generated.get_saved_rows();
    assert_eq!(generated_saved[0].text, "changed");
    assert_eq!(
        saved.field("text"),
        Some(&Value::String(generated_saved[0].text.clone()))
    );

    actual
        .on(
            "compare",
            Rc::new(move |args| {
                let [
                    Value::StringList(_),
                    Value::RecordList(rows),
                    Value::Bool(_),
                ] = args
                else {
                    panic!("expected callback snapshots");
                };
                change_row(rows, "callback edit");
                Ok(Some(true.into()))
            }),
        )
        .unwrap();
    let original_row = actual_rows.model().row(0).unwrap();
    assert_eq!(
        actual.invoke(
            "compare",
            &[
                Value::StringModel(actual_strings),
                Value::RecordList(actual_rows.clone()),
                false.into(),
            ],
        ),
        Ok(Some(true.into()))
    );
    assert_eq!(actual_rows.model().row(0), Some(original_row));

    let pointer = PointerHandle::default();
    let event = PointerEvent {
        kind: PointerEventKind::Down,
        is_touch: true,
        touch_finger_id: 1,
        ..Default::default()
    };
    pointer.publish_event(&event);
    let points = pointer.touch_points();
    let expected = generated.invoke_copy_points(points.snapshot());
    let Ok(Some(Value::TouchPoints(copied))) =
        actual.invoke("copy-points", &[Value::TouchPoints(points.clone())])
    else {
        panic!("expected a touch point snapshot");
    };
    pointer.publish_event(&PointerEvent {
        kind: PointerEventKind::Up,
        ..event
    });
    assert!(points.snapshot().is_empty());
    assert_eq!(expected.len(), 1);
    assert_eq!(copied.snapshot(), expected);

    let Value::TouchPoints(empty) = actual.get("empty-points").unwrap() else {
        panic!("expected a touch point list");
    };
    assert!(generated.get_empty_points().is_empty());
    assert_eq!(empty.snapshot(), generated.get_empty_points());
    assert_eq!(
        actual.get("styled-copy"),
        Ok(Value::StyledText(generated.get_styled_copy()))
    );
}

#[test]
fn nested_records_compare_host_and_loaded_images_like_generated_rust() {
    use expressions_ui::{ComparedCard, ComparedPicture, ImageRecordEqualityParity};
    use xrack_runtime::{Image, ImageAsset, ImageFormat, LoadedImage, RecordList, RecordValue};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ImageRecordEqualityParity")
        .unwrap();
    let mut generated = ImageRecordEqualityParity::new();
    let record = |source: Value, score: f64| {
        let picture = RecordValue::new(
            "ComparedPicture",
            [("source".into(), source), ("score".into(), score.into())].into(),
        );
        RecordValue::new(
            "ComparedCard",
            [("picture".into(), Value::Record(picture))].into(),
        )
    };
    let card = |source, score| ComparedCard {
        picture: ComparedPicture { source, score },
    };
    let embedded = Image::Embedded {
        format: ImageFormat::Png,
        bytes: b"same image bytes",
        size: [2, 3],
    };
    let loaded = ImageAsset::Loaded(LoadedImage::new(
        ImageFormat::Png,
        b"same image bytes".to_vec(),
        [2, 3],
    ));
    let left = record(Value::ImageAsset(loaded.clone()), 1.0);
    let right = record(Value::Image(embedded.clone()), 1.0);
    actual.set("original", Value::Record(left.clone())).unwrap();
    actual
        .set("candidate", Value::Record(right.clone()))
        .unwrap();
    let ImageAsset::Loaded(loaded) = loaded else {
        unreachable!()
    };
    generated.set_original(card(Image::Loaded(loaded.clone()), 1.0));
    generated.set_candidate(card(embedded.clone(), 1.0));

    let candidates = RecordList::new("ComparedCard", vec![right]);
    actual
        .set(
            "originals",
            Value::RecordList(RecordList::new("ComparedCard", vec![left])),
        )
        .unwrap();
    actual
        .set("candidates", Value::RecordList(candidates.clone()))
        .unwrap();
    generated.set_originals(vec![card(Image::Loaded(loaded.clone()), 1.0)]);
    generated.set_candidates(vec![card(embedded.clone(), 1.0)]);
    for (name, generated_result, expected) in [
        ("same-source", generated.get_same_source(), true),
        ("same-record", generated.get_same_record(), true),
        ("different-record", generated.get_different_record(), false),
        ("same-list", generated.get_same_list(), true),
    ] {
        assert_eq!(generated_result, expected, "{name}");
        assert_eq!(actual.get(name), Ok(expected.into()), "{name}");
    }

    assert!(!candidates.model().set_row(
        0,
        record(Value::ImageAsset(ImageAsset::Loaded(loaded.clone())), 1.0)
    ));
    assert!(
        candidates
            .model()
            .set_row(0, record(Value::Image(Image::Empty), 1.0))
    );
    assert!(
        generated
            .model_candidates()
            .set_row(0, card(Image::Empty, 1.0))
    );
    assert_eq!(
        actual.get("same-list"),
        Ok(generated.get_same_list().into())
    );
    assert_eq!(actual.get("same-list"), Ok(false.into()));

    let nan = record(Value::Image(embedded.clone()), f64::NAN);
    actual.set("original", Value::Record(nan.clone())).unwrap();
    actual.set("candidate", Value::Record(nan)).unwrap();
    generated.set_original(card(embedded.clone(), f64::NAN));
    generated.set_candidate(card(embedded, f64::NAN));
    assert!(!generated.get_same_record());
    assert_eq!(actual.get("same-record"), Ok(false.into()));
}

#[test]
fn host_record_inputs_require_the_generated_field_schema() {
    use std::{cell::Cell, rc::Rc};
    use xrack_interpreter::Error;
    use xrack_runtime::{RecordList, RecordValue};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ImageRecordEqualityParity")
        .unwrap();
    let mut generated = expressions_ui::ImageRecordEqualityParity::new();
    let Value::Record(valid) = actual.get("original").unwrap() else {
        panic!("expected a default card");
    };
    let bad = valid
        .with_field(
            &["picture".into(), "score".into()],
            Value::String("wrong".into()),
        )
        .unwrap();
    let require_path = |error: Error, path: &str| {
        assert!(
            matches!(&error, Error::Evaluation(message) if message.contains(path)),
            "{error}"
        );
    };

    let before = actual.render_shared();
    require_path(
        actual
            .set("original", Value::Record(bad.clone()))
            .unwrap_err(),
        "property original.picture.score",
    );
    assert!(Rc::ptr_eq(&before, &actual.render_shared()));
    assert_eq!(actual.get("original"), Ok(Value::Record(valid.clone())));
    require_path(
        actual
            .set(
                "original",
                Value::Record(RecordValue::new("ComparedCard", Default::default())),
            )
            .unwrap_err(),
        "property original.picture",
    );
    let extra = RecordValue::new(
        "ComparedCard",
        [
            ("picture".into(), valid.field("picture").unwrap().clone()),
            ("extra".into(), Value::Bool(true)),
        ]
        .into(),
    );
    require_path(
        actual.set("original", Value::Record(extra)).unwrap_err(),
        "property original.extra",
    );

    let before_list = actual.get("originals").unwrap();
    let invalid_rows = RecordList::new("ComparedCard", vec![valid.clone(), bad.clone()]);
    require_path(
        actual
            .set("originals", Value::RecordList(invalid_rows))
            .unwrap_err(),
        "property originals[1].picture.score",
    );
    assert_eq!(actual.get("originals"), Ok(before_list));
    let live = RecordList::new("ComparedCard", vec![valid.clone()]);
    actual
        .set("originals", Value::RecordList(live.clone()))
        .unwrap();
    assert_eq!(actual.get("originals"), Ok(Value::RecordList(live.clone())));

    // Caching either host getter must follow the validity of the same live model.
    // A valid-to-valid edit can keep the cached handle and its row identities.
    let get_cached = xrack_runtime::Property::default();
    let model_cached = xrack_runtime::Property::default();
    let get_rows = || get_cached.get(|| actual.get("originals"));
    let get_model = || model_cached.get(|| actual.record_model("originals"));
    let key = live.model().row_key(0);
    assert_eq!(get_rows(), Ok(Value::RecordList(live.clone())));
    assert_eq!(get_model(), Ok(live.clone()));
    let changed = valid
        .with_field(&["picture".into(), "score".into()], Value::Float(2.0))
        .unwrap();
    assert!(live.model().set_row(0, changed));
    assert!(!get_cached.is_dirty());
    assert!(!model_cached.is_dirty());

    assert!(live.model().set_row(0, bad.clone()));
    assert!(get_cached.is_dirty());
    assert!(model_cached.is_dirty());
    require_path(
        get_rows().unwrap_err(),
        "property originals[0].picture.score",
    );
    require_path(
        get_model().unwrap_err(),
        "property originals[0].picture.score",
    );
    require_path(
        actual.get("same-list").unwrap_err(),
        "model ComparedCard[0].picture.score",
    );
    let observed = Rc::new(Cell::new(0));
    actual
        .on("observe-list", {
            let observed = observed.clone();
            Rc::new(move |_| {
                observed.set(observed.get() + 1);
                Ok(None)
            })
        })
        .unwrap();
    require_path(
        actual.invoke("publish", &[]).unwrap_err(),
        "callback observe-list argument 1[0].picture.score",
    );
    assert_eq!(observed.get(), 0);
    require_path(
        actual.invoke("forward-list", &[]).unwrap_err(),
        "callback ignore-model argument 1[0].picture.score",
    );
    assert_eq!(actual.get("received"), Ok(0_i64.into()));
    require_path(
        actual.invoke("return-model", &[]).unwrap_err(),
        "callback return-model return value[0].picture.score",
    );
    assert!(live.model().set_row(0, valid.clone()));
    assert!(get_cached.is_dirty());
    assert!(model_cached.is_dirty());
    assert_eq!(get_rows(), Ok(Value::RecordList(live.clone())));
    assert_eq!(get_model(), Ok(live.clone()));
    assert_eq!(get_model().unwrap().model().row_key(0), key);
    assert_eq!(actual.get("originals"), Ok(Value::RecordList(live)));
    actual.invoke("publish", &[]).unwrap();
    assert_eq!(observed.get(), 1);

    require_path(
        actual
            .invoke("receive", &[Value::Record(bad.clone())])
            .unwrap_err(),
        "callback receive argument 1.picture.score",
    );
    assert_eq!(actual.get("received"), Ok(generated.get_received().into()));
    actual
        .invoke("receive", &[Value::Record(valid.clone())])
        .unwrap();
    generated.invoke_receive(generated.get_original());
    assert_eq!(actual.get("received"), Ok(generated.get_received().into()));
    assert_eq!(generated.get_received(), 1);
    actual.invoke("forward-list", &[]).unwrap();
    generated.invoke_forward_list();
    assert_eq!(actual.get("received"), Ok(generated.get_received().into()));
    assert_eq!(generated.get_received(), 2);
    let Some(Value::RecordList(returned)) = actual.invoke("return-model", &[]).unwrap() else {
        panic!("expected the returned model snapshot");
    };
    assert_eq!(returned.model().snapshot(), vec![valid.clone()]);
    assert_eq!(generated.invoke_return_model(), generated.get_originals());

    actual
        .on(
            "supply",
            Rc::new(move |_| Ok(Some(Value::Record(bad.clone())))),
        )
        .unwrap();
    require_path(
        actual.invoke("supply", &[]).unwrap_err(),
        "callback supply return value.picture.score",
    );
    let returned = valid.clone();
    actual
        .on(
            "supply",
            Rc::new(move |_| Ok(Some(Value::Record(returned.clone())))),
        )
        .unwrap();
    assert_eq!(actual.invoke("supply", &[]), Ok(Some(Value::Record(valid))));
}

#[test]
fn live_record_models_validate_before_rendering_or_sorting() {
    use std::rc::Rc;
    use xrack_runtime::{ControlAction, RecordValue};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("LiveRecordValidationParity")
        .unwrap();
    let mut generated = expressions_ui::LiveRecordValidationParity::new();
    let Value::RecordList(rows) = actual.get("rows").unwrap() else {
        panic!("expected live rows");
    };
    let model = rows.model();
    let key = model.row_key(1);
    let score = ["picture".into(), "score".into()];
    let valid = model.row(1).unwrap();
    let invalid = valid.with_field(&score, "wrong".to_owned().into()).unwrap();
    let compare = |actual: &Instance, generated: &expressions_ui::LiveRecordValidationParity| {
        assert_same_scene(&actual.try_render().unwrap(), &generated.render());
    };
    compare(&actual, &generated);

    let before = actual.try_render().unwrap();
    let changed = valid.with_field(&score, 3.0.into()).unwrap();
    assert!(model.set_row(1, changed));
    let generated_original = generated.model_rows().row(1).unwrap();
    let mut changed = generated_original.clone();
    changed.picture.score = 3.0;
    assert!(generated.model_rows().set_row(1, changed));
    assert!(Rc::ptr_eq(&before, &actual.try_render().unwrap()));
    assert!(model.set_row(1, valid.clone()));
    assert!(generated.model_rows().set_row(1, generated_original));

    let require_row = |error: xrack_interpreter::Error, row: usize| {
        let path = format!("[{row}].picture.score");
        assert!(error.to_string().contains(&path), "{error}");
    };
    let render_error = || match actual.try_render() {
        Err(error) => error,
        Ok(_) => panic!("rendered an invalid record model"),
    };
    for mode in [0, 1, 2] {
        actual.set("mode", mode.into()).unwrap();
        generated.set_mode(mode);
        compare(&actual, &generated);
        let old = actual.try_render().unwrap();
        assert!(model.set_row(1, invalid.clone()));
        require_row(render_error(), 1);
        if mode == 1 {
            let mut ui = actual.clone();
            assert!(!ui.control_at(&old, &[1], ControlAction::SortColumn(0)));
            require_row(actual.take_error().unwrap(), 1);
        }
        assert!(model.set_row(1, valid.clone()));
        assert_eq!(model.row_key(1), key);
        compare(&actual, &generated);
        if mode == 1 {
            let mut ui = actual.clone();
            assert!(ui.control_at(
                &actual.try_render().unwrap(),
                &[1],
                ControlAction::SortColumn(0)
            ));
            assert!(generated.control_at(&generated.render(), &[1], ControlAction::SortColumn(0)));
            compare(&actual, &generated);
        }
    }

    let bad = RecordValue::new("OtherRow", Default::default());
    model.push(bad);
    let error = render_error().to_string();
    assert!(
        error.contains("[2]") && error.contains("OtherRow"),
        "{error}"
    );
    assert!(model.insert(0, valid));
    let error = render_error().to_string();
    assert!(
        error.contains("[3]") && error.contains("OtherRow"),
        "{error}"
    );
    model.remove(3).unwrap();
    model.remove(0).unwrap();
    compare(&actual, &generated);
}

#[test]
fn record_model_validation_checks_only_inserted_or_edited_rows() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{RecordList, RecordRowValidator, RecordValue};

    let row = |value| RecordValue::new("Row", [("value".into(), Value::Int(value))].into());
    let list = RecordList::new("Row", (0..64).map(row).collect());
    let checks = Rc::new(Cell::new(0));
    let validator: Rc<RecordRowValidator> = Rc::new({
        let checks = checks.clone();
        move |_, _| {
            checks.set(checks.get() + 1);
            Ok(())
        }
    });
    list.validate_rows(&validator).unwrap();
    assert_eq!(checks.get(), 64);
    let model = list.model();
    assert!(model.set_row(1, row(64)));
    assert!(model.insert(2, row(65)));
    assert!(model.sort_by(|left, right| {
        let value = |row: &RecordValue| match row.field("value") {
            Some(Value::Int(value)) => *value,
            _ => unreachable!(),
        };
        value(left).cmp(&value(right))
    }));
    model.remove(0).unwrap();
    list.validate_rows(&validator).unwrap();
    list.validate_rows_untracked(&validator).unwrap();
    assert_eq!(checks.get(), 66);
}

#[test]
fn projected_row_input_samples_the_model_once() {
    use expressions_ui::ProjectedDelegateModelParity;
    use std::{cell::RefCell, rc::Rc};
    use xrack_layout::{Interaction, Size};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ProjectedDelegateModelParity")
        .unwrap();
    let mut expected = ProjectedDelegateModelParity::new();
    let input = Interaction::default();
    let size = Size::new(240.0, 80.0);
    let scene = prepare_list(&actual, &input, size).0;
    let compiled = prepare_list(&expected, &input, size).0;
    let actual_reads = Rc::new(RefCell::new(Vec::new()));
    let compiled_reads = Rc::new(RefCell::new(Vec::new()));
    actual
        .on("use-first", {
            let owner = actual.as_weak();
            let reads = actual_reads.clone();
            Rc::new(move |args| {
                let [Value::Int(revision)] = args else {
                    unreachable!()
                };
                reads.borrow_mut().push(*revision);
                owner
                    .upgrade()
                    .unwrap()
                    .set("revision", (revision + 1).into())
                    .unwrap();
                Ok(Some((*revision == 0).into()))
            })
        })
        .unwrap();
    expected.on_use_first({
        let owner = expected.as_weak();
        let reads = compiled_reads.clone();
        move |revision| {
            reads.borrow_mut().push(revision);
            owner.upgrade().unwrap().set_revision(revision + 1);
            revision == 0
        }
    });

    for slot in [0, 1] {
        let path = [0, 0, 0, 0, slot];
        let label = if slot == 0 { "text" } else { "title" };
        assert_eq!(scene.at_path(&path).unwrap().text(label), Some("first"));
        assert_eq!(compiled.at_path(&path).unwrap().text(label), Some("first"));
        let actual_handled = actual.dispatch_at(&scene, &path, "clicked");
        let compiled_handled = expected.dispatch_at(&compiled, &path, "clicked");
        assert_eq!(actual_reads.take(), [0], "interpreted slot {slot}");
        assert_eq!(compiled_reads.take(), [0], "compiled slot {slot}");
        assert!(
            !actual_handled && !compiled_handled,
            "invalidated slot {slot}"
        );
        actual.set("revision", 0_i64.into()).unwrap();
        expected.set_revision(0);
    }
    assert_eq!(actual.get("activated"), Ok(0_i64.into()));
    assert_eq!(expected.get_activated(), 0);
    assert_eq!(actual.get("expanded"), Ok(true.into()));
    assert!(expected.get_expanded());

    let cell = [0, 0, 0, 1];
    for (ui, scene) in [
        (&mut actual as &mut dyn Component, &scene),
        (&mut expected, &compiled),
    ] {
        assert_eq!(scene.at_path(&cell).unwrap().text("text"), Some("first"));
        assert!(!ui.commit_table_cell(scene, &cell, "first", "discarded".into()));
    }
    assert!(actual_reads.take().is_empty(), "interpreted cell");
    assert!(compiled_reads.take().is_empty(), "compiled cell");
    actual.set("revision", 0_i64.into()).unwrap();
    expected.set_revision(0);

    actual
        .on("use-first", Rc::new(|_| Ok(Some(true.into()))))
        .unwrap();
    expected.on_use_first(|_| true);
    for (ui, scene) in [
        (&mut actual as &mut dyn Component, scene),
        (&mut expected, compiled),
    ] {
        assert!(ui.dispatch_at(&scene, &[0, 0, 0, 0, 0], "clicked"));
        assert!(ui.dispatch_at(&scene, &[0, 0, 0, 0, 1], "clicked"));
        assert!(!ui.commit_table_cell(&scene, &cell, "first", "edited".into()));
    }
    assert_eq!(actual.get("activated"), Ok(1_i64.into()));
    assert_eq!(expected.get_activated(), 1);
    assert_eq!(actual.get("expanded"), Ok(false.into()));
    assert!(!expected.get_expanded());
    let first = actual.record_model("first").unwrap();
    assert_eq!(
        first.model().row(0).unwrap().field("label"),
        Some(&"first".to_owned().into())
    );
    assert_eq!(expected.model_first().row(0).unwrap().label, "first");
    let second = actual.record_model("second").unwrap();
    assert_eq!(
        second.model().row(0).unwrap().field("label"),
        Some(&"second".to_owned().into())
    );
    assert_eq!(expected.model_second().row(0).unwrap().label, "second");
    assert_eq!(actual.take_error(), None);
}

#[test]
fn nested_repetition_matches_generated_scene_and_model_replacement() {
    use std::rc::Rc;

    let source = include_str!("../../../language/expressions.xr");
    let preview =
        xrack_compiler::prepare_preview(source, "expressions.xr", Default::default()).unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("LazyList")
        .unwrap();
    let mut generated = expressions_ui::LazyList::new();
    generated.on_row_label(|item, index, suffix| format!("{index} {item}{suffix}"));
    generated.on_row_index(|index| index.to_string());
    generated.on_detail_label(|item, index, detail| format!("{index} {item}: {detail}"));
    interpreted
        .on(
            "row-label",
            Rc::new(|values| {
                let [
                    Value::String(item),
                    Value::Int(index),
                    Value::String(suffix),
                ] = values
                else {
                    unreachable!()
                };
                Ok(Some(Value::String(format!("{index} {item}{suffix}"))))
            }),
        )
        .unwrap();
    interpreted
        .on(
            "row-index",
            Rc::new(|values| {
                let [Value::Int(index)] = values else {
                    unreachable!()
                };
                Ok(Some(Value::String(index.to_string())))
            }),
        )
        .unwrap();
    interpreted
        .on(
            "detail-label",
            Rc::new(|values| {
                let [Value::String(item), Value::Int(index), Value::Int(detail)] = values else {
                    unreachable!()
                };
                Ok(Some(Value::String(format!("{index} {item}: {detail}"))))
            }),
        )
        .unwrap();

    for items in [vec!["A", "B", "C"], vec!["D", "E", "F", "G"], vec![]] {
        let items: Vec<String> = items.into_iter().map(str::to_owned).collect();
        interpreted
            .set("items", Value::StringList(items.clone()))
            .unwrap();
        generated.set_items(items);
        assert_same_scene(&interpreted.try_render().unwrap(), &generated.render());
    }
}

#[test]
fn record_grid_rows_and_selection_match_compiler() {
    let source = include_str!("../../../../examples/list/list.xr");
    let preview = xrack_compiler::prepare_preview(source, "list.xr", Default::default()).unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("GridDemo")
        .unwrap();
    let mut generated = list_ui::GridDemo::new();
    let scene = interpreted.try_render().unwrap();
    let expected = generated.render();
    assert_same_scene(&scene, &expected);
    let path = &[0, 1];
    let actual_rows = interpreted.list_rows(path, 0..2);
    let expected_rows = generated.list_rows(path, 0..2);
    assert_eq!(actual_rows.len(), expected_rows.len());
    for (actual, expected) in actual_rows.iter().zip(&expected_rows) {
        assert_same_scene(actual, expected);
    }
    let action = xrack_runtime::ControlAction::Select(1);
    assert!(interpreted.control_at(&scene, path, action));
    assert!(generated.control_at(&expected, path, action));
    assert_eq!(
        interpreted.get("selections").unwrap(),
        Value::Int(generated.get_selections())
    );
    assert_same_scene(&interpreted.try_render().unwrap(), &generated.render());
}

#[test]
fn record_choice_matches_compiler_for_value_roles_and_disabled_rows() {
    use xrack_runtime::{
        ControlAction, choice_enabled, combo_count, combo_index, combo_label, combo_value,
    };

    let source = include_str!("../../../../examples/selection/selection.xr");
    let preview =
        xrack_compiler::prepare_preview(source, "selection.xr", Default::default()).unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("RecordComboDemo")
        .unwrap();
    let mut generated = selection_ui::RecordComboDemo::new();
    let path = &[1];
    let check = |scene: &Node, expected: &Node| {
        let actual = scene.at_path(path).unwrap();
        let expected = expected.at_path(path).unwrap();
        assert_eq!(combo_count(actual), combo_count(expected));
        assert_eq!(combo_index(actual), combo_index(expected));
        for index in 0..combo_count(expected) {
            assert_eq!(combo_label(actual, index), combo_label(expected, index));
            assert_eq!(combo_value(actual, index), combo_value(expected, index));
            assert_eq!(
                choice_enabled(actual, index),
                choice_enabled(expected, index)
            );
        }
    };
    let scene = interpreted.try_render().unwrap();
    let expected = generated.render();
    check(&scene, &expected);
    assert!(!interpreted.control_at(&scene, path, ControlAction::Select(3)));
    assert!(!generated.control_at(&expected, path, ControlAction::Select(3)));
    assert!(interpreted.control_at(&scene, path, ControlAction::Select(1)));
    assert!(generated.control_at(&expected, path, ControlAction::Select(1)));
    assert_eq!(
        interpreted.get("code").unwrap(),
        Value::Int(generated.get_code())
    );
    assert_eq!(
        interpreted.get("selected-code").unwrap(),
        Value::Int(generated.get_selected_code())
    );
    check(&interpreted.try_render().unwrap(), &generated.render());

    interpreted.set("editable", Value::Bool(true)).unwrap();
    generated.set_editable(true);
    for ui in [&mut interpreted as &mut dyn Component, &mut generated] {
        assert!(ui.control_at(&ui.render(), path, ControlAction::AcceptComboText));
        assert!(ui.edit_at(&ui.render(), path, "Build archive".into()));
        assert!(!ui.control_at(&ui.render(), path, ControlAction::AcceptComboText));
    }
    assert_eq!(generated.get_code(), 100);
    assert_eq!(interpreted.get("code"), Ok(100_i64.into()));
    assert_eq!(generated.get_accepted_text(), "Shared workspace");
    assert_eq!(
        interpreted.get("accepted-text"),
        Ok(Value::String("Shared workspace".into()))
    );

    let scene = interpreted.try_render().unwrap();
    let expected = generated.render();
    assert!(interpreted.edit_at(&scene, path, "Build".into()));
    assert!(generated.edit_at(&expected, path, "Build".into()));
    let scene = interpreted.try_render().unwrap();
    let expected = generated.render();
    assert!(interpreted.control_at(&scene, path, ControlAction::AcceptComboText));
    assert!(generated.control_at(&expected, path, ControlAction::AcceptComboText));
    assert_eq!(
        interpreted.get("code").unwrap(),
        Value::Int(generated.get_code())
    );
    assert_eq!(
        interpreted.get("accepted-text").unwrap(),
        Value::String(generated.get_accepted_text())
    );
    check(&interpreted.try_render().unwrap(), &generated.render());
}

#[test]
fn standard_list_matches_compiler_for_string_and_record_models() {
    let source = include_str!("../../../../examples/list/list.xr");
    let preview = xrack_compiler::prepare_preview(source, "list.xr", Default::default()).unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("StandardListDemo")
        .unwrap();
    let mut generated = list_ui::StandardListDemo::new();
    let scene = interpreted.try_render().unwrap();
    let expected = generated.render();
    assert_same_scene(&scene, &expected);
    for path in [&[1][..], &[2][..]] {
        let actual = interpreted.list_rows(path, 0..3);
        let expected = generated.list_rows(path, 0..3);
        assert_eq!(actual.len(), 3);
        assert_eq!(actual.len(), expected.len());
        for (actual, expected) in actual.iter().zip(&expected) {
            assert_same_scene(actual, expected);
        }
    }
    let action = xrack_runtime::ControlAction::Select(2);
    assert!(interpreted.control_at(&scene, &[2], action));
    assert!(generated.control_at(&expected, &[2], action));
    assert_eq!(
        interpreted.get("selections").unwrap(),
        Value::Int(generated.get_selections())
    );
    assert_same_scene(&interpreted.try_render().unwrap(), &generated.render());
}

#[test]
fn programmatic_list_selection_uses_current_model_order_in_both_backends() {
    #[derive(Clone, Copy)]
    enum Command {
        Row(i64),
        Toggle(i64),
        Key(i64),
        Source(i64),
        All,
        Clear,
    }
    fn exercise<C>(
        mut ui: C,
        invoke: impl Fn(&mut C, Command),
        state: impl Fn(&C) -> (i64, i64, bool, bool),
        events: impl Fn(&C) -> i64,
        hide_all_but_second_item: impl FnOnce(&mut C),
    ) {
        assert_eq!(state(&ui), (-1, 0, false, false));
        for (command, expected) in [
            (Command::Row(0), (10, 1, true, true)),
            (Command::Toggle(2), (40, 2, true, true)),
            (Command::Key(40), (40, 1, true, false)),
            (Command::Toggle(2), (40, 0, false, false)),
            (Command::Source(0), (10, 1, true, true)),
            (Command::Source(1), (10, 1, true, true)),
            (Command::All, (10, 6, true, true)),
            (Command::Clear, (10, 0, false, false)),
            (Command::Row(0), (10, 1, true, true)),
        ] {
            invoke(&mut ui, command);
            assert_eq!(state(&ui), expected);
        }

        // The retained hidden item and the new projection both have size one.
        hide_all_but_second_item(&mut ui);
        assert_eq!(state(&ui), (10, 1, true, false));
        let before = events(&ui);
        invoke(&mut ui, Command::All);
        assert_eq!(state(&ui), (10, 1, true, true));
        assert_eq!(events(&ui), before + 1);
    }

    exercise(
        list_ui::MultiSelectDemo::new(),
        |ui, command| match command {
            Command::Row(row) => ui.invoke_select_grid_row(row),
            Command::Toggle(row) => ui.invoke_toggle_grid_row(row),
            Command::Key(key) => ui.invoke_select_grid_key(key),
            Command::Source(source) => ui.invoke_select_grid_source(source),
            Command::All => ui.invoke_select_all_records(),
            Command::Clear => ui.invoke_clear_selections(),
        },
        |ui| {
            (
                ui.get_tile_key(),
                ui.get_actual_grid_selection(),
                ui.get_grid_has_selection(),
                ui.get_inspected_selected(),
            )
        },
        |ui| ui.get_grid_selection_events(),
        |ui| {
            let rows = ui.model_records();
            for (index, mut row) in rows.snapshot().into_iter().enumerate() {
                if row.id != 30 && row.shown {
                    row.shown = false;
                    assert!(rows.set_row(index, row));
                }
            }
        },
    );

    let number = |ui: &Instance, name| match ui.get(name).unwrap() {
        Value::Int(value) => value,
        _ => panic!("expected integer {name}"),
    };
    let boolean = |ui: &Instance, name| match ui.get(name).unwrap() {
        Value::Bool(value) => value,
        _ => panic!("expected bool {name}"),
    };
    exercise(
        interpret_list_fixture("MultiSelectDemo"),
        |ui, command| {
            let (name, value) = match command {
                Command::Row(row) => ("select-grid-row", Some(row)),
                Command::Toggle(row) => ("toggle-grid-row", Some(row)),
                Command::Key(key) => ("select-grid-key", Some(key)),
                Command::Source(source) => ("select-grid-source", Some(source)),
                Command::All => ("select-all-records", None),
                Command::Clear => ("clear-selections", None),
            };
            let args = value.map(Value::Int);
            ui.invoke(name, args.as_slice()).unwrap();
        },
        |ui| {
            (
                number(ui, "tile-key"),
                number(ui, "actual-grid-selection"),
                boolean(ui, "grid-has-selection"),
                boolean(ui, "inspected-selected"),
            )
        },
        |ui| number(ui, "grid-selection-events"),
        |ui| {
            let Value::RecordList(records) = ui.get("records").unwrap() else {
                panic!("expected records");
            };
            for (index, row) in records.model().snapshot().into_iter().enumerate() {
                if row.field("id") != Some(&Value::Int(30))
                    && row.field("shown") == Some(&Value::Bool(true))
                {
                    let row = row.with_field(&["shown".into()], false.into()).unwrap();
                    assert!(records.model().set_row(index, row));
                }
            }
            assert_eq!(ui.take_error(), None);
        },
    );

    let mut native = list_ui::TypeaheadDemo::new();
    let interpreted = interpret_list_fixture("TypeaheadDemo");
    native.invoke_choose_string(2);
    interpreted
        .invoke("choose-string", &[Value::Int(2)])
        .unwrap();
    assert_eq!(native.get_selected_string(), 2);
    assert_eq!(native.get_string_selection_count(), 1);
    assert_eq!(interpreted.get("selected-string"), Ok(Value::Int(2)));
    assert_eq!(interpreted.get("string-selection-count"), Ok(Value::Int(1)));
}

#[test]
fn programmatic_undo_stays_with_the_model_present_when_invoked() {
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::{RecordList, VecModel};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("HistoryCallbackParity")
        .unwrap();
    let mut compiled = expressions_ui::HistoryCallbackParity::new();
    let input = Interaction::default();
    let size = Size::new(420.0, 240.0);
    let (scene, _) = prepare_list(&interpreted, &input, size);
    let (expected, _) = prepare_list(&compiled, &input, size);
    let cell = [0, 0, 0, 0];
    assert!(interpreted.commit_table_cell(&scene, &cell, "one", "edited".into()));
    assert!(compiled.commit_table_cell(&expected, &cell, "one", "edited".into()));

    let edited = interpreted.record_model("rows").unwrap();
    let compiled_edited = compiled.model_rows();
    let other = RecordList::new("HistoryCallbackRow", edited.model().snapshot());
    let compiled_other = VecModel::from(compiled_edited.snapshot());
    interpreted
        .set("rows", Value::RecordList(other.clone()))
        .unwrap();
    compiled.bind_model_rows(compiled_other.clone());
    let samples = Rc::new(Cell::new(0));
    let compiled_samples = Rc::new(Cell::new(0));
    interpreted
        .on("record-history", {
            let weak = interpreted.as_weak();
            let edited = edited.clone();
            let samples = samples.clone();
            Rc::new(move |_| {
                if samples.replace(samples.get() + 1) == 0 {
                    weak.upgrade()
                        .unwrap()
                        .set("rows", Value::RecordList(edited.clone()))
                        .unwrap();
                }
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    compiled.on_record_history({
        let weak = compiled.as_weak();
        let edited = compiled_edited.clone();
        let samples = compiled_samples.clone();
        move || {
            if samples.replace(samples.get() + 1) == 0 {
                weak.upgrade().unwrap().bind_model_rows(edited.clone());
            }
            true
        }
    });

    interpreted.invoke("undo-edit", &[]).unwrap();
    compiled.invoke_undo_edit();
    assert_eq!((samples.get(), compiled_samples.get()), (1, 1));
    assert_eq!(interpreted.record_model("rows").unwrap(), edited);
    assert_eq!(compiled.model_rows(), compiled_edited);
    let assert_edited = |text: &str| {
        assert_eq!(
            edited.model().row(0).unwrap().field("direct"),
            Some(&Value::String(text.into()))
        );
        assert_eq!(compiled_edited.row(0).unwrap().direct, text);
    };
    assert_edited("edited");
    interpreted.invoke("undo-edit", &[]).unwrap();
    compiled.invoke_undo_edit();
    assert_edited("one");
    assert_eq!(
        other.model().row(0).unwrap().field("direct"),
        Some(&Value::String("edited".into()))
    );
    assert_eq!(compiled_other.row(0).unwrap().direct, "edited");
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn nested_clipboard_paste_from_mlir_matches_generated_field_history() {
    let source = include_str!("../../../../examples/table/records.xr");
    let preview =
        xrack_compiler::prepare_preview(source, "records.xr", Default::default()).unwrap();
    let interpreted = xrack_interpreter::load_mlir(&preview.module.to_mlir())
        .unwrap()
        .create("NestedRecordsDemo")
        .unwrap();
    let generated = records_ui::NestedRecordsDemo::new();
    let actual_rows = interpreted.record_model("records").unwrap();
    let generated_rows = generated.model_records();
    let note_path = ["reserve".into(), "note".into()];
    let available_path = ["reserve".into(), "available".into()];
    let table = [0, 2];
    for ui in [&interpreted as &dyn Component, &generated] {
        let scene = ui.render_shared();
        let paste = || ui.prepare_table_paste(&scene, &table, 0, vec![3]).unwrap();
        assert!(!paste()("pending\n\"\""));
        assert!(paste()("first\nsecond"));
    }
    let compare = |notes: [&str; 2], available| {
        for (index, note) in notes.into_iter().enumerate() {
            let actual = actual_rows.model().row(index).unwrap();
            let expected = generated_rows.row(index).unwrap();
            assert_eq!(
                actual.field_path(&note_path),
                Some(&Value::String(note.into()))
            );
            assert_eq!(expected.reserve.note, note);
            let available = index != 0 || available;
            assert_eq!(
                actual.field_path(&available_path),
                Some(&Value::Bool(available))
            );
            assert_eq!(expected.reserve.available, available);
        }
    };
    compare(["first", "second"], true);
    let actual = actual_rows
        .model()
        .row(0)
        .unwrap()
        .with_field(&available_path, false.into())
        .unwrap();
    assert!(actual_rows.model().set_row(0, actual));
    let mut generated_row = generated_rows.row(0).unwrap();
    generated_row.reserve.available = false;
    assert!(generated_rows.set_row(0, generated_row));
    for (redo, notes) in [(false, ["Spare", "Spare"]), (true, ["first", "second"])] {
        for ui in [&interpreted as &dyn Component, &generated] {
            assert!(ui.replay_table_edit_at(&ui.render_shared(), &table, redo));
        }
        compare(notes, false);
    }
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn filtered_item_actions_read_the_source_model_once_per_input() {
    use expressions_ui::FilteredItemActionRouteParity;
    use std::{cell::RefCell, rc::Rc};
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::ControlAction::ActivateAction;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("FilteredItemActionRouteParity")
        .unwrap();
    let mut generated = FilteredItemActionRouteParity::new();
    let input = Interaction::default();
    let size = Size::new(300.0, 120.0);
    let scene = prepare_list(&interpreted, &input, size).0;
    let compiled = prepare_list(&generated, &input, size).0;
    let reads = Rc::new(RefCell::new(Vec::new()));
    let path = [0, 1, 0];
    interpreted
        .on("use-rows", {
            let owner = interpreted.as_weak();
            let reads = reads.clone();
            Rc::new(move |args| {
                let [Value::Int(revision)] = args else {
                    unreachable!()
                };
                reads.borrow_mut().push(*revision);
                owner
                    .upgrade()
                    .unwrap()
                    .set("revision", (revision + 1).into())
                    .unwrap();
                Ok(Some((*revision == 0).into()))
            })
        })
        .unwrap();
    generated.on_use_rows({
        let owner = generated.as_weak();
        let reads = reads.clone();
        move |revision| {
            reads.borrow_mut().push(revision);
            owner.upgrade().unwrap().set_revision(revision + 1);
            revision == 0
        }
    });
    assert!(!interpreted.control_at(&scene, &path, ActivateAction));
    assert_eq!(reads.take(), [0], "interpreter");
    assert!(!generated.control_at(&compiled, &path, ActivateAction));
    assert_eq!(reads.take(), [0], "generated Rust");
    assert_eq!(interpreted.get("activations"), Ok(0_i64.into()));
    assert_eq!(generated.get_activations(), 0);

    interpreted
        .on("use-rows", Rc::new(|_| Ok(Some(true.into()))))
        .unwrap();
    generated.on_use_rows(|_| true);
    assert!(interpreted.control_at(&scene, &path, ActivateAction));
    assert!(generated.control_at(&compiled, &path, ActivateAction));
    assert_eq!(interpreted.get("activations"), Ok(1_i64.into()));
    assert_eq!(generated.get_activations(), 1);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn row_toggle_rechecks_the_edited_field_before_sampling_history() {
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::CheckState;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let size = Size::new(420.0, 300.0);
    for view in [0, 1] {
        for change_target in [false, true] {
            let mut interpreted = program.create("RowToggleInputParity").unwrap();
            let mut compiled = expressions_ui::RowToggleInputParity::new();
            let scene = prepare_list(&interpreted, &Interaction::default(), size).0;
            let expected = prepare_list(&compiled, &Interaction::default(), size).0;
            let records = interpreted.record_model("rows").unwrap();
            let model = records.model();
            let compiled_model = compiled.model_rows();
            let (field, value) = if change_target {
                ("state", CheckState::Checked.into())
            } else {
                ("checked", true.into())
            };
            interpreted
                .on("read-tristate", {
                    let model = model.clone();
                    let row = model
                        .row(0)
                        .unwrap()
                        .with_field(&[field.into()], value)
                        .unwrap();
                    Rc::new(move |_| {
                        assert!(model.set_row(0, row.clone()));
                        Ok(Some(true.into()))
                    })
                })
                .unwrap();
            compiled.on_read_tristate({
                let model = compiled_model.clone();
                let mut row = model.row(0).unwrap();
                if change_target {
                    row.state = CheckState::Checked;
                } else {
                    row.checked = true;
                }
                move || {
                    assert!(model.set_row(0, row.clone()));
                    true
                }
            });
            let interpreted_history = Rc::new(Cell::new(0));
            let compiled_history = Rc::new(Cell::new(0));
            interpreted
                .on("record-history", {
                    let calls = interpreted_history.clone();
                    Rc::new(move |_| {
                        calls.set(calls.get() + 1);
                        Ok(Some(true.into()))
                    })
                })
                .unwrap();
            compiled.on_record_history({
                let calls = compiled_history.clone();
                move || {
                    calls.set(calls.get() + 1);
                    true
                }
            });
            let path = [0, view, 0, 0, 1];
            assert_eq!(
                interpreted.dispatch_at(&scene, &path, "clicked"),
                !change_target
            );
            assert_eq!(
                compiled.dispatch_at(&expected, &path, "clicked"),
                !change_target
            );
            let history_calls = u32::from(view == 0 && !change_target);
            assert_eq!(interpreted_history.get(), history_calls);
            assert_eq!(compiled_history.get(), history_calls);
            let state = if change_target {
                CheckState::Checked
            } else {
                CheckState::PartiallyChecked
            };
            let row = model.row(0).unwrap();
            assert_eq!(row.field("checked"), Some(&(!change_target).into()));
            assert_eq!(row.field("state"), Some(&state.into()));
            let row = compiled_model.row(0).unwrap();
            assert_eq!((row.checked, row.state), (!change_target, state));
            if history_calls == 1 {
                assert!(interpreted.replay_table_edit_at(&scene, &[0, view], false));
                assert!(compiled.replay_table_edit_at(&expected, &[0, view], false));
                let row = model.row(0).unwrap();
                assert_eq!(row.field("checked"), Some(&true.into()));
                assert_eq!(row.field("state"), Some(&CheckState::Unchecked.into()));
                let row = compiled_model.row(0).unwrap();
                assert_eq!((row.checked, row.state), (true, CheckState::Unchecked));
            }
            assert_eq!(interpreted.take_error(), None);
        }
    }
}

#[test]
fn tumbler_rejects_replaced_models_and_preserves_wrapping() {
    use controls_ui::TumblerDemo;
    use xrack_runtime::Tumbler;

    let mut actual = interpret_controls_fixture("TumblerDemo");
    let mut expected = TumblerDemo::new();
    let path = [1];
    let stale = actual.render();
    let expected_stale = expected.render();
    let old_wheel = Tumbler::from_node(stale.at_path(&path).unwrap());
    let expected_old_wheel = Tumbler::from_node(expected_stale.at_path(&path).unwrap());
    let action = old_wheel.select(1).unwrap();
    let expected_action = expected_old_wheel.select(1).unwrap();
    let hours = vec!["zero".into(), "one".into(), "two".into()];
    actual
        .set("hours", Value::StringList(hours.clone()))
        .unwrap();
    expected.set_hours(hours);
    assert!(!actual.control_at(&stale, &path, action));
    assert!(!expected.control_at(&expected_stale, &path, expected_action));
    for ui in [&mut actual as &mut dyn Component, &mut expected] {
        let scene = ui.render();
        let wheel = Tumbler::from_node(scene.at_path(&path).unwrap());
        assert_eq!(wheel.selected(), Some(2));
        assert!(wheel.wraps());
        let next = wheel.step(1).and_then(|index| wheel.select(index)).unwrap();
        assert!(ui.control_at(&scene, &path, next));
        assert!(!ui.control_at(&scene, &path, next));
    }
    assert_eq!(actual.get("hour").unwrap(), Value::Int(0));
    assert_eq!(actual.get("changes").unwrap(), Value::Int(1));
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn model_tabs_keep_editor_state_and_track_headers_selection_and_count() {
    use navigation_ui::ModelTabsDemo;
    use xrack_layout::{Interaction, NavigationKey, Size};
    use xrack_runtime::{ControlAction, group_index};

    let mut actual = interpret_navigation_fixture("ModelTabsDemo");
    let mut generated = ModelTabsDemo::new();
    let size = Size::new(560.0, 312.0);

    fn editor(ui: &impl Component, index: usize, text: &str) -> Node {
        let scene = ui.render();
        let tabs = scene.at_path(&[0]).unwrap();
        assert_eq!(group_index(tabs), Some(index));
        assert_eq!(
            tabs.children
                .iter()
                .filter(|tab| !tab.children.is_empty())
                .count(),
            1
        );
        assert_eq!(scene.find("editor-title").unwrap().text("text"), Some(text));
        scene
    }

    fn edit_switch_and_resume(ui: &mut impl Component) {
        let scene = editor(ui, 1, "Draft · Edit 0 times");
        assert_eq!(
            scene.at_path(&[0, 2]).unwrap().text("accessible-name"),
            Some("Documents Notes")
        );
        assert!(ui.dispatch_at(&scene, &[0, 1, 0, 1], "clicked"));
        let stale = editor(ui, 1, "Draft · Edit 1 times");
        assert!(ui.control_at(&stale, &[0], ControlAction::Select(2)));
        editor(ui, 2, "Notes · Edit 0 times");
        assert!(!ui.dispatch_at(&stale, &[0, 1, 0, 1], "clicked"));
        let scene = ui.render();
        assert!(ui.control_at(&scene, &[0], ControlAction::Select(1)));
        editor(ui, 1, "Draft · Edit 1 times");
    }

    edit_switch_and_resume(&mut actual);
    edit_switch_and_resume(&mut generated);

    actual.set("mirrored", true.into()).unwrap();
    generated.set_mirrored(true);
    actual.set("notes-enabled", false.into()).unwrap();
    generated.set_notes_enabled(false);
    fn rtl_keyboard(ui: &mut impl Component, size: Size) {
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(ui, &input, size);
        let (home, draft, notes) = (
            layout.at_path(&[0, 0]).unwrap().tab_header.unwrap(),
            layout.at_path(&[0, 1]).unwrap().tab_header.unwrap(),
            layout.at_path(&[0, 2]).unwrap().tab_header.unwrap(),
        );
        assert!(home.x > draft.x && draft.x > notes.x);
        input.focus_next(&scene, &layout, false);
        assert!(input.is_focused(&[0, 1]));
        let next = input
            .group_key(&scene, &layout, NavigationKey::Left)
            .unwrap();
        assert_eq!(next.action, ControlAction::Select(0));
        assert!(ui.control_at(&scene, &next.path, next.action));
        editor(ui, 0, "Overview · Edit 0 times");
        assert!(ui.control_at(&ui.render(), &[0], ControlAction::Select(1)));
    }
    rtl_keyboard(&mut actual, size);
    rtl_keyboard(&mut generated, size);

    actual.set("notes-visible", false.into()).unwrap();
    generated.set_notes_visible(false);
    actual.set("side", true.into()).unwrap();
    generated.set_side(true);
    let actual_layout = prepare_list(&actual, &Interaction::default(), size).1;
    let expected_layout = prepare_list(&generated, &Interaction::default(), size).1;
    assert!(actual_layout.at_path(&[0, 2]).unwrap().tab_header.is_none());
    assert!(
        expected_layout
            .at_path(&[0, 2])
            .unwrap()
            .tab_header
            .is_none()
    );
    let selected = expected_layout.at_path(&[0, 1]).unwrap();
    assert!(selected.tab_header.unwrap().x > selected.bounds.x);
    assert_eq!(
        selected.tab_header,
        actual_layout.at_path(&[0, 1]).unwrap().tab_header
    );
    assert_eq!(actual.get("page-count"), Ok(3_i64.into()));
    assert_eq!(generated.get_page_count(), 3);

    let Value::RecordList(rows) = actual.get("documents").unwrap() else {
        panic!("expected documents");
    };
    assert!(rows.model().remove(0).is_some());
    assert!(generated.model_documents().remove(0).is_some());
    editor(&actual, 0, "Draft · Edit 1 times");
    editor(&generated, 0, "Draft · Edit 1 times");
    assert_eq!(actual.get("page-count"), Ok(2_i64.into()));
    assert_eq!(generated.get_page_count(), 2);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn swipe_pages_restore_focus_on_keyboard_touch_and_model_move() {
    use navigation_ui::ModelSwipeDemo;
    use std::time::{Duration, Instant};
    use xrack_layout::{
        Interaction, NavigationKey, Point, ScrollGestureKind, Size, StackTransitions,
    };

    fn exercise(ui: &mut impl Component) {
        let mut input = Interaction::default();
        let size = Size::new(520.0, 286.0);
        let (scene, frame) = prepare_list(ui, &input, size);
        let draft = scene.row_key_at(&[1, 1]).unwrap();
        let details = input
            .accessibility_target(&scene, &frame, &[1, 1, 0, 2])
            .unwrap();
        input.focus_target(&scene, &frame, details);

        let next = input
            .swipe_key(&scene, &frame, NavigationKey::Right)
            .unwrap();
        assert!(ui.control_at(&scene, &next.path, next.action));
        let (notes_scene, notes_frame) = prepare_list(ui, &input, size);
        let mut transitions = StackTransitions::default();
        let start = Instant::now();
        transitions.update((&scene, &frame), (&notes_scene, &notes_frame), start);
        assert_eq!(transitions.at(&[1]).unwrap().incoming_offset(), 1.0);
        assert_eq!(
            notes_scene
                .at_path(&[1])
                .unwrap()
                .int("transition-duration"),
            Some(180)
        );
        assert!(notes_scene.at_path(&[1, 1]).unwrap().children.is_empty());
        assert!(scene.at_path(&[1, 2]).unwrap().children.is_empty());
        transitions.advance(start + Duration::from_millis(180));
        assert!(!transitions.is_active());
        let (scene, frame) = (notes_scene, notes_frame);
        input.reconcile(&scene, &frame);
        assert!(input.is_focused(&[1, 2, 0, 1]));
        let details = input
            .accessibility_target(&scene, &frame, &[1, 2, 0, 2])
            .unwrap();
        input.focus_target(&scene, &frame, details);

        let start = Point { x: 100.0, y: 170.0 };
        let end = Point { x: 390.0, y: 170.0 };
        let now = Instant::now();
        assert!(input.begin_scroll_gesture(&scene, &frame, start, now, ScrollGestureKind::Touch));
        let previous =
            input.end_scroll_gesture(&scene, &frame, end, now + Duration::from_millis(75));
        assert!(!previous.tap);
        let previous = previous.control.unwrap();
        assert!(ui.control_at(&scene, &previous.path, previous.action));
        let (scene, frame) = prepare_list(ui, &input, size);
        input.reconcile(&scene, &frame);
        assert!(input.is_focused(&[1, 1, 0, 2]));

        let next = input
            .swipe_key(&scene, &frame, NavigationKey::Right)
            .unwrap();
        assert!(ui.control_at(&scene, &next.path, next.action));
        let (scene, frame) = prepare_list(ui, &input, size);
        input.reconcile(&scene, &frame);
        assert!(input.is_focused(&[1, 2, 0, 2]));
        navigation_fixture_shortcut(ui, &mut input, &scene, &frame, "F7");
        let (scene, frame) = prepare_list(ui, &input, size);
        input.reconcile(&scene, &frame);
        let first = input
            .swipe_key(&scene, &frame, NavigationKey::Home)
            .unwrap();
        assert!(ui.control_at(&scene, &first.path, first.action));
        let (scene, frame) = prepare_list(ui, &input, size);
        input.reconcile(&scene, &frame);
        assert_eq!(scene.row_key_at(&[1, 0]), Some(draft));
        assert!(input.is_focused(&[1, 0, 0, 2]));

        navigation_fixture_shortcut(ui, &mut input, &scene, &frame, "F7");
        let (scene, frame) = prepare_list(ui, &input, size);
        input.reconcile(&scene, &frame);
        assert_eq!(scene.row_key_at(&[1, 1]), Some(draft));
        assert!(input.is_focused(&[1, 1, 0, 2]));
    }

    let mut actual = interpret_navigation_fixture("ModelSwipeDemo");
    exercise(&mut actual);
    exercise(&mut ModelSwipeDemo::new());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn dsl_model_edits_keep_shared_handles_and_invalidate_only_affected_data() {
    use navigation_ui::ModelEditFixture;

    let interpreted = interpret_navigation_fixture("ModelEditFixture");
    let mut generated = ModelEditFixture::new();
    let labels = generated.model_labels();
    let codes = generated.model_codes();
    let first = labels.row_key(0).unwrap();
    let second_code = codes.row_key(1).unwrap();
    assert_eq!(generated.get_label_count(), 2);
    assert_eq!(interpreted.get("label-count"), Ok(2_i64.into()));

    interpreted.invoke("edit-models", &[]).unwrap();
    generated.invoke_edit_models();
    let wanted = ["inserted", "third", "FIRST"].map(str::to_owned);
    assert_eq!(labels.snapshot(), wanted);
    assert_eq!(codes.snapshot(), [4, 1, 20, 3]);
    assert_eq!(labels.row_key(2), Some(first));
    assert_eq!(codes.row_key(2), Some(second_code));
    assert_eq!(generated.get_label_count(), 3);
    assert_eq!(generated.get_code_count(), 4);
    assert_eq!(generated.get_first_label(), "inserted");
    assert_eq!(
        interpreted.get("labels"),
        Ok(Value::StringList(wanted.to_vec()))
    );
    assert_eq!(
        interpreted.get("codes"),
        Ok(Value::IntList(vec![4, 1, 20, 3]))
    );
    assert_eq!(interpreted.get("label-count"), Ok(3_i64.into()));
    assert_eq!(interpreted.get("code-count"), Ok(4_i64.into()));
    assert_eq!(
        interpreted.get("first-label"),
        Ok("inserted".to_owned().into())
    );

    interpreted.invoke("clear-models", &[]).unwrap();
    generated.invoke_clear_models();
    assert!(labels.is_empty() && codes.is_empty());
    assert_eq!(generated.get_label_count(), 0);
    assert_eq!(generated.get_code_count(), 0);
    assert_eq!(interpreted.get("label-count"), Ok(0_i64.into()));
    assert_eq!(interpreted.get("code-count"), Ok(0_i64.into()));
    assert_eq!(interpreted.get("first-label"), Ok(String::new().into()));
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn opening_and_closing_model_documents_keeps_surviving_editor_state() {
    use navigation_ui::ModelTabsDemo;
    use xrack_runtime::{ControlAction, group_index};
    let mut interpreted = interpret_navigation_fixture("ModelTabsDemo");
    let mut generated = ModelTabsDemo::new();
    for ui in [&mut interpreted as &mut dyn Component, &mut generated] {
        let draft = ui.render();
        let key = draft.row_key_at(&[0, 1]).unwrap();
        assert!(ui.dispatch_at(&draft, &[0, 1, 0, 1], "clicked"));
        assert!(ui.dispatch("new-document", "clicked"));
        let new_scene = ui.render();
        assert_eq!(new_scene.children[0].children.len(), 4);
        assert_eq!(group_index(&new_scene.children[0]), Some(3));
        assert!(ui.dispatch("close-current", "clicked"));
        let next = ui.render();
        assert_eq!(next.children[0].children.len(), 3);
        assert_eq!(group_index(&next.children[0]), Some(2));
        assert!(ui.control_at(&next, &[0], ControlAction::Select(1)));
        let restored = ui.render();
        assert_eq!(restored.row_key_at(&[0, 1]), Some(key));
        assert_eq!(
            restored.find("editor-title").unwrap().text("text"),
            Some("Draft · Edit 1 times")
        );
        assert!(!ui.dispatch_at(&new_scene, &[0, 3, 0, 1], "clicked"));
    }
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn tab_drag_and_keyboard_move_the_same_model_row_in_both_engines() {
    use navigation_ui::ModelSwipeDemo;
    use std::time::{Duration, Instant};
    use xrack_layout::{Interaction, NavigationKey, Point, ScrollGestureKind, Size};
    use xrack_runtime::{ControlAction, group_index};

    fn exercise(ui: &mut impl Component, kind: ScrollGestureKind) {
        let size = Size::new(520.0, 286.0);
        let mut input = Interaction::default();
        let (scene, _) = prepare_list(ui, &input, size);
        let key = scene
            .row_key_at(&[0, 1])
            .expect("a repeated tab has a row key");
        assert!(ui.dispatch_at(&scene, &[1, 1, 0, 1], "clicked"));
        let (scene, layout) = prepare_list(ui, &input, size);
        input.focus_next(&scene, &layout, false);
        assert_eq!(
            input.focused.as_ref().map(|t| t.path.as_slice()),
            Some(&[0, 1][..])
        );
        let center = |slot| {
            let rect = layout.at_path(&[0, slot]).unwrap().bounds;
            Point {
                x: rect.x + rect.width / 2.0,
                y: rect.y + rect.height / 2.0,
            }
        };
        let (start, end) = (center(1), center(2));
        let now = Instant::now();
        assert!(input.begin_scroll_gesture(&scene, &layout, start, now, kind));
        assert!(input.move_scroll_gesture(&scene, &layout, end, now + Duration::from_millis(16)));
        assert!(
            input
                .tab_move_marker(&scene.children[0], &layout.children[0], &[0])
                .is_some()
        );
        assert_eq!(group_index(&ui.render().children[0]), Some(1));
        let release =
            input.end_scroll_gesture(&scene, &layout, end, now + Duration::from_millis(20));
        assert!(release.scrolled && !release.tap);
        let movement = release.control.unwrap();
        let ControlAction::MoveTab(moved) = movement.action else {
            panic!("expected tab move");
        };
        assert_eq!((moved.from, moved.to), (1, 2));
        assert!(ui.control_at(&scene, &movement.path, movement.action));
        assert!(!ui.control_at(&scene, &movement.path, movement.action));

        let (scene, layout) = prepare_list(ui, &input, size);
        input.reconcile(&scene, &layout);
        assert_eq!(scene.row_key_at(&[0, 2]), Some(key));
        assert_eq!(
            input.focused.as_ref().map(|t| t.path.as_slice()),
            Some(&[0, 2][..])
        );
        assert_eq!(group_index(&scene.children[0]), Some(2));
        assert_eq!(group_index(&scene.children[1]), Some(2));
        assert_eq!(
            scene.find("editor-title").unwrap().text("text"),
            Some("Draft · Edit 1 times")
        );
        assert!(matches!(
            input.tab_move_key(&scene, &layout, NavigationKey::Right),
            Some(None)
        ));
        let keyboard = input
            .tab_move_key(&scene, &layout, NavigationKey::Left)
            .unwrap()
            .unwrap();
        assert!(ui.control_at(&scene, &keyboard.path, keyboard.action));
        let (scene, _) = prepare_list(ui, &input, size);
        assert_eq!(scene.row_key_at(&[0, 1]), Some(key));
        assert_eq!(group_index(&scene.children[1]), Some(1));
        assert_eq!(
            scene.find("editor-title").unwrap().text("text"),
            Some("Draft · Edit 1 times")
        );

        // A model replacement between press and release invalidates the pending move.
        let (scene, layout) = prepare_list(ui, &input, size);
        assert!(input.begin_scroll_gesture(&scene, &layout, start, now, kind));
        assert!(input.move_scroll_gesture(&scene, &layout, end, now + Duration::from_millis(32)));
        assert!(ui.dispatch("reorder", "clicked"));
        let (scene, layout) = prepare_list(ui, &input, size);
        assert!(
            input
                .tab_move_marker(&scene.children[0], &layout.children[0], &[0])
                .is_none()
        );
        let cancelled =
            input.end_scroll_gesture(&scene, &layout, end, now + Duration::from_millis(36));
        assert!(cancelled.control.is_none() && !cancelled.tap);
    }

    let mut interpreted = interpret_navigation_fixture("ModelSwipeDemo");
    let mut generated = ModelSwipeDemo::new();
    exercise(&mut interpreted, ScrollGestureKind::Touch);
    exercise(&mut generated, ScrollGestureKind::MouseControl);
    assert_eq!(interpreted.get("selected"), Ok("draft".to_owned().into()));
    assert_eq!(generated.get_selected(), "draft");
    assert_eq!(interpreted.get("tab-moves"), Ok(2_i64.into()));
    assert_eq!(generated.get_tab_moves(), 2);
    assert_eq!(interpreted.get("page-changes"), Ok(0_i64.into()));
    assert_eq!(generated.get_page_changes(), 0);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn path_view_shares_curve_geometry_and_record_selection_across_backends() {
    use navigation_ui::PathViewDemo;
    use xrack_layout::{Interaction, NavigationKey, Point, Size};

    let mut actual = interpret_navigation_fixture("PathViewDemo");
    let mut generated = PathViewDemo::new();
    let size = Size::new(640.0, 336.0);
    let path = [0];
    let input = Interaction::default();
    let cards = |layout: &xrack_layout::LayoutNode| {
        layout
            .at_path(&path)
            .unwrap()
            .tumbler
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .map(|row| {
                let (content, layout) = row.content().unwrap();
                assert_eq!(row.bounds, layout.bounds);
                (
                    row.index,
                    row.bounds,
                    content.children[0].children[0]
                        .text("text")
                        .unwrap()
                        .to_owned(),
                    content.opacity(),
                )
            })
            .collect::<Vec<_>>()
    };

    let (_, expected_layout) = prepare_list(&generated, &input, size);
    let (_, actual_layout) = prepare_list(&actual, &input, size);
    let expected = cards(&expected_layout);
    assert_eq!(cards(&actual_layout), expected);
    assert_eq!(expected.len(), 5);
    let selected = expected.iter().find(|row| row.0 == 2).unwrap();
    let next = expected.iter().find(|row| row.0 == 3).unwrap();
    assert_eq!(selected.2, "Map");
    assert!((selected.1.x + selected.1.width * 0.5 - 320.0).abs() < 0.3);
    assert!(selected.1.y < next.1.y);
    assert!(selected.3 > next.3);

    fn select_card(ui: &mut impl Component, size: Size, index: usize, key: NavigationKey) {
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(ui, &input, size);
        let row = layout
            .at_path(&[0])
            .unwrap()
            .tumbler
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .find(|row| row.index == index)
            .unwrap();
        input.pointer_move(
            &scene,
            &layout,
            Point {
                x: row.bounds.x + row.bounds.width * 0.5,
                y: row.bounds.y + row.bounds.height * 0.5,
            },
        );
        input.pointer_press_in_scene(&scene, &layout);
        let clicked = input.control_part_release(&scene, &layout).unwrap();
        assert_eq!(clicked.action, row.action());
        assert!(ui.control_at(&scene, &clicked.path, clicked.action));
        let (scene, layout) = prepare_list(ui, &input, size);
        let keyboard = input.tumbler_key(&scene, &layout, key).unwrap();
        assert!(ui.control_at(&scene, &keyboard.path, keyboard.action));
    }
    select_card(&mut actual, size, 3, NavigationKey::Right);
    select_card(&mut generated, size, 3, NavigationKey::Right);
    assert_eq!(actual.get("selected"), Ok(50_i64.into()));
    assert_eq!(generated.get_selected(), 50);

    actual.set("curved", false.into()).unwrap();
    generated.set_curved(false);
    actual.set("mirrored", true.into()).unwrap();
    generated.set_mirrored(true);
    let (_, expected_layout) = prepare_list(&generated, &input, size);
    let (_, actual_layout) = prepare_list(&actual, &input, size);
    let expected = cards(&expected_layout);
    assert_eq!(cards(&actual_layout), expected);
    let selected = expected.iter().find(|row| row.0 == 4).unwrap();
    let next = expected.iter().find(|row| row.0 == 5).unwrap();
    assert_eq!(selected.1.y, next.1.y);
    assert!(next.1.x < selected.1.x);
    select_card(&mut actual, size, 5, NavigationKey::Left);
    select_card(&mut generated, size, 5, NavigationKey::Left);
    assert_eq!(actual.get("last-value"), Ok(70_i64.into()));
    assert_eq!(generated.get_last_value(), 70);
    assert_eq!(actual.get("changes"), Ok(4_i64.into()));
    assert_eq!(generated.get_changes(), 4);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn tumbler_option_observes_only_the_records_it_draws() {
    use controls_ui::RecordTumblerDemo;
    use xrack_layout::{Interaction, LayoutNode, Size};
    use xrack_runtime::Property;

    let actual = interpret_controls_fixture("RecordTumblerDemo");
    let generated = RecordTumblerDemo::new();
    let Value::RecordList(records) = actual.get("zones").unwrap() else {
        panic!("expected timezone records");
    };
    let model = records.model();
    let generated_model = generated.model_zones();
    let source = model.row(0).unwrap();
    let generated_source = generated_model.row(0).unwrap();
    for _ in 0..12 {
        model.push(source.clone());
        generated_model.push(generated_source.clone());
    }
    let actual_frame = Property::<LayoutNode>::default();
    let generated_frame = Property::<LayoutNode>::default();
    let size = Size::new(410.0, 294.0);
    let input = Interaction::default();
    let resolve_actual = || prepare_list(&actual, &input, size).1;
    let resolve_generated = || prepare_list(&generated, &input, size).1;
    let labels = |layout: LayoutNode| {
        let wheel = layout.at_path(&[0]).unwrap().tumbler.as_ref().unwrap();
        wheel
            .rows
            .iter()
            .map(|row| {
                let (node, layout) = row.content().unwrap();
                assert_eq!(layout.bounds, row.bounds);
                (
                    row.index,
                    node.children[0].children[0]
                        .text("text")
                        .unwrap()
                        .to_owned(),
                    node.children[0].children[1]
                        .text("text")
                        .unwrap()
                        .to_owned(),
                    node.opacity(),
                )
            })
            .collect::<Vec<_>>()
    };
    let expected = labels(generated_frame.get(resolve_generated));
    assert_eq!(labels(actual_frame.get(resolve_actual)), expected);
    assert_eq!(expected.len(), 3);
    assert!(
        expected
            .iter()
            .any(|(index, _, code, opacity)| *index == 2 && code == "CST" && *opacity == 1.0)
    );
    let write_code = |index, code: &str| {
        let record = model
            .row(index)
            .unwrap()
            .with_field(&["abbreviation".into()], code.to_owned().into())
            .unwrap();
        assert!(model.set_row(index, record));
        let mut row = generated_model.row(index).unwrap();
        row.abbreviation = code.into();
        assert!(generated_model.set_row(index, row));
    };
    write_code(10, "OFFSCREEN");
    assert!(!actual_frame.is_dirty());
    assert!(!generated_frame.is_dirty());

    write_code(2, "UTC+8");
    assert!(actual_frame.is_dirty());
    assert!(generated_frame.is_dirty());
    let expected = labels(generated_frame.get(resolve_generated));
    assert_eq!(labels(actual_frame.get(resolve_actual)), expected);
    assert!(
        expected
            .iter()
            .any(|(index, _, code, _)| *index == 2 && code == "UTC+8")
    );
    assert_eq!(actual.take_error(), None);
}

#[test]
fn record_tumbler_keeps_business_value_across_model_edits() {
    use controls_ui::RecordTumblerDemo;
    use xrack_runtime::Tumbler;

    let mut actual = interpret_controls_fixture("RecordTumblerDemo");
    let mut generated = RecordTumblerDemo::new();
    let path = [0];
    let wheel_state = |ui: &dyn Component| {
        let scene = ui.render();
        let wheel = Tumbler::from_node(scene.at_path(&path).unwrap());
        (
            wheel.count(),
            wheel.selected(),
            wheel.selected().and_then(|row| wheel.label(row)),
        )
    };
    let check = |actual: &xrack_interpreter::Instance,
                 generated: &RecordTumblerDemo,
                 count: i64,
                 index: i64,
                 text: &str,
                 offset: i64| {
        assert_eq!(actual.get("position"), Ok(index.into()));
        assert_eq!(actual.get("total"), Ok(count.into()));
        assert_eq!(actual.get("city"), Ok(text.to_owned().into()));
        assert_eq!(actual.get("committed"), Ok(offset.into()));
        assert_eq!(generated.get_position(), index);
        assert_eq!(generated.get_total(), count);
        assert_eq!(generated.get_city(), text);
        assert_eq!(generated.get_committed(), offset);
        let state = (
            count as usize,
            usize::try_from(index).ok(),
            (index >= 0).then(|| text.to_owned()),
        );
        assert_eq!(wheel_state(actual), state);
        assert_eq!(wheel_state(generated), state);
    };

    check(&actual, &generated, 3, 2, "Shanghai", 480);
    let stale = actual.render();
    let generated_stale = generated.render();
    let target = |scene: &Node, index| {
        Tumbler::from_node(scene.at_path(&path).unwrap())
            .select(index)
            .unwrap()
    };
    let stale_action = target(&stale, 0);
    let generated_stale_action = target(&generated_stale, 0);
    let Value::RecordList(records) = actual.get("zones").unwrap() else {
        panic!("expected timezone records");
    };
    let model = records.model();
    let generated_model = generated.model_zones();
    let value = |row: &xrack_runtime::RecordValue| match row.field("offset") {
        Some(Value::Int(value)) => *value,
        _ => panic!("expected an offset"),
    };
    assert!(model.sort_by(|left, right| value(right).cmp(&value(left))));
    assert!(generated_model.sort_by(|left, right| right.offset.cmp(&left.offset)));
    assert!(!actual.control_at(&stale, &path, stale_action));
    assert!(!generated.control_at(&generated_stale, &path, generated_stale_action));
    check(&actual, &generated, 3, 0, "Shanghai", 480);

    let renamed = model
        .row(0)
        .unwrap()
        .with_field(&["label".into()], "上海市".to_owned().into())
        .unwrap();
    assert!(model.set_row(0, renamed));
    let mut renamed = generated_model.row(0).unwrap();
    renamed.label = "上海市".into();
    assert!(generated_model.set_row(0, renamed));
    check(&actual, &generated, 3, 0, "上海市", 480);

    assert_eq!(actual.get("commits"), Ok(0_i64.into()));
    assert_eq!(generated.get_commits(), 0);
    for ui in [&mut actual as &mut dyn Component, &mut generated] {
        let scene = ui.render();
        assert!(ui.control_at(&scene, &path, target(&scene, 1)));
    }
    check(&actual, &generated, 3, 1, "UTC", 0);
    for (name, expected) in [
        ("commits", generated.get_commits()),
        ("reported-offset", generated.get_reported_offset()),
        ("reported-index", generated.get_reported_index()),
        ("observed-offset", generated.get_observed_offset()),
    ] {
        assert_eq!(actual.get(name), Ok(expected.into()));
    }
    assert_eq!(generated.get_commits(), 1);
    assert_eq!(generated.get_reported_index(), 1);
    assert_eq!(generated.get_reported_offset(), 0);
    assert_eq!(generated.get_observed_offset(), 0);

    assert!(model.remove(1).is_some());
    assert!(generated_model.remove(1).is_some());
    check(&actual, &generated, 2, 0, "上海市", 0);
    for ui in [&mut actual as &mut dyn Component, &mut generated] {
        let scene = ui.render();
        assert!(ui.control_at(&scene, &path, target(&scene, 0)));
        let scene = ui.render();
        assert!(!ui.control_at(&scene, &path, target(&scene, 0)));
    }
    check(&actual, &generated, 2, 0, "上海市", 480);
    for _ in 0..2 {
        assert!(model.remove(0).is_some());
        assert!(generated_model.remove(0).is_some());
    }
    check(&actual, &generated, 0, -1, "", 480);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn tumbler_renders_model_before_reading_current_index() {
    use expressions_ui::TumblerModelOrderParity;
    use std::{cell::RefCell, rc::Rc};
    use xrack_runtime::Tumbler;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("TumblerModelOrderParity")
        .unwrap();
    let mut generated = TumblerModelOrderParity::new();
    let actual_calls = Rc::new(RefCell::new(Vec::new()));
    let generated_calls = Rc::new(RefCell::new(Vec::new()));
    let items = || ["One", "Two", "Three"].map(str::to_owned).to_vec();
    actual
        .on("read-items", {
            let calls = actual_calls.clone();
            Rc::new(move |_| {
                calls.borrow_mut().push("items");
                Ok(Some(items().into()))
            })
        })
        .unwrap();
    actual
        .on("read-index", {
            let calls = actual_calls.clone();
            Rc::new(move |_| {
                calls.borrow_mut().push("index");
                Ok(Some(0_i64.into()))
            })
        })
        .unwrap();
    generated.on_read_items({
        let calls = generated_calls.clone();
        move || {
            calls.borrow_mut().push("items");
            items()
        }
    });
    generated.on_read_index({
        let calls = generated_calls.clone();
        move || {
            calls.borrow_mut().push("index");
            0
        }
    });
    let interpreted = actual.render_shared();
    let compiled = generated.render_shared();
    assert_eq!(*generated_calls.borrow(), ["items", "index"]);
    assert_eq!(*actual_calls.borrow(), ["items", "index"]);
    for (ui, scene) in [
        (&mut actual as &mut dyn Component, interpreted),
        (&mut generated, compiled),
    ] {
        let wheel = Tumbler::from_node(&scene.children[0]);
        assert_eq!(wheel.label(2).as_deref(), Some("Three"));
        assert!(ui.control_at(&scene, &[0], wheel.select(2).unwrap()));
    }
    assert_eq!(actual.get("selected"), Ok(2_i64.into()));
    assert_eq!(generated.get_selected(), 2);
    assert_eq!(actual.get("changes"), Ok(1_i64.into()));
    assert_eq!(generated.get_changes(), 1);
    assert_eq!(*actual_calls.borrow(), ["items", "index"]);
    assert_eq!(*generated_calls.borrow(), ["items", "index"]);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn row_counts_reuse_live_projections_and_distinguish_empty_models_in_both_backends() {
    fn counts(ui: &impl Component) -> [String; 6] {
        let scene = ui.render_shared();
        [
            "list-count",
            "grid-count",
            "standard-count",
            "table-count",
            "search-count",
            "tree-count",
        ]
        .map(|id| scene.find(id).unwrap().text("text").unwrap().to_owned())
    }

    let mut interpreter = interpret_list_fixture("ViewCountsDemo");
    let mut compiled = list_ui::ViewCountsDemo::new();
    assert_eq!(
        counts(&compiled),
        [
            "List 2 / 3",
            "Grid 2 / 3",
            "Standard list 2 / 3",
            "Table 2 / 3",
            "Search table 3 / 3",
            "Folder 2 / 3",
        ]
    );
    assert_eq!(counts(&interpreter), counts(&compiled));

    for (command, empty) in [
        ("expand", ""),
        ("hide", "No matching records"),
        ("clear", "No records"),
        ("restore", ""),
    ] {
        for ui in [&mut interpreter as &mut dyn Component, &mut compiled] {
            assert!(ui.dispatch(command, "clicked"));
            let scene = ui.render_shared();
            let message = scene
                .find("empty-note")
                .and_then(|node| node.text("text"))
                .unwrap_or("");
            assert_eq!(message, empty);
        }
        let values = counts(&compiled);
        assert_eq!(counts(&interpreter), values);
        match command {
            "expand" => assert_eq!(values[5], "Folder 3 / 3"),
            "hide" => assert!(values.iter().all(|label| label.ends_with("0 / 1"))),
            "clear" => assert!(values.iter().all(|label| label.ends_with("0 / 0"))),
            "restore" => assert!(values.iter().all(|label| label.ends_with("/ 3"))),
            _ => unreachable!(),
        }
    }
    let Value::RecordList(records) = interpreter.get("records").unwrap() else {
        panic!("expected the source records");
    };
    let updated = records
        .model()
        .row(1)
        .unwrap()
        .with_field(&["shown".into()], true.into())
        .unwrap();
    assert!(records.model().set_row(1, updated));
    let model = compiled.model_records();
    let mut updated = model.row(1).unwrap();
    updated.shown = true;
    assert!(model.set_row(1, updated));
    let values = counts(&compiled);
    assert_eq!(counts(&interpreter), values);
    assert!(values.iter().all(|label| label.ends_with("3 / 3")));
    assert_eq!(interpreter.take_error(), None);
}

#[test]
fn programmatic_focus_reveals_a_field_before_delivery_and_can_be_disabled() {
    use xrack_layout::{Interaction, Size};
    use xrack_runtime::FocusRequests;

    fn exercise<C: Component>(mut ui: C, configure: impl Fn(&mut C, bool), enabled: bool) {
        configure(&mut ui, enabled);
        let queue = FocusRequests::default();
        let _scope = queue.enter();
        let mut input = Interaction::default();
        let size = Size::new(380.0, 224.0);
        let (scene, frame) = prepare_list(&ui, &input, size);
        assert!(ui.dispatch("jump", "clicked"));
        let request = queue.drain().pop().expect("field focus request");
        let (_, scrolled) = input.apply_focus_request_with_scroll(&scene, &frame, request);
        assert_eq!(scrolled, enabled);
        let (scene, frame) = prepare_list(&ui, &input, size);
        input.reconcile(&scene, &frame);
        assert_eq!(
            input
                .focused
                .as_ref()
                .and_then(xrack_layout::Target::element_id),
            enabled.then_some("last-field")
        );
    }
    for enabled in [true, false] {
        exercise(
            list_ui::ScrollFocusDemo::new(),
            |ui, enabled| ui.set_reveal(enabled),
            enabled,
        );
        exercise(
            interpret_list_fixture("ScrollFocusDemo"),
            |ui, enabled| {
                ui.set("reveal", enabled.into()).unwrap();
            },
            enabled,
        );
    }
}

#[test]
fn language_composition_matches_for_enums_locals_slots_and_model_projections() {
    use expressions_ui::{CompositionMode, LanguageCompositionParity};
    fn ordinal(value: CompositionMode) -> i64 {
        match value {
            CompositionMode::Idle => 0,
            CompositionMode::Active => 1,
            CompositionMode::Failed => 2,
        }
    }
    assert_eq!(ordinal(CompositionMode::Active), 1);

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("LanguageCompositionParity")
        .unwrap();
    let mut generated = LanguageCompositionParity::new();

    assert_eq!(generated.get_summary(), "[idle]");
    assert_eq!(
        interpreted.get("summary"),
        Ok(Value::String("[idle]".into()))
    );
    generated.set_mode(CompositionMode::Active);
    for tag in [-1_i64, 3, i64::MAX] {
        let invalid = xrack_runtime::RecordValue::new(
            "CompositionMode",
            [("discriminant".into(), Value::Int(tag))]
                .into_iter()
                .collect(),
        );
        let error = interpreted.set("mode", Value::Record(invalid)).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("invalid CompositionMode variant")
        );
    }
    let source = interpreted.record_model("rows").unwrap();
    let visible = interpreted.record_model("shown").unwrap();
    assert_eq!(visible.model().row_key(0), source.model().row_key(0));
    generated.set_query(" AL ".into());
    interpreted
        .set("query", Value::String(" AL ".into()))
        .unwrap();
    let projected = generated.model_shown();
    assert_eq!(projected.row_key(0), generated.model_rows().row_key(2));
    assert!(!projected.move_row(0, 1));
    let visible = interpreted.record_model("shown").unwrap();
    assert_eq!(visible.model().row_key(0), source.model().row_key(2));

    for (scene, title) in [
        (generated.render(), "[active]"),
        (interpreted.render(), "[idle]"),
    ] {
        let panel = scene.find("entries").unwrap();
        let mut pending = vec![panel];
        let mut labels = Vec::new();
        while let Some(node) = pending.pop() {
            labels.extend(node.text("text"));
            pending.extend(node.children.iter().rev());
        }
        let action = if title == "[active]" {
            "Working"
        } else {
            "Waiting"
        };
        assert_eq!(labels, [title, action, "0:Alpine", "1:Alpha", "Results 2"]);
    }
    let generated_source = generated.model_rows();
    let mut row = generated_source.row(0).unwrap();
    row.title = "Albatross".into();
    assert!(generated_source.set_row(0, row));
    let row = source
        .model()
        .row(0)
        .unwrap()
        .with_field(&["title".into()], Value::String("Albatross".into()))
        .unwrap();
    assert!(source.model().set_row(0, row));
    let visible = interpreted.record_model("shown").unwrap();
    assert_eq!(visible.model().len(), 3);
    assert_eq!(visible.model().row_key(0), source.model().row_key(0));
    assert_eq!(generated.model_shown().len(), 3);
    assert_eq!(
        generated.model_shown().row_key(0),
        generated_source.row_key(0)
    );

    assert_eq!(generated.invoke_calculate(), 2);
    assert_eq!(generated.get_calls(), 5);
    assert_eq!(
        interpreted.invoke("calculate", &[]),
        Ok(Some(Value::Int(2)))
    );
    assert_eq!(interpreted.get("calls"), Ok(Value::Int(5)));
}

#[test]
fn callback_loops_traverse_full_counts_and_models() {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("CallbackIterationParity")
        .unwrap();
    let mut generated = expressions_ui::CallbackIterationParity::new();

    for runs in 1..=2 {
        generated.invoke_run();
        interpreted.invoke("run", &[]).unwrap();
        for (name, value, expected) in [
            ("outer", generated.get_outer(), runs * 5003),
            ("inner", generated.get_inner(), runs * 5003 * 3),
            ("completed", generated.get_completed(), runs),
        ] {
            assert_eq!(value, expected);
            assert_eq!(interpreted.get(name), Ok(Value::Int(expected)));
        }
    }

    let items = vec![1; 4104];
    generated.set_items(items.clone());
    interpreted.set("items", Value::IntList(items)).unwrap();
    generated.invoke_traverse();
    interpreted.invoke("traverse", &[]).unwrap();
    assert_eq!(generated.get_visited(), 4104);
    assert_eq!(
        interpreted.get("visited"),
        Ok(Value::Int(generated.get_visited()))
    );
}
