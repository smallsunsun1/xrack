use crate::*;

#[test]
fn preview_context_menu_selects_and_copies_text_from_the_focused_editor() {
    use form_ui::EditorMenuDemo;
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::{KeyEvent, KeyModifiers};

    let mut renderer = test_renderer().unwrap();
    let ui = EditorMenuDemo::new();
    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.open_context_menu(Some(Point { x: 120.0, y: 72.0 })));
    assert!(preview.menu_open());
    preview.render_animated(&mut renderer).unwrap();
    let key = |key: &str| KeyEvent {
        key: key.into(),
        ..Default::default()
    };
    assert!(preview.keyboard(&mut renderer, &key("End"), true));
    assert!(preview.keyboard(&mut renderer, &key("Enter"), true));
    assert!(!preview.menu_open());
    preview.render_animated(&mut renderer).unwrap();

    let copy = KeyEvent {
        modifiers: KeyModifiers {
            control: true,
            primary: true,
            ..Default::default()
        },
        ..key("c")
    };
    assert!(preview.keyboard(&mut renderer, &copy, true));
    let request = preview.take_clipboard_request().unwrap();
    assert_eq!(request.text.as_deref(), Some(ui.get_document().as_str()));
}

#[test]
fn triple_click_and_paragraph_drag_match_both_backends() {
    use form_ui::LongTextSelectionDemo;
    use std::time::{Duration, Instant};
    use xrack_layout::{FocusObservers, Interaction, TextPosition, layout};
    use xrack_renderer_wgpu::{PointerCaret, TextSystem};

    const DOCUMENT: &str = "First row\nSecond row 🚰\nLast row";

    fn exercise<C: Component>(app: C, selected: impl Fn(&C) -> String) {
        let mut text = TextSystem::system().unwrap();
        let scene = app.render_shared();
        let frame = layout(&scene, Size::new(496.0, 342.0), &mut text);
        let mut input = Interaction::default();
        let target = input.accessibility_target(&scene, &frame, &[0]).unwrap();
        input.focus_target(&scene, &frame, target);
        input.sync_editor(&scene);
        let mut pointer_at = |offset| {
            input.editor.as_mut().unwrap().set_selection(
                DOCUMENT,
                offset,
                TextPosition {
                    offset,
                    trailing: false,
                },
            );
            let caret = text
                .editor_ime_area(&mut input, &scene, &frame, true)
                .unwrap();
            Point {
                x: caret.x + 1.0,
                y: caret.y + caret.height / 2.0,
            }
        };
        let middle = pointer_at(DOCUMENT.find("Second").unwrap() + 2);
        let last = pointer_at(DOCUMENT.find("Last").unwrap() + 1);
        let first = pointer_at(1);
        let mut focus = FocusObservers::default();
        let start = Instant::now();
        for (index, expected) in ["", "Second", "Second row 🚰"].into_iter().enumerate() {
            input.pointer_move(&scene, &frame, middle);
            input.pointer_press_in_scene(&scene, &frame);
            let now = start + Duration::from_millis(index as u64 * 85);
            assert!(
                PointerCaret::from_pressed(&input, &scene, &frame, middle, false)
                    .unwrap()
                    .mouse_press(&mut input, now)
                    .place(&text, &mut input, &scene, &frame)
            );
            focus.sync(&input, &scene, &frame, true);
            assert_eq!(selected(&app), expected);
            if index < 2 {
                input.pointer_release_target();
            }
        }
        for (point, expected) in [
            (last, "Second row 🚰\nLast row"),
            (first, "First row\nSecond row 🚰"),
            (middle, "Second row 🚰"),
        ] {
            input.pointer_move(&scene, &frame, point);
            assert!(
                PointerCaret::from_pressed(&input, &scene, &frame, point, true)
                    .unwrap()
                    .during_drag()
                    .place(&text, &mut input, &scene, &frame)
            );
            focus.sync(&input, &scene, &frame, true);
            assert_eq!(selected(&app), expected);
        }
        input.pointer_release_target();
    }

    let mut aot = LongTextSelectionDemo::new();
    aot.set_document(DOCUMENT.into());
    exercise(aot, LongTextSelectionDemo::get_selected);
    let program = interpret_example("examples/form/form.xr");
    let interpreted = program.create("LongTextSelectionDemo").unwrap();
    interpreted
        .set("document", DOCUMENT.to_owned().into())
        .unwrap();
    exercise(interpreted, |component| {
        match component.get("selected").unwrap() {
            Value::String(text) => text,
            value => panic!("expected string, got {value:?}"),
        }
    });
}

#[test]
fn persistent_text_selection_survives_toolbar_focus_in_both_backends() {
    use form_ui::PersistentSelectionDemo;
    use xrack_renderer_wgpu::preview::PreviewScene;

    fn description(preview: &PreviewScene) -> &str {
        preview
            .inspect_frame()
            .unwrap()
            .0
            .find("selection-text")
            .unwrap()
            .text("text")
            .unwrap()
    }

    fn press(preview: &mut PreviewScene, renderer: &mut Renderer, x: f32, y: f32) {
        preview.click(Point { x, y });
        preview.render_animated(renderer).unwrap();
    }

    fn exercise(renderer: &mut Renderer, ui: Box<dyn Component>, change: impl FnOnce()) {
        let mut preview = PreviewScene::new(ui);
        preview.render_animated(renderer).unwrap();
        press(&mut preview, renderer, 80.0, 153.0);
        assert_eq!(description(&preview), "Selected:e\u{301} · Recorded:");
        preview.set_window_active(false);
        preview.render_animated(renderer).unwrap();
        assert_eq!(description(&preview), "Selected:e\u{301} · Recorded:");
        preview.set_window_active(true);
        preview.render_animated(renderer).unwrap();
        press(&mut preview, renderer, 228.0, 153.0);
        assert_eq!(
            description(&preview),
            "Selected:e\u{301} · Recorded:e\u{301}"
        );
        assert_eq!(preview.inspect_frame().unwrap().2, Some(&[2][..]));
        press(&mut preview, renderer, 390.0, 153.0);
        assert_eq!(
            description(&preview),
            "Selected:e\u{301} · Recorded:e\u{301}"
        );
        assert_eq!(preview.inspect_frame().unwrap().2, Some(&[0][..]));

        press(&mut preview, renderer, 228.0, 153.0);
        change();
        preview.render_animated(renderer).unwrap();
        assert_eq!(description(&preview), "Selected: · Recorded:e\u{301}");
        press(&mut preview, renderer, 390.0, 153.0);
        assert_eq!(description(&preview), "Selected: · Recorded:e\u{301}");
        preview.edit(EditAction::Insert("!"));
        preview.render_animated(renderer).unwrap();
        let scene = preview.inspect_frame().unwrap().0;
        assert_eq!(
            scene.find("entry").unwrap().text("text"),
            Some("e\u{301}lan!")
        );
        press(&mut preview, renderer, 80.0, 153.0);
        assert_eq!(
            description(&preview),
            "Selected:e\u{301} · Recorded:e\u{301}"
        );
        press(&mut preview, renderer, 100.0, 196.0);
        assert_eq!(description(&preview), "Selected: · Recorded:e\u{301}");
    }

    let mut renderer = test_renderer().unwrap();
    let aot = PersistentSelectionDemo::new();
    let mut control = aot.as_weak().upgrade().unwrap();
    exercise(&mut renderer, Box::new(aot), move || {
        control.set_document("e\u{301}lan".into())
    });
    let interpreted = interpret_example("examples/form/form.xr")
        .create("PersistentSelectionDemo")
        .unwrap();
    let control = interpreted.clone();
    exercise(&mut renderer, Box::new(interpreted), move || {
        control
            .set("document", "e\u{301}lan".to_owned().into())
            .unwrap()
    });
}

#[test]
fn long_text_drag_autoscrolls_without_more_pointer_events_in_both_backends() {
    use form_ui::LongTextSelectionDemo;
    use std::time::{Duration, Instant};
    use xrack_renderer_wgpu::preview::{PointerContact, PreviewScene};
    use xrack_runtime::{MouseSelectionMode, PointerButton, PointerEvent};

    fn exercise(
        renderer: &mut Renderer,
        component: Box<dyn Component>,
        selected: impl Fn() -> String,
        horizontal: bool,
        mode: MouseSelectionMode,
    ) {
        let mut preview = PreviewScene::new(component);
        preview.advance(renderer);
        let rect = preview
            .inspect_frame()
            .unwrap()
            .1
            .at_path(&[0])
            .unwrap()
            .bounds;
        let start = Point {
            x: rect.x + 7.0,
            y: rect.y + 10.0,
        };
        let outside = if horizontal {
            Point {
                x: rect.x + rect.width + 110.0,
                y: start.y,
            }
        } else {
            Point {
                x: start.x + 9.0,
                y: rect.y + rect.height + 70.0,
            }
        };
        let contact = PointerContact {
            id: 31,
            primary: true,
            event: PointerEvent {
                button: PointerButton::Primary,
                ..Default::default()
            },
        };
        assert!(preview.press_contact(contact, start, false));
        let now = Instant::now();
        preview.advance_at(renderer, now);
        assert!(preview.move_contact(contact, outside));
        preview.advance_at(renderer, now);
        let before = selected();
        if mode != MouseSelectionMode::Caret {
            assert!(
                preview.next_frame_delay().is_some(),
                "edge drag needs another frame"
            );
        }

        for frame in 1..=6 {
            preview.advance_at(renderer, now + Duration::from_millis(32 * frame));
        }
        let during = selected();
        if mode == MouseSelectionMode::Caret {
            assert!(during.is_empty());
        } else {
            assert!(!before.is_empty());
            assert!(
                during.len() > before.len(),
                "selection stayed at {during:?}"
            );
            assert!(
                during.starts_with(&before),
                "edge motion lost the selection anchor"
            );
            assert_eq!(during.contains('\n'), !horizontal);
        }

        let stop = now + Duration::from_millis(224);
        if horizontal {
            assert!(preview.move_contact(contact, start));
            preview.advance_at(renderer, stop);
            let inside = selected();
            preview.advance_at(renderer, stop + Duration::from_millis(64));
            assert_eq!(selected(), inside);
        }
        preview.finish_contact(
            contact,
            if horizontal { start } else { outside },
            false,
            false,
        );
        preview.advance_at(renderer, stop + Duration::from_millis(96));
        let released = selected();
        preview.advance_at(renderer, stop + Duration::from_millis(160));
        assert_eq!(selected(), released);
    }

    let mut renderer = test_renderer().unwrap();
    let program = interpret_example("examples/form/form.xr");
    for (horizontal, mode) in [
        (false, MouseSelectionMode::Characters),
        (true, MouseSelectionMode::Words),
        (false, MouseSelectionMode::Caret),
    ] {
        let mut aot = LongTextSelectionDemo::new();
        aot.set_mouse_mode(mode);
        let control = aot.as_weak().upgrade().unwrap();
        exercise(
            &mut renderer,
            Box::new(aot),
            || control.get_selected(),
            horizontal,
            mode,
        );
        let interpreted = program.create("LongTextSelectionDemo").unwrap();
        interpreted.set("mouse-mode", mode.into()).unwrap();
        let control = interpreted.clone();
        exercise(
            &mut renderer,
            Box::new(interpreted),
            || match control.get("selected").unwrap() {
                Value::String(value) => value,
                value => panic!("expected selected string, got {value:?}"),
            },
            horizontal,
            mode,
        );
    }
}

#[test]
fn text_commands_edit_unfocused_fields_in_order_and_undo_in_both_backends() {
    use form_ui::TextOperationsDemo;
    use xrack_renderer_wgpu::preview::PreviewScene;

    fn exercise(
        renderer: &mut Renderer,
        ui: Box<dyn Component>,
        values: impl Fn() -> (String, String, String),
    ) {
        let mut preview = PreviewScene::new(ui);
        preview.advance(renderer);
        let click = |preview: &mut PreviewScene, renderer: &mut Renderer, x: f32, y: f32| {
            preview.click(Point { x, y });
            preview.advance(renderer);
        };
        click(&mut preview, renderer, 90.0, 141.0);
        assert_eq!(preview.inspect_frame().unwrap().2, Some(&[2][..]));
        assert_eq!(values().0, "Éclair 👩‍💻!");
        assert_eq!(values().2, "[Éclair 👩‍💻][#Éclair 👩‍💻][Éclair 👩‍💻][Éclair 👩‍💻!]");
        click(&mut preview, renderer, 240.0, 141.0);
        assert_eq!(values().1, "2026-12-17");
        assert_eq!(preview.inspect_frame().unwrap().2, Some(&[3][..]));
        for expected in ["Éclair 👩‍💻", "#Éclair 👩‍💻", "Éclair 👩‍💻", "éclair 👩‍💻"]
        {
            click(&mut preview, renderer, 408.0, 141.0);
            assert_eq!(values().0, expected);
        }
        preview.replay_edit(true);
        preview.advance(renderer);
        assert_eq!(values().0, "Éclair 👩‍💻");
        click(&mut preview, renderer, 81.0, 192.0);
        assert_eq!(values().0, "");
        assert_eq!(preview.inspect_frame().unwrap().2, Some(&[5][..]));
        click(&mut preview, renderer, 408.0, 141.0);
        assert_eq!(values().0, "Éclair 👩‍💻");
    }

    let mut renderer = test_renderer().unwrap();
    let aot = TextOperationsDemo::new();
    let control = aot.as_weak().upgrade().unwrap();
    exercise(&mut renderer, Box::new(aot), || {
        (
            control.get_document(),
            control.get_date(),
            control.get_edits(),
        )
    });
    let interpreted = interpret_example("examples/form/form.xr")
        .create("TextOperationsDemo")
        .unwrap();
    let control = interpreted.clone();
    let get = |name| match control.get(name).unwrap() {
        Value::String(value) => value,
        value => panic!("expected string, got {value:?}"),
    };
    exercise(&mut renderer, Box::new(interpreted), || {
        (get("document"), get("date"), get("edits"))
    });
}

