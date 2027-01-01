use crate::*;

#[test]
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn table_cells_batch_around_clipped_text_with_matching_pixels() {
    use std::rc::Rc;
    use table_ui::WideTableDemo;
    use xrack_runtime::Orientation;

    let mut renderer = pollster::block_on(Renderer::with_text(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
        xrack_renderer_wgpu::TextSystem::bundled_only(),
    ))
    .unwrap();
    let ui = WideTableDemo::new();
    let mut base = ui.render_shared();
    let window = Rc::make_mut(&mut base);
    window.set_embedded_fonts(BundledFontsDemo::new().render().common.fonts);
    window.write_input("default-font-family", "XRack Demo".to_owned());
    let viewport = Size::new(620.0, 320.0);
    let mut input = Interaction::default();
    let (_, layout) = renderer.prepare_scene(&ui, base.clone(), viewport, &input);
    // At 110px only the trailing part of the first scrolling column is
    // visible. Its short labels are wholly behind the frozen pane.
    for (offset, scroll_y) in [
        (0.0, 0.0),
        (19.0, 0.0),
        (110.0, 0.0),
        (112.0, 24.0),
        (113.0, 17.0),
    ] {
        if offset > 0.0 {
            assert!(input.accessibility_scroll_to(&layout, &[1], Orientation::Horizontal, offset));
        }
        if scroll_y > 0.0 {
            assert!(input.accessibility_scroll_to(&layout, &[1], Orientation::Vertical, scroll_y));
        }
        let (mut scene, _) = renderer.prepare_scene(&ui, base.clone(), viewport, &input);
        let table = Rc::make_mut(&mut scene).child_at_mut(1).unwrap();
        let mut rows = 0;
        for row in table
            .children_mut()
            .iter_mut()
            .filter(|row| row.kind == ItemKind::ListRow)
        {
            if rows == 2 && offset > 0.0 {
                row.write_input("selected", true);
            }
            rows += 1;
            for (column, cell) in row.children_mut()[0].children_mut().iter_mut().enumerate() {
                let text = if matches!(column, 2 | 4) {
                    "W".repeat(80)
                } else {
                    "WiWW".to_owned()
                };
                cell.write_input("text", text);
            }
        }
        for scale in [1.0, 2.0] {
            let (width, height) = ((620.0 * scale) as u32, (320.0 * scale) as u32);
            renderer.set_display_batching_enabled(true);
            let cold = renderer
                .snapshot(&scene, width, height, scale, &input)
                .unwrap();
            let previous = renderer.display_batch_stats();
            let batched = renderer
                .snapshot(&scene, width, height, scale, &input)
                .unwrap();
            let next = renderer.display_batch_stats();
            assert!(
                next.glyph_batches > previous.glyph_batches,
                "scale={scale}, offset={offset}"
            );
            assert!(
                next.clipped_text_runs - previous.clipped_text_runs >= rows,
                "expected clipped text to batch across rows at scale={scale}, offset={offset}"
            );
            assert!(
                next.text_runs - previous.text_runs
                    >= 2 * (next.glyph_batches - previous.glyph_batches)
            );
            renderer.set_display_batching_enabled(false);
            let direct = renderer
                .snapshot(&scene, width, height, scale, &input)
                .unwrap();
            assert_recomposited(&renderer, &cold, &direct, "cold vs direct");
            assert_recomposited(&renderer, &batched, &direct, "batched vs direct");
            if offset == 0.0 && scale == 2.0 {
                check_table_glyph_mask_formats(&mut renderer, &scene, viewport, &input);
            }
        }
    }
}

#[test]
fn table_header_dividers_share_a_batch_with_identical_pixels() {
    use xrack_layout::Point;
    use xrack_runtime::{
        ColorScheme, LayoutDirection, Length, Node, Orientation, TableHeader, TableSort,
    };

    let mut renderer = test_renderer().unwrap();
    let mut scene = Node::new("TableView", None);
    scene.write_input("color-scheme", ColorScheme::System);
    scene.write_input("frozen-columns", 2_i64);
    scene.write_input("resizable-columns", true);
    scene.table_view_mut().header = Some(TableHeader {
        columns: (0..18)
            .map(|index| {
                let mut column = Node::new("TableColumn", None);
                column.write_input("width", Length(46.0));
                column.write_input("title", format!("F{index}"));
                column
            })
            .collect(),
        sort: Some(TableSort {
            column: 6,
            descending: false,
        }),
        column_widths: Default::default(),
    });
    let viewport = Size::new(620.0, 160.0);
    let mut input = Interaction::default();
    let layout = renderer.layout_with_input(&scene, viewport, &input);
    assert!(input.accessibility_scroll_to(&layout, &[], Orientation::Horizontal, 12.5));
    let layout = renderer.layout_with_input(&scene, viewport, &input);
    input.pointer_move(&scene, &layout, Point { x: 44.0, y: 12.0 });
    assert_eq!(input.table_resize_column(&[]), Some(0));
    input.pointer_press();
    renderer.set_system_color_scheme(ColorScheme::Dark);
    let before = renderer.rectangle_batch_draws();
    let uploads = renderer.rectangle_palette_uploads();
    let glyph_batches = renderer.display_batch_stats().glyph_batches;
    let batched = renderer.snapshot(&scene, 1240, 320, 2.0, &input).unwrap();
    assert!(renderer.rectangle_batch_draws() > before);
    if !cfg!(any(target_os = "android", target_os = "ios")) {
        assert!(renderer.display_batch_stats().glyph_batches > glyph_batches);
    }
    assert_eq!(renderer.rectangle_palette_uploads(), uploads + 1);
    let repeated = renderer.snapshot(&scene, 1240, 320, 2.0, &input).unwrap();
    assert_same_pixels(&repeated, &batched);
    assert_eq!(renderer.rectangle_palette_uploads(), uploads + 1);
    renderer.set_display_batching_enabled(false);
    let direct = renderer.snapshot(&scene, 1240, 320, 2.0, &input).unwrap();
    assert_same_pixels(&batched, &direct);
    renderer.set_display_batching_enabled(true);
    renderer.set_system_color_scheme(ColorScheme::Light);
    let light = renderer.snapshot(&scene, 1240, 320, 2.0, &input).unwrap();
    assert_eq!(renderer.rectangle_palette_uploads(), uploads + 2);
    renderer.set_display_batching_enabled(false);
    let direct_light = renderer.snapshot(&scene, 1240, 320, 2.0, &input).unwrap();
    assert_same_pixels(&light, &direct_light);
    assert_ne!(light.rgba, batched.rgba);

    // Passive headers may batch their captions in addition to the dividers.
    scene.table_view_mut().header.as_mut().unwrap().sort = None;
    for direction in [LayoutDirection::LeftToRight, LayoutDirection::RightToLeft] {
        scene.write_input("layout-direction", direction);
        let mut input = Interaction::default();
        let layout = renderer.layout_with_input(&scene, viewport, &input);
        assert!(input.accessibility_scroll_to(&layout, &[], Orientation::Horizontal, 34.5));
        renderer.set_display_batching_enabled(true);
        let batched = renderer.snapshot(&scene, 1240, 320, 2.0, &input).unwrap();
        renderer.set_display_batching_enabled(false);
        let direct = renderer.snapshot(&scene, 1240, 320, 2.0, &input).unwrap();
        assert_same_pixels(&batched, &direct);
    }
}

