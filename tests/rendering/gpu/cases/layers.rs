use crate::*;

#[test]
fn retained_layer_reuses_idle_descendants_after_input_rebinding() -> Result<(), String> {
    use xrack_runtime::{Color, FocusHandle, Length, Node, SceneIndex};

    let device = test_device()?;
    let handles = [FocusHandle::default(), FocusHandle::default()];
    let input = Interaction::default();
    for sharing in [true, false] {
        let mut renderer = Renderer::with_device(device.clone())?;
        renderer.set_hinted_layer_sharing_enabled(sharing);
        let mut button = Node::builder("Button", Some("action"))
            .input("x", Length(12.))
            .input("y", Length(8.))
            .input("width", Length(108.))
            .input("height", Length(36.))
            .input("background", Color(0x8bd5b5ff))
            .input("text", "Action".to_owned())
            .build();
        button.set_focus_handle(&handles[0]);
        let group = Node::builder("Rectangle", Some("strip"))
            .input("width", Length(144.))
            .input("height", Length(56.))
            .input("cache-rendering-hint", true)
            .child(button)
            .build();
        let mut scene = Node::builder("Window", None)
            .input("background", Color(0xffffffff))
            .child(group)
            .build();
        let mut index = SceneIndex::default();
        index.synchronize(&scene, 1);
        for _ in 0..5 {
            renderer.snapshot(&scene, 160, 84, 1., &input)?;
        }
        let idle = renderer.snapshot(&scene, 160, 84, 1., &input)?;
        let warm = renderer.opacity_layer_stats();
        assert!(warm.reused > 0);
        for i in 1..=12 {
            scene.edit(|root| {
                root.child(0, |strip| {
                    strip.child(0, |button| {
                        button.set_focus_handle(&handles[i % 2]);
                        button.set_key_handlers((i % 2) as u8);
                    })
                })
                .flatten()
                .unwrap();
            });
            let changes = index.synchronize(&scene, 1);
            assert_eq!((changes.input, changes.measure, changes.paint), (1, 0, 0));
            let next = renderer.snapshot(&scene, 160, 84, 1., &input)?;
            assert_same_pixels(&next, &idle);
        }
        let after = renderer.opacity_layer_stats();
        assert_eq!(after.reused - warm.reused, 12);
        assert_eq!(after.rasterized, warm.rasterized);
        scene
            .edit(|root| {
                root.child(0, |strip| {
                    strip.child(0, |button| {
                        button.write_input("text", String::from("Changed"));
                    })
                })
            })
            .flatten()
            .unwrap();
        let changed = renderer.snapshot(&scene, 160, 84, 1., &input)?;
        assert_ne!(idle.rgba, changed.rgba);
        assert_eq!(renderer.opacity_layer_stats().reused, after.reused);
    }
    Ok(())
}

#[test]
fn clipped_hinted_layer_reuses_a_previous_paint_state() -> Result<(), String> {
    use xrack_runtime::{Color, Length, Node};

    let device = test_device()?;
    let mut gpu = Renderer::with_device(device)?;
    let mut window = Node::new("Window", None);
    window.write_input("background", Color(0xfafffbff));
    let mut clip = Node::new("Rectangle", None);
    for (property, value) in [
        ("x", 8.0),
        ("y", 8.0),
        ("width", 144.0),
        ("height", 80.0),
        ("border-radius", 16.0),
    ] {
        clip.write_input(property, Length(value));
    }
    clip.write_input("clip", true);
    let mut card = Node::new("Rectangle", None);
    for (property, value) in [("x", -4.0), ("y", 4.0), ("width", 132.0), ("height", 64.0)] {
        card.write_input(property, Length(value));
    }
    card.write_input("cache-rendering-hint", true);
    let mut fill = Node::new("Rectangle", None);
    fill.write_input("width", Length(112.0));
    fill.write_input("height", Length(60.0));
    card.push_child(fill);
    clip.push_child(card);
    window.push_child(clip);
    let input = Interaction::default();
    let draw = |gpu: &mut Renderer, scene: &mut Node, color: Color| {
        scene.children_mut()[0].children_mut()[0].children_mut()[0]
            .write_input("background", color);
        gpu.snapshot(scene, 320, 192, 2.0, &input)?;
        gpu.snapshot(scene, 320, 192, 2.0, &input)
    };

    let first = draw(&mut gpu, &mut window, Color(0x315b83d8))?;
    assert_eq!(gpu.opacity_layer_stats().rasterized, 1);
    let other = draw(&mut gpu, &mut window, Color(0x68823ad8))?;
    assert_eq!(gpu.opacity_layer_stats().rasterized, 2);
    assert_ne!(first.rgba, other.rgba);
    let returned = draw(&mut gpu, &mut window, Color(0x315b83d8))?;
    assert_eq!(gpu.opacity_layer_stats().rasterized, 2);
    assert_same_pixels(&returned, &first);
    Ok(())
}

#[test]
fn only_sparse_single_step_composite_rounding_is_accepted_on_software_vulkan() {
    use gpu_readback::same_composite;
    let expected = vec![0; 1024 * 4];
    let mut edge = expected.clone();
    edge[0] = 1;
    assert!(same_composite(true, &edge, &expected));
    assert!(!same_composite(false, &edge, &expected));
    assert!(!same_composite(true, &edge[4..], &expected));
    edge[0] = 2;
    assert!(!same_composite(true, &edge, &expected));
    edge[0] = 1;
    edge[4] = 1;
    assert!(!same_composite(true, &edge, &expected));
    assert!(!same_composite(true, &[1; 4096], &expected));
}

#[test]
fn scale_rotate_callbacks_drive_the_rendered_transform_and_reset_live_metrics() {
    use layout_ui::ScaleRotateDemo;
    use xrack_runtime::{Component, Length, ScaleRotateSample};

    let mut renderer = test_renderer().unwrap();
    let mut ui = UiDriver::new(
        ScaleRotateDemo::new(),
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        Size::new(360.0, 280.0),
    );
    let before = renderer
        .snapshot(ui.scene(), 360, 280, 1.0, ui.input())
        .unwrap();
    ui.update(|component| {
        let scene = component.render_shared();
        let handle = scene.children[0].scale_rotate_handle().unwrap();
        handle.publish(Some(ScaleRotateSample::default()));
        assert!(component.dispatch_at(&scene, &[0], "started"));
        handle.publish(Some(ScaleRotateSample {
            scale: 1.5,
            rotation: 90.0,
            center_x: Length(164.0),
            center_y: Length(110.0),
        }));
        assert!(component.dispatch_at(&scene, &[0], "updated"));
    });
    assert_eq!(ui.component().get_zoom(), 1.5);
    assert_eq!(ui.component().get_angle(), 90.0);
    assert!(ui.component().get_recognizing());
    assert_eq!(ui.component().get_gesture_center_x(), Length(164.0));
    let transformed = renderer
        .snapshot(ui.scene(), 360, 280, 1.0, ui.input())
        .unwrap();
    assert_eq!(before.pixel(160, 105), Some([0xf0, 0xb6, 0x67, 0xff]));
    assert_eq!(transformed.pixel(210, 96), Some([0xf0, 0xb6, 0x67, 0xff]));
    assert_ne!(before.pixel(210, 96), transformed.pixel(210, 96));
    ui.update(|component| {
        let scene = component.render_shared();
        scene.children[0]
            .scale_rotate_handle()
            .as_ref()
            .unwrap()
            .publish(None);
        assert!(component.dispatch_at(&scene, &[0], "ended"));
    });
    assert!(!ui.component().get_recognizing());
    assert_eq!(ui.component().get_ends(), 1);
    assert_eq!(ui.component().get_zoom(), 1.5);
}

#[test]
fn delay_button_fills_only_the_elapsed_part_of_its_width() {
    use std::time::{Duration, Instant};

    let mut renderer = test_renderer().unwrap();
    let ui = DelayDemo::new();
    let scene = ui.render_shared();
    let mut input = Interaction::default();
    let layout = renderer.layout(&scene, Size::new(400.0, 214.0));
    input.pointer_move(&scene, &layout, Point { x: 60.0, y: 80.0 });
    input.pointer_press();
    let now = Instant::now();
    input.begin_pointer_delay(&scene, &layout, now);
    let before = renderer.snapshot(&scene, 400, 214, 1.0, &input).unwrap();
    assert!(
        input
            .advance_delay(&scene, &layout, now + Duration::from_millis(400))
            .is_none()
    );
    let half = renderer.snapshot(&scene, 400, 214, 1.0, &input).unwrap();
    assert_ne!(before.pixel(42, 69), half.pixel(42, 69));
    assert_eq!(before.pixel(235, 69), half.pixel(235, 69));
    assert_eq!(ui.get_activations(), 0);
}

#[test]
fn month_grid_renders_a_selected_adjacent_day_with_composed_headers() {
    use xrack_layout::CalendarGeometry;
    use xrack_runtime::{CalendarAction, Date};
    let mut renderer = test_renderer().unwrap();
    let mut ui = MonthGridDemo::new();
    let input = Interaction::default();
    let scene = ui.render_shared();
    let before = renderer.snapshot(&scene, 444, 372, 1.0, &input).unwrap();
    let path = [6];
    let geometry = CalendarGeometry::new(
        scene.at_path(&path).unwrap(),
        before.layout.at_path(&path).unwrap().bounds,
    );
    let adjacent = Date::new(2020, 12, 31).unwrap();
    let action = CalendarAction::Activate(adjacent);
    let rect = geometry.action_bounds(action).unwrap();
    let sample = ((rect.x + 10.0) as u32, (rect.y + 9.0) as u32);
    assert!(ui.control_at(&scene, &path, ControlAction::Calendar(action)));
    let after = renderer
        .snapshot(&ui.render_shared(), 444, 372, 1.0, &input)
        .unwrap();
    assert_ne!(
        before.pixel(sample.0, sample.1),
        after.pixel(sample.0, sample.1)
    );
    assert_eq!(before.pixel(20, 64), after.pixel(20, 64));
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        after
            .save_png(std::path::Path::new(&path).join("month-grid.png"))
            .unwrap();
    }
}

