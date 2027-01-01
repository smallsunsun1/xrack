use crate::*;

#[test]
fn touch_handles_use_the_active_edits_line_geometry_and_selection() {
    use xrack_layout::{Interaction, TextPosition, layout};
    use xrack_renderer_wgpu::TextSystem;
    use xrack_runtime::{Length, Node};

    let mut text = TextSystem::system().unwrap();
    for (kind, value) in [
        ("TextEdit", "Valve\nPressure"),
        ("LineEdit", "Valve pressure"),
    ] {
        let mut scene = Node::new("Window", None);
        let mut field = Node::new(kind, Some("entry"));
        field.write_input("text", value.to_owned());
        field.write_input("width", Length(210.0));
        field.write_input("height", Length(96.0));
        scene.push_child(field);
        let layout = layout(&scene, Size::new(240.0, 140.0), &mut text);
        let mut input = Interaction::default();
        let target = input.accessibility_target(&scene, &layout, &[0]).unwrap();
        input.focus_target(&scene, &layout, target);
        input.sync_editor(&scene);
        input.editor.as_mut().unwrap().set_selection(
            value,
            value.len(),
            TextPosition {
                offset: 0,
                trailing: false,
            },
        );
        assert!(
            text.touch_selection_handles(&scene, &layout, &input)
                .is_empty()
        );

        input.set_touch_selection_handles(true);
        let handles = text.touch_selection_handles(&scene, &layout, &input);
        let [start, end] = handles.as_slice() else {
            panic!("expected two touch selection handles for {kind}");
        };
        assert_eq!(start.position.offset, 0);
        assert_eq!(end.position.offset, value.len());
        assert!(start.center.y < start.caret.y);
        assert!(end.center.y > end.caret.y);
        assert_eq!(end.caret.y > start.caret.y, kind == "TextEdit");
        input.clear_focus();
        assert!(
            text.touch_selection_handles(&scene, &layout, &input)
                .is_empty()
        );
    }
}

#[test]
fn native_edit_menu_tracks_visible_selection_after_relayout_in_both_backends() {
    use form_ui::LongTextSelectionDemo;
    use xrack_layout::{Rect, TextPosition, layout};
    use xrack_renderer_wgpu::TextSystem;
    use xrack_runtime::{Length, text_input_value};

    fn exercise(component: impl Component) {
        let mut text = TextSystem::system().unwrap();
        let mut scene = component.render();
        let size = Size::new(496.0, 346.0);
        let frame = layout(&scene, size, &mut text);
        let mut input = Interaction::default();
        let target = input.accessibility_target(&scene, &frame, &[0]).unwrap();
        input.focus_target(&scene, &frame, target.clone());
        input.sync_editor(&scene);
        let selection = 0..6;
        let caret = TextPosition {
            offset: selection.end,
            trailing: true,
        };
        input.editor.as_mut().unwrap().set_selection(
            text_input_value(&scene.children[0]),
            selection.start,
            caret,
        );
        let first = text
            .editor_menu_anchor(&scene, &frame, &mut input, None)
            .unwrap();
        assert!(first.width > 1.0 && first.height > 1.0);

        let editor = &mut scene.children_mut()[0];
        editor.write_input("x", Length(49.0));
        editor.write_input("y", Length(60.0));
        let moved = layout(&scene, size, &mut text);
        let anchor = text
            .editor_menu_anchor(&scene, &moved, &mut input, None)
            .unwrap();
        assert!((anchor.x - first.x - 29.0).abs() < 0.1);
        assert!((anchor.y - first.y - 42.0).abs() < 0.1);

        let keyboard = Rect::new(
            anchor.x - 4.0,
            anchor.y - 4.0,
            anchor.width / 2.0 + 4.0,
            anchor.height + 8.0,
        );
        let visible = text
            .editor_menu_anchor(&scene, &moved, &mut input, Some(keyboard))
            .unwrap();
        assert_eq!(visible.intersect(anchor), visible);
        assert_eq!(visible.intersect(keyboard).width, 0.0);
        assert!(
            text.editor_menu_anchor(&scene, &moved, &mut input, Some(anchor))
                .is_none()
        );
        assert_eq!(input.focused.as_ref(), Some(&target));
        assert_eq!(
            input
                .editor
                .as_ref()
                .unwrap()
                .selection(text_input_value(&scene.children[0])),
            selection
        );

        input.apply_text_selection(&scene, xrack_runtime::TextCommand::ClearSelection);
        let caret_anchor = text
            .editor_menu_anchor(&scene, &moved, &mut input, None)
            .unwrap();
        assert_eq!(caret_anchor.width, 1.0);

        scene.children_mut()[0].write_input("y", Length(370.0));
        let clipped = layout(&scene, size, &mut text);
        assert!(
            text.editor_menu_anchor(&scene, &clipped, &mut input, None)
                .is_none()
        );
    }

    exercise(LongTextSelectionDemo::new());
    exercise(
        interpret_example("examples/form/form.xr")
            .create("LongTextSelectionDemo")
            .unwrap(),
    );
}