#[test]
fn bundled_font_collection_shapes_and_paints_without_system_fonts() {
    let text = xrack_renderer_wgpu::TextSystem::bundled_only();
    let mut renderer = pollster::block_on(Renderer::with_text(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
        text,
    ))
    .unwrap();
    let scene = BundledFontsDemo::new().render();
    assert_eq!(scene.common.fonts.unwrap().sources().len(), 1);
    let input = Interaction::default();
    let frame = renderer.snapshot(&scene, 420, 190, 1.0, &input).unwrap();
    let width = |id| renderer.text.advance_node(scene.find(id).unwrap(), "WWWW");
    assert!((width("regular") - 48.0).abs() < 0.1);
    assert!((width("bold") - 60.0).abs() < 0.1);
    let regular = frame.layout.at_path(&[0, 0]).unwrap().bounds;
    let bold = frame.layout.at_path(&[0, 1]).unwrap().bounds;
    assert!((regular.width - 120.0).abs() < 0.1);
    assert!((bold.width - 150.0).abs() < 0.1);
    let background = frame.pixel(0, 0);
    for bounds in [regular, bold] {
        assert!(
            (bounds.y as u32..(bounds.y + bounds.height) as u32).any(|y| {
                (bounds.x as u32..(bounds.x + bounds.width) as u32)
                    .any(|x| frame.pixel(x, y) != background)
            })
        );
    }

    let ui = interpret_example("examples/layout/bundled.xr")
        .create("BundledFontsDemo")
        .unwrap();
    let loaded = ui.try_render().unwrap();
    assert_eq!(
        loaded.common.loaded_fonts.as_ref().unwrap().sources().len(),
        1
    );
    let interpreted = renderer.snapshot(&loaded, 420, 190, 1.0, &input).unwrap();
    assert_same_pixels(&interpreted, &frame);
    assert_eq!(interpreted.layout, frame.layout);

    let blank = xrack_runtime::Node::new("Window", None);
    renderer.snapshot(&blank, 420, 190, 1.0, &input).unwrap();
    assert!(renderer.text.shape("WWWW", 20.0).is_err());
    let restored = renderer.snapshot(&scene, 420, 190, 1.0, &input).unwrap();
    assert_same_pixels(&frame, &restored);
}

#[test]
fn font_picker_prepares_system_and_embedded_families_and_paints_the_draft() {
    use xrack_runtime::{Length, Node, SpinAction, SpinDecimal};

    let mut renderer = test_renderer().unwrap();
    let mut ui = FontPickerDemo::new();
    ui.set_picker_open(true);
    let original = ui.get_selected();
    let embedded = BundledFontsDemo::new().render().common.fonts;
    let input = Interaction::default();
    let viewport = Size::new(510.0, 430.0);
    let family = [3, 0, 0, 0, 1];
    let size = [3, 0, 0, 1, 1];
    let preview = [3, 0, 0, 4];
    let prepare = |ui: &FontPickerDemo, renderer: &mut Renderer, fonts| {
        let mut scene = ui.render();
        scene.set_embedded_fonts(fonts);
        renderer.prepare_scene(ui, scene.into(), viewport, &input).0
    };
    let system = prepare(&ui, &mut renderer, None);
    let system_names = system.at_path(&family).unwrap().strings("model");
    assert!(system_names.len() > 1);
    assert!(!system_names.iter().any(|family| family == "XRack Demo"));
    let scene = prepare(&ui, &mut renderer, embedded);
    let names = scene.at_path(&family).unwrap().strings("model");
    assert!(system_names.iter().all(|family| names.contains(family)));
    let index = names
        .iter()
        .position(|family| family == "XRack Demo")
        .unwrap();
    let before = renderer.snapshot(&scene, 510, 430, 1.0, &input).unwrap();

    assert!(ui.control_at(&scene, &family, ControlAction::Select(index)));
    let value = SpinDecimal::new(44.0).unwrap();
    assert!(ui.control_at(
        &scene,
        &size,
        ControlAction::Spin(SpinAction::CommitDecimal(value))
    ));
    let draft = prepare(&ui, &mut renderer, embedded);
    let after = renderer.snapshot(&draft, 510, 430, 1.0, &input).unwrap();
    let sample = draft.at_path(&preview).unwrap();
    assert_eq!(sample.font("font").unwrap().family, "XRack Demo");
    assert!((renderer.text.advance_node(sample, "WWWW") - 105.6).abs() < 0.2);
    let area = after.layout.at_path(&preview).unwrap().bounds;
    assert!((area.y as u32..(area.y + area.height) as u32).any(|y| {
        (area.x as u32..(area.x + area.width) as u32)
            .any(|x| before.pixel(x, y) != after.pixel(x, y))
    }));
    assert_eq!(ui.get_selected(), original);

    let chosen = sample.font("font").unwrap().clone();
    let mut window = Node::new("Window", None);
    window.set_embedded_fonts(embedded);
    window.write_input("default-font", chosen.clone());
    renderer.text.set_window(&window);
    let mut label = Node::new("Text", None);
    assert!((renderer.text.advance_node(&label, "WWWW") - 105.6).abs() < 0.2);
    label.write_input("font", chosen);
    label.write_input("font-size", Length(24.0));
    label.write_input("font-weight", 700_i64);
    assert!((renderer.text.advance_node(&label, "WWWW") - 72.0).abs() < 0.2);

    let reset = prepare(&ui, &mut renderer, None);
    assert!(
        !renderer
            .text
            .font_families()
            .iter()
            .any(|name| name == "XRack Demo")
    );
    assert_eq!(
        reset
            .at_path(&family)
            .unwrap()
            .strings("model")
            .first()
            .map(String::as_str),
        Some("XRack Demo")
    );
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        before
            .save_png(std::path::Path::new(&path).join("font-picker.png"))
            .unwrap();
    }
}

#[test]
fn window_fonts_update_layout_gpu_paint_and_editor_geometry_together() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = FontsDemo::new();
    let input = Interaction::default();
    let scene = ui.render_shared();
    let before = renderer.snapshot(&scene, 500, 390, 1.0, &input).unwrap();
    let label = [0, 0];
    let overridden = [0, 1];
    let entry = [0, 2];
    let area = [0, 3];
    let bounds = |frame: &xrack_renderer_wgpu::Snapshot, path: &[usize]| {
        frame.layout.at_path(path).unwrap().bounds
    };
    // On some Linux fonts the four wide and four narrow glyphs happen
    // to have the same total advance as eight monospaced characters.
    let mut edit = TextEdit::at_end("WWWWiiii");
    edit.set_selection(
        "WWWWiiii",
        4,
        TextPosition {
            offset: 4,
            trailing: false,
        },
    );
    let caret =
        |text: &xrack_renderer_wgpu::TextSystem, scene: &xrack_runtime::Node, entry_bounds| {
            text.single_line_caret_x(
                scene.at_path(&entry).unwrap(),
                entry_bounds,
                "WWWWiiii",
                Some(&edit),
            )
        };
    let paragraph =
        |text: &xrack_renderer_wgpu::TextSystem, scene: &xrack_runtime::Node, bounds| {
            let node = scene.at_path(&area).unwrap();
            text.text_area_layout(node, bounds, node.text("text").unwrap())
        };
    let caret_before = caret(&renderer.text, &scene, bounds(&before, &entry));
    let area_before = paragraph(&renderer.text, &scene, bounds(&before, &area));

    ui.set_mono(true);
    let mono = ui.render_shared();
    let after = renderer.snapshot(&mono, 500, 390, 1.0, &input).unwrap();
    let measure = |value| {
        renderer
            .text
            .advance_node(mono.at_path(&entry).unwrap(), value)
    };
    assert!((measure("WWWW") - measure("iiii")).abs() < 0.5);
    assert_ne!(bounds(&before, &label).width, bounds(&after, &label).width);
    assert_eq!(bounds(&before, &overridden), bounds(&after, &overridden));
    let area_after = paragraph(&renderer.text, &mono, bounds(&after, &area));
    assert_eq!(area_before.line_height, area_after.line_height);
    assert_ne!(area_before.lines, area_after.lines);
    let entry_bounds = bounds(&after, &entry);
    let caret_after = caret(&renderer.text, &mono, entry_bounds);
    assert!((caret_after - (entry_bounds.x + 6.0 + measure("WWWW"))).abs() < 0.01);
    assert!((caret_after - caret_before).abs() > 0.5);
    let hit = renderer.text.single_line_hit_with_text(
        mono.at_path(&entry).unwrap(),
        entry_bounds,
        Point {
            x: entry_bounds.x + 6.0 + measure("WWWW"),
            y: entry_bounds.y,
        },
        None,
        "WWWWiiii",
    );
    assert_eq!(hit.offset, 4);
    let rect = entry_bounds.inset(8.0);
    assert!((rect.y as u32..(rect.y + rect.height) as u32).any(|y| {
        (rect.x as u32..(rect.x + rect.width) as u32)
            .any(|x| before.pixel(x, y) != after.pixel(x, y))
    }));

    ui.set_large(true);
    let large = renderer
        .snapshot(&ui.render(), 500, 390, 1.0, &input)
        .unwrap();
    assert!(bounds(&large, &label).height > bounds(&after, &label).height);
    assert!(bounds(&large, &entry).height > bounds(&after, &entry).height);
    assert_eq!(
        bounds(&large, &overridden).height,
        bounds(&after, &overridden).height
    );
}

