use crate::*;

#[test]
fn wheel_zoom_keeps_the_pointer_anchor_and_paints_the_scaled_canvas() {
    use layout_ui::WheelDemo;
    use xrack_runtime::{Component, EventResult, KeyModifiers, Length, WheelEvent};
    let mut renderer = test_renderer().unwrap();
    let mut ui = WheelDemo::new();
    let mut input = Interaction::default();
    let size = Size::new(460.0, 300.0);
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), size, &input);
    let canvas = layout.at_path(&[1, 0, 0]).unwrap().bounds;
    let before = renderer.snapshot(&scene, 460, 300, 1.0, &input).unwrap();
    input.pointer_move(
        &scene,
        &layout,
        Point {
            x: canvas.x + 80.0,
            y: canvas.y + 60.0,
        },
    );
    let route = input
        .wheel_route(
            &scene,
            &layout,
            WheelEvent {
                delta_y: Length(-120.0),
                modifiers: KeyModifiers {
                    control: true,
                    ..KeyModifiers::default()
                },
                ..WheelEvent::default()
            },
        )
        .unwrap();
    assert_eq!(route.dispatch(&mut ui, &scene), EventResult::Accept);
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), size, &input);
    let after = renderer.snapshot(&scene, 460, 300, 1.0, &input).unwrap();
    let (x, y) = ((canvas.x + 31.0) as u32, (canvas.y + 47.0) as u32);
    assert_eq!(before.pixel(x, y), Some([0x25, 0x37, 0x4c, 255]));
    assert_eq!(after.pixel(x, y), Some([0x49, 0x69, 0xdf, 255]));
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        after
            .save_png(std::path::Path::new(&path).join("wheel-zoom.png"))
            .unwrap();
    }
}

#[test]
fn deal_sequence_matches_pixels_while_dealing_and_flipping() {
    use xrack_runtime::Component;
    let mut renderer = test_renderer().unwrap();
    let mut live = interpret_example("examples/layout/deal.xr")
        .create("DealDemo")
        .unwrap();
    let mut aot = deal_ui::DealDemo::new();
    assert!(aot.dispatch("restart", "clicked"));
    assert!(live.dispatch("restart", "clicked"));
    let input = Interaction::default();
    let mut previous = 0.;
    let mut samples = Vec::new();
    for (time, status) in [
        (0.125, "Lifting"),
        (1.125, "Dealing"),
        (2.25, "Revealing"),
        (3., "Complete"),
    ] {
        let step = time - previous;
        previous = time;
        assert!(aot.invoke_advance(step));
        assert_eq!(
            live.invoke("advance", &[step.into()]).unwrap(),
            Some(true.into())
        );
        assert_eq!(aot.get_status(), status);
        let frame = renderer
            .snapshot(&aot.render_shared(), 768, 444, 1., &input)
            .unwrap();
        let other = renderer
            .snapshot(&live.try_render().unwrap(), 768, 444, 1., &input)
            .unwrap();
        assert!(
            frame.rgba == other.rgba,
            "AOT and interpreter differ at {time}s"
        );
        if let Ok(output) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
            frame
                .save_png(std::path::Path::new(&output).join(format!("deal-{status}.png")))
                .unwrap();
        }
        samples.push([frame.pixel(60, 235), frame.pixel(660, 235)]);
    }
    // Sample the left and right ends of the hand, away from text and borders.
    let [empty, _] = samples[0];
    let [back, pending] = samples[1];
    let [face, last] = samples[2];
    assert_eq!(pending, empty);
    assert_ne!(back, empty);
    assert_ne!(face, back);
    assert_eq!(last, back);
    assert_eq!(samples[3], [face, face]);
}

#[test]
fn color_picker_paints_channel_gradients_and_alpha_over_checkerboard() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = ColorDemo::new();
    ui.set_picker_open(true);
    let input = Interaction::default();
    let scene = ui.render_shared();
    let translucent = renderer.snapshot(&scene, 478, 384, 1.0, &input).unwrap();
    let swatch = |snapshot: &xrack_renderer_wgpu::Snapshot, column: f32| {
        let bounds = snapshot.layout.at_path(&[5, 0, 0, 0, 0]).unwrap().bounds;
        let x = bounds.x + bounds.width * (column + 0.5) / 8.0;
        let y = bounds.y + bounds.height * 0.25;
        snapshot.pixel(x as u32, y as u32).unwrap()
    };
    assert_ne!(swatch(&translucent, 0.0), swatch(&translucent, 1.0));
    let red = translucent.layout.at_path(&[5, 0, 0, 1, 1]).unwrap().bounds;
    let slider = SliderGeometry::new(red, Orientation::Horizontal);
    let red_at = |fraction| {
        let point = slider.position(fraction);
        translucent.pixel(point.x as u32, point.y as u32).unwrap()[0]
    };
    let (low, high) = (red_at(0.1), red_at(0.9));
    assert!(
        high.saturating_sub(low) > 100,
        "red gradient ranges from {low} to {high}"
    );

    assert!(ui.adjust_range_at(&scene, &[5, 0, 0, 4, 1], RangeAction::Maximum));
    let opaque = renderer
        .snapshot(&ui.render_shared(), 478, 384, 1.0, &input)
        .unwrap();
    assert_eq!(swatch(&opaque, 0.0), [64, 128, 192, 255]);
    assert_eq!(swatch(&opaque, 0.0), swatch(&opaque, 1.0));
    assert_eq!(ui.get_selected(), Color(0x4080c080));
}

#[test]
fn hsv_color_picker_paints_its_plane_and_synchronizes_hex() {
    use xrack_layout::ColorPlaneGeometry;

    let mut renderer = test_renderer().unwrap();
    let mut ui = ColorDemo::new();
    ui.set_plane_visible(true);
    ui.set_picker_open(true);
    ui.set_selected(Color(0xff000080));
    let input = Interaction::default();
    let plane = [5, 0, 0, 5, 0];
    let hue = [5, 0, 0, 5, 1];
    let hex = [5, 0, 0, 0, 1];
    let scene = ui.render_shared();
    let before = renderer.snapshot(&scene, 478, 540, 1.0, &input).unwrap();
    let geometry = ColorPlaneGeometry::new(before.layout.at_path(&plane).unwrap().bounds);
    let pixel = |snapshot: &xrack_renderer_wgpu::Snapshot, s, v| {
        let point = geometry.point(s, v);
        snapshot.pixel(point.x as u32, point.y as u32).unwrap()
    };
    let pale = pixel(&before, 0.08, 0.92);
    let red = pixel(&before, 0.92, 0.92);
    let dark = pixel(&before, 0.92, 0.08);
    assert!(pale[1] > 190 && pale[2] > 190, "{pale:?}");
    assert!(red[0] > 210 && red[1] < 45 && red[2] < 45, "{red:?}");
    assert!(dark[0] < 50 && dark[1] < 30 && dark[2] < 30, "{dark:?}");

    assert!(ui.adjust_range_at(&scene, &hue, RangeAction::SetFraction(1.0 / 3.0)));
    let draft = ui.render_shared();
    assert_eq!(draft.at_path(&hex).unwrap().text("text"), Some("#00FF0080"));
    let after = renderer.snapshot(&draft, 478, 540, 1.0, &input).unwrap();
    let green = pixel(&after, 0.92, 0.92);
    assert!(
        green[1] > 210 && green[0] < 45 && green[2] < 45,
        "{green:?}"
    );
    assert_eq!(ui.get_selected(), Color(0xff000080));
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        after
            .save_png(std::path::Path::new(&path).join("color-picker.png"))
            .unwrap();
    }
}

#[test]
fn path_view_draws_the_selected_record_on_the_curve_and_the_line() {
    use navigation_ui::PathViewDemo;

    let mut renderer = test_renderer().unwrap();
    let mut ui = PathViewDemo::new();
    let input = Interaction::default();
    let curved = renderer
        .snapshot(&ui.render_shared(), 640, 336, 1.0, &input)
        .unwrap();
    let wheel = curved
        .layout
        .at_path(&[0])
        .unwrap()
        .tumbler
        .as_ref()
        .unwrap();
    let hero = wheel.rows.iter().find(|row| row.index == 2).unwrap();
    let x = (hero.bounds.x + 9.0) as u32;
    let y = (hero.bounds.y + 12.0) as u32;
    assert_eq!(curved.pixel(x, y), Some([0x7d, 0x62, 0xba, 255]));

    ui.set_curved(false);
    let line = renderer
        .snapshot(&ui.render_shared(), 640, 336, 1.0, &input)
        .unwrap();
    let wheel = line.layout.at_path(&[0]).unwrap().tumbler.as_ref().unwrap();
    let hero = wheel.rows.iter().find(|row| row.index == 2).unwrap();
    assert_eq!(line.pixel(x, y), Some([0x11, 0x1c, 0x2a, 255]));
    assert_eq!(
        line.pixel(x, (hero.bounds.y + 12.0) as u32),
        Some([0x7d, 0x62, 0xba, 255])
    );
    assert_eq!(ui.get_selected(), 30);
    assert_eq!(ui.get_changes(), 0);
}