#[test]
fn increased_contrast_strengthens_default_editor_edges_focus_and_scroll_thumb() {
    use list_ui::ScrollBarsDemo;
    use xrack_runtime::ColorScheme;

    fn contrast(a: [u8; 4], b: [u8; 4]) -> f64 {
        let luminance = |[r, g, b, _]: [u8; 4]| {
            let linear = |value: u8| {
                let value = f64::from(value) / 255.0;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    let mut renderer = test_renderer().unwrap();
    let ui = ThemeDemo::new();
    let scene = ui.render_shared();
    let input = Interaction::default();
    for scheme in [ColorScheme::Light, ColorScheme::Dark] {
        renderer.set_system_color_scheme(scheme);
        let normal = renderer.snapshot(&scene, 446, 318, 1.0, &input).unwrap();
        let mut editing = Interaction::default();
        let field = editing
            .accessibility_target(&scene, &normal.layout, &[5])
            .unwrap();
        editing.focus_target(&scene, &normal.layout, field);
        assert!(editing.is_focused(&[5]));
        let normal_focus = renderer.snapshot(&scene, 446, 318, 1.0, &editing).unwrap();
        assert!(renderer.set_system_increased_contrast(true));
        let high = renderer.snapshot(&scene, 446, 318, 1.0, &input).unwrap();
        let high_focus = renderer.snapshot(&scene, 446, 318, 1.0, &editing).unwrap();
        let background = normal.pixel(10, 130).unwrap();
        let field_fill = normal.pixel(410, 130).unwrap();
        // Sample a straight section of the left border, away from antialiased corners.
        let edge_contrast = |edge| contrast(background, edge).min(contrast(field_fill, edge));
        let normal_edge = (18..=23)
            .map(|x| edge_contrast(normal.pixel(x, 130).unwrap()))
            .fold(1.0, f64::max);
        let high_edge = (18..=23)
            .map(|x| edge_contrast(high.pixel(x, 130).unwrap()))
            .fold(1.0, f64::max);
        assert!(
            high_edge >= 3.0 && high_edge > normal_edge + 0.5,
            "{scheme:?}: {normal_edge} -> {high_edge}"
        );
        assert_eq!(normal.pixel(10, 130), high.pixel(10, 130));
        assert_eq!(normal.pixel(410, 130), high.pixel(410, 130));
        let focus_contrast = |pixel| contrast(field_fill, pixel);
        let normal_ring = (21..=24)
            .map(|x| focus_contrast(normal_focus.pixel(x, 130).unwrap()))
            .fold(1.0, f64::max);
        let high_ring = (21..=24)
            .map(|x| focus_contrast(high_focus.pixel(x, 130).unwrap()))
            .fold(1.0, f64::max);
        assert!(
            high_ring > normal_ring,
            "{scheme:?} focus: {normal_ring} -> {high_ring}"
        );
        let heading_ink = |frame: &xrack_renderer_wgpu::Snapshot| {
            (16..43)
                .flat_map(|y| (20..176).map(move |x| (x, y)))
                .map(|(x, y)| contrast(background, frame.pixel(x, y).unwrap()))
                .fold(1.0, f64::max)
        };
        assert!(heading_ink(&high) >= 4.5 && heading_ink(&high) > heading_ink(&normal));
        assert_eq!(normal.pixel(30, 72), high.pixel(30, 72));
        assert_eq!(high.pixel(30, 282), Some([188, 80, 134, 255]));
        assert!(std::rc::Rc::ptr_eq(&scene, &ui.render_shared()));
        assert!(renderer.set_system_increased_contrast(false));
        let restored = renderer.snapshot(&scene, 446, 318, 1.0, &input).unwrap();
        assert_eq!(restored.pixel(20, 130), normal.pixel(20, 130));
    }

    let scroll_demo = ScrollBarsDemo::new();
    let scroll = scroll_demo.render_shared();
    let normal = renderer.snapshot(&scroll, 352, 272, 1.0, &input).unwrap();
    assert!(renderer.set_system_increased_contrast(true));
    let high = renderer.snapshot(&scroll, 352, 272, 1.0, &input).unwrap();
    let thumb = |frame: &xrack_renderer_wgpu::Snapshot| {
        contrast(
            frame.pixel(295, 35).unwrap(),
            frame.pixel(295, 190).unwrap(),
        )
    };
    assert!(thumb(&high) >= 3.0 && thumb(&high) > thumb(&normal));

    let mut ui = ThemeDemo::new();
    ui.set_accent(Color(0xffffffff));
    let scene = ui.render_shared();
    let mut input = Interaction::default();
    let closed = renderer.snapshot(&scene, 446, 318, 1.0, &input).unwrap();
    input.pointer_move(&scene, &closed.layout, Point { x: 80.0, y: 181.0 });
    input.pointer_press();
    let target = input.pointer_release_target().unwrap();
    assert!(input.open_choice_at_pointer(&scene, &closed.layout, target));
    let choice = input.choice_menu(&scene, &closed.layout).unwrap();
    let selected = choice.row_bounds(choice.highlighted.unwrap() - choice.first);
    let menu = renderer.snapshot(&scene, 446, 318, 1.0, &input).unwrap();
    let fill = menu
        .pixel(
            (selected.x + selected.width - 14.0) as u32,
            (selected.y + selected.height * 0.5) as u32,
        )
        .unwrap();
    assert!(
        contrast([255; 4], fill) >= 4.5,
        "readability on white accent: {fill:?}"
    );
}

#[test]
fn editor_insets_share_geometry_and_keep_placeholder_ink_separate() {
    use form_ui::EditorInsetsDemo;
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::Color;

    fn crop_diff(
        a: &xrack_renderer_wgpu::Snapshot,
        b: &xrack_renderer_wgpu::Snapshot,
        mut y: std::ops::Range<u32>,
    ) -> bool {
        y.any(|y| (24..408).any(|x| a.pixel(x, y) != b.pixel(x, y)))
    }

    let mut renderer = test_renderer().unwrap();
    let mut aot = EditorInsetsDemo::new();
    let parsed = interpret_example("examples/form/form.xr");
    let interpreter = parsed.create("EditorInsetsDemo").unwrap();
    let input = Interaction::default();
    let mut draw = |component: &dyn Component| {
        renderer
            .snapshot(&component.render_shared(), 432, 350, 1.0, &input)
            .unwrap()
    };
    let empty = draw(&aot);
    assert_same_pixels(&empty, &draw(&interpreter));
    let ink = Color(0x09e6e2ff);
    aot.set_hint(ink);
    interpreter.set("hint", ink.into()).unwrap();
    let painted = draw(&aot);
    assert_same_pixels(&painted, &draw(&interpreter));
    assert!(crop_diff(&empty, &painted, 42..106));
    assert!(crop_diff(&empty, &painted, 124..238));

    aot.set_account("WW".into());
    interpreter.set("account", "WW".to_owned().into()).unwrap();
    let typed = draw(&aot);
    assert_same_pixels(&typed, &draw(&interpreter));
    aot.set_hint(Color(0xffb554ff));
    assert!(!crop_diff(&typed, &draw(&aot), 42..106));

    for ui in [Box::new(aot) as Box<dyn Component>, Box::new(interpreter)] {
        let mut preview = PreviewScene::new(ui);
        preview.render_animated(&mut renderer).unwrap();
        let (scene, layout, _) = preview.inspect_frame().unwrap();
        let note = scene.find("note-field").unwrap();
        let sized =
            renderer
                .text
                .text_area_layout(note, layout.at_path(&[2]).unwrap().bounds, "WW");
        assert_eq!(
            sized.area,
            xrack_layout::Rect::new(48.0, 146.0, 282.0, 76.0)
        );
        preview.click(Point { x: 60.0, y: 80.0 });
        preview.render_animated(&mut renderer).unwrap();
        let ime = preview.ime_area().unwrap();
        assert_eq!(ime.x, 72.0);
        assert!(ime.y >= 66.0 && ime.y + ime.height <= 100.0, "{ime:?}");
        preview.edit(EditAction::Insert("!"));
        preview.render_animated(&mut renderer).unwrap();
        assert_eq!(
            preview
                .inspect_frame()
                .unwrap()
                .0
                .find("account-field")
                .unwrap()
                .text("text"),
            Some("!WW")
        );
    }
}

#[test]
fn date_field_keeps_drafts_separate_and_shares_keyboard_and_picker_rules() {
    use form_ui::DateFieldDemo;
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::{Date, KeyEvent, VecModel};

    fn exercise(renderer: &mut Renderer, component: Box<dyn Component>, closed: VecModel<Date>) {
        let mut preview = PreviewScene::new(component);
        preview.render_animated(renderer).unwrap();
        let visible = |preview: &PreviewScene, id: &str| {
            preview
                .inspect_frame()
                .unwrap()
                .0
                .find(id)
                .is_some_and(|node| node.is_visible())
        };
        let display = |preview: &PreviewScene| {
            preview
                .inspect_frame()
                .unwrap()
                .0
                .child_at(3)
                .unwrap()
                .text("text")
                .unwrap()
                .to_owned()
        };
        let validation = |preview: &PreviewScene| {
            preview
                .inspect_frame()
                .unwrap()
                .0
                .child_at(2)
                .unwrap()
                .text("text")
                .unwrap()
                .to_owned()
        };
        let key = |preview: &mut PreviewScene, renderer: &mut Renderer, name: &str| {
            let event = KeyEvent {
                key: name.into(),
                ..Default::default()
            };
            preview.keyboard(renderer, &event, true);
            preview.keyboard(renderer, &event, false);
            preview.render_animated(renderer).unwrap();
        };
        let paste = |preview: &mut PreviewScene, renderer: &mut Renderer, value: &str| {
            preview.click(Point { x: 85.0, y: 78.0 });
            preview.render_animated(renderer).unwrap();
            preview.edit(EditAction::SelectAll);
            preview.paste(value);
            preview.render_animated(renderer).unwrap();
        };
        assert_eq!(display(&preview), "Submitted · 2024-02-28");
        for invalid in ["20240230", "20240229"] {
            paste(&mut preview, renderer, invalid);
            assert_eq!(validation(&preview), "Check date and availability");
            key(&mut preview, renderer, "Enter");
            assert_eq!(display(&preview), "Submitted · 2024-02-28");
        }
        closed.clear();
        preview.render_animated(renderer).unwrap();
        assert_eq!(validation(&preview), "Ready to submit");
        closed.push(Date::new(2024, 2, 29).unwrap());
        preview.render_animated(renderer).unwrap();
        assert_eq!(validation(&preview), "Check date and availability");
        key(&mut preview, renderer, "Escape");
        assert_eq!(validation(&preview), "Ready to submit");
        paste(&mut preview, renderer, "20240301");
        assert_eq!(display(&preview), "Submitted · 2024-02-28");
        key(&mut preview, renderer, "Enter");
        assert_eq!(display(&preview), "Submitted · 2024-03-01");
        paste(&mut preview, renderer, "20240229");
        let calendar = Point { x: 380.0, y: 76.0 };
        preview.click(calendar);
        preview.render_animated(renderer).unwrap();
        assert!(visible(&preview, "date-picker"));
        key(&mut preview, renderer, "Escape");
        assert!(!visible(&preview, "date-picker"));
        assert_eq!(display(&preview), "Submitted · 2024-03-01");
        assert_eq!(validation(&preview), "Check date and availability");
        preview.click(calendar);
        preview.render_animated(renderer).unwrap();
        key(&mut preview, renderer, "ArrowRight");
        tab_to_picker_button(&mut preview, renderer, "date-picker", DialogRole::Accept);
        key(&mut preview, renderer, "Enter");
        assert!(!visible(&preview, "date-picker"));
        assert_eq!(display(&preview), "Submitted · 2024-03-04");
        assert_eq!(validation(&preview), "Ready to submit");
        paste(&mut preview, renderer, "20240230");
        preview.click(Point { x: 80.0, y: 198.0 });
        preview.render_animated(renderer).unwrap();
        assert_eq!(display(&preview), "Submitted · 2024-03-04");
        assert_eq!(validation(&preview), "Ready to submit");
    }

    let mut renderer = test_renderer().unwrap();
    let aot = DateFieldDemo::new();
    let closed = aot.model_closed_dates();
    let weak = aot.as_weak();
    let owner = weak.upgrade().unwrap();
    exercise(&mut renderer, Box::new(aot), closed);
    assert_eq!(owner.get_commits(), 2);
    let interpreter = interpret_example("examples/form/form.xr")
        .create("DateFieldDemo")
        .unwrap();
    let closed = interpreter.date_model("closed-dates").unwrap();
    let owner = interpreter.clone();
    exercise(&mut renderer, Box::new(interpreter), closed);
    assert_eq!(owner.get("commits").unwrap(), xrack_runtime::Value::Int(2));
}

#[test]
fn programmatic_selection_and_cursor_use_independent_gpu_markers() {
    use xrack_runtime::{RowSelection, TableSelectionAction, Time};

    let mut renderer = test_renderer().unwrap();
    let mut ui = StandardTableDemo::new();
    ui.set_inventory(
        (0..4)
            .map(|units| InventoryRow {
                name: format!("Device {units}"),
                units,
                available: true,
                refreshed: Time::default(),
            })
            .collect(),
    );
    ui.set_target(xrack_runtime::SelectionTarget::Cells);
    ui.set_selection_tools(true);
    assert!(ui.select_table(
        "inventory-table",
        TableSelectionAction::DragRange {
            anchor: (0, 0),
            end: (1, 1),
            additive: false,
        }
    ));
    assert!(ui.select_table(
        "inventory-table",
        TableSelectionAction::Cell {
            row: 2,
            column: 2,
            operation: RowSelection::Move,
        }
    ));
    let input = Interaction::default();
    let viewport = Size::new(620.0, 380.0);
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let table = scene.find("inventory-table").unwrap();
    assert_eq!(table.list_view().selection.as_ref().unwrap().len(), 4);
    assert!(table.children[0].children[0].children[0].boolean("table-selected", false));
    assert!(!table.children[2].children[0].children[2].boolean("table-selected", false));
    assert!(table.children[2].children[0].children[2].boolean("table-current", false));
    let frame = renderer.snapshot(&scene, 620, 380, 1.0, &input).unwrap();
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("table-selection-api.png"))
            .unwrap();
    }
}