#[test]
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn mixed_table_text_matches_after_prewarming_between_the_frozen_panes() {
    use std::rc::Rc;
    use table_ui::WideTableDemo;
    use xrack_runtime::{Orientation, TextHorizontalAlignment};

    let mut renderer = test_renderer().unwrap();
    // Keep the reference atlas independent of the one being prewarmed.
    let mut reference = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .unwrap();
    reference.set_display_batching_enabled(false);
    let ui = WideTableDemo::new();
    let viewport = Size::new(508.0, 281.0);
    let mut input = Interaction::default();
    let (_, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let sheet = layout.at_path(&[1]).unwrap();
    let padding_only =
        sheet.table.as_ref().unwrap().columns[5].x - (sheet.clip.x + sheet.clip.width) + 2.0;
    for (x, y, opacity) in [
        (0.0, 0.0, 1.0),
        (padding_only, 7.0, 1.0),
        (19.0, 17.0, 1.0),
        (19.125, 17.125, 1.0),
        (110.0, 41.0, 1.0),
        (27.0, 53.0, 0.65),
    ] {
        if x != 0.0 {
            assert!(input.accessibility_scroll_to(&layout, &[1], Orientation::Horizontal, x));
            assert!(input.accessibility_scroll_to(&layout, &[1], Orientation::Vertical, y));
        }
        let (mut scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
        let table = Rc::make_mut(&mut scene).child_at_mut(1).unwrap();
        table.write_input("opacity", opacity);
        for (row, item) in table.children_mut().iter_mut().enumerate() {
            if item.kind != ItemKind::ListRow {
                continue;
            }
            for (column, cell) in item.children_mut()[0].children_mut().iter_mut().enumerate() {
                let text = if x == 110.0 && column % 2 != 0 {
                    // The clipped suffix mixes fallback fonts. Its pixels
                    // must match even before glyph masks are resident.
                    format!("{row}:{column} Wide table · שלום · 构建")
                } else {
                    format!("{row}:{column} שלום · 构建")
                };
                cell.write_input("text", text);
                if column % 2 == 0 {
                    cell.write_input("horizontal-alignment", TextHorizontalAlignment::Center);
                }
            }
        }

        let direct = reference.snapshot(&scene, 1016, 562, 2.0, &input).unwrap();
        if x == padding_only {
            let item = direct.layout.at_path(&[1]).unwrap();
            let delegate = scene.at_path(&[1, 0, 0, 5]).unwrap();
            let cell = item.at_path(&[0, 0, 5]).unwrap();
            let text = xrack_layout::text_editor_viewport(delegate, cell.bounds);
            assert_eq!(cell.bounds.intersect(cell.clip).width, 2.0);
            assert_eq!(text.intersect(cell.clip).width, 0.0);
        }
        for frame in 0..4 {
            let before = renderer.display_batch_stats().text_runs;
            let mut masked = None;
            let sample = xrack_runtime::update_profile::measure(|| {
                masked = Some(renderer.snapshot(&scene, 1016, 562, 2.0, &input).unwrap());
            })
            .unwrap();
            if opacity == 1.0 {
                assert_eq!(
                    sample.gpu_submissions, 1,
                    "table masks share the scene submission"
                );
            }
            assert_same_pixels(&masked.unwrap(), &direct);
            if x == padding_only && frame == 3 {
                let after = renderer.display_batch_stats().text_runs;
                assert!(
                    after - before >= 24,
                    "clipped padding split the table text batch"
                );
            }
        }
        if x == padding_only {
            let batched = renderer.snapshot(&scene, 2032, 1124, 4.0, &input).unwrap();
            let direct = reference.snapshot(&scene, 2032, 1124, 4.0, &input).unwrap();
            assert_same_pixels(&batched, &direct);
        }
    }
}

#[test]
fn flow_layout_rewraps_the_command_bar_and_keeps_hit_targets_in_sync() {
    let mut renderer = test_renderer().unwrap();
    let mut demo = FlowDemo::new();
    let scene = demo.render_shared();
    let mut input = Interaction::default();
    let wide = renderer.snapshot(&scene, 570, 260, 1.0, &input).unwrap();
    let compact = renderer.snapshot(&scene, 360, 260, 1.0, &input).unwrap();
    let button = [0, 1, 2];
    let wide_export = wide.layout.at_path(&button).unwrap().bounds;
    let wrapped_export = compact.layout.at_path(&button).unwrap().bounds;
    let first = compact.layout.at_path(&[0, 1, 0]).unwrap().bounds;
    let wide_status = wide.layout.at_path(&[0, 2]).unwrap().bounds;
    let compact_status = compact.layout.at_path(&[0, 2]).unwrap().bounds;
    assert!(wrapped_export.y > wide_export.y);
    assert_eq!(wrapped_export.x, first.x);
    assert_eq!(compact_status.y - wide_status.y, 50.0);
    assert!(compact_status.y > wrapped_export.y + wrapped_export.height);
    let point = Point {
        x: wrapped_export.x + 12.0,
        y: wrapped_export.y + 12.0,
    };
    assert_eq!(
        compact.pixel(point.x as u32, point.y as u32),
        Some([0x51, 0x3b, 0x86, 255])
    );
    input.pointer_move(&scene, &compact.layout, point);
    input.pointer_press();
    let target = input.pointer_release_target().unwrap();
    assert_eq!(target.path, button);
    assert!(demo.dispatch_at(&scene, &target.path, "clicked"));
    assert_eq!(demo.get_selected(), "Exported");
}

#[test]
fn styled_combo_popup_paints_the_panel_border_and_scroll_indicator() {
    let mut renderer = test_renderer().unwrap();
    let viewport = Size::new(420.0, 304.0);
    let mut generated = UiDriver::new(
        selection_ui::ComboPopupStyleDemo::new(),
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        viewport,
    );
    let mut interpreted = UiDriver::new(
        interpret_example("examples/selection/selection.xr")
            .create("ComboPopupStyleDemo")
            .unwrap(),
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        viewport,
    );
    generated.click("popup-choice");
    interpreted.click("popup-choice");
    let draw = |renderer: &mut Renderer, scene: &xrack_runtime::Node, input: &Interaction| {
        renderer.snapshot(scene, 420, 304, 1.0, input).unwrap()
    };
    let start = draw(&mut renderer, generated.scene(), generated.input());
    assert_same_pixels(
        &start,
        &draw(&mut renderer, interpreted.scene(), interpreted.input()),
    );
    let menu = generated
        .input()
        .choice_menu(generated.scene(), &start.layout)
        .unwrap();
    let x = menu.bounds.x as u32 + 25;
    let y = menu.bounds.y as u32;
    assert_eq!(start.pixel(x, y + 1), Some([0xde, 0x9f, 0x53, 0xff]));
    assert_eq!(start.pixel(x, y + 5), Some([0x26, 0x39, 0x53, 0xff]));
    let thumb = menu.scroll_indicator().unwrap();
    let normal_width = menu.bounds.width;
    let normal_rows = menu.rows.len();
    let normal_row = menu.row_bounds(0);
    let indicator_pixel = ((thumb.x + thumb.width * 0.5) as u32, (thumb.y + 8.0) as u32);
    assert_ne!(
        start.pixel(indicator_pixel.0, indicator_pixel.1),
        Some([0x26, 0x39, 0x53, 0xff])
    );
    generated.choice_key(ChoiceKey::End);
    interpreted.choice_key(ChoiceKey::End);
    let end = draw(&mut renderer, generated.scene(), generated.input());
    assert_same_pixels(
        &end,
        &draw(&mut renderer, interpreted.scene(), interpreted.input()),
    );
    assert_eq!(
        end.pixel(indicator_pixel.0, indicator_pixel.1),
        Some([0x26, 0x39, 0x53, 0xff])
    );

    generated.choice_key(ChoiceKey::Home);
    interpreted.choice_key(ChoiceKey::Home);
    assert!(renderer.set_text_scale(2.0));
    let larger = draw(&mut renderer, generated.scene(), generated.input());
    let large_menu = generated
        .input()
        .choice_menu(generated.scene(), &larger.layout)
        .unwrap();
    assert_eq!(large_menu.rows[0], "Alpha");
    assert_eq!(large_menu.row_bounds(0).height, 64.0);
    assert_eq!(large_menu.bounds.width, normal_width);
    assert!(large_menu.bounds.height <= 120.0);
    assert!(large_menu.rows.len() < normal_rows);
    let ink = |frame: &xrack_renderer_wgpu::Snapshot, row: xrack_layout::Rect| {
        let left = row.x as u32;
        ((row.y + 4.0) as u32..(row.y + row.height - 4.0) as u32)
            .filter(|&y| {
                (left + 10..left + 106).any(|x| frame.pixel(x, y) != frame.pixel(left + 6, y))
            })
            .count()
    };
    assert!(ink(&larger, large_menu.row_bounds(0)) * 2 > ink(&start, normal_row) * 3);
    assert_same_pixels(
        &larger,
        &draw(&mut renderer, interpreted.scene(), interpreted.input()),
    );
}

#[test]
fn editor_context_menu_is_drawn_over_the_form_and_clears_on_escape() {
    use form_ui::EditorMenuDemo;

    let mut renderer = test_renderer().unwrap();
    let mut ui = UiDriver::new(
        EditorMenuDemo::new(),
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        Size::new(540.0, 420.0),
    );
    assert!(ui.context_menu("entry"));
    let bounds = ui.menus()[0].bounds;
    let open = renderer
        .snapshot(ui.scene(), 540, 420, 1.0, ui.input())
        .unwrap();
    ui.menu_key(MenuKey::Escape);
    let closed = renderer
        .snapshot(ui.scene(), 540, 420, 1.0, ui.input())
        .unwrap();
    let inside = (bounds.x as u32 + 10, bounds.y as u32 + 10);
    assert_ne!(
        open.pixel(inside.0, inside.1),
        closed.pixel(inside.0, inside.1)
    );
    assert_eq!(open.pixel(8, 8), closed.pixel(8, 8));
}

#[test]
fn label_elision_changes_gpu_pixels_and_keeps_the_measured_line_plan() {
    use xrack_layout::LabelLayout;

    let mut renderer = test_renderer().unwrap();
    let mut ui = LabelsDemo::new();
    let scene = ui.render_shared();
    let input = Interaction::default();
    let before = renderer.snapshot(&scene, 300, 310, 1.0, &input).unwrap();
    let path = [0, 1, 0];
    let bounds = before.layout.at_path(&path).unwrap().bounds;
    let plan = |node: &xrack_runtime::Node, bounds: xrack_layout::Rect| {
        LabelLayout::new(node, Size::new(bounds.width, bounds.height), |value| {
            renderer.text.advance(value, font_size(node))
        })
        .lines
        .into_iter()
        .map(|line| (line.text.into_owned(), line.origin))
        .collect::<Vec<_>>()
    };
    let title = plan(scene.at_path(&path).unwrap(), bounds);
    assert_eq!(title.len(), 1);
    assert!(title[0].0.ends_with('…'));
    assert!(title[0].1.y > 0.0);
    let summary_path = [0, 2, 0];
    let summary = plan(
        scene.at_path(&summary_path).unwrap(),
        before.layout.at_path(&summary_path).unwrap().bounds,
    );
    assert_eq!(summary.len(), 2);
    assert!(summary[1].0.ends_with('…'));
    assert!(summary[0].1.y > 0.0);

    ui.set_elided(false);
    let after = renderer
        .snapshot(&ui.render(), 300, 310, 1.0, &input)
        .unwrap();
    assert_eq!(after.layout.at_path(&path).unwrap().bounds, bounds);
    assert!(
        (bounds.y as u32..(bounds.y + bounds.height) as u32).any(|y| {
            (bounds.x as u32..(bounds.x + bounds.width) as u32)
                .any(|x| before.pixel(x, y) != after.pixel(x, y))
        })
    );
}

#[test]
fn flexbox_wrap_and_reverse_share_gpu_geometry_with_hit_testing() {
    use xrack_runtime::FlexboxLayoutDirection;

    let mut renderer = test_renderer().unwrap();
    let mut ui = FlexDemo::new();
    let mut input = Interaction::default();
    let scene = ui.render_shared();
    let wide = renderer.snapshot(&scene, 740, 390, 1.0, &input).unwrap();
    let path = [0, 2];
    let wide_items = &wide.layout.at_path(&path).unwrap().children;
    assert!(wide_items[1].bounds.x < wide_items[0].bounds.x);
    assert!(wide_items[1].bounds.width > 160.0);
    assert_eq!(wide_items[3].bounds.width, 120.0);

    ui.set_direction(FlexboxLayoutDirection::RowReverse);
    let scene = ui.render_shared();
    let narrow = renderer.snapshot(&scene, 390, 390, 1.0, &input).unwrap();
    let items = &narrow.layout.at_path(&path).unwrap().children;
    assert!(items[1].bounds.x > items[0].bounds.x);
    assert!(items[2].bounds.y > items[1].bounds.y);
    assert!(items[2].bounds.x > items[3].bounds.x);
    let item = items[2].bounds;
    assert_eq!(
        narrow.pixel(item.x as u32 + 8, item.y as u32 + 8),
        Some([0x51, 0x3b, 0x86, 255])
    );
    input.pointer_move(
        &scene,
        &narrow.layout,
        Point {
            x: item.x + item.width * 0.5,
            y: item.y + item.height * 0.5,
        },
    );
    input.pointer_press();
    let target = input.pointer_release_target().unwrap();
    assert_eq!(target.id, Some("flex-export"));
    assert!(ui.dispatch_at(&scene, &target.path, "clicked"));
    assert_eq!(ui.get_status(), "Exported");
}

#[test]
fn bidi_editor_uses_shaped_glyph_edges_for_hit_testing_selection_and_vertical_movement() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = BidiEditorDemo::new();
    let value = "AאבB";
    let document = format!("{value}\n{value}\nمرحبا 123");
    ui.set_line(value.into());
    ui.set_document(document.clone());
    let scene = ui.render_shared();
    let path = [0, 1];
    let node = scene.at_path(&path).unwrap();
    let mut input = Interaction::default();
    let layout = renderer.layout_with_input(&scene, Size::new(520.0, 300.0), &input);
    let bounds = layout.at_path(&path).unwrap().bounds;
    let visual = renderer.text.single_line_layout(node, value);
    let first_rtl = &visual.graphemes()[1];
    let second_rtl = &visual.graphemes()[2];
    assert!(first_rtl.leading > first_rtl.trailing);
    assert!(first_rtl.span().start >= second_rtl.span().end - 0.01);
    let spans = visual.selection_spans(0..3);
    assert_eq!(spans.len(), 2);
    let padding = bounds.x + 6.0;
    let left_side = TextPosition {
        offset: 1,
        trailing: true,
    };
    let right_side = TextPosition {
        offset: 1,
        trailing: false,
    };
    let mut edit = TextEdit::at_end(value);
    edit.place_caret(value, left_side, false);
    let left = renderer
        .text
        .single_line_caret_x(node, bounds, value, Some(&edit));
    edit.place_caret(value, right_side, false);
    let right = renderer
        .text
        .single_line_caret_x(node, bounds, value, Some(&edit));
    assert!(right - left > 5.0);
    let x = first_rtl.leading * 0.9 + first_rtl.trailing * 0.1;
    let point = Point {
        x: padding + x,
        y: bounds.y + bounds.height * 0.5,
    };
    assert_eq!(
        renderer.text.single_line_hit(node, bounds, point, None),
        right_side
    );
    assert_eq!(visual.step(right_side, false).unwrap().offset, 3);

    input.pointer_move(&scene, &layout, point);
    input.pointer_press_in_scene(&scene, &layout);
    input.sync_editor(&scene);
    let before = renderer.snapshot(&scene, 520, 300, 1.0, &input).unwrap();
    input.editor.as_mut().unwrap().set_selection(
        value,
        0,
        TextPosition {
            offset: 3,
            trailing: true,
        },
    );
    let selected = renderer.snapshot(&scene, 520, 300, 1.0, &input).unwrap();
    let y = (bounds.y + ((bounds.height - font_size(node) * 1.4) * 0.5).max(0.0)) as u32;
    let changed = |x: f32| {
        let x = (padding + x) as u32;
        (y + 2..y + 8).any(|row| before.pixel(x, row) != selected.pixel(x, row))
    };
    for span in &spans {
        assert!(changed(span.start.midpoint(span.end)));
    }
    assert!(!changed(spans[0].end.midpoint(spans[1].start)));

    edit.place_caret(
        value,
        TextPosition {
            offset: 5,
            trailing: false,
        },
        false,
    );
    edit.set_preedit("ש".into(), Some((2, 2)));
    let composed = renderer.text.single_line_layout(node, "AאבשB");
    let ime_cursor = TextPosition {
        offset: 7,
        trailing: true,
    };
    let x = renderer
        .text
        .single_line_caret_x(node, bounds, value, Some(&edit));
    assert!((x - (padding + composed.caret_x(ime_cursor))).abs() < 0.01);

    let paragraph_path = [0, 3];
    let paragraph = scene.at_path(&paragraph_path).unwrap();
    let paragraph_bounds = layout.at_path(&paragraph_path).unwrap().bounds;
    let area = renderer
        .text
        .text_area_layout(paragraph, paragraph_bounds, &document);
    let advance = |text: &str| renderer.text.advance_node(paragraph, text);
    edit.place_caret(&document, right_side, false);
    let original = area.caret_point(&document, edit.position(&document), advance);
    area.move_caret(&document, &mut edit, TextAreaMotion::Down, false, advance);
    let next = area.caret_point(&document, edit.position(&document), advance);
    assert!((next.x - original.x).abs() < 0.01);
    assert_eq!(next.y, area.line_height);
    let rtl = area.visual_line(2).unwrap();
    assert!(rtl.is_rtl());
    assert!(rtl.caret_x(TextPosition::default()) > 0.0);
}

#[test]
fn clipped_long_styled_text_preserves_selection_ink_through_transforms()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Length, Orientation, TextCommand};

    let size = Size::new(480.0, 320.0);
    let mut scene = long_styled_text_scene(size, 300)?;
    let gpu = test_device()?;
    let mut renderer = Renderer::with_device(gpu.clone())?;
    let mut direct = Renderer::with_device(gpu)?;
    direct.set_styled_text_culling_enabled(false);

    for (scale, rotation, scale_x, scale_y, nested_rotation) in [
        (1.0, 0.0, 1.0, 1.0, 0.0),
        (2.0, 0.0, 1.0, 1.0, 0.0),
        (2.0, 12.0, 1.0, 1.0, 0.0),
        (1.5, -8.0, 0.82, 1.24, -3.0),
        (2.0, 3.5, 1.1, 0.82, 4.0),
        (1.0, 0.0, -0.77, 1.225, 0.0),
        (1.25, 7.5, 1.18, -0.86, 0.0),
        (2.0, 0.0, 0.56, 0.56, 0.0),
    ] {
        let viewport = &mut scene.children_mut()[0];
        viewport.write_input("transform-rotation", rotation);
        viewport.write_input("transform-scale-x", scale_x);
        viewport.write_input("transform-scale-y", scale_y);
        let document = &mut viewport.children_mut()[0];
        document.write_input("transform-rotation", nested_rotation);
        document.write_input("transform-origin-y", Length(365.25));
        scene.write_input("default-font-size", Length(12.0 + 2.0 * f64::from(scale)));
        let mut input = Interaction::default();
        let initial = renderer.layout_with_input(&scene, size, &input);
        let target = input
            .accessibility_target(&scene, &initial, &[0, 0])
            .ok_or("missing text selection target")?;
        input.focus_target(&scene, &initial, target);
        input.sync_editor(&scene);
        let text = scene.children[0].children[0]
            .text("text")
            .ok_or("missing rich text")?;
        input.apply_text_selection(
            &scene,
            TextCommand::SetSelection {
                anchor: 0,
                focus: text.len() as i64,
            },
        );
        let selected = input
            .displayed_editor(&scene.children[0].children[0], &[0, 0])
            .ok_or("missing styled-text selection")?;
        assert_eq!(selected.selection(text), 0..text.len());
        let plan = initial.children[0].children[0]
            .styled_text
            .as_ref()
            .ok_or("missing initial rich-text layout")?;
        for offset in [365.25, 939.5, 117.0] {
            assert!(input.accessibility_scroll_to(&initial, &[0], Orientation::Vertical, offset));
            let width = (size.width * scale) as u32;
            let height = (size.height * scale) as u32;
            let expected = direct.snapshot(&scene, width, height, scale, &input)?;
            let before = renderer.styled_text_culled_fragments();
            let clipped = renderer.snapshot(&scene, width, height, scale, &input)?;
            assert_recomposited(&renderer, &clipped, &expected, "clipped vs expected");
            assert_eq!(clipped.layout, expected.layout);
            let scrolled = clipped.layout.children[0].children[0]
                .styled_text
                .as_ref()
                .ok_or("missing scrolled rich-text layout")?;
            assert!(std::rc::Rc::ptr_eq(plan, scrolled));
            if !cfg!(any(target_os = "ios", target_os = "android")) {
                assert!(renderer.styled_text_culled_fragments() > before + 100);
            }
        }
    }
    Ok(())
}

