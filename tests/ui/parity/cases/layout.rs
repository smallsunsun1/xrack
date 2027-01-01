use crate::*;

#[test]
fn progress_positions_follow_bound_values_states_and_inherited_direction() {
    use xrack_layout::{Interaction, LayoutObservers, Size};
    use xrack_runtime::{IndicatorState, indicator_state};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("ProgressRangeParity")
        .unwrap();
    let mut generated = expressions_ui::ProgressRangeParity::new();
    let mut generated_observers = LayoutObservers::default();
    let mut interpreted_observers = LayoutObservers::default();
    for (value, maximum, narrow, rtl, position) in [
        (380.0, 900.0, false, false, 0.35),
        (250.0, 900.0, true, true, 0.375),
        (1200.0, 900.0, false, true, 1.0),
        (20.0, 80.0, false, false, 0.0),
    ] {
        generated.set_amount(value);
        generated.set_upper_bound(maximum);
        generated.set_override_bound(narrow);
        generated.set_rtl(rtl);
        interpreted.set("amount", Value::Float(value)).unwrap();
        interpreted
            .set("upper-bound", Value::Float(maximum))
            .unwrap();
        interpreted
            .set("override-bound", Value::Bool(narrow))
            .unwrap();
        interpreted.set("rtl", Value::Bool(rtl)).unwrap();
        let input = Interaction::default();
        let size = Size::new(360.0, 140.0);
        let (compiled, layout) = prepare_list(&generated, &input, size);
        generated_observers.sync(&compiled, &layout);
        let (scene, layout) = prepare_list(&interpreted, &input, size);
        interpreted_observers.sync(&scene, &layout);
        let visual = if rtl { 1.0 - position } else { position };
        assert_eq!(generated.get_fraction(), position);
        assert_eq!(generated.get_visual_fraction(), visual);
        assert_eq!(interpreted.get("fraction"), Ok(Value::Float(position)));
        assert_eq!(interpreted.get("visual-fraction"), Ok(Value::Float(visual)));
        for scene in [compiled, scene] {
            assert_eq!(
                indicator_state(scene.find("meter").unwrap()),
                Some(IndicatorState::Determinate(position))
            );
        }
    }
}

#[test]
fn observed_pane_content_geometry_matches_compiled_layout() {
    use controls_ui::PaneFrameDemo;
    use xrack_layout::Size;
    use xrack_runtime::Length;

    let source = include_str!("../../../../examples/controls/controls.xr");
    let module =
        xrack_compiler::prepare_preview(source, "controls.xr", Default::default()).unwrap();
    let instance = Program::from_module(&module.module)
        .unwrap()
        .create("PaneFrameDemo")
        .unwrap();
    let generated = PaneFrameDemo::new();
    assert_eq!(instance.get("pane-inner-width"), Ok(Length(0.0).into()));
    assert_eq!(generated.get_pane_inner_width(), Length(0.0));

    let size = Size::new(460.0, 270.0);
    let mut instance = ui_driver::UiDriver::new(instance, FixedText, size);
    let mut generated = ui_driver::UiDriver::new(generated, FixedText, size);
    let compare = |instance: &Instance, generated: &PaneFrameDemo| {
        for (name, expected) in [
            ("pane-inner-width", generated.get_pane_inner_width()),
            ("frame-inner-width", generated.get_frame_inner_width()),
            ("frame-inner-height", generated.get_frame_inner_height()),
        ] {
            assert_eq!(instance.get(name), Ok(expected.into()), "{name}");
        }
    };
    compare(instance.component(), generated.component());
    assert_eq!(
        instance.component().get("pane-inner-width"),
        Ok(Length(390.0).into())
    );
    instance.update(|ui| {
        ui.set("left-padding", Length(32.0).into()).unwrap();
        ui.set("content-size", Length(350.0).into()).unwrap();
    });
    generated.update(|ui| {
        ui.set_left_padding(Length(32.0));
        ui.set_content_size(Length(350.0));
    });
    compare(instance.component(), generated.component());
    assert_eq!(
        instance.component().get("pane-inner-width"),
        Ok(Length(350.0).into())
    );
}

