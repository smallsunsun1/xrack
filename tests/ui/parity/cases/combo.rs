use crate::*;

#[test]
fn combo_text_accepts_the_first_match_and_preserves_a_newer_draft() {
    use xrack_runtime::{ControlAction, text_input_value};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("ComboTextParity")
        .unwrap();
    let mut compiled = expressions_ui::ComboTextParity::new();
    let path = &[0];

    for ui in [&mut interpreted as &mut dyn Component, &mut compiled] {
        assert!(ui.control_at(&ui.render(), path, ControlAction::Select(1)));
        assert_eq!(
            ui.render().at_path(path).unwrap().int("current-index"),
            Some(1)
        );
        assert!(ui.control_at(&ui.render(), path, ControlAction::AcceptComboText));
    }
    assert_eq!(compiled.get_selection(), 0);
    assert_eq!(interpreted.get("selection"), Ok(0_i64.into()));
    assert_eq!(compiled.get_accepted(), "A");
    assert_eq!(interpreted.get("accepted"), Ok(Value::String("A".into())));

    for ui in [&mut interpreted as &mut dyn Component, &mut compiled] {
        assert!(ui.edit_at(&ui.render(), path, "submitted".into()));
        let snapshot = ui.render();
        assert!(ui.edit_at(&snapshot, path, "new draft".into()));
        assert!(!ui.edit_at(&snapshot, path, "stale edit".into()));
        assert!(!ui.control_at(&snapshot, path, ControlAction::AcceptComboText));
        assert_eq!(
            text_input_value(ui.render().at_path(path).unwrap()),
            "new draft"
        );
        assert!(ui.control_at(&ui.render(), path, ControlAction::AcceptComboText));
    }
    assert_eq!(compiled.get_selection(), -1);
    assert_eq!(interpreted.get("selection"), Ok((-1_i64).into()));
    assert_eq!(compiled.get_accepted(), "new draft");
    assert_eq!(
        interpreted.get("accepted"),
        Ok(Value::String("new draft".into()))
    );
    assert_eq!(compiled.get_selections(), 1);
    assert_eq!(interpreted.get("selections"), Ok(1_i64.into()));
    assert_same_scene(&interpreted.render(), &compiled.render());
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn combo_acceptance_resolves_inserted_rows_after_the_callback_in_both_backends() {
    use selection_ui::ComboAppendDemo;
    use xrack_runtime::{ControlAction, combo_index, combo_text, text_input_value};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/selection/selection.xr"),
        "examples/selection/selection.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();

    for (text, pin, rewrite, replace, before, after, expected_draft) in [
        ("新标签", false, false, false, -1, 2, "新标签"),
        ("新标签", false, false, true, -1, 1, "新标签"),
        ("新标签", true, false, false, -1, 0, "新标签"),
        ("新标签", false, true, false, -1, -1, "Pending"),
        ("Priority", false, false, false, 1, 1, "Priority"),
    ] {
        let mut actual = program.create("ComboAppendDemo").unwrap();
        let mut aot = ComboAppendDemo::new();
        actual.set("pin-choice", pin.into()).unwrap();
        actual.set("rewrite-draft", rewrite.into()).unwrap();
        actual.set("replace-model", replace.into()).unwrap();
        aot.set_pin_choice(pin);
        aot.set_rewrite_draft(rewrite);
        aot.set_replace_model(replace);
        for ui in [&mut actual as &mut dyn Component, &mut aot] {
            assert!(ui.edit_at(&ui.render_shared(), &[1], text.into()));
            assert!(ui.control_at(&ui.render_shared(), &[1], ControlAction::AcceptComboText));
            let scene = ui.render_shared();
            let node = scene.find("labels-box").unwrap();
            assert_eq!(combo_index(node), usize::try_from(after).ok());
            assert_eq!(text_input_value(node), expected_draft);
            if !pin && !rewrite {
                assert_eq!(combo_text(node), text);
            }
        }
        assert_eq!(aot.get_label_before(), before);
        assert_eq!(actual.get("label-before"), Ok(before.into()));
        assert_eq!(aot.get_label_after(), after);
        assert_eq!(actual.get("label-after"), Ok(after.into()));
        assert_eq!(actual.take_error(), None);
    }

    for (enabled, expected_key, expected_index, label) in
        [(true, 91_i64, 3, "新设备"), (false, 1_i64, 0, "Device A")]
    {
        let mut actual = program.create("ComboAppendDemo").unwrap();
        let mut aot = ComboAppendDemo::new();
        actual.set("enable-new-record", enabled.into()).unwrap();
        aot.set_enable_new_record(enabled);
        for ui in [&mut actual as &mut dyn Component, &mut aot] {
            assert!(ui.edit_at(&ui.render_shared(), &[4], "新设备".into()));
            assert!(ui.control_at(&ui.render_shared(), &[4], ControlAction::AcceptComboText));
            let scene = ui.render_shared();
            let node = scene.find("entries-box").unwrap();
            assert_eq!(combo_index(node), Some(expected_index));
            assert_eq!(combo_text(node), label);
            assert_eq!(text_input_value(node), "新设备");
        }
        assert_eq!(aot.get_entry_before(), 1);
        assert_eq!(actual.get("entry-before"), Ok(1_i64.into()));
        assert_eq!(aot.get_entry_after(), expected_key);
        assert_eq!(actual.get("entry-after"), Ok(expected_key.into()));
        assert_eq!(aot.get_typed_selections(), 0);
        assert_eq!(actual.get("typed-selections"), Ok(0_i64.into()));
        assert_eq!(actual.take_error(), None);
    }
}

#[test]
fn editable_record_combo_finishes_after_its_commit_callbacks_in_both_backends() {
    use selection_ui::ComboLifecycleDemo;
    use std::time::Instant;
    use xrack_layout::{EditAction, EditSource, FocusObservers, Interaction, Size};
    use xrack_runtime::ControlAction::{AcceptComboText, Select};

    fn focus(
        ui: &mut impl Component,
        input: &mut Interaction,
        observers: &mut FocusObservers,
        path: &[usize],
    ) {
        let (scene, layout) = prepare_list(ui, input, Size::new(470.0, 288.0));
        let target = input.accessibility_target(&scene, &layout, path).unwrap();
        input.focus_target(&scene, &layout, target);
        for event in observers.sync(input, &scene, &layout, true) {
            event.apply(ui, &scene);
        }
    }

    fn edit(ui: &mut impl Component, input: &mut Interaction, text: &str) {
        let scene = ui.render_shared();
        assert!(input.edit_text(
            ui,
            &scene,
            EditAction::ReplaceAll(text),
            EditSource::Atomic,
            Instant::now(),
        ));
    }

    fn drive(ui: &mut impl Component) {
        let device = [1];
        let other = [2];
        let mode = [3];
        let mut input = Interaction::default();
        let mut observers = FocusObservers::default();

        focus(ui, &mut input, &mut observers, &device);
        edit(ui, &mut input, "CD456");
        assert_eq!(
            ui.render_shared().find("device").unwrap().text("edit-text"),
            Some("CD-456")
        );
        assert!(ui.control_at(&ui.render_shared(), &device, AcceptComboText));
        focus(ui, &mut input, &mut observers, &other);
        assert_eq!(
            ui.render_shared().find("totals").unwrap().text("text"),
            Some("Finish editing 1 times")
        );

        focus(ui, &mut input, &mut observers, &device);
        edit(ui, &mut input, "E");
        assert!(!ui.control_at(&ui.render_shared(), &device, AcceptComboText));
        focus(ui, &mut input, &mut observers, &other);
        assert_eq!(
            ui.render_shared().find("result").unwrap().text("text"),
            Some("Incomplete E")
        );

        focus(ui, &mut input, &mut observers, &device);
        edit(ui, &mut input, "AB123");
        assert!(ui.control_at(&ui.render_shared(), &device, Select(2)));
        focus(ui, &mut input, &mut observers, &other);
        assert_eq!(
            ui.render_shared().find("result").unwrap().text("text"),
            Some("Incomplete Stock archive")
        );

        focus(ui, &mut input, &mut observers, &device);
        edit(ui, &mut input, "XY987");
        assert!(ui.dispatch_at(&ui.render_shared(), &mode, "clicked"));
        focus(ui, &mut input, &mut observers, &device);
        assert!(ui.dispatch_at(&ui.render_shared(), &mode, "clicked"));
        focus(ui, &mut input, &mut observers, &other);
        assert_eq!(
            ui.render_shared().find("totals").unwrap().text("text"),
            Some("Finish editing 3 times")
        );
    }

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/selection/selection.xr"),
        "examples/selection/selection.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ComboLifecycleDemo")
        .unwrap();
    let mut aot = ComboLifecycleDemo::new();
    drive(&mut actual);
    drive(&mut aot);
    let trace = "value 22;accept CD-456;finish CD-456 valid;finish E draft;selected Stock archive;value 33;finish Stock archive draft;";
    assert_eq!(aot.get_trace(), trace);
    assert_eq!(actual.get("trace"), Ok(trace.to_owned().into()));
    assert_eq!(aot.get_selection(), 33);
    assert_eq!(actual.get("selection"), Ok(33_i64.into()));
    // A selection may still use the model snapshot after an app replaces the draft.
    // The earlier user edit must not finish using that programmatic replacement.
    assert!(actual.edit_at(&actual.render_shared(), &[1], "CD-456".into()));
    assert!(aot.edit_at(&aot.render_shared(), &[1], "CD-456".into()));
    let before_actual = actual.render_shared();
    let before_aot = aot.render_shared();
    actual.set("draft", "ZZ-123".to_owned().into()).unwrap();
    aot.set_draft("ZZ-123".into());
    assert!(actual.control_at(&before_actual, &[1], Select(0)));
    assert!(aot.control_at(&before_aot, &[1], Select(0)));
    assert_eq!(aot.get_finishes(), 3);
    assert_eq!(actual.get("finishes"), Ok(3_i64.into()));

    let actual_scene = actual.render_shared();
    let aot_scene = aot.render_shared();
    actual.set("pattern", "9999".to_owned().into()).unwrap();
    aot.set_pattern("9999".into());
    assert!(!actual.edit_at(&actual_scene, &[1], "CD-456".into()));
    assert!(!aot.edit_at(&aot_scene, &[1], "CD-456".into()));
    assert!(!aot.get_valid());
    assert_eq!(actual.get("valid"), Ok(false.into()));
    assert_eq!(actual.take_error(), None);
}