#[test]
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn fractional_label_bands_keep_their_scissor_coverage() {
    use xrack_runtime::{Color, Length, Node, TextHorizontalAlignment};

    let mut renderer = pollster::block_on(Renderer::with_text(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
        xrack_renderer_wgpu::TextSystem::bundled_only(),
    ))
    .unwrap();
    let input = Interaction::default();
    let mut scene = Node::new("Window", None);
    scene.set_embedded_fonts(BundledFontsDemo::new().render().common.fonts);
    scene.write_input("default-font-family", "XRack Demo".to_owned());
    for index in 0..6 {
        let mut label = Node::new("Label", None);
        for (name, value) in [
            ("x", 4.0 + f64::from(index) * 24.0),
            ("y", 5.125),
            ("width", 20.0),
            ("height", 5.25),
            ("font-size", 10.0),
        ] {
            label.write_input(name, Length(value));
        }
        label.write_input("text", "W".to_owned());
        label.write_input("color", Color(0x70db57cc));
        label.write_input("horizontal-alignment", TextHorizontalAlignment::Center);
        scene.push_child(label);
    }

    for (shift, scale) in [(0.0, 2.0), (0.125, 2.0), (0.125, 1.0), (0.25, 2.0)] {
        for label in scene.children_mut().iter_mut() {
            label.write_input("y", Length(5.125 + shift));
        }
        renderer.set_display_batching_enabled(true);
        let before = renderer.display_batch_stats();
        let (width, height) = ((150.0 * scale) as u32, (24.0 * scale) as u32);
        let batched = renderer
            .snapshot(&scene, width, height, scale, &input)
            .unwrap();
        if scale == 2.0 {
            assert_eq!(
                renderer.display_batch_stats().clipped_text_runs - before.clipped_text_runs,
                6
            );
        }
        renderer.set_display_batching_enabled(false);
        let direct = renderer
            .snapshot(&scene, width, height, scale, &input)
            .unwrap();
        assert_same_pixels(&batched, &direct);
    }
}

#[test]
fn long_wrapped_label_measurements_follow_font_changes() {
    use xrack_runtime::{Length, Node, TextWrap};

    let gpu = test_device().unwrap();
    let mut warm = Renderer::with_device(gpu.clone()).unwrap();
    let input = Interaction::default();
    let mut scene = Node::new("Window", None);
    scene.set_embedded_fonts(BundledFontsDemo::new().render().common.fonts);
    scene.write_input("default-font-family", "XRack Demo".to_owned());
    let mut label = Node::new("Label", None);
    label.write_input("height", Length(1200.0));
    label.write_input("wrap", TextWrap::WordWrap);
    label.write_input(
        "text",
        "Resize this wrapped label. Equal text has a different advance at a different size. "
            .repeat(24),
    );
    scene.push_child(label.into_shared());

    let mut initial = None;
    for (index, (width, font_size)) in [(108.0, 10.0), (136.0, 10.0), (108.0, 14.0), (108.0, 10.0)]
        .into_iter()
        .enumerate()
    {
        let target_node = &mut scene.children_mut()[0];
        target_node.write_input("width", Length(width));
        target_node.write_input("font-size", Length(font_size));
        let actual = warm.snapshot(&scene, 360, 200, 2.0, &input).unwrap();
        let mut fresh = Renderer::with_device(gpu.clone()).unwrap();
        let expected = fresh.snapshot(&scene, 360, 200, 2.0, &input).unwrap();
        assert_same_pixels(&actual, &expected);
        match index {
            0 => initial = Some(actual),
            2 => assert_ne!(actual.rgba, initial.as_ref().unwrap().rgba),
            3 => assert_same_pixels(&actual, initial.as_ref().unwrap()),
            _ => {}
        }
    }
}

#[test]
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn multiline_label_keeps_visible_glyphs_when_culling_outside_the_target() {
    use xrack_runtime::{Color, Length, Node, TextVerticalAlignment, TextWrap};

    let gpu = test_device().unwrap();
    let mut batch = Renderer::with_device(gpu.clone()).unwrap();
    let mut direct = Renderer::with_device(gpu).unwrap();
    direct.set_display_batching_enabled(false);
    let input = Interaction::default();
    let mut scene = Node::new("Window", None);
    scene.set_embedded_fonts(BundledFontsDemo::new().render().common.fonts);
    scene.write_input("default-font-family", "XRack Demo".to_owned());
    let mut label = Node::new("Label", None);
    label.write_input("height", Length(900.0));
    label.write_input("font-size", Length(12.0));
    label.write_input("wrap", TextWrap::WordWrap);
    label.write_input("vertical-alignment", TextVerticalAlignment::Top);
    label.write_input(
        "text",
        // The bundled test face provides the W glyph on every host.
        "WWWWWWWWWWWWWWWWWWWWWWWWW\n".repeat(48),
    );
    scene.push_child(label);

    for (scale, y, width, target_height, tint) in [
        (1.0, 0.25, 208.0, 130, 0x1020_60ff),
        (1.0, 0.25, 208.0, 130, 0x1020_90ff),
        (1.0, 0.25, 208.0, 130, 0x6020_10e0),
        (1.0, 0.25, 208.0, 130, 0x1020_6080),
        (1.0, 0.25, 208.0, 130, 0x1020_90ff),
        (1.0, 0.25, 208.0, 210, 0x1020_90ff),
        (2.0, -212.75, 147.0, 130, 0x1020_60ff),
        (2.0, -91.25, 184.0, 130, 0x1020_60ff),
    ] {
        let target_node = &mut scene.children_mut()[0];
        target_node.write_input("x", Length(-0.25));
        target_node.write_input("y", Length(y));
        target_node.write_input("width", Length(width));
        target_node.write_input("color", Color(tint));
        let before = batch.display_batch_stats();
        let actual = batch
            .snapshot(&scene, 250, target_height, scale, &input)
            .unwrap();
        let expected = direct
            .snapshot(&scene, 250, target_height, scale, &input)
            .unwrap();
        assert!(
            batch.display_batch_stats().glyph_batches > before.glyph_batches,
            "scale {scale}, label offset {y}"
        );
        assert_same_pixels(&actual, &expected);
    }
}

#[test]
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn positioned_unicode_labels_preserve_bidi_and_fallback_font_order() {
    use xrack_runtime::{Color, Length, Node, TextHorizontalAlignment, TextWrap};

    let device = test_device().unwrap();
    let mut cached = Renderer::with_device(device.clone()).unwrap();
    let mut direct = Renderer::with_device(device).unwrap();
    direct.set_display_batching_enabled(false);
    let input = Interaction::default();
    let mut scene = Node::new("Window", None);
    let mut label = Node::new("Label", None);
    label.write_input("height", Length(2400.0));
    label.write_input("width", Length(222.0));
    label.write_input("font-size", Length(13.0));
    label.write_input("wrap", TextWrap::WordWrap);
    label.write_input("horizontal-alignment", TextHorizontalAlignment::Center);
    label.write_input(
        "text",
        concat!(
            "第 12 段，中文与 English éclair。\n",
            "文档排版：（Office 123）中文、汉字とカナ，混排继续换行。\n",
            "release-004a9fcd-identifier pkg_v2  42% /var/cache\n",
            "مرحبا، 123 \u{2066}XRack\u{2069} 文档\n",
        )
        .repeat(48),
    );
    scene.push_child(label);

    let bundled_fonts = BundledFontsDemo::new().render().common.fonts;
    for scale in [1.0, 2.0] {
        for (bundled, width, y, tint) in [
            (false, 222.0, -45.25, 0x1020_60ff),
            (false, 222.0, -90.75, 0x1020_90ff),
            (false, 222.0, -90.75, 0x6020_10e0),
            (false, 238.5, -1300.125, 0x1020_6080),
            (true, 211.75, -18.375, 0x1020_60ff),
            (true, 222.0, -45.25, 0x1020_90ff),
            (true, 209.25, -730.625, 0x6020_10ff),
        ] {
            if bundled {
                scene.set_embedded_fonts(bundled_fonts);
                scene.write_input("default-font-family", "XRack Demo".to_owned());
            } else {
                scene.set_embedded_fonts(None);
                scene.remove_input("default-font-family");
            }
            let target_node = &mut scene.children_mut()[0];
            target_node.write_input("width", Length(width));
            target_node.write_input("y", Length(y));
            target_node.write_input("color", Color(tint));
            let actual = cached.snapshot(&scene, 520, 300, scale, &input).unwrap();
            let expected = direct.snapshot(&scene, 520, 300, scale, &input).unwrap();
            assert_same_pixels(&actual, &expected);
        }
    }

    // Keep the byte ranges stable while replacing their glyphs between reflows.
    let first_text = scene.children[0].text("text").unwrap().to_owned();
    let second_text = first_text
        .replace("release", "version")
        .replace("Documents", "Report");
    assert_eq!(first_text.len(), second_text.len());
    for (frame, text) in [
        &first_text,
        &second_text,
        &second_text,
        &first_text,
        &first_text,
    ]
    .into_iter()
    .enumerate()
    {
        let target_node = &mut scene.children_mut()[0];
        target_node.write_input("text", text.as_str().to_owned());
        target_node.write_input("width", Length(212.0 + (frame % 3) as f64 * 9.25));
        target_node.write_input("y", Length(-40.375 - frame as f64 * 131.5));
        let actual = cached.snapshot(&scene, 520, 300, 2.0, &input).unwrap();
        let expected = direct.snapshot(&scene, 520, 300, 2.0, &input).unwrap();
        assert_same_pixels(&actual, &expected);
    }
}