#[test]
fn custom_split_handles_paint_their_own_templates_and_state() {
    use split_ui::CustomSplitDemo;
    use xrack_runtime::Color;

    let mut renderer = test_renderer().unwrap();
    let mut ui = CustomSplitDemo::new();
    let mut input = Interaction::default();
    let viewport = Size::new(640.0, 240.0);
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let handles = [3, 4].map(|slot| layout.at_path(&[0, slot]).unwrap().bounds);
    let first = handles[0];
    let hit = Point {
        x: first.x - 6.0,
        y: first.y + 12.0,
    };
    assert!(!first.contains(hit));
    input.pointer_move(&scene, &layout, hit);
    input.pointer_press_in_scene(&scene, &layout);
    input.split_press(&scene, &layout);
    ui.set_grip_color(Color(0xe8ed9cff));
    let active = renderer
        .snapshot(&ui.render_shared(), 640, 240, 1.0, &input)
        .unwrap();
    for (bounds, expected) in handles
        .into_iter()
        .zip([[0xff, 0xbf, 0x69, 255], [0x48, 0x5e, 0x7e, 255]])
    {
        let x = bounds.x as u32 + 6;
        let y = bounds.y as u32;
        assert_eq!(active.pixel(x, y + 12), Some(expected));
        assert_eq!(active.pixel(x, y + 34), Some([0xe8, 0xed, 0x9c, 255]));
    }
    assert_eq!(
        active.pixel(hit.x as u32, hit.y as u32),
        Some([0x26, 0x37, 0x4e, 255])
    );
}

#[test]
fn frozen_table_pane_clips_scrolled_and_transformed_cell_pixels() {
    let mut ui = TableDemo::new();
    ui.set_pinned(1);
    ui.set_records(vec!["A".into(), "B".into()]);
    let mut renderer = test_renderer().unwrap();
    let path = [0, 2];
    let viewport = Size::new(560.0, 370.0);
    let mut input = Interaction::default();
    let base = ui.render_shared();
    assert!(ui.control_at(
        &base,
        &path,
        ControlAction::ResizeColumn {
            column: 0,
            width: 440
        }
    ));
    let (scene, frame) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let geometry = frame.at_path(&path).unwrap().table.as_ref().unwrap();
    let seam = geometry.frozen_boundary().unwrap();
    let pixel = ((seam - 15.0) as u32, (geometry.body.y + 18.0) as u32);
    let initial = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    assert_eq!(
        initial.pixel(pixel.0, pixel.1),
        Some([0x26, 0x37, 0x50, 0xff])
    );
    assert!(input.accessibility_scroll_to(
        &frame,
        &path,
        xrack_runtime::Orientation::Horizontal,
        60.0
    ));
    let (mut scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let scrolled = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    assert_eq!(
        scrolled.pixel(pixel.0, pixel.1),
        initial.pixel(pixel.0, pixel.1)
    );
    let row = &mut std::rc::Rc::make_mut(&mut scene).children_mut()[0].children_mut()[2]
        .children_mut()[0]
        .children_mut()[0];
    row.children_mut()[1].write_input("transform-rotation", 22.0_f64);
    let rotated = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    assert!(
        rotated
            .layout
            .at_path(&[0, 2, 0, 0, 1])
            .unwrap()
            .table_pane_clip()
            .is_some()
    );
    assert_eq!(
        rotated.pixel(pixel.0, pixel.1),
        initial.pixel(pixel.0, pixel.1)
    );
}

#[test]
fn opacity_groups_share_a_capture_atlas_in_paint_order() {
    use xrack_runtime::{Color, Image, ImageFormat, LayoutDirection, Length, LoadedImage, Node};

    let gpu = test_device().unwrap();
    let mut renderer = Renderer::with_device(gpu.clone()).unwrap();
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0x241e_34ff));
    for (x, bytes) in [
        (3.0, ALPHA_TEST_RED_PNG),
        (8.0, ALPHA_TEST_BLUE_PNG),
        (16.0, ALPHA_TEST_RED_PNG),
    ] {
        let mut image = Node::new("Image", None);
        let asset = Image::Loaded(LoadedImage::new(ImageFormat::Png, bytes.to_vec(), [3, 5]));
        image.write_input("source", asset);
        image.write_input("x", Length(x));
        image.write_input("y", Length(2.0));
        image.write_input("width", Length(9.0));
        image.write_input("height", Length(15.0));
        scene.push_child(image);
    }

    let mut direct = Renderer::with_device(gpu).unwrap();
    direct.set_display_batching_enabled(false);
    // The cache-free renderer implements group isolation directly.
    direct.set_layer_budget(0);
    let templates = scene.take_children().unwrap();
    let input = Interaction::default();
    for (scale, shift, spacing, nested, rounded, clip_shape) in [
        (2.0_f32, 0.0, 12.0, false, false, false),
        (1.0, 0.31, 12.0, false, false, false),
        (2.0, 0.27, 12.0, false, false, false),
        (2.0, 0.18, 8.0, false, false, false),
        (2.0, 0.27, 12.0, true, false, false),
        (2.0, 0.0, 12.0, false, true, false),
        (2.0, 0.27, 12.0, true, true, false),
        (2.0, 0.23, 8.0, true, true, true),
        (1.0, 0.0, 8.0, true, true, true),
        (5.0, 0.0, 8.0, true, true, true),
    ] {
        let all_clipped = clip_shape && scale != 2.0;
        scene.set_children(
            (0..80)
                .map(|index| {
                    let mut panel = Node::new("Rectangle", None);
                    let dx = shift * (1 + index % 2) as f64;
                    for (name, value) in [
                        ("x", 3.0 + (index % 10) as f64 * spacing + dx),
                        ("y", 3.0 + (index / 10) as f64 * 17.0 + shift),
                        ("width", 9.0),
                        ("height", 15.0),
                    ] {
                        panel.write_input(name, Length(value));
                    }
                    let tint = if nested && index >= 40 {
                        0x3a86_52bb
                    } else {
                        0x5269_89bb
                    };
                    let mut background = Node::new("Rectangle", None);
                    background.write_input("width", Length(9.0));
                    background.write_input("height", Length(15.0));
                    background.write_input("background", Color(tint));
                    let mut image = templates[index % 2].clone();
                    image.write_input("x", Length(0.0));
                    image.write_input("y", Length(0.0));
                    if rounded {
                        // Keep the rounded fill visible below the image.
                        for (name, value) in
                            [("x", 1.5), ("y", 1.5), ("width", 6.0), ("height", 12.0)]
                        {
                            image.write_input(name, Length(value));
                        }
                        let surface = if index % 2 == 0 {
                            &mut background
                        } else {
                            &mut panel
                        };
                        surface.write_input("border-radius", Length(3.0));
                        surface.write_input("border-top-right-radius", Length(1.5));
                    }
                    if all_clipped || clip_shape && index % 3 != 0 {
                        panel.write_input("clip", true);
                        panel.write_input("border-radius", Length(4.0));
                        // Mix leading images under uniform clips with the
                        // existing asymmetric clips and preceding backgrounds.
                        if all_clipped || index % 5 != 1 {
                            panel.remove_input("border-top-right-radius");
                        }
                        for (name, value) in
                            [("x", -0.9), ("y", -1.5), ("width", 10.8), ("height", 18.0)]
                        {
                            image.write_input(name, Length(value));
                        }
                    }
                    panel.write_input("opacity", [0.35, 0.59, 0.81][index % 3]);
                    let mut label = Node::new("Label", None);
                    label.write_input("text", (index % 10).to_string());
                    label.write_input("font-size", Length(6.0));
                    label.write_input("color", Color(0x1929_5aff));
                    label.write_input("x", Length(1.0));
                    label.write_input("y", Length(7.0));
                    label.write_input("width", Length(7.0));
                    label.write_input("height", Length(7.0));
                    if nested && index % 13 == 0 {
                        // A multiline label cannot join the single-line glyph batch.
                        label.write_input("text", "1\n2".to_owned());
                        label.write_input("font-size", Length(4.0));
                        label.write_input("y", Length(1.0));
                        label.write_input("height", Length(13.0));
                        label.write_input("layout-direction", LayoutDirection::RightToLeft);
                    } else if clip_shape && !all_clipped && index % 3 != 0 && index % 5 != 0 {
                        for (name, value) in [
                            ("x", 2.0),
                            ("y", 5.0),
                            ("width", 5.0),
                            ("height", 5.0),
                            ("font-size", 4.0),
                        ] {
                            label.write_input(name, Length(value));
                        }
                    }
                    if index % 2 == 0 && !all_clipped {
                        panel.push_child(background);
                    } else {
                        panel.write_input("background", Color(tint));
                    }
                    if spacing < 9.0 && !all_clipped {
                        let mut overlapping = label.clone();
                        overlapping.write_input("x", Length(1.75));
                        overlapping.write_input("color", Color(0x8c2b_44ca));
                        panel.extend_children([image, label, overlapping]);
                    } else {
                        panel.extend_children([image, label]);
                    }
                    panel
                })
                .collect(),
        );
        if nested {
            let band = |y, height, color: u32| {
                let mut node = Node::new("Rectangle", None);
                node.write_input("y", Length(y));
                node.write_input("width", Length(128.0));
                node.write_input("height", Length(height));
                node.write_input("background", Color(color));
                node
            };
            let mut container = band(0.0, 140.0, 0xf2f4ffff);
            container.set_children(scene.take_children().unwrap());
            container.insert_child(40, band(66.0, 12.0, 0x6640_a999));
            scene.extend_children([container, band(4.0, 6.0, 0x6b9c_35bb)]);
        }
        let width = (128.0 * scale) as u32;
        let height = (140.0 * scale) as u32;
        // Warm this scale's glyph atlas before testing the cached clip path.
        let cold = renderer
            .snapshot(&scene, width, height, scale, &input)
            .unwrap();
        let before = renderer.display_batch_stats();
        let atlas_before = renderer.opacity_atlas_stats();
        let actual = renderer
            .snapshot(&scene, width, height, scale, &input)
            .unwrap();
        let after = renderer.display_batch_stats();
        let atlas = renderer.opacity_atlas_stats();
        assert!(atlas.groups > atlas_before.groups + 1);
        assert_eq!(atlas.submissions - atlas_before.submissions, 1);
        assert!(
            after.image_batches > before.image_batches
                || after.glyph_batches > before.glyph_batches
        );
        let expected = direct
            .snapshot(&scene, width, height, scale, &input)
            .unwrap();
        let without_instances = rounded.then(|| {
            renderer.set_direct_rounded_fills_enabled(false);
            let result = renderer
                .snapshot(&scene, width, height, scale, &input)
                .unwrap();
            renderer.set_direct_rounded_fills_enabled(true);
            result
        });
        let comparisons = [("cold", &cold), ("warm", &actual)].into_iter().chain(
            without_instances
                .as_ref()
                .map(|snapshot| ("paths", snapshot)),
        );
        for (cache, rendered) in comparisons {
            assert_eq!(rendered.layout, expected.layout);
            for (index, (actual, expected)) in rendered.rgba.iter().zip(&expected.rgba).enumerate()
            {
                assert!(
                    actual.abs_diff(*expected) <= 2,
                    "{cache} scale={scale}, shift={shift}, spacing={spacing}, rounded={rounded}, clip={clip_shape}, pixel ({}, {}), channel {}: {actual} vs {expected}",
                    index / 4 % width as usize,
                    index / 4 / width as usize,
                    index % 4
                );
            }
        }
    }
}