#[test]
fn rtl_canvas_and_grid_share_logical_offsets_and_physical_input_in_both_backends() {
    use ui_driver::UiDriver;
    use xrack_layout::{Interaction, NavigationKey, Point, Size};

    fn exercise<C: Component>(ui: C, horizontal: impl Fn(&C) -> f64, current: impl Fn(&C) -> i64) {
        let size = Size::new(510.0, 238.0);
        let mut driver = UiDriver::new(ui, FixedText, size);
        let band = driver.scroll_bar("band").unwrap();
        assert!(band.reversed());
        assert_eq!(
            band.thumb.x + band.thumb.width,
            band.track.x + band.track.width
        );
        assert!(driver.scroll("canvas", Point { x: -36.0, y: 0.0 }));
        assert_eq!(horizontal(driver.component()), -36.0);
        assert!(driver.drag_scroll_bar("band", 0.0, false));
        assert_eq!(horizontal(driver.component()), -280.0);
        assert_eq!(driver.scroll_bar_key(NavigationKey::Right), Some(true));
        assert_eq!(horizontal(driver.component()), -210.0);
        driver.click("jump");
        assert_eq!(horizontal(driver.component()), -280.0);

        let navigate = |ui: &mut C, key, rtl| {
            let mut input = Interaction::default();
            let (scene, frame) = prepare_list(ui, &input, size);
            let path = [4];
            let grid = frame.at_path(&path).unwrap();
            let node = scene.at_path(&path).unwrap();
            assert_eq!(node.kind, ItemKind::GridView);
            assert_eq!(grid.children[0].bounds.x > grid.children[1].bounds.x, rtl);
            let bar = grid.scroll_bars(node).next().unwrap();
            assert_eq!(bar.track.x < grid.bounds.x + grid.bounds.width * 0.5, rtl);
            let target = input.accessibility_target(&scene, &frame, &path).unwrap();
            input.focus_target(&scene, &frame, target);
            let action = input.list_key(&scene, &frame, key).unwrap();
            assert!(ui.control_at(&scene, &action.path, action.action));
        };
        driver.update(|ui| navigate(ui, NavigationKey::Left, true));
        assert_eq!(current(driver.component()), 1);
        driver.click("flip");
        assert_eq!(current(driver.component()), 1);
        assert_eq!(horizontal(driver.component()), -280.0);
        let band = driver.scroll_bar("band").unwrap();
        assert!(!band.reversed());
        assert_eq!(
            band.thumb.x + band.thumb.width,
            band.track.x + band.track.width
        );
        driver.update(|ui| navigate(ui, NavigationKey::Left, false));
        assert_eq!(current(driver.component()), 0);
    }

    exercise(
        list_ui::DirectionalScrollDemo::new(),
        |ui| ui.get_horizontal().0,
        list_ui::DirectionalScrollDemo::get_current,
    );
    exercise(
        interpret_list_fixture("DirectionalScrollDemo"),
        |ui| match ui.get("horizontal").unwrap() {
            Value::Length(value) => value.0,
            actual => panic!("expected length, got {actual:?}"),
        },
        |ui| match ui.get("current").unwrap() {
            Value::Int(value) => value,
            actual => panic!("expected grid index, got {actual:?}"),
        },
    );
}

#[test]
fn layout_anchors_share_placement_and_hit_targets_in_both_backends() {
    use layout_ui::AnchorsDemo;
    use xrack_layout::{Rect, Size};
    use xrack_runtime::Length;

    let source = include_str!("../../../../examples/layout/layout.xr");
    let module = xrack_compiler::prepare_preview(source, "layout.xr", Default::default()).unwrap();
    let instance = Program::from_module(&module.module)
        .unwrap()
        .create("AnchorsDemo")
        .unwrap();
    let mut interpreted = ui_driver::UiDriver::new(instance, FixedText, Size::new(460.0, 260.0));
    let mut generated =
        ui_driver::UiDriver::new(AnchorsDemo::new(), FixedText, Size::new(460.0, 260.0));

    let expect = |interpreted: &ui_driver::UiDriver<Instance, FixedText>,
                  generated: &ui_driver::UiDriver<AnchorsDemo, FixedText>,
                  expected: Rect| {
        assert_eq!(interpreted.bounds("body"), expected);
        assert_eq!(generated.bounds("body"), expected);
        let action = interpreted.bounds("action");
        assert_eq!(action, generated.bounds("action"));
        assert_eq!(
            action.x + action.width / 2.0,
            expected.x + expected.width / 2.0
        );
        assert_eq!(
            action.y + action.height / 2.0,
            expected.y + expected.height / 2.0
        );
    };
    expect(
        &interpreted,
        &generated,
        Rect::new(150.0, 12.0, 310.0, 228.0),
    );
    let inset = Rect::new(20.0, 10.0, 104.0, 230.0);
    assert_eq!(interpreted.bounds("inset"), inset);
    assert_eq!(generated.bounds("inset"), inset);

    interpreted.update(|ui| ui.set("sidebar-width", Length(170.0).into()).unwrap());
    generated.update(|ui| ui.set_sidebar_width(Length(170.0)));
    interpreted.update(|ui| ui.set("body-left-margin", Length(24.0).into()).unwrap());
    generated.update(|ui| ui.set_body_left_margin(Length(24.0)));
    expect(
        &interpreted,
        &generated,
        Rect::new(206.0, 12.0, 254.0, 228.0),
    );

    interpreted.resize(Size::new(590.0, 300.0));
    generated.resize(Size::new(590.0, 300.0));
    expect(
        &interpreted,
        &generated,
        Rect::new(206.0, 12.0, 384.0, 268.0),
    );

    interpreted.click("action");
    generated.click("action");
    assert_eq!(interpreted.component().get("clicks"), Ok(1_i64.into()));
    assert_eq!(generated.component().get_clicks(), 1);
}

