use crate::*;

#[test]
fn standalone_scroll_bar_uses_live_position_and_rejects_stale_settings() {
    use list_ui::StandaloneScrollDemo;
    use xrack_runtime::RangeAction;

    let mut actual = interpret_list_fixture("StandaloneScrollDemo");
    let mut generated = StandaloneScrollDemo::new();
    let path = [1];
    actual.set("offset", 0.125.into()).unwrap();
    generated.set_offset(0.125);
    let stale = actual.render_shared();
    let compiled_stale = generated.render_shared();
    actual.set("offset", 0.5.into()).unwrap();
    generated.set_offset(0.5);
    assert!(actual.adjust_range_at(&stale, &path, RangeAction::Increase));
    assert!(generated.adjust_range_at(&compiled_stale, &path, RangeAction::Increase));
    assert_eq!(actual.get("offset"), Ok(0.625.into()));
    assert_eq!(generated.get_offset(), 0.625);

    actual.set("thumb-size", 0.75.into()).unwrap();
    generated.set_thumb_size(0.75);
    assert!(!actual.adjust_range_at(&stale, &path, RangeAction::SetFraction(1.0)));
    assert!(!generated.adjust_range_at(&compiled_stale, &path, RangeAction::SetFraction(1.0)));
    let scene = actual.render_shared();
    let compiled_scene = generated.render_shared();
    assert!(actual.adjust_range_at(&scene, &path, RangeAction::SetFraction(0.5)));
    assert!(generated.adjust_range_at(&compiled_scene, &path, RangeAction::SetFraction(0.5)));
    assert_eq!(actual.get("offset"), Ok(0.125.into()));
    assert_eq!(generated.get_offset(), 0.125);

    let scene = actual.render_shared();
    let compiled_scene = generated.render_shared();
    actual.set("interactive", false.into()).unwrap();
    generated.set_interactive(false);
    assert!(!actual.adjust_range_at(&scene, &path, RangeAction::Increase));
    assert!(!generated.adjust_range_at(&compiled_scene, &path, RangeAction::Increase));
    actual.set("interactive", true.into()).unwrap();
    generated.set_interactive(true);
    actual.set("snap-on-release", true.into()).unwrap();
    generated.set_snap_on_release(true);
    assert!(!actual.adjust_range_at(&scene, &path, RangeAction::SetFraction(1.0)));
    assert!(!generated.adjust_range_at(&compiled_scene, &path, RangeAction::SetFraction(1.0)));

    assert_eq!(actual.get("changes"), Ok(2_i64.into()));
    assert_eq!(generated.get_changes(), 2);
    assert_same_scene(&actual.render_shared(), &generated.render_shared());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn standalone_scroll_controls_read_position_before_size() {
    use std::{cell::RefCell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("ScrollReadOrderParity")
        .unwrap();
    let mut generated = expressions_ui::ScrollReadOrderParity::new();
    let actual_calls = Rc::new(RefCell::new(Vec::new()));
    let expected_calls = Rc::new(RefCell::new(Vec::new()));
    let read = |calls: &RefCell<Vec<i64>>, tag: i64| {
        let mut calls = calls.borrow_mut();
        calls.push(tag);
        if tag % 2 == 1 {
            0.9
        } else if calls.contains(&(tag - 1)) {
            0.25
        } else {
            0.75
        }
    };
    let install = |generated: &mut expressions_ui::ScrollReadOrderParity| {
        interpreted
            .on("read-metric", {
                let calls = actual_calls.clone();
                Rc::new(move |args| {
                    let [Value::Int(tag)] = args else {
                        unreachable!()
                    };
                    Ok(Some(Value::Float(read(&calls, *tag))))
                })
            })
            .unwrap();
        generated.on_read_metric({
            let calls = expected_calls.clone();
            move |tag| read(&calls, tag)
        });
    };
    install(&mut generated);

    assert_eq!(generated.get_bar_position(), 0.75);
    assert_eq!(interpreted.get("bar-position"), Ok(0.75.into()));
    assert_eq!(generated.get_indicator_position(), 0.75);
    assert_eq!(interpreted.get("indicator-position"), Ok(0.75.into()));
    assert_eq!(expected_calls.take(), [1, 2, 3, 4]);
    assert_eq!(actual_calls.take(), [1, 2, 3, 4]);

    install(&mut generated);
    assert_eq!(generated.get_indicator_size(), 0.75);
    assert_eq!(interpreted.get("indicator-size"), Ok(0.75.into()));
    assert_eq!(expected_calls.take(), [4]);
    assert_eq!(actual_calls.take(), [4]);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn viewport_offset_retries_failed_bindings_until_the_first_success() {
    use std::{
        cell::Cell,
        panic::{AssertUnwindSafe, catch_unwind},
        rc::Rc,
    };
    use xrack_interpreter::Error;
    use xrack_runtime::{Length, Orientation::Vertical};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("ViewportOffsetRetryParity")
        .unwrap();
    let mut generated = expressions_ui::ViewportOffsetRetryParity::new();
    let actual_calls = Rc::new(Cell::new(0));
    let generated_calls = Rc::new(Cell::new(0));
    interpreted
        .on("read-offset", {
            let calls = actual_calls.clone();
            Rc::new(move |args| {
                let count = calls.get();
                calls.set(count + 1);
                if count == 0 {
                    return Err("offset unavailable".into());
                }
                Ok(Some(args[0].clone()))
            })
        })
        .unwrap();
    generated.on_read_offset({
        let calls = generated_calls.clone();
        move |offset| {
            let count = calls.get();
            calls.set(count + 1);
            assert_ne!(count, 0, "offset unavailable");
            offset
        }
    });
    let actual = interpreted.render_shared().children[0]
        .viewport_handle()
        .clone()
        .unwrap();
    let expected = generated.render_shared().children[0]
        .viewport_handle()
        .clone()
        .unwrap();

    assert!(catch_unwind(AssertUnwindSafe(|| expected.bound_offset(Vertical))).is_err());
    assert_eq!(actual.bound_offset(Vertical), Some(0.0));
    assert_eq!(
        interpreted.take_error(),
        Some(Error::Evaluation("offset unavailable".into()))
    );
    for _ in 0..2 {
        assert_eq!(expected.bound_offset(Vertical), Some(48.0));
        assert_eq!(actual.bound_offset(Vertical), Some(48.0));
    }
    assert_eq!(actual_calls.get(), 2);
    assert_eq!(generated_calls.get(), 2);
    assert_eq!(interpreted.take_error(), None);

    interpreted.set("offset", Length(-96.0).into()).unwrap();
    generated.set_offset(Length(-96.0));
    assert_eq!(expected.bound_offset(Vertical), Some(96.0));
    assert_eq!(actual.bound_offset(Vertical), Some(96.0));
    actual.write_bound_offset(Vertical, 16.0);
    expected.write_bound_offset(Vertical, 16.0);
    interpreted.set("offset", Length(-120.0).into()).unwrap();
    generated.set_offset(Length(-120.0));
    assert_eq!(expected.bound_offset(Vertical), Some(120.0));
    assert_eq!(actual.bound_offset(Vertical), Some(120.0));
    assert_eq!(actual_calls.get(), 4);
    assert_eq!(generated_calls.get(), 4);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn source_cell_scroll_rejects_negative_positions_before_resolving_rows() {
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };
    use xrack_runtime::{ScrollAction, ScrollAlignment, ScrollRequests};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("TableMoveOrderParity")
        .unwrap();
    let mut generated = expressions_ui::TableMoveOrderParity::new();
    let interpreted_model = interpreted.record_model("rows").unwrap();
    let compiled_model = generated.model_rows();
    let reads = [Rc::new(Cell::new(0)), Rc::new(Cell::new(0))];
    let args = [
        Rc::new(RefCell::new(Vec::new())),
        Rc::new(RefCell::new(Vec::new())),
    ];
    interpreted
        .on("source", {
            let reads = reads[0].clone();
            let rows = interpreted_model.clone();
            Rc::new(move |_| {
                reads.set(reads.get() + 1);
                Ok(Some(Value::RecordList(rows.clone())))
            })
        })
        .unwrap();
    generated.on_source({
        let reads = reads[1].clone();
        move || {
            reads.set(reads.get() + 1);
            compiled_model.snapshot()
        }
    });
    interpreted
        .on("selection-position", {
            let args = args[0].clone();
            Rc::new(move |values| {
                let [Value::Int(index)] = values else {
                    unreachable!()
                };
                args.borrow_mut().push(*index);
                Ok(Some((*index).into()))
            })
        })
        .unwrap();
    generated.on_selection_position({
        let args = args[1].clone();
        move |index| {
            args.borrow_mut().push(index);
            index
        }
    });

    let requests = ScrollRequests::default();
    let _context = requests.enter();
    for (row, column) in [(-1_i64, 0_i64), (0, -1)] {
        interpreted
            .invoke("reveal-source-cell", &[row.into(), column.into()])
            .unwrap();
        generated.invoke_reveal_source_cell(row, column);
        assert!(requests.is_empty());
        for args in &args {
            assert_eq!(args.take(), [row, column]);
        }
        assert_eq!(reads.each_ref().map(|reads| reads.get()), [0, 0]);
    }

    interpreted
        .invoke("reveal-source-cell", &[1_i64.into(), 0_i64.into()])
        .unwrap();
    generated.invoke_reveal_source_cell(1, 0);
    let actions = requests.drain();
    assert_eq!(actions.len(), 2);
    for request in actions {
        assert!(matches!(
            request.action,
            ScrollAction::ToCellAtRowKey {
                source_index: 1,
                column: 0,
                horizontal: ScrollAlignment::Contain,
                vertical: ScrollAlignment::Beginning,
                ..
            }
        ));
    }
    assert_eq!(reads.each_ref().map(|reads| reads.get()), [1, 1]);
}

#[test]
fn standalone_scroll_steps_write_back_synchronously_in_both_engines() {
    let interpreted = interpret_list_fixture("StandaloneScrollDemo");
    let mut aot = list_ui::StandaloneScrollDemo::new();
    aot.set_interactive(false);
    interpreted.set("interactive", false.into()).unwrap();
    aot.invoke_step_twice();
    interpreted.invoke("step-twice", &[]).unwrap();
    assert_eq!(
        (
            aot.get_before_jump(),
            aot.get_after_jump(),
            aot.get_offset()
        ),
        (0.0, 0.25, 0.25)
    );
    assert_eq!(interpreted.get("before-jump"), Ok(0.0.into()));
    assert_eq!(interpreted.get("after-jump"), Ok(0.25.into()));
    assert_eq!(interpreted.get("offset"), Ok(0.25.into()));

    aot.set_offset(0.7);
    interpreted.set("offset", 0.7.into()).unwrap();
    aot.invoke_step_twice();
    interpreted.invoke("step-twice", &[]).unwrap();
    assert_eq!(aot.get_after_jump(), 0.75);
    assert_eq!(interpreted.get("after-jump"), Ok(0.75.into()));
    aot.invoke_step_back();
    interpreted.invoke("step-back", &[]).unwrap();
    assert_eq!(aot.get_offset(), 0.625);
    assert_eq!(interpreted.get("offset"), Ok(0.625.into()));
    assert_eq!(aot.get_changes(), 0);
    assert_eq!(interpreted.get("changes"), Ok(0_i64.into()));
}

#[test]
fn attached_scroll_steps_resolve_against_the_new_layout_and_logical_axis() {
    use xrack_layout::Size;
    use xrack_runtime::Length;

    let size = Size::new(332.0, 216.0);
    let mut aot =
        ui_driver::UiDriver::new(list_ui::ScrollVisualMetricsDemo::new(), FixedText, size);
    let mut interpreted = ui_driver::UiDriver::new(
        interpret_list_fixture("ScrollVisualMetricsDemo"),
        FixedText,
        size,
    );
    aot.update(|ui| {
        ui.set_rtl(true);
        ui.invoke_queued_steps();
        assert_eq!(ui.get_offset(), Length(-200.0));
        ui.set_canvas_width(Length(1600.0));
    });
    interpreted.update(|ui| {
        ui.set("rtl", true.into()).unwrap();
        ui.invoke("queued-steps", &[]).unwrap();
        assert_eq!(ui.get("offset"), Ok(Length(-200.0).into()));
        ui.set("canvas-width", Length(1600.0).into()).unwrap();
    });
    assert_eq!(aot.component().get_offset(), Length(-500.0));
    assert_eq!(
        interpreted.component().get("offset"),
        Ok(Length(-500.0).into())
    );
    aot.click("back");
    interpreted.click("back");
    assert_eq!(aot.component().get_offset(), Length(-340.0));
    assert_eq!(
        interpreted.component().get("offset"),
        Ok(Length(-340.0).into())
    );
    aot.update(|ui| {
        ui.set_show_canvas(false);
        ui.invoke_queued_steps();
    });
    interpreted.update(|ui| {
        ui.set("show-canvas", false.into()).unwrap();
        ui.invoke("queued-steps", &[]).unwrap();
    });
    assert_eq!(aot.component().get_offset(), Length(-340.0));
    assert_eq!(
        interpreted.component().get("offset"),
        Ok(Length(-340.0).into())
    );
}

#[test]
fn scroll_view_gutters_report_the_same_live_viewport_in_both_engines() {
    use xrack_layout::Size;
    use xrack_runtime::Length;
    let size = Size::new(370.0, 200.0);
    let mut generated =
        ui_driver::UiDriver::new(list_ui::ScrollGuttersDemo::new(), FixedText, size);
    let mut interpreted =
        ui_driver::UiDriver::new(interpret_list_fixture("ScrollGuttersDemo"), FixedText, size);
    for (reserve, fixed, overflow, rtl, expected) in [
        (true, true, true, false, [170.0, 98.0, 10.0, 10.0]),
        (true, true, true, true, [170.0, 98.0, 10.0, 10.0]),
        (true, false, true, true, [170.0, 108.0, 10.0, 0.0]),
        (false, true, true, false, [180.0, 108.0, 10.0, 0.0]),
        (true, true, false, false, [180.0, 108.0, 0.0, 0.0]),
    ] {
        generated.update(|ui| {
            ui.set_reserve(reserve);
            ui.set_fixed_width(fixed);
            ui.set_overflow_y(overflow);
            ui.set_rtl(rtl);
        });
        interpreted.update(|ui| {
            for (name, value) in [
                ("reserve", reserve),
                ("fixed-width", fixed),
                ("overflow-y", overflow),
                ("rtl", rtl),
            ] {
                ui.set(name, value.into()).unwrap();
            }
        });
        let aot = generated.component();
        for ((name, value), expected) in [
            ("viewport-width", aot.get_viewport_width()),
            ("viewport-height", aot.get_viewport_height()),
            ("vertical-gutter", aot.get_vertical_gutter()),
            ("horizontal-gutter", aot.get_horizontal_gutter()),
        ]
        .into_iter()
        .zip(expected)
        {
            assert_eq!(value, Length(expected), "{name}");
            assert_eq!(
                interpreted.component().get(name),
                Ok(value.into()),
                "{name}"
            );
        }
    }
}
