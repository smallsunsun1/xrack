use crate::*;

#[test]
fn flickable_overshoot_rebounds_and_supports_stationary_edge_feedback() {
    use layout_ui::FlickableDemo;
    use std::time::{Duration, Instant};
    use xrack_layout::ScrollGestureKind;
    use xrack_runtime::{Component, Length, ScrollRequests};

    let mut renderer = test_renderer().unwrap();
    for shift_content in [true, false] {
        let mut ui = FlickableDemo::new();
        ui.set_shift_content(shift_content);
        let scene = ui.render_shared();
        let viewport = Size::new(360.0, 280.0);
        let mut input = Interaction::default();
        let layout = xrack_layout::layout(&scene, viewport, &mut renderer.text);
        let now = Instant::now();
        let start = Point { x: 170.0, y: 66.0 };
        let end = Point { x: 170.0, y: 146.0 };
        let original = renderer.snapshot(&scene, 360, 280, 1.0, &input).unwrap();
        assert!(input.begin_scroll_gesture(&scene, &layout, start, now, ScrollGestureKind::Touch));
        assert!(input.move_scroll_gesture(&scene, &layout, end, now + Duration::from_millis(20)));
        let shifted = renderer.snapshot(&scene, 360, 280, 1.0, &input).unwrap();
        assert_eq!(original.pixel(170, 20), Some([0x25, 0x33, 0x4c, 0xff]));
        assert_eq!(
            shifted.pixel(170, 20),
            if shift_content {
                Some([0x19, 0x24, 0x38, 0xff])
            } else {
                original.pixel(170, 20)
            }
        );
        assert!(ui.get_overshoot_y().0 < 0.0 && ui.get_dragging());
        assert_eq!(ui.get_y_offset(), Length(0.0));
        assert!(input.scroll_offsets().is_empty());

        if shift_content {
            input.end_scroll_gesture(&scene, &layout, end, now + Duration::from_millis(25));
        } else {
            let requests = ScrollRequests::default();
            let _context = requests.enter();
            ui.invoke_return_to_edge();
            assert!(input.apply_scroll_requests(&scene, &layout, requests.drain()));
        }
        assert!(ui.get_rebounding());
        assert!(input.advance_scroll_motion(
            &scene,
            &layout,
            Instant::now() + Duration::from_millis(240)
        ));
        let returned = renderer.snapshot(&scene, 360, 280, 1.0, &input).unwrap();
        assert_eq!(returned.pixel(170, 20), original.pixel(170, 20));
        assert_eq!(ui.get_overshoot_y(), Length(0.0));
        assert_eq!(ui.get_y_offset(), Length(0.0));
        assert!(!ui.get_rebounding());
        assert_eq!(ui.get_flicks(), 0);
        input.cancel_scroll_gesture();
    }
}