#[test]
fn range_input_reads_live_bounds_only_for_validation_or_a_handler() {
    use expressions_ui::RangeWithoutReleaseHandlerParity;
    use std::{cell::RefCell, rc::Rc};
    use xrack_runtime::RangeAction;

    let document = xrack_compiler::parse(include_str!("../../../language/expressions.xr")).unwrap();
    let raw = xrack_compiler::mlir::lower_module(&document, "expressions.xr").unwrap();
    let optimized = xrack_compiler::lower(&document, "expressions.xr").unwrap();
    let mut interpreted = [&raw, &optimized].map(|module| {
        Program::from_module(module)
            .unwrap()
            .create("RangeWithoutReleaseHandlerParity")
            .unwrap()
    });
    let mut generated = RangeWithoutReleaseHandlerParity::new();
    let expected_scene = generated.render_shared();
    let observed_scenes = interpreted.each_ref().map(|ui| ui.render_shared());
    let records = Rc::new(RefCell::new(Vec::new()));
    generated.on_limit({
        let records = records.clone();
        move |tag| {
            records.borrow_mut().push(tag);
            100.0
        }
    });
    for ui in &interpreted {
        ui.on("limit", {
            let records = records.clone();
            Rc::new(move |args| {
                let [Value::Int(tag)] = args else {
                    unreachable!()
                };
                records.borrow_mut().push(*tag);
                Ok(Some(100.0.into()))
            })
        })
        .unwrap();
    }
    let backends = std::iter::once((&mut generated as &mut dyn Component, expected_scene)).chain(
        interpreted
            .iter_mut()
            .map(|ui| ui as &mut dyn Component)
            .zip(observed_scenes),
    );
    for (ui, scene) in backends {
        for (tag, path) in [
            (3, &[2][..]),
            (4, &[3, 1][..]),
            (1, &[0][..]),
            (2, &[1, 1][..]),
        ] {
            assert!(ui.adjust_range_at(&scene, path, RangeAction::Release));
            let reads = records.take();
            assert!(reads.is_empty(), "range {tag} release read {reads:?}");
            assert!(ui.adjust_range_at(&scene, path, RangeAction::CommitFraction(0.5)));
            assert_eq!(
                records.take(),
                [tag],
                "commit only samples bounds for validation"
            );
        }
    }
    assert_eq!(generated.get_amount(), 50.0);
    assert_eq!(generated.get_lower(), 10.0);
    assert_eq!(generated.get_upper(), 50.0);
    for ui in interpreted {
        assert_eq!(ui.get("amount"), Ok(50.0.into()));
        assert_eq!(ui.get("lower"), Ok(10.0.into()));
        assert_eq!(ui.get("upper"), Ok(50.0.into()));
        assert_eq!(ui.take_error(), None);
    }
}

#[test]
fn scale_rotate_uses_local_centroid_and_resets_after_end_in_both_modes() {
    use xrack_layout::{
        Interaction, Point, Size,
        scale_rotate_gestures::{ContactId, Context, Gestures, TouchPhase},
    };

    fn pinch(ui: &mut impl Component) -> std::rc::Rc<Node> {
        let input = Interaction::default();
        let (scene, layout) = prepare_list(ui, &input, Size::new(360.0, 280.0));
        let context = Context {
            scene: &scene,
            layout: &layout,
            input: &input,
        };
        let mut gestures = Gestures::default();
        for (finger, phase, point, consumed) in [
            (1, TouchPhase::Started, Point { x: 100.0, y: 100.0 }, false),
            (2, TouchPhase::Started, Point { x: 160.0, y: 100.0 }, true),
            (2, TouchPhase::Moved, Point { x: 100.0, y: 190.0 }, true),
        ] {
            let (used, events) = gestures.touch(&context, ContactId((), finger), phase, point);
            assert_eq!(used, consumed);
            for event in events.into_iter().flatten() {
                assert!(event.apply(ui, &scene));
            }
        }
        let active = ui.render_shared();
        let (used, events) = gestures.touch(
            &context,
            ContactId((), 2),
            TouchPhase::Ended,
            Point { x: 100.0, y: 190.0 },
        );
        assert!(used);
        for event in events.into_iter().flatten() {
            assert!(event.apply(ui, &scene));
        }
        active
    }

    let mut actual = interpret_layout_fixture("ScaleRotateDemo");
    let mut expected = layout_ui::ScaleRotateDemo::new();
    assert_same_scene(&pinch(&mut actual), &pinch(&mut expected));
    assert_eq!(actual.get("zoom").unwrap(), Value::Float(1.5));
    assert_eq!(actual.get("angle").unwrap(), Value::Float(90.0));
    assert_eq!(actual.get("recognizing").unwrap(), Value::Bool(false));
    assert_eq!(actual.get("ends").unwrap(), Value::Int(1));
    assert_eq!(expected.get_ends(), 1);
    assert_same_scene(&actual.try_render().unwrap(), &expected.render());
}

#[test]
fn host_split_state_round_trips_across_backends() {
    use xrack_runtime::{encode_split_sizes, encode_split_state};

    macro_rules! round_trip {
        ($component:ident, $encode:ident, $panes:expr, $values:expr, $wrong_mode:expr) => {{
            let interpreted = interpret_split_fixture(stringify!($component));
            let mut generated = split_ui::$component::new();
            let id = "work";
            let initial = interpreted.save_split_state(id).unwrap();
            assert_eq!(
                generated.save_split_state(id).as_deref(),
                Some(initial.as_str())
            );
            let serialized = $encode(&$panes, Some(&$values));
            assert_eq!(interpreted.restore_split_state(id, &serialized), Ok(true));
            let interpreted_state = interpreted.save_split_state(id).unwrap();
            assert!(generated.restore_split_state(id, &interpreted_state));
            assert_eq!(
                generated.save_split_state(id).as_deref(),
                Some(serialized.as_str())
            );
            assert_same_scene(&interpreted.render(), &generated.render());
            assert_eq!(interpreted.get("edits"), Ok(1_i64.into()));
            assert_eq!(generated.get_edits(), 1);

            let compiled_state = generated.save_split_state(id).unwrap();
            assert_eq!(
                interpreted.restore_split_state(id, &compiled_state),
                Ok(true)
            );
            assert!(generated.restore_split_state(id, &compiled_state));
            for invalid in ["invalid", &$wrong_mode] {
                assert_eq!(interpreted.restore_split_state(id, invalid), Ok(false));
                assert!(!generated.restore_split_state(id, invalid));
            }
            assert_eq!(interpreted.get("edits"), Ok(1_i64.into()));
            assert_eq!(generated.get_edits(), 1);
            assert_eq!(interpreted.restore_split_state(id, &initial), Ok(true));
            assert!(generated.restore_split_state(id, &initial));
            assert_eq!(interpreted.get("edits"), Ok(2_i64.into()));
            assert_eq!(generated.get_edits(), 2);
            assert!(interpreted.save_split_state("missing").is_err());
            assert!(interpreted.restore_split_state("root", &initial).is_err());
            assert_eq!(interpreted.take_error(), None);
        }};
    }
    let panes = ["navigation", "preview-pane", "detail"];
    round_trip!(
        SplitDemo,
        encode_split_state,
        panes,
        [Some(1.0), Some(2.0), Some(3.0)],
        encode_split_sizes(&panes, None)
    );
    let panes = ["sidebar", "editor", "inspector"];
    round_trip!(
        FillSplitDemo,
        encode_split_sizes,
        panes,
        [Some(144.0), None, Some(176.0)],
        encode_split_state(&panes, None)
    );
}