#[test]
fn hinted_layer_reuses_fractional_translation_and_refreshes_content()
-> Result<(), Box<dyn std::error::Error>> {
    use rectangle_animation_ui::LayerMotion;
    use xrack_runtime::{Component, Length};

    let gpu = test_device()?;
    let mut aot_renderer = Renderer::with_device(gpu.clone())?;
    let mut interpreter_renderer = Renderer::with_device(gpu)?;
    let mut aot = LayerMotion::new();
    let program = interpret_example("tests/rendering/gpu/rectangle_animation.xr");
    let interpreter = program.create("LayerMotion")?;
    aot.set_cache_layer(true);
    interpreter.set("cache-layer", true.into())?;
    let input = Interaction::default();
    let mut initial = None;
    for (offset, edited, opacity, reused) in [
        (8.0, false, 1.0, false),
        (12.125, false, 1.0, true),
        (20.381, false, 0.61, true),
        (27.25, true, 0.61, false),
        (23.4375, true, 0.61, false),
        (18.125, true, 0.61, true),
        (-4.25, true, 0.61, true),
    ] {
        aot.set_offset(Length(offset));
        aot.set_edited(edited);
        aot.set_fade(opacity);
        interpreter.set("offset", Length(offset).into())?;
        interpreter.set("edited", edited.into())?;
        interpreter.set("fade", opacity.into())?;
        let before = aot_renderer.opacity_layer_stats();
        let actual = aot_renderer.snapshot(&aot.render_shared(), 192, 144, 2.0, &input)?;
        let interpreted =
            interpreter_renderer.snapshot(&interpreter.render_shared(), 192, 144, 2.0, &input)?;
        assert_same_pixels(&actual, &interpreted);
        assert_eq!(
            aot_renderer.opacity_layer_stats().reused - before.reused,
            u64::from(reused),
            "x={offset}",
        );
        let pixel = actual.pixel(((offset + 18.0) * 2.0) as u32, 59).unwrap();
        if edited {
            assert!(pixel[0] > pixel[2], "x={offset} pixel={pixel:?}");
        } else {
            assert!(pixel[0] < pixel[2], "x={offset} pixel={pixel:?}");
        }
        let edge = actual.pixel(((offset + 45.0) * 2.0) as u32, 95).unwrap();
        assert!(edge[0] < 200, "x={offset} edge={edge:?}");
        assert_eq!(actual.pixel(170, 60), Some([0xe7, 0xe9, 0xee, 0xff]));
        if offset == 8.0 {
            initial = Some(actual);
        } else if offset == 12.125 {
            // The opaque rectangle's interior is unchanged after resampling.
            let source = initial.as_ref().and_then(|frame| frame.pixel(52, 59));
            assert_eq!(Some(pixel), source);
        }
    }
    Ok(())
}

#[test]
fn hinted_layers_share_textures_without_sharing_placement_or_lifetime()
-> Result<(), Box<dyn std::error::Error>> {
    use rectangle_animation_ui::LayerMotion;
    use xrack_runtime::{Color, Length, Node};

    let gpu = test_device()?;
    let mut shared = Renderer::with_device(gpu.clone())?;
    let mut separate = Renderer::with_device(gpu)?;
    separate.set_hinted_layer_sharing_enabled(false);
    let mut aot = LayerMotion::new();
    aot.set_cache_layer(true);
    let mut scene = aot.render();
    let mut front = scene.children[0].clone();
    front.write_input("x", Length(41.5));
    front.write_input("opacity", 0.42_f64);
    scene.push_child(front);
    let input = Interaction::default();
    let capture =
        |renderer: &mut Renderer, scene: &Node| renderer.snapshot(scene, 192, 144, 2.0, &input);
    assert_same_pixels(
        &capture(&mut shared, &scene)?,
        &capture(&mut separate, &scene)?,
    );
    assert_eq!(shared.opacity_layer_stats().rasterized, 1);
    assert_eq!(shared.opacity_layer_stats().reused, 1);
    assert_eq!(separate.opacity_layer_stats().rasterized, 2);

    // The front layer continues to draw after the original owner is released.
    scene.children_mut()[0].write_input("visible", false);
    for x in [40.125, 35.375] {
        scene.children_mut()[1].write_input("x", Length(x));
        assert_same_pixels(
            &capture(&mut shared, &scene)?,
            &capture(&mut separate, &scene)?,
        );
    }
    assert_eq!(shared.opacity_layer_stats().rasterized, 1);

    scene.children_mut()[0].write_input("visible", true);
    scene.children_mut()[0].write_input("background", Color(0xb84c75ff));
    assert_same_pixels(
        &capture(&mut shared, &scene)?,
        &capture(&mut separate, &scene)?,
    );
    assert_eq!(shared.opacity_layer_stats().rasterized, 2);

    // Equal paint at a different initial pixel phase needs its own texture.
    let mut fractional = scene.children[1].clone();
    fractional.write_input("x", Length(16.375));
    scene.push_child(fractional);
    assert_same_pixels(
        &capture(&mut shared, &scene)?,
        &capture(&mut separate, &scene)?,
    );
    assert_eq!(shared.opacity_layer_stats().rasterized, 3);
    Ok(())
}

#[test]
fn compositor_culls_clear_color_and_fully_occluded_layers() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_runtime::{Color, Length, Node, update_profile};

    let gpu = test_device()?;
    let mut optimized = Renderer::with_device(gpu.clone())?;
    let mut direct = Renderer::with_device(gpu)?;
    direct.set_cached_layer_compositing_enabled(false);
    direct.set_layer_budget(0);

    let rect = |[x, y, width, height]: [f64; 4], tint| {
        let mut item = Node::new("Rectangle", None);
        for (name, length) in [("x", x), ("y", y), ("width", width), ("height", height)] {
            item.write_input(name, Length(length));
        }
        item.write_input("background", Color(tint));
        item
    };
    let background = 0xdbe5f3ff;
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(background));
    let behind = rect([5.0, 5.0, 112.0, 87.0], 0x72584eff);
    let cover = rect([0.0, 0.0, 128.0, 112.0], 0x52637aff);
    let mut panel = rect([9.0, 7.0, 108.0, 88.0], background);
    panel.write_input("clip", true);
    panel.write_input("border-radius", Length(14.0));
    for index in 0..12 {
        let x = (index % 4) as f64 * 26.0 + 2.0;
        let y = (index / 4) as f64 * 23.0 + 2.0;
        let tint = [0x225481ff, 0x677934ff][index % 2];
        let mut card = rect([x, y, 23.0, 20.0], tint);
        card.write_input("opacity", 0.62_f64);
        card.write_input("cache-rendering-hint", true);
        card.push_child(rect([4.0, 5.0, 14.0, 10.0], 0xeca37fff));
        panel.push_child(card);
    }
    scene.set_children(vec![behind, panel, cover]);
    let input = Interaction::default();
    for (behind, cover, expected_batches) in [
        (false, None, 1),
        (true, None, 3),
        (true, Some(0x52637aff), 1),
        (true, Some(0x52637a80), 4),
    ] {
        scene.children_mut()[0].write_input("visible", behind);
        let foreground = &mut scene.children_mut()[2];
        foreground.write_input("visible", cover.is_some());
        if let Some(tint) = cover {
            foreground.write_input("background", Color(tint));
        }
        let mut first = None;
        let first_sample = update_profile::measure(|| {
            first = Some(optimized.snapshot(&scene, 256, 224, 2.0, &input));
        })
        .ok_or("missing first compositor profile")?;
        first.ok_or("missing first compositor frame")??;
        let mut rounded_tiles = optimized.rounded_tile_rasterizations();
        for _ in 0..2 {
            optimized.snapshot(&scene, 256, 224, 2.0, &input)?;
            rounded_tiles += optimized.rounded_tile_rasterizations();
        }
        if !behind && cover.is_none() {
            assert_eq!(rounded_tiles, 0);
        }
        if cover == Some(0x52637a80) {
            // The opaque cover stopped using the round clip. Restoring its
            // content needs one mask capture and one window submission.
            assert_eq!(first_sample.gpu_submissions, 2);
        }
        let mut actual = None;
        let sample = update_profile::measure(|| {
            actual = Some(optimized.snapshot(&scene, 256, 224, 2.0, &input));
        })
        .ok_or("missing compositor profile")?;
        let actual = actual.ok_or("missing compositor frame")??;
        let expected = direct.snapshot(&scene, 256, 224, 2.0, &input)?;
        assert_eq!(
            sample.quad_batches, expected_batches,
            "behind={behind}, cover={cover:?}"
        );
        assert_eq!(actual.layout, expected.layout);
        for (index, (actual, expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            assert!(
                actual.abs_diff(*expected) <= 1,
                "behind={behind}, cover={cover:?}, byte={index}: {actual} vs {expected}"
            );
        }
    }
    Ok(())
}