#[test]
fn password_rendering_and_hit_testing_use_the_same_grapheme_mask() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = PasswordDemo::new();
    let secret = "e\u{301}👩‍💻界";
    ui.set_secret(secret.into());
    let scene = ui.render_shared();
    let input = Interaction::default();
    let hidden = renderer.snapshot(&scene, 392, 254, 1.0, &input).unwrap();
    let path = [1];
    let node = scene.at_path(&path).unwrap();
    let area = hidden.layout.at_path(&path).unwrap().bounds;
    let x = area.x + 6.0 + renderer.text.advance("•", font_size(node));
    assert_eq!(
        renderer
            .text
            .single_line_hit(
                node,
                area,
                Point {
                    x,
                    y: area.y + 12.0
                },
                None
            )
            .offset,
        "e\u{301}".len()
    );
    ui.set_secret("abc".into());
    let same_mask = renderer
        .snapshot(&ui.render(), 392, 254, 1.0, &input)
        .unwrap();
    assert_same_pixels(&hidden, &same_mask);

    let composing = |renderer: &mut Renderer, value: &str, preedit: &str| {
        let mut input = Interaction::default();
        input.focus_next(&scene, &hidden.layout, false);
        let mut edit = TextEdit::at_end(value);
        edit.set_preedit(preedit.into(), Some((preedit.len(), preedit.len())));
        input.editor = Some(edit);
        renderer.snapshot(&scene, 392, 254, 1.0, &input).unwrap()
    };
    assert_eq!(
        composing(&mut renderer, secret, "か").rgba,
        composing(&mut renderer, secret, "🙂").rgba
    );

    ui.set_secret(secret.into());
    ui.set_mask_character("🔒".into());
    let custom = ui.render_shared();
    let custom_frame = renderer.snapshot(&custom, 392, 254, 1.0, &input).unwrap();
    let node = custom.at_path(&path).unwrap();
    assert_eq!(node.text("password-character"), Some("🔒"));
    let x = area.x + 6.0 + renderer.text.advance_node(node, "🔒");
    assert_eq!(
        renderer
            .text
            .single_line_hit(
                node,
                area,
                Point {
                    x,
                    y: area.y + 12.0
                },
                None
            )
            .offset,
        "e\u{301}".len()
    );
    let program = interpret_example("examples/form/form.xr");
    let interpreted = program.create("PasswordDemo").unwrap();
    interpreted.set("secret", secret.to_owned().into()).unwrap();
    interpreted
        .set("mask-character", "🔒".to_owned().into())
        .unwrap();
    let interpreted_frame = renderer
        .snapshot(&interpreted.render_shared(), 392, 254, 1.0, &input)
        .unwrap();
    assert_same_pixels(&custom_frame, &interpreted_frame);
    assert!((area.y as u32..(area.y + area.height) as u32).any(|y| {
        (area.x as u32..(area.x + area.width) as u32)
            .any(|x| custom_frame.pixel(x, y) != hidden.pixel(x, y))
    }));

    let mut keyboard = Interaction::default();
    keyboard.focus_next(&custom, &custom_frame.layout, false);
    keyboard.editor = Some(TextEdit::at_end(secret));
    assert!(renderer.text.move_editor_caret(
        &mut keyboard,
        &custom,
        &custom_frame.layout,
        TextAreaMotion::Left,
        true
    ));
    assert_eq!(
        keyboard.editor.as_ref().unwrap().selection(secret),
        secret.len() - "界".len()..secret.len()
    );
    assert!(renderer.text.move_editor_caret(
        &mut keyboard,
        &custom,
        &custom_frame.layout,
        TextAreaMotion::WordLeft,
        true
    ));
    assert_eq!(
        keyboard.editor.as_ref().unwrap().selection(secret),
        0..secret.len()
    );

    ui.set_reveal(true);
    let shown = renderer
        .snapshot(&ui.render(), 392, 254, 1.0, &input)
        .unwrap();
    assert!((area.y as u32..(area.y + area.height) as u32).any(|y| {
        (area.x as u32..(area.x + area.width) as u32)
            .any(|x| shown.pixel(x, y) != hidden.pixel(x, y))
    }));
}

#[test]
fn authored_selection_handles_paint_their_background_and_children() {
    use table_ui::SelectionHandlesDemo;
    use xrack_runtime::{ControlAction, TableSelectionAction};

    let mut renderer = test_renderer().unwrap();
    let mut ui = SelectionHandlesDemo::new();
    let mut input = Interaction::default();
    let viewport = Size::new(632.0, 310.0);
    let path = [1];
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let focus = input.accessibility_target(&scene, &layout, &path).unwrap();
    input.focus_target(&scene, &layout, focus);
    assert!(ui.control_at(
        &scene,
        &path,
        ControlAction::TableSelection(TableSelectionAction::DragRange {
            anchor: (0, 0),
            end: (1, 1),
            additive: false,
        }),
    ));
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let shot = renderer.snapshot(&scene, 632, 310, 1.0, &input).unwrap();
    let handles = input
        .table_selection_handle_parts(
            &path,
            scene.at_path(&path).unwrap(),
            layout.at_path(&path).unwrap(),
        )
        .collect::<Vec<_>>();
    assert_eq!(handles.len(), 2);
    for (index, bounds) in handles {
        let x = (bounds.x + bounds.width * 0.5) as u32;
        let y = (bounds.y + bounds.height * 0.5) as u32;
        let colors = [[241, 154, 55, 255], [61, 227, 200, 255]];
        let actual = shot.pixel(x, y).unwrap();
        assert!(
            actual
                .into_iter()
                .zip(colors[index])
                .all(|(a, b)| a.abs_diff(b) <= 2),
            "{actual:?}"
        );
    }
}

#[test]
fn retained_vector_paths_follow_paint_and_geometry_changes()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node, StaticVectorPath, VectorSegment};

    const COMMANDS: &str = "M2 2 H22 V22 H2 Z";
    static TRIANGLE: StaticVectorPath = StaticVectorPath {
        commands: COMMANDS,
        bounds: [2.0, 2.0, 20.0, 20.0],
        segments: &[
            VectorSegment::MoveTo([2.0, 2.0]),
            VectorSegment::LineTo([22.0, 2.0]),
            VectorSegment::LineTo([2.0, 22.0]),
            VectorSegment::Close,
        ],
    };
    let gpu = test_device()?;
    let mut renderer = Renderer::with_device(gpu.clone())?;
    let input = Interaction::default();
    let mut scene = Node::new("Window", None);
    let mut path = Node::new("Path", None);
    path.write_input("commands", COMMANDS.to_owned());
    path.write_input("width", Length(72.0));
    path.write_input("height", Length(72.0));
    path.write_input("fill", Color(0x526ff4ff));
    path.write_input("viewbox-width", 24.0_f64);
    path.write_input("viewbox-height", 24.0_f64);
    scene.push_child(path);

    let first = renderer.snapshot(&scene, 100, 90, 1.0, &input)?;
    assert_eq!(first.pixel(28, 28), Some([0x52, 0x6f, 0xf4, 0xff]));

    scene.children_mut()[0].write_input("fill", Color(0xf9775cff));
    let recolored = renderer.snapshot(&scene, 100, 90, 1.0, &input)?;
    assert_eq!(recolored.pixel(28, 28), Some([0xf9, 0x77, 0x5c, 0xff]));
    assert_eq!(recolored.layout.bounds, first.layout.bounds);

    scene.children_mut()[0].set_precompiled_path(&TRIANGLE);
    let replaced = renderer.snapshot(&scene, 100, 90, 1.0, &input)?;
    assert_eq!(replaced.pixel(16, 16), Some([0xf9, 0x77, 0x5c, 0xff]));
    assert_ne!(replaced.pixel(57, 57), recolored.pixel(57, 57));

    let path = &mut scene.children_mut()[0];
    path.write_input("x", Length(9.0));
    path.write_input("viewbox-width", 32.0_f64);
    path.write_input("stroke", Color(0x121728ff));
    path.write_input("stroke-width", Length(2.0));

    let warmed = renderer.snapshot(&scene, 200, 180, 2.0, &input)?;
    let mut fresh = Renderer::with_device(gpu)?;
    fresh.set_vector_path_cache_enabled(false);
    let expected = fresh.snapshot(&scene, 200, 180, 2.0, &input)?;
    assert_ne!(warmed.rgba, recolored.rgba);
    assert_same_pixels(&expected, &warmed);
    assert_same_pixels(
        &expected,
        &renderer.snapshot(&scene, 200, 180, 2.0, &input)?,
    );
    Ok(())
}

#[test]
fn coincident_vector_contours_keep_one_translucent_fringe() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_runtime::{Color, Length, Node};
    let mut renderer = test_renderer()?;
    let input = Interaction::default();
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0x000000ff));
    let mut path = Node::new("Path", None);
    path.write_input("width", Length(32.));
    path.write_input("height", Length(32.));
    path.write_input("viewbox-width", 32_f64);
    path.write_input("viewbox-height", 32_f64);
    scene.push_child(path);
    let draw = |r: &mut Renderer, scene: &mut Node, stroke: bool, copies: usize, even_odd: bool| {
        let node = &mut scene.children_mut()[0];
        node.write_input("commands", "M5.5 5.5 H26.5 V26.5 H5.5 Z ".repeat(copies));
        node.write_input("fill-even-odd", even_odd);
        node.write_input("fill", Color(if stroke { 0 } else { 0xff000080 }));
        node.write_input("stroke", Color(if stroke { 0xff000080 } else { 0 }));
        node.write_input("stroke-width", Length(if stroke { 2. } else { 0. }));
        r.snapshot(scene, 32, 32, 1., &input).unwrap()
    };
    for stroke in [false, true] {
        let two = draw(&mut renderer, &mut scene, stroke, 2, false);
        let seven = draw(&mut renderer, &mut scene, stroke, 7, false);
        let repeated = draw(&mut renderer, &mut scene, stroke, 7, false);
        assert_same_pixels(&two, &seven);
        assert_same_pixels(&seven, &repeated);
        let edge = if stroke { 4 } else { 5 };
        let red = two.pixel(edge, 14).unwrap()[0];
        assert!((63..=65).contains(&red), "stroke={stroke}, edge red={red}");
        assert_eq!(two.pixel(if stroke { 5 } else { 6 }, 14).unwrap()[0], 128);
    }
    let hole = draw(&mut renderer, &mut scene, false, 2, true);
    assert_eq!(hole.pixel(16, 16), Some([0, 0, 0, 255]));
    Ok(())
}

