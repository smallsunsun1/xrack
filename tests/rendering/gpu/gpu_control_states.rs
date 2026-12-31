//! Compare retained and newly prepared controls without maintaining
//! OS-specific font bitmaps. Use time zero for deterministic marks.
use super::{assert_same_pixels, interpret_example};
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
        use control_matrix::Stage;
        let mut idle = None;
        control_matrix::exercise(
            kind,
            &mut retained,
            |renderer, scene, input| {
                renderer.layout_with_input(scene, control_matrix::VIEWPORT, input)
            },
            |retained, stage, scene, input, snapshot| {
                let draw = |r: &mut Renderer| {
                    r.snapshot_at(scene, 200, 100, 1., input, Duration::ZERO)
                        .unwrap()
                };
                let actual = draw(retained);
                fresh.trim_render_caches();
                let expected = draw(&mut fresh);
                assert!(
                    actual.rgba == expected.rgba,
                    "{kind} stale pixels during {stage:?}: {snapshot:?}"
                );
                if stage == Stage::Idle {
                    idle = Some(actual.rgba);
                } else if stage == Stage::Restored {
                    assert!(Some(actual.rgba) == idle, "{kind} failed to restore");
                }
            },
        );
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
    let program = interpret_example("tests/ui/controls/control_states.xr");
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
    let live = interpret_example("tests/ui/controls/control_states.xr")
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
        for candidate in ["ArrowDown", "Enter", "Tab", "Space", "Shift"] {
            key(&mut view, candidate);
        }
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

#[test]
fn embedded_table_fill_undo_and_delayed_clipboard_target_are_consistent() {
    use control_states_ui::BatchCells;
    let (a, b) = renderers();
    let live = interpret_example("tests/ui/controls/control_states.xr")
        .create("BatchCells")
        .unwrap();
    let modified = |view: &mut EmbeddedView, name: &str, primary, shift| {
        let event = KeyEvent {
            key: name.into(),
            modifiers: xrack_runtime::KeyModifiers {
                primary,
                control: primary,
                shift,
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(view.keyboard(&event, true), "{name}");
        view.keyboard(&event, false);
        view.snapshot().unwrap();
    };
    let copy = |view: &mut EmbeddedView| {
        modified(view, "c", true, false);
        view.take_clipboard_request().unwrap().text.unwrap()
    };
    for mut view in [
        EmbeddedView::new(BatchCells::new(), a, [460, 200], 1.).unwrap(),
        EmbeddedView::new(live, b, [460, 200], 1.).unwrap(),
    ] {
        view.snapshot().unwrap();
        key(&mut view, "Tab");
        modified(&mut view, "Home", true, false);
        modified(&mut view, "ArrowRight", false, true);
        modified(&mut view, "ArrowDown", false, true);
        assert_eq!(copy(&mut view), "A\tB\nC\tD");
        modified(&mut view, "d", true, false);
        assert_eq!(copy(&mut view), "A\tB\nA\tB");
        modified(&mut view, "z", true, false);
        assert_eq!(copy(&mut view), "A\tB\nC\tD");
        modified(&mut view, "v", true, false);
        let pending = view.take_clipboard_request().unwrap();
        assert!(pending.text.is_none());
        modified(&mut view, "ArrowDown", false, true);
        assert!(!view.finish_clipboard(pending.id, true, "stale"));
        assert_eq!(copy(&mut view), "A\tB\nC\tD\nE\tF");
        modified(&mut view, "v", true, false);
        let pending = view.take_clipboard_request().unwrap();
        assert!(view.finish_clipboard(pending.id, true, "值"));
        view.snapshot().unwrap();
        assert_eq!(copy(&mut view), "值\t值\n值\t值\n值\t值");
    }
}

#[test]
fn platform_shortcuts_preserve_mixed_script_selection_in_both_backends() {
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::KeyModifiers;
    let (a, b) = renderers();
    let live = interpret_example("tests/ui/controls/control_states.xr")
        .create("NavigationEditor")
        .unwrap();
    for (mut renderer, mut view) in [
        (
            a,
            PreviewScene::new(Box::new(control_states_ui::NavigationEditor::new())),
        ),
        (b, PreviewScene::new(Box::new(live))),
    ] {
        view.render_animated(&mut renderer).unwrap();
        view.click(xrack_layout::Point { x: 40., y: 28. });
        view.render_animated(&mut renderer).unwrap();
        let mut press = |name: &str, macos: bool, shift: bool, option: bool, expected: &str| {
            let event = KeyEvent {
                key: name.into(),
                modifiers: KeyModifiers {
                    shift,
                    meta: macos && !option,
                    control: !macos && !option,
                    alt: option,
                    primary: !option,
                    ..Default::default()
                },
                ..Default::default()
            };
            assert!(
                view.keyboard_for_platform(&mut renderer, &event, true, macos),
                "{name}"
            );
            view.keyboard_for_platform(&mut renderer, &event, false, macos);
            view.render_animated(&mut renderer).unwrap();
            let (scene, _, focused) = view.inspect_frame().unwrap();
            assert_eq!(focused, Some(&[0][..]));
            assert_eq!(
                scene.children[1].text("text").unwrap_or_default(),
                expected,
                "{name} macOS={macos}"
            );
            assert_eq!(
                scene.children[0].text("text"),
                Some("alpha 👩‍🚀\nשלום world\n最后")
            );
        };
        press("ArrowUp", true, false, false, "");
        press("ArrowDown", true, true, true, "alpha 👩‍🚀");
        press("ArrowDown", true, true, true, "alpha 👩‍🚀\nשלום world");
        press("ArrowUp", true, true, false, "");
        press("ArrowDown", true, true, false, "alpha 👩‍🚀\nשלום world\n最后");
        press("Home", false, false, false, "");
        press("ArrowDown", false, true, false, "alpha 👩‍🚀\n");
        press("ArrowDown", false, true, false, "alpha 👩‍🚀\nשלום world\n");
        press("End", false, false, false, "");
        press("ArrowUp", false, true, false, "最后");
    }
}

#[test]
fn rich_text_bold_survives_cjk_fallback_from_a_latin_primary_face() {
    use xrack_layout::TextMeasurer;
    use xrack_runtime::{Length, Node, StyledText};
    let (mut renderer, _) = renderers();
    // The bundled demo font deliberately omits Chinese. Require a real
    // system fallback with both weights before testing the second choice.
    let families = renderer.text.font_families();
    let Some(family) = [
        "PingFang SC",
        "Microsoft YaHei",
        "Noto Sans CJK SC",
        "Noto Sans SC",
    ]
    .into_iter()
    .find(|s| families.iter().any(|f| f.as_str() == *s)) else {
        return;
    };
    let fonts = bundled_ui::BundledFontsDemo::new().render().fonts;
    let mut render = |family: &str, source: &str| {
        let mut root = Node::new("Window", None);
        root.fonts = fonts;
        let mut field = Node::new("TextEdit", None);
        field.set_property("font-family", family.to_owned().into());
        for (k, n) in [
            ("width", 230.),
            ("height", 60.),
            ("font-size", 26.),
            ("padding", 6.),
        ] {
            field.set_property(k, Length(n).into());
        }
        let doc = StyledText::from_markdown(source).unwrap();
        field.set_property("text", doc.text().to_owned().into());
        field.set_property("styled-content", doc.into());
        root.children.push(field);
        renderer
            .snapshot(&root, 260, 90, 1., &Interaction::default())
            .unwrap()
            .rgba
    };
    let plain = "清晨六点";
    let strong = "**清晨六点**";
    if render(family, plain) == render(family, strong) {
        return;
    }
    let normal = render("XRack Demo", plain);
    let bold = render("XRack Demo", strong);
    assert!(normal != bold, "lost the bold CJK fallback for {family}");
    assert!(
        normal == render("XRack Demo", plain),
        "a cached bold face escaped to plain text"
    );
}

#[test]
fn rich_text_static_italic_fallback_preserves_layout_and_link_geometry() {
    use xrack_layout::layout;
    use xrack_runtime::{Length, Node, StyledText};
    let mut renderer = pollster::block_on(Renderer::with_text(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
        xrack_renderer_wgpu::TextSystem::bundled_only(),
    ))
    .unwrap();
    let fonts = bundled_ui::BundledFontsDemo::new().render().fonts;
    for kind in ["TextEdit", "StyledText"] {
        let mut render = |markup: &str| {
            let mut root = Node::new("Window", None);
            root.fonts = fonts.clone();
            root.set_property("default-font-family", "XRack Demo".to_owned().into());
            let mut field = Node::new(kind, Some("text"));
            for (key, v) in [
                ("x", 12.),
                ("y", 10.),
                ("width", 250.),
                ("height", 68.),
                ("font-size", 38.),
                ("padding", 4.),
            ] {
                field.set_property(key, Length(v).into());
            }
            let styled = StyledText::from_markdown(markup).unwrap();
            if kind == "StyledText" {
                field.set_property("text", styled.into());
            } else {
                field.set_property("text", styled.text().to_owned().into());
                field.set_property("styled-content", styled.into());
            }
            root.children.push(field);
            let input = Interaction::default();
            let shot = renderer.snapshot(&root, 280, 90, 1., &input).unwrap();
            let frame = layout(&root, Size::new(280., 90.), &mut renderer.text);
            let links = input
                .visible_text_links(&root.children[0], &frame.children[0], &[0])
                .collect::<Vec<_>>();
            (shot, links)
        };
        let (normal, links) = render("[WWWW](#a)");
        let (italic, tilted) = render("[*WWWW*](#a)");
        let (restored, again) = render("[WWWW](#a)");
        assert!(!links.is_empty(), "{kind}");
        assert_eq!(links, tilted, "{kind} changed hit bounds");
        assert_eq!(links, again);
        let changed = normal
            .rgba
            .chunks_exact(4)
            .zip(italic.rgba.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed > 20, "{kind} did not synthesize a slant");
        assert_same_pixels(&normal, &restored);
    }
}

#[test]
fn rich_text_editor_links_and_formatted_copy_match_both_execution_engines() {
    use xrack_layout::Point;
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::{KeyModifiers, StyledText, Value};
    let (a, b) = renderers();
    let mut ui = control_states_ui::RichLinkDemo::new();
    ui.set_rich_copy(true);
    let live = interpret_example("tests/ui/controls/control_states.xr")
        .create("RichLinkDemo")
        .unwrap();
    live.set("rich-copy", Value::Bool(true)).unwrap();
    let mut snapshots = Vec::new();
    for (mut renderer, mut view) in [
        (
            a,
            PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap())),
        ),
        (b, PreviewScene::new(Box::new(live.clone()))),
    ] {
        view.render_animated(&mut renderer).unwrap();
        let (root, _, _) = view.inspect_frame().unwrap();
        let image = renderer
            .snapshot(root, 420, 248, 1., &Interaction::default())
            .unwrap();
        for (top, bottom) in [(14, 50), (74, 110)] {
            let link_pixels = image
                .rgba
                .chunks_exact(4)
                .enumerate()
                .filter(|(i, p)| {
                    (top..bottom).contains(&(*i / 420)) && p[0] > 185 && p[1] < 72 && p[2] < 137
                })
                .count();
            assert!(link_pixels > 10, "no link tint at y={top}: {link_pixels}");
        }
        snapshots.push(image);
        let handle = root.children[0].geometry_handle().unwrap();
        let field = handle.text_view();
        let point = Point { x: 44., y: 29. };
        view.hover(point);
        assert_eq!(field.hovered_link(), "#n");
        view.click(point);
        view.render_animated(&mut renderer).unwrap();
        assert_eq!(view.inspect_frame().unwrap().2, Some(&[0][..]));
        let key = |view: &mut PreviewScene, renderer: &mut Renderer, k: &str| {
            let event = KeyEvent {
                key: k.into(),
                modifiers: KeyModifiers {
                    control: true,
                    primary: true,
                    ..Default::default()
                },
                ..Default::default()
            };
            assert!(view.keyboard(renderer, &event, true), "{k}");
            view.keyboard(renderer, &event, false);
        };
        key(&mut view, &mut renderer, "a");
        key(&mut view, &mut renderer, "c");
        let (copy, html) = view.take_clipboard_request_with_html().unwrap();
        assert_eq!(copy.text.as_deref(), Some("Northbound and Southbound"));
        let content = StyledText::from_html(&html.unwrap()).unwrap();
        assert_eq!(content.text(), copy.text.unwrap());
        assert_eq!(content.links().len(), 2);
        assert_eq!(content.links()[1].href, "#s");
        assert!(view.take_clipboard_request().is_none());
        key(&mut view, &mut renderer, "x");
        let (cut, html) = view.take_clipboard_request_with_html().unwrap();
        assert!(html.is_some());
        assert!(!view.finish_clipboard(cut.id, false, ""));
        view.render_animated(&mut renderer).unwrap();
        assert_eq!(
            view.inspect_frame().unwrap().0.children[0].text("text"),
            Some("Northbound and Southbound")
        );
        key(&mut view, &mut renderer, "c");
        let plain = view.take_clipboard_request().unwrap();
        assert_eq!(plain.text, cut.text);
        assert!(view.take_clipboard_request_with_html().is_none());
        key(&mut view, &mut renderer, "v");
        let (read, other) = view.take_clipboard_request_with_html().unwrap();
        assert!(read.text.is_none() && other.is_none());
        assert!(view.finish_clipboard(read.id, true, "<b>plain</b>"));
        view.render_animated(&mut renderer).unwrap();
        assert_eq!(
            view.inspect_frame().unwrap().0.children[0].text("text"),
            Some("<b>plain</b>")
        );
        assert_eq!(field.hovered_link(), "");
    }
    assert_same_pixels(&snapshots[0], &snapshots[1]);
    assert_eq!(ui.get_activated(), 1);
    assert_eq!(ui.get_opened(), "#n");
    assert_eq!(live.get("activated").unwrap(), Value::Int(1));
    assert_eq!(live.get("opened").unwrap(), Value::String("#n".into()));
}