#[test]
fn batched_rectangles_preserve_clipping_and_paint_order() -> Result<(), Box<dyn std::error::Error>>
{
    use rectangle_animation_ui::RectangleAnimation;
    use xrack_runtime::{Component, Length};

    let gpu = test_device()?;
    let mut optimized = Renderer::with_device(gpu.clone())?;
    let mut preview = Renderer::with_device(gpu.clone())?;
    let mut direct = Renderer::with_device(gpu)?;
    direct.set_rectangle_optimization_enabled(false);
    let input = Interaction::default();
    let mut aot = RectangleAnimation::new();
    let program = interpret_example("tests/rendering/gpu/rectangle_animation.xr");
    let interpreter = program.create("RectangleAnimation")?;
    for (rounded, opacity, shifted, offset) in [
        (false, 1.0, false, 0.0),
        (false, 1.0, true, 0.0),
        (true, 1.0, false, 0.0),
        (true, 1.0, true, 0.0),
        (true, 0.64, false, 0.0),
        (true, 0.64, true, 0.0),
        (true, 1.0, false, 0.25),
        (true, 0.64, true, 0.173),
    ] {
        aot.set_rounded(rounded);
        aot.set_group_opacity(opacity);
        aot.set_shifted(shifted);
        aot.set_round_offset(Length(offset));
        interpreter.set("rounded", rounded.into())?;
        interpreter.set("group-opacity", opacity.into())?;
        interpreter.set("shifted", shifted.into())?;
        interpreter.set("round-offset", Length(offset).into())?;
        let window = Component::render(&aot);
        let expected = direct.snapshot(&window, 192, 144, 2.0, &input)?;
        let batch_draws = |renderer: &Renderer| {
            if rounded {
                renderer.rounded_rectangle_batch_draws()
            } else {
                renderer.rectangle_batch_draws()
            }
        };
        let before = batch_draws(&optimized);
        let actual = optimized.snapshot(&window, 192, 144, 2.0, &input)?;
        if !rounded {
            assert_eq!(
                batch_draws(&optimized) - before,
                2,
                "rounded={rounded}, opacity={opacity}, x={offset}"
            );
        }
        assert_eq!(actual.layout, expected.layout);
        let before_preview = batch_draws(&preview);
        let interpreted = preview.snapshot(&interpreter.render(), 192, 144, 2.0, &input)?;
        if !rounded {
            assert_eq!(batch_draws(&preview) - before_preview, 2);
        }
        assert_same_pixels(&actual, &interpreted);
        for (index, (actual_pixel, expected_pixel)) in actual
            .rgba
            .chunks_exact(4)
            .zip(expected.rgba.chunks_exact(4))
            .enumerate()
        {
            // The color atlas and the general painter's offscreen layer round
            // RGBA8 at different points before source-over blending.
            assert!(
                actual_pixel
                    .iter()
                    .zip(expected_pixel)
                    .all(|(a, b)| a.abs_diff(*b) <= 2),
                "rounded={rounded}, opacity={opacity}, shifted={shifted}, x={offset}, pixel ({}, {}): {actual_pixel:?} vs {expected_pixel:?}",
                index % 192,
                index / 192,
            );
        }
    }
    Ok(())
}

#[test]
fn moving_card_groups_batch_plain_lines_and_preserve_wrapped_fallbacks()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node};
    let mut renderer = pollster::block_on(Renderer::with_text(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
        xrack_renderer_wgpu::TextSystem::bundled_only(),
    ))?;
    let input = Interaction::default();
    let mut root = Node::new("Window", None);
    root.set_embedded_fonts(BundledFontsDemo::new().render().common.fonts);
    root.write_input("default-font-family", "XRack Demo".to_owned());
    for i in 0..10 {
        let mut card = Node::new("Rectangle", None);
        for (key, value) in [
            ("x", 8.0),
            ("y", 6.0 + i as f64 * 40.0),
            ("width", 160.0),
            ("height", 36.0),
            ("border-radius", 8.0),
        ] {
            card.write_input(key, Length(value));
        }
        card.write_input("background", Color(0x184076ff));
        let mut text = Node::new("Text", None);
        for (key, value) in [
            ("x", 10.0),
            ("y", 4.0),
            ("width", 96.0),
            ("height", 30.0),
            ("font-size", 12.0),
        ] {
            text.write_input(key, Length(value));
        }
        text.write_input("color", Color(0xffffffff));
        text.write_input("text", "WWW".to_owned());
        card.push_child(text);
        root.push_child(card);
    }
    for (scale, content) in [(1.0, "WWW"), (2.625, "W\nW"), (3.0, "W WWW WWW WWW WWW")] {
        root.children_mut()[9].children_mut()[0].write_input("text", content.to_owned());
        renderer.set_display_batching_enabled(false);
        let reference = renderer.snapshot(&root, 184, 416, scale, &input)?;
        renderer.set_display_batching_enabled(true);
        let before = renderer.display_batch_stats().text_runs;
        let actual = renderer.snapshot(&root, 184, 416, scale, &input)?;
        if scale == 1.0 {
            assert!(renderer.display_batch_stats().text_runs >= before + 9);
        }
        assert!(
            actual.rgba == reference.rgba,
            "plain Text changed at {scale}x"
        );
    }
    Ok(())
}

#[test]
fn fractional_window_rectangles_batch_inside_unpainted_groups()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node, update_profile};

    let device = test_device()?;
    let mut compositor = Renderer::with_device(device.clone())?;
    let mut palette = Renderer::with_device(device)?;
    palette.set_cached_layer_compositing_enabled(false);
    let input = Interaction::default();
    let mut window = Node::new("Window", None);
    window.write_input("background", Color(0x172539ff));
    let mut group = Node::new("Rectangle", None);
    for index in 0..20 {
        let mut rectangle = Node::new("Rectangle", None);
        for (name, value) in [
            ("x", 3.0 + f64::from(index % 8) * 5.125),
            ("y", 3.0 + f64::from(index / 8) * 6.125),
            ("width", 5.75),
            ("height", 6.5),
        ] {
            rectangle.write_input(name, Length(value));
        }
        let tint = [0xf28b52ff, 0x44b48bff, 0x678ae4ff][index as usize % 3];
        rectangle.write_input("background", Color(tint));
        group.push_child(rectangle);
    }
    window.push_child(group);

    let mut row = Node::new("HorizontalLayout", None);
    for (name, value) in [("y", 32.0), ("height", 12.0), ("padding", 3.0)] {
        row.write_input(name, Length(value));
    }
    for _ in 0..9 {
        let mut rectangle = Node::new("Rectangle", None);
        rectangle.write_input("background", Color(0x9467ccff));
        row.push_child(rectangle);
    }
    window.push_child(row);

    for (scale, z) in [(1.0, 0.0), (1.5, 1.0), (2.0, -1.0)] {
        window.children_mut()[0].children_mut()[0].write_input("z", z);
        let mut actual = None;
        let sample = update_profile::measure(|| {
            actual = Some(compositor.snapshot(&window, 192, 128, scale, &input));
        })
        .ok_or("missing compositor profile")?;
        let actual = actual.ok_or("missing compositor frame")??;
        let expected = palette.snapshot(&window, 192, 128, scale, &input)?;
        assert_eq!(actual.layout, expected.layout);
        assert_eq!(sample.quad_batches, 1);
        assert_eq!(compositor.rectangle_palette_uploads(), 0);
        assert!(palette.rectangle_palette_uploads() > 0);
        for (index, (actual, expected)) in actual.rgba.iter().zip(expected.rgba.iter()).enumerate()
        {
            assert!(
                actual.abs_diff(*expected) <= 1,
                "scale {scale}, channel {index}: {actual} vs {expected}"
            );
        }
    }
    Ok(())
}

#[test]
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn mixed_label_styles_batch_in_paint_order() {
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
    let colors = [0xf05139cc, 0x70db57bb, 0x7394f4aa];
    for index in 0..9 {
        let mut label = Node::new("Label", None);
        for (name, value) in [
            ("x", 4.125 + index as f64 * 24.0),
            ("y", 5.125),
            ("width", 20.0),
            ("height", 10.25),
            ("font-size", 10.0),
        ] {
            label.write_input(name, Length(value));
        }
        label.write_input("text", "W".to_owned());
        label.write_input("color", Color(colors[index % 3]));
        label.write_input("horizontal-alignment", TextHorizontalAlignment::Center);
        scene.push_child(label);
    }

    for overlap in [false, true] {
        if overlap {
            // This label must stay above the green label drawn before it.
            scene.children_mut()[3].write_input("x", Length(28.125));
        }
        renderer.set_display_batching_enabled(true);
        let before = renderer.display_batch_stats();
        let batched = renderer.snapshot(&scene, 440, 48, 2.0, &input).unwrap();
        let after = renderer.display_batch_stats();
        if !overlap {
            assert_eq!(after.glyph_batches - before.glyph_batches, 3);
            assert_eq!(after.text_runs - before.text_runs, 9);
        }
        renderer.set_display_batching_enabled(false);
        let direct = renderer.snapshot(&scene, 440, 48, 2.0, &input).unwrap();
        assert_same_pixels(&batched, &direct);
        if overlap {
            scene.children_mut().swap(1, 3);
            let reversed = renderer.snapshot(&scene, 440, 48, 2.0, &input).unwrap();
            assert_ne!(direct.rgba, reversed.rgba);
        }
    }
}