#[test]
fn shared_label_reuses_layout_until_its_window_font_changes() {
    use xrack_runtime::{Color, Length, Node};

    let gpu = test_device().unwrap();
    let mut renderer = Renderer::with_device(gpu.clone()).unwrap();
    let input = Interaction::default();
    let mut scene = Node::new("Window", None);
    scene.set_embedded_fonts(BundledFontsDemo::new().render().common.fonts);
    scene.write_input("default-font-family", "XRack Demo".to_owned());
    scene.write_input("default-font-size", Length(8.0));
    let mut label = Node::new("Label", None);
    label.write_input("width", Length(54.0));
    label.write_input("height", Length(28.0));
    label.write_input("text", "WWWW".to_owned());
    scene.push_child(label.into_shared());

    let initial = renderer.snapshot(&scene, 160, 100, 2.0, &input).unwrap();
    renderer.snapshot(&scene, 160, 100, 2.0, &input).unwrap();
    let warm = renderer.snapshot(&scene, 160, 100, 2.0, &input).unwrap();
    assert_same_pixels(&initial, &warm);
    scene.write_input("default-font-size", Length(12.0));
    let updated = renderer.snapshot(&scene, 160, 100, 2.0, &input).unwrap();
    let mut fresh = Renderer::with_device(gpu).unwrap();
    let expected = fresh.snapshot(&scene, 160, 100, 2.0, &input).unwrap();
    assert_ne!(warm.rgba, updated.rgba);
    assert_same_pixels(&updated, &expected);

    // Warm the new font and admit the updated label before editing its paint.
    for _ in 0..2 {
        renderer.snapshot(&scene, 160, 100, 2.0, &input).unwrap();
    }
    scene.children_mut()[0].write_input("color", Color(0xb90c_29ff));
    let tinted = renderer.snapshot(&scene, 160, 100, 2.0, &input).unwrap();
    assert_ne!(updated.rgba, tinted.rgba);
    assert_same_pixels(
        &tinted,
        &fresh.snapshot(&scene, 160, 100, 2.0, &input).unwrap(),
    );

    for _ in 0..2 {
        renderer.snapshot(&scene, 160, 100, 2.0, &input).unwrap();
    }
    scene.children_mut()[0].write_input("opacity", 0.45);
    let faded = renderer.snapshot(&scene, 160, 100, 2.0, &input).unwrap();
    assert_ne!(tinted.rgba, faded.rgba);
    assert_same_pixels(
        &faded,
        &fresh.snapshot(&scene, 160, 100, 2.0, &input).unwrap(),
    );
}

#[test]
fn retained_label_layout_matches_fresh_rendering_after_text_style_and_size_changes() {
    use xrack_runtime::{Color, LayoutDirection, Length, Node, TextOverflow, TextWrap};

    let gpu = test_device().unwrap();
    let mut renderer = Renderer::with_device(gpu.clone()).unwrap();
    let input = Interaction::default();
    let mut scene = Node::new("Window", None);
    let mut label = Node::new("Label", None);
    label.write_input("width", Length(54.0));
    label.write_input("height", Length(28.0));
    label.write_input("font-size", Length(11.0));
    label.write_input("text", "A title with overflow".to_owned());
    label.write_input("overflow", TextOverflow::Elide);
    scene.push_child(label);

    let layout = renderer.layout_with_input(&scene, Size::new(80.0, 50.0), &input);
    let first = renderer
        .snapshot_prepared(&scene, layout.clone(), 160, 100, 2.0, &input)
        .unwrap();
    scene.children_mut()[0].write_input("text", "New words change the ellipsis".to_owned());
    let changed = renderer
        .snapshot_prepared(&scene, layout, 160, 100, 2.0, &input)
        .unwrap();
    assert_ne!(first.rgba, changed.rgba);
    let mut fresh = Renderer::with_device(gpu.clone()).unwrap();
    let expected = fresh.snapshot(&scene, 160, 100, 2.0, &input).unwrap();
    assert_same_pixels(&changed, &expected);
    scene.children_mut()[0].write_input("color", Color(0xffbe_52ff));
    let tinted = renderer.snapshot(&scene, 160, 100, 2.0, &input).unwrap();
    assert_ne!(changed.rgba, tinted.rgba);
    assert_same_pixels(
        &tinted,
        &fresh.snapshot(&scene, 160, 100, 2.0, &input).unwrap(),
    );

    for (width, wrap, direction, scale, bold) in [
        (
            54.0,
            TextWrap::WordWrap,
            LayoutDirection::LeftToRight,
            1.0,
            false,
        ),
        (
            38.0,
            TextWrap::WordWrap,
            LayoutDirection::LeftToRight,
            1.0,
            false,
        ),
        (
            54.0,
            TextWrap::NoWrap,
            LayoutDirection::RightToLeft,
            1.0,
            false,
        ),
        (
            54.0,
            TextWrap::NoWrap,
            LayoutDirection::RightToLeft,
            1.2,
            true,
        ),
    ] {
        let label = &mut scene.children_mut()[0];
        label.write_input("width", Length(width));
        label.write_input("wrap", wrap);
        scene.write_input("layout-direction", direction);
        renderer.set_text_scale(scale);
        renderer.set_system_bold_text(bold);
        let mut fresh = Renderer::with_device(gpu.clone()).unwrap();
        fresh.set_text_scale(scale);
        fresh.set_system_bold_text(bold);
        let expected = fresh.snapshot(&scene, 160, 100, 2.0, &input).unwrap();
        let actual = renderer.snapshot(&scene, 160, 100, 2.0, &input).unwrap();
        assert_same_pixels(&actual, &expected);
    }
}

#[test]
fn styled_text_incremental_layout_matches_fresh_renders_after_edits()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{MarkdownStream, Orientation, StyledText};

    let size = Size::new(640.0, 480.0);
    let prefix = long_styled_text_markdown(200)?;
    let mut scene = long_styled_text_scene(size, 200)?;
    let gpu = test_device()?;
    let mut renderer = Renderer::with_device(gpu.clone())?;
    let mut direct = Renderer::with_device(gpu)?;
    direct.set_styled_text_incremental_enabled(false);

    let original = format!("{prefix}尾段 · **build** · שלום");
    let appended = format!("{original}，接着输出 \r\n\r\n[结尾](end.xr#15) · 😀");
    let latin = "test **bidirectional layout** before\u{2029}after a separator\n\n".repeat(200);
    let mixed = format!("{latin}first right-to-left paragraph: שלום");
    let cases = [
        (original, false),
        (appended.clone(), true),
        (format!("{appended} · 完成报告"), true),
        (appended.replacen("**0000**", "*0000*", 1), false),
        (
            appended.replacen("example.invalid/0", "example.invalid/updated", 1),
            false,
        ),
        (latin, false),
        (mixed, true),
    ];
    let mut stream = MarkdownStream::default();
    for (source, should_reuse) in cases {
        scene.children_mut()[0].children_mut()[0].write_input("text", stream.update(&source)?);
        let mut reference = scene.clone();
        reference.children_mut()[0].children_mut()[0]
            .write_input("text", StyledText::from_markdown(&source)?);
        let before = renderer.styled_text_reused_fragments();
        let mut input = Interaction::default();
        let layout = renderer.layout_with_input(&scene, size, &input);
        let end = layout
            .at_path(&[0])
            .and_then(|viewport| viewport.scroll_on(Orientation::Vertical))
            .ok_or("missing rich-text viewport")?
            .max_offset;
        for offset in [720.25, end - 2.25] {
            assert!(input.accessibility_scroll_to(&layout, &[0], Orientation::Vertical, offset));
            let optimized = renderer.snapshot(&scene, 1280, 960, 2.0, &input)?;
            let expected = direct.snapshot(&reference, 1280, 960, 2.0, &input)?;
            assert_eq!(optimized.layout, expected.layout);
            assert_same_pixels(&optimized, &expected);
        }
        assert_eq!(
            renderer.styled_text_reused_fragments() > before,
            should_reuse
        );
    }
    Ok(())
}

#[test]
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn styled_text_reuses_selection_geometry_on_resize_and_invalidates_on_font_change()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_layout::{LayoutNode, VisualTextLine};
    use xrack_runtime::Length;

    fn first_shape(layout: &LayoutNode) -> &VisualTextLine {
        let plan = layout
            .at_path(&[0, 0])
            .unwrap()
            .styled_text
            .as_ref()
            .unwrap();
        let (shape, range, _) = plan.fragments[0].selection_geometry().unwrap();
        assert_eq!(range, 0..4);
        shape
    }

    let size = Size::new(640.0, 480.0);
    let mut scene = long_styled_text_scene(size, 200)?;
    let mut renderer = test_renderer()?;
    let input = Interaction::default();
    let initial = renderer.layout_with_input(&scene, size, &input);

    scene.children_mut()[0].children_mut()[0].write_input("width", Length(280.0));
    let narrow = renderer.layout_with_input(&scene, size, &input);
    assert!(std::ptr::eq(first_shape(&initial), first_shape(&narrow)));
    scene.children_mut()[0].children_mut()[0].write_input("width", Length(440.0));
    let wide = renderer.layout_with_input(&scene, size, &input);
    assert!(std::ptr::eq(first_shape(&narrow), first_shape(&wide)));

    scene.children_mut()[0].children_mut()[0].write_input("font-size", Length(24.0));
    let larger = renderer.layout_with_input(&scene, size, &input);
    assert_ne!(first_shape(&wide), first_shape(&larger));
    Ok(())
}

#[test]
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn styled_text_reuses_a_layout_across_certified_widths() -> Result<(), Box<dyn std::error::Error>> {
    use std::rc::Rc;
    use xrack_layout::{LayoutNode, StyledTextLayout};
    use xrack_runtime::{Length, Node, TextHorizontalAlignment};

    fn plan(layout: &LayoutNode) -> &Rc<StyledTextLayout> {
        layout
            .at_path(&[0, 0])
            .unwrap()
            .styled_text
            .as_ref()
            .unwrap()
    }

    let size = Size::new(900.0, 480.0);
    let mut scene = long_styled_text_scene(size, 240)?;
    let mut renderer = test_renderer()?;
    let input = Interaction::default();
    let layout_at = |renderer: &mut Renderer, scene: &mut Node, width| {
        scene.children_mut()[0].children_mut()[0].write_input("width", Length(width));
        renderer.layout_with_input(scene, size, &input)
    };

    layout_at(&mut renderer, &mut scene, 750.0);
    let first = layout_at(&mut renderer, &mut scene, 760.0);
    let second = layout_at(&mut renderer, &mut scene, 780.0);
    assert_ne!(
        first.at_path(&[0, 0]).unwrap().bounds.width,
        second.at_path(&[0, 0]).unwrap().bounds.width
    );
    assert!(Rc::ptr_eq(plan(&first), plan(&second)));

    scene.children_mut()[0].children_mut()[0]
        .write_input("horizontal-alignment", TextHorizontalAlignment::Center);
    let first = layout_at(&mut renderer, &mut scene, 760.0);
    let second = layout_at(&mut renderer, &mut scene, 780.0);
    assert_ne!(
        plan(&first).fragments[0].bounds.x,
        plan(&second).fragments[0].bounds.x
    );
    Ok(())
}

#[test]
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn large_styled_text_keeps_culling_and_selection_after_reflow_and_append()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Length, Orientation, StyledText, TextCommand, ViewportHandle};

    let size = Size::new(480.0, 320.0);
    let mut source = long_styled_text_markdown(6000)?;
    let mut scene = long_styled_text_scene(size, 6000)?;
    let handle = ViewportHandle::default();
    handle.bind_offset(
        Orientation::Vertical,
        || Length(-f64::from(f32::MAX)),
        |_| {},
    );
    scene.children_mut()[0].set_viewport_handle(&handle);
    let gpu = test_device()?;
    let mut optimized = Renderer::with_device(gpu.clone())?;
    let mut direct = Renderer::with_device(gpu)?;
    direct.set_styled_text_culling_enabled(false);
    direct.set_styled_text_incremental_enabled(false);

    for (width, appended) in [(440.0, false), (280.0, false), (280.0, true)] {
        scene.children_mut()[0].children_mut()[0].write_input("width", Length(width));
        if appended {
            source.push_str("**Latest update** · [build](out.xr:4) · שלום 🌐\n");
            scene.children_mut()[0].children_mut()[0]
                .write_input("text", StyledText::from_markdown(&source)?);
        }
        let culling_before = optimized.styled_text_culled_fragments();
        let reuse_before = optimized.styled_text_reused_fragments();
        let mut input = Interaction::default();
        let layout = optimized.layout_with_input(&scene, size, &input);
        let target = input
            .accessibility_target(&scene, &layout, &[0, 0])
            .ok_or("missing text selection target")?;
        input.focus_target(&scene, &layout, target);
        input.sync_editor(&scene);
        let text = scene.children[0].children[0]
            .text("text")
            .ok_or("missing rich text")?;
        let anchor = text
            .trim_end()
            .rfind('\n')
            .ok_or("missing final paragraph")?
            + 1;
        input.apply_text_selection(
            &scene,
            TextCommand::SetSelection {
                anchor: anchor as i64,
                focus: text.len() as i64,
            },
        );
        let actual = optimized.snapshot(&scene, 960, 640, 2.0, &input)?;
        let expected = direct.snapshot(&scene, 960, 640, 2.0, &input)?;
        assert_eq!(actual.layout, expected.layout);
        assert_same_pixels(&actual, &expected);
        assert!(optimized.styled_text_culled_fragments() - culling_before > 32_768);
        if appended {
            assert!(optimized.styled_text_reused_fragments() - reuse_before > 32_768);
        }
    }
    Ok(())
}