#[test]
fn vector_masks_match_translucent_paint_and_clipping() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Brush, Color, GradientStop, Length, Node};

    let gpu = test_device()?;
    let mut cached = Renderer::with_device(gpu.clone())?;
    let mut direct = Renderer::with_device(gpu)?;
    direct.set_vector_mask_cache_enabled(false);
    let input = Interaction::default();
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0x334f79ff));
    let mut parent = Node::new("Rectangle", None);
    parent.write_input("width", Length(87.0));
    parent.write_input("height", Length(38.0));
    parent.write_input("clip", true);
    let commands =
        "M3 8 C3 1 22 1 22 8 C24 10 17 16 21 22 C10 26 1 24 4 16 C7 13 3 13 3 8 Z ".repeat(5);
    for x in [4.0, 39.0, 71.0] {
        let mut node = Node::new("Path", None);
        node.write_input("commands", commands.clone());
        node.write_input("x", Length(x));
        node.write_input("y", Length(4.0));
        node.write_input("width", Length(32.0));
        node.write_input("height", Length(32.0));
        node.write_input("viewbox-width", 24.0_f64);
        node.write_input("viewbox-height", 24.0_f64);
        node.write_input("fill", Color(0xf0856599));
        node.write_input("stroke", Color(0x54deb97a));
        node.write_input("stroke-width", Length(1.5));
        parent.push_child(node);
    }
    scene.push_child(parent);

    let software = software_vulkan(&cached);
    let assert_close = |case: &str,
                        before: &xrack_renderer_wgpu::Snapshot,
                        after: &xrack_renderer_wgpu::Snapshot| {
        assert_eq!((before.width, before.height), (after.width, after.height));
        // Coverage mask, gradient sampling and final compositing.
        assert_composite_stages(software, &before.rgba, &after.rgba, 3, 3, case);
    };
    let rgba = cached.snapshot(&scene, 192, 92, 2.0, &input)?;
    cached.set_vector_mask_cache_enabled(false);
    cached.set_vector_mask_cache_enabled(true);
    let before = cached.vector_mask_stats();
    let target = cached.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("BGRA vector coverage"),
        size: wgpu::Extent3d {
            width: 192,
            height: 92,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    cached.draw_with_layout(&scene, &rgba.layout, &target, 2.0, &input)?;
    assert_eq!(cached.vector_mask_stats().rasterized - before.rasterized, 2);
    let mut bgra = gpu_readback::read_texture(&cached, &target)?;
    for pixel in bgra.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    assert_eq!(bgra, rgba.rgba, "BGRA and RGBA vector coverage");
    cached.set_vector_mask_cache_enabled(false);
    cached.set_vector_mask_cache_enabled(true);

    for scale in [1.0, 2.0] {
        let first = &mut scene.children_mut()[0].children_mut()[0];
        first.write_input("fill", Color(0xf0856599));
        first.write_input("stroke", Color(0x54deb97a));
        let size = (96.0 * scale) as u32;
        let height = (46.0 * scale) as u32;
        let stats = cached.vector_mask_stats();
        let expected = direct.snapshot(&scene, size, height, scale, &input)?;
        let actual = cached.snapshot(&scene, size, height, scale, &input)?;
        assert_close("clipped masks", &expected, &actual);
        assert_eq!(cached.vector_mask_stats().rasterized - stats.rasterized, 2);
        assert!(cached.vector_mask_stats().reused > stats.reused);

        let changed = &mut scene.children_mut()[0].children_mut()[0];
        changed.write_input("fill", Color(0xffe77b99));
        changed.write_input("stroke", Color(0x2815d57a));
        let stats = cached.vector_mask_stats();
        let expected = direct.snapshot(&scene, size, height, scale, &input)?;
        let recolored = cached.snapshot(&scene, size, height, scale, &input)?;
        assert_close("recolored masks", &expected, &recolored);
        assert_ne!(actual.rgba, recolored.rgba);
        assert_eq!(cached.vector_mask_stats().rasterized, stats.rasterized);
    }

    for node in scene.children_mut()[0].children_mut() {
        node.write_input("stroke", Color(0x2815d5cc));
    }
    let stats = cached.vector_mask_stats();
    let expected = direct.snapshot(&scene, 192, 92, 2.0, &input)?;
    let different_alpha = cached.snapshot(&scene, 192, 92, 2.0, &input)?;
    assert_close("updated source alpha", &expected, &different_alpha);
    assert_eq!(cached.vector_mask_stats().rasterized - stats.rasterized, 2);

    let parent = &mut scene.children_mut()[0];
    parent.write_input("opacity", 0.6_f64);
    let expected = direct.snapshot(&scene, 192, 92, 2.0, &input)?;
    let grouped = cached.snapshot(&scene, 192, 92, 2.0, &input)?;
    assert_close("group opacity", &expected, &grouped);
    assert_ne!(different_alpha.rgba, grouped.rgba);

    scene.children_mut()[0].write_input("border-radius", Length(12.0));
    let stats = cached.vector_mask_stats();
    let expected = direct.snapshot(&scene, 192, 92, 2.0, &input)?;
    let rounded = cached.snapshot(&scene, 192, 92, 2.0, &input)?;
    assert_same_pixels(&expected, &rounded);
    assert_eq!(cached.vector_mask_stats().direct - stats.direct, 3);

    let parent = &mut scene.children_mut()[0];
    parent.remove_input("opacity");
    parent.remove_input("border-radius");
    cached.snapshot(&scene, 192, 92, 2.0, &input)?;
    let parent = &mut scene.children_mut()[0];
    let original_fill = parent.children_mut()[0]
        .replace_input(
            "fill",
            Brush::Linear {
                angle_degrees: 45.0,
                stops: [
                    GradientStop {
                        color: Color(0x1742ee99),
                        offset: 0.0,
                    },
                    GradientStop {
                        color: Color(0xd438ae99),
                        offset: 0.38,
                    },
                    GradientStop {
                        color: Color(0xfad94499),
                        offset: 1.0,
                    },
                ]
                .into(),
            },
        )
        .ok_or("path should have a solid fill")?;
    let original_stroke = parent.children_mut()[1]
        .replace_input(
            "stroke",
            Brush::Radial {
                stops: [
                    GradientStop {
                        color: Color(0x4adcb3cc),
                        offset: 0.0,
                    },
                    GradientStop {
                        color: Color(0x282368cc),
                        offset: 1.0,
                    },
                ]
                .into(),
            },
        )
        .ok_or("path should have a solid stroke")?;

    let stats = cached.vector_mask_stats();
    let expected = direct.snapshot(&scene, 192, 92, 2.0, &input)?;
    let gradients = cached.snapshot(&scene, 192, 92, 2.0, &input)?;
    assert_close("linear fill and radial stroke", &expected, &gradients);
    assert_eq!(cached.vector_mask_stats().direct, stats.direct);
    assert_eq!(cached.vector_mask_stats().rasterized, stats.rasterized);
    assert!(cached.vector_mask_stats().reused > stats.reused);

    let parent = &mut scene.children_mut()[0];
    parent.children_mut()[0].write_input("fill", original_fill);
    parent.children_mut()[1].write_input("stroke", original_stroke);
    let fill = parent.children_mut()[0]
        .replace_input(
            "fill",
            Brush::Linear {
                angle_degrees: 45.0,
                stops: [
                    GradientStop {
                        color: Color(0x552ceaff),
                        offset: 0.0,
                    },
                    GradientStop {
                        color: Color(0xfa940a89),
                        offset: 1.0,
                    },
                ]
                .into(),
            },
        )
        .ok_or("path should have a solid fill")?;
    let stats = cached.vector_mask_stats();
    let expected = direct.snapshot(&scene, 192, 92, 2.0, &input)?;
    let gradient = cached.snapshot(&scene, 192, 92, 2.0, &input)?;
    assert_close("varying-alpha gradient fallback", &expected, &gradient);
    assert_eq!(cached.vector_mask_stats().direct - stats.direct, 1);
    scene.children_mut()[0].children_mut()[0].write_input("fill", fill);

    scene.children_mut()[0].children_mut()[0].write_input("x", Length(4.25));
    scene.children_mut()[0].children_mut()[1].write_input("transform-rotation", 12.0_f64);
    let stats = cached.vector_mask_stats();
    let expected = direct.snapshot(&scene, 192, 92, 2.0, &input)?;
    let adjusted = cached.snapshot(&scene, 192, 92, 2.0, &input)?;
    assert_close("fractional origin and rotation", &expected, &adjusted);
    assert_eq!(cached.vector_mask_stats().direct - stats.direct, 2);

    scene.children_mut()[0].write_input("width", Length(87.25));
    let stats = cached.vector_mask_stats();
    let expected = direct.snapshot(&scene, 192, 92, 2.0, &input)?;
    let fractional_clip = cached.snapshot(&scene, 192, 92, 2.0, &input)?;
    assert_same_pixels(&expected, &fractional_clip);
    assert_eq!(cached.vector_mask_stats().direct - stats.direct, 3);
    Ok(())
}

#[test]
fn changing_vector_contours_only_cache_masks_when_they_settle()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node};

    let gpu = test_device()?;
    let mut cached = Renderer::with_device(gpu.clone())?;
    let mut direct = Renderer::with_device(gpu)?;
    direct.set_vector_mask_cache_enabled(false);
    let input = Interaction::default();
    let mut scene = Node::new("Window", None);
    for index in 0..16 {
        let mut icon = Node::new("Path", None);
        icon.write_input("x", Length(index as f64 * 16.0));
        icon.write_input("width", Length(16.0));
        icon.write_input("height", Length(16.0));
        icon.write_input("viewbox-width", 24.0_f64);
        icon.write_input("viewbox-height", 24.0_f64);
        icon.write_input("fill", Color(0x5450c3ff));
        scene.push_child(icon);
    }
    for frame in 0..3 {
        for (index, icon) in scene.children_mut().iter_mut().enumerate() {
            let control = 4.0 + (index / 2) as f64 + frame as f64 / 4.0;
            let commands = format!(
                "M3 8 C{control} 1 22 1 22 8 C24 10 17 16 21 22 C10 26 1 24 4 16 C7 13 3 13 3 8 Z "
            )
            .repeat(5);
            icon.write_input("commands", commands);
        }
        let before = cached.vector_mask_stats();
        let output = cached.snapshot(&scene, 256, 16, 1.0, &input)?;
        let captures = cached.vector_mask_stats().rasterized - before.rasterized;
        if frame == 0 {
            assert_eq!(captures, 4);
        } else {
            assert_eq!(captures, 0);
            let reference = direct.snapshot(&scene, 256, 16, 1.0, &input)?;
            assert_same_pixels(&output, &reference);
        }
    }
    let before = cached.vector_mask_stats().rasterized;
    cached.snapshot(&scene, 256, 16, 1.0, &input)?;
    assert!(cached.vector_mask_stats().rasterized > before);
    Ok(())
}