#[test]
fn text_view_matches_the_painted_caret_and_hover_across_scroll_and_ime() {
    use xrack_layout::Point;
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::{GeometryHandle, Length};

    fn handle(view: &PreviewScene, name: &str) -> (GeometryHandle, xrack_layout::Rect) {
        let (scene, layout, _) = view.inspect_frame().unwrap();
        let i = scene
            .children
            .iter()
            .position(|n| n.element_id() == Some(name))
            .unwrap();
        (
            scene.children[i].geometry_handle().unwrap(),
            layout.children[i].bounds,
        )
    }

    fn check_caret(view: &PreviewScene, marked: &str) -> (f64, f64) {
        let (field, bounds) = handle(view, "field");
        let text = field.text_view();
        let caret = text.cursor_rectangle();
        let ime = view.ime_area().unwrap();
        assert_eq!(text.preedit_text(), marked);
        assert!(caret.valid(), "{caret:?}");
        let x = caret.min().x.0;
        let y = caret.min().y.0;
        assert!(
            (x - f64::from(ime.x - bounds.x)).abs() < 0.02,
            "{caret:?} {ime:?}"
        );
        assert!(
            (y - f64::from(ime.y - bounds.y)).abs() < 0.02,
            "{caret:?} {ime:?}"
        );
        assert!((caret.max().y.0 - y - f64::from(ime.height)).abs() < 0.02);
        (x, y)
    }

    let (a, b) = renderers();
    let instance = interpret_example("tests/ui/controls/control_states.xr")
        .create("TextSurfaceDemo")
        .unwrap();
    let mut cases = Vec::new();
    for (mut renderer, mut view) in [
        (
            a,
            PreviewScene::new(Box::new(control_states_ui::TextSurfaceDemo::new())),
        ),
        (b, PreviewScene::new(Box::new(instance))),
    ] {
        view.render_animated(&mut renderer).unwrap();
        view.click(Point { x: 43., y: 27. });
        view.render_animated(&mut renderer).unwrap();
        let initial = check_caret(&view, "");
        let (field, _) = handle(&view, "field");
        let value = field.text_view();
        assert_eq!(
            value.position_at(Length(initial.0), Length(initial.1 + 1.)),
            0
        );
        assert!(view.begin_text_composition(&mut renderer, 71));
        let mark = "一\n二\n👩‍💻\nالعربية\n五\n北京bei";
        assert!(view.update_text_composition(71, mark.to_owned()));
        view.render_animated(&mut renderer).unwrap();
        let scrolled = check_caret(&view, mark);
        assert_eq!(value.get_text(0, 100), "North\nSouth");
        assert_eq!(value.display_text(), format!("{mark}North\nSouth"));
        assert!(value.line_count() >= 7);
        assert!(value.position_to_rectangle(0).min().y.0 < 0.);
        assert_eq!(
            value.position_at(Length(scrolled.0), Length(scrolled.1 + 1.)),
            0
        );
        assert!(view.finish_text_composition(71, "北"));
        view.render_animated(&mut renderer).unwrap();
        let committed = check_caret(&view, "");
        assert_eq!(value.display_text(), "北North\nSouth");
        let caret = value.position_to_rectangle(3);
        assert_eq!((caret.min().x.0, caret.min().y.0), committed);
        let (guide, bounds) = handle(&view, "guide");
        let text = guide.text_view();
        let point = text.position_to_rectangle(2).min();
        assert_eq!(text.link_at(point.x, point.y), "#n");
        view.hover(Point {
            x: bounds.x + point.x.0 as f32,
            y: bounds.y + point.y.0 as f32 + 3.,
        });
        assert_eq!(text.hovered_link(), "#n");
        view.leave();
        assert_eq!(text.hovered_link(), "");
        cases.push((initial, scrolled, committed, point));
    }
    assert_eq!(cases[0], cases[1]);
}

#[test]
fn editor_scroll_replays_only_matching_glyphs_and_cell_borders() {
    use xrack_layout::{Point, TextPosition};
    use xrack_runtime::{Color, Length, Node, StyledText};
    let (mut cached, mut direct) = renderers();
    direct.text.set_editor_ink_enabled(false);
    let mut html = String::from("<table cellspacing='2' cellpadding='3' border='1' width='100%'>");
    for row in 0..32 {
        html.push_str(&format!(
            "<tr><td>R{row:04}</td><td><b>Field</b> {row}</td><td>文字 and <i>notes</i></td></tr>"
        ));
    }
    html.push_str("</table>");
    let mut scene = Node::new("Window", None);
    let mut editor = Node::new("TextArea", Some("body"));
    let grid = StyledText::from_html(&html).unwrap();
    editor.set_editable_styled_text(grid.clone());
    for (name, n) in [
        ("x", 7.),
        ("y", 9.),
        ("width", 418.),
        ("height", 217.),
        ("font-size", 16.),
        ("padding", 4.),
    ] {
        editor.set_property(name, Length(n).into());
    }
    editor.set_property("color", Color(0x152430ff).into());
    scene.children.push(editor);
    let mut input = Interaction::default();
    let base = cached.layout(&scene, Size::new(440., 240.));
    let target = input.accessibility_target(&scene, &base, &[0]).unwrap();
    let mut draw = |scene: &Node, input: &Interaction, scale: f32| {
        let render = |r: &mut Renderer| {
            r.snapshot(
                scene,
                (440. * scale) as u32,
                (240. * scale) as u32,
                scale,
                input,
            )
            .unwrap()
        };
        let a = render(&mut cached);
        let b = render(&mut direct);
        assert_eq!(a.layout, b.layout);
        assert_same_pixels(&a, &b);
        let stats = cached.text.editor_ink_stats();
        assert!(stats.retained_bytes <= 2 * 1024 * 1024);
        assert_eq!(direct.text.editor_ink_stats().replayed, 0);
        stats
    };
    for scale in [1., 1.5, 2.] {
        let mut hits = 0;
        for (i, y) in [
            12., 24., 36., 48., 36., 24., 12., 12.25, 12.5, 224., 236., 248., 700., 24.,
        ]
        .into_iter()
        .enumerate()
        {
            input.set_text_scroll(&target, Point { x: 0., y });
            let stats = draw(&scene, &input, scale);
            if i == 0 {
                hits = stats.replayed;
            }
            if i == 2 {
                assert!(
                    stats.replayed > hits,
                    "no retained ink at {scale}: {stats:?}"
                );
            }
        }
    }
    scene.children[0].set_property("color", Color(0xb81744ff).into());
    draw(&scene, &input, 1.);
    scene.children[0].set_property("width", Length(361.).into());
    draw(&scene, &input, 1.);
    input.set_text_scroll(&target, Point { x: 0., y: 36. });
    draw(&scene, &input, 1.);
    input.focus_target(&scene, &base, target);
    input.sync_editor(&scene);
    input.editor.as_mut().unwrap().set_selection(
        grid.text(),
        0,
        TextPosition {
            offset: grid.text().len(),
            trailing: true,
        },
    );
    draw(&scene, &input, 1.);
    input.clear_focus();
    let changed = StyledText::from_html(&html.replace("Field", "River")).unwrap();
    scene.children[0].set_editable_styled_text(changed);
    draw(&scene, &input, 1.);
    scene.children[0].set_property("transform-rotation", 0.11_f64.into());
    draw(&scene, &input, 1.);
}