#[test]
fn cached_layer_compositor_preserves_order_across_mixed_display_lists()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_layout::Rect;
    use xrack_runtime::{
        Color, Image, ImageFit, ImageFormat, Length, LoadedImage, Node, update_profile,
    };

    let gpu = test_device()?;
    let mut batched = Renderer::with_device(gpu.clone())?;
    let mut separate = Renderer::with_device(gpu)?;
    separate.set_cached_layer_compositing_enabled(false);
    let rect = |[x, y, width, height]: [f64; 4], color: u32| {
        let mut node = Node::new("Rectangle", None);
        for (name, value) in [("x", x), ("y", y), ("width", width), ("height", height)] {
            node.write_input(name, Length(value));
        }
        node.write_input("background", Color(color));
        node.write_input("border-radius", Length(3.0));
        node
    };
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0xe7e9eeff));
    for index in 0..16 {
        let x = 3.0 + (index % 4) as f64 * 29.0;
        let y = 4.0 + (index / 4) as f64 * 27.0;
        let tint = [0x263854ff, 0x3e7c65ff][index % 2];
        let mut card = rect([x, y, 24.0, 21.0], tint);
        card.write_input("cache-rendering-hint", true);
        card.write_input("opacity", (0.5 + index as f64 * 0.06));
        card.push_child(rect([4.0, 4.0, 14.0, 12.0], 0xebaa58cf));
        scene.push_child(card);
    }
    let mut behind = rect([1.0, 1.0, 101.0, 24.0], 0x315d9fa1);
    let mut between = rect([18.0, 49.0, 69.0, 22.0], 0xa3426bdd);
    let mut in_front = rect([20.0, 76.0, 49.0, 34.0], 0xf2975880);
    for item in [&mut behind, &mut between, &mut in_front] {
        item.write_input("visible", false);
    }
    let mask = Image::Loaded(LoadedImage::new(
        ImageFormat::Png,
        std::fs::read("examples/media/assets/color-mask.png")?,
        [16, 12],
    ));
    let sprite = Image::Loaded(LoadedImage::new(
        ImageFormat::Png,
        std::fs::read("examples/media/assets/sprite-atlas.png")?,
        [8, 8],
    ));
    let image = |source: Image, x: f64, y: f64| {
        let mut node = Node::new("Image", None);
        for (name, value) in [("x", x), ("y", y), ("width", 12.75), ("height", 10.375)] {
            node.write_input(name, Length(value));
        }
        node.write_input("source", source);
        node.write_input("image-fit", ImageFit::Fill);
        node.write_input("visible", false);
        node
    };
    let mut children = scene.take_children().unwrap();
    children.splice(
        0..0,
        [
            behind,
            image(mask.clone(), 11.25, 6.25),
            image(sprite.clone(), 40.25, 7.25),
        ],
    );
    children.splice(
        11..11,
        [
            between,
            image(sprite.clone(), 21.25, 57.25),
            image(mask, 76.25, 62.25),
        ],
    );
    children.push(in_front);
    scene.set_children(children);
    let input = Interaction::default();
    for (frame, expected_batches) in [
        (0, 0),
        (1, 1),
        (2, 1),
        (3, 0),
        (4, 1),
        (5, 1),
        (6, 0),
        (7, 0),
        (8, 0),
        (9, 0),
    ] {
        let x = match frame {
            0 => 3.0,
            2 | 3 => 24.375,
            _ => 3.125,
        };
        scene.children_mut()[3].write_input("x", Length(x));
        for slot in [0, 11, 22] {
            if frame <= 6 {
                scene.children_mut()[slot].write_input("visible", (frame == 3 || frame >= 6));
            }
        }
        for slot in [1, 2, 12, 13] {
            scene.children_mut()[slot].write_input("visible", (frame == 3));
        }
        if frame == 5 {
            let outline = Rect::new(7.0, 7.0, 16.0, 14.0);
            batched.set_inspection_outline(Some(outline));
            separate.set_inspection_outline(Some(outline));
        } else if frame == 9 {
            scene.children_mut()[11].write_input("background", Color(0xc16268dd));
        }
        let before = batched.display_batch_stats();
        let mut result = None;
        let sample = update_profile::measure(|| {
            result = Some(batched.snapshot(&scene, 256, 224, 2.0, &input));
        })
        .unwrap();
        let actual = result.unwrap()?;
        let expected = separate.snapshot(&scene, 256, 224, 2.0, &input)?;
        let cached_rectangles = matches!(frame, 7 | 8);
        if !cached_rectangles {
            assert_same_pixels(&actual, &expected);
        } else {
            for (index, (actual, expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
                assert!(
                    actual.abs_diff(*expected) <= 1,
                    "channel {index}: {actual} vs {expected}"
                );
            }
        }
        let image_batches = batched.display_batch_stats().image_batches - before.image_batches;
        assert_eq!(image_batches, if frame == 3 { 2 } else { 0 });
        if !cached_rectangles {
            assert_eq!(
                sample.quad_batches,
                expected_batches + image_batches as usize,
                "frame {frame}"
            );
        } else {
            assert!(
                (1..19).contains(&sample.quad_batches),
                "frame {frame}: {} draw batches",
                sample.quad_batches,
            );
        }
        if frame != 0 && frame != 7 {
            assert_eq!(sample.gpu_submissions, 1, "frame {frame}");
        }
    }

    for slot in [1, 2, 12, 13] {
        let image = &mut scene.children_mut()[slot];
        for name in ["x", "y"] {
            let length = f64::from(image.length(name).unwrap()).round();
            image.write_input(name, Length(length));
        }
        image.write_input("width", Length(13.0));
        image.write_input("height", Length(10.0));
        image.write_input("visible", true);
    }
    let mut label = Node::new("Label", None);
    for (name, value) in [
        ("x", 18.0),
        ("y", 64.0),
        ("width", 60.0),
        ("height", 16.0),
        ("font-size", 12.0),
    ] {
        label.write_input(name, Length(value));
    }
    label.write_input("text", "Ready".to_owned());
    label.write_input("color", Color(0xfffffff0));
    scene.push_child(label);

    for revision in 0..4 {
        match revision {
            1 => {
                scene.children_mut()[1].write_input("source", sprite.clone());
            }
            2 => {
                scene.children_mut()[23].write_input("text", "Updated".to_owned());
            }
            3 => {
                assert!(batched.set_text_scale(1.25));
                assert!(separate.set_text_scale(1.25));
            }
            _ => {}
        }
        for frame in 0..4 {
            let mut result = None;
            let sample = update_profile::measure(|| {
                result = Some(batched.snapshot(&scene, 256, 224, 2.0, &input));
            })
            .unwrap();
            let actual = result.unwrap()?;
            let expected = separate.snapshot(&scene, 256, 224, 2.0, &input)?;
            assert_eq!(actual.layout, expected.layout);
            for (index, (actual, expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
                assert!(
                    actual.abs_diff(*expected) <= 1,
                    "revision {revision} frame {frame} channel {index}: {actual} vs {expected}"
                );
            }
            if frame == 3 {
                assert!(
                    (3..24).contains(&sample.quad_batches),
                    "revision {revision}"
                );
                assert_eq!(sample.gpu_submissions, 1, "revision {revision}");
            }
        }
    }
    Ok(())
}

#[test]
fn cached_layers_flatten_nested_panels_in_paint_order() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node, update_profile};

    let gpu = test_device()?;
    let node = |kind, [x, y, width, height]: [f64; 4]| {
        let mut item = Node::new(kind, None);
        for (name, value) in [("x", x), ("y", y), ("width", width), ("height", height)] {
            item.write_input(name, Length(value));
        }
        item
    };
    let make_panel = |x: f64, z: f64, tint: u32| {
        let mut panel = node("Rectangle", [x, 6.0, 64.0, 84.0]);
        panel.write_input("background", Color(tint));
        panel.write_input("z", z);
        let mut layout = node("VerticalLayout", [2.0, 2.0, 60.0, 80.0]);
        layout.write_input("padding", Length(2.0));
        layout.write_input("spacing", Length(2.0));
        for row in 0..4 {
            let mut card = node("Rectangle", [0.0, 0.0, 54.0, 16.0]);
            card.write_input("background", Color(0x263854ff));
            card.write_input("border-radius", Length(4.0));
            card.write_input("cache-rendering-hint", true);
            card.write_input("opacity", (0.55 + f64::from(row) * 0.08));
            let mut mark = node("Rectangle", [5.0, 5.0, 19.0, 7.0]);
            mark.write_input("background", Color(0x81b4e8ff));
            card.push_child(mark);
            layout.push_child(card);
        }
        let mut badge = layout.children[0].clone();
        badge.write_input("x", Length(2.0));
        badge.write_input("y", Length(54.0));
        badge.write_input("width", Length(16.0));
        badge.children_mut()[0].write_input("width", Length(6.0));
        panel.push_child(layout);
        panel.push_child(badge);
        panel
    };
    for track_nodes in [false, true] {
        let mut batched = Renderer::with_device(gpu.clone())?;
        let mut separate = Renderer::with_device(gpu.clone())?;
        batched.set_opaque_layer_caching_enabled(track_nodes);
        separate.set_opaque_layer_caching_enabled(track_nodes);
        separate.set_cached_layer_compositing_enabled(false);
        let mut scene = Node::new("Window", None);
        scene.write_input("background", Color(0xe7e9eeff));
        scene.set_children(vec![
            make_panel(55.0, 1.0_f64, 0xa0805cc0),
            make_panel(4.0, -1.0_f64, 0x82badbdd),
        ]);
        let input = Interaction::default();
        let mut old_mark = None;
        let mut old_corner = None;
        for frame in 0..28 {
            if frame == 4 {
                scene.children_mut()[0].children_mut()[0].children_mut()[0]
                    .write_input("opacity", 0.9_f64);
                scene.children_mut()[0].children_mut()[1].write_input("x", Length(2.123));
            } else if matches!(frame, 5 | 6 | 7) {
                let x = [57.123, 66.125, 2.123][frame - 5];
                scene.children_mut()[0].children_mut()[1].write_input("x", Length(x));
            } else if frame == 8 {
                scene.children_mut()[0].write_input("background", Color(0x465c9ec0));
            } else if frame == 10 {
                let badge = &mut scene.children_mut()[0].children_mut()[1];
                badge.write_input("x", Length(57.123));
                badge.children_mut()[0].write_input("background", Color(0xfc783eff));
            } else if frame == 11 {
                scene.children_mut()[0].write_input("clip", true);
                scene.children_mut()[0].write_input("border-radius", Length(7.0));
            } else if matches!(frame, 12 | 15 | 16 | 17) {
                let (x, y) = match frame {
                    15 => (57.123, 1.125),
                    16 => (66.125, 1.125),
                    _ => (2.123, 54.0),
                };
                let badge = &mut scene.children_mut()[0].children_mut()[1];
                badge.write_input("x", Length(x));
                badge.write_input("y", Length(y));
            } else if frame == 18 {
                let panel = &mut scene.children_mut()[0];
                let mut viewport = node("Rectangle", [2.0, 2.0, 60.0, 80.0]);
                viewport.write_input("clip", true);
                viewport.write_input("border-radius", Length(9.0));
                viewport.write_input("border-top-left-radius", Length(14.0));
                let mut layout = std::mem::replace(&mut panel.children_mut()[0], viewport);
                layout.write_input("x", Length(0.0));
                layout.write_input("y", Length(0.0));
                panel.children_mut()[0].push_child(layout);
            } else if frame == 23 {
                scene.children_mut()[0].children_mut()[0]
                    .write_input("border-top-left-radius", Length(18.0));
            }
            let before = batched.opacity_layer_stats();
            let mut result = None;
            let sample = update_profile::measure(|| {
                result = Some(batched.snapshot(&scene, 256, 192, 2.0, &input));
            })
            .unwrap();
            let actual = result.unwrap()?;
            let expected = separate.snapshot(&scene, 256, 192, 2.0, &input)?;
            assert_eq!(actual.layout, expected.layout);
            for (byte, (actual, expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
                assert!(
                    actual.abs_diff(*expected) <= 1,
                    "frame {frame} byte {byte}: {actual} vs {expected}"
                );
            }
            if (3..=7).contains(&frame) || (15..=17).contains(&frame) || matches!(frame, 22 | 27) {
                assert!(sample.quad_batches > 0, "frame {frame}");
                assert_eq!(sample.gpu_submissions, 1, "frame {frame}");
                assert_eq!(batched.opacity_layer_stats().rasterized, before.rasterized);
                assert_eq!(
                    actual.pixel(244, 129),
                    Some([0xe7, 0xe9, 0xee, 0xff]),
                    "frame {frame}"
                );
            } else if matches!(frame, 8 | 10 | 11) {
                assert_eq!(sample.quad_batches, 0, "frame {frame}");
            }
            if frame == 5 {
                old_mark = actual.pixel(236, 133);
            } else if frame == 10 {
                assert_ne!(actual.pixel(236, 133), old_mark);
            } else if frame == 22 {
                old_corner = actual.pixel(122, 26);
            } else if frame == 27 {
                assert_ne!(actual.pixel(122, 26), old_corner);
            }
        }
    }
    Ok(())
}

