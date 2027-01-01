use crate::*;

#[test]
fn interpreted_grid_and_z_plans_match_compiled_and_dynamic_layouts() {
    use xrack_layout::{Interaction, Point, Size, layout};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let interpreted = program.create("GridPlans").unwrap();
    let mut compiled = expressions_ui::GridPlans::new();
    let viewport = Size::new(160.0, 200.0);
    for show_extra in [true, false] {
        interpreted
            .set("show-extra", Value::Bool(show_extra))
            .unwrap();
        compiled.set_show_extra(show_extra);
        let scene = interpreted.render();
        let expected = compiled.render();
        let plan = scene.children[0].static_grid().unwrap();
        assert_eq!(plan, expected.children[0].static_grid().unwrap());
        assert_eq!(plan.len(), 4);
        assert!(scene.children[1].static_grid().is_none());
        let frame = layout(&scene, viewport, &mut FixedText);
        assert_eq!(frame, layout(&expected, viewport, &mut FixedText));

        let mut fallback = scene.clone();
        let grid = &mut fallback.children_mut()[0];
        grid.write_input("visible", true);
        assert_eq!(grid.static_grid(), Some(plan));
        // Replacing the children forces dynamic placement with the same content.
        let cells = grid.take_children().unwrap();
        assert!(grid.set_children(cells));
        assert!(fallback.children[0].static_grid().is_none());
        assert_eq!(frame, layout(&fallback, viewport, &mut FixedText));
        fallback.children_mut()[0].children_mut()[0].write_input("rowspan", 1_i64);
        assert_ne!(
            frame.at_path(&[0, 2, 1]).unwrap().bounds,
            layout(&fallback, viewport, &mut FixedText)
                .at_path(&[0, 2, 1])
                .unwrap()
                .bounds,
        );
    }

    let mut interpreted = program.create("PaintOrderPlans").unwrap();
    let mut compiled = expressions_ui::PaintOrderPlans::new();
    let initial = interpreted.render();
    assert_eq!(initial.static_paint_order(), Some(&[1, 0][..]));
    assert_eq!(initial.children[0].static_paint_order(), Some(&[1, 0][..]));
    assert!(initial.children[1].static_paint_order().is_none());

    fn click(ui: &mut impl Component, point: Point) -> Vec<usize> {
        let mut input = Interaction::default();
        let scene = ui.render();
        let frame = layout(&scene, Size::new(240.0, 100.0), &mut FixedText);
        input.pointer_move(&scene, &frame, point);
        input.pointer_press_in_scene(&scene, &frame);
        let target = input.pointer_release_target().unwrap();
        assert!(ui.dispatch_at(&scene, &target.path, "clicked"));
        target.path
    }

    for (point, path, winner) in [
        (Point { x: 20.0, y: 20.0 }, [0, 0], "upper"),
        (Point { x: 140.0, y: 20.0 }, [1, 1], "fixed-peer"),
    ] {
        assert_eq!(click(&mut interpreted, point), path);
        assert_eq!(click(&mut compiled, point), path);
        assert_eq!(
            interpreted.get("winner").unwrap(),
            Value::String(winner.into())
        );
        assert_eq!(compiled.get_winner(), winner);
    }
    interpreted.set("live-z", Value::Float(3.0)).unwrap();
    compiled.set_live_z(3.0);
    let point = Point { x: 140.0, y: 20.0 };
    assert_eq!(click(&mut interpreted, point), [1, 0]);
    assert_eq!(click(&mut compiled, point), [1, 0]);
    assert_eq!(
        interpreted.get("winner").unwrap(),
        Value::String("changing".into())
    );

    let mut edited = interpreted.render();
    edited.children_mut()[0].children_mut()[0].write_input("z", -1.0);
    assert!(edited.static_paint_order().is_none());
    assert!(edited.children[0].static_paint_order().is_none());
    let frame = layout(&edited, Size::new(240.0, 100.0), &mut FixedText);
    assert_eq!(
        frame.children[0].child_paint_order().collect::<Vec<_>>(),
        [0, 1]
    );
}

#[test]
fn component_instances_keep_child_grid_and_paint_plans_with_layout_overrides() {
    use xrack_layout::{Size, layout};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let ui = Program::from_module(&preview.module)
        .unwrap()
        .create("InstanceScenePlans")
        .unwrap();
    let mut generated = expressions_ui::InstanceScenePlans::new();
    for (wide, width) in [(false, 100.0), (true, 150.0)] {
        ui.set("wide", wide.into()).unwrap();
        generated.set_wide(wide);
        let interpreted = ui.try_render().unwrap();
        let compiled = generated.render_shared();
        assert_same_scene(&interpreted, &compiled);
        let a = interpreted.find("grid").unwrap();
        let b = compiled.find("grid").unwrap();
        for grid in [a, b] {
            assert_eq!(grid.length("width"), Some(width));
            assert!(grid.geometry_targets().next().is_some());
            assert_eq!(
                grid.static_grid()
                    .expect("instance lost its grid plan")
                    .len(),
                2
            );
            assert_eq!(grid.static_paint_order(), Some(&[1, 0][..]));
        }
        assert_eq!(a.static_grid(), b.static_grid());
        let viewport = Size::new(200.0, 100.0);
        assert_eq!(
            layout(&interpreted, viewport, &mut FixedText),
            layout(&compiled, viewport, &mut FixedText),
        );
    }
}