#[test]
#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn instanced_rounded_fills_keep_overlapping_colors_in_paint_order()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node};

    let gpu = test_device()?;
    let input = Interaction::default();
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0x3145_67ff));
    for index in 0..160 {
        let mut rect = Node::new("Rectangle", None);
        let x = 6.0 + (index % 16) as f64 * 38.0 + ((index * 137 + 1) % 997) as f64 / 997.0;
        let y = 8.0 + (index / 16) as f64 * 28.0 + ((index * 263 + 17) % 983) as f64 / 983.0;
        for (name, value) in [
            ("x", x),
            ("y", y),
            ("width", 49.375),
            ("height", 30.25),
            ("border-top-left-radius", 2.125),
            ("border-top-right-radius", 5.0),
            ("border-bottom-right-radius", 3.125),
            ("border-bottom-left-radius", 1.5),
        ] {
            rect.write_input(name, Length(value));
        }
        let colors = [0x287e_80ba, 0x8de5_cda8, 0xfa45_75ff, 0x3476_ee69];
        rect.write_input("background", Color(colors[index % colors.len()]));
        scene.push_child(rect);
    }

    for with_opacity in [false, true] {
        if with_opacity {
            let opacities = [0.63, 1.0, 0.46, 0.77];
            for (index, rect) in scene.children_mut().iter_mut().enumerate() {
                rect.write_input("opacity", opacities[index % opacities.len()]);
            }
        }
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let mut renderer = Renderer::with_device(gpu.clone())?;
            let mut painter = Renderer::with_device(gpu.clone())?;
            painter.set_rectangle_optimization_enabled(false);
            let [width, height] = [647, 313].map(|pixels| (pixels as f32 * scale) as u32);
            let mut output = None;
            let profile = xrack_runtime::update_profile::measure(|| {
                output = Some(renderer.snapshot(&scene, width, height, scale, &input));
            })
            .ok_or("missing profile of instanced fills")?;
            let output = output.ok_or("missing instance frame")??;
            assert_batched_fills(&profile, scene.children.len());
            let expected = painter.snapshot(&scene, width, height, scale, &input)?;
            assert_eq!(output.layout, expected.layout);
            assert_composite(
                software_vulkan(&renderer),
                &output.rgba,
                &expected.rgba,
                1,
                format_args!("instanced fill scale={scale}, opacity={with_opacity}"),
            );
        }
    }
    Ok(())
}

#[test]
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn subpixel_glyph_edges_survive_mask_atlas_warmup() {
    use xrack_runtime::{Color, Length, Node};

    let mut renderer = test_renderer().unwrap();
    let mut scene = Node::new("Window", None);
    for (column, text) in ["Perspective", "Orthographic", "Off-axis frustum"]
        .into_iter()
        .enumerate()
    {
        let mut label = Node::new("Text", None);
        for (name, value) in [
            ("x", column as f64 * 128.0),
            ("width", 120.0),
            ("height", 22.0),
        ] {
            label.write_input(name, Length(value));
        }
        label.write_input("text", text.to_owned());
        label.write_input("color", Color(0xecf5ffff));
        scene.push_child(label);
    }
    let input = Interaction::default();
    let cold = renderer.snapshot(&scene, 380, 24, 1.0, &input).unwrap();
    let warm = renderer.snapshot(&scene, 380, 24, 1.0, &input).unwrap();
    renderer.set_display_batching_enabled(false);
    let direct = renderer.snapshot(&scene, 380, 24, 1.0, &input).unwrap();
    assert_same_pixels(&cold, &direct);
    assert_same_pixels(&warm, &direct);
}

#[test]
#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn groups_with_changing_pixel_phases_share_a_capture_and_retain_after_settling()
-> Result<(), Box<dyn std::error::Error>> {
    check_moving_group_captures(false)
}