#[test]
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn transient_opacity_atlas_preserves_order_across_an_interleaved_capture()
-> Result<(), Box<dyn std::error::Error>> {
    use rectangle_animation_ui::TransientOpacityAtlasDemo;
    use xrack_runtime::{Component, Length, Node, update_profile};

    let gpu = test_device()?;
    let mut optimized = Renderer::with_device(gpu.clone())?;
    let mut interpreted = Renderer::with_device(gpu.clone())?;
    interpreted.set_atlas_batching_enabled(false);
    let mut direct = Renderer::with_device(gpu)?;
    direct.set_opacity_atlas_enabled(false);
    let input = Interaction::default();
    let snapshot = |renderer: &mut Renderer, scene: &Node| {
        let mut result = None;
        let sample = update_profile::measure(|| {
            result = Some(renderer.snapshot(scene, 256, 192, 2.0, &input));
        })
        .unwrap();
        result.unwrap().map(|frame| (frame, sample.gpu_submissions))
    };
    let mut aot = TransientOpacityAtlasDemo::new();
    let program = interpret_example("tests/rendering/gpu/rectangle_animation.xr");
    let interpreter = program.create("TransientOpacityAtlasDemo")?;
    for (revision, x, groups, submissions) in [
        (0, 8.0, 0, 0),
        (1, 10.25, 0, 0),
        (2, -6.375, 2, 2),
        (3, 23.125, 2, 1),
    ] {
        aot.set_revision(revision);
        aot.set_first_x(Length(x));
        interpreter.set("revision", revision.into())?;
        interpreter.set("first-x", Length(x).into())?;
        let scene = aot.render_shared();
        let before = optimized.opacity_atlas_stats();
        let (actual, batched_submissions) = snapshot(&mut optimized, &scene)?;
        let after = optimized.opacity_atlas_stats();
        assert_eq!(after.groups - before.groups, groups, "revision={revision}");
        assert_eq!(
            after.submissions - before.submissions,
            submissions,
            "revision={revision}"
        );
        let (native, separate_submissions) = snapshot(&mut interpreted, &interpreter.render())?;
        if groups > 0 {
            assert!(
                batched_submissions < separate_submissions,
                "revision={revision} batched={batched_submissions} separate={separate_submissions}"
            );
        }
        assert_same_pixels(&actual, &native);
        let expected = direct.snapshot(&scene, 256, 192, 2.0, &input)?;
        assert_eq!(actual.layout, expected.layout);
        for (index, (a, b)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            assert!(
                a.abs_diff(*b) <= 2,
                "revision={revision} pixel ({}, {}) channel {}: {a} vs {b}",
                index / 4 % 256,
                index / 4 / 256,
                index % 4
            );
        }
    }
    assert!(optimized.rounded_rectangle_batch_draws() > 0);
    Ok(())
}

#[test]
fn window_compositor_combines_retained_and_clipped_opacity_groups()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node, Orientation, update_profile};

    let gpu = test_device()?;
    let mut composited = Renderer::with_device(gpu.clone())?;
    let mut canvas = Renderer::with_device(gpu)?;
    canvas.set_cached_layer_compositing_enabled(false);

    let place = |kind, [x, y, width, height]: [f64; 4]| {
        let mut node = Node::new(kind, None);
        for (name, value) in [("x", x), ("y", y), ("width", width), ("height", height)] {
            node.write_input(name, Length(value));
        }
        node
    };
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0xffffffff));
    let mut viewport = place("Rectangle", [4.0, 8.0, 196.0, 106.0]);
    viewport.write_input("clip", true);
    viewport.write_input("border-radius", Length(24.0));
    let mut scroll = place("Flickable", [0.0, 0.0, 196.0, 106.0]);
    scroll.write_input("content-height", Length(132.0));
    for index in 0..16 {
        let x = f64::from(index % 4 * 47 + 2);
        let y = f64::from(index / 4 * 26 + 2);
        let mut card = place("Rectangle", [x, y, 42.0, 23.0]);
        card.write_input("opacity", 0.61_f64);
        card.write_input("border-radius", Length(4.0));
        card.write_input(
            "background",
            Color([0x253c57ff, 0x376143ff, 0x683e66ff, 0x674323ff][index as usize % 4]),
        );
        let mut child = place("Rectangle", [7.0, 8.0, 14.0, 10.0]);
        child.write_input("background", Color(0xb7e5cdff));
        card.push_child(child);
        scroll.push_child(card);
    }
    // Overlap a cropped card with a later draw, whose paint order must remain
    // unchanged even when one group is captured and the other is retained.
    let mut progress = place("ProgressIndicator", [8.0, 6.0, 94.0, 7.0]);
    progress.write_input("progress", 0.5_f64);
    progress.write_input("animated", false);
    scroll.push_child(progress);
    viewport.push_child(scroll);
    scene.push_child(viewport);

    let mut input = Interaction::default();
    let mut placement = composited.layout_with_input(&scene, Size::new(208.0, 120.0), &input);
    let mut used_both_sources = false;
    let offsets = [
        0.0, 0.25, 0.5, 0.75, 1.5, 2.25, 3.0, 3.75, 4.0, 4.25, 4.5, 0.0,
    ];
    for (frame, offset) in offsets
        .into_iter()
        .cycle()
        .take(offsets.len() * 3)
        .enumerate()
    {
        if frame == offsets.len() * 2 {
            // Invalidate one cached tile while keeping the neighboring cards
            // and the composition order unchanged.
            scene.children_mut()[0].children_mut()[0].children_mut()[0].children_mut()[0]
                .write_input("background", Color(0xeda854ff));
        }
        input.accessibility_scroll_to(&placement, &[0, 0], Orientation::Vertical, offset);
        let layers = composited.opacity_layer_stats();
        let atlas = composited.opacity_atlas_stats();
        let mut actual = None;
        let profile = update_profile::measure(|| {
            actual = Some(composited.snapshot(&scene, 416, 240, 2.0, &input));
        })
        .ok_or("missing window composite profile")?;
        let actual = actual.ok_or("missing window composite frame")??;
        let expected = canvas.snapshot(&scene, 416, 240, 2.0, &input)?;
        used_both_sources |= profile.quad_batches > 0
            && composited.opacity_layer_stats().reused >= layers.reused + 8
            && composited.opacity_atlas_stats().groups > atlas.groups;
        assert_eq!(actual.layout, expected.layout);
        assert_composite(
            software_vulkan(&composited),
            &actual.rgba,
            &expected.rgba,
            1,
            format_args!("layers offset={offset}"),
        );
        placement = actual.layout;
    }
    assert!(used_both_sources);

    // The later progress paint above exercises ordering. With just the
    // cards left, both kinds of cached texture should use one draw.
    scene.children_mut()[0].children_mut()[0].pop_child();
    let mut shared_draw = false;
    for offset in offsets {
        input.accessibility_scroll_to(&placement, &[0, 0], Orientation::Vertical, offset);
        let before = composited.opacity_atlas_stats();
        let layers = composited.opacity_layer_stats();
        let mut actual = None;
        let profile = update_profile::measure(|| {
            actual = Some(composited.snapshot(&scene, 416, 240, 2.0, &input));
        })
        .ok_or("missing shared atlas profile")?;
        placement = actual.ok_or("missing shared atlas frame")??.layout;
        let after = composited.opacity_atlas_stats();
        if after.retained_hits > before.retained_hits
            && after.groups == before.groups
            && composited.opacity_layer_stats().reused >= layers.reused + 8
        {
            assert_eq!(profile.quad_batches, 1, "offset={offset}");
            shared_draw = true;
        }
    }
    assert!(shared_draw);

    // A scrolling inner clip can alternate between an analytic shape and
    // a raster mask under the stationary outer clip.
    let scroll = &mut scene.children_mut()[0].children_mut()[0];
    let mut panel = place("Rectangle", [0.0, 0.0, 188.0, 126.0]);
    panel.write_input("clip", true);
    panel.write_input("border-radius", Length(24.0));
    panel.set_children(scroll.take_children().unwrap());
    let mut label = place("Label", [42.0, 25.0, 71.0, 14.0]);
    label.write_input("text", "Scroll".to_owned());
    panel.push_child(label);
    scroll.push_child(panel);
    for offset in offsets.into_iter().cycle().take(offsets.len() * 2) {
        input.accessibility_scroll_to(&placement, &[0, 0], Orientation::Vertical, offset);
        let actual = composited.snapshot(&scene, 416, 240, 2.0, &input)?;
        let expected = canvas.snapshot(&scene, 416, 240, 2.0, &input)?;
        assert_eq!(actual.layout, expected.layout);
        assert_composite(
            software_vulkan(&composited),
            &actual.rgba,
            &expected.rgba,
            1,
            format_args!("nested clips offset={offset}"),
        );
        placement = actual.layout;
    }

    let retained_hits = composited.opacity_atlas_stats().retained_hits;
    assert!(
        retained_hits > 0,
        "the recurring clips should reuse a captured tile"
    );
    composited.set_layer_budget(0);
    composited.snapshot(&scene, 416, 240, 2.0, &input)?;
    assert_eq!(
        composited.opacity_atlas_stats().retained_hits,
        retained_hits
    );
    Ok(())
}

#[test]
fn layout_example_reflows_instances_and_paints_aligned_cards() {
    let mut renderer = test_renderer().expect("GPU test requires an adapter and installed fonts");
    let mut demo = LayoutDemo::new();
    let input = Interaction::default();
    let scene = demo.render();
    let wide = renderer.snapshot(&scene, 620, 338, 1.0, &input).unwrap();
    let cards = &wide.layout.at_path(&[0, 2]).unwrap().children;
    assert_eq!(cards[0].bounds.width, 128.0);
    assert_eq!(cards[1].bounds.width, 150.0);
    assert_eq!(cards[2].bounds.width, 250.0);
    assert!(cards[1].bounds.y > cards[0].bounds.y);
    let y = (cards[0].bounds.y + 25.0) as u32;
    assert_eq!(wide.pixel(42, y), Some([0x31, 0x4b, 0x80, 255]));

    let narrow = renderer.snapshot(&scene, 500, 338, 1.0, &input).unwrap();
    let narrower = &narrow.layout.at_path(&[0, 2]).unwrap().children;
    assert_eq!(narrower[0].bounds.width, 128.0);
    assert!(narrower[1].bounds.width < 150.0);
    assert!(narrower[2].bounds.width < 250.0);

    assert!(demo.dispatch("toggle", "clicked"));
    let centered = renderer
        .snapshot(&demo.render(), 620, 338, 1.0, &input)
        .unwrap();
    let centered_cards = &centered.layout.at_path(&[0, 2]).unwrap().children;
    assert_eq!(centered_cards[0].bounds.x, 100.0);
    assert_eq!(centered_cards[1].bounds.width, 124.0);
    assert_eq!(centered.pixel(42, y), Some([0x10, 0x17, 0x25, 255]));
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        wide.save_png(std::path::Path::new(&path).join("layout-demo.png"))
            .unwrap();
    }
}

