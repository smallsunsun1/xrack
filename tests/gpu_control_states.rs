//! Compare retained and newly prepared controls without maintaining
//! OS-specific font bitmaps. Use time zero for deterministic marks.
use super::{assert_same_pixels, control_matrix, interpret_example};
use control_states_ui::InteractionStates;
use std::time::Duration;
use xrack_layout::{Interaction, NavigationKey, Size};
use xrack_renderer_wgpu::{EmbeddedTouchPhase, EmbeddedView, RenderDevice, Renderer, Snapshot};
use xrack_runtime::{Component, KeyEvent};
use xrack_testing::UiDriver;

fn renderers() -> (Renderer, Renderer) {
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .unwrap();
    let mut a = Renderer::with_device(device.clone()).unwrap();
    let mut b = Renderer::with_device(device).unwrap();
    a.set_render_thread(true).unwrap();
    b.set_render_thread(false).unwrap();
    b.set_layer_budget(0);
    (a, b)
}

#[test]
fn retained_control_states_match_a_clean_draw_and_restore_idle_pixels() {
    let (mut retained, mut fresh) = renderers();
    for kind in control_matrix::controls() {
        let original = control_matrix::window(kind);
        let path = control_matrix::target_path(kind);
        let mut input = Interaction::default();
        let mut idle = None;
        for state in [
            "idle", "hover", "pressed", "focused", "disabled", "hidden", "restored",
        ] {
            let mut scene = original.clone();
            if state == "disabled" {
                scene.children[0].set_property("enabled", false.into());
            }
            if state == "hidden" {
                scene.children[0].set_property("visible", false.into());
            }
            let frame = retained.layout_with_input(&scene, Size::new(200., 100.), &input);
            input.reconcile(&scene, &frame);
            if matches!(state, "hover" | "pressed" | "focused") {
                let target = input
                    .accessibility_target(&scene, &frame, path)
                    .unwrap_or_else(|| panic!("missing {kind}"));
                match state {
                    "hover" => input.hovered = Some(target),
                    "pressed" => input.pressed = Some(target),
                    _ => {
                        input = Interaction::default();
                        input.focus_target(&scene, &frame, target);
                    }
                }
            }
            if state == "restored" {
                input = Interaction::default();
            }
            let draw = |r: &mut Renderer| {
                r.snapshot_at(&scene, 200, 100, 1., &input, Duration::ZERO)
                    .unwrap()
            };
            let actual = draw(&mut retained);
            fresh.trim_render_caches();
            let expected = draw(&mut fresh);
            assert!(
                actual.rgba == expected.rgba,
                "{kind} stale pixels during {state}"
            );
            if state == "idle" {
                idle = Some(actual.rgba);
            } else if state == "restored" {
                assert!(Some(actual.rgba) == idle, "{kind} failed to restore");
            }
        }
    }
}

fn overlay_frames<C: Component>(
    ui: &mut UiDriver<C>,
    r: &mut Renderer,
    scale: u32,
) -> Vec<Snapshot> {
    let mut frames = Vec::new();
    let mut save = |d: &UiDriver<C>| {
        frames.push(
            r.snapshot_prepared(
                d.scene(),
                d.layout().clone(),
                760 * scale,
                540 * scale,
                scale as f32,
                d.input(),
            )
            .unwrap(),
        );
    };
    save(ui);
    ui.click("launch");
    save(ui);
    ui.click("picker");
    ui.navigate(NavigationKey::End);
    save(ui);
    ui.escape();
    assert!(!ui.input().choice_open());
    assert_eq!(ui.focused(), Some("picker"));
    save(ui);
    ui.click("next");
    save(ui);
    ui.escape();
    assert_eq!(ui.focused(), Some("next"));
    save(ui);
    ui.escape();
    assert_eq!(ui.focused(), Some("launch"));
    save(ui);
    frames
}

#[test]
fn dialog_over_tree_and_table_matches_interpreter_at_both_scales() {
    let (mut a, mut b) = renderers();
    let program = interpret_example("tests/control_states.xr");
    for scale in [1, 2] {
        let size = Size::new(760., 540.);
        let mut generated = UiDriver::headless(InteractionStates::new(), size);
        let mut live = UiDriver::headless(program.create("InteractionStates").unwrap(), size);
        let expected = overlay_frames(&mut generated, &mut a, scale);
        let actual = overlay_frames(&mut live, &mut b, scale);
        assert_eq!(expected.len(), actual.len());
        for (left, right) in expected.iter().zip(&actual) {
            assert_same_pixels(right, left);
        }
        for i in [1, 2, 3, 4, 5, 6] {
            assert!(
                expected[i - 1].rgba != expected[i].rgba,
                "no visual transition {i}"
            );
        }
        assert_eq!(live.component().take_error(), None);
    }
}

fn key(view: &mut EmbeddedView, name: &str) {
    let event = KeyEvent {
        key: name.to_owned(),
        ..Default::default()
    };
    assert!(view.keyboard(&event, true), "unhandled key {name}");
    view.keyboard(&event, false);
}