#[test]
#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn matching_groups_reuse_tiles_across_pixel_phase_changes() -> Result<(), Box<dyn std::error::Error>>
{
    check_moving_group_captures(true)
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn check_moving_group_captures(same_content: bool) -> Result<(), Box<dyn std::error::Error>> {
    use rectangle_animation_ui::LayerMotion;
    use xrack_runtime::{Component, Length, Node};

    let gpu = test_device()?;
    let mut compiled_renderer = Renderer::with_device(gpu.clone())?;
    let mut interpreted_renderer = Renderer::with_device(gpu.clone())?;
    let mut direct = Renderer::with_device(gpu)?;
    direct.set_opacity_atlas_enabled(false);
    let input = Interaction::default();
    let mut compiled = LayerMotion::new();
    let program = interpret_example("tests/rendering/gpu/rectangle_animation.xr");
    let interpreter = program.create("LayerMotion")?;

    let pair = |mut scene: Node| {
        let mut card = scene.children[0].clone();
        let x = f64::from(card.length("x").unwrap());
        card.write_input("x", Length(x + 22.0));
        card.write_input("y", Length(25.0));
        card.write_input("opacity", 0.72_f64);
        // Placement and opacity preserve the compiled paint order. Change
        // actual paint content when the test needs two independent captures.
        if !same_content {
            card.write_input("background", xrack_runtime::Color(0x375378ff));
        }
        assert_eq!(
            scene.children[0]
                .same_paint_inputs(&card, xrack_runtime::PaintComparison::CompositedLayer),
            same_content,
        );
        scene.push_child(card);
        scene
    };

    for (frame, x) in [8.0, 8.25, 8.375, 8.0625, 8.4375, 8.4375, 8.9375]
        .into_iter()
        .enumerate()
    {
        let offset = Length(x);
        compiled.set_offset(offset);
        interpreter.set("offset", offset.into())?;
        let scene = pair(compiled.render());
        let interpreted_scene = pair(interpreter.render());
        let before_layers = compiled_renderer.opacity_layer_stats();
        let before_atlas = compiled_renderer.opacity_atlas_stats();
        let actual = compiled_renderer.snapshot(&scene, 192, 144, 2.0, &input)?;
        let native = interpreted_renderer.snapshot(&interpreted_scene, 192, 144, 2.0, &input)?;
        assert_same_pixels(&actual, &native);
        let after_layers = compiled_renderer.opacity_layer_stats();
        let after_atlas = compiled_renderer.opacity_atlas_stats();
        let captures = after_layers.rasterized - before_layers.rasterized;
        let reused = after_layers.reused - before_layers.reused;
        let groups = after_atlas.groups - before_atlas.groups;
        let submissions = after_atlas.submissions - before_atlas.submissions;
        let retained = after_atlas.retained_hits - before_atlas.retained_hits;
        match (same_content, frame) {
            (false, 2..=4) => assert_eq!((captures, groups, submissions), (0, 2, 1)),
            (false, 5) => assert_eq!(captures, 2),
            (true, 0) => assert_eq!((captures, reused), (1, 1)),
            (true, 2) => {
                assert_eq!((captures, groups, submissions), (0, 2, 1));
                assert_eq!(after_atlas.reused_tiles - before_atlas.reused_tiles, 1);
            }
            (true, 3) => assert_eq!((captures, groups, retained, submissions), (0, 1, 1, 1)),
            (true, 5) | (_, 6) => assert_eq!((captures, reused), (0, 2)),
            _ => {}
        }
        let expected = direct.snapshot(&scene, 192, 144, 2.0, &input)?;
        assert_eq!(actual.layout, expected.layout);
        for (i, (a, b)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            assert!(
                a.abs_diff(*b) <= 1,
                "offset {x}, pixel ({}, {}), channel {}: {a} vs {b}",
                i / 4 % 192,
                i / 4 / 192,
                i % 4,
            );
        }
    }
    Ok(())
}

#[test]
fn translated_rounded_viewport_reuses_mask_and_subtree_rasters()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node, update_profile};

    const CARDS: usize = 12;
    let gpu = test_device()?;
    let mut retained = Renderer::with_device(gpu.clone())?;
    let mut direct = Renderer::with_device(gpu.clone())?;
    direct.set_cached_layer_compositing_enabled(false);
    direct.set_layer_budget(0);

    let rectangle = |[x, y, width, height]: [f64; 4]| {
        let mut node = Node::new("Rectangle", None);
        for (name, value) in [("x", x), ("y", y), ("width", width), ("height", height)] {
            node.write_input(name, Length(value));
        }
        node
    };
    let mut outer = rectangle([8.0, 6.0, 104.0, 68.0]);
    outer.write_input("clip", true);
    outer.write_input("border-radius", Length(24.0));
    let mut inner = rectangle([4.0, 3.0, 96.0, 62.0]);
    inner.write_input("clip", true);
    inner.write_input("border-radius", Length(18.0));
    for index in 0..CARDS {
        let mut card = rectangle([(index % 4 * 23) as f64, (index / 4 * 22) as f64, 21.0, 17.0]);
        card.write_input("background", Color(0x355582ff));
        card.write_input("opacity", 0.55_f64);
        card.write_input("cache-rendering-hint", true);
        let mut swatch = rectangle([4.0, 4.0, 13.0, 8.0]);
        let tint = [0xefa65eff, 0x7fd5a4ff][index % 2];
        swatch.write_input("background", Color(tint));
        card.push_child(swatch);
        inner.push_child(card);
    }
    outer.push_child(inner);
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0xf0eae3ff));
    scene.push_child(outer);
    let input = Interaction::default();
    for _ in 0..3 {
        retained.snapshot(&scene, 240, 180, 2.0, &input)?;
    }

    let mut previous = None;
    for (x, y, inner_x) in [
        (8.5, 6.5, 4.0),
        (11.0, 8.0, 4.0),
        (13.0, 9.0, 4.0),
        (8.0, 6.0, 4.0),
        (13.0, 9.0, 4.5),
        (10.5, 7.5, 4.5),
    ] {
        let outer = &mut scene.children_mut()[0];
        outer.write_input("x", Length(x));
        outer.write_input("y", Length(y));
        outer.children_mut()[0].write_input("x", Length(inner_x));
        let before = retained.opacity_layer_stats();
        let mut actual = None;
        let sample = update_profile::measure(|| {
            actual = Some(retained.snapshot(&scene, 240, 180, 2.0, &input));
        })
        .ok_or("missing viewport profile")?;
        let actual = actual.ok_or("missing viewport frame")??;
        let after = retained.opacity_layer_stats();
        assert_eq!(after.rasterized, before.rasterized);
        assert_eq!(after.reused - before.reused, CARDS as u64);
        assert_eq!(sample.geometry_upload_bytes, 0);
        let expected = direct.snapshot(&scene, 240, 180, 2.0, &input)?;
        assert_eq!(actual.layout, expected.layout);
        for (index, (actual, expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            assert!(
                actual.abs_diff(*expected) <= 1,
                "position={x},{y} inner={inner_x} byte={index}: {actual} vs {expected}"
            );
        }
        if let Some(last) = previous.replace(actual.rgba) {
            assert_ne!(previous.as_ref(), Some(&last));
        }
    }
    // Fractional clips over explicitly resampled layers use the canvas's
    // sampling rules. Give both renderers the same retained-layer history.
    let mut fractional = scene.clone();
    let mut with_hint = Renderer::with_device(gpu.clone())?;
    let mut canvas_hint = Renderer::with_device(gpu.clone())?;
    canvas_hint.set_cached_layer_compositing_enabled(false);
    for inner_x in [4.5, 4.5, 4.25, 4.25] {
        fractional.children_mut()[0].children_mut()[0].write_input("x", Length(inner_x));
        let actual = with_hint.snapshot(&fractional, 240, 180, 2.0, &input)?;
        let expected = canvas_hint.snapshot(&fractional, 240, 180, 2.0, &input)?;
        if inner_x == 4.25 {
            assert_same_pixels(&actual, &expected);
        }
    }
    // Two viewports with distinct card textures share a batch and use
    // different clip sample origins.
    let mut adjacent = scene.children[0].clone();
    adjacent.write_input("x", Length(128.5));
    scene.push_child(adjacent);
    for _ in 0..3 {
        retained.snapshot(&scene, 480, 180, 2.0, &input)?;
    }
    let mut actual = None;
    let sample = update_profile::measure(|| {
        actual = Some(retained.snapshot(&scene, 480, 180, 2.0, &input));
    })
    .ok_or("missing shared-mask profile")?;
    let actual = actual.ok_or("missing shared-mask frame")??;
    assert_eq!(sample.quad_batches, 1, "adjacent masks should batch");
    assert_eq!(sample.vertex_bytes, 0, "the warmed batch should be reused");
    let expected = direct.snapshot(&scene, 480, 180, 2.0, &input)?;
    for (index, (actual, expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
        assert!(
            actual.abs_diff(*expected) <= 1,
            "shared-mask byte={index}: {actual} vs {expected}"
        );
    }

    // Paint both viewports to exercise the sliced background through an
    // ancestor clip. Tint changes preserve the geometry in the atlas.
    let mut painted = Renderer::with_device(gpu)?;
    scene.truncate_children(1);
    scene.children_mut()[0].children_mut()[0].write_input("background", Color(0x4f6b8bff));
    for frame in 0..17 {
        let panel = &mut scene.children_mut()[0];
        let x = 8.0 + f64::from(frame) * 0.5;
        let color = if frame < 6 { 0x17515fff } else { 0x593e77ff };
        panel.write_input("x", Length(if frame == 13 { x + 0.125 } else { x }));
        panel.write_input("width", Length(if frame < 9 { 104.0 } else { 108.0 }));
        if frame == 9 {
            panel.write_input("border-top-left-radius", Length(31.5));
        }
        panel.write_input("background", Color(color));
        let before = painted.opacity_layer_stats();
        let mut actual = None;
        let sample = update_profile::measure(|| {
            actual = Some(painted.snapshot(&scene, 264, 180, 2.0, &input));
        })
        .ok_or("missing painted viewport profile")?;
        let actual = actual.ok_or("missing painted viewport frame")??;
        if frame > 0 {
            let after = painted.opacity_layer_stats();
            assert_eq!(after.rasterized, before.rasterized, "frame={frame}");
            assert_eq!(after.reused - before.reused, CARDS as u64, "frame={frame}");
        }
        if frame == 6 {
            assert_eq!(sample.geometry_upload_bytes, 0, "tint-only update");
        }
        let expected = direct.snapshot(&scene, 264, 180, 2.0, &input)?;
        assert_eq!(actual.layout, expected.layout);
        for (index, (actual, expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            // Check the panel's exposed bottom edge at the fractional phase.
            // Sampled child tiles have their own filtering on this frame.
            if frame == 13 && index / (264 * 4) < 146 {
                continue;
            }
            assert!(
                actual.abs_diff(*expected) <= 1,
                "painted viewport frame={frame} byte={index}: {actual} vs {expected}"
            );
        }
    }

    // Keep all edges on whole device pixels at both additional scales.
    let panel = &mut scene.children_mut()[0];
    panel.write_input("y", Length(8.0));
    let inner = &mut panel.children_mut()[0];
    inner.write_input("x", Length(4.0));
    inner.write_input("y", Length(4.0));
    inner.write_input("height", Length(64.0));
    for (index, card) in inner.children_mut().iter_mut().enumerate() {
        card.write_input("x", Length((index % 4 * 24) as f64));
        card.write_input("y", Length((index / 4 * 20) as f64));
        card.write_input("width", Length(20.0));
        card.write_input("height", Length(16.0));
    }
    // Put solid rectangles on both sides of the retained viewports in paint
    // order and make the scene span several compositor reorder windows.
    let tile = |index: usize| {
        let x = (index % 24 * 4 + 8) as f64;
        let y = (index / 24 * 8 + 4) as f64;
        let mut tile = rectangle([x, y, 4.0, 4.0]);
        let color = [0x1d5c8280, 0xb04744ff][index % 2];
        tile.write_input("background", Color(color));
        tile
    };
    let mut children = scene.take_children().unwrap();
    children.splice(..0, (0..72).map(tile));
    scene.set_children(children);
    scene.extend_children((72..144).map(tile));
    for scale in [1.0, 1.25] {
        let [width, height] = [132.0, 92.0].map(|extent| (extent * scale) as u32);
        for _ in 0..3 {
            painted.snapshot(&scene, width, height, scale, &input)?;
        }
        for changed in [false, true] {
            if changed {
                let tile = scene
                    .children_mut()
                    .last_mut()
                    .ok_or("missing final tile")?;
                let tint = if scale == 1.0 { 0x49a369ff } else { 0xa05a91ff };
                tile.write_input("background", Color(tint));
            }
            let rectangle_draws = painted.rectangle_batch_draws();
            let mut actual = None;
            let sample = update_profile::measure(|| {
                actual = Some(painted.snapshot(&scene, width, height, scale, &input));
            })
            .ok_or("missing scaled viewport profile")?;
            let actual = actual.ok_or("missing scaled viewport frame")??;
            assert_eq!(painted.rectangle_batch_draws(), rectangle_draws);
            assert_batched_fills(&sample, scene.children.len());
            if !changed {
                assert_eq!(sample.vertex_bytes, 0, "unchanged tiles at {scale}x");
            }
            let expected = direct.snapshot(&scene, width, height, scale, &input)?;
            assert_eq!(actual.layout, expected.layout);
            assert_composite(
                software_vulkan(&painted),
                &actual.rgba,
                &expected.rgba,
                1,
                format_args!("painted viewport scale={scale}"),
            );
        }
    }

    Ok(())
}

#[test]
#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn transient_shadow_tiles_share_identical_captures_without_sharing_different_content()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node};

    let gpu = test_device()?;
    let mut shared = Renderer::with_device(gpu.clone())?;
    let mut separate = Renderer::with_device(gpu)?;
    separate.set_opacity_tile_sharing_enabled(false);
    let input = Interaction::default();
    let rect = |[x, y, width, height]: [f64; 4], fill| {
        let mut node = Node::new("Rectangle", None);
        for (name, value) in [("x", x), ("y", y), ("width", width), ("height", height)] {
            node.write_input(name, Length(value));
        }
        node.write_input("background", Color(fill));
        node
    };
    for frame in 0..7 {
        let mut scene = Node::new("Window", None);
        scene.write_input("background", Color(0xe7e9eeff));
        let mut first = rect([14.0, 14.0, 43.0, 39.0], 0x263854ff);
        first.write_input("opacity", 0.61_f64);
        first.write_input("border-radius", Length(6.0));
        first.write_input("drop-shadow-blur", Length(8.0));
        first.write_input("drop-shadow-offset-y", Length(3.0));
        first.write_input("drop-shadow-color", Color(0x10172666));
        first.push_child(rect([6.0, 5.0, 27.0, 9.0], 0x659be700 | (240 + frame)));
        let mut second = first.clone();
        second.write_input("x", Length(38.0));
        second.write_input("y", Length(31.0));
        second.write_input("opacity", 0.74_f64);
        let mut third = second.clone();
        third.write_input("x", Length(77.0));
        third.write_input("y", Length(52.0));
        third.write_input("drop-shadow-color", Color(0x96241f66));
        if frame >= 5 {
            second.children_mut()[0].write_input("background", Color(0xc7789a00 | (240 + frame)));
        }
        scene.set_children(vec![first, second, third]);

        let before = shared.opacity_atlas_stats();
        let actual = shared.snapshot(&scene, 280, 224, 2.0, &input)?;
        separate.set_opacity_atlas_enabled(frame != 0);
        let expected = separate.snapshot(&scene, 280, 224, 2.0, &input)?;
        let after = shared.opacity_atlas_stats();
        assert_eq!(after.groups - before.groups, 3, "frame {frame}");
        assert_eq!(
            after.reused_tiles - before.reused_tiles,
            u64::from(frame < 5),
            "frame {frame}"
        );
        assert_eq!(actual.layout, expected.layout);
        assert!(
            actual
                .rgba
                .iter()
                .zip(&expected.rgba)
                .all(|(a, b)| a.abs_diff(*b) <= 1),
            "frame {frame}"
        );
    }
    Ok(())
}

#[test]
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn initial_shadow_masks_match_individual_captures() -> Result<(), Box<dyn std::error::Error>> {
    use rectangle_animation_ui::InitialShadowBatch;
    use xrack_runtime::{Color, Component};

    let gpu = test_device()?;
    let program = interpret_example("tests/rendering/gpu/rectangle_animation.xr");
    let instance = program.create("InitialShadowBatch")?;
    let mut ui = InitialShadowBatch::new();
    let input = Interaction::default();
    for tint in [Color(0x1017_2666), Color(0x1017_26bb)] {
        ui.set_shadow_tint(tint);
        instance.set("shadow-tint", tint.into())?;
        let scene = ui.render_shared();
        let mut cached = Renderer::with_device(gpu.clone())?;
        let mut interpreted = Renderer::with_device(gpu.clone())?;
        let mut individual = Renderer::with_device(gpu.clone())?;
        individual.set_opacity_atlas_enabled(false);
        // Fill the cache through individual captures, then use the same
        // atlas composition as the batched first frame.
        for _ in 0..2 {
            individual.snapshot(&scene, 1040, 230, 2.0, &input)?;
        }
        assert_eq!(individual.shadow_mask_stats().rasterized, 7);
        individual.set_opacity_atlas_enabled(true);
        let expected = individual.snapshot(&scene, 1040, 230, 2.0, &input)?;
        let actual = cached.snapshot(&scene, 1040, 230, 2.0, &input)?;
        let from_interpreter = interpreted.snapshot(&instance.render(), 1040, 230, 2.0, &input)?;
        assert_eq!(cached.shadow_mask_stats().rasterized, 7);
        assert_eq!(interpreted.shadow_mask_stats().rasterized, 7);
        assert_eq!(actual.layout, expected.layout);
        assert_eq!(actual.layout, from_interpreter.layout);
        assert_same_pixels(&actual, &from_interpreter);
        // Filtering directly into an RGBA8 image avoids the layer's final
        // composite, which can change the last bit of a rounded channel.
        for (index, (a, b)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            assert!(
                a.abs_diff(*b) <= 1,
                "tint={tint:?} channel {index}: {a} vs {b}"
            );
        }
    }
    Ok(())
}

#[test]
fn shadow_masks_preserve_fractional_coverage_across_device_scales()
-> Result<(), Box<dyn std::error::Error>> {
    use rectangle_animation_ui::LayerMotion;
    use xrack_runtime::{Color, Component, Length};

    let gpu = test_device()?;
    let mut cached = Renderer::with_device(gpu.clone())?;
    let mut interpreted = Renderer::with_device(gpu.clone())?;
    let mut direct = Renderer::with_device(gpu)?;
    direct.set_layer_budget(0);
    let input = Interaction::default();
    let mut ui = LayerMotion::new();
    ui.set_shadowed(true);
    ui.set_card_width(Length(49.35));
    ui.set_fade(0.83);
    let program = interpret_example("tests/rendering/gpu/rectangle_animation.xr");
    let instance = program.create("LayerMotion")?;
    instance.set("shadowed", true.into())?;
    instance.set("card-width", Length(49.35).into())?;
    instance.set("fade", 0.83.into())?;

    for (scale, blur, alpha, new_masks) in [
        (1.0_f32, 12.0, 0xff, 4),
        (1.4, 12.0, 0x66, 4),
        (2.0, 12.0, 0xff, 4),
        (2.0, 12.0, 0x66, 1),
        (1.4, 10.75, 0x66, 1),
        (2.0, 7.5, 0x66, 1),
        (2.0, 7.5, 0x7f, 4),
        (2.0, 6.75, 0x66, 4),
    ] {
        let tint = Color(0x110d_3500 | alpha);
        ui.set_shadow_tint(tint);
        ui.set_shadow_blur(Length(blur));
        instance.set("shadow-tint", tint.into())?;
        instance.set("shadow-blur", Length(blur).into())?;
        let width = (124.0 * scale).round() as u32;
        let height = (96.0 * scale).round() as u32;
        let before = cached.shadow_mask_stats().rasterized;
        for x in [22.0, 23.125, 24.25, 25.431] {
            ui.set_offset(Length(x));
            instance.set("offset", Length(x).into())?;
            let scene = ui.render_shared();
            let actual = cached.snapshot(&scene, width, height, scale, &input)?;
            let native = interpreted.snapshot(&instance.render(), width, height, scale, &input)?;
            assert_eq!(actual.layout, native.layout);
            assert_same_pixels(&actual, &native);
            let expected = direct.snapshot(&scene, width, height, scale, &input)?;
            assert_eq!(actual.layout, expected.layout);
            for (index, (a, b)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
                assert!(
                    a.abs_diff(*b) <= 2,
                    "scale={scale} blur={blur} x={x} pixel ({}, {}) channel {}: {a} vs {b}",
                    index / 4 % width as usize,
                    index / 4 / width as usize,
                    index % 4,
                );
            }
        }
        assert_eq!(cached.shadow_mask_stats().rasterized - before, new_masks);
    }
    Ok(())
}

#[test]
fn gallery_renders_typed_gradients_and_individual_corners() {
    let mut renderer = test_renderer().expect("GPU test requires an adapter and installed fonts");
    let mut gallery = Gallery::new();
    let input = Interaction::default();
    let before = renderer
        .snapshot(&gallery.render(), 600, 358, 1.0, &input)
        .unwrap();
    let backdrop = [0x10, 0x15, 0x21, 255];

    assert_eq!(before.pixel(35, 103), Some(backdrop), "rounded top-left");
    assert_ne!(
        before.pixel(288, 253),
        Some(backdrop),
        "square bottom-right"
    );

    let start = before.pixel(50, 180).unwrap();
    let middle = before.pixel(162, 180).unwrap();
    let end = before.pixel(280, 180).unwrap();
    assert!(start[2] > start[0] && middle[1] > middle[0] && end[0] > end[2]);
    let center = before.pixel(438, 178).unwrap();
    let edge = before.pixel(318, 178).unwrap();
    assert!(center[0] > edge[0] && center[1] > edge[1]);

    let border = before.pixel(50, 297).unwrap();
    assert!(border[2] > 200, "gradient border: {border:?}");
    assert_eq!(before.pixel(50, 311), Some([0x16, 0x1e, 0x31, 255]));

    assert!(gallery.dispatch("toggle", "clicked"));
    let after = renderer
        .snapshot(&gallery.render(), 600, 358, 1.0, &input)
        .unwrap();
    assert!(after.pixel(280, 180).unwrap()[1] > end[1]);
    assert_eq!(after.pixel(438, 178), Some(center));
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        before
            .save_png(std::path::Path::new(&path).join("painting-gallery.png"))
            .unwrap();
    }
}