#[test]
fn dynamic_gradient_angle_is_sampled_before_color_stops() {
    use std::{cell::RefCell, rc::Rc};
    use xrack_runtime::{Brush, Color};

    let text = r##"
    module {
      "xr.component"() ({
        "xr.callback"() ({
          %value = "xr.literal"() {value = "90"} : () -> !xr.float
          "xr.return"(%value) {name = "result"} : (!xr.float) -> ()
          "xr.end"() : () -> ()
        }) {name = "angle", parameters = "[]", pure = "true"} : () -> ()
        "xr.callback"() ({
          %value = "xr.literal"() {value = "#112233"} : () -> !xr.color
          "xr.return"(%value) {name = "result"} : (!xr.color) -> ()
          "xr.end"() : () -> ()
        }) {name = "color", parameters = "[]", pure = "true"} : () -> ()
        "xr.element"() ({
          %angle = "xr.call"() {owner = "root", value = "angle"} : () -> !xr.float
          %color = "xr.call"() {owner = "root", value = "color"} : () -> !xr.color
          %start = "xr.literal"() {value = "0"} : () -> !xr.float
          %stop = "xr.gradient_stop"(%color, %start) {value = ""} : (!xr.color, !xr.float) -> !xr.gradientstop
          %brush = "xr.linear_gradient"(%angle, %stop) {value = ""} : (!xr.float, !xr.gradientstop) -> !xr.brush
          "xr.bind"(%brush) {name = "background"} : (!xr.brush) -> ()
          "xr.end"() : () -> ()
        }) {id = "root", key = "root", kind = "Window"} : () -> ()
        "xr.end"() : () -> ()
      }) {sym_name = "GradientOrder", exported = "true"} : () -> ()
    }"##;
    let raw = xrack_compiler::mlir::Module::parse(text).unwrap();
    let optimized = xrack_compiler::mlir::Module::parse(text)
        .unwrap()
        .optimize()
        .unwrap();
    for module in [&raw, &optimized] {
        let rust = xrack_compiler::codegen::generate(module)
            .unwrap()
            .to_string();
        let brush = rust
            .split(":: xrack_runtime :: Brush :: Linear")
            .nth(1)
            .unwrap();
        let angle = brush.find("__xr_invoke_cb_726f6f74_angle").unwrap();
        let color = brush.find("__xr_invoke_cb_726f6f74_color").unwrap();
        assert!(angle < color);
        let gradient = module
            .operations()
            .find(|op| op.name() == "xr.component")
            .unwrap()
            .children()
            .find(|op| op.name() == "xr.element")
            .unwrap()
            .children()
            .find(|op| op.name() == "xr.linear_gradient")
            .unwrap();
        let operands = xrack_compiler::mlir::GradientRef::from_operation(gradient).unwrap();
        assert_eq!(
            operands
                .angle
                .unwrap()
                .defining_operation()
                .unwrap()
                .attr("value"),
            Ok("angle")
        );
        assert_eq!(operands.stops.len(), 1);
        let (color, offset) = operands.stops[0];
        assert_eq!(
            color.defining_operation().unwrap().attr("value"),
            Ok("color")
        );
        assert_eq!(offset.defining_operation().unwrap().attr("value"), Ok("0"));
        assert_eq!(
            xrack_compiler::mlir::GradientRef::static_group(gradient),
            None
        );
        let program = Program::from_module(module).unwrap();
        let instance = program.create("GradientOrder").unwrap();
        let original = instance.try_render().unwrap();
        let Some(xrack_runtime::PropertyRef::Brush(Brush::Linear { stops, .. })) =
            original.properties.get("background")
        else {
            panic!("expected linear gradient");
        };
        assert_eq!(stops[0].color, Color(0x112233ff));
        let calls = Rc::new(RefCell::new(Vec::new()));
        instance
            .on("angle", {
                let calls = calls.clone();
                Rc::new(move |_| {
                    calls.borrow_mut().push("angle");
                    Ok(Some(45.0.into()))
                })
            })
            .unwrap();
        instance
            .on("color", {
                let calls = calls.clone();
                Rc::new(move |_| {
                    calls.borrow_mut().push("color");
                    Ok(Some(Color(0x445566ff).into()))
                })
            })
            .unwrap();
        let scene = instance.try_render().unwrap();
        assert_eq!(*calls.borrow(), ["angle", "color"]);
        let Some(xrack_runtime::PropertyRef::Brush(Brush::Linear {
            angle_degrees,
            stops,
        })) = scene.properties.get("background")
        else {
            panic!("expected linear gradient");
        };
        assert_eq!(*angle_degrees, 45.0);
        assert_eq!(stops[0].color, Color(0x445566ff));
        assert_eq!(stops[0].offset, 0.0);
    }
}

#[test]
fn reactive_gradient_stops_are_shared_per_component_and_refresh_after_color_changes() {
    use std::sync::Arc;
    use xrack_runtime::{Brush, Color, GradientStop};

    fn stops(node: &Node) -> &Arc<[GradientStop]> {
        match node.properties.get("background").unwrap() {
            xrack_runtime::PropertyRef::Brush(Brush::Linear { stops, .. }) => stops,
            _ => panic!("expected a linear gradient"),
        }
    }
    fn check(scene: &Node) {
        assert!(Arc::ptr_eq(
            stops(&scene.children[0]),
            stops(&scene.children[1])
        ));
        let first = stops(&scene.children[2].children[0]);
        assert!(Arc::ptr_eq(first, stops(&scene.children[0])));
        for row in scene.children[2..]
            .iter()
            .flat_map(|repeat| &repeat.children)
        {
            assert!(Arc::ptr_eq(first, stops(row)));
        }
    }

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let interpreted = program.create("ReactiveBrushScenes").unwrap();
    let another = program.create("ReactiveBrushScenes").unwrap();
    let mut generated = expressions_ui::ReactiveBrushScenes::new();
    let first = interpreted.try_render().unwrap();
    let generated_first = generated.render();
    assert_same_scene(&first, &generated_first);
    check(&first);
    check(&generated_first);
    assert!(!Arc::ptr_eq(
        stops(&first.children[0]),
        stops(&another.try_render().unwrap().children[0])
    ));

    let color = Color(0x112233ff);
    interpreted.set("accent", Value::Color(color)).unwrap();
    generated.set_accent(color);
    let next = interpreted.try_render().unwrap();
    let generated_next = generated.render();
    assert_same_scene(&next, &generated_next);
    check(&next);
    check(&generated_next);
    assert_eq!(stops(&next.children[2].children[0])[0].color, color);
    assert!(!Arc::ptr_eq(
        stops(&first.children[2].children[0]),
        stops(&next.children[2].children[0])
    ));
}