#[test]
fn source_cell_scroll_paints_the_queued_record_after_its_source_index_moves() {
    use table_ui::{RowVisibilityDemo, RowVisibilityFlags, RowVisibilityRecord};
    use xrack_runtime::ScrollRequests;

    let mut renderer = test_renderer().unwrap();
    let mut ui = RowVisibilityDemo::new();
    ui.set_records(
        (0..64)
            .map(|index| RowVisibilityRecord {
                name: format!("Device {index}"),
                rank: index,
                flags: RowVisibilityFlags {
                    shown: index % 7 != 1,
                },
            })
            .collect(),
    );
    let model = ui.model_records();
    let key = model.row_key(37).unwrap();
    let viewport = Size::new(720.0, 320.0);
    let mut input = Interaction::default();
    let (initial, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let before = renderer.snapshot(&initial, 720, 320, 1.0, &input).unwrap();
    let requests = ScrollRequests::default();
    {
        let _active = requests.enter();
        ui.invoke_locate_source_cell(37, 1);
    }
    model.remove(0);
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    assert!(input.apply_scroll_requests(&scene, &layout, requests.drain()));
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let after = renderer.snapshot(&scene, 720, 320, 1.0, &input).unwrap();
    assert_eq!(scene.at_path(&[2, 0]).unwrap().row_key, Some(key));
    assert_eq!(model.row_index(key), Some(36));
    let row = layout.at_path(&[2, 0]).unwrap().bounds;
    assert!((row.y as u32..(row.y + row.height) as u32).any(|y| {
        (row.x as u32..(row.x + row.width) as u32).any(|x| before.pixel(x, y) != after.pixel(x, y))
    }));

    ui.invoke_select_source(36, 1);
    assert!(
        ui.table_selection("standard")
            .unwrap()
            .contains_cell(key, 1)
    );
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let selected = renderer.snapshot(&scene, 720, 320, 1.0, &input).unwrap();
    let row = layout.at_path(&[2, 0]).unwrap().bounds;
    assert!((row.y as u32..(row.y + row.height) as u32).any(|y| {
        (row.x as u32..(row.x + row.width) as u32)
            .any(|x| after.pixel(x, y) != selected.pixel(x, y))
    }));
}

#[test]
fn rounded_viewport_background_preserves_paint_order() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node};

    let mut renderer = test_renderer()?;
    renderer.set_cached_layer_compositing_enabled(false);
    let input = Interaction::default();
    let size = Size::new(80.0, 48.0);
    let background = Color(0x225588ff);
    let accent = Color(0xdb5628ff);
    let rectangle = |[x, y, width, height]: [f64; 4], color: Color| {
        let mut node = Node::new("Rectangle", None);
        for (name, value) in [("x", x), ("y", y), ("width", width), ("height", height)] {
            node.write_input(name, Length(value));
        }
        node.write_input("background", color);
        node
    };

    let mut scene = Node::new("Window", None);
    scene.write_input("background", background);
    let mut viewport = rectangle([8.0, 4.0, 44.0, 36.0], background);
    viewport.write_input("clip", true);
    viewport.write_input("border-radius", Length(8.0));
    viewport.push_child(rectangle([0.0, 0.0, 12.0, 12.0], accent));
    scene.push_child(viewport);

    let mut layout = renderer.layout_with_input(&scene, size, &input);
    let actual = renderer.snapshot_prepared(&scene, layout.clone(), 160, 96, 2.0, &input)?;
    assert_eq!(actual.pixel(16, 8), Some(background.0.to_be_bytes()));
    assert_eq!(actual.pixel(30, 22), Some(accent.0.to_be_bytes()));

    // Force the root brush through the regular painter on the reference.
    layout.clip.width = 79.5;
    let expected = renderer.snapshot_prepared(&scene, layout, 160, 96, 2.0, &input)?;
    let software = software_vulkan(&renderer);
    for (actual, expected) in actual
        .rgba
        .chunks_exact(640)
        .zip(expected.rgba.chunks_exact(640))
    {
        assert_composite(
            software,
            &actual[..636],
            &expected[..636],
            0,
            "rounded viewport",
        );
    }

    let mut sibling = rectangle([24.0, 16.0, 12.0, 12.0], accent);
    sibling.write_input("z", (-1.0_f64));
    scene.push_child(sibling);
    let behind = renderer.snapshot(&scene, 160, 96, 2.0, &input)?;
    assert_eq!(behind.pixel(54, 40), Some(background.0.to_be_bytes()));

    scene.children_mut()[1].write_input("z", 1.0_f64);
    let in_front = renderer.snapshot(&scene, 160, 96, 2.0, &input)?;
    assert_eq!(in_front.pixel(54, 40), Some(accent.0.to_be_bytes()));

    let panel_color = Color(0x154b37ff);
    scene.children_mut()[0].write_input("background", panel_color);
    let colored = renderer.snapshot(&scene, 160, 96, 2.0, &input)?;
    assert_eq!(colored.pixel(90, 40), Some(panel_color.0.to_be_bytes()));
    Ok(())
}