#[test]
fn media_renders_embedded_images_and_vector_paths() {
    use xrack_runtime::Component;

    let mut renderer = test_renderer().expect("GPU test requires an adapter and installed fonts");
    let mut demo = MediaDemo::new();
    let mut interpreted = interpret_example("examples/media/media.xr")
        .create("MediaDemo")
        .unwrap();
    let scene = demo.render();
    let interpreted_scene = interpreted.try_render().unwrap();
    let input = Interaction::default();
    // Compare the geometry producers on the direct path, independently of
    // whether their first frame would populate an 8-bit coverage texture.
    renderer.set_vector_mask_cache_enabled(false);
    let snapshot = renderer.snapshot(&scene, 660, 376, 1.0, &input).unwrap();
    let interpreted_snapshot = renderer
        .snapshot(&interpreted_scene, 660, 376, 1.0, &input)
        .unwrap();
    assert_same_pixels(&interpreted_snapshot, &snapshot);
    assert_eq!(interpreted_snapshot.layout, snapshot.layout);
    let card = [0x1d, 0x29, 0x3d, 255];

    let mut badge = scene.find("badge").unwrap().clone();
    let commands = badge.text("commands").unwrap().to_owned();
    let plan = badge.precompiled_path(&commands).unwrap();
    assert!(!plan.segments.is_empty());
    // Exercise the precomputed tight bounds as well as the normalized segments.
    badge.remove_input("viewbox-width");
    badge.remove_input("viewbox-height");
    let fallback = xrack_runtime::Node::builder("Path", badge.static_element_id())
        .inputs_from(&badge)
        .build();
    assert!(
        fallback
            .precompiled_path(fallback.text("commands").unwrap())
            .is_none()
    );
    let mut loaded = fallback.clone();
    loaded.set_loaded_vector_path(xrack_runtime::LoadedVectorPath::new(
        commands,
        plan.bounds,
        plan.segments.to_vec(),
    ));
    let loaded_pixels = renderer.snapshot(&loaded, 128, 128, 1.0, &input).unwrap();
    let planned_pixels = renderer.snapshot(&badge, 128, 128, 1.0, &input).unwrap();
    let parsed_pixels = renderer.snapshot(&fallback, 128, 128, 1.0, &input).unwrap();
    let corner = planned_pixels.pixel(0, 0).unwrap();
    assert!(
        planned_pixels
            .rgba
            .chunks_exact(4)
            .any(|pixel| pixel != corner)
    );
    assert_same_pixels(&planned_pixels, &parsed_pixels);
    assert_same_pixels(&planned_pixels, &loaded_pixels);
    badge.write_input("commands", "M0 0 L1 1");
    assert!(
        badge
            .precompiled_path(badge.text("commands").unwrap())
            .is_none()
    );

    assert_eq!(
        scene
            .find("png-image")
            .unwrap()
            .image("source")
            .unwrap()
            .size(),
        [96, 48]
    );
    assert_eq!(
        snapshot.pixel(123, 120),
        Some(card),
        "PNG contain letterbox"
    );
    assert_ne!(snapshot.pixel(123, 166), Some(card), "PNG image");
    assert_eq!(snapshot.pixel(253, 110), Some(card), "transparent SVG");
    assert_eq!(snapshot.pixel(330, 186), Some([0xff, 0xe5, 0x96, 255]));
    assert_ne!(snapshot.pixel(537, 143), Some(card), "gradient path fill");
    assert_eq!(snapshot.pixel(537, 188), Some(card), "path hole");
    let stroke = snapshot.pixel(474, 173).unwrap();
    assert!(
        stroke[0] > 140 && stroke[1] > 210,
        "path stroke: {stroke:?}"
    );

    assert!(demo.dispatch("toggle", "clicked"));
    assert!(interpreted.dispatch("toggle", "clicked"));
    let cropped = renderer
        .snapshot(&demo.render(), 660, 376, 1.0, &input)
        .unwrap();
    let interpreted_cropped = renderer
        .snapshot(&interpreted.try_render().unwrap(), 660, 376, 1.0, &input)
        .unwrap();
    assert_same_pixels(&interpreted_cropped, &cropped);
    assert_ne!(
        cropped.pixel(123, 120),
        Some(card),
        "PNG cover fills the viewport"
    );
    assert_eq!(
        cropped.pixel(34, 120),
        Some(card),
        "PNG cover clips at the viewport"
    );

    let hidpi = renderer.snapshot(&scene, 1320, 752, 2.0, &input).unwrap();
    let interpreted_hidpi = renderer
        .snapshot(&interpreted_scene, 1320, 752, 2.0, &input)
        .unwrap();
    assert_same_pixels(&interpreted_hidpi, &hidpi);
    assert_eq!(hidpi.layout.bounds, snapshot.layout.bounds);
    assert_eq!(hidpi.pixel(660, 372), Some([0xff, 0xe5, 0x96, 255]));
    assert_eq!(hidpi.pixel(1074, 376), Some(card));

    renderer.set_vector_mask_cache_enabled(true);
    let cold = renderer.snapshot(&scene, 660, 376, 1.0, &input).unwrap();
    assert_same_pixels(&cold, &snapshot);
    let stats = renderer.vector_mask_stats();
    let warmed = renderer.snapshot(&scene, 660, 376, 1.0, &input).unwrap();
    assert_eq!(
        renderer.vector_mask_stats().rasterized - stats.rasterized,
        2
    );
    let warmed_interpreter = renderer
        .snapshot(&interpreted_scene, 660, 376, 1.0, &input)
        .unwrap();
    assert_same_pixels(&warmed_interpreter, &warmed);
    assert!(renderer.vector_mask_stats().reused > stats.reused);
    assert!(
        warmed
            .rgba
            .iter()
            .zip(&snapshot.rgba)
            .all(|(a, b)| a.abs_diff(*b) <= 3)
    );

    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        snapshot
            .save_png(std::path::Path::new(&path).join("media-demo.png"))
            .unwrap();
    }
}