#[test]
fn split_state_uses_declared_pane_names_with_a_custom_handle() {
    let module = xrack_compiler::lower(
        &xrack_compiler::parse(include_str!("../../../language/expressions.xr")).unwrap(),
        "tests/language/expressions.xr",
    )
    .unwrap();
    let interpreted = xrack_interpreter::load_mlir(&module.to_mlir())
        .unwrap()
        .create("SplitPaneNamesParity")
        .unwrap();
    let mut generated = expressions_ui::SplitPaneNamesParity::new();
    let panes = ["@0", "@1", "fill"];
    let initial = xrack_runtime::encode_split_sizes(&panes, None);
    assert_eq!(generated.save_split_state("root"), Some(initial.clone()));
    assert_eq!(interpreted.save_split_state("root"), Ok(initial));

    generated.set_show_middle(false);
    interpreted.set("show-middle", false.into()).unwrap();
    let resized = xrack_runtime::encode_split_sizes(&panes, Some(&[Some(88.0), None, None]));
    assert_eq!(interpreted.restore_split_state("root", &resized), Ok(true));
    assert!(generated.restore_split_state("root", &resized));
    assert_eq!(generated.save_split_state("root"), Some(resized.clone()));
    assert_eq!(interpreted.save_split_state("root"), Ok(resized));
}