#[test]
fn scroll_view_bars_reveal_a_button_at_the_far_corner() {
    use std::time::{Duration, Instant};
    use xrack_layout::ScrollGestureKind;

    let mut renderer = test_renderer().unwrap();
    let mut ui = LayoutDemo::new();
    let viewport = Size::new(620.0, 590.0);
    let mut input = Interaction::default();
    let path = [0, 5];
    let action = [0, 5, 0, 3];
    let scene = ui.render();
    let before = renderer.snapshot(&scene, 620, 590, 1.0, &input).unwrap();
    let item = before.layout.at_path(&path).unwrap();
    assert_eq!(item.children[0].bounds.width, 880.0);
    assert_eq!(item.children[0].bounds.height, 340.0);
    assert_eq!(
        before
            .layout
            .at_path(&action)
            .unwrap()
            .bounds
            .intersect(item.bounds)
            .width,
        0.0
    );
    for orientation in [Orientation::Horizontal, Orientation::Vertical] {
        let layout = renderer.layout_with_input(&scene, viewport, &input);
        let bar = layout
            .at_path(&path)
            .unwrap()
            .scroll_bars(scene.at_path(&path).unwrap())
            .find(|bar| bar.orientation == orientation)
            .unwrap();
        input.pointer_move(
            &scene,
            &layout,
            Point {
                x: bar.thumb.x + bar.thumb.width * 0.5,
                y: bar.thumb.y + bar.thumb.height * 0.5,
            },
        );
        assert_eq!(
            input.scroll_bar_press(&scene, &layout),
            Some(xrack_layout::ScrollBarUpdate::Unchanged)
        );
        input.pointer_move(
            &scene,
            &layout,
            Point {
                x: bar.track.x + bar.track.width + 30.0,
                y: bar.track.y + bar.track.height + 30.0,
            },
        );
        assert_eq!(
            input.scroll_bar_drag(&scene, &layout),
            Some(xrack_layout::ScrollBarUpdate::ViewportMoved)
        );
        assert!(input.finish_scroll_bar());
    }
    let layout = renderer.layout_with_input(&scene, viewport, &input);
    let item = layout.at_path(&path).unwrap();
    for axis in [Orientation::Horizontal, Orientation::Vertical] {
        let scroll = item.scroll_on(axis).unwrap();
        assert_eq!(scroll.offset, scroll.max_offset);
    }
    let button = layout.at_path(&action).unwrap().bounds;
    let visible = button.intersect(item.bounds);
    assert!((visible.width - button.width).abs() < 0.001);
    assert!((visible.height - button.height).abs() < 0.001);
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: button.x + button.width * 0.5,
            y: button.y + button.height * 0.5,
        },
    );
    input.pointer_press();
    let target = input.pointer_release_target().unwrap();
    assert_eq!(target.path, action);
    assert!(ui.dispatch_at(&scene, &target.path, "clicked"));
    assert_eq!(ui.get_canvas_activations(), 1);
    let after = renderer
        .snapshot(&ui.render(), 620, 590, 1.0, &input)
        .unwrap();
    assert_ne!(before.rgba, after.rgba);
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        after
            .save_png(std::path::Path::new(&path).join("scroll-view.png"))
            .unwrap();
    }
    let scene = ui.render();
    let viewport = after.layout.at_path(&path).unwrap().bounds;
    let start = Point {
        x: viewport.x + 70.0,
        y: viewport.y + 55.0,
    };
    let end = Point {
        x: start.x + 55.0,
        y: start.y + 35.0,
    };
    let now = Instant::now();
    assert!(input.begin_scroll_gesture(
        &scene,
        &after.layout,
        start,
        now,
        ScrollGestureKind::MousePan
    ));
    assert!(input.move_scroll_gesture(&scene, &after.layout, end, now + Duration::from_millis(35)));
    let dragged = renderer.layout_with_input(&scene, Size::new(620.0, 590.0), &input);
    assert!(
        !input
            .end_scroll_gesture(&scene, &dragged, end, now + Duration::from_millis(40))
            .tap
    );
    assert!(input.advance_scroll_motion(&scene, &dragged, now + Duration::from_millis(56)));
    let coasting = renderer.snapshot(&scene, 620, 590, 1.0, &input).unwrap();
    let current = coasting.layout.at_path(&path).unwrap();
    let old = dragged.at_path(&path).unwrap();
    for axis in [Orientation::Horizontal, Orientation::Vertical] {
        assert!(current.scroll_on(axis).unwrap().offset < old.scroll_on(axis).unwrap().offset);
    }
    assert_ne!(after.rgba, coasting.rgba);
}