#[test]
fn a_fixed_image_paints_its_new_source_with_the_previous_layout() {
    use media_ui::NineSliceDemo;
    use xrack_runtime::{Length, Node};

    let mut renderer = test_renderer().unwrap();
    let mut scene = Node::new("Window", None);
    let mut image = Node::new("Image", None);
    image.write_input("x", Length(8.0));
    image.write_input("y", Length(8.0));
    image.write_input("width", Length(48.0));
    image.write_input("height", Length(32.0));
    image.mark_paint_only("source");
    scene.push_child(image);
    let input = Interaction::default();
    let before = renderer.snapshot(&scene, 64, 48, 1.0, &input).unwrap();
    let mut updated = scene.clone();
    updated.children_mut()[0].write_input("source", NineSliceDemo::new().get_frame());
    assert!(scene.same_frame_inputs(&updated));
    let after = renderer
        .snapshot_prepared(&updated, before.layout.clone(), 64, 48, 1.0, &input)
        .unwrap();
    assert_eq!(before.layout, after.layout);
    assert_eq!(before.pixel(0, 0), after.pixel(0, 0));
    assert!((8..40).any(|y| (8..56).any(|x| before.pixel(x, y) != after.pixel(x, y))));
}

#[test]
fn animated_gif_samples_composited_frames_and_freezes_offscreen_and_when_paused() {
    use media_ui::AnimatedImageDemo;
    use std::time::{Duration, Instant};
    use xrack_runtime::{Image, ImagePlaybackQueue};

    let mut renderer = test_renderer().unwrap();
    let mut ui = AnimatedImageDemo::new();
    ui.set_passes(0);
    let mut playback = ImagePlaybackQueue::default();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let sync = |playback: &mut ImagePlaybackQueue, ui: &AnimatedImageDemo, ms| {
        let scene = ui.render_shared();
        let pulse = scene.find("pulse").unwrap();
        playback.sync(
            at(ms),
            [(&pulse.image_playback().unwrap(), pulse.is_visible())],
        );
    };
    let input = Interaction::default();
    let capture = |renderer: &mut Renderer, ui: &AnimatedImageDemo| {
        renderer
            .snapshot(&ui.render_shared(), 460, 258, 1.0, &input)
            .unwrap()
    };
    let coral = Some([0xfc, 0x88, 0x6d, 255]);
    let teal = Some([0x39, 0xd6, 0xbc, 255]);
    let blue = Some([0x51, 0x6c, 0xfe, 255]);

    sync(&mut playback, &ui, 0);
    assert_eq!(ui.get_frame_total(), 3);
    assert_eq!(playback.deadline(), Some(at(80)));
    let initial = capture(&mut renderer, &ui);
    assert_eq!(initial.pixel(60, 80), coral);
    assert_eq!(initial.pixel(190, 80), coral);

    assert!(!playback.advance(at(79)));
    assert!(playback.advance(at(80)));
    assert_eq!(ui.get_frame(), 1);
    let first = capture(&mut renderer, &ui);
    assert_eq!(first.pixel(60, 80), teal);
    assert_eq!(first.pixel(190, 80), coral);
    assert_eq!(first.pixel(300, 80), coral);
    let mut cropped = ui.render();
    let pulse = cropped
        .children_mut()
        .iter_mut()
        .find(|node| node.element_id() == Some("pulse"))
        .unwrap();
    pulse.write_input("source-clip-x", 16_i64);
    let cropped_frame = renderer.snapshot(&cropped, 460, 258, 1.0, &input).unwrap();
    assert_eq!(
        cropped_frame.pixel(60, 80),
        coral,
        "cropping follows the sampled GIF frame"
    );

    let pulse = cropped
        .children_mut()
        .iter_mut()
        .find(|node| node.element_id() == Some("pulse"))
        .unwrap();
    pulse.write_input("colorize", xrack_runtime::Color(0xffd177ff));
    let tinted = renderer.snapshot(&cropped, 460, 258, 1.0, &input).unwrap();
    assert_eq!(tinted.pixel(60, 80), Some([255, 209, 119, 255]));
    assert_eq!(
        tinted.pixel(300, 80),
        coral,
        "the static preview keeps the source color"
    );

    ui.set_pause(true);
    sync(&mut playback, &ui, 100);
    assert!(playback.deadline().is_none());
    assert!(!playback.advance(at(1000)));
    assert_eq!(ui.get_frame(), 1);

    ui.set_pause(false);
    ui.set_rate(2.0);
    sync(&mut playback, &ui, 1000);
    assert_eq!(playback.deadline(), Some(at(1050)));
    assert!(playback.advance(at(1050)));
    assert_eq!(ui.get_frame(), 2);
    let second = capture(&mut renderer, &ui);
    assert_eq!(second.pixel(60, 80), coral, "restore-previous GIF disposal");
    assert_eq!(second.pixel(190, 80), blue);

    ui.set_show(false);
    sync(&mut playback, &ui, 1060);
    assert!(playback.deadline().is_none());
    assert!(!playback.advance(at(2000)));
    assert_eq!(ui.get_frame_total(), 3);
    ui.set_show(true);
    sync(&mut playback, &ui, 2000);
    assert_eq!(playback.deadline(), Some(at(2020)));
    assert!(playback.advance(at(2020)));
    assert_eq!(ui.get_frame(), 0);

    assert!(playback.advance(at(2150)));
    assert_eq!(ui.get_frame(), 2);
    assert!(playback.next_finished().unwrap().finish());
    assert_eq!(ui.get_completions(), 1);
    assert!(playback.next_finished().is_none());
    assert!(playback.deadline().is_none());

    ui.set_running(false);
    sync(&mut playback, &ui, 2150);
    assert_eq!(ui.get_frame(), 0);
    ui.set_animation(Image::Empty);
    sync(&mut playback, &ui, 2150);
    assert_eq!(ui.get_frame_total(), 0);
}

#[test]
fn whole_subtree_opacity_and_sibling_z_match_gpu_and_input() {
    use layout_ui::CompositingDemo;

    let mut renderer = test_renderer().unwrap();
    let mut ui = CompositingDemo::new();
    let mut input = Interaction::default();
    let scene = ui.render_shared();
    let half = renderer.snapshot(&scene, 460, 292, 1.0, &input).unwrap();
    let assert_rgb = |pixel: Option<[u8; 4]>, expected: [u8; 4]| {
        let pixel = pixel.unwrap();
        assert!(
            pixel
                .iter()
                .zip(expected)
                .all(|(actual, target)| actual.abs_diff(target) <= 1),
            "{pixel:?} != {expected:?}"
        );
    };
    assert_rgb(half.pixel(36, 66), [136, 12, 19, 255]);
    assert_rgb(half.pixel(78, 91), [8, 12, 146, 255]);
    assert_rgb(half.pixel(108, 108), [8, 75, 82, 255]);
    assert_eq!(half.pixel(312, 92), Some([57, 214, 188, 255]));
    let point = Point { x: 312.0, y: 92.0 };
    input.pointer_move(&scene, &half.layout, point);
    assert_eq!(input.hovered.as_ref().unwrap().id, Some("first"));

    let stats = renderer.opacity_layer_stats();
    assert_eq!(stats.rasterized, 1);
    ui.set_fade(0.25);
    let quarter = renderer
        .snapshot(&ui.render_shared(), 460, 292, 1.0, &input)
        .unwrap();
    assert_eq!(quarter.layout, half.layout);
    assert_rgb(quarter.pixel(78, 91), [12, 17, 92, 255]);
    assert_eq!(renderer.opacity_layer_stats().rasterized, stats.rasterized);
    assert_eq!(renderer.opacity_layer_stats().reused, stats.reused + 1);

    let mut changed = ui.render();
    changed.children_mut()[2].children_mut()[0]
        .write_input("background", xrack_runtime::Color(0xffff00ff));
    let refreshed = renderer.snapshot(&changed, 460, 292, 1.0, &input).unwrap();
    assert_rgb(refreshed.pixel(78, 91), [76, 81, 28, 255]);
    if cfg!(any(target_os = "ios", target_os = "android")) {
        assert_eq!(
            renderer.opacity_layer_stats().rasterized,
            stats.rasterized + 1
        );
    } else {
        assert_eq!(renderer.opacity_layer_stats().rasterized, stats.rasterized);
        assert_eq!(renderer.opacity_atlas_stats().groups, 0);
    }

    ui.set_fade(0.0);
    let clear = ui.render_shared();
    assert!(
        scene
            .find("composite")
            .unwrap()
            .same_frame_inputs(clear.find("composite").unwrap())
    );
    let invisible = renderer
        .snapshot(&clear, 460, 292, 1.0, &Interaction::default())
        .unwrap();
    assert_eq!(invisible.layout, half.layout);
    assert_eq!(invisible.pixel(78, 91), Some([16, 23, 37, 255]));

    ui.set_first_layer(0.0);
    let behind = ui.render_shared();
    let reordered = renderer
        .snapshot(&behind, 460, 292, 1.0, &Interaction::default())
        .unwrap();
    assert_eq!(reordered.pixel(312, 92), Some([255, 209, 119, 255]));
    input.reconcile(&behind, &reordered.layout);
    assert_eq!(input.hovered.as_ref().unwrap().id, Some("second"));

    ui.set_fade(1.0);
    let opaque = renderer
        .snapshot(&ui.render_shared(), 920, 584, 2.0, &Interaction::default())
        .unwrap();
    assert_eq!(opaque.pixel(156, 182), Some([0, 0, 255, 255]));
    assert_rgb(opaque.pixel(216, 216), [0, 128, 127, 255]);
}