#[test]
fn forwarded_alias_and_state_input_match_generated_component() {
    let source = include_str!("../../../../examples/layout/layout.xr");
    let preview = xrack_compiler::prepare_preview(source, "layout.xr", Default::default()).unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("ComponentStatesDemo")
        .unwrap();
    let mut generated = layout_ui::ComponentStatesDemo::new();

    let check = |interpreted: &Instance, generated: &layout_ui::ComponentStatesDemo| {
        assert_same_scene(&interpreted.try_render().unwrap(), &generated.render());
        assert_eq!(
            interpreted.get("effective-caption").unwrap(),
            Value::String(generated.get_effective_caption()),
        );
    };
    check(&interpreted, &generated);
    assert!(interpreted.dispatch("toggle", "clicked"));
    assert!(generated.dispatch("toggle", "clicked"));
    check(&interpreted, &generated);

    let text = "manually set".to_owned();
    interpreted
        .invoke("set-banner", &[Value::String(text.clone())])
        .unwrap();
    generated.invoke_set_banner(text);
    check(&interpreted, &generated);
    assert!(interpreted.dispatch("toggle", "clicked"));
    assert!(generated.dispatch("toggle", "clicked"));
    check(&interpreted, &generated);
}

#[test]
fn incoming_callback_precedes_defaults_on_equivalent_nested_aliases() {
    let source = include_str!("../../../language/expressions.xr");
    let preview =
        xrack_compiler::prepare_preview(source, "expressions.xr", Default::default()).unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("CallbackPrecedenceParity")
        .unwrap();
    let mut generated = expressions_ui::CallbackPrecedenceParity::new();

    assert_eq!(interpreted.get("overridden"), Ok(31_i64.into()));
    assert_eq!(interpreted.get("same-slot"), Ok(32_i64.into()));
    assert_eq!(interpreted.get("fallback"), Ok(11_i64.into()));
    assert_eq!(generated.get_overridden(), 31);
    assert_eq!(generated.get_same_slot(), 32);
    assert_eq!(generated.get_fallback(), 11);

    interpreted
        .on(
            "public-score",
            std::rc::Rc::new(|args| {
                let [Value::Int(value)] = args else {
                    unreachable!()
                };
                Ok(Some((value + 100).into()))
            }),
        )
        .unwrap();
    generated.on_public_score(|value| value + 100);
    assert_eq!(interpreted.get("overridden"), Ok(101_i64.into()));
    assert_eq!(interpreted.get("same-slot"), Ok(102_i64.into()));
    assert_eq!(generated.get_overridden(), 101);
    assert_eq!(generated.get_same_slot(), 102);
    assert_eq!(interpreted.get("fallback"), Ok(11_i64.into()));
    assert_eq!(generated.get_fallback(), 11);

    let duplicate = source.replace(
        "fallback(value) => { value + 10 }",
        "fallback(value) => { value + 10 } supplied(value) => { value + 40 }",
    );
    let diagnostic = "multiple alias handlers target the same callback";
    let compiled_error = xrack_compiler::compile(&duplicate, "expressions.xr")
        .err()
        .expect("compiler accepted two defaults for the same callback");
    assert!(
        compiled_error.to_string().contains(diagnostic),
        "{compiled_error}"
    );
    let document = xrack_compiler::parse(&duplicate).unwrap();
    let raw = xrack_compiler::mlir::lower(&document, "expressions.xr").unwrap();
    let interpreted_error = xrack_interpreter::load_mlir(&raw).err().unwrap();
    assert_eq!(interpreted_error.to_string(), compiled_error.to_string());
}