#[test]
fn dials_handle_limits_wrap_and_relative_dragging() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = ControlsDemo::new();
    let mut input = Interaction::default();
    let rotary = [7, 3];
    let phase = [7, 4];
    let linear = [7, 5];
    let scene = ui.render();
    let before = renderer.snapshot(&scene, 540, 652, 1.0, &input).unwrap();
    let layout = &before.layout;
    let geometry = |path: &[usize]| {
        DialGeometry::new(
            layout.at_path(path).unwrap().bounds,
            scene.at_path(path).unwrap(),
        )
    };
    let apply = |ui: &mut ControlsDemo, event: RangeInput| {
        ui.adjust_range_at(&ui.render(), &event.path, event.action)
    };
    let near = |actual: f64, expected: f64| {
        assert!((actual - expected).abs() < 1e-4, "{actual} != {expected}")
    };
    let rotary_geometry = geometry(&rotary);
    let filled = rotary_geometry.position(0.25);
    let empty = rotary_geometry.position(0.8);
    assert_eq!(
        before.pixel(filled.x as u32, filled.y as u32),
        Some([0x53, 0x6d, 0xfe, 255])
    );
    assert_eq!(
        before.pixel(empty.x as u32, empty.y as u32),
        Some([0x58, 0x65, 0x82, 255])
    );

    input.pointer_move(&scene, layout, rotary_geometry.position(0.75));
    input.pointer_press();
    let press = input.slider_press(&scene, layout).unwrap();
    assert_eq!(press.path, rotary);
    assert!(apply(&mut ui, press));
    near(ui.get_rotation(), 25.0);
    let gap = Point {
        x: rotary_geometry.center.x,
        y: rotary_geometry.center.y + rotary_geometry.track_radius,
    };
    for point in [rotary_geometry.position(0.95), gap] {
        let scene = ui.render();
        input.pointer_move(&scene, layout, point);
        assert!(apply(&mut ui, input.slider_drag(&scene, layout).unwrap()));
    }
    assert_eq!(ui.get_rotation(), 50.0);
    let scene = ui.render();
    input.pointer_move(&scene, layout, rotary_geometry.position(0.05));
    assert!(input.slider_drag(&scene, layout).is_none());
    input.pointer_move(&scene, layout, gap);
    assert!(apply(&mut ui, input.slider_drag(&scene, layout).unwrap()));
    assert!(ui.get_rotation() > 0.0 && ui.get_rotation() < 50.0);
    let scene = ui.render();
    input.pointer_move(&scene, layout, rotary_geometry.center);
    assert!(input.slider_drag(&scene, layout).is_none());
    input.pointer_move(&scene, layout, rotary_geometry.position(0.3));
    assert!(input.slider_drag(&scene, layout).is_none());
    assert!(apply(
        &mut ui,
        input.slider_release(&scene, layout).unwrap()
    ));
    assert_eq!(ui.get_dial_releases(), 1);
    near(ui.get_dial_last_release(), ui.get_rotation());
    assert_eq!(ui.get_dial_changes(), 4);
    for (key, expected) in [
        (SliderKey::Home, -50.0),
        (SliderKey::Up, -45.0),
        (SliderKey::End, 50.0),
    ] {
        let scene = ui.render();
        assert!(apply(
            &mut ui,
            input.slider_key(&scene, layout, key, true).unwrap()
        ));
        near(ui.get_rotation(), expected);
        let release = input.slider_key(&ui.render(), layout, key, false).unwrap();
        assert!(apply(&mut ui, release));
    }

    let phase_geometry = geometry(&phase);
    let scene = ui.render();
    input.pointer_move(&scene, layout, phase_geometry.position(0.95));
    input.pointer_press();
    assert!(input.slider_press(&scene, layout).is_none());
    input.pointer_move(&scene, layout, phase_geometry.position(0.05));
    assert!(apply(&mut ui, input.slider_drag(&scene, layout).unwrap()));
    near(
        ui.render()
            .at_path(&phase)
            .unwrap()
            .number("value")
            .unwrap(),
        5.0,
    );
    assert!(input.slider_release(&ui.render(), layout).is_some());
    for (key, expected) in [
        (SliderKey::End, 100.0),
        (SliderKey::Right, 0.0),
        (SliderKey::Left, 100.0),
    ] {
        let scene = ui.render();
        let press = input.slider_key(&scene, layout, key, true).unwrap();
        assert!(apply(&mut ui, press));
        assert_eq!(
            ui.render().at_path(&phase).unwrap().number("value"),
            Some(expected)
        );
    }

    let linear_geometry = geometry(&linear);
    let center = linear_geometry.center;
    let quarter = linear_geometry.face_radius * 0.5;
    for (mode, inactive, active, expected) in [
        (
            DialInputMode::Horizontal,
            Point {
                x: center.x,
                y: center.y - quarter,
            },
            Point {
                x: center.x + quarter,
                y: center.y - quarter,
            },
            60.0,
        ),
        (
            DialInputMode::Vertical,
            Point {
                x: center.x + quarter,
                y: center.y,
            },
            Point {
                x: center.x + quarter,
                y: center.y - quarter,
            },
            85.0,
        ),
    ] {
        ui.set_linear_mode(mode);
        let scene = ui.render();
        input.pointer_move(&scene, layout, center);
        input.pointer_press();
        assert!(input.slider_press(&scene, layout).is_none());
        input.pointer_move(&scene, layout, inactive);
        assert!(input.slider_drag(&scene, layout).is_none());
        input.pointer_move(&scene, layout, active);
        assert!(apply(&mut ui, input.slider_drag(&scene, layout).unwrap()));
        near(
            ui.render()
                .at_path(&linear)
                .unwrap()
                .number("value")
                .unwrap(),
            expected,
        );
        assert!(input.slider_release(&ui.render(), layout).is_some());
    }
    ui.set_muted(true);
    assert!(!ui.adjust_range_at(&ui.render(), &rotary, RangeAction::Decrease));
    let frame = renderer
        .snapshot(&ui.render(), 540, 652, 1.0, &input)
        .unwrap();
    assert_ne!(before.rgba, frame.rgba);
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("dial.png"))
            .unwrap();
    }
}

#[test]
fn form_links_text_and_reflows_imported_grid_and_model() {
    let mut renderer = test_renderer().unwrap();
    let mut form = FormDemo::new();
    let scene = form.render();
    assert!(scene.find("preview").is_none());
    assert_eq!(
        scene.find("label").unwrap().children[0].text("text"),
        Some("Search terms")
    );
    let field = [0, 2, 0, 1];
    let meter = [0, 4, 0];
    let scroll = [0, 6];
    let mut input = Interaction::default();
    let before = renderer.snapshot(&scene, 560, 428, 1.0, &input).unwrap();
    let bounds = before.layout.at_path(&field).unwrap().bounds;
    assert!(bounds.x > before.layout.at_path(&[0, 2, 0, 0]).unwrap().bounds.x);
    assert_eq!(before.layout.at_path(&meter).unwrap().bounds.width, 256.0);
    input.pointer_move(
        &scene,
        &before.layout,
        Point {
            x: bounds.x + 10.0,
            y: bounds.y + 15.0,
        },
    );
    input.pointer_press();
    input.sync_editor(&scene);
    assert!(input.is_focused(&field));
    input
        .editor
        .as_mut()
        .unwrap()
        .set_preedit("ni".into(), Some((2, 2)));
    let preedit = renderer.snapshot(&scene, 560, 428, 1.0, &input).unwrap();
    assert_ne!(before.rgba, preedit.rgba);
    assert!(form.get_query().is_empty());

    let value = input
        .editor
        .as_mut()
        .unwrap()
        .apply("", EditAction::Insert("你好"))
        .unwrap();
    assert!(form.edit_at(&scene, &field, value));
    assert_eq!(form.get_query(), "你好");
    assert_eq!(form.get_edits(), 1);
    let updated = form.render();
    assert_eq!(
        updated.find("preview").unwrap().text("text"),
        Some("Preview:你好")
    );
    let transition = SceneTransition::between(&scene, &updated);
    let frame = transition.frame(&updated, std::time::Duration::from_millis(110));
    let mid = renderer.snapshot(&frame, 560, 428, 1.0, &input).unwrap();
    assert_eq!(mid.layout.at_path(&meter).unwrap().bounds.width, 320.0);
    assert!(form.dispatch_at(&updated, &field, "accepted"));
    assert_eq!(form.get_submissions(), 1);
    assert_eq!(
        form.get_last_result(),
        2,
        "child and root calls run before the result is read"
    );
    assert_eq!(form.invoke_result_length(4), 5);
    form.on_result_length(|value| value * 2);
    assert_eq!(form.invoke_result_length(4), 8);
    assert!(form.dispatch_at(&form.render(), &field, "accepted"));
    assert_eq!(
        form.get_last_result(),
        4,
        "DSL invocation reaches the Rust handler"
    );
    let scene = form.render();
    let after = renderer.snapshot(&scene, 560, 428, 1.0, &input).unwrap();
    let viewport = after.layout.at_path(&scroll).unwrap();
    assert!(viewport.scroll.unwrap().max_offset > 0.0);
    input.pointer_move(
        &scene,
        &after.layout,
        Point {
            x: viewport.bounds.x + 10.0,
            y: viewport.bounds.y + 10.0,
        },
    );
    assert!(input.scroll_y(&after.layout, 35.0));
    let scrolled = renderer.snapshot(&scene, 560, 428, 1.0, &input).unwrap();
    assert_eq!(
        scrolled
            .layout
            .at_path(&scroll)
            .unwrap()
            .scroll
            .unwrap()
            .offset,
        35.0
    );
    assert_ne!(scrolled.rgba, after.rgba);
    form.set_suggestions(vec!["更新后的模型".into()]);
    let updated = form.render();
    let model = updated.at_path(&[0, 6, 0, 0]).unwrap();
    assert_eq!(model.children.len(), 1);
    assert_eq!(model.children[0].text("text"), Some("1  更新后的模型"));
    assert!(form.dispatch("show-list", "clicked"));
    assert!(!form.get_show_suggestions());
    assert!(form.render().find("suggestions-view").is_none());
    form.set_query(String::new());
    assert!(form.render().find("preview").is_none());
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        after
            .save_png(std::path::Path::new(&path).join("form-demo.png"))
            .unwrap();
    }
}

#[test]
fn styled_editor_uses_the_same_glyph_positions_for_display_and_hits() {
    use xrack_layout::Rect;
    use xrack_runtime::{Color, Length, Node, StyledRun, StyledText, TextStyle};
    let mut renderer = test_renderer().unwrap();
    let text = "Hello Hello\n北 e\u{301} 👩‍💻\nאבג English";
    let mut window = Node::new("Window", None);
    let mut area = Node::new("TextArea", Some("body"));
    for (name, number) in [("width", 350.), ("height", 170.), ("font-size", 22.)] {
        area.write_input(name, Length(number));
    }
    area.write_input("text", text.to_string());
    let style = TextStyle {
        bold: true,
        underline: true,
        color: Some(Color(0xed2358ff)),
        ..Default::default()
    };
    let formatted = StyledText::from_runs(
        text,
        vec![
            StyledRun {
                start: 6,
                end: 11,
                style: style.clone(),
            },
            StyledRun {
                start: 12,
                end: text.len(),
                style: TextStyle {
                    italic: true,
                    ..style.clone()
                },
            },
        ],
    )
    .unwrap();
    let bounds = Rect::new(0., 0., 350., 170.);
    window.push_child(area);
    let input = Interaction::default();
    let plain = renderer.snapshot(&window, 350, 170, 1., &input).unwrap();
    window.children_mut()[0].write_input("styled-content", formatted.clone());
    let rich = renderer.snapshot(&window, 350, 170, 1., &input).unwrap();
    assert_ne!(plain.rgba, rich.rgba);
    assert!(
        rich.rgba
            .chunks_exact(4)
            .any(|p| p[0] > 190 && p[1] < 90 && p[2] < 140)
    );
    let node = &window.children[0];
    let layout = renderer.text.text_area_layout(node, bounds, text);
    for offset in [0, 1, 5, 6, 9, 11] {
        let position = TextPosition {
            offset,
            trailing: false,
        };
        // caret_point returns line-local coordinates. hit takes a point
        // in the editor's parent space, including its content inset.
        let mut location = layout.caret_point(text, position, |_| panic!("expected shaped caret"));
        location.x += layout.area.x;
        location.y += layout.area.y;
        let hit = layout.hit(text, location, Point { x: 0., y: 0. }, |_| {
            panic!("expected shaped hit")
        });
        assert_eq!(hit.offset, offset);
    }
    let stale = StyledText::from_runs(
        "another string",
        vec![StyledRun {
            start: 1,
            end: 4,
            style,
        }],
    )
    .unwrap();
    window.children_mut()[0].write_input("styled-content", stale);
    let fallback = renderer.snapshot(&window, 350, 170, 1., &input).unwrap();
    assert_same_pixels(&fallback, &plain);
    window.children_mut()[0].write_input("styled-content", formatted);
    let again = renderer.snapshot(&window, 350, 170, 1., &input).unwrap();
    assert_same_pixels(&again, &rich);
}