#[test]
fn transformed_controls_keep_layout_geometry_and_share_exact_hit_coordinates() {
    use layout_ui::TransformDemo;

    let mut renderer = test_renderer().unwrap();
    let mut ui = TransformDemo::new();
    let mut input = Interaction::default();
    let scene = ui.render_shared();
    let snapshot = renderer.snapshot(&scene, 460, 286, 1.0, &input).unwrap();
    let tile = snapshot.layout.at_path(&[1, 0]).unwrap();
    assert_eq!(
        tile.bounds,
        xrack_layout::Rect::new(110.0, 80.0, 88.0, 56.0)
    );
    let tile_bounds = tile.window_bounds(tile.bounds);
    assert_eq!(tile_bounds, xrack_layout::Rect::new(54.0, 80.0, 56.0, 88.0));
    let hot = snapshot.layout.at_path(&[1, 0, 0]).unwrap();
    let mapped = hot.map_to_window(Point { x: 139.0, y: 99.0 });
    assert_eq!(mapped, Point { x: 91.0, y: 109.0 });
    assert_eq!(snapshot.pixel(91, 109), Some([57, 214, 188, 255]));
    assert_eq!(snapshot.pixel(139, 99), Some([38, 54, 83, 255]));
    // The tiny red rectangle starts in a rounded corner of the tile.
    assert_eq!(snapshot.pixel(109, 81), Some([38, 54, 83, 255]));
    // The innermost rectangle uses a negative X scale.
    assert_eq!(snapshot.pixel(86, 152), Some([255, 209, 119, 255]));
    assert_ne!(snapshot.pixel(86, 140), Some([255, 209, 119, 255]));

    input.pointer_move(&scene, &snapshot.layout, mapped);
    assert_eq!(input.hovered.as_ref().unwrap().id, Some("hot"));
    input.pointer_press_in_scene(&scene, &snapshot.layout);
    let target = input.pointer_release_target().unwrap();
    assert!(ui.dispatch_at(&scene, &target.path, "clicked"));
    assert_eq!(ui.get_clicks(), 1);

    let ruler = snapshot.layout.at_path(&[1, 1]).unwrap();
    let on_slider = |fraction: f32| {
        ruler.map_to_window(Point {
            x: ruler.bounds.x + ruler.bounds.width * fraction,
            y: ruler.bounds.y + ruler.bounds.height * 0.5,
        })
    };
    input.pointer_move(&scene, &snapshot.layout, on_slider(0.5));
    assert_eq!(input.hovered.as_ref().unwrap().id, Some("ruler"));
    input.pointer_press_in_scene(&scene, &snapshot.layout);
    let action = input.slider_press(&scene, &snapshot.layout).unwrap();
    assert!(ui.adjust_range_at(&scene, &action.path, action.action));
    assert!((ui.get_amount() - 0.5).abs() < 0.04);
    input.pointer_move(&scene, &snapshot.layout, on_slider(0.8));
    let action = input.slider_drag(&scene, &snapshot.layout).unwrap();
    assert!(ui.adjust_range_at(&scene, &action.path, action.action));
    assert!(ui.get_amount() > 0.78);

    ui.set_scale_factor(0.0);
    let collapsed = ui.render_shared();
    let snapshot = renderer
        .snapshot(&collapsed, 460, 286, 1.0, &Interaction::default())
        .unwrap();
    assert_eq!(
        snapshot.layout.at_path(&[1, 0]).unwrap().bounds,
        tile.bounds
    );
    assert_eq!(snapshot.pixel(91, 109), Some([38, 54, 83, 255]));
    input.reconcile(&collapsed, &snapshot.layout);
    input.pointer_move(&collapsed, &snapshot.layout, mapped);
    assert!(input.hovered.is_none());
}

#[test]
fn transformed_clip_pixels_and_input_match_between_backends()
-> Result<(), Box<dyn std::error::Error>> {
    let mut renderer = test_renderer()?;
    let mut aot = layout_ui::TransformDemo::new();
    let mut interpreted = interpret_example("examples/layout/layout.xr").create("TransformDemo")?;
    let mut clicks = 0;
    for (angle, zoom, dpi) in [(90.0, 1.0, 1), (37.0, 0.75, 2), (37.0, 0.0, 2)] {
        aot.set_angle(angle);
        aot.set_scale_factor(zoom);
        interpreted.set("angle", angle.into())?;
        interpreted.set("scale-factor", zoom.into())?;
        let aot_scene = aot.render_shared();
        let interpreter_scene = interpreted.render_shared();
        let input = Interaction::default();
        let compiled = renderer.snapshot(&aot_scene, 460 * dpi, 286 * dpi, dpi as f32, &input)?;
        let dynamic =
            renderer.snapshot(&interpreter_scene, 460 * dpi, 286 * dpi, dpi as f32, &input)?;
        assert_same_pixels(&compiled, &dynamic);

        let path = [1, 0, 0];
        let layout = compiled.layout.at_path(&path).ok_or("missing AOT button")?;
        let mirror = dynamic
            .layout
            .at_path(&path)
            .ok_or("missing interpreter button")?;
        assert_eq!(
            layout.visible_window_bounds(layout.bounds),
            mirror.visible_window_bounds(mirror.bounds)
        );
        assert_eq!(layout.visible, zoom > 0.0);
        let local = Point {
            x: layout.bounds.x + layout.bounds.width / 2.0,
            y: layout.bounds.y + layout.bounds.height / 2.0,
        };
        let window = layout.map_to_window(local);
        assert_eq!(window, mirror.map_to_window(local));
        if zoom == 0.0 {
            assert!(layout.map_from_window(window).is_none());
            assert!(mirror.map_from_window(window).is_none());
            continue;
        }
        for (component, scene, frame) in [
            (&mut aot as &mut dyn Component, &aot_scene, &compiled.layout),
            (
                &mut interpreted as &mut dyn Component,
                &interpreter_scene,
                &dynamic.layout,
            ),
        ] {
            let mut input = Interaction::default();
            input.pointer_move(scene, frame, window);
            input.pointer_press_in_scene(scene, frame);
            let target = input
                .pointer_release_target()
                .ok_or("transformed button missed input")?;
            assert_eq!(target.path, path);
            assert!(component.dispatch_at(scene, &target.path, "clicked"));
        }
        clicks += 1;
        assert_eq!(aot.get_clicks(), clicks);
        assert_eq!(
            interpreted.get("clicks")?,
            xrack_runtime::Value::Int(clicks)
        );
    }
    Ok(())
}

#[test]
fn preview_routes_swipe_and_two_finger_transforms_without_an_extra_click() {
    use layout_ui::{ScaleRotateDemo, SwipeGestureDemo};
    use xrack_renderer_wgpu::preview::{PointerContact, PreviewScene};
    use xrack_runtime::{Length, PointerEvent};

    let mut renderer = test_renderer().unwrap();
    let swipe = SwipeGestureDemo::new();
    let mut preview = PreviewScene::new(Box::new(swipe.as_weak().upgrade().unwrap()));
    preview.render_animated(&mut renderer).unwrap();
    let mouse = PointerContact {
        id: 1,
        primary: true,
        event: PointerEvent::default(),
    };
    let start = Point { x: 120.0, y: 105.0 };
    let end = Point { x: 180.0, ..start };
    assert!(preview.press_contact(mouse, start, false));
    assert!(preview.move_contact(mouse, end));
    preview.render_animated(&mut renderer).unwrap();
    assert!(swipe.get_swiping());
    assert!(preview.finish_contact(mouse, end, false, false));
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(swipe.get_shift(), Length(60.0));
    assert_eq!(swipe.get_swipes(), 1);
    assert!(!swipe.get_swiping());

    let mut pinch = ScaleRotateDemo::new();
    let mut preview = PreviewScene::new(Box::new(pinch.as_weak().upgrade().unwrap()));
    preview.render_animated(&mut renderer).unwrap();
    let first = PointerContact {
        event: PointerEvent {
            is_touch: true,
            ..Default::default()
        },
        ..mouse
    };
    let second = PointerContact {
        id: 2,
        primary: false,
        ..first
    };
    let a = Point { x: 56.0, y: 52.0 };
    let b = Point { x: 116.0, y: 52.0 };
    let c = Point { x: 56.0, y: 142.0 };
    preview.press_contact(first, a, false);
    assert!(preview.press_contact(second, b, false));
    assert_eq!(pinch.get_starts(), 1);
    assert!(preview.move_contact(second, c));
    assert_eq!(pinch.get_zoom(), 1.5);
    assert_eq!(pinch.get_angle(), 90.0);
    assert!(preview.finish_contact(second, c, false, false));
    assert!(preview.finish_contact(first, a, true, false));
    assert_eq!(pinch.get_ends(), 1);
    assert_eq!(pinch.get_taps(), 0);
    assert!(!pinch.get_recognizing());

    preview.press_contact(first, a, false);
    assert!(preview.press_contact(second, b, false));
    pinch.set_gestures_enabled(false);
    preview.render_animated(&mut renderer).unwrap();
    assert_eq!(pinch.get_cancellations(), 1);
    assert!(!pinch.get_recognizing());
}

#[test]
fn preview_composition_paints_without_writing_and_commits_once_to_the_original_editor() {
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::Component;

    let mut ui = BidiEditorDemo::new();
    ui.set_line("original".into());
    ui.set_document("other editor".into());
    let mut renderer = test_renderer().unwrap();
    let (_, layout) = renderer.prepare_scene(
        &ui,
        ui.render_shared(),
        Size::new(520.0, 300.0),
        &Interaction::default(),
    );
    let editor_point = |index| {
        let bounds = layout.at_path(&[0, index]).unwrap().bounds;
        Point {
            x: bounds.x + bounds.width * 0.5,
            y: bounds.y + bounds.height * 0.5,
        }
    };
    let mut preview = PreviewScene::new(Box::new(ui.as_weak().upgrade().unwrap()));
    preview.render_animated(&mut renderer).unwrap();
    preview.click(editor_point(1));
    preview.render_animated(&mut renderer).unwrap();
    preview.edit(EditAction::SelectAll);
    let selection = preview.render_animated(&mut renderer).unwrap().to_vec();
    let original_caret = preview.ime_area().unwrap();

    assert!(preview.begin_text_composition(&mut renderer, 1));
    assert!(preview.update_text_composition(1, "ni".into()));
    let preedit = preview.render_animated(&mut renderer).unwrap().to_vec();
    assert_ne!(selection, preedit);
    let composition_caret = preview.ime_area().unwrap();
    assert_eq!(original_caret.y, composition_caret.y);
    assert_ne!(original_caret.x, composition_caret.x);
    assert_eq!(ui.get_line(), "original");
    assert!(preview.update_text_composition(1, "你好".into()));
    assert!(preview.finish_text_composition(1, "你好"));
    assert!(!preview.finish_text_composition(1, "你好"));
    assert_eq!(ui.get_line(), "你好");
    preview.render_animated(&mut renderer).unwrap();
    preview.replay_edit(false);
    assert_eq!(ui.get_line(), "original");
    preview.render_animated(&mut renderer).unwrap();

    assert!(preview.begin_text_composition(&mut renderer, 2));
    assert!(preview.update_text_composition(2, "discard".into()));
    assert!(preview.cancel_text_composition(2));
    assert!(!preview.finish_text_composition(2, "discard"));
    assert_eq!(ui.get_line(), "original");

    assert!(preview.begin_text_composition(&mut renderer, 3));
    assert!(preview.update_text_composition(3, "stale".into()));
    preview.click(editor_point(3));
    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.ime_area().unwrap().y > original_caret.y);
    assert!(preview.begin_text_composition(&mut renderer, 4));
    assert!(!preview.update_text_composition(3, "stale".into()));
    assert!(!preview.finish_text_composition(3, "stale"));
    preview.edit(EditAction::SelectAll);
    assert!(!preview.finish_text_composition(4, "stale"));
    assert!(preview.begin_text_composition(&mut renderer, 5));
    assert!(preview.finish_text_composition(5, "新内容"));
    assert_eq!(ui.get_line(), "original");
    assert_eq!(ui.get_document(), "新内容");

    preview.render_animated(&mut renderer).unwrap();
    assert!(preview.begin_text_composition(&mut renderer, 6));
    assert!(preview.update_text_composition(6, "stale".into()));
    ui.set_document("updated by the component".into());
    preview.render_animated(&mut renderer).unwrap();
    assert!(!preview.finish_text_composition(6, "stale"));
    assert_eq!(ui.get_document(), "updated by the component");
}