#[test]
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn outline_labels_batch_around_clipped_labels_with_matching_pixels() {
    use xrack_runtime::{Color, Length, Node, TextHorizontalAlignment, TextVerticalAlignment};

    let mut renderer = pollster::block_on(Renderer::with_text(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
        xrack_renderer_wgpu::TextSystem::bundled_only(),
    ))
    .unwrap();
    let mut scene = Node::new("Window", None);
    scene.set_embedded_fonts(BundledFontsDemo::new().render().common.fonts);
    scene.write_input("default-font-family", "XRack Demo".to_owned());
    for (x, width) in [(4.0, 20.0), (28.0, 4.0), (52.0, 20.0), (76.0, 20.0)] {
        let mut label = Node::new("Label", None);
        for (name, value) in [
            ("x", x),
            ("y", 4.0),
            ("width", width),
            ("height", 24.0),
            ("font-size", 8.0),
        ] {
            label.write_input(name, Length(value));
        }
        label.write_input("horizontal-alignment", TextHorizontalAlignment::Center);
        label.write_input("vertical-alignment", TextVerticalAlignment::Center);
        label.write_input("color", Color(0x70db_57cc));
        label.write_input("text", "WW".to_owned());
        scene.push_child(label);
    }
    let input = Interaction::default();
    for (x, runs) in [(76.0, 3), (28.0, 2)] {
        for (scale, shift) in [
            (1.0, 0.0),
            (1.25, 0.0),
            (2.0, 0.0),
            (1.3, 0.125),
            (2.0, 0.125),
        ] {
            for (label, x) in scene.children_mut().iter_mut().zip([4.0, 28.0, 52.0, x]) {
                label.write_input("x", Length(x + shift));
            }
            let (width, height) = ((100.0 * scale) as u32, (32.0 * scale) as u32);
            renderer.set_display_batching_enabled(true);
            let before = renderer.display_batch_stats();
            let batched = renderer
                .snapshot(&scene, width, height, scale, &input)
                .unwrap();
            let after = renderer.display_batch_stats();
            assert_eq!(
                after.glyph_batches - before.glyph_batches,
                1,
                "scale {scale}, shift {shift}, x {x}"
            );
            assert_eq!(
                after.text_runs - before.text_runs,
                runs,
                "scale {scale}, shift {shift}, x {x}"
            );
            renderer.set_display_batching_enabled(false);
            let direct = renderer
                .snapshot(&scene, width, height, scale, &input)
                .unwrap();
            assert_same_pixels(&batched, &direct);
        }
    }
}

#[test]
fn window_batches_opaque_rectangles_and_pngs_in_paint_order() {
    use xrack_runtime::{Color, Image, ImageFormat, Length, LoadedImage, Node};

    let gpu = test_device().unwrap();
    let mut native = Renderer::with_device(gpu.clone()).unwrap();
    let mut canvas = Renderer::with_device(gpu).unwrap();
    canvas.set_cached_layer_compositing_enabled(false);
    let input = Interaction::default();
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0x241e_34ff));
    let mut grid = Node::new("Rectangle", None);
    grid.write_input("width", Length(76.0));
    grid.write_input("height", Length(96.0));
    grid.write_input("clip", true);
    let sources = [ALPHA_TEST_RED_PNG, ALPHA_TEST_BLUE_PNG]
        .map(|bytes| Image::Loaded(LoadedImage::new(ImageFormat::Png, bytes.into(), [3, 5])));
    for index in 0..80 {
        let mut cell = Node::new("Rectangle", None);
        for (property, value) in [
            ("x", (index % 8 * 9) as f64 - 3.0),
            ("y", (index / 8 * 9) as f64),
            ("width", 13.0),
            ("height", 15.0),
        ] {
            cell.write_input(property, Length(value));
        }
        cell.write_input("z", ((index % 3) as i64));
        let mut solid = Node::new("Rectangle", None);
        let mut image = Node::new("Image", None);
        for node in [&mut solid, &mut image] {
            node.write_input("width", Length(9.0));
            node.write_input("height", Length(15.0));
        }
        solid.write_input("background", Color(0x7092_b4ff));
        image.write_input("x", Length(4.0));
        image.write_input("source", sources[index % 2].clone());
        cell.extend_children([solid, image]);
        grid.push_child(cell);
    }
    scene.push_child(grid);

    for (scale, y, image_y) in [(1.0, 0.0, 0.0), (2.0, -4.0, 0.0), (2.0, 0.0, 0.25)] {
        scene.children_mut()[0].write_input("y", Length(y));
        scene.children_mut()[0].children_mut()[0].children_mut()[1]
            .write_input("y", Length(image_y));
        let [width, height] = [90, 108].map(|extent| (extent as f32 * scale) as u32);
        let before = native.display_batch_stats();
        let mut actual = None;
        let work = xrack_runtime::update_profile::measure(|| {
            actual = Some(
                native
                    .snapshot(&scene, width, height, scale, &input)
                    .unwrap(),
            );
        })
        .unwrap();
        let after = native.display_batch_stats();
        if image_y == 0.0 {
            assert_eq!(after.image_batches - before.image_batches, 1);
            assert_eq!(after.images - before.images, 80);
            assert_eq!(work.vertex_bytes, 160 * 9 * size_of::<f32>());
        } else {
            assert_ne!(work.vertex_bytes, 160 * 9 * size_of::<f32>());
        }
        let expected = canvas
            .snapshot(&scene, width, height, scale, &input)
            .unwrap();
        let actual = actual.unwrap();
        assert_eq!(actual.layout, expected.layout);
        for (offset, (&actual, &expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            assert!(
                actual.abs_diff(expected) <= 1,
                "scale={scale}, channel {offset}: {actual} vs {expected}"
            );
        }
    }
}

#[test]
fn color_quads_apply_source_alpha_once_for_straight_and_premultiplied_textures()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_renderer_wgpu::painter::{
        Canvas, Color, ImageFlags, Quad, imgref::Img, renderer::WGPURenderer, rgb::RGBA8,
    };
    let renderer = test_renderer()?;
    let mut canvas = Canvas::new(WGPURenderer::new(
        renderer.device.clone(),
        renderer.queue.clone(),
    ))?;
    let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Alpha convention for atlas quads"),
        size: wgpu::Extent3d {
            width: 64,
            height: 8,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    canvas.set_size(64, 8, 1.);
    canvas.clear_rect(0, 0, 64, 8, Color::rgba(0, 0, 0, 0));
    // Test the generic shader, the nearest-filtered variant and the
    // compact instance stream without depending on a particular adapter.
    for (row, sampler) in [ImageFlags::empty(), ImageFlags::NEAREST]
        .into_iter()
        .enumerate()
    {
        for (column, flags, level) in [
            (0, sampler, 255),
            (2, sampler | ImageFlags::PREMULTIPLIED, 128),
        ] {
            let pixels = [RGBA8::new(level, 0, level, 128)];
            let image = canvas.create_image(Img::new(&pixels[..], 1, 1), flags)?;
            for (offset, count) in [1, 64].into_iter().enumerate() {
                let y = (row * 4 + column + offset) as f32;
                let dx = 64. / count as f32;
                let quads = (0..count)
                    .map(|x| Quad {
                        x0: x as f32 * dx,
                        y0: y,
                        x1: (x + 1) as f32 * dx,
                        y1: y + 1.,
                        s0: 0.5,
                        t0: 0.5,
                        s1: 0.5,
                        t1: 0.5,
                    })
                    .collect::<Vec<_>>();
                canvas.draw_image_quads(image, &quads, &[]);
            }
        }
    }
    renderer.queue.submit(canvas.flush_to_output(&target));
    let pixels = gpu_readback::read_texture(&renderer, &target)?;
    for (i, texel) in pixels.chunks_exact(4).enumerate() {
        assert_eq!(texel, [128, 0, 128, 128], "at ({}, {})", i % 64, i / 64);
    }
    Ok(())
}