#[test]
fn editor_resize_with_equal_width_words_matches_cold_mixed_script_geometry() {
    use xrack_layout::Rect;
    use xrack_renderer_wgpu::TextSystem;
    use xrack_runtime::{Length, Node, StyledText, TextWrap};

    let system = TextSystem::system().expect("editor fonts");
    let mut field = Node::new("TextArea", Some("notes"));
    field.set_property("font-size", Length(16.).into());
    field.set_property("padding", Length(0.).into());
    field.set_property("wrap", TextWrap::WordWrap.into());
    let mut source = String::new();
    for n in 0..72 {
        source.push_str(&format!("<p style='margin:0'>Boat {n:04} · <b>pier {:02}</b> route {:05} near 水面 مرحبا 👩‍💻</p>",n%8,n*7));
    }
    let original = StyledText::from_html(&source).unwrap();
    let edited = original.with_typed_text(1..2, "off", None).unwrap();
    let mut long = String::new();
    for n in 0..48 {
        long.push_str(&format!("<p style='margin:0'>Train {n:03} from <b>East</b> via north gate. The first ticket is for passenger {n:03} in the front carriage. Please arrive early at the station. Bring your card, maps and luggage.</p>"));
    }
    let wrapped = StyledText::from_html(&long).unwrap();
    for doc in [&original, &edited, &wrapped] {
        field.set_editable_styled_text(doc.clone());
        for width in [
            750., 362., 750., 331.0625, 286.5, 750., 249., 127.5, 91., 750., 368., 530., 497.,
            735., 534.,
        ] {
            let bounds = Rect::new(0., 0., width, 190.);
            let (warm, _) = system.text_area_caret(&field, bounds, None);
            let cold = TextSystem::system().expect("reference fonts");
            let (reference, _) = cold.text_area_caret(&field, bounds, None);
            assert!(warm == reference, "different reflow at width {width}");
            for i in 0..warm.lines.len() {
                let first = warm.visual_line(i).expect("warm visual row");
                let other = reference.visual_line(i).expect("cold visual row");
                assert_eq!(
                    first.graphemes(),
                    other.graphemes(),
                    "row {i} at width {width}"
                );
            }
        }
    }
}

#[test]
fn text_inspection_tracks_styled_caret_selection_ime_and_unseen_rows() {
    use xrack_layout::{Point, TextPosition, layout};
    use xrack_runtime::{InputType, Length, Node, StyledText};
    let (mut renderer, _) = renderers();
    let mut scene = Node::new("Window", None);
    let mut input = Interaction::default();
    let mut field = Node::new("TextArea", Some("notes"));
    let doc = StyledText::from_html(
        "<p><b>A👩‍💻</b> B</p><table><tr><td>列</td><td>١</td></tr></table><p>Tail</p>",
    )
    .unwrap();
    for (k, v) in [
        ("width", 260.),
        ("height", 30.),
        ("font-size", 18.),
        ("cursor-width", 2.),
    ] {
        field.set_property(k, Length(v).into());
    }
    field.set_editable_styled_text(doc.clone());
    field.set_property("document-revision", 8_i64.into());
    scene.children.push(field);
    let mut secret = Node::new("LineEdit", Some("password"));
    secret.set_property("input-type", InputType::Password.into());
    secret.set_property("text", "private value".to_owned().into());
    scene.children.push(secret);
    let frame = layout(&scene, Size::new(320., 180.), &mut renderer.text);
    let owner = input.accessibility_target(&scene, &frame, &[0]).unwrap();
    input.focus_target(&scene, &frame, owner.clone());
    input.sync_editor(&scene);
    let at = "A👩‍💻".len();
    input.editor.as_mut().unwrap().set_selection(
        doc.text(),
        at,
        TextPosition {
            offset: 1,
            trailing: false,
        },
    );
    let read = |input: &Interaction, skip, n| {
        renderer
            .text
            .inspect_text(&scene, &frame, input, &[0], skip, n)
            .unwrap()
    };
    let (page, key) = read(&input, 0, 1);
    assert_eq!(page.revision, 8);
    assert_eq!(page.selection, Some([at, 1]));
    assert_eq!(page.selection_utf16, Some([6, 1]));
    assert_eq!(page.caret.unwrap()[2], 2.);
    assert_eq!(page.tables, 1);
    assert!(page.items[0].marks.contains(&"bold"));
    let (next, k) = read(&input, 1, 3);
    assert_eq!(k, key);
    assert!(next.items.iter().any(|r| r.cell.is_some()));
    assert!(next.items.iter().any(|r| !r.visible));
    assert_eq!(
        renderer
            .text
            .inspect_text(&scene, &frame, &input, &[1], 0, 1)
            .unwrap_err(),
        "DENIED"
    );
    assert_eq!(
        renderer
            .text
            .inspect_text(&scene, &frame, &input, &[0], 0, 49)
            .unwrap_err(),
        "INVALID_ARGUMENT"
    );
    assert_eq!(input.text_scroll(&[0]), Point::default());
    assert!(input.begin_text_composition(&scene, 1));
    assert!(input.update_text_composition(&scene, 1, "中".into()));
    let (ime, new) = read(&input, 0, 1);
    assert_ne!(key, new);
    assert!(ime.composing);
    assert_eq!(ime.committed, page.committed);
    assert_eq!(ime.preedit, Some([1, 4]));
    assert_eq!(ime.displayed[0], doc.text().len() - "👩‍💻".len() + 3);
    assert_eq!(input.focused, Some(owner));
}

#[test]
fn touch_caret_handles_zoom_only_the_owning_editor_and_retire_with_it() {
    use xrack_layout::{Point, Rect, TextPosition, layout};
    use xrack_renderer_wgpu::TouchSelectionDrag;
    use xrack_runtime::{Color, InputType, Length, Node, StyledText};
    let (mut renderer, _) = renderers();
    let window = Rect::new(0., 0., 360., 260.);
    for kind in ["LineEdit", "TextArea"] {
        let mut scene = Node::new("Window", None);
        let mut field = Node::new(kind, Some("field"));
        for (k, v) in [
            ("x", 20.),
            ("y", 110.),
            ("width", 310.),
            ("height", 70.),
            ("padding", 8.),
            ("font-size", 20.),
            ("cursor-width", 3.),
            ("selection-handle-radius", 8.),
        ] {
            field.set_property(k, Length(v).into());
        }
        field.set_property("background", Color(0xffffffff).into());
        field.set_property("color", Color(0x111111ff).into());
        field.set_property("selection-handle-color", Color(0xe42951ff).into());
        field.set_property("selection-magnification", 2.0_f64.into());
        let doc = StyledText::from_html("<b>North</b> 中文 e\u{301} 👩‍💻 العربية").unwrap();
        let value = doc.text();
        field.set_property("text", value.to_owned().into());
        if kind == "TextArea" {
            field.set_property("styled-content", doc.clone().into());
        }
        scene.children.push(field);
        let plan = layout(&scene, Size::new(360., 260.), &mut renderer.text);
        let mut input = Interaction::default();
        let target = input.accessibility_target(&scene, &plan, &[0]).unwrap();
        input.focus_target(&scene, &plan, target.clone());
        input.sync_editor(&scene);
        input.editor.as_mut().unwrap().place_caret(
            value,
            TextPosition {
                offset: 4,
                trailing: false,
            },
            false,
        );
        input.set_touch_selection_handles(true);
        let handles = renderer.text.touch_selection_handles(&scene, &plan, &input);
        assert_eq!(handles.len(), 1);
        let knob = &handles[0];
        assert_eq!(knob.radius, 8.);
        assert!(knob.center.y > knob.caret.y);
        assert_eq!(
            renderer
                .text
                .editor_caret_rect(&mut input, &scene, &plan, false)
                .unwrap()
                .width,
            3.
        );
        let before = renderer.snapshot(&scene, 360, 260, 1., &input).unwrap();
        assert_eq!(
            before.pixel(knob.center.x.round() as u32, knob.center.y.round() as u32),
            Some([0xe4, 0x29, 0x51, 0xff])
        );
        assert!(
            TouchSelectionDrag::begin(&renderer.text, &mut input, &scene, &plan, knob.caret)
                .is_none()
        );
        let drag =
            TouchSelectionDrag::begin(&renderer.text, &mut input, &scene, &plan, knob.center)
                .unwrap();
        let lens = renderer
            .text
            .touch_magnifier_rect(&scene, &plan, &input, window)
            .unwrap();
        assert!(lens.y + lens.height < knob.center.y);
        let zoom = renderer.snapshot(&scene, 360, 260, 1., &input).unwrap();
        let mut ink = 0;
        let mut changed = 0;
        for y in lens.y.ceil() as u32 + 4..(lens.y + lens.height) as u32 - 4 {
            for x in lens.x.ceil() as u32 + 4..(lens.x + lens.width) as u32 - 4 {
                let c = zoom.pixel(x, y).unwrap();
                if c[0] < 100 && c[1] < 100 && c[2] < 100 {
                    ink += 1;
                }
                if before.pixel(x, y) != Some(c) {
                    changed += 1;
                }
            }
        }
        assert!(
            ink > 30 && changed > 30,
            "missing magnified text for {kind}: {ink}, {changed}"
        );
        input.set_floating_keyboard(Some(lens));
        let below = renderer
            .text
            .touch_magnifier_rect(&scene, &plan, &input, window)
            .unwrap();
        assert!(below.y > knob.center.y);
        input.set_floating_keyboard(Some(window));
        assert!(
            renderer
                .text
                .touch_magnifier_rect(&scene, &plan, &input, window)
                .is_none()
        );
        input.set_floating_keyboard(None);
        let moved = Point {
            x: knob.center.x - 28.,
            y: knob.center.y,
        };
        assert!(drag.update(&renderer.text, &mut input, &scene, &plan, moved));
        let edit = input.editor.as_ref().unwrap();
        assert!(edit.selection(value).is_empty());
        assert!(edit.caret(value) < 4);
        scene.children[0].set_property("selection-magnification", 1.0_f64.into());
        assert!(
            renderer
                .text
                .touch_magnifier_rect(&scene, &plan, &input, window)
                .is_none()
        );
        scene.children[0].set_property("selection-magnification", 1.8_f64.into());
        scene.children[0].set_property("document-revision", 1_i64.into());
        assert!(!drag.is_current(&input, &scene));
        assert!(!drag.update(&renderer.text, &mut input, &scene, &plan, knob.center));
        assert!(
            renderer
                .text
                .touch_selection_handles(&scene, &plan, &input)
                .is_empty()
        );
        input.sync_editor(&scene);
        input.set_touch_selection_handles(true);
        input.set_editor_window_active(false);
        input.set_editor_window_active(true);
        assert!(input.touch_selection_target().is_none());
        input.set_touch_selection_handles(true);
        assert!(input.begin_text_composition(&scene, 38));
        assert!(
            renderer
                .text
                .touch_selection_handles(&scene, &plan, &input)
                .is_empty()
        );
        input.cancel_text_composition_in(&scene, Some(38));
        scene.children[0].set_property("selection-handle-radius", Length(0.).into());
        input.set_touch_selection_handles(true);
        assert!(
            renderer
                .text
                .touch_selection_handles(&scene, &plan, &input)
                .is_empty()
        );
        if kind == "LineEdit" {
            scene.children[0].set_property("selection-handle-radius", Length(9.).into());
            scene.children[0].set_property("input-type", InputType::Password.into());
            assert!(
                renderer
                    .text
                    .touch_selection_handles(&scene, &plan, &input)
                    .is_empty()
            );
        }
    }
}