#[test]
fn inherited_rtl_mirrors_slider_fill_and_preserves_interval_fill() {
    let (mut renderer, mut preview_renderer) = parity_renderers();
    let mut native = controls_ui::DirectionalSlidersDemo::new();
    let source = include_str!("../../../../examples/controls/controls.xr");
    let compiled =
        xrack_compiler::prepare_preview(source, "controls.xr", Default::default()).unwrap();
    let interpreter = xrack_interpreter::Program::from_module(&compiled.module)
        .unwrap()
        .create("DirectionalSlidersDemo")
        .unwrap();
    let input = Interaction::default();
    let fill = Some([0x53, 0x6d, 0xfe, 0xff]);
    let rail = Some([0x35, 0x41, 0x5b, 0xff]);

    for rtl in [true, false] {
        native.set_rtl(rtl);
        interpreter.set("rtl", rtl.into()).unwrap();
        let native = renderer
            .snapshot(&native.render(), 400, 260, 1.0, &input)
            .unwrap();
        let interpreter = preview_renderer
            .snapshot(&interpreter.render(), 400, 260, 1.0, &input)
            .unwrap();
        assert_same_pixels(&interpreter, &native);
        let sample = |path: &[usize], fraction: f64| {
            let bounds = native.layout.at_path(path).unwrap().bounds;
            let physical = SliderGeometry::new(bounds, Orientation::Horizontal);
            let point = physical.position(fraction);
            native.pixel(point.x as u32, point.y as u32)
        };
        assert_eq!(sample(&[1, 0], 0.08), if rtl { rail } else { fill });
        assert_eq!(sample(&[1, 0], 0.92), if rtl { fill } else { rail });
        assert_eq!(sample(&[1, 1], 0.5), fill);
        assert_eq!(sample(&[1, 1], 0.08), rail);
        assert_eq!(sample(&[1, 1], 0.92), rail);
    }
}

#[test]
fn rtl_feedback_mirrors_default_and_custom_indicators_in_both_backends() {
    use xrack_layout::{PageIndicatorGeometry, ToggleGeometry};

    let (mut renderer, mut preview_renderer) = parity_renderers();
    let mut native = controls_ui::DirectionalFeedbackDemo::new();
    let source = include_str!("../../../../examples/controls/controls.xr");
    let compiled =
        xrack_compiler::prepare_preview(source, "controls.xr", Default::default()).unwrap();
    let interpreter = xrack_interpreter::Program::from_module(&compiled.module)
        .unwrap()
        .create("DirectionalFeedbackDemo")
        .unwrap();
    let input = Interaction::default();

    let mut knobs = Vec::new();
    for rtl in [true, false] {
        native.set_rtl(rtl);
        interpreter.set("rtl", rtl.into()).unwrap();
        let scene = native.render();
        let native = renderer.snapshot(&scene, 464, 310, 1.0, &input).unwrap();
        let interpreted = preview_renderer
            .snapshot(&interpreter.render(), 464, 310, 1.0, &input)
            .unwrap();
        assert_same_pixels(&interpreted, &native);
        let sample = |x: f32, y: f32| native.pixel(x as u32, y as u32);
        let toggle = |path: &[usize]| {
            let item = native.layout.at_path(path).unwrap();
            ToggleGeometry::new(
                scene.at_path(path).unwrap(),
                item.bounds,
                item.layout_direction,
            )
        };

        let check = toggle(&[1, 0]);
        assert_eq!(check.indicator.x > check.label.x, rtl);
        assert_eq!(
            sample(check.indicator.x + 9.0, check.indicator.y + 9.0),
            Some([0x38, 0x47, 0x61, 0xff])
        );

        let wifi = toggle(&[1, 1]);
        let bounds = wifi.indicator;
        assert_eq!(bounds.x > wifi.label.x, rtl);
        let (left, right) = (
            sample(bounds.x + 9.0, bounds.y + 9.0),
            sample(bounds.x + bounds.width - 9.0, bounds.y + 9.0),
        );
        assert_ne!(left, right);
        knobs.push((left, right));

        let share = toggle(&[1, 2]);
        let part = native.layout.at_path(&[1, 2, 0]).unwrap().bounds;
        assert_eq!(part, share.indicator);
        assert_eq!(share.label.x > part.x, rtl);
        assert_eq!(
            sample(part.x + 13.0, part.y + 10.0),
            Some([0x78, 0x50, 0x75, 0xff])
        );

        let path = [1, 4];
        let indicator = native.layout.at_path(&path).unwrap();
        let markers: Vec<_> = PageIndicatorGeometry::with_layout_direction(
            scene.at_path(&path).unwrap(),
            indicator.bounds,
            indicator.layout_direction,
        )
        .unwrap()
        .markers()
        .collect();
        assert_eq!(markers[0].center.x > markers[3].center.x, rtl);
        assert_eq!(
            sample(markers[0].center.x, markers[0].center.y),
            Some([0xf6, 0xad, 0x55, 0xff])
        );

        let meter = native.layout.at_path(&[1, 5]).unwrap().bounds;
        let foreground = Some([0x67, 0xd4, 0xcf, 0xff]);
        let track = Some([0x35, 0x41, 0x5b, 0xff]);
        assert_eq!(
            sample(meter.x + meter.width * 0.12, meter.y + 6.0),
            if rtl { track } else { foreground },
        );
        assert_eq!(
            sample(meter.x + meter.width * 0.88, meter.y + 6.0),
            if rtl { foreground } else { track },
        );
    }
    assert_eq!(knobs[0], (knobs[1].1, knobs[1].0));
}

#[test]
fn rtl_custom_split_handles_keep_their_scene_index_and_theme() {
    let mut renderer = test_renderer().unwrap();
    let mut native = split_ui::CustomSplitDemo::new();
    native.set_rtl(true);
    let interpreter = interpret_example("examples/split/split.xr")
        .create("CustomSplitDemo")
        .unwrap();
    interpreter.set("rtl", true.into()).unwrap();
    let input = Interaction::default();
    let frames = [
        renderer
            .snapshot(&native.render(), 640, 240, 1.0, &input)
            .unwrap(),
        renderer
            .snapshot(&interpreter.render(), 640, 240, 1.0, &input)
            .unwrap(),
    ];
    assert_same_pixels(&frames[0], &frames[1]);
    let split = frames[0]
        .layout
        .child_at(0)
        .unwrap()
        .split
        .as_ref()
        .unwrap();
    let first = split.handles[0].bounds;
    let second = split.handles[1].bounds;
    assert!(first.x > second.x);
    let pixel = |bounds: xrack_layout::Rect| {
        frames[0].pixel((bounds.x + 2.0) as u32, (bounds.y + 12.0) as u32)
    };
    assert_eq!(pixel(first), Some([0x69, 0x4b, 0x8e, 0xff]));
    assert_eq!(pixel(second), Some([0x48, 0x5e, 0x7e, 0xff]));
}

#[test]
fn long_scroll_viewports_preserve_shadows_and_returning_layers()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::Cell, rc::Rc};
    use xrack_runtime::{Color, Length, Node, Orientation, ScrollBarPolicy, ViewportHandle};

    let gpu = test_device()?;
    for kind in ["ScrollView", "Flickable"] {
        let mut full = Renderer::with_device(gpu.clone())?;
        let mut reference = Renderer::with_device(gpu.clone())?;
        full.set_cached_layer_compositing_enabled(false);
        reference.set_cached_layer_compositing_enabled(false);

        let mut view = Node::new(kind, None);
        view.write_input("width", Length(120.0));
        view.write_input("height", Length(96.0));
        view.write_input("content-height", Length(1024.0));
        for name in ["horizontal-scroll-bar-policy", "vertical-scroll-bar-policy"] {
            view.write_input(name, ScrollBarPolicy::AlwaysOff);
        }
        let position = Rc::new(Cell::new(0.0));
        let current = position.clone();
        let handle = ViewportHandle::default();
        handle.bind_offset(
            Orientation::Vertical,
            move || Length(-current.get()),
            |_| {},
        );
        view.set_viewport_handle(&handle);
        for index in 0..64 {
            let mut card = Node::new("Rectangle", None);
            card.write_input("width", Length(92.0));
            card.write_input("height", Length(14.0));
            card.write_input("background", Color(0x224060ff + (index << 16)));
            let mut group = if index == 31 {
                card.write_input("drop-shadow-color", Color(0x102030bb));
                card.write_input("drop-shadow-offset-y", Length(12.0));
                card.write_input("drop-shadow-blur", Length(6.0));
                card
            } else {
                let mut group = Node::new("VerticalLayout", None);
                group.write_input("width", Length(92.0));
                group.write_input("height", Length(14.0));
                if index == 5 {
                    group.write_input("cache-rendering-hint", true);
                }
                group.push_child(card);
                group
            };
            group.write_input("y", Length(f64::from(index) * 16.0));
            view.push_child(group);
        }
        let mut short = view.clone();
        short.set_children(
            view.children
                .iter()
                .enumerate()
                .filter(|(index, _)| *index < 12 || (31..44).contains(index))
                .map(|(_, child)| child.clone())
                .collect(),
        );
        let mut scene = Node::new("Window", None);
        scene.push_child(view);
        let mut control = Node::new("Window", None);
        control.push_child(short);
        let input = Interaction::default();
        for offset in [0.0, 512.0, 0.0] {
            position.set(offset);
            let actual = full.snapshot(&scene, 120, 96, 1.0, &input)?;
            let expected = reference.snapshot(&control, 120, 96, 1.0, &input)?;
            assert_eq!(
                actual.layout.children[0]
                    .scroll_on(Orientation::Vertical)
                    .unwrap()
                    .offset,
                offset as f32
            );
            if offset > 0.0 {
                assert_ne!(actual.pixel(94, 3), actual.pixel(111, 3));
            }
            gpu_readback::assert_frame(&actual, &expected, format_args!("{kind} at {offset}"));
        }
    }
    Ok(())
}
