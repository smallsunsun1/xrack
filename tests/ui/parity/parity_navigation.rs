use super::*;
use navigation_ui::NavigationDemo;
use parity_support::ParityHarness;

fn navigation_pair() -> ParityHarness<NavigationDemo> {
    ParityHarness::new(
        NavigationDemo::new(),
        include_str!("../../../examples/navigation/navigation.xr"),
        "navigation.xr",
        "NavigationDemo",
        xrack_testing::Size {
            width: 632.,
            height: 598.,
        },
    )
}

#[test]
fn slider_navigation_commits_before_release_in_both_backends() {
    use controls_ui::ControlsDemo;
    let mut ui = ParityHarness::new(
        ControlsDemo::new(),
        include_str!("../../../examples/controls/controls.xr"),
        "controls.xr",
        "ControlsDemo",
        xrack_testing::Size::new(540., 652.),
    );
    ui.aot.tab();
    ui.interpreter.tab();
    assert_eq!(ui.aot.focused(), Some("volume-slider"));
    assert!(ui.navigate(xrack_layout::NavigationKey::Right));
    ui.assert_property("volume", ControlsDemo::get_volume, 30.);
    ui.assert_property("last-release", ControlsDemo::get_last_release, 30.);
    ui.assert_event_count("changes", ControlsDemo::get_changes, 1);
    ui.assert_event_count("releases", ControlsDemo::get_releases, 1);
}

#[test]
fn page_indicator_selection_uses_live_count_and_interactive_flag() {
    use xrack_runtime::ControlAction::Select;
    let mut ui = navigation_pair();
    let target = ui.capture("page-indicator");
    ui.set("swipe-interactive", false, |c| {
        c.set_swipe_interactive(false)
    });
    assert!(!ui.control(&target, Select(2)));
    ui.set("swipe-interactive", true, |c| c.set_swipe_interactive(true));
    ui.set("indicator-count", 2_i64, |c| c.set_indicator_count(2));
    assert!(!ui.control(&target, Select(2)));
    assert!(ui.control(&target, Select(1)));
    assert!(!ui.control(&target, Select(1)));
    ui.assert_property("swipe-page", NavigationDemo::get_swipe_page, 1);
    ui.assert_event_count(
        "indicator-changes",
        NavigationDemo::get_indicator_changes,
        1,
    );
}

#[test]
fn page_indicator_navigation_shares_the_host_router() {
    use xrack_layout::NavigationKey;
    let mut ui = navigation_pair();
    ui.assert_local_drawing("page-indicator", |paint| {
        let count: usize = paint
            .drawings()
            .iter()
            .map(|drawing| {
                let xrack_runtime::CustomItemDrawing::Circles { circles, .. } = drawing else {
                    panic!("expected page markers")
                };
                circles.len()
            })
            .sum();
        assert_eq!(count, 3);
    });
    ui.click("page-indicator");
    ui.assert_property("swipe-page", NavigationDemo::get_swipe_page, 1);
    assert!(ui.navigate(NavigationKey::End));
    assert!(!ui.navigate(NavigationKey::End));
    ui.assert_property("swipe-page", NavigationDemo::get_swipe_page, 2);
    assert!(ui.navigate(NavigationKey::Home));
    ui.assert_property("swipe-page", NavigationDemo::get_swipe_page, 0);
    ui.assert_event_count(
        "indicator-changes",
        NavigationDemo::get_indicator_changes,
        3,
    );
}