#[test]
fn text_view_custom_cursor_tint_and_visibility_leave_the_ime_anchor_in_place() {
    use xrack_layout::layout;
    use xrack_runtime::{Color, Length, Node};
    let (mut renderer, _) = renderers();
    for kind in ["TextArea", "LineEdit"] {
        let mut scene = Node::new("Window", None);
        let mut field = Node::new(kind, Some("field"));
        for (key, size) in [
            ("width", 260.),
            ("height", 62.),
            ("padding", 8.),
            ("font-size", 18.),
        ] {
            field.set_property(key, Length(size).into());
        }
        field.set_property("cursor-color", Color(0xff0044ff).into());
        field.set_property("text", "".to_owned().into());
        scene.children.push(field);
        let frame = layout(&scene, Size::new(300., 90.), &mut renderer.text);
        let mut input = Interaction::default();
        let target = input.accessibility_target(&scene, &frame, &[0]).unwrap();
        input.focus_target(&scene, &frame, target);
        input.sync_editor(&scene);
        input
            .editor
            .as_mut()
            .unwrap()
            .set_preedit("bei".to_owned(), Some((3, 3)));
        let initial = renderer
            .text
            .editor_ime_area(&mut input, &scene, &frame, true)
            .unwrap();
        let render = |renderer: &mut Renderer, scene: &Node| {
            let image = renderer.snapshot(scene, 600, 180, 2., &input).unwrap();
            image
                .rgba
                .chunks_exact(4)
                .filter(|p| p[0] > 205 && p[1] < 60 && p[2] < 135)
                .count()
        };
        let visible = render(&mut renderer, &scene);
        scene.children[0].set_property("cursor-visible", false.into());
        let hidden = render(&mut renderer, &scene);
        assert!(visible > 10, "{kind} lost cursor tint: {visible}");
        assert_eq!(hidden, 0, "{kind}");
        let current = renderer
            .text
            .editor_ime_area(&mut input, &scene, &frame, true)
            .unwrap();
        assert_eq!(initial, current, "{kind}");
    }
}

#[test]
fn styled_ime_uses_the_same_mixed_script_geometry_for_paint_and_candidate_anchor() {
    use xrack_layout::{TextPosition, layout};
    use xrack_runtime::{Color, Length, Node, StyledRun, StyledText, TextStyle};
    let (mut renderer, _) = renderers();
    let mut scene = Node::new("Window", None);
    let mut area = Node::new("TextArea", Some("body"));
    let source = "Wi 中文🙂 مرحبا e\u{301} after";
    let accent = TextStyle {
        bold: true,
        monospace: true,
        color: Some(Color(0xec1454ff)),
        ..Default::default()
    };
    let original = StyledText::from_runs(
        source,
        vec![StyledRun {
            start: 0,
            end: source.len(),
            style: accent,
        }],
    )
    .unwrap();
    area.set_property("text", source.to_string().into());
    area.set_property("styled-content", original.clone().into());
    for (key, value) in [("width", 390.), ("height", 155.), ("font-size", 19.)] {
        area.set_property(key, Length(value).into());
    }
    scene.children.push(area);
    let size = Size::new(400., 160.);
    let frame = layout(&scene, size, &mut renderer.text);
    let mut input = Interaction::default();
    let target = input.accessibility_target(&scene, &frame, &[0]).unwrap();
    input.focus_target(&scene, &frame, target);
    input.sync_editor(&scene);
    let start = source.find("中文").unwrap();
    let end = start + "中文".len();
    for mark in ["拼音", "👩‍💻", "العربية", "e\u{301}"] {
        let edit = input.editor.as_mut().unwrap();
        edit.set_selection(
            source,
            end,
            TextPosition {
                offset: start,
                trailing: false,
            },
        );
        edit.set_preedit(mark.into(), Some((mark.len(), mark.len())));
        let ime = renderer
            .text
            .editor_ime_area(&mut input, &scene, &frame, true)
            .unwrap();
        let preview = original.with_preedit(start..end, mark).unwrap();
        let mut committed = scene.clone();
        committed.children[0].set_property("text", preview.text().to_owned().into());
        committed.children[0].set_property("styled-content", preview.clone().into());
        let expected_frame = layout(&committed, size, &mut renderer.text);
        let mut reference = input.clone();
        let editor = reference.editor.as_mut().unwrap();
        editor.set_preedit(String::new(), None);
        editor.place_caret(
            preview.text(),
            TextPosition {
                offset: start + mark.len(),
                trailing: true,
            },
            false,
        );
        let expected = renderer
            .text
            .editor_ime_area(&mut reference, &committed, &expected_frame, true)
            .unwrap();
        assert_eq!(ime, expected, "{mark}");
        assert!(ime.width > 0. && ime.height > 0. && ime.x >= 0. && ime.y >= 0.);
        let pixels = renderer.snapshot(&scene, 400, 160, 1., &input).unwrap();
        let red = pixels
            .rgba
            .chunks_exact(4)
            .filter(|p| p[0] > 180 && p[1] < 75 && p[2] < 130)
            .count();
        assert!(red > 15, "lost text tint while composing {mark}");
        assert_eq!(scene.children[0].text("text"), Some(source));
        assert_eq!(
            scene.children[0].styled_text("styled-content"),
            Some(&original)
        );
    }
}

#[test]
fn ime_anchor_respects_the_visible_part_of_the_editor() {
    use xrack_layout::{TextEdit, TextPosition, layout};
    use xrack_renderer_wgpu::TextSystem;
    use xrack_runtime::{Length, Node};
    let mut text = TextSystem::system().unwrap();
    let mut root = Node::new("Window", None);
    let mut parent = Node::new("Rectangle", None);
    parent.set_property("clip", true.into());
    parent.set_property("width", Length(76.).into());
    parent.set_property("height", Length(25.).into());
    let mut field = Node::new("LineEdit", Some("field"));
    field.set_property("width", Length(352.).into());
    field.set_property("height", Length(42.).into());
    let value = "A long piece of text extending outside the clipped parent";
    field.set_property("text", value.to_owned().into());
    parent.children.push(field);
    root.children.push(parent);
    let frame = layout(&root, Size::new(380., 120.), &mut text);
    let mut input = Interaction::default();
    let target = input.accessibility_target(&root, &frame, &[0, 0]).unwrap();
    input.focus_target(&root, &frame, target);
    input.editor = Some(TextEdit::at_end(value));
    assert!(
        text.editor_ime_area(&mut input, &root, &frame, true)
            .is_none()
    );
    input
        .editor
        .as_mut()
        .unwrap()
        .place_caret(value, TextPosition::default(), false);
    let visible = text
        .editor_ime_area(&mut input, &root, &frame, true)
        .unwrap();
    assert!(visible.width > 0. && visible.height > 0.);
    assert!(visible.x + visible.width <= 76. && visible.y + visible.height <= 25.);
}

#[test]
fn pinned_band_is_pixel_stable_at_fractional_scroll_and_matches_both_backends() {
    use control_states_ui::BatchCells;
    let (mut a, mut b) = renderers();
    let mut compiled = BatchCells::new();
    compiled.set_pinned_rows(1);
    compiled.set_pinned_columns(1);
    let live = interpret_example("tests/ui/controls/control_states.xr")
        .create("BatchCells")
        .unwrap();
    live.set("pinned-rows", 1_i64.into()).unwrap();
    live.set("pinned-columns", 1_i64.into()).unwrap();
    fn frames(ui: impl Component, renderer: &mut Renderer) -> Vec<Snapshot> {
        let mut d = UiDriver::headless(ui, Size::new(460., 200.));
        let mut frames = Vec::new();
        let top = d.layout_at(&[0, 0]).unwrap().bounds;
        for delta in [0., 17.5, 200.] {
            if delta > 0. {
                assert!(d.scroll("grid", xrack_layout::Point { x: 0., y: delta }));
            }
            assert_eq!(d.layout_at(&[0, 0]).unwrap().bounds, top);
            frames.push(
                renderer
                    .snapshot_prepared(d.scene(), d.layout().clone(), 920, 400, 2., d.input())
                    .unwrap(),
            );
        }
        let band = |frame: &Snapshot, y: f32| {
            let y = (y * 2.) as usize;
            (y + 2..y + 66)
                .flat_map(|row| {
                    frame.rgba[row * 920 * 4..(row * 920 + 760) * 4]
                        .iter()
                        .copied()
                })
                .collect::<Vec<_>>()
        };
        for frame in &frames[1..] {
            assert!(
                band(&frames[0], top.y) == band(frame, top.y),
                "scrolled pixels leaked under pinned rows"
            );
            assert!(
                band(&frames[0], top.y + top.height) != band(frame, top.y + top.height),
                "scrolling rows did not advance"
            );
        }
        frames
    }
    for (left, right) in frames(compiled, &mut a).iter().zip(frames(live, &mut b)) {
        assert_same_pixels(left, &right);
    }
}