#[test]
fn styled_text_shapes_bidi_spans_and_elides_without_losing_the_source_text() {
    use layout_ui::StyledTextDemo;
    use xrack_layout::Rect;
    use xrack_renderer_wgpu::Snapshot;
    use xrack_runtime::{Color, StyledRun, StyledText, TextStyle};

    let mut renderer = test_renderer().unwrap();
    let mut ui = StyledTextDemo::new();
    let initial = ui.get_body();
    assert!(initial.text().contains("Bold, Italic, xrackc"));
    assert!(initial.runs().iter().any(|run| run.style.monospace));

    let body = "א ב\n\nHIDDEN";
    let start_of_tail = body.find("HIDDEN").unwrap();
    let span = |start, end, rgba| StyledRun {
        start,
        end,
        style: TextStyle {
            color: Some(Color(rgba)),
            bold: true,
            ..Default::default()
        },
    };
    ui.set_body(
        StyledText::from_runs(
            body,
            vec![
                span(0, "א".len(), 0xff0000ff),
                span("א ".len(), "א ב".len(), 0x00ff00ff),
                span(start_of_tail, body.len(), 0x0050ffff),
            ],
        )
        .unwrap(),
    );

    let colored_x = |snapshot: &Snapshot, rect: Rect, channel: usize| {
        (rect.x as u32..(rect.x + rect.width) as u32).find(|&x| {
            (rect.y as u32..(rect.y + rect.height) as u32).any(|y| {
                let pixel = snapshot.pixel(x, y).unwrap();
                pixel[channel] > 100
                    && (0..3)
                        .filter(|&other| other != channel)
                        .all(|other| u16::from(pixel[channel]) > u16::from(pixel[other]) + 48)
            })
        })
    };
    let input = Interaction::default();
    let scene = ui.render_shared();
    let full = renderer.snapshot(&scene, 460, 268, 1.0, &input).unwrap();
    let bounds = full.layout.at_path(&[1]).unwrap().bounds;
    let red = colored_x(&full, bounds, 0).expect("red alef");
    let green = colored_x(&full, bounds, 1).expect("green bet");
    assert!(green < red, "right-to-left style order");
    assert!(
        colored_x(&full, bounds, 2).is_some(),
        "visible second paragraph"
    );

    ui.set_compact(true);
    let scene = ui.render_shared();
    let clipped = renderer.snapshot(&scene, 460, 268, 1.0, &input).unwrap();
    let visible = clipped.layout.at_path(&[1]).unwrap().bounds;
    assert!(visible.height < bounds.height);
    assert_eq!(colored_x(&clipped, visible, 2), None);
    assert_eq!(scene.at_path(&[1]).unwrap().text("text"), Some(body));
}

#[test]
fn text_selection_colors_keep_shaping_and_match_between_backends() {
    use form_ui::SelectionColorsDemo;
    use xrack_layout::Rect;
    use xrack_renderer_wgpu::Snapshot;
    use xrack_runtime::{Color, Node, TextCommand};

    const HIGHLIGHT: [u8; 4] = [0x70, 0x46, 0xbf, 0xff];
    const SELECTED: [u8; 4] = [0xff, 0xeb, 0x9a, 0xff];
    const NORMAL: [u8; 4] = [0x83, 0xc7, 0xff, 0xff];
    const LINK: [u8; 4] = [0xed, 0xb0, 0x85, 0xff];

    fn selected_frame(renderer: &mut Renderer, scene: &Node, field: usize) -> Snapshot {
        let mut input = Interaction::default();
        let initial = renderer.snapshot(scene, 496, 316, 1.0, &input).unwrap();
        let path = [field];
        let target = input
            .accessibility_target(scene, &initial.layout, &path)
            .unwrap();
        input.focus_target(scene, &initial.layout, target);
        input.sync_editor(scene);
        let text = scene.at_path(&path).unwrap().text("text").unwrap();
        let anchor = text.find("office").unwrap() + 2;
        let focus = text.find("Done").unwrap();
        input.apply_text_selection(
            scene,
            TextCommand::SetSelection {
                anchor: anchor as i64,
                focus: focus as i64,
            },
        );
        renderer.snapshot(scene, 496, 316, 1.0, &input).unwrap()
    }

    fn count(frame: &Snapshot, bounds: Rect, rgba: [u8; 4]) -> usize {
        (bounds.y as u32..(bounds.y + bounds.height) as u32)
            .flat_map(|y| (bounds.x as u32..(bounds.x + bounds.width) as u32).map(move |x| (x, y)))
            .filter(|(x, y)| frame.pixel(*x, *y) == Some(rgba))
            .count()
    }

    let mut renderer = test_renderer().unwrap();
    let mut aot = SelectionColorsDemo::new();
    let interpreted = interpret_example("examples/form/form.xr")
        .create("SelectionColorsDemo")
        .unwrap();
    let opaque_aot = aot.render_shared();
    let opaque_interp = interpreted.render_shared();
    aot.set_selected_ink(Color(0x12ab3400));
    interpreted
        .set("selected-ink", Color(0x12ab3400).into())
        .unwrap();
    let transparent_aot = aot.render_shared();
    let transparent_interp = interpreted.render_shared();
    assert!(opaque_aot.same_frame_inputs(&transparent_aot));
    assert!(opaque_interp.same_frame_inputs(&transparent_interp));

    for field in 0..3 {
        let opaque = selected_frame(&mut renderer, &opaque_aot, field);
        assert_same_pixels(
            &opaque,
            &selected_frame(&mut renderer, &opaque_interp, field),
        );
        let transparent = selected_frame(&mut renderer, &transparent_aot, field);
        assert_same_pixels(
            &transparent,
            &selected_frame(&mut renderer, &transparent_interp, field),
        );
        let bounds = opaque.layout.at_path(&[field]).unwrap().bounds;
        let glyph_pixels = count(&opaque, bounds, SELECTED);
        assert!(
            glyph_pixels > 12,
            "field {field} is missing the selected glyph color"
        );
        assert!(count(&opaque, bounds, HIGHLIGHT) > glyph_pixels);
        assert_eq!(count(&transparent, bounds, SELECTED), 0);
        assert!(count(&transparent, bounds, HIGHLIGHT) > count(&opaque, bounds, HIGHLIGHT));
        assert!(count(&opaque, bounds, NORMAL) > 12);
        for original in [NORMAL, LINK] {
            assert_eq!(
                count(&opaque, bounds, original),
                count(&transparent, bounds, original),
                "normal ink leaked behind transparent selection in field {field}",
            );
        }
    }
}

#[test]
fn selectable_styled_text_keeps_link_activation_and_copies_plain_text_in_both_backends() {
    use layout_ui::StyledTextDemo;
    use xrack_renderer_wgpu::preview::{PointerContact, PreviewScene};
    use xrack_runtime::{KeyEvent, KeyModifiers, PointerButton, PointerEvent, StyledText};

    fn exercise(
        renderer: &mut Renderer,
        ui: Box<dyn Component>,
        document: &str,
        read: impl Fn() -> (String, String),
    ) {
        let mut preview = PreviewScene::new(ui);
        preview.advance(renderer);
        let (scene, layout, _) = preview.inspect_frame().unwrap();
        let body = layout.at_path(&[1]).unwrap();
        let link = body.text_link_regions().next().unwrap().1;
        let start = Point {
            x: link.x + 2.0,
            y: link.y + link.height / 2.0,
        };
        let end = Point {
            x: body.bounds.x + body.bounds.width - 2.0,
            y: body.bounds.y + body.bounds.height - 2.0,
        };
        let mut native = Interaction::default();
        native.pointer_move(scene, layout, start);
        native.pointer_press_in_scene(scene, layout);
        native.pointer_move(
            scene,
            layout,
            Point {
                x: link.x + link.width - 2.0,
                y: start.y,
            },
        );
        assert!(
            native
                .hovered
                .as_ref()
                .is_some_and(|target| target.text_link_index() == Some(0))
        );
        assert!(native.pointer_release_target().is_none());
        let contact = PointerContact {
            id: 41,
            primary: true,
            event: PointerEvent {
                button: PointerButton::Primary,
                ..Default::default()
            },
        };
        assert!(preview.press_contact(contact, start, false));
        preview.advance(renderer);
        assert!(preview.move_contact(contact, end));
        preview.advance(renderer);
        preview.finish_contact(contact, end, false, false);
        preview.advance(renderer);
        let (selected, link) = read();
        assert!(selected.contains("code"), "{selected:?}");
        assert!(document.contains(&selected));
        assert!(link.is_empty());

        let key = |key: &str| KeyEvent {
            key: key.into(),
            modifiers: KeyModifiers {
                control: true,
                primary: true,
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(preview.keyboard_for_platform(renderer, &key("c"), true, false));
        assert_eq!(
            preview.take_clipboard_request().unwrap().text.as_deref(),
            Some(selected.as_str())
        );
        assert!(preview.keyboard_for_platform(renderer, &key("a"), true, false));
        preview.advance(renderer);
        assert_eq!(read().0, document);
        let home = KeyEvent {
            key: "Home".into(),
            ..Default::default()
        };
        assert!(preview.keyboard_for_platform(renderer, &home, true, false));
        preview.advance(renderer);
        let extend = KeyEvent {
            key: "ArrowRight".into(),
            modifiers: KeyModifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        };
        for _ in 0..5 {
            assert!(preview.keyboard_for_platform(renderer, &extend, true, false));
            preview.advance(renderer);
        }
        assert_eq!(read().0, "Bold ");
        preview.click(start);
        preview.advance(renderer);
        assert_eq!(read().1, "#target");
    }

    let mut renderer = test_renderer().unwrap();
    let intro = "**Bold** [long link](#target), éclair and `code`.\n\nمرحبا XRack";
    let long = format!(
        "{intro}\n\n{}",
        "More content in the same selectable reply. ".repeat(128)
    );
    let module = interpret_example("examples/layout/layout.xr");
    for source in [intro, long.as_str()] {
        let document = StyledText::from_markdown(source).unwrap();
        let mut aot = StyledTextDemo::new();
        aot.set_selectable(true);
        aot.set_body(document.clone());
        let control = aot.as_weak().upgrade().unwrap();
        exercise(&mut renderer, Box::new(aot), document.text(), || {
            (control.get_selected(), control.get_last_link())
        });
        let interpreted = module.create("StyledTextDemo").unwrap();
        interpreted.set("selectable", true.into()).unwrap();
        interpreted.set("body", document.clone().into()).unwrap();
        let control = interpreted.clone();
        let get = |name| match control.get(name).unwrap() {
            Value::String(value) => value,
            value => panic!("expected string, got {value:?}"),
        };
        exercise(
            &mut renderer,
            Box::new(interpreted),
            document.text(),
            || (get("selected"), get("last-link")),
        );
    }
}

#[test]
fn wrapped_text_link_geometry_tracks_gpu_paint_and_focus() {
    use layout_ui::StyledTextDemo;
    use xrack_runtime::StyledText;

    let mut renderer = test_renderer().unwrap();
    let mut ui = StyledTextDemo::new();
    ui.set_body(StyledText::from_markdown(
        "See [**wrapping links** follow the paint geometry across lines of inline text](#wrapped).",
    ).unwrap());
    let mut input = Interaction::default();
    let scene = ui.render_shared();
    let normal = renderer.snapshot(&scene, 460, 268, 1.0, &input).unwrap();
    let link_bounds: Vec<_> = normal
        .layout
        .at_path(&[1])
        .unwrap()
        .text_link_regions()
        .filter_map(|(index, region)| (index == 0).then_some(region))
        .collect();
    assert!(link_bounds.iter().any(|region| region.y > link_bounds[0].y));
    for rect in &link_bounds {
        assert!(
            (rect.y as u32..(rect.y + rect.height) as u32).any(|y| {
                (rect.x as u32..(rect.x + rect.width) as u32).any(|x| {
                    let [r, g, b, _] = normal.pixel(x, y).unwrap();
                    r > 100 && g > r.saturating_add(45) && b >= g
                })
            }),
            "missing link-colored pixels in {rect:?}"
        );
        input.pointer_move(
            &scene,
            &normal.layout,
            Point {
                x: rect.x + rect.width * 0.5,
                y: rect.y + rect.height * 0.5,
            },
        );
        assert_eq!(input.hovered.as_ref().unwrap().text_link_index(), Some(0));
    }
    input.focus_next(&scene, &normal.layout, false);
    let focused = renderer.snapshot(&scene, 460, 268, 1.0, &input).unwrap();
    assert!(link_bounds.iter().any(|rect| {
        (rect.y as u32..(rect.y + rect.height) as u32).any(|y| {
            (rect.x as u32..(rect.x + rect.width) as u32)
                .any(|x| normal.pixel(x, y) != focused.pixel(x, y))
        })
    }));
}

#[test]
fn preview_places_the_text_caret_and_preserves_drag_and_shift_anchors() {
    use xrack_layout::{Interaction, TextEdit, TextPosition};
    use xrack_renderer_wgpu::preview::{PointerContact, PreviewScene};
    use xrack_runtime::{Component, KeyEvent, KeyModifiers, PointerEvent};

    let mut ui = BidiEditorDemo::new();
    ui.set_line("abcdef".into());
    let document = "alpha\nβeta\ngamma";
    ui.set_document(document.into());
    let mut renderer = test_renderer().unwrap();
    let size = Size::new(520.0, 300.0);
    let input = Interaction::default();
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), size, &input);
    let line_path = [0, 1];
    let line = layout.at_path(&line_path).unwrap().bounds;
    let entry = scene.at_path(&line_path).unwrap();
    let value = ui.get_line();
    let line_point = |offset| {
        let mut editor = TextEdit::at_end(&value);
        editor.place_caret(
            &value,
            TextPosition {
                offset,
                trailing: false,
            },
            false,
        );
        Point {
            x: renderer
                .text
                .single_line_caret_x(entry, line, &value, Some(&editor)),
            y: line.y + line.height * 0.5,
        }
    };
    let first = line_point(0);
    let start = line_point(1);
    let end = line_point(4);
    let extend = line_point(5);
    let paragraph_path = [0, 3];
    let paragraph = layout.at_path(&paragraph_path).unwrap().bounds;
    let node = scene.at_path(&paragraph_path).unwrap();
    let geometry = renderer.text.text_area_layout(node, paragraph, document);
    let paragraph_point = |offset| {
        let caret = geometry.caret_point(
            document,
            TextPosition {
                offset,
                trailing: false,
            },
            |text| renderer.text.advance_node(node, text),
        );
        Point {
            x: geometry.area.x + caret.x,
            y: geometry.area.y + caret.y + geometry.line_height * 0.5,
        }
    };
    let multiline_start = paragraph_point(1);
    let multiline_end = paragraph_point("alpha\nβ".len());
    let copy = KeyEvent {
        key: "c".into(),
        modifiers: KeyModifiers {
            control: true,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    preview.render_animated(&mut renderer).unwrap();
    preview.click(first);
    assert!(preview.keyboard(
        &mut renderer,
        &KeyEvent {
            key: "X".into(),
            text: "X".into(),
            ..Default::default()
        },
        true
    ));
    assert_eq!(ui.get_line(), "Xabcdef");
    ui.set_line("abcdef".into());
    preview.render_animated(&mut renderer).unwrap();

    let contact = PointerContact {
        id: 1,
        primary: true,
        event: PointerEvent::default(),
    };
    assert!(preview.press_contact(contact, start, false));
    assert!(preview.move_contact(contact, end));
    assert!(preview.finish_contact(contact, end, false, false));
    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.keyboard(&mut renderer, &copy, true));
    assert_eq!(
        preview.take_clipboard_request().unwrap().text.as_deref(),
        Some("bcd")
    );

    let shift = PointerContact {
        event: PointerEvent {
            modifiers: KeyModifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        },
        ..contact
    };
    assert!(preview.press_contact(shift, extend, false));
    assert!(preview.finish_contact(shift, extend, true, false));
    assert!(preview.keyboard(&mut renderer, &copy, true));
    assert_eq!(
        preview.take_clipboard_request().unwrap().text.as_deref(),
        Some("bcde")
    );

    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.press_contact(contact, multiline_start, false));
    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.move_contact(contact, multiline_end));
    assert!(preview.finish_contact(contact, multiline_end, false, false));
    assert!(preview.keyboard(&mut renderer, &copy, true));
    assert_eq!(
        preview.take_clipboard_request().unwrap().text.as_deref(),
        Some("lpha\nβ")
    );
}