#[test]
fn nine_slice_preserves_asymmetric_corners_and_tiles_each_axis() {
    use media_ui::NineSliceDemo;
    use xrack_runtime::{ImageTileMode, Length, NineSlice, Node};

    let mut renderer = test_renderer().unwrap();
    let mut ui = NineSliceDemo::new();
    let input = Interaction::default();
    let snapshot = |renderer: &mut Renderer, ui: &NineSliceDemo| {
        renderer
            .snapshot(&ui.render_shared(), 460, 268, 1.0, &input)
            .unwrap()
    };
    let stretch = snapshot(&mut renderer, &ui);
    let interpreted = interpret_example("examples/media/media.xr")
        .create("NineSliceDemo")
        .unwrap();
    let loaded = |renderer: &mut Renderer| {
        renderer
            .snapshot(&interpreted.try_render().unwrap(), 460, 268, 1.0, &input)
            .unwrap()
    };
    assert_same_pixels(&loaded(&mut renderer), &stretch);
    let first = Some([0x6b, 0x3d, 0x92, 255]);
    let second = Some([0xd4, 0x4b, 0x76, 255]);
    let top_left = Some([0xff, 0xd1, 0x77, 255]);
    let top_right = Some([0xfc, 0x88, 0x6d, 255]);
    let bottom_left = Some([0x74, 0xcb, 0xf8, 255]);
    let bottom_right = Some([0x90, 0xe4, 0xa1, 255]);

    assert_eq!(stretch.pixel(26, 65), top_left);
    assert_eq!(stretch.pixel(224, 65), top_right);
    assert_eq!(stretch.pixel(26, 190), bottom_left);
    assert_eq!(stretch.pixel(224, 190), bottom_right);
    assert_eq!(stretch.pixel(53, 65), first);
    assert_eq!(stretch.pixel(218, 65), second);

    ui.set_horizontal_mode(ImageTileMode::Repeat);
    interpreted
        .set("horizontal-mode", ImageTileMode::Repeat.into())
        .unwrap();
    let repeat = snapshot(&mut renderer, &ui);
    assert_same_pixels(&loaded(&mut renderer), &repeat);
    assert_eq!(repeat.pixel(37, 65), first);
    assert_eq!(repeat.pixel(45, 65), second);
    assert_eq!(repeat.pixel(53, 65), first);
    assert_eq!(repeat.pixel(213, 65), first);
    assert_eq!(repeat.pixel(224, 65), top_right);
    assert_eq!(repeat.pixel(26, 93), stretch.pixel(26, 93));

    ui.set_horizontal_mode(ImageTileMode::Round);
    ui.set_vertical_mode(ImageTileMode::Repeat);
    interpreted
        .set("horizontal-mode", ImageTileMode::Round.into())
        .unwrap();
    interpreted
        .set("vertical-mode", ImageTileMode::Repeat.into())
        .unwrap();
    let round = snapshot(&mut renderer, &ui);
    assert_same_pixels(&loaded(&mut renderer), &round);
    assert_eq!(round.pixel(218, 65), second);
    assert_eq!(round.pixel(26, 72), round.pixel(26, 92));
    assert_ne!(round.pixel(26, 72), round.pixel(26, 82));
    let hidpi = renderer
        .snapshot(&ui.render_shared(), 920, 536, 2.0, &input)
        .unwrap();
    assert_eq!(hidpi.pixel(52, 130), top_left);
    assert_eq!(hidpi.pixel(448, 380), bottom_right);

    ui.set_panel_width(Length(8.0));
    ui.set_panel_height(Length(6.0));
    let tiny = snapshot(&mut renderer, &ui);
    assert_eq!(tiny.pixel(26, 65), top_left);
    assert_eq!(tiny.pixel(30, 65), top_right);
    assert_eq!(tiny.pixel(26, 68), bottom_left);
    assert_eq!(tiny.pixel(30, 68), bottom_right);
    assert_eq!(tiny.pixel(32, 68), Some([0x10, 0x17, 0x25, 255]));

    // A Rust application can apply the same metadata to an embedded PNG.
    let scene = MediaDemo::new().render_shared();
    let png = scene.find("png-image").unwrap().image("source").unwrap();
    let mut original = Node::new("Image", None);
    original.write_input("source", png.clone());
    let reference = renderer.snapshot(&original, 96, 48, 1.0, &input).unwrap();
    ui.set_frame(
        png.with_nine_slice(NineSlice {
            top: 4,
            right: 6,
            bottom: 8,
            left: 10,
        })
        .unwrap(),
    );
    ui.set_panel_width(Length(203.0));
    ui.set_panel_height(Length(129.0));
    let png = snapshot(&mut renderer, &ui);
    assert_eq!(png.pixel(26, 65), reference.pixel(2, 1));
    assert_eq!(png.pixel(224, 65), reference.pixel(93, 1));
}

#[test]
fn image_colorize_preserves_alpha_and_source_gradients_across_shared_textures() {
    use media_ui::{ImageColorizeDemo, NineSliceDemo};
    use xrack_runtime::{Brush, Color, GradientStop, ImageTileMode};

    let mut renderer = test_renderer().unwrap();
    let mut ui = ImageColorizeDemo::new();
    let input = Interaction::default();
    let capture = |renderer: &mut Renderer, ui: &ImageColorizeDemo| {
        renderer
            .snapshot(&ui.render_shared(), 624, 266, 1.0, &input)
            .unwrap()
    };
    let bg = Some([16, 23, 37, 255]);
    let teal = Some([57, 214, 188, 255]);
    let initial = capture(&mut renderer, &ui);
    assert_eq!(initial.pixel(31, 90), Some([244, 95, 81, 255]));
    assert_eq!(initial.pixel(183, 90), teal);
    let half_alpha = initial.pixel(222, 90).unwrap();
    for (channel, expected) in half_alpha.into_iter().zip([37u8, 119, 113, 255]) {
        assert!(
            channel.abs_diff(expected) <= 1,
            "half-alpha color {half_alpha:?}"
        );
    }
    assert_eq!(initial.pixel(251, 90), bg);
    let original_scene = ui.render_shared();
    ui.set_accent(Brush::Solid(Color(0x39d6bc80)));
    let translucent = capture(&mut renderer, &ui);
    assert_eq!(translucent.pixel(183, 90), Some(half_alpha));
    assert_eq!(translucent.pixel(251, 90), bg);

    let vertical = Brush::Linear {
        angle_degrees: 180.0,
        stops: [
            GradientStop {
                offset: 0.0,
                color: Color(0xff0000ff),
            },
            GradientStop {
                offset: 1.0,
                color: Color(0x0000ffff),
            },
        ]
        .into(),
    };
    ui.set_accent(vertical);
    assert!(original_scene.same_frame_inputs(&ui.render_shared()));
    let gradients = capture(&mut renderer, &ui);
    let top = gradients.pixel(183, 69).unwrap();
    let bottom = gradients.pixel(183, 170).unwrap();
    assert!(top[0] > 200 && top[2] < 60, "top gradient {top:?}");
    assert!(
        bottom[2] > 200 && bottom[0] < 60,
        "bottom gradient {bottom:?}"
    );
    assert_eq!(gradients.pixel(251, 90), bg);
    assert_eq!(gradients.pixel(338, 95), initial.pixel(338, 95));
    assert_eq!(gradients.pixel(436, 95), initial.pixel(436, 95));
    assert_ne!(gradients.pixel(540, 121), bg);
    assert_eq!(gradients.pixel(484, 65), bg);
    let again = capture(&mut renderer, &ui);
    assert_same_pixels(&again, &gradients);

    let mut layered = ui.render();
    layered
        .children_mut()
        .iter_mut()
        .find(|node| node.element_id() == Some("accent-preview"))
        .unwrap()
        .write_input("opacity", 0.5_f64);
    let faded = renderer.snapshot(&layered, 624, 266, 1.0, &input).unwrap();
    let faded_top = faded.pixel(183, 69).unwrap();
    for (index, background) in [16, 23, 37].into_iter().enumerate() {
        let expected = ((u16::from(top[index]) + background) / 2) as u8;
        assert!(faded_top[index].abs_diff(expected) <= 1);
    }
    assert_eq!(faded.pixel(338, 95), gradients.pixel(338, 95));

    ui.set_clip_x(12);
    ui.set_clip_width(4);
    ui.set_tile_mode(ImageTileMode::Repeat);
    let tiled = capture(&mut renderer, &ui);
    let right = tiled.pixel(329, 95).unwrap();
    assert!(
        right[2] > right[0].saturating_add(60),
        "source-space color {right:?}"
    );
    assert_eq!(tiled.pixel(329, 95), tiled.pixel(333, 95));
    ui.set_accent(Brush::Solid(Color(0x00000000)));
    let original = capture(&mut renderer, &ui);
    assert_eq!(original.pixel(183, 90), Some([247, 184, 77, 255]));

    ui.set_mask(NineSliceDemo::new().get_frame());
    ui.set_clip_x(0);
    ui.set_clip_width(32);
    ui.set_tile_mode(ImageTileMode::Stretch);
    let sliced = capture(&mut renderer, &ui);
    let left_of_cut = sliced.pixel(337, 65).unwrap();
    let right_of_cut = sliced.pixel(338, 65).unwrap();
    assert!(left_of_cut[0].abs_diff(right_of_cut[0]) <= 12);
    assert!(left_of_cut[0] > right_of_cut[2]);
    assert_eq!(sliced.pixel(326, 65), bg);
}