#[test]
fn nested_property_aliases_preserve_incoming_links_and_local_defaults() {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("PropertyForwardParity")
        .unwrap();
    let mut generated = expressions_ui::PropertyForwardParity::new();
    let check = |generated: &expressions_ui::PropertyForwardParity, value: i64| {
        assert_eq!(generated.get_external(), value);
        assert_eq!(generated.get_edited(), value);
        assert_eq!(generated.get_overridden(), value);
        assert_eq!(generated.get_fallback(), 20);
        for name in ["external", "edited", "overridden"] {
            assert_eq!(interpreted.get(name), Ok(value.into()), "{name}");
        }
        assert_eq!(interpreted.get("fallback"), Ok(20_i64.into()));
    };
    check(&generated, 30);

    interpreted.set("external", 40_i64.into()).unwrap();
    generated.set_external(40);
    check(&generated, 40);

    interpreted.set("edited", 50_i64.into()).unwrap();
    generated.set_edited(50);
    check(&generated, 50);

    interpreted.set("external", 30_i64.into()).unwrap();
    generated.set_external(30);
    check(&generated, 30);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn nested_property_state_preserves_its_base_binding() {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("PropertyForwardStateParity")
        .unwrap();
    let mut generated = expressions_ui::PropertyForwardStateParity::new();
    let check = |compiled: &expressions_ui::PropertyForwardStateParity, value| {
        assert_eq!(actual.get("edited"), Ok(Value::Int(value)));
        assert_eq!(actual.get("observed"), Ok(Value::Int(value)));
        assert_eq!(compiled.get_edited(), value);
        assert_eq!(compiled.get_observed(), value);
    };
    check(&generated, 30);
    actual.set("active", true.into()).unwrap();
    generated.set_active(true);
    check(&generated, 40);
    assert!(actual.set("edited", 50_i64.into()).is_err());
    check(&generated, 40);
    actual.set("base", 35_i64.into()).unwrap();
    generated.set_base(35);
    check(&generated, 40);
    actual.set("active", false.into()).unwrap();
    generated.set_active(false);
    check(&generated, 35);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn callback_statements_can_replace_the_host_return_handler_for_the_current_call() {
    use std::{cell::Cell, rc::Rc};

    let actual = callback_replacement_fixture();
    let mut generated = expressions_ui::CallbackReplacementParity::new();
    actual
        .on("advance", Rc::new(|_| Ok(Some(10.into()))))
        .unwrap();
    generated.on_advance(|| 10);
    actual
        .on("replace", {
            let owner = Cell::new(Some(actual.clone()));
            Rc::new(move |_| {
                if let Some(owner) = owner.take() {
                    assert_eq!(owner.get("steps"), Ok(1.into()));
                    owner
                        .on("advance", Rc::new(|_| Ok(Some(20.into()))))
                        .unwrap();
                }
                Ok(None)
            })
        })
        .unwrap();
    generated.on_replace({
        let owner = generated.as_weak();
        move || {
            let mut owner = owner.upgrade().unwrap();
            if owner.get_steps() == 1 {
                owner.on_advance(|| 20);
            }
        }
    });
    assert_eq!(generated.invoke_advance(), 20);
    assert_eq!(actual.invoke("advance", &[]), Ok(Some(20.into())));
    assert_eq!(generated.invoke_advance(), 20);
    assert_eq!(actual.invoke("advance", &[]), Ok(Some(20.into())));
    assert_eq!(actual.get("steps"), Ok(2.into()));
    assert_eq!(generated.get_steps(), 2);
}

#[test]
fn weak_host_callbacks_track_properties_without_retaining_components() {
    use std::rc::Rc;

    let actual = callback_replacement_fixture();
    let mut generated = expressions_ui::CallbackReplacementParity::new();
    let actual_weak = actual.as_weak();
    let generated_weak = generated.as_weak();
    actual
        .on("probe", {
            let owner = actual_weak.clone();
            Rc::new(move |_| {
                let owner = owner.upgrade().expect("live callback owner");
                owner
                    .get("steps")
                    .map(Some)
                    .map_err(|error| error.to_string())
            })
        })
        .unwrap();
    generated.on_probe({
        let owner = generated_weak.clone();
        move || owner.upgrade().expect("live callback owner").get_steps()
    });

    assert_eq!(actual.get("observed"), Ok(0_i64.into()));
    assert_eq!(generated.get_observed(), 0);
    for count in 1..=2 {
        assert_eq!(actual.invoke("advance", &[]), Ok(Some((-1_i64).into())));
        assert_eq!(generated.invoke_advance(), -1);
        assert_eq!(actual.get("observed"), Ok(count.into()));
        assert_eq!(generated.get_observed(), count);
    }

    drop(actual);
    drop(generated);
    assert!(actual_weak.upgrade().is_none());
    assert!(generated_weak.upgrade().is_none());
}

#[test]
fn host_callbacks_can_replace_themselves_without_losing_dependency_invalidation() {
    use std::{cell::Cell, rc::Rc};

    let actual = callback_replacement_fixture();
    let mut generated = expressions_ui::CallbackReplacementParity::new();
    actual
        .on("probe", {
            let owner = Cell::new(Some(actual.clone()));
            Rc::new(move |_| {
                owner
                    .take()
                    .unwrap()
                    .on("probe", Rc::new(|_| Ok(Some(20.into()))))
                    .unwrap();
                Ok(Some(10.into()))
            })
        })
        .unwrap();
    generated.on_probe({
        let owner = generated.as_weak();
        move || {
            owner.upgrade().unwrap().on_probe(|| 20);
            10
        }
    });
    assert_eq!(actual.get("observed"), Ok(10.into()));
    assert_eq!(generated.get_observed(), 10);
    assert_eq!(actual.get("observed"), Ok(20.into()));
    assert_eq!(generated.get_observed(), 20);

    actual
        .on("advance", {
            let owner = Cell::new(Some(actual.clone()));
            Rc::new(move |_| {
                owner
                    .take()
                    .unwrap()
                    .on("advance", Rc::new(|_| Ok(Some(40.into()))))
                    .unwrap();
                Ok(Some(30.into()))
            })
        })
        .unwrap();
    generated.on_advance({
        let owner = generated.as_weak();
        move || {
            owner.upgrade().unwrap().on_advance(|| 40);
            30
        }
    });
    assert_eq!(actual.invoke("advance", &[]), Ok(Some(30.into())));
    assert_eq!(generated.invoke_advance(), 30);
    assert_eq!(actual.invoke("advance", &[]), Ok(Some(40.into())));
    assert_eq!(generated.invoke_advance(), 40);
}

#[test]
fn button_checked_uses_the_first_mounted_value_option_across_pages() {
    fn exercise<C: Component>(
        mut ui: C,
        selected: impl Fn(&C) -> bool,
        open: impl Fn(&mut C),
        advance: impl Fn(&mut C, &str, Value),
    ) {
        let expect = |ui: &C, checked: bool| {
            assert_eq!(selected(ui), checked);
            let scene = ui.render_shared();
            assert_eq!(
                scene.find("fallback").unwrap().boolean("checked", !checked),
                checked
            );
        };
        expect(&ui, true);
        open(&mut ui);
        expect(&ui, true);
        advance(&mut ui, "tab-index", Value::Int(1));
        expect(&ui, true);
        advance(&mut ui, "swipe-index", Value::Int(1));
        expect(&ui, false);
        advance(&mut ui, "allow-alias", Value::Bool(false));
        expect(&ui, true);
    }
    use controls_ui::CheckedGroupPagesDemo;
    exercise(
        CheckedGroupPagesDemo::new(),
        CheckedGroupPagesDemo::get_fallback_checked,
        CheckedGroupPagesDemo::invoke_open_options,
        |ui, name, value| match (name, value) {
            ("tab-index", Value::Int(index)) => ui.set_tab_index(index),
            ("swipe-index", Value::Int(index)) => ui.set_swipe_index(index),
            ("allow-alias", Value::Bool(enabled)) => ui.set_allow_alias(enabled),
            _ => unreachable!(),
        },
    );
    exercise(
        interpret_controls_fixture("CheckedGroupPagesDemo"),
        |ui| ui.get("fallback-checked") == Ok(Value::Bool(true)),
        |ui| {
            ui.invoke("open-options", &[]).unwrap();
        },
        |ui, name, value| ui.set(name, value).unwrap(),
    );
}

#[test]
fn secondary_window_mount_visibility_and_close_guard_match_compiled_mode() {
    use counter_ui::SecondaryWindowDemo;
    use std::rc::Rc;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/counter/counter.xr"),
        "counter.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("SecondaryWindowDemo")
        .unwrap();
    let mut expected = SecondaryWindowDemo::new();

    fn exercise(ui: &mut impl Component) -> (Node, Node) {
        let show = [0, 3, 0];
        let hide = [0, 3, 1];
        let close = [0, 3, 2];
        let add = [0, 2];
        let note = [0, 1];
        let allow = [0, 2];
        assert!(ui.secondary_windows().unwrap().is_empty());

        assert!(ui.dispatch_at(&ui.render(), &show, "clicked"));
        let first = ui.secondary_windows().unwrap();
        assert_eq!(first.len(), 1);
        let id = first[0].id();
        let mut child = first[0].mount().unwrap();
        assert_eq!(
            child.render().text("title"),
            Some("XRack · Secondary window")
        );
        assert!(ui.dispatch_at(&ui.render(), &add, "clicked"));
        assert!(Rc::ptr_eq(&first, &ui.secondary_windows().unwrap()));
        assert_eq!(
            child.render().at_path(&[0, 0]).unwrap().text("text"),
            Some("Shared count · 1")
        );
        assert!(child.edit_at(&child.render(), &note, "Keep draft".into()));
        assert!(child.dispatch_at(&child.render(), &allow, "clicked"));
        assert!(ui.dispatch_at(&ui.render(), &close, "clicked"));
        assert!(child.take_window_close_request());
        assert!(!child.close_requested());
        assert_eq!(ui.secondary_windows().unwrap()[0].id(), id);

        assert!(ui.dispatch_at(&ui.render(), &hide, "clicked"));
        assert!(ui.secondary_windows().unwrap().is_empty());
        assert!(ui.dispatch_at(&ui.render(), &close, "clicked"));
        assert!(!child.take_window_close_request());
        drop(child);

        assert!(ui.dispatch_at(&ui.render(), &show, "clicked"));
        let visible = ui.secondary_windows().unwrap();
        assert_eq!(visible[0].id(), id);
        let mut child = visible[0].mount().unwrap();
        let scene = child.render();
        assert_eq!(
            scene.at_path(&note).unwrap().text("text"),
            Some("Keep draft")
        );
        assert_eq!(
            scene.at_path(&[0, 3]).unwrap().text("text"),
            Some("Close request · 1")
        );

        assert!(child.dispatch_at(&scene, &allow, "clicked"));
        assert!(ui.dispatch_at(&ui.render(), &close, "clicked"));
        assert!(child.take_window_close_request());
        assert!(child.close_requested());
        visible[0].closed();
        assert!(ui.secondary_windows().unwrap().is_empty());

        assert!(ui.dispatch_at(&ui.render(), &show, "clicked"));
        assert_eq!(ui.secondary_windows().unwrap()[0].id(), id);
        (
            ui.render(),
            ui.secondary_windows().unwrap()[0].mount().unwrap().render(),
        )
    }

    let (parent, child) = exercise(&mut actual);
    let (expected_parent, expected_child) = exercise(&mut expected);
    assert_same_scene(&parent, &expected_parent);
    assert_same_scene(&child, &expected_child);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn mounted_secondary_window_falls_back_after_parent_drop() {
    use expressions_ui::RetainedWindowParent;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("RetainedWindowParent")
        .unwrap();
    let mut generated = RetainedWindowParent::new();
    actual.set("count", 19_i64.into()).unwrap();
    generated.set_count(19);
    let mut actual_child = actual.secondary_windows().unwrap()[0].mount().unwrap();
    let mut generated_child = generated.secondary_windows().unwrap()[0].mount().unwrap();

    for child in [&mut actual_child, &mut generated_child] {
        let scene = child.render();
        assert_eq!(scene.children[0].text("text"), Some("19/41/parent"));
        assert_eq!(scene.children[1].text("text"), Some("7/false/0"));
        assert!(child.dispatch_at(&scene, &[2], "clicked"));
    }
    assert_eq!(actual.get("shared"), Ok(Value::String("pinged".into())));
    assert_eq!(generated.get_shared(), "pinged");
    assert_same_scene(&actual_child.render(), &generated_child.render());
    assert!(!actual_child.scene_dirty());
    assert!(!generated_child.scene_dirty());

    drop(actual);
    drop(generated);
    assert!(actual_child.scene_dirty());
    assert!(generated_child.scene_dirty());

    for child in [&mut actual_child, &mut generated_child] {
        let scene = child.render();
        assert_eq!(scene.children[0].text("text"), Some("3/4/local"));
        assert_eq!(scene.children[1].text("text"), Some("0/true/1"));
        assert!(child.dispatch_at(&scene, &[2], "clicked"));
        let scene = child.render();
        assert_eq!(scene.children[1].text("text"), Some("0/true/2"));
        assert!(child.edit_at(&scene, &[3], "ignored".into()));
        assert_eq!(child.render().children[3].text("text"), Some("local"));
    }
    assert_same_scene(&actual_child.render(), &generated_child.render());
}

#[test]
fn distributed_radio_groups_keep_declaration_slots_and_nested_component_paths() {
    use selection_ui::GroupedRadiosDemo;
    use xrack_runtime::ControlAction;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/selection/selection.xr"),
        "selection.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("GroupedRadiosDemo")
        .unwrap();
    let mut expected = GroupedRadiosDemo::new();
    assert_same_scene(&actual.render(), &expected.render());

    let activate = ControlAction::ActivateRadioOption;
    assert!(actual.control_at(&actual.render(), &[0, 1, 0, 0], activate));
    assert!(expected.control_at(&expected.render(), &[0, 1, 0, 0], activate));
    assert_eq!(actual.get("mode").unwrap(), Value::String("fast".into()));
    assert_eq!(
        actual.get("last-mode").unwrap(),
        Value::String("fast".into())
    );
    let stale = actual.render();
    let expected_stale = expected.render();
    actual.set("mode-enabled", false.into()).unwrap();
    expected.set_mode_enabled(false);
    assert!(!actual.control_at(&stale, &[0, 1, 1, 0], activate));
    assert!(!expected.control_at(&expected_stale, &[0, 1, 1, 0], activate));

    actual.set("show-high", false.into()).unwrap();
    expected.set_show_high(false);
    let scene = actual.render();
    let path = [0, 2, 3];
    let member = scene
        .at_path(&path)
        .unwrap()
        .button_view()
        .group
        .as_ref()
        .unwrap();
    assert_eq!(member.component_path(&path), Some(&[0, 2][..]));
    assert_eq!(member.index, 2);
    assert!(actual.control_at(&scene, &path, activate));
    assert!(expected.control_at(&expected.render(), &path, activate));
    assert_eq!(actual.get("quality").unwrap(), Value::Int(2));
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn page_input_rejects_unmounted_children_without_rendering_the_new_page() {
    use expressions_ui::MountedPageInputParity;
    use std::{cell::Cell, rc::Rc};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("MountedPageInputParity")
        .unwrap();
    let mut expected = MountedPageInputParity::new();
    let actual_reads = Rc::new(Cell::new(0));
    let expected_reads = Rc::new(Cell::new(0));
    actual
        .on("page-content", {
            let reads = actual_reads.clone();
            Rc::new(move |_| {
                reads.set(reads.get() + 1);
                Ok(Some(Value::String("new page".into())))
            })
        })
        .unwrap();
    expected.on_page_content({
        let reads = expected_reads.clone();
        move || {
            reads.set(reads.get() + 1);
            "new page".into()
        }
    });
    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    let paths = [[0, 0, 0], [1, 0, 0], [2, 0, 0]];
    for path in paths {
        assert!(
            actual.dispatch_at(&actual_scene, &path, "clicked"),
            "{path:?}"
        );
        assert!(
            expected.dispatch_at(&expected_scene, &path, "clicked"),
            "{path:?}"
        );
    }
    actual.set("tab", 1_i64.into()).unwrap();
    expected.set_tab(1);
    actual.set("swipe", 1_i64.into()).unwrap();
    expected.set_swipe(1);
    actual.invoke("advance", &[]).unwrap();
    expected.invoke_advance();
    for path in paths {
        assert!(
            !actual.dispatch_at(&actual_scene, &path, "clicked"),
            "{path:?}"
        );
        assert!(
            !expected.dispatch_at(&expected_scene, &path, "clicked"),
            "{path:?}"
        );
    }
    assert_eq!(actual.get("clicks"), Ok(111_i64.into()));
    assert_eq!(expected.get_clicks(), 111);
    assert_eq!((actual_reads.get(), expected_reads.get()), (0, 0));
    assert_eq!(actual.take_error(), None);
}

#[test]
fn typed_input_rechecks_ancestors_across_component_boundaries() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{EventResult, FocusEvent, FocusReason, KeyEvent, KeyPhase, WheelEvent};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("TypedInputAncestorParity")
        .unwrap();
    let mut expected = expressions_ui::TypedInputAncestorParity::new();
    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    let wheel = WheelEvent::default();
    let key = KeyEvent {
        key: "x".into(),
        ..Default::default()
    };
    let loss = FocusEvent::Lost(FocusReason::LayoutChange);
    let wheel_path = [0, 0, 0];
    let focus_path = [0, 0, 1];

    actual.set("allowed", false.into()).unwrap();
    expected.set_allowed(false);
    for (ui, scene) in [
        (&mut actual as &mut dyn Component, &*actual_scene),
        (&mut expected, &*expected_scene),
    ] {
        assert_eq!(
            ui.wheel_event_at(scene, &wheel_path, &wheel),
            EventResult::Reject
        );
        assert_eq!(
            ui.key_event_at(scene, &focus_path, KeyPhase::Pressed, &key),
            EventResult::Reject
        );
        assert!(ui.focus_event_at(scene, &focus_path, loss));
    }
    actual.set("allowed", true.into()).unwrap();
    expected.set_allowed(true);
    actual.set("shown", false.into()).unwrap();
    expected.set_shown(false);
    for (ui, scene) in [
        (&mut actual as &mut dyn Component, &*actual_scene),
        (&mut expected, &*expected_scene),
    ] {
        assert_eq!(
            ui.wheel_event_at(scene, &wheel_path, &wheel),
            EventResult::Reject
        );
        assert_eq!(
            ui.wheel_event_at(scene, &[1, 0], &wheel),
            EventResult::Accept
        );
    }
    actual.set("shown", true.into()).unwrap();
    expected.set_shown(true);
    assert_eq!(
        actual.wheel_event_at(&actual_scene, &wheel_path, &wheel),
        EventResult::Accept
    );
    assert_eq!(
        expected.wheel_event_at(&expected_scene, &wheel_path, &wheel),
        EventResult::Accept
    );
    actual
        .on("check-wheel", {
            let owner = Cell::new(Some(actual.clone()));
            Rc::new(move |_| {
                if let Some(owner) = owner.take() {
                    owner
                        .set("allowed", false.into())
                        .map_err(|error| error.to_string())?;
                }
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    expected.on_check_wheel({
        let owner = expected.as_weak();
        move || {
            owner.upgrade().unwrap().set_allowed(false);
            true
        }
    });
    assert_eq!(
        actual.wheel_event_at(&actual_scene, &wheel_path, &wheel),
        EventResult::Reject
    );
    assert_eq!(
        expected.wheel_event_at(&expected_scene, &wheel_path, &wheel),
        EventResult::Reject
    );
    assert_eq!(actual.get("allowed"), Ok(false.into()));
    assert!(!expected.get_allowed());
    assert_eq!(
        actual.get("events"),
        Ok(Value::String("loss;pass-through;wheel;".into()))
    );
    assert_eq!(expected.get_events(), "loss;pass-through;wheel;");
    assert_eq!(actual.take_error(), None);
}

#[test]
fn scroll_visual_metrics_follow_mounted_thumbs_in_both_engines() {
    use xrack_layout::{Interaction, LayoutObservers, Size};
    use xrack_runtime::Length;
    let interpreted = interpret_list_fixture("ScrollVisualMetricsDemo");
    let mut generated = list_ui::ScrollVisualMetricsDemo::new();
    let mut generated_observers = LayoutObservers::default();
    let mut interpreted_observers = LayoutObservers::default();

    assert_eq!(generated.get_thumb_size(), 0.0);
    assert_eq!(interpreted.get("thumb-size"), Ok(0.0.into()));
    for (rtl, visible, offset, bar_position, bar_size, indicator_position) in [
        (false, true, -200.0, 0.15, 0.4, 0.175),
        (true, true, -200.0, 0.45, 0.4, 0.525),
        (true, true, -800.0, 0.0, 0.4, 0.525),
        (true, false, -800.0, 0.0, 0.0, 0.525),
        (false, true, 0.0, 0.0, 0.4, 0.175),
    ] {
        generated.set_rtl(rtl);
        generated.set_show_canvas(visible);
        generated.set_offset(Length(offset));
        interpreted.set("rtl", rtl.into()).unwrap();
        interpreted.set("show-canvas", visible.into()).unwrap();
        interpreted.set("offset", Length(offset).into()).unwrap();

        let interaction = Interaction::default();
        let size = Size::new(332.0, 180.0);
        let (scene, layout) = prepare_list(&generated, &interaction, size);
        generated_observers.sync(&scene, &layout);
        let (scene, layout) = prepare_list(&interpreted, &interaction, size);
        interpreted_observers.sync(&scene, &layout);

        for (name, aot, expected) in [
            (
                "thumb-position",
                generated.get_thumb_position(),
                bar_position,
            ),
            ("thumb-size", generated.get_thumb_size(), bar_size),
            (
                "indicator-position",
                generated.get_indicator_position(),
                indicator_position,
            ),
            ("indicator-size", generated.get_indicator_size(), 0.3),
        ] {
            assert!(
                (aot - expected).abs() < 0.0001,
                "{name}: {aot} != {expected}"
            );
            assert_eq!(interpreted.get(name), Ok(aot.into()));
        }
        assert_eq!(
            interpreted.get("logical-position"),
            Ok(generated.get_logical_position().into())
        );
        assert_eq!(
            interpreted.get("logical-size"),
            Ok(generated.get_logical_size().into())
        );
    }
    generated_observers.clear();
    interpreted_observers.clear();
    assert_eq!(generated.get_thumb_size(), 0.0);
    assert_eq!(generated.get_indicator_size(), 0.0);
    assert_eq!(interpreted.get("thumb-size"), Ok(0.0.into()));
    assert_eq!(interpreted.get("indicator-size"), Ok(0.0.into()));
}

#[test]
fn explicit_child_positioning_centers_nested_content_in_both_engines() {
    use xrack_layout::Size;
    use xrack_runtime::Length;
    let size = Size::new(380.0, 224.0);
    let mut aot = ui_driver::UiDriver::new(list_ui::ScrollFocusDemo::new(), FixedText, size);
    let mut interpreted =
        ui_driver::UiDriver::new(interpret_list_fixture("ScrollFocusDemo"), FixedText, size);
    aot.update(|ui| ui.set_reveal(false));
    interpreted.update(|ui| ui.set("reveal", false.into()).unwrap());
    aot.click("locate");
    interpreted.click("locate");
    for ((name, actual), expected) in [
        ("outer-x", aot.component().get_outer_x()),
        ("outer-y", aot.component().get_outer_y()),
        ("inner-x", aot.component().get_inner_x()),
        ("inner-y", aot.component().get_inner_y()),
    ]
    .into_iter()
    .zip([-115.0, -230.0, -60.0, -94.0])
    {
        assert_eq!(actual, Length(expected), "{name}");
        assert_eq!(
            interpreted.component().get(name),
            Ok(actual.into()),
            "{name}"
        );
    }
    assert_eq!(aot.focused(), Some("locate"));
    assert_eq!(interpreted.focused(), Some("locate"));
}

#[test]
fn native_item_factory_keeps_state_with_each_element_in_both_backends() {
    use layout_ui::NativeControlDemo;
    use std::{cell::Cell, rc::Rc};
    use xrack_layout::{ActivationKey, Size};
    use xrack_runtime::{
        CustomItem, CustomItemChange, CustomItemContext, CustomItemData, CustomItemEvent,
        CustomItemUpdate, EventResult, register_custom_item_factory,
    };

    struct Meter {
        active: bool,
        mounts: Rc<Cell<usize>>,
        unmounts: Rc<Cell<usize>>,
    }

    impl CustomItem for Meter {
        fn measure(&self, _: CustomItemData<'_>, _: [f32; 2]) -> [f32; 2] {
            [if self.active { 120.0 } else { 80.0 }, 40.0]
        }

        fn event_mut(
            &mut self,
            context: CustomItemContext<'_>,
            event: CustomItemEvent<'_>,
        ) -> EventResult {
            if matches!(event, CustomItemEvent::Activate) {
                self.active = true;
                context.request_update(CustomItemUpdate::Layout);
                EventResult::Accept
            } else {
                EventResult::Reject
            }
        }

        fn changed_mut(&mut self, _: CustomItemContext<'_>, change: CustomItemChange) {
            let count = match change {
                CustomItemChange::Mounted => &self.mounts,
                CustomItemChange::Unmounted => &self.unmounts,
                CustomItemChange::Placement { .. } => return,
            };
            count.set(count.get() + 1);
        }
    }

    let created = Rc::new(Cell::new(0));
    let mounts = Rc::new(Cell::new(0));
    let unmounts = Rc::new(Cell::new(0));
    let _registration = register_custom_item_factory("level-meter", {
        let (created, mounts, unmounts) = (created.clone(), mounts.clone(), unmounts.clone());
        move || {
            created.set(created.get() + 1);
            Meter {
                active: false,
                mounts: mounts.clone(),
                unmounts: unmounts.clone(),
            }
        }
    })
    .unwrap();
    let source = include_str!("../../../../examples/layout/layout.xr");
    let module = xrack_compiler::prepare_preview(source, "layout.xr", Default::default()).unwrap();
    let instance = Program::from_module(&module.module)
        .unwrap()
        .create("NativeControlDemo")
        .unwrap();
    let size = Size::new(280.0, 170.0);
    let mut interpreted = ui_driver::UiDriver::headless(instance, size);
    let mut aot = ui_driver::UiDriver::headless(NativeControlDemo::new(), size);
    let old_frame = aot.prepared_frame().clone();
    let initial = aot.bounds("meter").width;
    assert_eq!(interpreted.bounds("meter").width, initial);
    assert_eq!((created.get(), mounts.get()), (2, 2));
    assert!(!Rc::ptr_eq(
        &aot.node("meter").custom_item().unwrap(),
        &interpreted.node("meter").custom_item().unwrap(),
    ));

    aot.click("meter");
    aot.update(|ui| ui.set_meter_data("next frame".into()));
    assert!(aot.bounds("meter").width > initial);
    assert_eq!(interpreted.bounds("meter").width, initial);
    assert!(Rc::ptr_eq(
        &old_frame
            .scene()
            .find("meter")
            .unwrap()
            .custom_item()
            .unwrap(),
        &aot.node("meter").custom_item().unwrap(),
    ));

    interpreted.click("meter");
    assert!(interpreted.activate(ActivationKey::Enter));
    assert_eq!(interpreted.bounds("meter").width, aot.bounds("meter").width);
    assert_eq!((created.get(), mounts.get()), (2, 2));

    drop(aot);
    assert_eq!(unmounts.get(), 1);
    assert!(
        old_frame
            .scene()
            .find("meter")
            .unwrap()
            .custom_item()
            .is_none()
    );
    drop(interpreted);
    assert_eq!(unmounts.get(), 2);
}

#[test]
fn async_search_status_rebuilds_only_when_its_loading_dependency_changes() {
    let module = xrack_compiler::compile(
        include_str!("../../../../examples/async_demo/async.xr"),
        "async.xr",
    )
    .unwrap();
    let interpreted = xrack_interpreter::load_mlir(&module.mlir)
        .unwrap()
        .create("AsyncDemo")
        .unwrap();
    let mut generated = async_ui::AsyncDemo::new();
    let status = |scene: &Node| scene.at_path(&[0, 2]).unwrap().clone();
    let mut previous = None::<[Node; 2]>;
    for (query, loading, reuse) in [
        ("one", false, false),
        ("two", false, true),
        ("two", true, false),
        ("three", true, true),
        ("three", false, false),
    ] {
        generated.set_query(query.into());
        generated.set_loading(loading);
        interpreted
            .set("query", Value::String(query.into()))
            .unwrap();
        interpreted.set("loading", Value::Bool(loading)).unwrap();
        let current = [
            status(&generated.render_shared()),
            status(&interpreted.try_render().unwrap()),
        ];
        assert_same_scene(&current[0], &current[1]);
        for (i, branch) in current.iter().enumerate() {
            assert_eq!(branch.children[0].boolean("running", false), loading);
            if let Some(last) = &previous {
                assert_eq!(
                    branch.shares_storage_with(&last[i]),
                    reuse,
                    "{query}, {loading}, backend {i}"
                );
            }
        }
        previous = Some(current);
    }
}