#[test]
fn formatted_clipboard_roundtrip_and_undo_in_both_engines() {
    use xrack_layout::{EditAction, Point};
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::{KeyModifiers, StyledText, Value};
    fn key(view: &mut PreviewScene, renderer: &mut Renderer, k: &str) {
        let event = KeyEvent {
            key: k.into(),
            modifiers: KeyModifiers {
                control: true,
                primary: true,
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(view.keyboard(renderer, &event, true), "{k}");
        view.keyboard(renderer, &event, false);
    }
    fn note(view: &PreviewScene) -> StyledText {
        view.inspect_frame().unwrap().0.children[0]
            .editable_styled_text()
            .unwrap()
            .clone()
    }
    let (a, b) = renderers();
    let ui = control_states_ui::FormattedEditorDemo::new();
    let live = interpret_example("tests/ui/controls/control_states.xr")
        .create("FormattedEditorDemo")
        .unwrap();
    let mut snapshots = Vec::new();
    for (mut renderer, mut view) in [
        (
            a,
            PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap())),
        ),
        (b, PreviewScene::new(Box::new(live.clone()))),
    ] {
        view.render_animated(&mut renderer).unwrap();
        let original = note(&view);
        view.click(Point { x: 200., y: 27. });
        key(&mut view, &mut renderer, "a");
        key(&mut view, &mut renderer, "v");
        let read = view.take_clipboard_request().unwrap();
        assert!(read.text.is_none() && view.wants_formatted_paste(read.id));
        assert!(!view.wants_formatted_paste(read.id + 1));
        let html = r##"<span style="color:#b53326;background-color:#ffeb9d"><b>North</b></span><br><a href="#east"><i>东</i></a>"##;
        let fragment = StyledText::from_html(html).unwrap();
        assert!(!view.finish_clipboard_with_html(read.id + 1, true, "North\r\n东", Some(html)));
        assert!(view.finish_clipboard_with_html(read.id, true, "North\r\n东", Some(html)));
        assert!(!view.finish_clipboard_with_html(read.id, true, "North\r\n东", Some(html)));
        view.render_animated(&mut renderer).unwrap();
        assert_eq!(note(&view), fragment);
        let (root, _, _) = view.inspect_frame().unwrap();
        let image = renderer
            .snapshot(root, 420, 248, 1., &Interaction::default())
            .unwrap();
        let red = image
            .rgba
            .chunks_exact(4)
            .take(420 * 60)
            .filter(|p| p[0] > 140 && p[1] < 100 && p[2] < 90)
            .count();
        assert!(
            red > 10,
            "styled foreground missing, found {red} red pixels"
        );
        let yellow = |snapshot: &Snapshot, start: usize, end: usize| {
            snapshot
                .rgba
                .chunks_exact(4)
                .skip(420 * start)
                .take(420 * (end - start))
                .filter(|p| p[0] > 245 && p[1] > 225 && p[1] < 245 && p[2] > 145 && p[2] < 170)
                .count()
        };
        let active = yellow(&image, 12, 120);
        assert!(active > 60, "missing editor highlight: {active}");
        assert!(
            yellow(&image, 190, 240) > 60,
            "missing styled label highlight"
        );
        snapshots.push(image);
        key(&mut view, &mut renderer, "a");
        let selected = view.snapshot_at_scale(&mut renderer, 1).unwrap();
        assert!(
            yellow(&selected, 12, 120) < active / 2,
            "the selection must cover the inline background"
        );
        assert!(
            yellow(&selected, 190, 240) > 60,
            "the unselected label must keep its highlight"
        );
        key(&mut view, &mut renderer, "c");
        let (copy, exported) = view.take_clipboard_request_with_html().unwrap();
        assert_eq!(copy.text.as_deref(), Some("North\n东"));
        assert_eq!(
            StyledText::from_clipboard_html(copy.text.as_deref().unwrap(), &exported.unwrap()),
            Some(fragment.clone())
        );
        key(&mut view, &mut renderer, "z");
        view.render_animated(&mut renderer).unwrap();
        assert_eq!(note(&view), original);
        view.replay_edit(true);
        view.render_animated(&mut renderer).unwrap();
        assert_eq!(note(&view), fragment);
        // An asynchronous paste belongs to the original selection.
        let restored = view.snapshot_at_scale(&mut renderer, 1).unwrap();
        assert!(yellow(&restored, 12, 120) > 60);
        key(&mut view, &mut renderer, "v");
        let pending = view.take_clipboard_request().unwrap();
        view.edit(EditAction::Left(false));
        assert!(!view.finish_clipboard_with_html(pending.id, true, "late", Some("<b>late</b>")));
        view.render_animated(&mut renderer).unwrap();
        assert_eq!(note(&view), fragment);
        key(&mut view, &mut renderer, "a");
        key(&mut view, &mut renderer, "v");
        let read = view.take_clipboard_request().unwrap();
        assert!(view.finish_clipboard_with_html(read.id, true, "plain", Some("<b>unrelated</b>")));
        view.render_animated(&mut renderer).unwrap();
        assert_eq!(note(&view), StyledText::from_plain_text("plain"));
        view.click(Point { x: 128., y: 152. });
        key(&mut view, &mut renderer, "a");
        key(&mut view, &mut renderer, "v");
        let read = view.take_clipboard_request().unwrap();
        assert!(!view.wants_formatted_paste(read.id));
        assert!(view.finish_clipboard_with_html(read.id, true, "raw", Some("<b>raw</b>")));
        view.render_animated(&mut renderer).unwrap();
        assert_eq!(
            view.inspect_frame().unwrap().0.children[1].editable_styled_text(),
            Some(&StyledText::from_plain_text("raw"))
        );
    }
    assert_same_pixels(&snapshots[0], &snapshots[1]);
    assert_eq!(ui.get_note(), StyledText::from_plain_text("plain"));
    assert_eq!(live.get("note").unwrap(), Value::StyledText(ui.get_note()));
}

#[test]
fn typography_script_pixels_and_font_sizes_agree_in_editors_and_styled_labels() {
    use xrack_runtime::{Color, Length, Node, StyledText, TextWrap};
    fn extent(image: &Snapshot, channel: usize) -> (usize, usize, usize) {
        let mut first = usize::MAX;
        let mut last = 0;
        let mut pixels = 0;
        for (i, p) in image.rgba.chunks_exact(4).enumerate() {
            if p[channel] > 145
                && p[(channel + 1) % 3] < 106
                && p[(channel + 2) % 3] < 106
                && p[3] > 160
            {
                first = first.min(i / 440);
                last = last.max(i / 440);
                pixels += 1;
            }
        }
        assert!(pixels > 10, "channel {channel} missing from the output");
        (first, last, pixels)
    }
    let (mut renderer, mut reference) = renderers();
    renderer.set_retained_styled_text_enabled(true);
    reference.set_retained_styled_text_enabled(false);
    let html = r#"<span style="font-family:'Arial';font-size:36px"><span style="color:#e31919">H</span><sup><span style="color:#18c619">H</span></sup><sub><span style="color:#1918da">H</span></sub></span>"#;
    for kind in ["StyledText", "TextArea", "TextEdit"] {
        let make = |source: &str| {
            let mut root = Node::new("Window", None);
            let mut field = Node::new(kind, Some("sample"));
            let document = StyledText::from_html(source).unwrap();
            if kind == "StyledText" {
                field.set_property("text", document.into());
            } else {
                field.set_editable_styled_text(document);
            }
            for (key, px) in [
                ("width", 440.),
                ("height", 128.),
                ("font-size", 16.),
                ("padding", 0.),
            ] {
                field.set_property(key, Length(px).into());
            }
            field.set_property("wrap", TextWrap::NoWrap.into());
            field.set_property("background", Color(0xffffffff).into());
            root.children.push(field);
            root
        };
        let render = |r: &mut Renderer, src: &str| {
            r.snapshot(&make(src), 440, 128, 1., &Interaction::default())
                .unwrap()
        };
        let big = render(&mut renderer, html);
        let red = extent(&big, 0);
        let up = extent(&big, 1);
        let down = extent(&big, 2);
        assert!(
            up.0 + 3 < down.0 && up.1 + 3 < down.1,
            "{kind} normal={red:?} raised={up:?} lowered={down:?}"
        );
        assert!(
            red.1 - red.0 > up.1 - up.0 && red.1 - red.0 > down.1 - down.0,
            "{kind} script size {red:?} {up:?} {down:?}"
        );
        let small = render(&mut renderer, &html.replace("36px", "20px"));
        assert!(
            extent(&small, 0).2 < red.2,
            "{kind} reused stale font-size geometry"
        );
        assert_same_pixels(&big, &render(&mut renderer, html));
        assert_same_pixels(&big, &render(&mut reference, html));
    }
}

#[test]
fn typography_large_run_drives_link_bounds_selection_and_native_ime_anchor() {
    use xrack_layout::{TextPosition, layout};
    use xrack_runtime::{Length, Node, StyledText};
    let (mut renderer, _) = renderers();
    let html = r##"First<br><a href="#middle"><span style="font-size:34px;font-family:serif">North</span></a><br>Last"##;
    let styled = StyledText::from_html(html).unwrap();
    let text = styled.text();
    let mut scene = Node::new("Window", None);
    let mut field = Node::new("TextArea", Some("edit"));
    field.set_editable_styled_text(styled.clone());
    for (key, px) in [
        ("width", 380.),
        ("height", 158.),
        ("font-size", 15.),
        ("padding", 5.),
    ] {
        field.set_property(key, Length(px).into());
    }
    scene.children.push(field);
    let frame = layout(&scene, Size::new(400., 164.), &mut renderer.text);
    let mut input = Interaction::default();
    let target = input.accessibility_target(&scene, &frame, &[0]).unwrap();
    input.focus_target(&scene, &frame, target.clone());
    input.sync_editor(&scene);
    let start = text.find("North").unwrap();
    let end = start + 5;
    let plan = renderer
        .text
        .text_area_layout(&scene.children[0], frame.children[0].bounds, text);
    assert!(plan.line_height_at(1) > plan.line_height_at(0) * 1.9);
    assert!((plan.line_top(2) - plan.line_height_at(0) - plan.line_height_at(1)).abs() < 0.05);
    let at = |offset| TextPosition {
        offset,
        trailing: false,
    };
    input
        .editor
        .as_mut()
        .unwrap()
        .set_selection(text, end, at(start));
    let bounds = renderer.text.editor_selection_rects(
        &scene.children[0],
        &frame.children[0],
        &input,
        &target,
    );
    let first = bounds.first().expect("visible selection");
    assert!((first.height - plan.line_height_at(1)).abs() < 0.1);
    let link = input
        .visible_text_links(&scene.children[0], &frame.children[0], &[0])
        .next()
        .unwrap()
        .1;
    assert!((link.height - plan.line_height_at(1)).abs() < 0.1);
    for mark in ["拼音", "مرحبا", "👩‍💻"] {
        input
            .editor
            .as_mut()
            .unwrap()
            .set_preedit(mark.to_string(), Some((mark.len(), mark.len())));
        let ime = renderer
            .text
            .editor_ime_area(&mut input, &scene, &frame, true)
            .unwrap();
        assert!(
            (ime.height - plan.line_height_at(1)).abs() < 0.1,
            "{mark}: {ime:?}"
        );
        assert!(
            (ime.y - plan.area.y - plan.line_top(1)).abs() < 0.1,
            "{mark}: {ime:?}"
        );
        assert_eq!(scene.children[0].editable_styled_text(), Some(&styled));
    }
}

#[test]
fn paragraph_alignment_and_heading_change_both_pixels_and_hit_regions() {
    use xrack_layout::layout;
    use xrack_runtime::{
        HeadingLevel, Length, Node, ParagraphFormat, StyledText, TextHorizontalAlignment,
    };
    let (mut renderer, _) = renderers();
    let original = StyledText::from_html(
        r##"<a href="#w"><span style="color:#df182a">WWW</span></a><br>body"##,
    )
    .unwrap();
    let aligned = original
        .with_paragraph_format(
            0..0,
            ParagraphFormat::Alignment(Some(TextHorizontalAlignment::Right)),
        )
        .unwrap();
    let heading = aligned
        .with_paragraph_format(0..0, ParagraphFormat::Heading(Some(HeadingLevel::H1)))
        .unwrap();
    assert!(std::ptr::eq(aligned.text(), original.text()));
    assert!(std::ptr::eq(aligned.runs(), original.runs()));
    assert!(std::ptr::eq(aligned.links(), original.links()));
    for kind in ["StyledText", "TextArea", "TextEdit"] {
        let mut root = Node::new("Window", None);
        let mut node = Node::new(kind, Some("sample"));
        for (key, px) in [
            ("width", 380.),
            ("height", 140.),
            ("font-size", 16.),
            ("padding", 4.),
        ] {
            node.set_property(key, Length(px).into());
        }
        if kind == "StyledText" {
            node.set_property("selectable", true.into());
        }
        root.children.push(node);
        let input = Interaction::default();
        let mut render = |value: &StyledText| {
            if kind == "StyledText" {
                root.children[0].set_property("text", value.clone().into());
            } else {
                root.children[0].set_editable_styled_text(value.clone());
            }
            let plan = layout(&root, Size::new(380., 140.), &mut renderer.text);
            let rect = input
                .visible_text_links(&root.children[0], &plan.children[0], &[0])
                .next()
                .unwrap()
                .1;
            let image = renderer.snapshot(&root, 380, 140, 1., &input).unwrap();
            let red: Vec<_> = image
                .rgba
                .chunks_exact(4)
                .enumerate()
                .filter(|(_, p)| p[0] > 158 && p[1] < 90 && p[2] < 110 && p[3] > 160)
                .map(|(i, _)| (i % 380, i / 380))
                .collect();
            assert!(red.len() > 20, "{kind}, no visible red text");
            assert!(
                red.iter().all(|(x, y)| *x as f32 >= rect.x - 2.
                    && *x as f32 <= rect.x + rect.width + 2.
                    && *y as f32 >= rect.y - 2.
                    && *y as f32 <= rect.y + rect.height + 2.),
                "{kind} {rect:?}"
            );
            (image, rect)
        };
        let (before, left) = render(&original);
        let (_, right) = render(&aligned);
        let (_, large) = render(&heading);
        assert!(
            right.x > left.x + 225. && (right.width - left.width).abs() < 1.0,
            "{kind} {left:?} {right:?}"
        );
        assert!(
            large.height > right.height * 1.6 && large.width > right.width * 1.5,
            "{kind} {right:?} {large:?}"
        );
        let (after, restored) = render(&original);
        assert_eq!(left, restored);
        assert_same_pixels(&before, &after);
    }
}