#[test]
fn horizontal_sliders_inherit_the_layout_direction_in_both_backends() {
    use xrack_layout::{Interaction, Point, Size, SliderKey, WheelAdjustment};
    use xrack_runtime::{LayoutDirection, Length, WheelEvent};

    fn exercise<C: Component>(mut ui: C, values: impl Fn(&C) -> [f64; 4], rtl: bool) {
        if !rtl {
            assert!(ui.dispatch("flip", "clicked"));
        }
        let size = Size::new(400.0, 260.0);
        let level = [1, 0];
        let band = [1, 1];
        let lower = [1, 1, 0];
        let upper = [1, 1, 1];
        let vertical = [1, 2];
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(&ui, &input, size);
        let slider = layout.at_path(&level).unwrap();
        let handle = slider.child_at(0).unwrap().bounds;
        let thumb = Point {
            x: handle.x + handle.width * 0.5,
            y: handle.y + handle.height * 0.5,
        };
        assert_eq!(
            slider.layout_direction,
            if rtl {
                LayoutDirection::RightToLeft
            } else {
                LayoutDirection::LeftToRight
            }
        );
        assert_eq!(thumb.x > slider.bounds.x + slider.bounds.width * 0.5, rtl);
        let minimum_side = if rtl {
            SliderKey::Right
        } else {
            SliderKey::Left
        };
        let beyond_maximum = Point {
            x: if rtl {
                slider.bounds.x - 5.0
            } else {
                slider.bounds.x + slider.bounds.width + 5.0
            },
            y: thumb.y,
        };
        assert!(input.range_pointer_press(&scene, &layout, thumb));
        assert!(input.slider_press(&scene, &layout).is_none());
        input.pointer_move(&scene, &layout, beyond_maximum);
        let drag = input.slider_drag(&scene, &layout).unwrap();
        assert_eq!(drag.path, level);
        assert!(ui.adjust_range_at(&scene, &drag.path, drag.action));
        assert_eq!(values(&ui)[0], 100.0);
        input.slider_release(&scene, &layout).unwrap();

        let (scene, layout) = prepare_list(&ui, &input, size);
        let key = input
            .slider_key(&scene, &layout, minimum_side, true)
            .unwrap();
        assert_eq!(key.path, level);
        assert!(ui.adjust_range_at(&scene, &key.path, key.action));
        input
            .slider_key(&scene, &layout, minimum_side, false)
            .unwrap();
        assert_eq!(values(&ui)[0], 90.0);

        let (scene, layout) = prepare_list(&ui, &input, size);
        let bounds = layout.at_path(&band).unwrap().bounds;
        let low_handle = layout.at_path(&lower).unwrap().bounds;
        let high_handle = layout.at_path(&upper).unwrap().bounds;
        assert_eq!(low_handle, layout.at_path(&[1, 1, 2]).unwrap().bounds);
        assert_eq!(low_handle.x > high_handle.x, rtl);
        let thumb = Point {
            x: low_handle.x + low_handle.width * 0.5,
            y: low_handle.y + low_handle.height * 0.5,
        };
        let midpoint = Point {
            x: bounds.x + bounds.width * 0.5,
            y: thumb.y,
        };
        input.pointer_move(&scene, &layout, thumb);
        let Some(WheelAdjustment::Range(wheel)) = input.wheel_adjustment(
            &scene,
            &layout,
            WheelEvent {
                delta_y: Length(-28.0),
                lines_y: -1.0,
                is_line: true,
                ..Default::default()
            },
            std::time::Instant::now(),
        ) else {
            panic!("expected the lower handle to receive the wheel");
        };
        assert_eq!(wheel.path, lower);
        assert!(input.range_pointer_press(&scene, &layout, thumb));
        assert!(input.slider_press(&scene, &layout).is_none());
        input.pointer_move(&scene, &layout, midpoint);
        assert!(input.slider_drag(&scene, &layout).is_none());
        assert_eq!(&values(&ui)[1..3], &[20.0, 70.0]);
        let (scene, layout) = prepare_list(&ui, &input, size);
        let preview = layout.at_path(&lower).unwrap().bounds;
        assert!((preview.x + preview.width * 0.5 - midpoint.x).abs() < 0.01);
        assert_eq!(layout.at_path(&upper).unwrap().bounds, high_handle);
        let commit = input.slider_release(&scene, &layout).unwrap();
        assert_eq!(commit.path, lower);
        assert!(ui.adjust_range_at(&scene, &commit.path, commit.action));
        assert_eq!(&values(&ui)[1..3], &[50.0, 70.0]);

        let (scene, layout) = prepare_list(&ui, &input, size);
        assert_eq!(input.focused.as_ref().unwrap().path, lower);
        input.focus_next(&scene, &layout, false);
        assert_eq!(input.focused.as_ref().unwrap().path, upper);
        let key = input
            .slider_key(&scene, &layout, minimum_side, true)
            .unwrap();
        assert_eq!(key.path, upper);
        assert!(ui.adjust_range_at(&scene, &key.path, key.action));
        assert_eq!(&values(&ui)[1..3], &[50.0, 60.0]);

        let (scene, layout) = prepare_list(&ui, &input, size);
        let target = input
            .accessibility_target(&scene, &layout, &vertical)
            .unwrap();
        input.accessibility_focus(target);
        let key = input
            .slider_key(&scene, &layout, SliderKey::Up, true)
            .unwrap();
        assert_eq!(key.path, vertical);
        assert!(ui.adjust_range_at(&scene, &key.path, key.action));
        assert_eq!(values(&ui)[3], 50.0);
    }

    for rtl in [true, false] {
        exercise(
            controls_ui::DirectionalSlidersDemo::new(),
            |ui| {
                assert!(ui.get_callback_values_current());
                [
                    ui.get_shown_level(),
                    ui.get_shown_lower(),
                    ui.get_shown_upper(),
                    ui.get_shown_vertical(),
                ]
            },
            rtl,
        );
        exercise(
            interpret_controls_fixture("DirectionalSlidersDemo"),
            |ui| {
                assert_eq!(ui.get("callback-values-current"), Ok(Value::Bool(true)));
                let values = [
                    "shown-level",
                    "shown-lower",
                    "shown-upper",
                    "shown-vertical",
                ]
                .map(|name| {
                    let Value::Float(value) = ui.get(name).unwrap() else {
                        panic!("expected numeric {name}");
                    };
                    value
                });
                assert_eq!(ui.take_error(), None);
                values
            },
            rtl,
        );
    }
}