fn embedded_states() -> [EmbeddedView; 2] {
    let (a, b) = renderers();
    let live = interpret_example("tests/control_states.xr")
        .create("InteractionStates")
        .unwrap();
    [
        EmbeddedView::new(InteractionStates::new(), a, [760, 540], 1.).unwrap(),
        EmbeddedView::new(live, b, [760, 540], 1.).unwrap(),
    ]
}

fn tap(view: &mut EmbeddedView, point: xrack_layout::Point) {
    view.touch(1, EmbeddedTouchPhase::Begin, point);
    view.touch(1, EmbeddedTouchPhase::End, point);
    view.snapshot().unwrap();
}

#[test]
fn system_back_closes_a_table_context_menu_before_the_editor() {
    for mut view in embedded_states() {
        let cell = {
            let (frame, _, _) = view.frame_context().unwrap();
            let (scene, layout) = frame.parts();
            let table = scene
                .children
                .iter()
                .position(|c| c.kind == xrack_runtime::ItemKind::TableView)
                .unwrap();
            layout.at_path(&[table, 0, 0, 0]).unwrap().bounds
        };
        tap(
            &mut view,
            xrack_layout::Point {
                x: cell.x + 15.,
                y: cell.y + 15.,
            },
        );
        key(&mut view, "F2");
        view.snapshot().unwrap();
        let editing = |v: &EmbeddedView| {
            let (_, input, _) = v.frame_context().unwrap();
            input
                .focused
                .as_ref()
                .is_some_and(|target| input.table_cell_editing(&target.path))
        };
        assert!(editing(&view));
        key(&mut view, "ContextMenu");
        view.snapshot().unwrap();
        assert!(view.frame_context().unwrap().1.menu_open());
        assert!(view.handle_back());
        assert!(!view.frame_context().unwrap().1.menu_open());
        assert!(editing(&view), "Back closed the editor under the menu");
        assert!(view.handle_back());
        assert!(!editing(&view));
    }
}

#[test]
fn stale_back_gesture_cannot_dismiss_a_reopened_choice() {
    for mut view in embedded_states() {
        tap(&mut view, xrack_layout::Point { x: 60., y: 30. });
        key(&mut view, "F4");
        let session = |v: &EmbeddedView| {
            let (frame, input, _) = v.frame_context().unwrap();
            input
                .choice_menu(frame.scene(), frame.layout())
                .map(|m| m.session())
        };
        let original = session(&view).unwrap();
        view.begin_back_gesture();
        key(&mut view, "Escape");
        key(&mut view, "F4");
        let reopened = session(&view).unwrap();
        assert_ne!(original, reopened);
        view.commit_back_gesture();
        assert_eq!(session(&view), Some(reopened));
        assert!(view.handle_back());
        assert_eq!(session(&view), None);
        assert!(view.handle_back());
        view.snapshot().unwrap();
        assert!(!view.can_handle_back());
    }
}

#[test]
fn keyboard_form_tracks_display_preferences_and_ime_without_losing_the_draft() {
    use xrack_renderer_wgpu::EmbeddedAppearance;
    let (a, b) = renderers();
    let interpreted = interpret_example("examples/controls/controls.xr")
        .create("KeyboardFormDemo")
        .unwrap();
    let check = |view: &EmbeddedView, id: &str, want: &str| {
        let (frame, _, _) = view.frame_context().unwrap();
        let node = frame
            .scene()
            .children
            .iter()
            .find(|node| node.element_id() == Some(id))
            .unwrap();
        assert_eq!(node.text("text"), Some(want), "{id}");
    };
    for mut view in [
        EmbeddedView::new(controls_ui::KeyboardFormDemo::new(), a, [480, 288], 1.).unwrap(),
        EmbeddedView::new(interpreted, b, [480, 288], 1.).unwrap(),
    ] {
        view.snapshot().unwrap();
        key(&mut view, "Tab");
        view.snapshot().unwrap();
        check(&view, "status", "Tab to move on");
        assert!(view.begin_composition(21));
        assert!(view.update_composition(21, "pinyin".into()));
        view.snapshot().unwrap();
        check(&view, "status", "Composing…");
        check(&view, "editor", "");
        view.set_appearance(EmbeddedAppearance {
            increased_contrast: true,
            reduce_motion: true,
            differentiate_without_color: true,
            ..Default::default()
        })
        .unwrap();
        view.snapshot().unwrap();
        check(&view, "preferences", "High contrast · Reduced motion");
        check(&view, "status", "Composing…");
        assert!(view.commit_composition(21, "拼音"));
        view.snapshot().unwrap();
        check(&view, "editor", "拼音");
        check(&view, "status", "Tab to move on");
        key(&mut view, "Tab");
        view.snapshot().unwrap();
        key(&mut view, "Enter");
        view.snapshot().unwrap();
        check(&view, "status", "Saved name: 拼音");
        view.set_appearance(EmbeddedAppearance::default()).unwrap();
        view.snapshot().unwrap();
        check(&view, "preferences", "Normal contrast · Motion enabled");
        check(&view, "editor", "拼音");
    }
}