#[test]
fn navigation_pages_are_lazy_and_preserve_nested_component_state() {
    use navigation_ui::NavigationDemo;
    use xrack_runtime::ControlAction;

    let mut actual = interpret_navigation_fixture("NavigationDemo");
    let mut expected = NavigationDemo::new();
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.get("settings-active"), Ok(false.into()));
    assert!(!expected.get_settings_active());
    actual.set("page", 1_i64.into()).unwrap();
    expected.set_page(1);
    assert_eq!(actual.get("settings-active"), Ok(true.into()));
    assert!(expected.get_settings_active());
    actual.set("page", 2_i64.into()).unwrap();
    expected.set_page(2);
    assert_eq!(actual.get("settings-active"), Ok(false.into()));
    assert!(!expected.get_settings_active());
    actual.set("page", 0_i64.into()).unwrap();
    expected.set_page(0);
    let tabs = [3, 0];
    let counter = [3, 0, 0, 0, 1];
    let swipe = [7, 0];
    for ui in [&mut actual as &mut dyn Component, &mut expected] {
        assert!(ui.dispatch_at(&ui.render(), &counter, "clicked"));
        assert!(ui.control_at(&ui.render(), &tabs, ControlAction::Select(1)));
        assert!(!ui.control_at(&ui.render(), &tabs, ControlAction::Select(2)));
        assert!(ui.render().at_path(&[3, 0, 0]).unwrap().children.is_empty());
        assert!(ui.control_at(&ui.render(), &tabs, ControlAction::Select(0)));
        let scene = ui.render();
        assert_eq!(
            scene.at_path(&[3, 0, 0, 0, 0]).unwrap().text("text"),
            Some("Page count:1")
        );
        assert!(ui.control_at(&scene, &swipe, ControlAction::Select(1)));
        assert!(ui.render().at_path(&[7, 0, 0]).unwrap().children.is_empty());
    }
    actual.set("show-middle", false.into()).unwrap();
    expected.set_show_middle(false);
    assert_eq!(actual.get("first-swipe-active"), Ok(true.into()));
    assert!(expected.get_first_swipe_active());
    assert_eq!(actual.get("middle-swipe-active"), Ok(false.into()));
    assert!(!expected.get_middle_swipe_active());
    actual.set("show-middle", true.into()).unwrap();
    expected.set_show_middle(true);
    assert_eq!(actual.get("middle-swipe-active"), Ok(true.into()));
    assert!(expected.get_middle_swipe_active());
    actual.set("show-middle", false.into()).unwrap();
    expected.set_show_middle(false);
    assert_same_scene(&actual.render(), &expected.render());
    let scene = actual.render();
    assert_eq!(
        xrack_runtime::group_index(scene.at_path(&swipe).unwrap()),
        Some(0)
    );
    assert!(actual.control_at(&scene, &[7, 1], ControlAction::Select(2)));
    assert!(expected.control_at(&expected.render(), &[7, 1], ControlAction::Select(2)));
    assert_eq!(actual.get("swipe-page").unwrap(), Value::Int(2));
    assert_eq!(actual.get("indicator-changes").unwrap(), Value::Int(1));
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn swipe_view_mounts_the_available_page_after_applying_states() {
    use std::{cell::RefCell, rc::Rc};
    use xrack_layout::{Size, layout};
    use xrack_runtime::{ControlAction, group_index};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("StatefulSwipeParity")
        .unwrap();
    let mut generated = expressions_ui::StatefulSwipeParity::new();
    let actual_calls = Rc::new(RefCell::new(Vec::new()));
    let expected_calls = Rc::new(RefCell::new(Vec::new()));
    interpreted
        .on("page-body", {
            let calls = actual_calls.clone();
            Rc::new(move |args| {
                let [Value::Int(page)] = args else {
                    unreachable!()
                };
                calls.borrow_mut().push(*page);
                Ok(Some(Value::String(page.to_string())))
            })
        })
        .unwrap();
    generated.on_page_body({
        let calls = expected_calls.clone();
        move |page| {
            calls.borrow_mut().push(page);
            page.to_string()
        }
    });

    interpreted
        .on("page-flag", {
            let calls = actual_calls.clone();
            Rc::new(move |args| {
                calls.borrow_mut().push(-1);
                Ok(Some(args[0].clone()))
            })
        })
        .unwrap();
    generated.on_page_flag({
        let calls = expected_calls.clone();
        move |active| {
            calls.borrow_mut().push(-1);
            active
        }
    });

    for (hide, disable, active, label, calls) in [
        (false, false, Some(0), Some("0"), &[-1, 0][..]),
        (true, false, Some(1), Some("2"), &[-1, 2][..]),
        (true, true, None, None, &[][..]),
    ] {
        interpreted.set("hide-first", hide.into()).unwrap();
        generated.set_hide_first(hide);
        interpreted.set("disable-second", disable.into()).unwrap();
        generated.set_disable_second(disable);

        let actual = interpreted.try_render().unwrap();
        let expected = generated.render();
        for scene in [&*actual, &expected] {
            assert_eq!(group_index(scene.find("pages").unwrap()), active);
            let laid_out = layout(scene, Size::new(320.0, 200.0), &mut FixedText);
            for index in 0..2 {
                assert_eq!(
                    laid_out.at_path(&[0, index]).unwrap().visible,
                    active == Some(index)
                );
            }
        }
        let mounted = |scene: &Node| {
            scene
                .find("pages")
                .unwrap()
                .children
                .iter()
                .map(|page| {
                    page.children
                        .first()
                        .and_then(|child| child.text("text"))
                        .map(str::to_owned)
                })
                .collect::<Vec<_>>()
        };
        let mut expected_labels = vec![None; 2];
        if let Some(index) = active {
            expected_labels[index] = label.map(str::to_owned);
        }
        assert_eq!(
            [mounted(&actual), mounted(&expected)],
            [expected_labels.clone(), expected_labels]
        );
        assert_same_scene(&actual, &expected);
        assert_eq!(actual_calls.take(), calls);
        assert_eq!(expected_calls.take(), calls);
    }
    assert_eq!(interpreted.get("selection"), Ok(0_i64.into()));
    assert_eq!(generated.get_selection(), 0);
    assert_eq!(interpreted.get("changes"), Ok(0_i64.into()));
    assert_eq!(generated.get_changes(), 0);

    interpreted.set("hide-first", false.into()).unwrap();
    generated.set_hide_first(false);
    interpreted.set("disable-second", false.into()).unwrap();
    generated.set_disable_second(false);
    for ui in [&mut interpreted as &mut dyn Component, &mut generated] {
        assert!(ui.control_at(&ui.render(), &[0], ControlAction::Select(1)));
    }
    let actual = interpreted.try_render().unwrap();
    let expected = generated.render();
    assert_same_scene(&actual, &expected);
    assert_eq!(actual.find("detail").unwrap().text("text"), Some("1"));
    assert_eq!(interpreted.get("changes"), Ok(1_i64.into()));
    assert_eq!(generated.get_changes(), 1);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn tab_bar_repeats_options_and_shares_selection_with_swipe_view() {
    use navigation_ui::TabBarDemo;
    use xrack_runtime::ControlAction;

    let mut actual = interpret_navigation_fixture("TabBarDemo");
    let mut expected = TabBarDemo::new();
    actual.set("page", 2_i64.into()).unwrap();
    expected.set_page(2);
    assert_eq!(actual.get("overview-selected"), Ok(true.into()));
    assert!(expected.get_overview_selected());
    actual.set("page", 0_i64.into()).unwrap();
    expected.set_page(0);
    assert_same_scene(&actual.render(), &expected.render());
    for ui in [&mut actual as &mut dyn Component, &mut expected] {
        assert!(!ui.control_at(&ui.render(), &[1], ControlAction::Select(1)));
        assert!(!ui.control_at(&ui.render(), &[1], ControlAction::Select(2)));
        assert!(ui.control_at(&ui.render(), &[1], ControlAction::Select(5)));
        let scene = ui.render();
        let workspace = scene.at_path(&[2]).unwrap();
        assert_eq!(xrack_runtime::group_index(workspace), Some(5));
        assert!(
            workspace.children[..5]
                .iter()
                .all(|page| page.children.is_empty())
        );
        assert_eq!(scene.at_path(&[4]).unwrap().children.len(), 3);
        assert!(ui.control_at(&scene, &[4], ControlAction::Select(2)));
    }
    actual
        .set("filters", Value::StringList(vec!["唯一".into()]))
        .unwrap();
    expected.set_filters(vec!["唯一".into()]);
    assert_eq!(actual.get("filter").unwrap(), Value::Int(2));
    assert_eq!(
        xrack_runtime::group_index(actual.render().at_path(&[4]).unwrap()),
        Some(0)
    );
    assert_same_scene(&actual.render(), &expected.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn navigation_selection_checks_live_option_and_current_selection() {
    use expressions_ui::NavigationSelectionParity;
    use std::rc::Rc;
    use xrack_runtime::ControlAction::Select;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("NavigationSelectionParity")
        .unwrap();
    let mut expected = NavigationSelectionParity::new();
    let scene = actual.render_shared();
    let generated = expected.render_shared();
    actual.set("allowed", false.into()).unwrap();
    expected.set_allowed(false);
    actual.set("shown", false.into()).unwrap();
    expected.set_shown(false);
    for path in [[0], [1], [2]] {
        assert!(!actual.control_at(&scene, &path, Select(1)), "{path:?}");
        assert!(
            !expected.control_at(&generated, &path, Select(1)),
            "{path:?}"
        );
    }
    actual.set("allowed", true.into()).unwrap();
    expected.set_allowed(true);
    actual.set("shown", true.into()).unwrap();
    expected.set_shown(true);
    actual
        .on(
            "label",
            Rc::new(|_| Ok(Some(Value::String("replacement".into())))),
        )
        .unwrap();
    expected.on_label(|| "replacement".into());
    assert!(!actual.control_at(&scene, &[0], Select(1)));
    assert!(!expected.control_at(&generated, &[0], Select(1)));
    assert!(
        actual
            .get("events")
            .is_ok_and(|events| events == Value::String(String::new()))
    );
    assert!(expected.get_events().is_empty());

    let scene = actual.render_shared();
    let generated = expected.render_shared();
    for path in [[0], [1], [2]] {
        assert!(actual.control_at(&scene, &path, Select(1)), "{path:?}");
        assert!(
            expected.control_at(&generated, &path, Select(1)),
            "{path:?}"
        );
        assert!(!actual.control_at(&scene, &path, Select(1)), "{path:?}");
        assert!(
            !expected.control_at(&generated, &path, Select(1)),
            "{path:?}"
        );
    }
    assert_eq!(
        actual.get("events"),
        Ok(Value::String("replacement;tab;bar;".into()))
    );
    assert_eq!(expected.get_events(), "replacement;tab;bar;");
    let scene = actual.render_shared();
    let generated = expected.render_shared();
    actual.set("tab", 0_i64.into()).unwrap();
    expected.set_tab(0);
    assert!(actual.control_at(&scene, &[1], Select(1)));
    assert!(expected.control_at(&generated, &[1], Select(1)));
    assert_eq!(
        actual.get("events"),
        Ok(Value::String("replacement;tab;bar;tab;".into()))
    );
    assert_eq!(expected.get_events(), "replacement;tab;bar;tab;");
    assert_eq!(actual.take_error(), None);
}

#[test]
fn repeated_navigation_groups_reject_stale_option_models() {
    use navigation_ui::{NavigationDemo, TabBarDemo};
    use xrack_runtime::ControlAction::Select;

    let mut radio = interpret_navigation_fixture("NavigationDemo");
    let mut compiled_radio = NavigationDemo::new();
    let radio_path = [2, 0];
    let radio_scene = radio.render();
    let compiled_radio_scene = compiled_radio.render();
    let rows = radio.string_model("profiles").unwrap();
    let compiled_rows = compiled_radio.model_profiles();
    let label = "Updated";
    for model in [&rows, &compiled_rows] {
        let key = model.row_key(1).unwrap();
        assert!(model.set_row(1, label.into()));
        assert_eq!(model.row_key(1), Some(key));
    }

    let mut tabs = interpret_navigation_fixture("TabBarDemo");
    let mut compiled_tabs = TabBarDemo::new();
    let tab_path = [4];
    let tab_scene = tabs.render();
    let compiled_tab_scene = compiled_tabs.render();
    let filters = tabs.string_model("filters").unwrap().snapshot();
    tabs.set("filters", Value::StringList(filters.clone()))
        .unwrap();
    compiled_tabs.set_filters(filters);

    assert_eq!(
        [
            radio.control_at(&radio_scene, &radio_path, Select(1)),
            compiled_radio.control_at(&compiled_radio_scene, &radio_path, Select(1)),
            tabs.control_at(&tab_scene, &tab_path, Select(1)),
            compiled_tabs.control_at(&compiled_tab_scene, &tab_path, Select(1)),
        ],
        [false; 4],
    );
    assert_eq!(radio.get("profile"), Ok(0_i64.into()));
    assert_eq!(compiled_radio.get_profile(), 0);
    assert_eq!(
        radio.get("profile-label"),
        Ok(Value::String("Balanced".into()))
    );
    assert_eq!(compiled_radio.get_profile_label(), "Balanced");
    assert_eq!(tabs.get("filter"), Ok(0_i64.into()));
    assert_eq!(compiled_tabs.get_filter(), 0);

    let tab_scene = tabs.render();
    let compiled_tab_scene = compiled_tabs.render();
    assert!(
        tabs.string_model("filters")
            .unwrap()
            .insert(0, "新选项".into())
    );
    assert!(compiled_tabs.model_filters().insert(0, "新选项".into()));
    assert!(!tabs.control_at(&tab_scene, &tab_path, Select(1)));
    assert!(!compiled_tabs.control_at(&compiled_tab_scene, &tab_path, Select(1)));

    for ui in [&mut radio as &mut dyn Component, &mut compiled_radio] {
        assert!(ui.control_at(&ui.render(), &radio_path, Select(1)));
    }
    for ui in [&mut tabs as &mut dyn Component, &mut compiled_tabs] {
        assert!(ui.control_at(&ui.render(), &tab_path, Select(1)));
    }
    assert_eq!(radio.get("profile-label"), Ok(Value::String(label.into())));
    assert_eq!(compiled_radio.get_profile_label(), label);
    assert_eq!(tabs.get("filter"), Ok(1_i64.into()));
    assert_eq!(compiled_tabs.get_filter(), 1);
    assert_eq!(radio.take_error(), None);
    assert_eq!(tabs.take_error(), None);
}

#[test]
fn repeated_navigation_options_stop_rendering_after_model_replacement() {
    use expressions_ui::NavigationOptionsSourceParity;
    use std::{cell::RefCell, rc::Rc};
    use xrack_runtime::ControlAction::Select;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = xrack_interpreter::load_mlir(&preview.module.to_mlir())
        .unwrap()
        .create("NavigationOptionsSourceParity")
        .unwrap();
    let mut compiled = NavigationOptionsSourceParity::new();
    let reads = Rc::new(RefCell::new(Vec::new()));
    let replacement = || vec!["fresh".into(), "choose".into()];
    interpreted
        .on("option-label", {
            let owner = interpreted.as_weak();
            let reads = reads.clone();
            Rc::new(move |args| {
                let [Value::Bool(radio), Value::String(label)] = args else {
                    unreachable!()
                };
                reads.borrow_mut().push((*radio, label.clone()));
                if label == "old" {
                    let property = if *radio { "radio-labels" } else { "tab-labels" };
                    owner
                        .upgrade()
                        .unwrap()
                        .set(property, Value::StringList(replacement()))
                        .unwrap();
                }
                Ok(Some(label.clone().into()))
            })
        })
        .unwrap();
    compiled.on_option_label({
        let owner = compiled.as_weak();
        let reads = reads.clone();
        move |radio, label| {
            reads.borrow_mut().push((radio, label.clone()));
            if label == "old" {
                let mut ui = owner.upgrade().unwrap();
                if radio {
                    ui.set_radio_labels(replacement());
                } else {
                    ui.set_tab_labels(replacement());
                }
            }
            label
        }
    });
    for ui in [&mut interpreted as &mut dyn Component, &mut compiled] {
        let cancelled = ui.render_shared();
        assert_eq!(cancelled.children.len(), 2);
        assert_eq!(
            reads.take(),
            [(true, "old".to_owned()), (false, "old".to_owned())]
        );
        assert!(ui.scene_dirty());
        for index in 0..2 {
            assert!(cancelled.children[index].children.is_empty());
            assert!(!ui.control_at(&cancelled, &[index], Select(1)));
        }
        let recovered = ui.render_shared();
        assert_eq!(
            reads.take(),
            [
                (true, "fresh".to_owned()),
                (true, "choose".to_owned()),
                (false, "fresh".to_owned()),
                (false, "choose".to_owned()),
            ]
        );
        for index in 0..2 {
            let options = &recovered.children[index].children;
            assert!(
                options
                    .iter()
                    .map(|item| item.text("text").unwrap())
                    .eq(["fresh", "choose"])
            );
            assert!(ui.control_at(&recovered, &[index], Select(1)));
        }
        reads.borrow_mut().clear();
    }
    assert_eq!(interpreted.get("profile"), Ok(1_i64.into()));
    assert_eq!(compiled.get_profile(), 1);
    assert_eq!(interpreted.get("tab-index"), Ok(1_i64.into()));
    assert_eq!(compiled.get_tab_index(), 1);
    assert_eq!(
        interpreted.get("events"),
        Ok("choose;tab:1;".to_owned().into())
    );
    assert_eq!(compiled.get_events(), "choose;tab:1;");
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn repeated_tab_options_use_one_model_per_render_and_input() {
    use expressions_ui::NavigationSelectionParity;
    use std::{cell::RefCell, rc::Rc};
    use xrack_runtime::ControlAction::Select;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("NavigationSelectionParity")
        .unwrap();
    let mut generated = NavigationSelectionParity::new();
    let reads = Rc::new(RefCell::new(Vec::new()));
    interpreted
        .on("use-labels", {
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
    generated.on_use_labels({
        let owner = generated.as_weak();
        let reads = reads.clone();
        move |revision| {
            reads.borrow_mut().push(revision);
            owner.upgrade().unwrap().set_revision(revision + 1);
            revision == 0
        }
    });
    let a = interpreted.render();
    assert_eq!(reads.take(), [0], "interpreter render");
    let b = generated.render();
    assert_eq!(reads.take(), [0], "generated render");
    for scene in [&a, &b] {
        assert_eq!(scene.at_path(&[2, 1]).unwrap().text("text"), Some("B"));
    }
    interpreted.set("revision", 0_i64.into()).unwrap();
    generated.set_revision(0);
    assert!(!interpreted.control_at(&a, &[2], Select(1)));
    assert_eq!(reads.take(), [0], "interpreter input");
    assert!(!generated.control_at(&b, &[2], Select(1)));
    assert_eq!(reads.take(), [0], "generated input");
    interpreted
        .on("use-labels", Rc::new(|_| Ok(Some(true.into()))))
        .unwrap();
    generated.on_use_labels(|_| true);
    assert!(interpreted.control_at(&a, &[2], Select(1)));
    assert!(generated.control_at(&b, &[2], Select(1)));
    assert_eq!(interpreted.get("repeated"), Ok(1_i64.into()));
    assert_eq!(generated.get_repeated(), 1);
    assert_eq!(interpreted.take_error(), None);
}