#[test]
fn indicators_follow_inherited_direction_without_changing_control_state_semantics() {
    use crate::ui_driver::UiDriver;
    use xrack_layout::{ActivationKey, Interaction, NavigationKey, PageIndicatorGeometry, Size};
    use xrack_runtime::ControlAction;

    fn exercise<C: Component>(
        ui: C,
        flags: impl Fn(&C) -> [bool; 3],
        indices: impl Fn(&C) -> [i64; 2],
        rtl: bool,
    ) {
        let size = Size::new(464.0, 310.0);
        let mut driver = UiDriver::new(ui, FixedText, size);
        if !rtl {
            driver.click("flip");
        }
        let forward = if rtl {
            NavigationKey::Left
        } else {
            NavigationKey::Right
        };
        driver.click("check");
        driver.click("share");
        assert_eq!(flags(driver.component()), [true, true, true]);
        driver.tab();
        assert_eq!(driver.focused(), Some("standard"));
        assert!(driver.navigate(forward));
        assert_eq!(driver.focused(), Some("advanced"));
        assert_eq!(indices(driver.component()), [1, 0]);

        let mut input = Interaction::default();
        let (scene, frame) = prepare_list(driver.component(), &input, size);
        let switch = input.accessibility_target(&scene, &frame, &[1, 1]).unwrap();
        input.accessibility_focus(switch);
        input.key_press_with_scene(&scene, ActivationKey::Space);
        let toggle = input
            .key_release_with_scene(&scene, ActivationKey::Space)
            .unwrap();
        assert_eq!(toggle.element_id(), Some("wifi"));
        driver.update(|ui| assert!(ui.dispatch_at(&scene, &toggle.path, "clicked")));
        assert_eq!(flags(driver.component()), [true, false, true]);

        let path = [1, 4];
        let (scene, frame) = prepare_list(driver.component(), &input, size);
        let item = frame.at_path(&path).unwrap();
        let geometry = PageIndicatorGeometry::with_layout_direction(
            scene.at_path(&path).unwrap(),
            item.bounds,
            item.layout_direction,
        )
        .unwrap();
        let markers: Vec<_> = geometry.markers().collect();
        assert_eq!(markers[0].center.x > markers[3].center.x, rtl);
        assert!(markers[0].selected);
        input.pointer_move(&scene, &frame, markers[2].center);
        input.pointer_press_in_scene(&scene, &frame);
        let next = input.control_part_release(&scene, &frame).unwrap();
        assert_eq!(next.action, ControlAction::Select(2));
        driver.update(|ui| assert!(ui.control_at(&scene, &next.path, next.action)));
        assert_eq!(indices(driver.component()), [1, 2]);

        let (scene, frame) = prepare_list(driver.component(), &input, size);
        let next = input.focused_item_key(&scene, &frame, forward).unwrap();
        assert_eq!(next.action, ControlAction::Select(3));
        driver.update(|ui| assert!(ui.control_at(&scene, &next.path, next.action)));
        assert_eq!(indices(driver.component()), [1, 3]);
    }

    for rtl in [true, false] {
        exercise(
            controls_ui::DirectionalFeedbackDemo::new(),
            |ui| [ui.get_checked(), ui.get_wireless(), ui.get_shared()],
            |ui| [ui.get_profile(), ui.get_page()],
            rtl,
        );
        exercise(
            interpret_controls_fixture("DirectionalFeedbackDemo"),
            |ui| {
                ["checked", "wireless", "shared"].map(|name| {
                    let Value::Bool(value) = ui.get(name).unwrap() else {
                        panic!("expected toggle state {name}");
                    };
                    value
                })
            },
            |ui| {
                ["profile", "page"].map(|name| {
                    let Value::Int(value) = ui.get(name).unwrap() else {
                        panic!("expected index {name}");
                    };
                    assert_eq!(ui.take_error(), None);
                    value
                })
            },
            rtl,
        );
    }
}

#[test]
fn rtl_split_resize_and_saved_state_follow_logical_pane_identity() {
    use xrack_layout::{Interaction, NavigationKey, Point, Size, SplitResize};

    fn apply(ui: &mut impl Component, scene: &Node, resize: SplitResize) {
        let changed = if let Some(sizes) = resize.sizes {
            ui.resize_split_sizes_at(scene, &resize.path, &sizes)
        } else {
            ui.resize_split_at(scene, &resize.path, &resize.weights)
        };
        assert!(changed);
    }

    fn exercise<C: Component>(
        mut ui: C,
        set_rtl: impl Fn(&mut C, bool),
        read_saved: impl Fn(&C) -> String,
        size: Size,
        (save, restore): (&str, &str),
    ) -> String {
        let path = [0, 2];
        let handle_path = [0, 2, 3];
        let mut input = Interaction::default();
        let (_, left) = prepare_list(&ui, &input, size);
        let before = left.at_path(&path).unwrap();
        set_rtl(&mut ui, true);
        let (scene, right) = prepare_list(&ui, &input, size);
        let mirrored = right.at_path(&path).unwrap();
        for slot in 0..5 {
            let a = before.child_at(slot).unwrap().bounds;
            let b = mirrored.child_at(slot).unwrap().bounds;
            assert_eq!(a.width, b.width);
            assert_near(
                b.x + b.width,
                2.0 * before.bounds.x + before.bounds.width - a.x,
            );
        }
        if scene.at_path(&[0, 2, 2]).unwrap().kind == ItemKind::SplitView {
            let nested = mirrored.child_at(2).unwrap();
            assert!(nested.child_at(0).unwrap().bounds.y < nested.child_at(1).unwrap().bounds.y);
        }
        let range = right.split_handle_range(&handle_path).unwrap();
        assert_eq!((range.leading_pane, range.trailing_pane), (0, 1));
        let handle = right.at_path(&handle_path).unwrap().bounds;
        let start = Point {
            x: handle.x + handle.width * 0.5,
            y: handle.y + 16.0,
        };
        assert!(input.touch_split_press(&scene, &right, start));
        let moved = Point {
            x: start.x - 32.0,
            ..start
        };
        input.pointer_move(&scene, &right, moved);
        let drag = input.split_drag(&scene, &right).unwrap();
        apply(&mut ui, &scene, drag);
        assert!(input.finish_split_resize());

        let (scene, frame) = prepare_list(&ui, &input, size);
        let value = |frame: &xrack_layout::LayoutNode| {
            frame.split_handle_range(&handle_path).unwrap().value as f32
        };
        assert_near(value(&frame), range.value as f32 + 32.0);
        assert_near(
            frame.at_path(&handle_path).unwrap().bounds.x,
            handle.x - 32.0,
        );
        let resize = input
            .split_key(&scene, &frame, NavigationKey::Left)
            .unwrap();
        apply(&mut ui, &scene, resize);
        let (scene, frame) = prepare_list(&ui, &input, size);
        assert_near(value(&frame), range.value as f32 + 40.0);

        let target = input
            .accessibility_target(&scene, &frame, &handle_path)
            .unwrap();
        let resize = input
            .split_set_value(&scene, &frame, &target, range.value + 22.0)
            .unwrap();
        apply(&mut ui, &scene, resize);
        assert!(ui.dispatch(save, "clicked"));
        let saved = read_saved(&ui);
        let (scene, frame) = prepare_list(&ui, &input, size);
        let widths = split_widths(&frame);
        assert_near(value(&frame), range.value as f32 + 22.0);
        let bounds = frame.at_path(&handle_path).unwrap().bounds;
        let grabbed = Point {
            x: bounds.x + bounds.width * 0.5,
            y: start.y,
        };
        assert!(input.touch_split_press(&scene, &frame, grabbed));
        set_rtl(&mut ui, false);
        let (scene, frame) = prepare_list(&ui, &input, size);
        input.reconcile(&scene, &frame);
        assert!(!input.split_resize_active());
        assert_eq!(split_widths(&frame), widths);
        assert!(ui.dispatch(save, "clicked"));
        assert_eq!(read_saved(&ui), saved);

        let resize = input.split_key(&scene, &frame, NavigationKey::End).unwrap();
        apply(&mut ui, &scene, resize);
        assert!(ui.dispatch(restore, "clicked"));
        let (_, restored) = prepare_list(&ui, &input, size);
        for (actual, saved) in split_widths(&restored).into_iter().zip(widths) {
            assert_near(actual, saved);
        }
        saved
    }

    fn assert_near(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.03,
            "{actual} versus {expected}"
        );
    }

    let ratio = exercise(
        split_ui::SplitDemo::new(),
        |ui, rtl| ui.set_rtl(rtl),
        |ui| ui.get_saved_layout(),
        Size::new(760.0, 420.0),
        ("save-layout", "restore-layout"),
    );
    let fixed = exercise(
        split_ui::FillSplitDemo::new(),
        |ui, rtl| ui.set_rtl(rtl),
        |ui| ui.get_saved_layout(),
        Size::new(680.0, 320.0),
        ("save", "restore"),
    );
    for (name, expected, size, actions) in [
        (
            "SplitDemo",
            ratio,
            Size::new(760.0, 420.0),
            ("save-layout", "restore-layout"),
        ),
        (
            "FillSplitDemo",
            fixed,
            Size::new(680.0, 320.0),
            ("save", "restore"),
        ),
    ] {
        let actual = exercise(
            interpret_split_fixture(name),
            |ui, rtl| ui.set("rtl", rtl.into()).unwrap(),
            |ui| {
                let Value::String(saved) = ui.get("saved-layout").unwrap() else {
                    panic!("expected saved layout");
                };
                assert_eq!(ui.take_error(), None);
                saved
            },
            size,
            actions,
        );
        assert_eq!(actual, expected);
    }
}