#[test]
fn rtl_scroll_canvas_starts_at_its_right_edge_and_grid_paints_on_the_same_side() {
    fn snapshot(
        renderer: &mut Renderer,
        ui: &impl Component,
        rtl: bool,
    ) -> xrack_renderer_wgpu::Snapshot {
        let input = Interaction::default();
        let size = Size::new(510.0, 238.0);
        let (scene, layout) = renderer.prepare_scene(ui, ui.render_shared(), size, &input);
        let canvas = layout.at_path(&[2]).unwrap();
        let bounds = canvas.bounds;
        assert_eq!(canvas.children[1].bounds.x == bounds.x, !rtl);
        assert_eq!(
            canvas.children[2].bounds.x + canvas.children[2].bounds.width
                == bounds.x + bounds.width,
            rtl
        );
        let grid = layout.at_path(&[4]).unwrap();
        assert_eq!(grid.children[0].bounds.x > grid.children[1].bounds.x, rtl);
        let frame = renderer
            .snapshot_prepared(&scene, layout, 510, 238, 1.0, &input)
            .unwrap();
        let (x, color) = if rtl {
            (230, [0x81, 0x53, 0x29, 255])
        } else {
            (75, [0x38, 0x66, 0x97, 255])
        };
        assert_eq!(frame.pixel(x, 137), Some(color));
        frame
    }

    let mut renderer = test_renderer().unwrap();
    let mut native = list_ui::DirectionalScrollDemo::new();
    let interpreted = interpret_example("examples/list/list.xr")
        .create("DirectionalScrollDemo")
        .unwrap();
    for rtl in [true, false] {
        native.set_rtl(rtl);
        interpreted.set("rtl", Value::Bool(rtl)).unwrap();
        let native = snapshot(&mut renderer, &native, rtl);
        let interpreted = snapshot(&mut renderer, &interpreted, rtl);
        assert_same_pixels(&interpreted, &native);
    }
}

#[test]
fn native_custom_item_paints_identically_in_both_backends() {
    use layout_ui::NativeControlDemo;
    use xrack_runtime::{
        Color, CustomItem, CustomItemData, PaintNode, PaintNodeContext, register_custom_item,
    };

    struct Meter;
    impl CustomItem for Meter {
        fn measure(&self, _: CustomItemData<'_>, _: [f32; 2]) -> [f32; 2] {
            [80.0, 40.0]
        }

        fn update_paint_node(&self, context: PaintNodeContext<'_>, node: &mut PaintNode) {
            node.clear();
            node.fill(context.bounds, Color(0x33cc77ff));
        }
    }

    let _registration = register_custom_item("level-meter", Meter).unwrap();
    let mut renderer = test_renderer().unwrap();
    let aot = NativeControlDemo::new();
    let interpreted = interpret_example("examples/layout/layout.xr")
        .create("NativeControlDemo")
        .unwrap();
    let input = Interaction::default();
    let expected = renderer
        .snapshot(&aot.render(), 280, 170, 1.0, &input)
        .unwrap();
    let actual = renderer
        .snapshot(&interpreted.render(), 280, 170, 1.0, &input)
        .unwrap();
    assert_same_pixels(&expected, &actual);
    assert!(
        actual
            .rgba
            .chunks_exact(4)
            .any(|pixel| pixel == [0x33, 0xcc, 0x77, 0xff])
    );
}

#[test]
fn fullscreen_viewport_blit_matches_canvas_and_preserves_transparent_fallback()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node};

    let device = test_device()?;
    let mut renderer = Renderer::with_device(device.clone())?;
    let mut reference = Renderer::with_device(device)?;
    reference.set_cached_layer_compositing_enabled(false);
    let input = Interaction::default();
    let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Fullscreen viewport copy target"),
        size: wgpu::Extent3d {
            width: 96,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });

    let mut viewport = Node::new("SceneView3D", None);
    viewport.write_input("render-mode", "offscreen".to_owned());
    viewport.write_input("width", Length(96.0));
    viewport.write_input("height", Length(64.0));
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0x254833ff));
    scene.push_child(viewport);

    for background in [Color(0x5b459bff), Color(0x5b459b80), Color(0x287395ff)] {
        scene.children_mut()[0].write_input("scene-background", background);
        let before = renderer.scene_draw_stats();
        let actual = renderer.draw(&scene, &target, 1.0, &input)?;
        let expected = reference.snapshot(&scene, 96, 64, 1.0, &input)?;
        assert_eq!(actual, expected.layout);
        assert_eq!(
            gpu_readback::read_texture(&renderer, &target)?,
            expected.rgba
        );
        let after = renderer.scene_draw_stats();
        let opaque = u64::from(background.0 as u8 == 255);
        assert_eq!(after.viewport_blits - before.viewport_blits, opaque);
        assert_eq!(after.viewport_copies - before.viewport_copies, opaque);
    }
    Ok(())
}

#[test]
fn retained_custom_item_updates_and_reuses_paths_in_both_backends() {
    use xrack_runtime::{
        Color, CustomItem, CustomItemData, CustomItemDrawing, PaintNode, PaintNodeContext,
        register_custom_item_factory,
    };
    struct Meter;
    impl CustomItem for Meter {
        fn measure(&self, _: CustomItemData<'_>, _: [f32; 2]) -> [f32; 2] {
            [80., 40.]
        }
        fn update_paint_node(&self, ctx: PaintNodeContext<'_>, node: &mut PaintNode) {
            if node.is_empty() {
                node.fill(ctx.bounds, Color(0x223344ff));
                node.push(CustomItemDrawing::Polygon {
                    points: vec![[4., 4.], [40., 4.], [4., 35.]],
                    color: Color(0x33cc77ff),
                });
                node.push(CustomItemDrawing::Polyline {
                    points: vec![[3., 22.], [55., 22.], [60., 36.]],
                    width: 2.,
                    color: Color(0xffffffff),
                });
                node.push(CustomItemDrawing::Text {
                    origin: [45., 12.],
                    text: "OK".into(),
                    size: 9.,
                    color: Color(0xffffffff),
                });
            }
            match ctx.data {
                "tint" => assert!(node.set_color(1, Color(0xdd5533ff))),
                "resize" => {
                    let Some(CustomItemDrawing::Polygon { points, .. }) = node.get_mut(1) else {
                        panic!("missing old polygon")
                    };
                    points[1][0] = 68.;
                }
                "empty" => node.clear(),
                _ => {}
            }
        }
    }
    let _registration = register_custom_item_factory("level-meter", || Meter).unwrap();
    let mut renderer = test_renderer().unwrap();
    let mut aot = layout_ui::NativeControlDemo::new();
    let live = interpret_example("examples/layout/layout.xr")
        .create("NativeControlDemo")
        .unwrap();
    let input = Interaction::default();
    let mut previous = None;
    for (data, updates, reuses, paths) in [
        ("sample", 2, 0, 4),
        ("sample", 2, 2, 4),
        ("tint", 4, 2, 4),
        ("resize", 6, 2, 6),
        ("empty", 8, 2, 6),
        ("empty", 8, 4, 6),
    ] {
        aot.set_meter_data(data.to_owned());
        live.set("meter-data", data.to_owned().into()).unwrap();
        let expected = renderer
            .snapshot(&aot.render(), 280, 170, 1., &input)
            .unwrap();
        let actual = renderer
            .snapshot(&live.render(), 280, 170, 1., &input)
            .unwrap();
        assert_same_pixels(&expected, &actual);
        if let Some((prior, pixels)) = previous {
            assert_eq!(
                expected.rgba == pixels,
                prior == data,
                "paint change for {data}"
            );
        }
        previous = Some((data, expected.rgba));
        let work = renderer.paint_node_stats();
        assert_eq!(
            (work.updates, work.reuses, work.path_builds),
            (updates, reuses, paths),
            "{data}"
        );
    }
}