#[test]
fn structured_lists_marker_changes_repaint_a_gutter_outside_the_link_text() {
    use xrack_runtime::{Color, Length, Node, ParagraphFormat, StyledText};
    let (mut retained, mut reference) = renderers();
    retained.set_retained_styled_text_enabled(true);
    reference.set_retained_styled_text_enabled(false);
    let source=StyledText::from_html(r##"<ul><li class="unchecked"><a href="#note"><span style="color:#d61f24">North</span></a></li></ul>"##).unwrap();
    let done = source
        .with_paragraph_format(0..0, ParagraphFormat::ToggleTask)
        .unwrap();
    let deeper = done
        .with_paragraph_format(0..0, ParagraphFormat::IndentList)
        .unwrap();
    for kind in ["StyledText", "TextArea", "TextEdit"] {
        let mut root = Node::new("Window", None);
        let mut node = Node::new(kind, Some("sample"));
        for (key, px) in [
            ("width", 320.),
            ("height", 96.),
            ("font-size", 26.),
            ("padding", 4.),
        ] {
            node.set_property(key, Length(px).into());
        }
        node.set_property("background", Color(0xffffffff).into());
        node.set_property("color", Color(0x2015d8ff).into());
        if kind == "StyledText" {
            node.set_property("selectable", true.into());
        }
        root.children.push(node);
        let input = Interaction::default();
        let mut render = |r: &mut Renderer, value: &StyledText| {
            if kind == "StyledText" {
                root.children[0].set_property("text", value.clone().into());
            } else {
                root.children[0].set_editable_styled_text(value.clone());
            }
            let plan = xrack_layout::layout(&root, Size::new(320., 96.), &mut r.text);
            let link = input
                .visible_text_links(&root.children[0], &plan.children[0], &[0])
                .next()
                .unwrap()
                .1;
            let image = r.snapshot(&root, 320, 96, 1., &input).unwrap();
            let blue: Vec<_> = image
                .rgba
                .chunks_exact(4)
                .enumerate()
                .filter(|(_, p)| p[2] > 140 && p[0] < 106 && p[1] < 106 && p[3] > 160)
                .map(|(i, _)| i % 320)
                .collect();
            assert!(
                blue.len() > 8 && blue.iter().all(|&x| (x as f32) < link.x),
                "{kind}, {link:?}, {} marker pixels",
                blue.len()
            );
            (image, link)
        };
        let (before, normal) = render(&mut retained, &source);
        let (checked, same) = render(&mut retained, &done);
        assert!(before.rgba != checked.rgba, "{kind} stale task state");
        assert_eq!(normal, same);
        let (nested, shifted) = render(&mut retained, &deeper);
        assert!(
            shifted.x > normal.x + 26. && (shifted.width - normal.width).abs() < 0.5,
            "{kind} {normal:?} {shifted:?}"
        );
        assert_same_pixels(&nested, &render(&mut reference, &deeper).0);
        assert_same_pixels(&before, &render(&mut retained, &source).0);
    }
}

#[test]
fn floating_images_paint_and_hit_their_own_rectangle_after_scrolling_and_reflow() {
    use xrack_runtime::{Color, ImageAsset, Length, LoadedImage, Node, StyledText, TextWrap};
    let (mut retained, mut clean) = renderers();
    retained.set_retained_styled_text_enabled(true);
    clean.set_retained_styled_text_enabled(false);
    let asset =
        ImageAsset::Loaded(LoadedImage::from_rgba8([1, 1], vec![222, 36, 24, 255]).unwrap());
    for kind in ["StyledText", "TextArea", "TextEdit"] {
        let mut root = Node::new("Window", None);
        let mut field = Node::new(kind, Some("field"));
        for (key, value) in [
            ("width", 248.),
            ("height", 126.),
            ("font-size", 15.),
            ("padding", 0.),
        ] {
            field.set_property(key, Length(value).into());
        }
        field.set_property("color", Color(0x101010ff).into());
        field.set_property("background", Color(0xffffffff).into());
        field.set_property("wrap", TextWrap::WordWrap.into());
        if kind == "StyledText" {
            field.set_property("selectable", true.into());
        }
        root.children.push(field);
        for (side, width) in [("left", 248.), ("right", 220.), ("left", 248.)] {
            let markup = format!(
                "<p style='margin:0'><a href='#west'><img src='p' alt='Map' width='58' height='76' style='float:{side}'></a>{}</p>",
                "East side of the bay 北. ".repeat(12)
            );
            let doc =
                StyledText::from_html_with_inline_images(&markup, |_| Ok(asset.clone())).unwrap();
            let node = &mut root.children[0];
            node.set_property("width", Length(width).into());
            if kind == "StyledText" {
                node.set_property("text", doc.into());
            } else {
                node.set_editable_styled_text(doc);
            }
            let plan = xrack_layout::layout(&root, Size::new(248., 126.), &mut retained.text);
            let mut input = Interaction::default();
            for scroll in [0., 34.] {
                if scroll > 0. {
                    if kind == "StyledText" {
                        continue;
                    }
                    let target = input.text_link_target(&root, &plan, &[0], 0).unwrap();
                    input.set_text_scroll(&target, xrack_layout::Point { x: 0., y: scroll });
                }
                let links = input
                    .visible_text_links(&root.children[0], &plan.children[0], &[0])
                    .collect::<Vec<_>>();
                assert_eq!(links.len(), 1, "{kind} {side} {scroll}: {links:?}");
                let (id, r) = links[0];
                assert_eq!(id, 0);
                let expected_x = if side == "left" {
                    0.
                } else {
                    width as f32 - 58.
                };
                assert!(
                    (r.x - expected_x).abs() < 1.5
                        && (r.width - 58.).abs() < 1.
                        && (r.height + scroll - 76.).abs() < 1.5,
                    "{kind} {side} {scroll}: {r:?}"
                );
                let p = xrack_layout::Point {
                    x: r.x + 8.,
                    y: r.y + r.height - 7.,
                };
                let hit = input.target_at(&root, &plan, p).unwrap();
                assert_eq!(hit.text_link_index(), Some(0), "{kind} {side} {scroll}");
                let image = retained.snapshot(&root, 248, 126, 1., &input).unwrap();
                assert_same_pixels(
                    &image,
                    &clean.snapshot(&root, 248, 126, 1., &input).unwrap(),
                );
                let mut count = 0;
                for (index, pixel) in image.rgba.as_chunks::<4>().0.iter().enumerate() {
                    if pixel[0] > 170 && pixel[1] < 75 && pixel[2] < 65 {
                        let x = (index % 248) as f32;
                        let y = (index / 248) as f32;
                        assert!(
                            x >= r.x - 1.
                                && x <= r.x + r.width + 1.
                                && y >= r.y - 1.
                                && y <= r.y + r.height + 1.,
                            "{kind} {side} {scroll} pixel outside link {x} {y} {r:?}"
                        );
                        count += 1;
                    }
                }
                let expected = r.width * r.height;
                assert!(
                    (count as f32 - expected).abs() < expected * 0.08,
                    "{kind} {side} {scroll}: {count} instead of {expected}"
                );
            }
        }
    }
}

#[test]
fn inline_image_pixels_hit_targets_and_cache_replacement_agree_in_rtl_and_ltr() {
    use xrack_runtime::{
        Color, ImageAsset, InlineImage, Length, LoadedImage, Node, StyledImage, StyledText,
    };
    let (mut retained, mut reference) = renderers();
    retained.set_retained_styled_text_enabled(true);
    reference.set_retained_styled_text_enabled(false);
    let asset = |rgba: [u8; 4]| {
        ImageAsset::Loaded(LoadedImage::from_rgba8([2, 2], rgba.repeat(4)).unwrap())
    };
    for (prefix, suffix) in [("北👩‍💻", "East"), ("شرق", "غرب")] {
        let source = format!(
            r##"{prefix}<a href="#map"><img src="local" alt="Leaf" width="39" height="44"></a>{suffix}"##
        );
        let red =
            StyledText::from_html_with_inline_images(&source, |_| Ok(asset([239, 28, 27, 255])))
                .unwrap();
        let green = red
            .with_inline_images(vec![StyledImage {
                start: prefix.len(),
                image: InlineImage::new(asset([12, 201, 25, 255]).into(), "Map", 66., 28.).unwrap(),
            }])
            .unwrap();
        assert!(std::ptr::eq(red.text(), green.text()) && std::ptr::eq(red.runs(), green.runs()));
        for kind in ["StyledText", "TextArea", "TextEdit"] {
            let mut root = Node::new("Window", None);
            let mut node = Node::new(kind, Some("sample"));
            for (key, px) in [
                ("width", 380.),
                ("height", 112.),
                ("font-size", 19.),
                ("padding", 6.),
            ] {
                node.set_property(key, Length(px).into());
            }
            node.set_property("background", Color(0xffffffff).into());
            node.set_property("color", Color(0x303030ff).into());
            if kind == "StyledText" {
                node.set_property("selectable", true.into());
            }
            root.children.push(node);
            let input = Interaction::default();
            let mut render = |r: &mut Renderer, value: &StyledText, channel: usize| {
                if kind == "StyledText" {
                    root.children[0].set_property("text", value.clone().into());
                } else {
                    root.children[0].set_editable_styled_text(value.clone());
                }
                let plan = xrack_layout::layout(&root, Size::new(380., 112.), &mut r.text);
                let link = input
                    .visible_text_links(&root.children[0], &plan.children[0], &[0])
                    .next()
                    .unwrap()
                    .1;
                let image = r.snapshot(&root, 380, 112, 1., &input).unwrap();
                let picture = &value.inline_images()[0].image;
                assert!(
                    (link.width - picture.width()).abs() < 0.8,
                    "{kind} {prefix} {link:?}"
                );
                assert!(link.height >= picture.height(), "{kind} {prefix} {link:?}");
                let colored: Vec<_> = image
                    .rgba
                    .chunks_exact(4)
                    .enumerate()
                    .filter(|(_, p)| {
                        p[channel] > 163
                            && p[(channel + 1) % 3] < 82
                            && p[(channel + 2) % 3] < 82
                            && p[3] > 180
                    })
                    .map(|(i, _)| ((i % 380) as f32, (i / 380) as f32))
                    .collect();
                let expected = picture.width() * picture.height();
                assert!(
                    (colored.len() as f32 - expected).abs() < 0.12 * expected,
                    "{kind} {prefix}, {} colored pixels vs {expected}",
                    colored.len()
                );
                assert!(
                    colored.iter().all(|&(x, y)| x >= link.x - 1.5
                        && x <= link.x + link.width + 1.5
                        && y >= link.y - 1.5
                        && y <= link.y + link.height + 1.5),
                    "{kind} {prefix}, pixels outside {link:?}"
                );
                image
            };
            let original = render(&mut retained, &red, 0);
            let replaced = render(&mut retained, &green, 1);
            assert_same_pixels(&replaced, &render(&mut reference, &green, 1));
            assert_same_pixels(&original, &render(&mut retained, &red, 0));
        }
    }
}

#[test]
fn paragraph_direction_moves_mixed_script_links_and_restores_previous_pixels() {
    use xrack_runtime::{LayoutDirection, Length, Node, ParagraphFormat, StyledText};
    let source=StyledText::from_html(r##"<a href="#a"><span style="color:#dc1717">ABC</span></a> 12 <a href="#b"><span style="color:#2020df">شرق</span></a>"##).unwrap();
    let rtl = source
        .with_paragraph_format(
            0..0,
            ParagraphFormat::Direction(Some(LayoutDirection::RightToLeft)),
        )
        .unwrap();
    let (mut retained, mut clean) = renderers();
    for kind in ["StyledText", "TextArea", "TextEdit"] {
        let mut root = Node::new("Window", None);
        let mut node = Node::new(kind, Some("text"));
        for (key, n) in [
            ("width", 380.),
            ("height", 96.),
            ("font-size", 24.),
            ("padding", 4.),
        ] {
            node.set_property(key, Length(n).into());
        }
        if kind == "StyledText" {
            node.set_property("selectable", true.into());
        }
        root.children.push(node);
        let input = Interaction::default();
        let mut draw = |r: &mut Renderer, document: &StyledText| {
            if kind == "StyledText" {
                root.children[0].set_property("text", document.clone().into());
            } else {
                root.children[0].set_editable_styled_text(document.clone());
            }
            let plan = xrack_layout::layout(&root, Size::new(380., 96.), &mut r.text);
            let links = input
                .visible_text_links(&root.children[0], &plan.children[0], &[0])
                .collect::<Vec<_>>();
            let bounds = |id| links.iter().find(|(index, _)| *index == id).unwrap().1;
            let image = r.snapshot(&root, 380, 96, 1., &input).unwrap();
            for (channel, rect) in [(0, bounds(0)), (2, bounds(1))] {
                let pixels = image
                    .rgba
                    .chunks_exact(4)
                    .enumerate()
                    .filter(|(_, p)| {
                        p[channel] > 153
                            && p[(channel + 1) % 3] < 92
                            && p[(channel + 2) % 3] < 92
                            && p[3] > 160
                    })
                    .map(|(i, _)| (i % 380) as f32)
                    .collect::<Vec<_>>();
                assert!(pixels.len() > 14, "{kind}, channel {channel}");
                assert!(
                    pixels
                        .iter()
                        .all(|&x| x >= rect.x - 2.5 && x <= rect.x + rect.width + 2.5),
                    "{kind}, {channel}, {rect:?}"
                );
            }
            (image, bounds(0).x, bounds(1).x)
        };
        let (before, a, b) = draw(&mut retained, &source);
        assert!(a < b, "{kind}: {a}, {b}");
        let (after, a, b) = draw(&mut retained, &rtl);
        assert!(a > b && a > 250., "{kind}: {a}, {b}");
        assert_same_pixels(&after, &draw(&mut clean, &rtl).0);
        assert_same_pixels(&before, &draw(&mut retained, &source).0);
    }
}

#[test]
fn rich_table_link_bounds_follow_columns_rows_and_asset_baselines() {
    use xrack_runtime::{ImageAsset, Length, LoadedImage, Node, StyledText, TableOperation};
    let (mut retained, mut clean) = renderers();
    let source=StyledText::from_html_with_inline_images(
        r##"<table><tr><th><a href="#item">Item</a></th><th><a href="#count">Count</a></th></tr><tr><td><a href="#map"><img src="map" width="48" height="38" alt="Leaf"></a></td><td><a href="#north">北</a></td></tr></table>"##,
        |_|Ok(ImageAsset::Loaded(LoadedImage::from_rgba8([2,2],[242,17,23,255].repeat(4)).unwrap()))).unwrap();
    let at = source.text().find("Item").unwrap();
    let wider = source
        .edit_table(at, TableOperation::InsertColumn)
        .unwrap()
        .document;
    let taller = source
        .edit_table(at, TableOperation::InsertRow)
        .unwrap()
        .document;
    for kind in ["StyledText", "TextArea", "TextEdit"] {
        let mut root = Node::new("Window", None);
        let mut node = Node::new(kind, Some("schedule"));
        for (key, n) in [
            ("width", 420.),
            ("height", 252.),
            ("font-size", 19.),
            ("padding", 0.),
        ] {
            node.set_property(key, Length(n).into());
        }
        if kind == "StyledText" {
            node.set_property("selectable", true.into());
        }
        root.children.push(node);
        let input = Interaction::default();
        let mut draw = |r: &mut Renderer, value: &StyledText| {
            if kind == "StyledText" {
                root.children[0].set_property("text", value.clone().into());
            } else {
                root.children[0].set_editable_styled_text(value.clone());
            }
            let plan = xrack_layout::layout(&root, Size::new(420., 252.), &mut r.text);
            let links = input
                .visible_text_links(&root.children[0], &plan.children[0], &[0])
                .collect::<Vec<_>>();
            let pos = |i| links.iter().find(|(n, _)| *n == i).unwrap().1;
            let (item, count, map, north) = (pos(0), pos(1), pos(2), pos(3));
            assert!(
                item.x < count.x && map.x < north.x && item.y < map.y,
                "{kind} {links:?}"
            );
            assert!(
                (item.y - count.y).abs() < 0.1 && (map.y - north.y).abs() < 0.1,
                "{kind} {links:?}"
            );
            assert!(
                (item.x - map.x).abs() < 0.1 && (count.x - north.x).abs() < 0.1,
                "{kind} {links:?}"
            );
            let frame = r.snapshot(&root, 420, 252, 1., &input).unwrap();
            let pixels = frame
                .rgba
                .chunks_exact(4)
                .enumerate()
                .filter(|(_, p)| p[0] > 175 && p[1] < 66 && p[2] < 66 && p[3] > 180)
                .map(|(i, _)| ((i % 420) as f32, (i / 420) as f32))
                .collect::<Vec<_>>();
            assert!(
                (1600..2000).contains(&pixels.len()),
                "{kind} {}",
                pixels.len()
            );
            assert!(pixels.iter().all(|&(x, y)| x >= map.x - 1.
                && x < map.x + map.width + 1.
                && y >= map.y - 1.
                && y < map.y + map.height + 1.));
            (frame, north)
        };
        let (normal, north) = draw(&mut retained, &source);
        let (expanded, right) = draw(&mut retained, &wider);
        assert!(right.x > north.x + 28.);
        assert_same_pixels(&expanded, &draw(&mut clean, &wider).0);
        let (added, below) = draw(&mut retained, &taller);
        assert!(below.y > north.y + 18.);
        assert_same_pixels(&added, &draw(&mut clean, &taller).0);
        assert_same_pixels(&normal, &draw(&mut retained, &source).0);
    }
}

#[test]
fn rich_table_nested_cell_link_bounds_and_transformed_runs_survive_reuse() {
    use xrack_runtime::{Length, Node, StyledText, TextWrap};
    let (mut retained, mut fresh) = renderers();
    let source = r##"<table width="100%" border="1" cellpadding="5"><tr><td width="70%" bgcolor="#ecf6fe"><p>First</p><table width="100%" cellpadding="3" cellspacing="2"><tr><td bgcolor="#fce628"><a href="#left"><span style="text-transform:uppercase;text-decoration:overline">Straße</span></a></td><td valign="bottom"><a href="#right">B</a></td></tr></table>end</td><td valign="middle"><a href="#outside">Far</a></td></tr></table>"##;
    let styled = StyledText::from_html(source).unwrap();
    let caps = StyledText::from_html(
        &source
            .replace("text-transform:uppercase;", "")
            .replace("Straße", "STRASSE"),
    )
    .unwrap();
    let original = StyledText::from_html(&source.replace("text-transform:uppercase;", "")).unwrap();
    let undecorated =
        StyledText::from_html(&source.replace(";text-decoration:overline", "")).unwrap();
    for kind in ["TextArea", "TextEdit", "StyledText"] {
        let mut root = Node::new("Window", None);
        let mut item = Node::new(kind, Some("note"));
        item.set_property("font-size", Length(16.).into());
        item.set_property("padding", Length(0.).into());
        item.set_property("height", Length(384.).into());
        item.set_property("wrap", TextWrap::WordWrap.into());
        if kind == "StyledText" {
            item.set_property("selectable", true.into());
        }
        root.children.push(item);
        let input = Interaction::default();
        let mut draw = |renderer: &mut Renderer, doc: &StyledText, width: u32| {
            let field = &mut root.children[0];
            field.set_property("width", Length(f64::from(width)).into());
            if kind == "StyledText" {
                field.set_property("text", doc.clone().into());
            } else {
                field.set_editable_styled_text(doc.clone());
            }
            let layout =
                xrack_layout::layout(&root, Size::new(width as f32, 384.), &mut renderer.text);
            let links = input
                .visible_text_links(&root.children[0], &layout.children[0], &[0])
                .collect::<Vec<_>>();
            let first = |n| links.iter().find(|(i, _)| *i == n).unwrap().1;
            let (left, right, outer) = (first(0), first(1), first(2));
            assert!(
                left.x + left.width <= right.x + 1. && right.x + right.width <= outer.x + 1.,
                "{kind} {links:?}"
            );
            let frame = renderer.snapshot(&root, width, 384, 1., &input).unwrap();
            for tint in [[236u8, 246, 254], [252, 230, 40]] {
                assert!(
                    frame
                        .rgba
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|p| p[..3].iter().zip(tint).all(|(a, b)| a.abs_diff(b) < 4))
                        .count()
                        > 80,
                    "{kind} {tint:?}"
                );
            }
            (frame, left)
        };
        let painted = StyledText::from_html(&source
            .replace("cellspacing=\"2\"", "style=\"border-collapse:collapse\"")
            .replace("bgcolor=\"#fce628\"", "bgcolor=\"#fce628\" style=\"border-right:5px double #ff00ff;border-top:3px dashed #0b46d3\"")
        ).unwrap();
        let edges = draw(&mut retained, &painted, 400).0;
        assert_same_pixels(&edges, &draw(&mut fresh, &painted, 400).0);
        for ink in [[255u8, 0, 255], [11, 70, 211]] {
            assert!(
                edges
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| p[..3].iter().zip(ink).all(|(a, b)| a.abs_diff(b) < 6))
                    .count()
                    > 8,
                "{kind} {ink:?}"
            );
        }
        let (wide, a) = draw(&mut retained, &styled, 400);
        assert_ne!(edges.rgba, wide.rgba);
        let (_, b) = draw(&mut fresh, &caps, 400);
        assert!((a.width - b.width).abs() < 0.5, "{kind} {a:?} {b:?}");
        assert_ne!(wide.rgba, draw(&mut retained, &original, 400).0.rgba);
        assert_ne!(wide.rgba, draw(&mut retained, &undecorated, 400).0.rgba);
        let (small, _) = draw(&mut retained, &styled, 230);
        assert_same_pixels(&small, &draw(&mut fresh, &styled, 230).0);
        assert_same_pixels(&wide, &draw(&mut retained, &styled, 400).0);
    }
}