#[test]
fn native_item_shares_geometry_state_input_and_lifecycle_in_both_backends() {
    use layout_ui::NativeControlDemo;
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
        time::Instant,
    };
    use xrack_layout::{ActivationKey, Point, Size};
    use xrack_runtime::{
        CustomItem, CustomItemChange, CustomItemContext, CustomItemData, CustomItemEvent,
        CustomItemUpdate, CustomItemUpdater, EventResult, KeyEvent, KeyPhase, PointerButton,
        PointerEvent, PointerEventKind, register_custom_item,
    };

    #[derive(Default)]
    struct Trace {
        width: Cell<f32>,
        updaters: RefCell<Vec<CustomItemUpdater>>,
        changes: RefCell<Vec<CustomItemChange>>,
        pointers: RefCell<Vec<(PointerEventKind, bool)>>,
        keys: Cell<usize>,
        activations: Cell<usize>,
    }

    struct Meter(Rc<Trace>);
    impl CustomItem for Meter {
        fn measure(&self, _: CustomItemData<'_>, _: [f32; 2]) -> [f32; 2] {
            [self.0.width.get(), 40.0]
        }

        fn baseline(&self, _: CustomItemData<'_>, _: [f32; 2]) -> f32 {
            24.0
        }

        fn contains(&self, context: CustomItemContext<'_>, [x, y]: [f32; 2]) -> bool {
            let bounds = context.placement.bounds;
            x < bounds.width * 0.75 && bounds.contains([x, y])
        }

        fn update_effects(&self, _: CustomItemData<'_>, _: CustomItemData<'_>) -> CustomItemUpdate {
            CustomItemUpdate::Paint
        }

        fn event(&self, context: CustomItemContext<'_>, event: CustomItemEvent<'_>) -> EventResult {
            match event {
                CustomItemEvent::Pointer(event) => {
                    assert!(context.state.id.is_some());
                    self.0
                        .pointers
                        .borrow_mut()
                        .push((event.kind, event.inside));
                    if event.kind == PointerEventKind::Down {
                        context.request_update(CustomItemUpdate::Paint);
                    }
                }
                CustomItemEvent::Key(KeyPhase::Pressed, _) => {
                    self.0.keys.set(self.0.keys.get() + 1)
                }
                CustomItemEvent::Activate => self.0.activations.set(self.0.activations.get() + 1),
                _ => {}
            }
            EventResult::Reject
        }

        fn changed(&self, context: CustomItemContext<'_>, change: CustomItemChange) {
            self.0.changes.borrow_mut().push(change);
            if change == CustomItemChange::Mounted {
                self.0
                    .updaters
                    .borrow_mut()
                    .push(context.updater().unwrap());
            }
        }
    }

    fn exercise<C: Component>(driver: &mut ui_driver::UiDriver<C>) {
        driver.click("meter");
        assert_eq!(driver.focused(), Some("meter"));
        assert!(driver.activate(ActivationKey::Enter));

        let scene = Rc::new(driver.scene().clone());
        let layout = driver.layout().clone();
        let route = driver.input().key_route(&scene, &layout).unwrap();
        driver.update(|ui| {
            route.dispatch(
                ui,
                &scene,
                &layout,
                KeyPhase::Pressed,
                &KeyEvent {
                    key: "ArrowUp".into(),
                    ..KeyEvent::default()
                },
            );
        });

        let scene = Rc::new(driver.scene().clone());
        let layout = driver.layout().clone();
        let rect = driver.bounds("meter");
        let start = Point {
            x: rect.x + rect.width * 0.5,
            y: rect.y + rect.height * 0.5,
        };
        let outside = Point {
            x: rect.x + rect.width * 0.9,
            y: start.y,
        };
        let event = PointerEvent {
            button: PointerButton::Primary,
            ..PointerEvent::default()
        };
        let input = xrack_layout::Interaction::default();
        assert!(
            input
                .begin_pointer_sequence(&scene, &layout, outside, event, Instant::now())
                .is_none()
        );
        let (mut sequence, down) = input
            .begin_pointer_sequence(&scene, &layout, start, event, Instant::now())
            .unwrap();
        let up = sequence
            .sample(
                &input,
                &scene,
                &layout,
                outside,
                PointerEventKind::Up,
                KeyModifiers::default(),
            )
            .unwrap();
        assert!(down.event.inside);
        assert!(!up.event.inside);
        driver.update(|ui| {
            down.apply(ui, &scene);
            up.apply(ui, &scene);
        });
    }

    use xrack_runtime::KeyModifiers;
    let trace = Rc::new(Trace::default());
    trace.width.set(80.0);
    let _registration = register_custom_item("level-meter", Meter(trace.clone())).unwrap();
    let source = include_str!("../../../../examples/layout/layout.xr");
    let module = xrack_compiler::prepare_preview(source, "layout.xr", Default::default()).unwrap();
    let instance = Program::from_module(&module.module)
        .unwrap()
        .create("NativeControlDemo")
        .unwrap();
    let size = Size::new(280.0, 170.0);
    let mut interpreted = ui_driver::UiDriver::headless(instance, size);
    let mut aot = ui_driver::UiDriver::headless(NativeControlDemo::new(), size);

    assert_eq!(
        trace.changes.borrow().as_slice(),
        &[CustomItemChange::Mounted, CustomItemChange::Mounted]
    );
    assert_eq!(interpreted.bounds("meter"), aot.bounds("meter"));
    let initial_width = aot.bounds("meter").width;
    assert!(initial_width >= 80.0);
    let meter = aot.bounds("meter");
    let marker = aot.bounds("marker");
    assert_eq!(marker, interpreted.bounds("marker"));
    assert_eq!(marker.x, meter.x + meter.width - marker.width - 3.0);
    assert_eq!(marker.y, meter.y + 3.0);
    assert_eq!(
        aot.component().get_meter_line(),
        aot.component().get_label_line()
    );
    assert_eq!(
        aot.component().get_anchored_line(),
        aot.component().get_reference_line()
    );
    assert_eq!(
        interpreted.component().get("meter-line"),
        Ok(aot.component().get_meter_line().into())
    );
    assert_eq!(
        interpreted.component().get("anchored-line"),
        Ok(aot.component().get_anchored_line().into())
    );

    exercise(&mut aot);
    exercise(&mut interpreted);
    assert_eq!(trace.activations.get(), 4);
    assert_eq!(trace.keys.get(), 2);
    assert_eq!(
        trace.pointers.borrow().as_slice(),
        &[
            (PointerEventKind::Down, true),
            (PointerEventKind::Up, false),
            (PointerEventKind::Down, true),
            (PointerEventKind::Up, false),
        ]
    );
    assert_eq!(aot.component().get_activations(), 2);
    assert_eq!(aot.component().get_key_count(), 1);
    assert_eq!(
        interpreted.component().get("activations"),
        Ok(Value::Int(2))
    );
    assert_eq!(interpreted.component().get("key-count"), Ok(Value::Int(1)));
    assert!(!aot.component().get_inside());
    assert_eq!(
        interpreted.component().get("inside"),
        Ok(Value::Bool(false))
    );

    let old_aot = aot.scene().clone();
    aot.update(|ui| ui.set_meter_data("color-only".to_owned()));
    assert!(old_aot.same_frame_inputs(aot.scene()));

    trace.width.set(112.0);
    for updater in trace.updaters.borrow().iter() {
        assert!(updater.request(CustomItemUpdate::Layout));
    }
    aot.update(|_| {});
    interpreted.update(|_| {});
    assert!(aot.bounds("meter").width > initial_width);
    assert!(aot.bounds("meter").width >= 112.0);
    assert_eq!(interpreted.bounds("meter"), aot.bounds("meter"));
    assert_eq!(
        trace
            .changes
            .borrow()
            .iter()
            .filter(|change| matches!(change, CustomItemChange::Placement { .. }))
            .count(),
        2
    );

    aot.update(|ui| ui.set_show_meter(false));
    interpreted.update(|ui| ui.set("show-meter", false.into()).unwrap());
    assert!(
        trace
            .updaters
            .borrow()
            .iter()
            .all(|updater| !updater.request(CustomItemUpdate::Paint))
    );
    assert_eq!(
        trace
            .changes
            .borrow()
            .iter()
            .filter(|change| **change == CustomItemChange::Unmounted)
            .count(),
        2
    );
}
