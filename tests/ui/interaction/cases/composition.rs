use crate::*;

#[test]
fn layout_geometry_is_published_to_both_component_scopes_after_layout() {
    use xrack_layout::LayoutObservers;
    use xrack_runtime::Length;

    let mut ui = GeometryDemo::new();
    let input = Interaction::default();
    let mut observations = LayoutObservers::default();
    let prepare = |ui: &GeometryDemo, width| {
        prepare_scene_with_input(
            ui,
            ui.render_shared(),
            Size::new(width, 290.0),
            &mut FixedText,
            &input,
        )
    };
    assert!(!ui.get_panel_ready());
    assert_eq!(ui.get_panel_width(), Length(0.0));
    let (scene, layout) = prepare(&ui, 500.0);
    let panel = layout.at_path(&[0, 0, 0]).unwrap();
    let parent = layout.at_path(&[0, 0]).unwrap();
    observations.sync(&scene, &layout);
    assert!(ui.get_panel_ready());
    assert_eq!(
        ui.get_panel_x(),
        Length(f64::from(panel.bounds.x - parent.bounds.x))
    );
    assert_eq!(ui.get_panel_width(), Length(f64::from(panel.bounds.width)));
    assert_eq!(ui.get_component_width(), ui.get_panel_width());
    assert_eq!(ui.get_panel_window_width(), ui.get_panel_width());
    let text = ui.render_shared();
    assert!(
        text.find("status")
            .unwrap()
            .text("text")
            .unwrap()
            .contains("Layout width")
    );
    let first_width = ui.get_panel_width();

    ui.set_rotated(true);
    let (scene, layout) = prepare(&ui, 600.0);
    let panel = layout.at_path(&[0, 0, 0]).unwrap();
    observations.sync(&scene, &layout);
    assert_eq!(ui.get_panel_width(), Length(f64::from(panel.bounds.width)));
    assert!(
        ui.get_panel_width().0 > first_width.0,
        "before {first_width:?}, after {:?}",
        ui.get_panel_width()
    );
    assert_eq!(ui.get_panel_width(), ui.get_component_width());
    assert!((ui.get_panel_window_width().0 - f64::from(panel.bounds.height)).abs() < 0.01);

    ui.invoke_show_details();
    let (scene, layout) = prepare(&ui, 600.0);
    observations.sync(&scene, &layout);
    assert!(ui.get_tip_ready());
    assert_eq!(ui.get_tip_width(), ui.get_panel_width());
    let (scene, layout) = prepare(&ui, 600.0);
    observations.sync(&scene, &layout);
    assert!(!ui.scene_dirty());

    ui.set_show_panel(false);
    let (scene, layout) = prepare(&ui, 600.0);
    observations.sync(&scene, &layout);
    assert!(!ui.get_panel_ready());
    assert_eq!(ui.get_panel_width(), Length(0.0));
    assert_eq!(ui.get_component_width(), Length(0.0));
    assert_eq!(ui.get_panel_window_width(), Length(0.0));
}

#[test]
fn component_states_keep_the_active_binding_above_the_base_value() {
    use std::{cell::Cell, rc::Rc};

    let mut ui = ComponentStatesDemo::new();
    let selections = Rc::new(Cell::new(0));
    let called = selections.clone();
    ui.on_warning_active(move |active| {
        called.set(called.get() + 1);
        active
    });
    let base_reads = Rc::new(Cell::new(0));
    let called = base_reads.clone();
    ui.on_normal_caption(move |text| {
        called.set(called.get() + 1);
        text
    });
    ui.set_warning(true);
    assert_eq!(ui.get_effective_caption(), "Check needed");
    let scene = ui.render_shared();
    let banner = scene.find("banner").unwrap();
    assert_eq!(
        banner.find("badge-text").unwrap().text("text"),
        Some("Check needed")
    );
    assert_eq!(
        banner.children[0].color("background"),
        Some(Color(0xba4b5dff))
    );
    assert_eq!(banner.length("width"), Some(300.0));
    assert_eq!(banner.common.state_timings()["width"].case, 0);
    assert_eq!(selections.get(), 1);
    assert_eq!(base_reads.get(), 0);
    ui.set_baseline("已经恢复".into());
    assert!(Rc::ptr_eq(&scene, &ui.render_shared()));
    ui.set_warning(false);
    assert_eq!(ui.get_effective_caption(), "已经恢复");
    assert_eq!(base_reads.get(), 1);
    assert_eq!(
        ui.render_shared().find("banner").unwrap().length("width"),
        Some(200.0)
    );

    ui.set_warning(true);
    ui.invoke_set_banner("手动标签".into());
    assert_eq!(ui.get_effective_caption(), "Check needed");
    ui.set_warning(false);
    assert_eq!(ui.get_effective_caption(), "手动标签");
}

#[test]
fn split_state_restores_hidden_panes_in_a_fresh_component_and_keeps_constraints() {
    let viewport = Size::new(760.0, 420.0);
    let work = [0, 2];
    let mut source = SplitDemo::new();
    let initial = source.render_shared();
    let mut input = Interaction::default();
    let layout = xrack_layout::layout(&initial, viewport, &mut FixedText);
    let handle = layout
        .at_path(&work)
        .unwrap()
        .split
        .as_ref()
        .unwrap()
        .handles[0]
        .slot;
    let handle_path = [0, 2, handle];
    input.accessibility_focus(
        input
            .accessibility_target(&initial, &layout, &handle_path)
            .unwrap(),
    );
    let resize = input
        .split_key(&initial, &layout, NavigationKey::Right)
        .unwrap();
    assert!(source.resize_split_at(&initial, &resize.path, &resize.weights));
    let saved = source.save_split_state("work").unwrap();
    assert!(saved.contains("preview-pane="));
    assert!(!source.resize_split_at(&initial, &resize.path, &resize.weights));
    let edited = source.render_shared();
    let expected = xrack_layout::layout(&edited, viewport, &mut FixedText);

    let mut restored = SplitDemo::new();
    restored.set_show_preview(false);
    assert!(restored.restore_split_state("work", &saved));
    assert!(restored.restore_split_state("work", &saved));
    assert!(!restored.restore_split_state("work", "xrack-split/1;navigation=NaN"));
    assert_eq!(restored.get_edits(), 1);
    restored.set_show_preview(true);
    let scene = restored.render_shared();
    let layout = xrack_layout::layout(&scene, viewport, &mut FixedText);
    for slot in 0..3 {
        let pane = [0, 2, slot];
        let width = layout.at_path(&pane).unwrap().bounds.width;
        assert!((width - expected.at_path(&pane).unwrap().bounds.width).abs() < 0.05);
    }
    let narrow = xrack_layout::layout(&scene, Size::new(500.0, 420.0), &mut FixedText);
    assert!(narrow.at_path(&[0, 2, 0]).unwrap().bounds.width >= 120.0);
    assert!(narrow.at_path(&[0, 2, 1]).unwrap().bounds.width >= 140.0);
}