#[test]
fn custom_scroll_artwork_moves_with_the_thumb_and_hides_with_the_viewport() {
    use list_ui::ScrollVisualMetricsDemo;

    let mut renderer = test_renderer().unwrap();
    let program = interpret_example("examples/list/list.xr");
    let inputs = Interaction::default();
    for (rtl, visible, left, right) in [
        (
            false,
            true,
            [0x59, 0xbf, 0x94, 0xff],
            [0x26, 0x37, 0x50, 0xff],
        ),
        (
            true,
            true,
            [0x26, 0x37, 0x50, 0xff],
            [0x59, 0xbf, 0x94, 0xff],
        ),
        (
            true,
            false,
            [0xf0, 0xf3, 0xfa, 0xff],
            [0xf0, 0xf3, 0xfa, 0xff],
        ),
    ] {
        let mut aot = ScrollVisualMetricsDemo::new();
        aot.set_rtl(rtl);
        aot.set_show_canvas(visible);
        let interpreted = program.create("ScrollVisualMetricsDemo").unwrap();
        interpreted.set("rtl", Value::Bool(rtl)).unwrap();
        interpreted
            .set("show-canvas", Value::Bool(visible))
            .unwrap();
        for scene in [aot.render_shared(), interpreted.render_shared()] {
            let image = renderer.snapshot(&scene, 332, 180, 1.0, &inputs).unwrap();
            assert_eq!(image.pixel(60, 88), Some(left));
            assert_eq!(image.pixel(165, 88), Some(right));
            let indicator_x = if rtl { 140 } else { 70 };
            assert_eq!(
                image.pixel(indicator_x, 104),
                Some([0xe5, 0x85, 0x4f, 0xff])
            );
            assert_eq!(image.pixel(20, 104), Some([0xf0, 0xf3, 0xfa, 0xff]));
        }
    }
}

#[test]
fn reserved_scroll_view_gutters_clip_contents_and_mirror_in_rtl() {
    let mut renderer = test_renderer().unwrap();
    let mut generated = list_ui::ScrollGuttersDemo::new();
    let interpreted = interpret_example("examples/list/list.xr")
        .create("ScrollGuttersDemo")
        .unwrap();
    for rtl in [false, true] {
        generated.set_rtl(rtl);
        interpreted.set("rtl", Value::Bool(rtl)).unwrap();
        let mut images = Vec::new();
        for scene in [generated.render_shared(), interpreted.render_shared()] {
            let image = renderer
                .snapshot(&scene, 370, 200, 1.0, &Interaction::default())
                .unwrap();
            let (lane, interior) = if rtl { (25, 194) } else { (194, 25) };
            assert_eq!(image.pixel(interior, 56), Some([0x26, 0x37, 0x50, 0xff]));
            assert_ne!(image.pixel(lane, 56), image.pixel(interior, 56));
            assert_eq!(image.pixel(lane, 123), Some([0xdd, 0xe8, 0xf1, 0xff]));
            images.push(image);
        }
        assert_eq!(images[0].pixel(100, 56), images[1].pixel(100, 56));
    }
}