#[test]
fn rich_table_wrapped_links_merged_background_and_quote_follow_live_layout() {
    use xrack_runtime::{Length, Node, StyledText, TextWrap};
    let (mut retained, mut fresh) = renderers();
    let source=StyledText::from_html(r##"<blockquote><p style="text-indent:12px;line-height:150%;background-color:#9ff771">Along the river</p></blockquote><hr><table width="100%" border="2" cellpadding="5" cellspacing="2"><tr><td colspan="2" bgcolor="#ffd150"><a href="#top">Name</a></td></tr><tr><td width="45%"><a href="#far">one two three four five six seven eight nine ten</a></td><td><a href="#side">Side</a></td></tr></table>"##).unwrap();
    for kind in ["StyledText", "TextArea", "TextEdit"] {
        let mut root = Node::new("Window", None);
        let mut field = Node::new(kind, Some("table"));
        field.set_property("font-size", Length(16.).into());
        field.set_property("padding", Length(0.).into());
        field.set_property("height", Length(460.).into());
        field.set_property("wrap", TextWrap::WordWrap.into());
        if kind == "StyledText" {
            field.set_property("text", source.clone().into());
            field.set_property("selectable", true.into());
        } else {
            field.set_editable_styled_text(source.clone());
        }
        root.children.push(field);
        let input = Interaction::default();
        let mut render = |r: &mut Renderer, width: u32| {
            root.children[0].set_property("width", Length(width as f64).into());
            let layout = xrack_layout::layout(&root, Size::new(width as f32, 460.), &mut r.text);
            let links = input
                .visible_text_links(&root.children[0], &layout.children[0], &[0])
                .collect::<Vec<_>>();
            let top = links.iter().find(|(n, _)| *n == 0).unwrap().1;
            let side = links.iter().find(|(n, _)| *n == 2).unwrap().1;
            let mut bottom = 0.0f32;
            for (_, part) in links.iter().filter(|(n, _)| *n == 1) {
                assert!(
                    part.y > top.y && part.x + part.width <= side.x + 1.,
                    "{kind} {links:?}"
                );
                bottom = bottom.max(part.y + part.height);
            }
            assert!(bottom > side.y);
            let shot = r.snapshot(&root, width, 460, 1., &input).unwrap();
            for target in [[159u8, 247, 113], [255, 209, 80]] {
                let hits = shot
                    .rgba
                    .chunks_exact(4)
                    .filter(|p| {
                        p.iter()
                            .take(3)
                            .zip(target)
                            .all(|(b, c)| b.abs_diff(c) <= 3)
                    })
                    .count();
                assert!(hits > 160, "{kind} {target:?} {hits}");
            }
            (shot, bottom)
        };
        let (wide, a) = render(&mut retained, 420);
        let (narrow, b) = render(&mut retained, 208);
        assert!(b > a, "{kind} wide={a}, narrow={b}");
        assert_same_pixels(&narrow, &render(&mut fresh, 208).0);
        assert_same_pixels(&wide, &render(&mut retained, 420).0);
    }
}

#[test]
fn label_justification_stretches_soft_breaks_only_and_repositions_cached_runs() {
    use xrack_runtime::{Length, Node, StyledText, TextHorizontalAlignment as Align, TextWrap};
    let (mut retained, mut fresh) = renderers();
    let input = Interaction::default();
    for kind in ["Text", "Label", "StyledText"] {
        let mut scene = Node::new("Window", None);
        let mut label = Node::new(kind, None);
        label.set_property("font-size", Length(20.).into());
        label.set_property("height", Length(160.).into());
        label.set_property("wrap", TextWrap::WordWrap.into());
        scene.children.push(label);
        let mut draw = |r: &mut Renderer, content: &str, alignment: Align, width: u32| {
            let item = &mut scene.children[0];
            item.set_property("width", Length(width.into()).into());
            item.set_property("horizontal-alignment", alignment.into());
            if kind == "StyledText" {
                item.set_property("text", StyledText::from_plain_text(content).into());
            } else {
                item.set_property("text", content.to_owned().into());
            }
            r.snapshot(&scene, width, 160, 1., &input).unwrap()
        };
        let fixed = "AB CD  \nAB CD ";
        assert_same_pixels(
            &draw(&mut retained, fixed, Align::Left, 115),
            &draw(&mut retained, fixed, Align::Justify, 115),
        );
        let soft = "AB CD MMMMMMMMMMMM";
        let natural = draw(&mut retained, soft, Align::Left, 115);
        let wide = draw(&mut retained, soft, Align::Justify, 115);
        let right_changed = (0..28).any(|y| {
            let edge = y * 115 * 4 + 90 * 4..(y + 1) * 115 * 4;
            natural.rgba[edge.clone()] != wide.rgba[edge]
        });
        assert!(
            right_changed,
            "last word stayed at its natural position in {kind}"
        );
        assert_same_pixels(
            &draw(&mut retained, soft, Align::Justify, 96),
            &draw(&mut fresh, soft, Align::Justify, 96),
        );
        assert_same_pixels(&wide, &draw(&mut retained, soft, Align::Justify, 115));
    }
}

#[test]
fn opentype_spacing_moves_following_link_and_invalidates_retained_ink() {
    use xrack_runtime::{Length, Node, StyledText};
    let (mut retained, mut fresh) = renderers();
    let original =
        StyledText::from_html(r##"<span>AV North</span><a href="#map">map</a>"##).unwrap();
    let spaced=StyledText::from_html(r##"<span style="letter-spacing:2px;word-spacing:5px">AV North</span><a href="#map">map</a>"##).unwrap();
    let features=StyledText::from_html(r##"<span style="font-feature-settings:'kern' off;font-weight:600;font-variation-settings:'wght' 650">AV North</span><a href="#map">map</a>"##).unwrap();
    for kind in ["StyledText", "TextArea", "TextEdit"] {
        let mut root = Node::new("Window", None);
        let mut field = Node::new(kind, Some("detail"));
        for (k, n) in [
            ("width", 360.),
            ("height", 100.),
            ("font-size", 26.),
            ("padding", 0.),
        ] {
            field.set_property(k, Length(n).into());
        }
        if kind == "StyledText" {
            field.set_property("selectable", true.into());
        }
        root.children.push(field);
        let input = Interaction::default();
        let mut draw = |r: &mut Renderer, v: &StyledText| {
            if kind == "StyledText" {
                root.children[0].set_property("text", v.clone().into());
            } else {
                root.children[0].set_editable_styled_text(v.clone());
            }
            let plan = xrack_layout::layout(&root, Size::new(360., 100.), &mut r.text);
            let link = input
                .visible_text_links(&root.children[0], &plan.children[0], &[0])
                .next()
                .unwrap()
                .1;
            (r.snapshot(&root, 360, 100, 1., &input).unwrap(), link)
        };
        let (base, left) = draw(&mut retained, &original);
        let (next, right) = draw(&mut retained, &spaced);
        assert!(
            (right.x - left.x - 21.).abs() < 0.8,
            "{kind}: {left:?}, {right:?}"
        );
        assert_ne!(base.rgba, next.rgba);
        assert_same_pixels(&next, &draw(&mut fresh, &spaced).0);
        let changed = draw(&mut retained, &features).0;
        assert_same_pixels(&changed, &draw(&mut fresh, &features).0);
        assert_same_pixels(&base, &draw(&mut retained, &original).0);
    }
}

#[test]
fn formatted_embedded_ime_commit_preserves_a_merged_cell_and_rejects_stale_sessions() {
    use xrack_layout::Point;
    use xrack_renderer_wgpu::EmbeddedTextEdit;
    use xrack_runtime::{StyledText, Value};
    let (a, b) = renderers();
    let mut generated = control_states_ui::FormattedEditorDemo::new();
    let mut interpreted = interpret_example("tests/ui/controls/control_states.xr")
        .create("FormattedEditorDemo")
        .unwrap();
    let original=StyledText::from_html(r##"<table><tr><td colspan="2"><b>ab🚀cd</b></td></tr><tr><td>北</td><td><a href="#go">عربي</a></td></tr></table>"##).unwrap();
    let expected = original.with_typed_text(2..7, "你好", None).unwrap();
    generated.set_note(original.clone());
    interpreted
        .set("note", Value::StyledText(original.clone()))
        .unwrap();
    let generated_handle = generated.as_weak().upgrade().unwrap();
    let mut snapshots = Vec::new();
    for mut view in [
        EmbeddedView::new(generated, a, [420, 248], 1.).unwrap(),
        EmbeddedView::new(interpreted.clone(), b, [420, 248], 1.).unwrap(),
    ] {
        view.snapshot().unwrap();
        tap(&mut view, Point { x: 48., y: 53. });
        let initial = view.editor().unwrap();
        assert_eq!(initial.text, original.text());
        let edit = |text, selection, marked| EmbeddedTextEdit {
            session: initial.session,
            expected: original.text(),
            text,
            selection,
            marked,
        };
        // The leading LF is the insertion point before the table. Native
        // offsets count UTF-16 units and must never split the rocket emoji.
        assert!(!view.native_text_edit(edit(original.text(), [4, 4], None)));
        assert!(view.native_text_edit(edit(original.text(), [2, 5], None)));
        let marked = original.text().replace("b🚀", "nihao");
        assert!(view.native_text_edit(edit(&marked, [7, 7], Some([2, 7]))));
        snapshots.push(view.snapshot().unwrap());
        assert_eq!(view.editor().unwrap().text, original.text());
        assert!(view.native_text_edit(edit(expected.text(), [4, 4], None)));
        snapshots.push(view.snapshot().unwrap());
        let committed = view.editor().unwrap();
        assert_eq!(committed.text, expected.text());
        assert_eq!(committed.selection, [4, 4]);
        assert!(!view.native_text_edit(edit(original.text(), [2, 2], None)));
        view.set_focused(false);
        assert!(!view.native_text_edit(EmbeddedTextEdit {
            session: committed.session,
            expected: &committed.text,
            text: "stale",
            selection: [5, 5],
            marked: None
        }));
    }
    // Retain an external owner for the generated note after its view goes away.
    assert_eq!(
        interpreted.get("note").unwrap(),
        Value::StyledText(expected.clone())
    );
    assert_eq!(generated_handle.get_note(), expected);
    assert_same_pixels(&snapshots[0], &snapshots[2]);
    assert_same_pixels(&snapshots[1], &snapshots[3]);
}