#[test]
fn media_texture_updates_pixels_without_affecting_layout() {
    use xrack_runtime::{MediaFrame, MediaSlot, Node};

    let mut renderer = test_renderer().unwrap();
    let mut root = Node::new("Window", None);
    let mut media = Node::new("MediaPlayer", Some("video"));
    let slot = std::rc::Rc::new(MediaSlot::default());
    slot.populate(&mut media, "video.xr");
    let frame = |pixel: [u8; 4]| MediaFrame::new([4, 4], pixel.repeat(16)).unwrap();
    media.media_view_mut().frame = Some(frame([255, 0, 0, 255]));
    root.push_child(media);
    let before = root.clone();
    let input = Interaction::default();
    let first = renderer.snapshot(&before, 320, 180, 1.0, &input).unwrap();
    root.children_mut()[0].media_view_mut().frame = Some(frame([0, 255, 0, 255]));
    assert!(before.same_frame_inputs(&root));
    assert!(!before.children[0].same_paint_inputs(
        &root.children[0],
        xrack_runtime::PaintComparison::OpacityLayer
    ));
    let next = renderer.snapshot(&root, 320, 180, 1.0, &input).unwrap();
    assert_eq!(first.pixel(160, 90), Some([255, 0, 0, 255]));
    assert_eq!(next.pixel(160, 90), Some([0, 255, 0, 255]));
}

#[test]
fn inherited_text_alignment_keeps_drawn_text_links_and_editor_hits_in_sync() {
    use xrack_layout::{Interaction, Point, Size};
    use xrack_renderer_wgpu::PointerCaret;
    use xrack_runtime::Component;

    let mut renderer = test_renderer().unwrap();

    fn exercise(renderer: &mut Renderer, ui: &mut impl Component) -> [Vec<u8>; 2] {
        let size = Size::new(500.0, 300.0);
        let mut images = [Vec::new(), Vec::new()];
        for (iteration, rtl) in [true, false].into_iter().enumerate() {
            let input = Interaction::default();
            let (scene, layout) = renderer.prepare_scene(ui, ui.render_shared(), size, &input);
            let slot = |id| {
                scene
                    .children
                    .iter()
                    .position(|node| node.element_id() == Some(id))
                    .unwrap()
            };
            let details = layout.at_path(&[slot("details")]).unwrap();
            let (index, link) = details.text_link_regions().next().unwrap();
            // The link can straddle the midpoint when the Arabic fallback
            // is wider. Check the actual line edge and the link's hit region.
            let fragments = &details.styled_text.as_ref().unwrap().fragments;
            let linked = fragments.iter().find(|f| f.link() == Some(index)).unwrap();
            let mut row = fragments.iter().filter(|f| f.bounds.y == linked.bounds.y);
            let first = row.next().unwrap();
            let last = row.last().unwrap_or(first);
            let edge = if rtl {
                last.bounds.x + last.bounds.width - details.bounds.width
            } else {
                first.bounds.x
            };
            assert!(edge.abs() < 0.001, "rtl={rtl}: line edge error {edge}");
            assert!(
                (link.x - details.bounds.x - linked.bounds.x).abs() < 0.001,
                "rtl={rtl}: link={link:?}, glyphs={:?}",
                linked.bounds
            );

            for id in ["line-edit", "notes-edit"] {
                let path = [slot(id)];
                let item = layout.at_path(&path).unwrap();
                let mut input = Interaction::default();
                let target = input.accessibility_target(&scene, &layout, &path).unwrap();
                input.accessibility_focus(target.clone());
                input.sync_editor(&scene);
                let point = Point {
                    x: item.bounds.x + 80.0,
                    y: item.bounds.y + 10.0,
                };
                let pointer =
                    PointerCaret::new(&input, &scene, &layout, &target, point, point, false)
                        .unwrap();
                assert!(pointer.place(&renderer.text, &mut input, &scene, &layout));
                let value = scene.at_path(&path).unwrap().text("text").unwrap();
                assert_eq!(
                    input.editor.as_ref().unwrap().caret(value),
                    if rtl { 0 } else { 3 }
                );
                let ime = renderer
                    .text
                    .editor_ime_area(&mut input, &scene, &layout, true)
                    .unwrap();
                assert_eq!(ime.x > item.bounds.x + item.bounds.width * 0.5, rtl);

                if id == "line-edit" {
                    let before = renderer.snapshot(&scene, 500, 300, 1.0, &input).unwrap();
                    input.apply_text_selection(&scene, xrack_runtime::TextCommand::SelectAll);
                    let selected = renderer.snapshot(&scene, 500, 300, 1.0, &input).unwrap();
                    let mut changed = 0;
                    for y in (item.bounds.y as u32 + 6)
                        ..((item.bounds.y + item.bounds.height) as u32 - 6)
                    {
                        for x in (item.bounds.x as u32 + 6)
                            ..((item.bounds.x + item.bounds.width) as u32 - 6)
                        {
                            if before.pixel(x, y) != selected.pixel(x, y) {
                                assert_eq!(x as f32 > item.bounds.x + item.bounds.width * 0.5, rtl);
                                changed += 1;
                            }
                        }
                    }
                    assert!(changed > 0);
                }
            }

            images[iteration] = renderer
                .snapshot(&scene, 500, 300, 1.0, &input)
                .unwrap()
                .rgba;
            if rtl {
                assert!(ui.dispatch("toggle-direction", "clicked"));
            }
        }
        assert_ne!(images[0], images[1]);
        images
    }

    let mut native = form_ui::TextAlignmentDemo::new();
    let mut interpreted = interpret_example("examples/form/form.xr")
        .create("TextAlignmentDemo")
        .unwrap();
    let expected = exercise(&mut renderer, &mut native);
    assert_eq!(exercise(&mut renderer, &mut interpreted), expected);
    assert_eq!(interpreted.take_error(), None);
}

#[test]
fn system_switch_labels_follow_state_and_direction_in_both_backends() {
    use controls_ui::DirectionalFeedbackDemo;
    use xrack_layout::ToggleGeometry;

    let mut renderer = test_renderer().unwrap();
    let mut ui = DirectionalFeedbackDemo::new();
    let interpreter = interpret_example("examples/controls/controls.xr")
        .create("DirectionalFeedbackDemo")
        .unwrap();
    let input = Interaction::default();
    let path = [1, 1];
    for (rtl, checked, enabled) in [
        (false, true, true),
        (false, false, true),
        (true, true, false),
        (true, false, true),
    ] {
        ui.set_rtl(rtl);
        ui.set_wireless(checked);
        ui.set_wireless_enabled(enabled);
        interpreter.set("rtl", rtl.into()).unwrap();
        interpreter.set("wireless", checked.into()).unwrap();
        interpreter.set("wireless-enabled", enabled.into()).unwrap();
        let scene = ui.render_shared();
        let before = renderer.snapshot(&scene, 928, 620, 2.0, &input).unwrap();
        let item = before.layout.at_path(&path).unwrap();
        let track = ToggleGeometry::new(
            scene.at_path(&path).unwrap(),
            item.bounds,
            item.layout_direction,
        )
        .indicator;
        let marker_x = track.x + if rtl == checked { 27.0 } else { 9.0 };
        let marker_y = track.y + 9.0;
        let x = (marker_x * 2.0) as u32;
        let y = (marker_y * 2.0) as u32;
        let thumb_x = ((2.0 * track.x + track.width - marker_x) * 2.0) as u32;

        assert!(renderer.set_system_switch_labels(true));
        let labeled = renderer.snapshot(&scene, 928, 620, 2.0, &input).unwrap();
        assert_eq!(
            before.layout.at_path(&path).unwrap().bounds,
            labeled.layout.at_path(&path).unwrap().bounds
        );
        assert_eq!(before.pixel(thumb_x, y), labeled.pixel(thumb_x, y));
        if checked {
            assert_ne!(before.pixel(x, y), labeled.pixel(x, y));
            assert_eq!(before.pixel(x + 7, y), labeled.pixel(x + 7, y));
        } else {
            assert_eq!(before.pixel(x, y), labeled.pixel(x, y));
            assert_ne!(before.pixel(x + 7, y), labeled.pixel(x + 7, y));
        }
        // The second switch in the demo supplies its own track and thumb.
        let custom = before.layout.at_path(&[1, 7]).unwrap().bounds;
        for y in (2.0 * custom.y) as u32..(2.0 * (custom.y + custom.height)) as u32 {
            for x in (2.0 * custom.x) as u32..(2.0 * (custom.x + custom.width)) as u32 {
                assert_eq!(before.pixel(x, y), labeled.pixel(x, y));
            }
        }
        let interpreted = renderer
            .snapshot(&interpreter.render(), 928, 620, 2.0, &input)
            .unwrap();
        assert_same_pixels(&labeled, &interpreted);
        assert!(std::rc::Rc::ptr_eq(&scene, &ui.render_shared()));
        assert_eq!(ui.get_wireless_changes(), 0);
        assert!(!renderer.set_system_switch_labels(true));
        assert!(renderer.set_system_switch_labels(false));
        let restored = renderer.snapshot(&scene, 928, 620, 2.0, &input).unwrap();
        assert_recomposited(&renderer, &restored, &before, "restored vs before");
    }
}

#[test]
fn preview_list_typeahead_accepts_committed_text_and_cancels_an_old_focus_session() {
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::KeyEvent;

    let mut renderer = test_renderer().unwrap();
    let ui = interpret_example("examples/list/list.xr")
        .create("TypeaheadDemo")
        .unwrap();
    let mut preview = PreviewScene::new(Box::new(ui.clone()));
    preview.render_animated(&mut renderer).unwrap();
    preview.click(Point { x: 100.0, y: 92.0 });
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get("selected-row"), Ok(Value::Int(0)));
    assert!(preview.ime_area().is_some());
    let mut key = KeyEvent {
        key: "a".into(),
        text: "a".into(),
        ..Default::default()
    };
    assert!(preview.keyboard(&mut renderer, &key, true));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get("selected-row"), Ok(Value::Int(1)));

    key.modifiers.control = true;
    preview.keyboard(&mut renderer, &key, true);
    assert_eq!(ui.get("selected-row"), Ok(Value::Int(1)));
    assert!(preview.begin_text_composition(&mut renderer, 17));
    assert!(preview.update_text_composition(17, "部".into()));
    assert_eq!(ui.get("selected-row"), Ok(Value::Int(1)));
    assert!(preview.finish_text_composition(17, "Deploy"));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(ui.get("selected-row"), Ok(Value::Int(4)));

    assert!(preview.begin_text_composition(&mut renderer, 18));
    preview.click(Point { x: 240.0, y: 92.0 });
    preview.render_animated(&mut renderer).unwrap();
    assert!(!preview.finish_text_composition(18, "Documents"));
    assert_eq!(ui.get("selected-row"), Ok(Value::Int(4)));
    let key = KeyEvent {
        key: "b".into(),
        text: "b".into(),
        ..Default::default()
    };
    assert!(preview.keyboard(&mut renderer, &key, true));
    assert_eq!(ui.get("selected-key"), Ok(Value::Int(40)));
}