#[test]
fn distinct_pngs_share_an_image_batch_without_changing_pixels() {
    use xrack_runtime::{
        Color, Image, ImageFit, ImageFormat, ImageHorizontalAlignment, ImageRendering,
        ImageVerticalAlignment, Length, LoadedImage, Node, Orientation,
    };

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
    // Keep the differently sampled image outside the linear batch.
    scene.children_mut()[2].write_input("image-rendering", ImageRendering::Pixelated);
    let input = Interaction::default();
    let compare = |renderer: &mut Renderer,
                   scene: &Node,
                   input: &Interaction,
                   [width, height]: [u32; 2],
                   quads: u64| {
        let before = renderer.display_batch_stats();
        renderer.set_display_batching_enabled(true);
        let batched = renderer.snapshot(scene, width, height, 2.0, input).unwrap();
        let after = renderer.display_batch_stats();
        assert_eq!(
            after.image_batches - before.image_batches,
            u64::from(quads > 0)
        );
        assert_eq!(after.images - before.images, quads);
        renderer.set_display_batching_enabled(false);
        let direct = renderer.snapshot(scene, width, height, 2.0, input).unwrap();
        assert_eq!(batched.layout, direct.layout);
        assert_same_pixels(&batched, &direct);
        batched
    };
    for x in [3.0, 2.0] {
        scene.children_mut()[0].write_input("x", Length(x));
        compare(&mut renderer, &scene, &input, [56, 40], 2);
    }

    // Window instancing should keep the blending order when translucent
    // images move and overlap, including the first column at the window clip.
    let mut moving = scene.clone();
    moving.set_children(
        (0..80)
            .map(|index| {
                let mut image = scene.children[index % 2].clone();
                image.write_input("x", Length((index % 10 * 7) as f64 - 2.0));
                image.write_input("y", Length((index / 10 * 11) as f64 + 1.0));
                image.write_input("z", ((index % 3) as i64));
                image
            })
            .collect(),
    );
    let mut compositor = Renderer::with_device(gpu.clone()).unwrap();
    let mut direct = Renderer::with_device(gpu.clone()).unwrap();
    direct.set_display_batching_enabled(false);
    direct.set_opacity_atlas_enabled(false);
    for (frame, (scale, shift, clipped)) in [
        (1.0, 0.0, false),
        (2.0, 0.0, false),
        (1.0, 0.31, false),
        (1.25, 0.21, false),
        (2.0, 0.18, false),
        (2.0, 0.27, false),
        (2.0, 0.16, true),
    ]
    .into_iter()
    .enumerate()
    {
        for (index, image) in moving.children_mut().iter_mut().enumerate() {
            if index % 10 != 0 || clipped {
                let x = (index % 10 * 7) as f64 - 2.0 + shift;
                let y = (index / 10 * 11) as f64 + 1.0 + shift * 0.8;
                image.write_input("x", Length(x));
                image.write_input("y", Length(y));
            }
            image.write_input("opacity", [0.35, 0.59, 0.82, 1.0][(index + frame) % 4]);
        }
        let width = (72.0 * scale) as u32;
        let height = (96.0 * scale) as u32;
        let before = compositor.display_batch_stats();
        let actual = compositor
            .snapshot(&moving, width, height, scale, &input)
            .unwrap();
        let after = compositor.display_batch_stats();
        assert_eq!(
            after.image_batches - before.image_batches,
            1,
            "scale={scale}, shift={shift}"
        );
        assert_eq!(after.images - before.images, 80);
        let expected = direct
            .snapshot(&moving, width, height, scale, &input)
            .unwrap();
        assert_eq!(actual.layout, expected.layout);
        // Fractional coverage and two overlapping RGBA8 blends can each
        // contribute one unit of rounding.
        let tolerance = if shift == 0.0 { 1 } else { 2 };
        for (index, (actual, expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            let delta = actual.abs_diff(*expected);
            assert!(
                delta <= tolerance,
                "scale={scale}, shift={shift}, clipped={clipped}, pixel ({}, {}), channel {}: {actual} vs {expected}",
                index / 4 % width as usize,
                index / 4 / width as usize,
                index % 4
            );
        }
    }

    // An inactive conditional slot is retained in the scene for routing.
    let mut sparse = scene.clone();
    sparse.insert_child(1, Node::hidden());
    compare(&mut renderer, &sparse, &input, [56, 40], 2);

    let mut aligned = scene.clone();
    aligned.children_mut()[0].write_input("width", Length(12.0));
    aligned.children_mut()[0].write_input("horizontal-alignment", ImageHorizontalAlignment::Right);
    aligned.children_mut()[1].write_input("height", Length(18.0));
    aligned.children_mut()[1].write_input("vertical-alignment", ImageVerticalAlignment::Bottom);
    for image in &mut aligned.children_mut()[..2] {
        image.write_input("image-fit", ImageFit::Contain);
    }
    let original = compare(&mut renderer, &scene, &input, [56, 40], 2);
    let fitted = compare(&mut renderer, &aligned, &input, [56, 40], 2);
    assert_ne!(original.rgba, fitted.rgba);

    let mut grouped = scene.clone();
    for child in grouped.children_mut() {
        let mut cell = Node::new("Rectangle", None);
        cell.write_input("width", Length(28.0));
        cell.write_input("height", Length(20.0));
        cell.push_child(child.clone());
        let mut wrapper = cell.clone();
        wrapper.set_children(vec![cell]);
        *child = wrapper;
    }
    compare(&mut renderer, &grouped, &input, [56, 40], 2);

    // Reject the second group after finding its first image. The first
    // group's queued image must keep its place and the second must paint once.
    let mut decoration = Node::new("Rectangle", None);
    decoration.write_input("x", Length(6.0));
    decoration.write_input("y", Length(8.0));
    decoration.write_input("width", Length(10.0));
    decoration.write_input("height", Length(4.0));
    decoration.write_input("border-width", Length(1.0));
    decoration.write_input("background", Color(0x40eb_65a0));
    grouped.children_mut()[1].push_child(decoration);
    compare(&mut renderer, &grouped, &input, [56, 40], 0);

    let mut mixed = scene.clone();
    for (index, child) in mixed.children_mut().iter_mut().enumerate() {
        let mut cell = Node::new("Rectangle", None);
        cell.write_input("x", Length(index as f64 * 18.0));
        cell.write_input("width", Length(16.0));
        cell.write_input("height", Length(20.0));
        let mut background = Node::new("Rectangle", None);
        background.write_input("width", Length(16.0));
        background.write_input("height", Length(20.0));
        background.write_input("background", Color(0x38b1_a9aa));
        let mut image = child.clone();
        image.write_input("x", Length(3.0));
        cell.set_children(vec![background, image]);
        *child = cell;
    }
    compare(&mut renderer, &mixed, &input, [108, 40], 2);
    let mut two_rows = mixed.clone();
    two_rows.truncate_children(2);
    for child in &mixed.children[..2] {
        let mut next_row = child.clone();
        next_row.write_input("y", Length(20.0));
        two_rows.push_child(next_row);
    }
    compare(&mut renderer, &two_rows, &input, [108, 80], 4);

    let mut labeled = two_rows.clone();
    for cell in labeled.children_mut() {
        let mut label = Node::new("Label", None);
        for (name, value) in [
            ("x", 2.0),
            ("y", 9.0),
            ("width", 11.0),
            ("height", 8.0),
            ("font-size", 7.0),
        ] {
            label.write_input(name, Length(value));
        }
        label.write_input("text", "A clipped title".to_owned());
        label.write_input("color", Color(0xffe3_73ff));
        cell.push_child(label);
    }
    compare(&mut renderer, &labeled, &input, [108, 80], 4);
    let mut fractional = labeled.clone();
    for (index, cell) in fractional.children_mut().iter_mut().enumerate() {
        let x = (index % 2) as f64 * 18.0 + if index % 2 == 0 { 0.125 } else { 0.0 };
        cell.write_input("x", Length(x));
    }
    // At 2×, quarter-pixel edges miss the AA fringe.
    compare(&mut renderer, &fractional, &input, [108, 80], 4);

    let mut coverage = Renderer::with_device(gpu.clone()).unwrap();
    let mut coverage_direct = Renderer::with_device(gpu.clone()).unwrap();
    coverage_direct.set_display_batching_enabled(false);
    for (phase, (scale, [shift_x, shift_y])) in [
        (2.0, [0.25, 0.25]),
        (2.0, [0.268, 0.234]),
        (2.0, [0.21, 0.281]),
        (1.0, [0.5, 0.5]),
        (1.25, [0.421875, 0.3]),
    ]
    .into_iter()
    .enumerate()
    {
        for (index, cell) in fractional.children_mut().iter_mut().enumerate() {
            let x = (index % 2) as f64 * 18.0 + shift_x;
            let y = (index / 2) as f64 * 20.0 + shift_y;
            cell.write_input("x", Length(x));
            cell.write_input("y", Length(y));
        }
        if phase == 2 {
            fractional.children_mut()[1].write_input("x", Length(5.268));
        }
        let width = (54.0 * scale) as u32;
        let height = (42.0 * scale) as u32;
        let before = coverage.display_batch_stats();
        let actual = coverage
            .snapshot(&fractional, width, height, scale, &input)
            .unwrap();
        let after = coverage.display_batch_stats();
        if phase != 2 {
            assert_eq!(
                after.image_batches - before.image_batches,
                1,
                "phase {phase}"
            );
            assert_eq!(after.images - before.images, 4, "phase {phase}");
        }
        let expected = coverage_direct
            .snapshot(&fractional, width, height, scale, &input)
            .unwrap();
        assert_eq!(expected.layout, actual.layout);
        for (index, (actual, expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            assert!(
                actual.abs_diff(*expected) <= 1,
                "phase {phase}, pixel ({}, {}), channel {}: {actual} vs {expected}",
                index / 4 % width as usize,
                index / 4 / width as usize,
                index % 4
            );
        }
        let repeated = coverage
            .snapshot(&fractional, width, height, scale, &input)
            .unwrap();
        assert_same_pixels(&actual, &repeated);
        if phase == 1 {
            let mut changed = fractional.clone();
            let image = Image::Loaded(LoadedImage::new(
                ImageFormat::Png,
                ALPHA_TEST_RED_PNG.to_vec(),
                [3, 5],
            ));
            changed.children_mut()[1].children_mut()[1].write_input("source", image);
            let revised = coverage
                .snapshot(&changed, width, height, scale, &input)
                .unwrap();
            assert_ne!(revised.rgba, actual.rgba);
            let expected = coverage_direct
                .snapshot(&changed, width, height, scale, &input)
                .unwrap();
            for (actual, expected) in revised.rgba.iter().zip(&expected.rgba) {
                assert!(actual.abs_diff(*expected) <= 1);
            }
            let restored = coverage
                .snapshot(&fractional, width, height, scale, &input)
                .unwrap();
            assert_same_pixels(&actual, &restored);
        }
    }
    labeled.truncate_children(2);
    labeled.children_mut()[1].write_input("x", Length(6.0));
    compare(&mut renderer, &labeled, &input, [108, 40], 0);

    // The second cell's background now covers part of the first image.
    mixed.children_mut()[1].write_input("x", Length(6.0));
    compare(&mut renderer, &mixed, &input, [108, 40], 0);

    let mut scrolled = scene.clone();
    let mut view = Node::new("Flickable", None);
    for (name, length) in [
        ("x", 3.0),
        ("y", 4.0),
        ("width", 28.0),
        ("height", 12.0),
        ("content-height", 48.0),
    ] {
        view.write_input(name, Length(length));
    }
    view.set_children(scrolled.take_children().unwrap());
    view.children_mut()[0].write_input("width", Length(12.0));
    view.children_mut()[0].write_input("image-fit", ImageFit::Cover);
    scrolled.push_child(view);
    let mut scroll_input = Interaction::default();
    let mut frame = compare(&mut renderer, &scrolled, &scroll_input, [72, 48], 2);
    for (offset, quads) in [(4.0, 2), (5.5, 2), (5.25, 0)] {
        assert!(scroll_input.accessibility_scroll_to(
            &frame.layout,
            &[0],
            Orientation::Vertical,
            offset
        ));
        let next = compare(&mut renderer, &scrolled, &scroll_input, [72, 48], quads);
        assert_ne!(frame.rgba, next.rgba);
        frame = next;
    }

    // A scaled subtree has a projected ancestor clip as well as a different
    // canvas transform. The PNGs align to device pixels in both axes.
    let mut grid = Node::new("Rectangle", None);
    for (name, length) in [
        ("x", 3.0),
        ("y", 2.0),
        ("width", 28.0),
        ("height", 20.0),
        ("transform-origin-x", 0.0),
        ("transform-origin-y", 0.0),
    ] {
        grid.write_input(name, Length(length));
    }
    grid.write_input("transform-scale-x", 2.0_f64);
    grid.write_input("transform-scale-y", 1.5_f64);
    grid.set_children(scene.take_children().unwrap());
    scene.push_child(grid);
    let square = compare(&mut renderer, &scene, &input, [128, 72], 2);

    scene.children_mut()[0].write_input("clip", true);
    scene.children_mut()[0].write_input("border-radius", Length(10.0));
    let rounded = compare(&mut renderer, &scene, &input, [128, 72], 2);
    assert_ne!(square.rgba, rounded.rgba);

    // Fractional device edges and rotated parents keep the path painter's AA.
    scene.children_mut()[0].write_input("x", Length(3.25));
    compare(&mut renderer, &scene, &input, [128, 72], 0);
    scene.children_mut()[0].write_input("transform-rotation", 20.0_f64);
    compare(&mut renderer, &scene, &input, [128, 72], 0);

    // A larger image-only group can submit the atlas as instances. The
    // overlapping alpha edges, clip, and sibling order must still match.
    const INSTANCES: usize = 64;
    let grid = &mut scene.children_mut()[0];
    grid.remove_input("transform-rotation");
    grid.remove_input("border-radius");
    grid.write_input("width", Length(64.0));
    grid.write_input("height", Length(84.0));
    let templates = grid.children[..2].to_vec();
    grid.set_children(
        (0..INSTANCES)
            .map(|index| {
                let mut image = templates[index % 2].clone();
                image.write_input("x", Length((index % 8 * 8) as f64));
                image.write_input("y", Length((index / 8 * 10) as f64));
                image.write_input("z", ((INSTANCES - index) as f64));
                image
            })
            .collect(),
    );
    let full_upload = INSTANCES * 9 * size_of::<f32>();
    for (x, upload) in [
        (3.0, Some(full_upload)),
        (3.0, Some(0)),
        (3.25, None),
        (7.0, Some(full_upload)),
    ] {
        scene.children_mut()[0].write_input("x", Length(x));
        renderer.set_display_batching_enabled(true);
        renderer.set_cached_layer_compositing_enabled(true);
        let mut actual = None;
        let work = xrack_runtime::update_profile::measure(|| {
            actual = Some(renderer.snapshot(&scene, 276, 266, 2.0, &input).unwrap());
        })
        .unwrap();
        if let Some(upload) = upload {
            assert_eq!(work.quad_batches, 1, "x={x}");
            assert_eq!(work.vertex_bytes, upload, "x={x}");
        } else {
            assert_ne!(work.vertex_bytes, full_upload, "x={x}");
        }
        renderer.set_cached_layer_compositing_enabled(false);
        let expected = renderer.snapshot(&scene, 276, 266, 2.0, &input).unwrap();
        let actual = actual.unwrap();
        assert_eq!(actual.layout, expected.layout);
        for (offset, (actual, expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            assert!(
                actual.abs_diff(*expected) <= 1,
                "x={x} channel {offset}: {actual} vs {expected}"
            );
        }
    }

    let mut view = Node::new("Flickable", None);
    for (name, length) in [
        ("x", 3.0),
        ("y", 4.0),
        ("width", 66.0),
        ("height", 83.0),
        ("content-height", 120.0),
        ("transform-origin-x", 0.0),
        ("transform-origin-y", 0.0),
    ] {
        view.write_input(name, Length(length));
    }
    view.write_input("transform-scale", 1.0_f64);
    for index in 0..96 {
        let mut cell = Node::new("Rectangle", None);
        for (name, length) in [
            ("x", (index % 8 * 8) as f64),
            ("y", (index / 8 * 8) as f64),
            ("width", 10.0),
            ("height", 16.0),
        ] {
            cell.write_input(name, Length(length));
        }
        cell.write_input("z", ((96 - index) as f64));
        let mut image = templates[index % 2].clone();
        image.remove_input("x");
        image.remove_input("y");
        if index % 3 == 0 {
            let mut group = Node::new("Rectangle", None);
            group.write_input("width", Length(10.0));
            group.write_input("height", Length(16.0));
            group.push_child(image);
            cell.push_child(group);
        } else {
            cell.push_child(image);
        }
        view.push_child(cell);
    }
    scene.children_mut()[0] = view;
    let mut scroll_input = Interaction::default();
    let mut layout = renderer.layout_with_input(&scene, Size::new(72.0, 92.0), &scroll_input);
    let retained = renderer
        .device
        .features()
        .contains(wgpu::Features::IMMEDIATES);
    for (offset, native, edited, reused) in [
        (0.0, true, false, false),
        (7.0, true, false, false),
        (7.25, false, false, false),
        (12.0, true, false, true),
        (14.0, true, true, false),
        (16.0, true, false, false),
        (18.0, true, false, true),
    ] {
        if edited {
            scene.children_mut()[0].children_mut()[67].children_mut()[0] = templates[0].clone();
            let image = &mut scene.children_mut()[0].children_mut()[67].children_mut()[0];
            image.remove_input("x");
            image.remove_input("y");
        }
        if offset > 0.0 {
            assert!(scroll_input.accessibility_scroll_to(
                &layout,
                &[0],
                Orientation::Vertical,
                offset
            ));
        }
        renderer.set_cached_layer_compositing_enabled(true);
        let before = renderer.display_batch_stats();
        let mut actual = None;
        let work = xrack_runtime::update_profile::measure(|| {
            actual = Some(
                renderer
                    .snapshot(&scene, 144, 184, 2.0, &scroll_input)
                    .unwrap(),
            );
        })
        .unwrap();
        let images = (renderer.display_batch_stats().images - before.images) as usize;
        let expected_bytes = if retained && reused {
            0
        } else {
            images * 9 * size_of::<f32>()
        };
        assert_eq!(
            images >= INSTANCES && work.vertex_bytes == expected_bytes,
            native,
            "offset={offset}, images={images}, vertex bytes={}",
            work.vertex_bytes
        );
        renderer.set_cached_layer_compositing_enabled(false);
        let expected = renderer
            .snapshot(&scene, 144, 184, 2.0, &scroll_input)
            .unwrap();
        let actual = actual.unwrap();
        assert_eq!(actual.layout, expected.layout);
        assert_composite(
            software_vulkan(&renderer),
            &actual.rgba,
            &expected.rgba,
            1,
            format_args!("PNG scroll at {offset}"),
        );
        layout = actual.layout;
    }

    // A caller can submit a different clip with the same scene snapshot.
    let image = &mut layout.children[0].children[16].children[0];
    image.clip = image.clip.intersect(xrack_layout::Rect::new(
        image.bounds.x,
        image.bounds.y,
        4.5,
        image.bounds.height,
    ));
    let expected = renderer
        .snapshot_prepared(&scene, layout.clone(), 144, 184, 2.0, &scroll_input)
        .unwrap();
    renderer.set_cached_layer_compositing_enabled(true);
    let actual = renderer
        .snapshot_prepared(&scene, layout, 144, 184, 2.0, &scroll_input)
        .unwrap();
    assert!(
        actual
            .rgba
            .iter()
            .zip(&expected.rgba)
            .all(|(actual, expected)| actual.abs_diff(*expected) <= 1),
        "the supplied clip must invalidate the retained batch",
    );

    for (index, cell) in scene.children_mut()[0]
        .children_mut()
        .iter_mut()
        .enumerate()
    {
        let tint = if index % 2 == 0 {
            Color(0x73a9_c58c)
        } else {
            Color(0x2d62_9aff)
        };
        cell.write_input("background", tint);
    }
    let mut reference = Renderer::with_device(gpu).unwrap();
    reference.set_cached_layer_compositing_enabled(false);
    let mut layout = renderer.layout_with_input(&scene, Size::new(72.0, 92.0), &scroll_input);
    for (offset, expected_upload) in [(20.0, None), (22.0, Some(192)), (24.0, Some(0))] {
        assert!(
            scroll_input.accessibility_scroll_to(&layout, &[0], Orientation::Vertical, offset,)
        );
        renderer.set_cached_layer_compositing_enabled(true);
        let before = renderer.display_batch_stats().images;
        let mut actual = None;
        let work = xrack_runtime::update_profile::measure(|| {
            actual = Some(
                renderer
                    .snapshot(&scene, 144, 184, 2.0, &scroll_input)
                    .unwrap(),
            );
        })
        .unwrap();
        if let Some(quads) = expected_upload.filter(|_| retained) {
            assert_eq!(renderer.display_batch_stats().images - before, 96);
            assert_eq!(work.quad_batches, 1);
            assert_eq!(work.vertex_bytes, quads * 9 * size_of::<f32>());
        }
        let expected = reference
            .snapshot(&scene, 144, 184, 2.0, &scroll_input)
            .unwrap();
        let actual = actual.unwrap();
        assert_eq!(actual.layout, expected.layout);
        for (channel, (actual, expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            assert!(
                actual.abs_diff(*expected) <= 1,
                "colored cells scroll={offset}, channel {channel}: {actual} vs {expected}",
            );
        }
        layout = actual.layout;
    }

    // Surround the scrolling grid with layers on both sides in paint order.
    for (x, y, width, height, z, tint) in [
        (0.0, 0.0, 72.0, 92.0, -1.0, Color(0x4356_6aff)),
        (56.0, 8.0, 16.0, 64.0, 1.0, Color(0xe9cd_8c80)),
    ] {
        let mut panel = Node::new("Rectangle", None);
        for (name, value) in [("x", x), ("y", y), ("width", width), ("height", height)] {
            panel.write_input(name, Length(value));
        }
        panel.write_input("z", z);
        panel.write_input("background", tint);
        scene.push_child(panel);
    }
    let mut title = Node::new("Label", None);
    title.write_input("width", Length(70.0));
    title.write_input("height", Length(20.0));
    title.write_input("z", 2.0_f64);
    title.write_input("text", "Images".to_owned());
    scene.push_child(title);
    for offset in [26.0, 28.0, 30.0, 32.0, 34.0, 35.0, 36.0, 37.0] {
        if offset == 35.0 {
            let mut wrapper = Node::new("Rectangle", None);
            wrapper.write_input("width", Length(72.0));
            wrapper.write_input("height", Length(92.0));
            wrapper.set_children(scene.take_children().unwrap());
            scene.push_child(wrapper);
            layout = renderer.layout_with_input(&scene, Size::new(72.0, 92.0), &scroll_input);
        }
        let path: &[usize] = if offset >= 35.0 { &[0, 0] } else { &[0] };
        assert!(scroll_input.accessibility_scroll_to(&layout, path, Orientation::Vertical, offset));
        let before = renderer.display_batch_stats().images;
        let mut actual = None;
        let work = xrack_runtime::update_profile::measure(|| {
            actual = Some(
                renderer
                    .snapshot(&scene, 144, 184, 2.0, &scroll_input)
                    .unwrap(),
            );
        })
        .unwrap();
        if retained && matches!(offset, 34.0 | 37.0) {
            assert_eq!(renderer.display_batch_stats().images - before, 96);
            assert_eq!(work.vertex_bytes, 0);
        }
        let expected = reference
            .snapshot(&scene, 144, 184, 2.0, &scroll_input)
            .unwrap();
        let actual = actual.unwrap();
        assert_eq!(actual.layout, expected.layout);
        assert!(
            actual
                .rgba
                .iter()
                .zip(&expected.rgba)
                .all(|(actual, expected)| actual.abs_diff(*expected) <= 1),
            "window layers must preserve paint order at scroll={offset}"
        );
        layout = actual.layout;
    }

    for (offset, underneath) in [(28.0, false), (29.0, false), (30.0, true), (31.0, true)] {
        let title = &mut scene.children_mut()[0].children_mut()[3];
        title.write_input("text", format!("Images {offset}"));
        title.write_input("z", if underneath { -0.5_f64 } else { 2.0 });
        assert!(scroll_input.accessibility_scroll_to(
            &layout,
            &[0, 0],
            Orientation::Vertical,
            offset,
        ));
        let before = renderer.display_batch_stats().images;
        let mut actual = None;
        let work = xrack_runtime::update_profile::measure(|| {
            actual = Some(
                renderer
                    .snapshot(&scene, 144, 184, 2.0, &scroll_input)
                    .unwrap(),
            );
        })
        .unwrap();
        if retained {
            assert_eq!(renderer.display_batch_stats().images - before, 96);
            if offset == 29.0 {
                assert_eq!(work.vertex_bytes, 0);
            }
        }
        let expected = reference
            .snapshot(&scene, 144, 184, 2.0, &scroll_input)
            .unwrap();
        let actual = actual.unwrap();
        assert_eq!(actual.layout, expected.layout);
        for (channel, (actual, expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            assert!(
                actual.abs_diff(*expected) <= 1,
                "changing title underneath={underneath}, scroll={offset}, channel {channel}",
            );
        }
        layout = actual.layout;
    }

    let left = scene.children[0].children[0].clone();
    let mut right = left.clone();
    right.write_input("x", Length(56.0));
    right.write_input("y", Length(10.0));
    right.children_mut()[26].write_input("background", Color(0xba2e_4f93));
    let mut divider = Node::new("Rectangle", None);
    for (name, value) in [("x", 60.0), ("width", 6.0), ("height", 96.0)] {
        divider.write_input(name, Length(value));
    }
    divider.write_input("background", Color(0x172f_5eff));
    let mut window = Node::new("Window", None);
    window.write_input("background", Color(0xe5ea_f4ff));
    window.extend_children([left, divider, right]);
    let mut input = Interaction::default();
    let mut layout = renderer.layout_with_input(&window, Size::new(128.0, 96.0), &input);
    for (frame, (index, offset)) in [
        (0, 0.0),
        (0, 5.0),
        (2, 7.0),
        (0, 11.0),
        (2, 18.0),
        (0, 11.25),
        (0, 14.0),
        (2, 18.25),
        (2, 22.0),
        (0, 16.0),
    ]
    .into_iter()
    .enumerate()
    {
        if frame == 9 {
            let source = templates[1].properties.get("source").unwrap().to_input();
            window.children_mut()[0].children_mut()[26].children_mut()[0]
                .write_input("source", source);
        }
        if frame != 0 {
            assert!(input.accessibility_scroll_to(
                &layout,
                &[index],
                Orientation::Vertical,
                offset
            ));
        }
        let before = renderer.display_batch_stats().images;
        let mut actual = None;
        let work = xrack_runtime::update_profile::measure(|| {
            actual = Some(renderer.snapshot(&window, 256, 192, 2.0, &input).unwrap());
        })
        .unwrap();
        if retained && matches!(frame, 2 | 3 | 4) {
            assert_eq!(renderer.display_batch_stats().images - before, 192);
            assert_eq!(work.vertex_bytes, 0, "one pane scrolled on frame {frame}");
        }
        if retained && matches!(frame, 6 | 8) {
            assert_eq!(renderer.display_batch_stats().images - before, 192);
            assert!(
                work.geometry_reuses >= 2,
                "panes lost their buffers on frame {frame}"
            );
        }
        if retained && matches!(frame, 5 | 7 | 9) {
            assert!(
                work.geometry_reuses >= 1,
                "stable pane lost its buffer on frame {frame}"
            );
            assert_eq!(work.gpu_submissions, if frame == 7 { 1 } else { 2 });
        }
        let expected = reference.snapshot(&window, 256, 192, 2.0, &input).unwrap();
        let actual = actual.unwrap();
        assert_eq!(actual.layout, expected.layout);
        assert_composite_stages(
            software_vulkan(&renderer),
            &actual.rgba,
            &expected.rgba,
            1,
            2,
            format_args!("split view frame {frame}"),
        );
        layout = actual.layout;
    }
}

#[test]
fn compositor_batches_pixel_aligned_opacity_groups_without_cache_hints()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node, update_profile};

    let gpu = test_device()?;
    let mut batched = Renderer::with_device(gpu.clone())?;
    let mut separate = Renderer::with_device(gpu)?;
    separate.set_cached_layer_compositing_enabled(false);
    separate.set_opacity_tile_sharing_enabled(false);

    let rectangle = |[x, y, width, height]: [f64; 4], color| {
        let mut node = Node::new("Rectangle", None);
        for (name, value) in [("x", x), ("y", y), ("width", width), ("height", height)] {
            node.write_input(name, Length(value));
        }
        node.write_input("background", Color(color));
        node
    };
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0xe7e9eeff));
    for index in 0..12 {
        let x = 4.0 + f64::from(index % 4) * 92.0;
        let y = 4.0 + f64::from(index / 4) * 87.0;
        // Five unique 202-by-188 slots require a larger atlas than 512².
        let tint = [0x263854ff, 0x973067ff, 0xa57430ff, 0x3773aaff, 0x77862aff][index as usize % 5];
        let mut card = rectangle([x, y, 100.0, 93.0], tint);
        card.write_input("border-radius", Length(4.0));
        card.write_input("opacity", 0.55_f64);
        card.push_child(rectangle([3.0, 4.0, 17.0, 11.0], 0xeba858be));
        scene.push_child(card);
    }
    let input = Interaction::default();
    for (frame, x, batch) in [
        (0, 4.0, false),
        (1, 4.5, true),
        // A changed group returns to the compositor after its next stable capture.
        (2, 5.0, false),
        (3, 5.5, false),
        (4, 6.0, true),
        (5, 6.25, false),
    ] {
        let first = &mut scene.children_mut()[0];
        first.write_input("x", Length(x));
        first.write_input("opacity", (0.57 + f64::from(frame) * 0.07));
        if frame == 2 {
            first.children_mut()[0].write_input("background", Color(0xf39b85be));
        }
        let mut actual = None;
        let before = batched.opacity_layer_stats();
        let profile = update_profile::measure(|| {
            actual = Some(batched.snapshot(&scene, 800, 560, 2.0, &input));
        })
        .ok_or("missing compositor profile")?;
        let actual = actual.ok_or("missing compositor frame")??;
        let expected = separate.snapshot(&scene, 800, 560, 2.0, &input)?;
        assert_eq!(profile.quad_batches, usize::from(batch), "frame {frame}");
        if frame == 0 {
            assert_eq!(batched.opacity_layer_stats().rasterized, 5);
            assert_eq!(separate.opacity_layer_stats().rasterized, 12);
        }
        if batch {
            assert_eq!(profile.gpu_submissions, 1, "frame {frame}");
            assert_eq!(batched.opacity_layer_stats().rasterized, before.rasterized);
        }
        assert_eq!(actual.layout, expected.layout);
        for (byte, (&actual, &expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            assert!(
                actual.abs_diff(expected) <= 1,
                "frame {frame}, byte {byte}: {actual} vs {expected}"
            );
        }
    }
    Ok(())
}

#[test]
fn changing_solid_and_capsule_layers_batch_in_paint_order() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_runtime::{Color, Length, Node, update_profile};

    let gpu = test_device()?;
    let mut optimized = Renderer::with_device(gpu.clone())?;
    let mut direct = Renderer::with_device(gpu)?;
    direct.set_cached_layer_compositing_enabled(false);

    let positioned = |kind, [x, y, width, height]: [f64; 4]| {
        let mut item = Node::new(kind, None);
        for (name, value) in [("x", x), ("y", y), ("width", width), ("height", height)] {
            item.write_input(name, Length(value));
        }
        item
    };
    let mut panel = positioned("Rectangle", [4.0, 4.0, 116.0, 96.0]);
    panel.write_input("clip", true);
    for index in 0..16 {
        let mut card = positioned(
            "Rectangle",
            [
                (index % 4 * 26) as f64 + 5.0,
                (index / 4 * 19) as f64 + 8.0,
                22.0,
                15.0,
            ],
        );
        card.write_input("opacity", 0.6_f64);
        card.write_input("background", Color(0x273b65ff));
        card.write_input("cache-rendering-hint", true);
        let mut mark = positioned("Rectangle", [3.0, 3.0, 12.0, 8.0]);
        mark.write_input("background", Color(0xc1a466cc));
        card.push_child(mark);
        panel.push_child(card);
    }
    let mut status = positioned("Rectangle", [2.0, 1.0, 112.0, 5.0]);
    status.write_input("background", Color(0x60c897ff));
    panel.insert_child(0, status);
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0xe7e9eeff));
    scene.push_child(panel);
    let input = Interaction::default();

    for (opacity, y, z) in [
        (0.25, 1.0, 0.0),
        (0.50, 12.0, 1.0),
        (0.75, 12.0, -1.0),
        (0.65, 1.0, 0.0),
    ] {
        let status = &mut scene.children_mut()[0].children_mut()[0];
        status.write_inputs([
            ("y", Length(y).into()),
            ("z", z.into()),
            ("opacity", opacity.into()),
            ("width", Length((60.0 + 64.0_f64 * opacity).round()).into()),
        ]);
        for _ in 0..3 {
            optimized.snapshot(&scene, 256, 224, 2.0, &input)?;
        }
        let mut actual = None;
        let sample = update_profile::measure(|| {
            actual = Some(optimized.snapshot(&scene, 256, 224, 2.0, &input));
        })
        .ok_or("missing frame profile")?;
        let actual = actual.ok_or("missing rendered frame")??;
        let expected = direct.snapshot(&scene, 256, 224, 2.0, &input)?;
        assert_eq!(actual.layout, expected.layout);
        assert_eq!(sample.quad_batches, 2, "opacity={opacity}");
        assert_eq!(sample.gpu_submissions, 1);
        for (index, (actual, expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            assert!(
                actual.abs_diff(*expected) <= 1,
                "opacity={opacity} byte={index}"
            );
        }
    }
    let mut bar = positioned("ProgressIndicator", [4.0, 26.0, 104.0, 8.0]);
    bar.write_input("z", 1.0_f64);
    bar.write_input("color", Color(0x60c897ff));
    bar.write_input("track-color", Color(0x3b588bb9));
    scene.children_mut()[0].children_mut()[0] = bar;
    for scale in [1.0, 1.5, 2.0] {
        let width = (128.0 * scale) as u32;
        let height = (112.0 * scale) as u32;
        for direction in [
            xrack_runtime::LayoutDirection::LeftToRight,
            xrack_runtime::LayoutDirection::RightToLeft,
        ] {
            let status = &mut scene.children_mut()[0].children_mut()[0];
            status.write_input("layout-direction", direction);
            status.write_input("progress", (44.125_f64 / 104.0));
            for _ in 0..3 {
                optimized.snapshot(&scene, width, height, scale, &input)?;
            }
            for fill in [44.125, 50.125, 56.125] {
                scene.children_mut()[0].children_mut()[0]
                    .write_input("progress", (fill / 104.0_f64));
                let mut actual = None;
                let sample = update_profile::measure(|| {
                    actual = Some(optimized.snapshot(&scene, width, height, scale, &input));
                })
                .ok_or("missing frame profile")?;
                let actual = actual.ok_or("missing rendered frame")??;
                let expected = direct.snapshot(&scene, width, height, scale, &input)?;
                assert_eq!(actual.layout, expected.layout);
                assert!(
                    sample.quad_batches >= 2,
                    "scale={scale} direction={direction:?} fill={fill}"
                );
                assert_eq!(sample.gpu_submissions, 1);
                assert_eq!(optimized.rounded_tile_rasterizations(), 0);
                for (index, (actual, expected)) in
                    actual.rgba.iter().zip(&expected.rgba).enumerate()
                {
                    assert!(
                        actual.abs_diff(*expected) <= 1,
                        "scale={scale} direction={direction:?} fill={fill} byte={index}: {actual} vs {expected}"
                    );
                }
            }
        }
    }
    scene.children_mut()[0].children_mut()[0].write_input("indeterminate", true);
    for elapsed in [
        std::time::Duration::from_millis(137),
        std::time::Duration::from_millis(634),
    ] {
        let actual = optimized.snapshot_at(&scene, 256, 224, 2.0, &input, elapsed)?;
        let expected = direct.snapshot_at(&scene, 256, 224, 2.0, &input, elapsed)?;
        assert!(optimized.needs_redraw());
        assert_eq!(actual.layout, expected.layout);
        for (index, (actual, expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            assert!(
                actual.abs_diff(*expected) <= 1,
                "animated byte={index}: {actual} vs {expected}"
            );
        }
    }
    let status = &mut scene.children_mut()[0].children_mut()[0];
    status.write_input("indeterminate", false);
    status.write_input("progress", 0.02_f64);
    let actual = optimized.snapshot(&scene, 256, 224, 2.0, &input)?;
    let expected = direct.snapshot(&scene, 256, 224, 2.0, &input)?;
    for (actual, expected) in actual.rgba.iter().zip(&expected.rgba) {
        assert!(actual.abs_diff(*expected) <= 1);
    }

    let panel = &mut scene.children_mut()[0];
    panel.write_input("border-radius", Length(20.0));
    panel.children_mut()[0].write_input("y", Length(3.0));
    panel.children_mut()[0].write_input("progress", 0.63_f64);
    let content = panel.take_children().unwrap();
    for kind in ["Flickable", "ScrollView"] {
        let mut scroll = positioned(kind, [0.0, 0.0, 116.0, 96.0]);
        scroll.write_input("content-height", Length(128.0));
        if kind == "ScrollView" {
            for name in ["horizontal-scroll-bar-policy", "vertical-scroll-bar-policy"] {
                scroll.write_input(name, xrack_runtime::ScrollBarPolicy::AlwaysOff);
            }
        }
        scroll.set_children(content.clone());
        scene.children_mut()[0].set_children(vec![scroll]);

        let mut scroll_input = Interaction::default();
        let mut layout =
            optimized.layout_with_input(&scene, Size::new(128.0, 112.0), &scroll_input);
        for _ in 0..3 {
            optimized.snapshot(&scene, 256, 224, 2.0, &scroll_input)?;
        }
        for offset in [0.0, 2.25, 5.0, 5.75, 6.75, 7.75, 0.0] {
            if layout
                .at_path(&[0, 0])
                .and_then(|view| view.scroll_on(xrack_runtime::Orientation::Vertical))
                .is_some_and(|scroll| scroll.offset != offset)
            {
                assert!(scroll_input.accessibility_scroll_to(
                    &layout,
                    &[0, 0],
                    xrack_runtime::Orientation::Vertical,
                    offset
                ));
            }
            let mut actual = None;
            let sample = update_profile::measure(|| {
                actual = Some(optimized.snapshot(&scene, 256, 224, 2.0, &scroll_input));
            })
            .ok_or("missing scroll frame profile")?;
            let actual = actual.ok_or("missing scrolled frame")??;
            let expected = direct.snapshot(&scene, 256, 224, 2.0, &scroll_input)?;
            assert_eq!(actual.layout, expected.layout);
            assert_eq!(sample.quad_batches, 2, "{kind} offset={offset}");
            if matches!(offset, 6.75 | 7.75) {
                assert_eq!(
                    optimized.rounded_tile_rasterizations(),
                    0,
                    "{kind} offset={offset}"
                );
            }

            for (index, (actual, expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
                assert!(
                    actual.abs_diff(*expected) <= 1,
                    "{kind} offset={offset} byte={index}: {actual} vs {expected}"
                );
            }
            layout = actual.layout;
        }
    }

    // Establish three cap phases in the stationary viewport. On the first
    // fractional scroll pose, warm those phases in the same atlas pass.
    scene.children_mut()[0].children_mut()[0].children_mut()[0]
        .write_input("color", Color(0xbc7461d3));
    let mut scrolling = Interaction::default();
    for fill in [44.125, 44.25, 44.375] {
        scene.children_mut()[0].children_mut()[0].children_mut()[0]
            .write_input("progress", (fill / 104.0_f64));
        optimized.snapshot(&scene, 256, 224, 2.0, &scrolling)?;
    }
    let layout = optimized.layout_with_input(&scene, Size::new(128.0, 112.0), &scrolling);
    assert!(scrolling.accessibility_scroll_to(
        &layout,
        &[0, 0],
        xrack_runtime::Orientation::Vertical,
        0.25,
    ));
    for (fill, warmed) in [(44.125, false), (44.25, true), (44.375, true)] {
        scene.children_mut()[0].children_mut()[0].children_mut()[0]
            .write_input("progress", (fill / 104.0_f64));
        let mut shot = None;
        let sample = update_profile::measure(|| {
            shot = Some(optimized.snapshot(&scene, 256, 224, 2.0, &scrolling));
        })
        .ok_or("missing fractional scroll profile")?;
        let actual = shot.ok_or("missing fractional scroll frame")??;
        let expected = direct.snapshot(&scene, 256, 224, 2.0, &scrolling)?;
        assert!(sample.quad_batches >= 2);
        assert_eq!(
            optimized.rounded_tile_rasterizations() == 0,
            warmed,
            "fill={fill}"
        );
        assert_composite(
            software_vulkan(&optimized),
            &actual.rgba,
            &expected.rgba,
            1,
            format_args!("fill={fill}"),
        );
    }

    // RGB changes reuse the same alpha tiles. A forced packing reset must
    // clear the reused regions before drawing the new mask.
    scene.children_mut()[0].children_mut()[0].children_mut()[0]
        .write_input("color", Color(0x8062cbd3));
    for reset in [false, true] {
        optimized.set_fractional_rounded_tile_retention_enabled(!reset);
        let actual = optimized.snapshot(&scene, 256, 224, 2.0, &scrolling)?;
        let expected = direct.snapshot(&scene, 256, 224, 2.0, &scrolling)?;
        assert_eq!(optimized.rounded_tile_rasterizations() > 0, reset);
        assert_composite(
            software_vulkan(&optimized),
            &actual.rgba,
            &expected.rgba,
            1,
            format_args!("capsule reset={reset}"),
        );
    }

    Ok(())
}

#[test]
fn fractional_square_backgrounds_batch_without_reusing_pixel_phases() {
    use xrack_runtime::{Color, Length, Node};

    let mut renderer = test_renderer().unwrap();
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0x3145_67ff));
    for index in 0..24 {
        let x = if index == 1 {
            // Blend through the first tile at a different pixel phase.
            13.25
        } else {
            4.125 + f64::from(index % 6) * 16.0 + f64::from(index) / 128.0
        };
        let y = 4.375 + f64::from(index / 6) * 16.0 - f64::from(index) / 256.0;
        let width = 12.0 + f64::from(index % 7) / 64.0;
        let height = 12.0 + f64::from(index % 5) / 32.0;
        let mut cell = Node::new("Rectangle", None);
        for (name, value) in [("x", x), ("y", y), ("width", width), ("height", height)] {
            cell.write_input(name, Length(value));
        }
        let mut background = Node::new("Rectangle", None);
        background.write_input("width", Length(width));
        background.write_input("height", Length(height));
        background.write_input(
            "background",
            Color(if index % 2 == 0 {
                0xec78_47b9
            } else {
                0x39b5_ceaa
            }),
        );
        cell.push_child(background);
        scene.push_child(cell);
    }
    let input = Interaction::default();
    for scale in [1.0, 1.25, 2.0] {
        let (width, height) = ((102.0 * scale) as u32, (72.0 * scale) as u32);
        renderer.set_rectangle_optimization_enabled(true);
        renderer.set_display_batching_enabled(true);
        let before = renderer.rectangle_batch_draws();
        let actual = renderer
            .snapshot(&scene, width, height, scale, &input)
            .unwrap();
        assert_eq!(renderer.rectangle_batch_draws() - before, 1);
        renderer.set_rectangle_optimization_enabled(false);
        renderer.set_display_batching_enabled(false);
        let expected = renderer
            .snapshot(&scene, width, height, scale, &input)
            .unwrap();
        assert_eq!(actual.layout, expected.layout);
        assert_composite(
            software_vulkan(&renderer),
            &actual.rgba,
            &expected.rgba,
            1,
            format_args!("fractional fill scale={scale}"),
        );
    }
}