#[test]
fn combo_callbacks_observe_selection_and_explicit_edit_text_in_order() {
    use xrack_runtime::ControlAction::{AcceptComboText, Select};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ComboCommitParity")
        .unwrap();
    let mut generated = expressions_ui::ComboCommitParity::new();
    let path = [0];
    for ui in [&mut actual as &mut dyn Component, &mut generated] {
        assert!(ui.control_at(&ui.render_shared(), &path, Select(1)));
        assert!(ui.edit_at(&ui.render_shared(), &path, "A".into()));
        assert!(ui.control_at(&ui.render_shared(), &path, AcceptComboText));
        assert!(ui.edit_at(&ui.render_shared(), &path, "free".into()));
        assert!(ui.control_at(&ui.render_shared(), &path, AcceptComboText));
    }
    let events = "select:B:2:B;value:2:2:B;value:1:1:A;accept:A:1:A;accept:free:1:free;";
    assert_eq!(actual.get("events"), Ok(events.to_owned().into()));
    assert_eq!(generated.get_events(), events);
    assert_eq!(actual.get("current"), Ok(1_i64.into()));
    assert_eq!(generated.get_current(), 1);
    assert_same_scene(&actual.render(), &generated.render());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn record_combo_projects_the_selection_already_read_for_the_scene() {
    use expressions_ui::ComboRenderSampleParity;
    use std::rc::Rc;
    use xrack_runtime::{combo_index, combo_text};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("ComboRenderSampleParity")
        .unwrap();
    let mut generated = ComboRenderSampleParity::new();
    interpreted
        .on("sample-options", {
            let owner = interpreted.as_weak();
            Rc::new(move |_| {
                let owner = owner.upgrade().unwrap();
                owner.set("current", 2_i64.into()).unwrap();
                Ok(Some(owner.get("options").unwrap()))
            })
        })
        .unwrap();
    generated.on_sample_options({
        let owner = generated.as_weak();
        move || {
            let mut owner = owner.upgrade().unwrap();
            owner.set_current(2);
            owner.get_options()
        }
    });

    for (value, label) in [(1, "A"), (2, "B")] {
        let actual = interpreted.render_shared();
        let compiled = generated.render_shared();
        for scene in [&actual, &compiled] {
            let combo = scene.child_at(0).unwrap();
            assert_eq!(combo.int("current-value"), Some(value));
            assert_eq!(combo_index(combo), Some((value - 1) as usize));
            assert_eq!(combo_text(combo), label);
        }
    }
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn combo_rejects_an_outdated_linked_draft_and_accepts_the_current_text() {
    use xrack_runtime::ControlAction::AcceptComboText;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let path = [0];
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ComboCommitParity")
        .unwrap();
    let mut generated = expressions_ui::ComboCommitParity::new();
    actual.set("draft", "B".to_owned().into()).unwrap();
    generated.set_draft("B".into());
    let before = actual.render_shared();
    let compiled_before = generated.render_shared();
    actual.set("draft", "A".to_owned().into()).unwrap();
    generated.set_draft("A".into());
    assert!(!actual.edit_at(&before, &path, "outdated".into()));
    assert!(!generated.edit_at(&compiled_before, &path, "outdated".into()));
    assert!(!actual.control_at(&before, &path, AcceptComboText));
    assert!(!generated.control_at(&compiled_before, &path, AcceptComboText));
    assert_eq!(actual.get("events"), Ok(String::new().into()));
    assert!(generated.get_events().is_empty());
    for ui in [&mut actual as &mut dyn Component, &mut generated] {
        assert!(ui.control_at(&ui.render_shared(), &path, AcceptComboText));
    }
    assert_eq!(generated.get_events(), "value:1:1:A;accept:A:1:A;");
    assert_eq!(actual.get("events"), Ok(generated.get_events().into()));
    assert_eq!(actual.take_error(), None);
}

#[test]
fn combo_edit_and_submit_reject_an_outdated_selected_label() {
    use xrack_runtime::{
        ControlAction::{AcceptComboText, Select},
        text_input_value,
    };

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let path = [0];
    for change_model in [false, true] {
        let mut actual = program.create("ComboTextParity").unwrap();
        let mut generated = expressions_ui::ComboTextParity::new();
        let shown = actual.render_shared();
        let compiled = generated.render_shared();
        if change_model {
            let models = [
                actual.string_model("choices").unwrap(),
                generated.model_choices(),
            ];
            for model in models {
                assert!(model.set_row(0, "updated".into()));
            }
        } else {
            assert!(actual.control_at(&shown, &path, Select(2)));
            assert!(generated.control_at(&compiled, &path, Select(2)));
        }

        for (ui, scene) in [
            (&mut actual as &mut dyn Component, &*shown),
            (&mut generated, &*compiled),
        ] {
            assert!(!ui.edit_at(scene, &path, "outdated".into()));
            assert!(!ui.control_at(scene, &path, AcceptComboText));
        }
        assert_eq!(actual.get("accepted"), Ok(String::new().into()));
        assert!(generated.get_accepted().is_empty());
        let label = if change_model { "updated" } else { "B" };
        for ui in [&mut actual as &mut dyn Component, &mut generated] {
            let live = ui.render_shared();
            assert_eq!(text_input_value(live.at_path(&path).unwrap()), label);
            assert!(ui.edit_at(&live, &path, "fresh".into()));
            assert!(ui.control_at(&ui.render_shared(), &path, AcceptComboText));
        }
        assert_eq!(actual.get("accepted"), Ok("fresh".to_owned().into()));
        assert_eq!(generated.get_accepted(), "fresh");
        assert_eq!(actual.take_error(), None);
    }
}

#[test]
fn combo_actions_check_live_availability_and_editability() {
    use expressions_ui::ComboTextParity;
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::ControlAction::{AcceptComboText, Select};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ComboTextParity")
        .unwrap();
    let mut expected = ComboTextParity::new();
    let path = [0];
    assert!(actual.edit_at(&actual.render_shared(), &path, "B".into()));
    assert!(expected.edit_at(&expected.render_shared(), &path, "B".into()));
    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();

    actual.set("allowed", false.into()).unwrap();
    expected.set_allowed(false);
    for action in [Select(2), AcceptComboText] {
        assert!(!actual.control_at(&actual_scene, &path, action));
        assert!(!expected.control_at(&expected_scene, &path, action));
    }
    actual.set("allowed", true.into()).unwrap();
    expected.set_allowed(true);
    actual.set("can-edit", false.into()).unwrap();
    expected.set_can_edit(false);
    assert!(!actual.control_at(&actual_scene, &path, AcceptComboText));
    assert!(!expected.control_at(&expected_scene, &path, AcceptComboText));

    actual
        .on("allow-edit", {
            let owner = Cell::new(Some(actual.clone()));
            Rc::new(move |_| {
                if let Some(owner) = owner.take() {
                    owner.set("allowed", false.into()).unwrap();
                }
                Ok(Some(true.into()))
            })
        })
        .unwrap();
    expected.on_allow_edit({
        let owner = expected.as_weak();
        move || {
            owner.upgrade().unwrap().set_allowed(false);
            true
        }
    });
    assert!(!actual.control_at(&actual_scene, &path, AcceptComboText));
    assert!(!expected.control_at(&expected_scene, &path, AcceptComboText));
    assert_eq!(actual.get("allowed"), Ok(false.into()));
    assert!(!expected.get_allowed());
    assert_eq!(actual.get("selection"), Ok(0_i64.into()));
    assert_eq!(expected.get_selection(), 0);
    assert_eq!(actual.get("selections"), Ok(0_i64.into()));
    assert_eq!(expected.get_selections(), 0);
    assert_eq!(actual.get("accepted"), Ok(Value::String(String::new())));
    assert!(expected.get_accepted().is_empty());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn string_combo_rejects_input_from_a_changed_model_snapshot() {
    use expressions_ui::ComboTextParity;
    use xrack_runtime::ControlAction;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("ComboTextParity")
        .unwrap();
    let mut generated = ComboTextParity::new();
    let path = [0];
    assert!(actual.edit_at(&actual.render_shared(), &path, "B".into()));
    assert!(generated.edit_at(&generated.render_shared(), &path, "B".into()));
    let stale = actual.render_shared();
    let compiled_stale = generated.render_shared();
    assert!(
        actual
            .string_model("choices")
            .unwrap()
            .set_row(2, "C".into())
    );
    assert!(generated.model_choices().set_row(2, "C".into()));
    for (ui, scene) in [
        (&mut actual as &mut dyn Component, &*stale),
        (&mut generated, &*compiled_stale),
    ] {
        assert!(!ui.control_at(scene, &path, ControlAction::Select(2)));
        assert!(!ui.control_at(scene, &path, ControlAction::AcceptComboText));
        let current = ui.render_shared();
        assert!(ui.control_at(&current, &path, ControlAction::Select(2)));
        assert!(ui.control_at(&ui.render_shared(), &path, ControlAction::AcceptComboText));
    }
    assert_eq!(actual.get("selection"), Ok(2_i64.into()));
    assert_eq!(generated.get_selection(), 2);
    assert_eq!(actual.get("selections"), Ok(1_i64.into()));
    assert_eq!(generated.get_selections(), 1);
    assert_eq!(actual.get("accepted"), Ok(Value::String("C".into())));
    assert_eq!(generated.get_accepted(), "C");

    let stale = actual.render_shared();
    let compiled_stale = generated.render_shared();
    let choices = generated.get_choices();
    actual
        .set("choices", Value::StringList(choices.clone()))
        .unwrap();
    generated.set_choices(choices);
    assert!(!actual.control_at(&stale, &path, ControlAction::Select(1)));
    assert!(!generated.control_at(&compiled_stale, &path, ControlAction::Select(1)));
    assert_same_scene(&actual.render_shared(), &generated.render_shared());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn combo_surface_uses_real_editors_and_restores_focus_in_both_backends() {
    fn exercise<C: Component>(component: C) {
        let mut ui =
            ui_driver::UiDriver::headless(component, xrack_layout::Size::new(420.0, 300.0));
        assert!(ui.scene().find("search").is_none());
        ui.click("picker");
        assert_eq!(ui.focused(), Some("search"));
        assert!(ui.bounds("search").y >= ui.bounds("picker").y + ui.bounds("picker").height);
        let original = ui.layout_at(&[0, 0]).unwrap().bounds.height;
        ui.fill_focused("does not exist");
        assert!(ui.node("no-results").is_visible());
        assert!(!ui.node("engineering").is_visible());
        ui.fill_focused("  EnG  ");
        assert!(!ui.node("no-results").is_visible());
        assert!(ui.layout_at(&[0, 0]).unwrap().bounds.height < original);
        let previous = ui.scene().clone();
        let editor = ui.path("search");
        assert!(!ui.scene().find("design").unwrap().is_visible());
        ui.click("engineering");
        assert!(ui.scene().find("search").is_none());
        assert_eq!(ui.focused(), Some("picker"));
        assert_eq!(
            xrack_runtime::combo_index(ui.scene().find("picker").unwrap()),
            Some(1)
        );
        ui.click("reset");
        assert_eq!(ui.focused(), Some("search"));
        ui.update(|component| {
            assert!(!component.edit_at(&previous, &editor, "stale".into()));
            assert!(!component.control_at(
                &previous,
                &editor[..editor.len() - 1],
                xrack_runtime::ControlAction::Popup(false)
            ));
        });
        assert!(ui.scene().find("design").unwrap().is_visible());
        ui.escape();
        assert_eq!(ui.focused(), Some("picker"));
        assert!(ui.scene().find("search").is_none());
        ui.click("picker");
        assert_eq!(ui.focused(), Some("search"));
        ui.escape();
        assert_eq!(
            xrack_runtime::combo_index(ui.scene().find("picker").unwrap()),
            Some(1)
        );
    }
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/selection/selection.xr"),
        "selection.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    exercise(selection_ui::SearchableComboDemo::new());
    exercise(program.create("SearchableComboDemo").unwrap());
}

#[test]
fn programmatic_combo_popup_and_highlight_share_the_live_keyboard_state() {
    use xrack_layout::{ChoiceKey, Interaction, Size};
    use xrack_runtime::FocusRequests;

    fn exercise<C: Component>(mut ui: C) {
        let requests = FocusRequests::default();
        let _scope = requests.enter();
        let mut input = Interaction::default();
        let viewport = Size::new(440.0, 282.0);
        let prepare = |ui: &C, input: &mut Interaction| {
            let (scene, layout) = prepare_list(ui, input, viewport);
            input.reconcile(&scene, &layout);
            input.apply_focus_requests(&scene, &layout, requests.drain());
            (scene, layout)
        };
        let label = |ui: &C, name| {
            ui.render()
                .find(name)
                .unwrap()
                .text("text")
                .unwrap()
                .to_owned()
        };
        assert_eq!(label(&ui, "popup-state"), "Popup closed");
        assert!(ui.dispatch("open-choice", "clicked"));
        let (scene, layout) = prepare(&ui, &mut input);
        assert_eq!(label(&ui, "popup-state"), "Highlight 0");
        assert_eq!(input.focused.as_ref().unwrap().path, [0]);
        input.choice_key(&scene, &layout, ChoiceKey::Down);
        assert_eq!(label(&ui, "popup-state"), "Highlight 1");
        assert_eq!(label(&ui, "committed-choice"), "Alpha");
        assert!(ui.dispatch("open-choice", "clicked"));
        prepare(&ui, &mut input);
        assert_eq!(label(&ui, "popup-state"), "Highlight 1");
        assert!(ui.dispatch("close-choice", "clicked"));
        prepare(&ui, &mut input);
        assert!(!input.choice_open());
        assert_eq!(label(&ui, "popup-state"), "Popup closed");

        assert!(ui.dispatch("open-choice", "clicked"));
        let (scene, layout) = prepare(&ui, &mut input);
        input.choice_key(&scene, &layout, ChoiceKey::End);
        let action = input
            .choice_key(&scene, &layout, ChoiceKey::Accept)
            .unwrap();
        assert!(ui.control_at(&scene, &action.path, action.action));
        assert_eq!(label(&ui, "popup-state"), "Popup closed");
        assert_eq!(label(&ui, "committed-choice"), "Gamma");
        assert!(ui.dispatch("open-choice", "clicked"));
        prepare(&ui, &mut input);
        assert!(ui.dispatch("disable-choice", "clicked"));
        prepare(&ui, &mut input);
        assert_eq!(label(&ui, "popup-state"), "Popup closed");
        assert!(ui.dispatch("open-choice", "clicked"));
        prepare(&ui, &mut input);
        assert!(!input.choice_open());
    }
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/selection/selection.xr"),
        "selection.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    exercise(selection_ui::ComboPopupControlDemo::new());
    exercise(program.create("ComboPopupControlDemo").unwrap());
}

#[test]
fn styled_combo_popup_shares_geometry_between_scrolling_and_input() {
    use xrack_layout::{ChoiceKey, Interaction, Point, Rect, Size};
    use xrack_runtime::ControlAction;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/selection/selection.xr"),
        "selection.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();

    fn exercise(mut ui: impl Component, rtl: bool) {
        if rtl {
            assert!(ui.dispatch("flip-popup", "clicked"));
            assert!(ui.dispatch("move-popup", "clicked"));
        }
        let viewport = Size::new(420.0, 304.0);
        let mut input = Interaction::default();
        let (scene, layout) = prepare_list(&ui, &input, viewport);
        let path = [2];
        let target = input.accessibility_target(&scene, &layout, &path).unwrap();
        assert!(input.open_choice(&scene, &layout, target));
        let menu = input.choice_menu(&scene, &layout).unwrap();
        let (x, y) = if rtl { (8.0, 118.0) } else { (94.0, 102.0) };
        assert_eq!(menu.bounds, Rect::new(x, y, 308.0, 112.0));
        assert_eq!(menu.rows.as_ref(), ["Alpha", "Beta", "Gamma"]);
        assert_eq!(
            menu.row_bounds(0),
            Rect::new(x + if rtl { 18.0 } else { 8.0 }, y + 8.0, 282.0, 32.0)
        );
        let thumb = menu.scroll_indicator().unwrap();
        assert_eq!(thumb.x < menu.rows_bounds().x, rtl);
        for point in [
            Point {
                x: x + 24.0,
                y: y + 4.0,
            },
            Point {
                x: thumb.x + thumb.width / 2.0,
                y: thumb.y + thumb.height / 2.0,
            },
        ] {
            input.pointer_move(&scene, &layout, point);
            assert!(input.choice_press(&scene, &layout));
            assert!(input.choice_release(&scene, &layout).is_none());
            assert!(input.choice_open());
        }
        assert!(input.choice_scroll(&scene, &layout, 2));
        assert_eq!(input.choice_menu(&scene, &layout).unwrap().first, 2);
        assert!(
            input
                .choice_key(&scene, &layout, ChoiceKey::PageDown)
                .is_none()
        );
        let menu = input.choice_menu(&scene, &layout).unwrap();
        assert_eq!(menu.highlighted, Some(5));
        assert_eq!(menu.row_bounds(2).height, 32.0);
        assert!(menu.scroll_indicator().unwrap().y > thumb.y);
        let row = menu.row_bounds(2);
        input.pointer_move(
            &scene,
            &layout,
            Point {
                x: row.x + row.width * 0.5,
                y: row.y + 16.0,
            },
        );
        assert!(input.choice_press(&scene, &layout));
        let action = input.choice_release(&scene, &layout).unwrap();
        assert_eq!(action.action, ControlAction::Select(5));
        assert!(ui.control_at(&scene, &action.path, action.action));
        assert_eq!(
            ui.render().find("popup-status").unwrap().text("text"),
            Some("Zeta")
        );
    }
    for rtl in [false, true] {
        exercise(selection_ui::ComboPopupStyleDemo::new(), rtl);
        exercise(program.create("ComboPopupStyleDemo").unwrap(), rtl);
    }
}

#[test]
fn editable_combo_validates_live_drafts_before_committing() {
    use xrack_runtime::{ControlAction, InputType, text_input_value};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/selection/selection.xr"),
        "selection.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("ComboValidationDemo")
        .unwrap();

    fn exercise<C: Component>(
        mut ui: C,
        mut permission: impl FnMut(&mut C, bool),
        editing: impl FnOnce(&mut C, bool),
        state: impl Fn(&C) -> (bool, String, i64, i64),
    ) {
        let path = [1];
        assert_eq!(state(&ui), (true, "12,50".into(), 0, 0));
        let scene = ui.render_shared();
        assert_eq!(
            scene.at_path(&path).unwrap().input_type(),
            InputType::Decimal
        );
        assert!(!ui.edit_at(&scene, &path, "12.5".into()));
        assert!(!ui.edit_at(&scene, &path, "12,345".into()));
        assert!(ui.edit_at(&scene, &path, "9,".into()));
        assert_eq!(state(&ui), (false, "9,".into(), 0, 0));
        assert!(!ui.control_at(&ui.render_shared(), &path, ControlAction::AcceptComboText));
        assert!(ui.control_at(&ui.render_shared(), &path, ControlAction::Select(2)));
        assert_eq!(state(&ui), (false, "30,00".into(), 2, 0));

        assert!(ui.edit_at(&ui.render_shared(), &path, "20,25".into()));
        assert_eq!(state(&ui), (true, "20,25".into(), 2, 0));
        let ready_scene = ui.render_shared();
        permission(&mut ui, false);
        assert!(!ui.control_at(&ready_scene, &path, ControlAction::AcceptComboText));
        assert_eq!(state(&ui), (false, "20,25".into(), 2, 0));
        permission(&mut ui, true);
        assert!(ui.control_at(&ui.render_shared(), &path, ControlAction::AcceptComboText));
        assert_eq!(state(&ui), (true, "20,25".into(), -1, 1));
        assert_eq!(
            text_input_value(ui.render_shared().at_path(&path).unwrap()),
            "20,25"
        );
        editing(&mut ui, false);
        assert_eq!(state(&ui), (false, "20,25".into(), -1, 1));
        assert!(!ui.control_at(&ui.render_shared(), &path, ControlAction::AcceptComboText));
    }

    exercise(
        selection_ui::ComboValidationDemo::new(),
        |ui, allowed| ui.set_allow_submit(allowed),
        |ui, editing| ui.set_editing(editing),
        |ui| {
            (
                ui.get_valid(),
                ui.get_draft(),
                ui.get_selection(),
                ui.get_accept_count(),
            )
        },
    );
    exercise(
        interpreted,
        |ui, allowed| ui.set("allow-submit", allowed.into()).unwrap(),
        |ui, editing| ui.set("editing", editing.into()).unwrap(),
        |ui| {
            assert_eq!(ui.take_error(), None);
            match (
                ui.get("valid"),
                ui.get("draft"),
                ui.get("selection"),
                ui.get("accept-count"),
            ) {
                (
                    Ok(Value::Bool(valid)),
                    Ok(Value::String(draft)),
                    Ok(Value::Int(selected)),
                    Ok(Value::Int(count)),
                ) => (valid, draft, selected, count),
                state => panic!("unexpected validation state {state:?}"),
            }
        },
    );
}

#[test]
fn combo_content_reads_selection_lazily_when_the_editor_is_inactive() {
    use std::cell::Cell;
    use std::rc::Rc;

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("ComboContentParity")
        .unwrap();
    let mut generated = expressions_ui::ComboContentParity::new();
    let interpreted_calls = Rc::new(Cell::new(0));
    let generated_calls = Rc::new(Cell::new(0));
    interpreted
        .on("describe", {
            let calls = interpreted_calls.clone();
            Rc::new(move |args| {
                calls.set(calls.get() + 1);
                Ok(args.first().cloned())
            })
        })
        .unwrap();
    generated.on_describe({
        let calls = generated_calls.clone();
        move |text| {
            calls.set(calls.get() + 1);
            text
        }
    });

    let check = |interpreted: &Instance,
                 generated: &expressions_ui::ComboContentParity,
                 editing,
                 expected,
                 calls| {
        let interpreted_scene = interpreted.render_shared();
        let generated_scene = generated.render_shared();
        for scene in [interpreted_scene, generated_scene] {
            let choice = scene.child_at(0).unwrap();
            assert_eq!(xrack_runtime::combo_editable(choice), editing);
            assert_eq!(
                choice
                    .combo_content()
                    .and_then(|part| part.child_at(0))
                    .and_then(|label| label.text("text")),
                expected
            );
        }
        assert_eq!(interpreted_calls.get(), calls);
        assert_eq!(generated_calls.get(), calls);
    };
    check(&interpreted, &generated, true, None, 0);
    interpreted.set("editing", false.into()).unwrap();
    generated.set_editing(false);
    check(&interpreted, &generated, false, Some("Alpha"), 1);
    interpreted.set("selection", 1_i64.into()).unwrap();
    generated.set_selection(1);
    check(&interpreted, &generated, false, Some("Beta"), 2);
    interpreted.set("editing", true.into()).unwrap();
    generated.set_editing(true);
    interpreted.set("selection", 0_i64.into()).unwrap();
    generated.set_selection(0);
    check(&interpreted, &generated, true, None, 2);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn combo_state_reads_follow_the_model_before_rendering() {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/selection/selection.xr"),
        "selection.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let actual = program.create("RecordComboDemo").unwrap();
    let mut generated = selection_ui::RecordComboDemo::new();
    let check = |actual: &xrack_interpreter::Instance,
                 generated: &selection_ui::RecordComboDemo,
                 count,
                 index,
                 value,
                 text: &str| {
        assert_eq!(actual.get("option-count"), Ok(Value::Int(count)));
        assert_eq!(actual.get("visible-index"), Ok(Value::Int(index)));
        assert_eq!(actual.get("actual-code"), Ok(Value::Int(value)));
        assert_eq!(actual.get("actual-label"), Ok(Value::String(text.into())));
        assert_eq!(generated.get_option_count(), count);
        assert_eq!(generated.get_visible_index(), index);
        assert_eq!(generated.get_actual_code(), value);
        assert_eq!(generated.get_actual_label(), text);
    };

    check(&actual, &generated, 6, 0, 200, "Shared workspace");
    let actual_model = actual.record_model("options").unwrap();
    let code = |row: &xrack_runtime::RecordValue| match row.field("code") {
        Some(Value::Int(code)) => *code,
        _ => panic!("expected a workspace code"),
    };
    assert!(actual_model.model().sort_by(|a, b| code(a).cmp(&code(b))));
    assert!(
        generated
            .model_options()
            .sort_by(|a, b| a.code.cmp(&b.code))
    );
    check(&actual, &generated, 6, 1, 200, "Shared workspace");

    actual.set("code", Value::Int(400)).unwrap();
    generated.set_code(400);
    check(&actual, &generated, 6, 3, 400, "Build archive");
    assert!(actual_model.model().remove(3).is_some());
    assert!(generated.model_options().remove(3).is_some());
    check(&actual, &generated, 5, -1, 400, "");
    assert_eq!(actual.get("selected-code"), Ok(Value::Int(-1)));
    assert_eq!(generated.get_selected_code(), -1);
    assert_eq!(actual.take_error(), None);
}

#[test]
fn combo_edit_state_distinguishes_empty_draft_and_selected_text() {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/selection/selection.xr"),
        "selection.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&preview.module).unwrap();
    let mut actual = program.create("EditableChoiceDemo").unwrap();
    let mut generated = selection_ui::EditableChoiceDemo::new();

    assert_eq!(
        actual.get("automatic-draft"),
        Ok(Value::String("HQ".into()))
    );
    assert_eq!(generated.get_automatic_draft(), "HQ");
    actual.set("active", Value::Int(1)).unwrap();
    generated.set_active(1);
    actual.set("draft", Value::String(String::new())).unwrap();
    generated.set_draft(String::new());
    for (property, received, expected) in [
        ("actual-label", generated.get_actual_label(), "Design"),
        ("actual-value", generated.get_actual_value(), "Design"),
        ("actual-draft", generated.get_actual_draft(), ""),
        ("automatic-draft", generated.get_automatic_draft(), "HQ"),
    ] {
        assert_eq!(actual.get(property), Ok(Value::String(expected.into())));
        assert_eq!(received, expected);
    }
    for ui in [&mut actual as &mut dyn Component, &mut generated] {
        assert!(ui.edit_at(&ui.render_shared(), &[0, 3], "研".into()));
    }
    assert_eq!(
        actual.get("automatic-draft"),
        Ok(Value::String("研".into()))
    );
    assert_eq!(generated.get_automatic_draft(), "研");
    assert_eq!(actual.get("active-value"), Ok(Value::String("HQ".into())));
    assert_eq!(generated.get_active_value(), "HQ");
    assert_eq!(actual.take_error(), None);
}

#[test]
fn control_input_rechecks_parent_overlay_through_combo_preparation() {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::ControlAction::{Drawer, Select};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("RoutedChoiceParity")
        .unwrap();
    let mut expected = expressions_ui::RoutedChoiceParity::new();
    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    let path = [0, 0, 0];
    actual.set("opened", false.into()).unwrap();
    expected.set_opened(false);
    assert!(!actual.control_at(&actual_scene, &path, Select(1)));
    assert!(!expected.control_at(&expected_scene, &path, Select(1)));
    assert!(actual.control_at(&actual_scene, &[1], Drawer(true)));
    assert!(expected.control_at(&expected_scene, &[1], Drawer(true)));
    assert_eq!(actual.get("drawer-open"), Ok(true.into()));
    assert!(expected.get_drawer_open());

    actual.set("opened", true.into()).unwrap();
    expected.set_opened(true);
    let actual_scene = actual.render_shared();
    let expected_scene = expected.render_shared();
    actual
        .on("can-edit", {
            let owner = Cell::new(Some(actual.clone()));
            Rc::new(move |_| {
                if let Some(owner) = owner.take() {
                    owner
                        .set("opened", false.into())
                        .map_err(|error| error.to_string())?;
                }
                Ok(Some(false.into()))
            })
        })
        .unwrap();
    expected.on_can_edit({
        let owner = expected.as_weak();
        move || {
            owner.upgrade().unwrap().set_opened(false);
            false
        }
    });
    assert!(!actual.control_at(&actual_scene, &path, Select(1)));
    assert!(!expected.control_at(&expected_scene, &path, Select(1)));
    assert_eq!(actual.get("opened"), Ok(false.into()));
    assert!(!expected.get_opened());
    assert_eq!(actual.get("selection"), Ok(0_i64.into()));
    assert_eq!(expected.get_selection(), 0);
    assert_eq!(actual.get("selected"), Ok(Value::String(String::new())));
    assert!(expected.get_selected().is_empty());
    assert_eq!(actual.take_error(), None);
}

#[test]
fn record_combo_rejects_stale_projected_rows_but_ignores_unrelated_edits() {
    use selection_ui::{RecordComboDemo, WorkspaceOption};
    use xrack_runtime::ControlAction::{AcceptComboText, Select};

    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../../examples/selection/selection.xr"),
        "selection.xr",
        Default::default(),
    )
    .unwrap();
    let mut actual = Program::from_module(&preview.module)
        .unwrap()
        .create("RecordComboDemo")
        .unwrap();
    let mut generated = RecordComboDemo::new();
    let Value::RecordList(options) = actual.get("options").unwrap() else {
        panic!("expected options model");
    };
    let model = options.model();
    let generated_model = generated.model_options();
    let path = [1];
    let update = |field: &[&str], value: Value, update_generated: fn(&mut WorkspaceOption)| {
        let field: Vec<_> = field.iter().map(|name| (*name).into()).collect();
        let row = model.row(4).unwrap().with_field(&field, value).unwrap();
        assert!(model.set_row(4, row));
        let mut row = generated_model.row(4).unwrap();
        update_generated(&mut row);
        assert!(generated_model.set_row(4, row));
    };

    let stale = actual.render_shared();
    let compiled_stale = generated.render_shared();
    update(&["notes"], "irrelevant".to_owned().into(), |row| {
        row.notes = "irrelevant".into();
    });
    assert!(actual.control_at(&stale, &path, Select(1)));
    assert!(generated.control_at(&compiled_stale, &path, Select(1)));

    actual.set("editable", true.into()).unwrap();
    generated.set_editable(true);
    assert!(actual.edit_at(&actual.render_shared(), &path, "Build".into()));
    assert!(generated.edit_at(&generated.render_shared(), &path, "Build".into()));
    let stale = actual.render_shared();
    let compiled_stale = generated.render_shared();
    update(&["code"], 501_i64.into(), |row| row.code = 501);
    for action in [Select(4), AcceptComboText] {
        let interpreted = actual.control_at(&stale, &path, action);
        let compiled = generated.control_at(&compiled_stale, &path, action);
        assert_eq!([interpreted, compiled], [false, false], "{action:?}");
    }
    assert_eq!(actual.get("code"), Ok(100_i64.into()));
    assert_eq!(generated.get_code(), 100);
    assert_eq!(actual.get("accepted-text"), Ok(String::new().into()));
    assert!(generated.get_accepted_text().is_empty());

    assert!(actual.control_at(&actual.render_shared(), &path, AcceptComboText));
    assert!(generated.control_at(&generated.render_shared(), &path, AcceptComboText));
    assert_eq!(actual.get("code"), Ok(501_i64.into()));
    assert_eq!(generated.get_code(), 501);

    let stale = actual.render_shared();
    let compiled_stale = generated.render_shared();
    update(&["title"], "Build next".to_owned().into(), |row| {
        row.title = "Build next".into();
    });
    assert!(!actual.control_at(&stale, &path, Select(4)));
    assert!(!generated.control_at(&compiled_stale, &path, Select(4)));

    let stale = actual.render_shared();
    let compiled_stale = generated.render_shared();
    update(&["access", "available"], false.into(), |row| {
        row.access.available = false;
    });
    assert!(!actual.control_at(&stale, &path, Select(4)));
    assert!(!generated.control_at(&compiled_stale, &path, Select(4)));
    assert!(!actual.control_at(&actual.render_shared(), &path, Select(4)));
    assert!(!generated.control_at(&generated.render_shared(), &path, Select(4)));
    assert_eq!(actual.take_error(), None);
}

#[test]
fn rtl_choice_controls_share_button_hits_and_popup_anchor_in_both_backends() {
    use xrack_layout::{
        ChoiceKey, ComboGeometry, Interaction, LayoutNode, Point, Rect, SearchGeometry, Size,
    };
    use xrack_runtime::{ControlAction, LayoutDirection};

    fn center(rect: Rect) -> Point {
        Point {
            x: rect.x + rect.width * 0.5,
            y: rect.y + rect.height * 0.5,
        }
    }

    fn press(input: &mut Interaction, scene: &Node, layout: &LayoutNode, point: Point) {
        input.pointer_move(scene, layout, point);
        input.pointer_press_in_scene(scene, layout);
    }

    fn exercise<C: Component>(mut ui: C, state: impl Fn(&C) -> (i64, String, String), rtl: bool) {
        if !rtl {
            assert!(ui.dispatch("flip", "clicked"));
        }
        let size = Size::new(464.0, 284.0);
        let mut input = Interaction::default();
        let (scene, frame) = prepare_list(&ui, &input, size);
        let path = [1, 0];
        let item = frame.at_path(&path).unwrap();
        let node = scene.at_path(&path).unwrap();
        let combo = ComboGeometry::for_control(node, item.bounds, item.layout_direction);
        assert_eq!(combo.trigger.x < combo.entry.x, rtl);
        assert_eq!(combo.trigger.width, 56.0);
        let artwork = item.child_at(0).unwrap().bounds;
        assert_eq!((artwork.width, artwork.height), (44.0, 24.0));
        assert_eq!(center(artwork), center(combo.trigger));
        press(&mut input, &scene, &frame, center(combo.entry));
        let target = input.pointer_release_target().unwrap();
        assert!(!input.open_choice_at_pointer(&scene, &frame, target));
        let mut point = center(artwork);
        point.x += if rtl { 6.0 } else { -6.0 };
        press(&mut input, &scene, &frame, point);
        let target = input.pointer_release_target().unwrap();
        assert_eq!(target.path, path);
        assert!(input.open_choice_at_pointer(&scene, &frame, target));
        input.dismiss_choice();

        let item = frame.at_path(&[1, 1]).unwrap();
        press(&mut input, &scene, &frame, center(item.bounds));
        let target = input.pointer_release_target().unwrap();
        assert!(input.open_choice_at_pointer(&scene, &frame, target));
        let popup = input.choice_menu(&scene, &frame).unwrap();
        assert_eq!(popup.bounds.width, 96.0);
        assert_eq!(
            popup.layout_direction,
            if rtl {
                LayoutDirection::RightToLeft
            } else {
                LayoutDirection::LeftToRight
            }
        );
        assert_eq!(
            popup.bounds.x,
            if rtl {
                item.bounds.x + item.bounds.width - 96.0
            } else {
                item.bounds.x
            }
        );
        let row = center(popup.row_bounds(1));
        input.pointer_move(&scene, &frame, row);
        assert!(input.choice_press(&scene, &frame));
        let action = input.choice_release(&scene, &frame).unwrap();
        assert_eq!(action.action, ControlAction::Select(1));
        assert!(ui.control_at(&scene, &action.path, action.action));
        assert_eq!(state(&ui).0, 1);

        let (scene, frame) = prepare_list(&ui, &input, size);
        let path = [1, 2];
        let geometry = SearchGeometry::for_layout(frame.at_path(&path).unwrap());
        assert_eq!(geometry.clear.x < geometry.submit.x, rtl);
        press(&mut input, &scene, &frame, center(geometry.submit));
        let action = input.control_part_release(&scene, &frame).unwrap();
        assert_eq!(action.action, ControlAction::SubmitSearch);
        assert!(ui.control_at(&scene, &action.path, action.action));
        assert_eq!(state(&ui), (1, "rep".into(), "rep".into()));

        let (scene, frame) = prepare_list(&ui, &input, size);
        assert!(input.choice_key(&scene, &frame, ChoiceKey::Open).is_none());
        let suggestions = input.choice_menu(&scene, &frame).unwrap();
        assert_eq!(suggestions.rows.as_ref(), ["report", "repair"]);
        input.choice_key(&scene, &frame, ChoiceKey::Down);
        let action = input.choice_key(&scene, &frame, ChoiceKey::Accept).unwrap();
        assert_eq!(action.action, ControlAction::Select(0));
        assert!(ui.control_at(&scene, &action.path, action.action));
        assert_eq!(state(&ui).1, "report");

        let (scene, frame) = prepare_list(&ui, &input, size);
        press(&mut input, &scene, &frame, center(geometry.clear));
        let action = input.control_part_release(&scene, &frame).unwrap();
        assert_eq!(action.action, ControlAction::ClearSearch);
        assert!(ui.control_at(&scene, &action.path, action.action));
        assert_eq!(state(&ui).1, "");
    }

    for rtl in [true, false] {
        exercise(
            selection_ui::DirectionalChoiceDemo::new(),
            |ui| (ui.get_mode(), ui.get_query(), ui.get_submitted()),
            rtl,
        );
        let program = xrack_compiler::prepare_preview(
            include_str!("../../../../examples/selection/selection.xr"),
            "selection.xr",
            Default::default(),
        )
        .unwrap();
        let ui = Program::from_module(&program.module)
            .unwrap()
            .create("DirectionalChoiceDemo")
            .unwrap();
        exercise(
            ui,
            |ui| {
                let Value::Int(mode) = ui.get("mode").unwrap() else {
                    panic!("expected mode");
                };
                let string = |name| {
                    let Value::String(value) = ui.get(name).unwrap() else {
                        panic!("expected {name}");
                    };
                    value
                };
                assert_eq!(ui.take_error(), None);
                (mode, string("query"), string("submitted"))
            },
            rtl,
        );
    }
}
