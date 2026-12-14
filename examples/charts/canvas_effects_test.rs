use base64::Engine;
use canvas_effects_ui::{
    CanvasBitmapExport, CanvasBrushes, CanvasCompaction, CanvasCropAndState, CanvasEffects,
    CanvasExportExtentProbe, CanvasFiles, CanvasFineDrawing, CanvasImageSources, CanvasJobs,
    CanvasOutputSizing, CanvasPathGallery, CanvasPatternPrecision, CanvasQtCompositing,
    CanvasRequestVersions, CanvasSharedFiles, CanvasSnapshotSources, CanvasTileDemo,
    CanvasTiledExportSnapshot, CanvasViewport, CanvasWidePixels,
};
use runfiles::Runfiles;
use std::io::{Read, Write};
use xrack_interpreter::{HostValue, Program};
use xrack_layout::{Interaction, LayoutObservers, Size, WindowEffects};
use xrack_renderer_wgpu::{
    CanvasImageRequest, RenderDevice, Renderer, Snapshot, register_canvas_image_provider,
};
use xrack_runtime::{Color, Component, Font, Length, Node, TextureData2D, TimerQueue};

#[test]
fn canvas_effects_match_pixels_in_aot_and_interpreter() -> Result<(), Box<dyn std::error::Error>> {
    let path = Runfiles::create()?
        .rlocation(std::env::var("XRACK_CANVAS_EFFECTS_SOURCE")?)
        .ok_or("missing Canvas effects test source")?;
    let program = load_canvas_program(&path)?;
    let interpreted = program.create("CanvasEffects")?;
    let mut compiled = CanvasEffects::new();

    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(gpu.clone())?;
    let input = Interaction::default();
    let mut frames = |aot: &Node, interpreted: &Node| {
        let aot = renderer.snapshot(aot, 64, 48, 1.0, &input)?.rgba;
        let interpreted = renderer.snapshot(interpreted, 64, 48, 1.0, &input)?.rgba;
        assert_eq!(aot, interpreted);
        Ok::<_, String>(aot)
    };
    let pixel = |bytes: &[u8], x: usize, y: usize| {
        <[u8; 4]>::try_from(&bytes[(y * 64 + x) * 4..][..4]).unwrap()
    };

    let initial = frames(&compiled.render(), interpreted.try_render()?.as_ref())?;
    assert_eq!(pixel(&initial, 1, 1), [255, 255, 255, 255]);
    assert_eq!(pixel(&initial, 26, 10), [255, 255, 255, 255]);
    assert_eq!(pixel(&initial, 10, 10), [204, 128, 64, 255]);
    let multiply = pixel(&initial, 28, 22);
    assert!(
        multiply[0].abs_diff(102) <= 1
            && multiply[1].abs_diff(32) <= 1
            && multiply[2].abs_diff(32) <= 1,
        "{multiply:?}"
    );
    assert_eq!(pixel(&initial, 43, 7), [0, 128, 204, 255]);
    assert_eq!(pixel(&initial, 57, 21), [255, 255, 255, 255]);
    assert_eq!(pixel(&initial, 50, 35), [0, 0, 0, 255]);
    assert_eq!(pixel(&initial, 6, 28), [128, 0, 255, 255]);
    assert_eq!(pixel(&initial, 7, 28), [255, 255, 255, 255]);

    compiled.invoke_add_clipped_eraser();
    interpreted.invoke("add-clipped-eraser", &[])?;
    let updated = frames(&compiled.render(), interpreted.try_render()?.as_ref())?;
    assert_eq!(pixel(&updated, 12, 12), [255, 255, 255, 255]);
    assert_eq!(pixel(&updated, 9, 9), [204, 128, 64, 255]);
    assert_eq!(pixel(&updated, 21, 21), [204, 128, 64, 255]);

    let mut compiled = CanvasViewport::new();
    let interpreted = program.create("CanvasViewport")?;
    let viewport = frames(&compiled.render(), interpreted.try_render()?.as_ref())?;
    assert_eq!(pixel(&viewport, 6, 6), [255, 0, 0, 255]);
    assert_eq!(pixel(&viewport, 46, 6), [0, 0, 255, 255]);
    compiled.set_location(Length(1040.0));
    interpreted.set("location", HostValue::Length(Length(1040.0)))?;
    let moved = frames(&compiled.render(), interpreted.try_render()?.as_ref())?;
    assert_eq!(pixel(&moved, 6, 6), [0, 0, 255, 255]);
    assert_eq!(pixel(&moved, 46, 6), [255, 255, 255, 255]);
    assert!((24..39).any(|y| (2..17).any(|x| pixel(&moved, x, y) != [255, 255, 255, 255])));

    let brushes = frames(
        &CanvasBrushes::new().render(),
        program.create("CanvasBrushes")?.try_render()?.as_ref(),
    )?;
    assert_ne!(pixel(&brushes, 4, 13), pixel(&brushes, 21, 13));
    assert!(pixel(&brushes, 12, 3)[1] > 225);
    assert!(pixel(&brushes, 12, 20)[1] < 20);
    assert_ne!(pixel(&brushes, 29, 1), [255, 255, 255, 255]);
    assert_eq!(pixel(&brushes, 29, 1), pixel(&brushes, 37, 9));
    assert_eq!(pixel(&brushes, 29, 25), pixel(&brushes, 29, 1));
    assert_eq!(pixel(&brushes, 37, 25), [255, 255, 255, 255]);

    let drawing = CanvasEffects::new().render();
    let cropped = renderer.snapshot_canvas(&drawing, "drawing", [2, 24], [4, 1], 1.0)?;
    assert_eq!(cropped.pixel(0, 0), Some([128, 0, 255, 255]));
    assert_eq!(cropped.pixel(1, 0), Some([0, 0, 0, 0]));
    let alpha = cropped.pixel(3, 0).ok_or("missing translucent pixel")?;
    assert_eq!(alpha[3], 128);
    for (value, expected) in alpha.into_iter().zip([64, 128, 192]) {
        assert!(value.abs_diff(expected) <= 1, "{alpha:?}");
    }
    let data = renderer.read_canvas_pixels(&drawing, "drawing", [2, 24], [2, 1])?;
    let image = data.image().ok_or("missing Canvas pixel data")?;
    assert_eq!(image.rgba(), &[128, 0, 255, 255, 0, 0, 0, 0]);
    let mut png = Vec::new();
    cropped.write_png(&mut png)?;
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert!(
        renderer.measure_canvas_text(&drawing, "MMMM", &Font::default())?
            > renderer.measure_canvas_text(&drawing, "I", &Font::default())?
    );
    exercise_canvas_jobs(&mut renderer, &program)?;
    exercise_canvas_request_versions(&mut renderer, &program)?;
    exercise_tiled_export_snapshot(&mut renderer, &program)?;
    exercise_far_tiled_export(&mut renderer, &program)?;
    exercise_canvas_export_extent(&mut renderer, &program)?;
    exercise_canvas_compaction(&mut renderer, &program)?;
    exercise_snapshot_sources(&mut renderer, &program)?;
    exercise_staged_readback(&mut renderer, &program)?;
    exercise_output_sizing(&mut renderer, &program)?;
    exercise_wide_exports(&mut renderer, &program)?;
    exercise_crop_and_state(&mut renderer, &program)?;
    exercise_qt_compositing(&mut renderer, &program)?;
    exercise_qt_primitive_blend(&mut renderer, &program)?;
    exercise_current_path(&mut renderer, &program)?;
    exercise_canvas_context_styles(&mut renderer, &program)?;
    exercise_qt_shadow_blur(&mut renderer, &program)?;
    exercise_wide_pixels(&mut renderer, &program)?;
    exercise_large_pixels(&mut renderer, &program)?;
    exercise_canvas_pixel_bounds(&mut renderer, &program)?;
    exercise_canvas_device_pixels(&mut renderer, &program)?;
    exercise_canvas_fractional_viewport_read(&mut renderer, &program)?;
    exercise_canvas_gradient_readback(&mut renderer, &program)?;
    exercise_canvas_put_image_data(&mut renderer, &program)?;
    exercise_canvas_tiled_bitmaps(&mut renderer, &program)?;
    exercise_canvas_packed_patterns(&mut renderer, &program)?;
    exercise_canvas_oversize_pattern(&mut renderer, &program)?;
    exercise_canvas_minified_pattern(&mut renderer, &program)?;
    exercise_canvas_paths(&mut renderer, &program)?;
    exercise_canvas_image_sources(&mut renderer, &program)?;
    exercise_canvas_url_drawing(&mut renderer, &program)?;
    exercise_canvas_extensionless_images(&mut renderer, &program)?;
    exercise_canvas_shader_effect(&mut renderer, &program, &path)?;
    exercise_canvas_context_images(&mut renderer, &program)?;
    exercise_canvas_patterns(&mut renderer, &program)?;
    exercise_fine_drawing(&mut renderer, &program)?;
    exercise_complex_tiles(&mut renderer, &program)?;
    exercise_canvas_large_viewport(&mut renderer, &program)?;
    exercise_cooperative_canvas(&mut renderer, &program)?;
    exercise_canvas_effective_strategy(&mut renderer, &program)?;
    let pixmaps = tempfile::tempdir()?;
    exercise_canvas_pixmap_exports(&mut renderer, &program, pixmaps.path())?;
    exercise_canvas_bitmap_formats(&mut renderer, &program, pixmaps.path())?;
    exercise_canvas_icon_and_tga_loading(&mut renderer, &program)?;
    exercise_canvas_sized_images(&mut renderer, &program)?;
    exercise_canvas_host_images(&mut renderer, &program)?;
    exercise_canvas_shared_images(&mut renderer, &program, gpu)?;
    exercise_canvas_wide_files(&mut renderer, &program)?;
    exercise_canvas_files(&mut renderer, &program, &path, pixmaps.path())
        .map_err(|error| format!("Canvas file regression: {error}"))?;
    exercise_canvas_relative_paths(&mut renderer)?;
    exercise_canvas_url_aliases(&mut renderer)?;
    exercise_threaded_surfaces(&mut renderer, &program)?;
    exercise_canvas_tiles(&mut renderer, &program)?;
    exercise_rectangular_tiles(&mut renderer, &program)?;
    exercise_canvas_alias_forwarding(&mut renderer, &program)?;
    exercise_sync_canvas_pixels(&mut renderer, &program)?;
    exercise_sync_gpu_canvas(&mut renderer, &program)?;
    exercise_sync_canvas_export(&mut renderer, &program)?;
    exercise_canvas_availability(&mut renderer, &program)?;
    exercise_canvas_deferred_context(&mut renderer, &program)?;
    exercise_canvas_signed_ellipses(&mut renderer, &program)?;
    exercise_offscreen_canvas_paint(&mut renderer, &program)?;
    exercise_canvas_frame_schedule(&mut renderer, &program)?;
    exercise_canvas_frame_relay(&mut renderer, &program)?;
    exercise_canvas_frame_handles(&mut renderer, &program)?;
    exercise_canvas_dirty_regions(&mut renderer, &program)?;
    exercise_dirty_tile_writes(&mut renderer, &program)?;
    exercise_canvas_reset_tiles(&mut renderer, &program)?;
    exercise_signed_canvas_viewports(&mut renderer, &program)?;
    exercise_canvas_viewport_bitmap(&mut renderer, &program)?;
    exercise_canvas_layout_viewport(&mut renderer, &program)?;
    exercise_canvas_explicit_viewport(&mut renderer, &program)?;
    exercise_canvas_empty_viewport(&mut renderer, &program)?;
    exercise_canvas_overflow_history(&mut renderer, &program)?;
    exercise_canvas_repeated_children(&mut renderer, &program)?;
    exercise_canvas_layout_children(&mut renderer, &program)?;
    exercise_canvas_repeat_stacking(&mut renderer, &program)?;
    exercise_canvas_antialiasing(&mut renderer, &program)?;
    exercise_create_canvas_image_data(&mut renderer, &program)?;
    exercise_canvas_gradient_edits(&mut renderer, &program)?;
    exercise_sync_canvas_text(&mut renderer)?;
    Ok(())
}

fn load_canvas_program(path: &std::path::Path) -> Result<Program, Box<dyn std::error::Error>> {
    let source = std::fs::read_to_string(path)?;
    let mut prepared =
        xrack_compiler::prepare_preview(&source, &path.to_string_lossy(), Default::default())?;
    let translations = prepared.take_translation_catalog();
    let (program, _) =
        Program::from_module_with_file_resources(&prepared.module, path, translations)?;
    Ok(program)
}

fn exercise_canvas_request_versions(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = CanvasRequestVersions::new();
    let interpreted = program.create("CanvasRequestVersions")?;
    let directory = tempfile::tempdir()?;
    let aot_path = directory.path().join("aot.png");
    let interpreted_path = directory.path().join("interpreted.png");
    compiled.invoke_queue(aot_path.to_string_lossy().into_owned());
    interpreted.invoke(
        "queue",
        &[HostValue::String(
            interpreted_path.to_string_lossy().into_owned(),
        )],
    )?;
    wait_for_file(|| {
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let frame = draw_canvas_at_scale(renderer, scene, 1.0)?;
            assert_eq!(frame.pixel(2, 2), Some([0, 255, 0, 255]));
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
        assert_eq!(compiled.get_failure(), "");
        assert_eq!(
            interpreted.get("failure")?,
            HostValue::String(String::new())
        );
        Ok(compiled.get_texture_sample() != Color(0)
            && interpreted.get("texture-sample")? != HostValue::Color(Color(0)))
    })?;
    assert_eq!(compiled.get_first(), Color(0xff0000ff));
    assert_eq!(compiled.get_second(), Color(0x0000ffff));
    assert_eq!(compiled.get_texture_sample(), Color(0xffff00ff));
    assert_eq!(
        interpreted.get("texture-sample")?,
        HostValue::Color(compiled.get_texture_sample())
    );
    assert_eq!(
        interpreted.get("first")?,
        HostValue::Color(compiled.get_first())
    );
    assert_eq!(
        interpreted.get("second")?,
        HostValue::Color(compiled.get_second())
    );
    assert!(compiled.get_saved());
    assert_eq!(interpreted.get("saved")?, HostValue::Bool(true));
    for path in [aot_path, interpreted_path] {
        let png = xrack_assets::decode_png(&std::fs::read(path)?)?;
        assert_eq!(png.size, [4, 2]);
        assert!(
            png.rgba
                .chunks_exact(4)
                .all(|pixel| pixel == [255, 0, 0, 255])
        );
    }
    Ok(())
}

fn exercise_tiled_export_snapshot(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut aot = CanvasTiledExportSnapshot::new();
    let dynamic = program.create("CanvasTiledExportSnapshot")?;
    let requested = tempfile::tempdir()?;
    let later = tempfile::tempdir()?;
    let initial = requested.path().to_string_lossy();
    aot.set_directory(initial.as_ref().into());
    dynamic.set("directory", HostValue::String(initial.into_owned()))?;
    aot.invoke_initialize();
    dynamic.invoke("initialize", &[])?;
    aot.invoke_queue("aot.png".into(), "aot-scaled.png".into());
    dynamic.invoke(
        "queue",
        &[
            HostValue::String("dynamic.png".into()),
            HostValue::String("dynamic-scaled.png".into()),
        ],
    )?;
    let updated = later.path().to_string_lossy();
    aot.set_directory(updated.as_ref().into());
    dynamic.set("directory", HostValue::String(updated.into_owned()))?;
    let input = Interaction::default();
    for scene in [&aot.render(), dynamic.try_render()?.as_ref()] {
        let frame = renderer.snapshot(scene, 64, 20, 1.0, &input)?;
        renderer.finish_canvas_frame(scene, &frame.layout);
    }
    assert_eq!(aot.get_completed(), 0);
    assert_eq!(dynamic.get("completed")?, HostValue::Int(0));
    aot.invoke_mutate();
    dynamic.invoke("mutate", &[])?;
    wait_for_file(|| {
        for scene in [&aot.render(), dynamic.try_render()?.as_ref()] {
            let frame = renderer.snapshot(scene, 64, 20, 1.0, &input)?;
            assert_eq!(frame.pixel(2, 3), Some([0, 204, 136, 255]));
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
        assert_eq!(aot.get_failure(), "");
        assert_eq!(dynamic.get("failure")?, HostValue::String(String::new()));
        Ok(aot.get_completed() == 2 && dynamic.get("completed")? == HostValue::Int(2))
    })?;
    assert_eq!(std::fs::read_dir(later.path())?.count(), 0);
    for name in [
        "aot.png",
        "aot-scaled.png",
        "dynamic.png",
        "dynamic-scaled.png",
    ] {
        let file = std::io::BufReader::new(std::fs::File::open(requested.path().join(name))?);
        let mut reader = png::Decoder::new(file).read_info()?;
        assert_eq!([reader.info().width, reader.info().height], [8256, 20]);
        let mut pixels = vec![0; 8256 * 20 * 4];
        let frame = reader.next_frame(&mut pixels)?;
        assert_eq!(frame.color_type, png::ColorType::Rgba);
        assert_eq!(frame.bit_depth, png::BitDepth::Eight);
        let pixel = |x: usize, y: usize| &pixels[(y * 8256 + x) * 4..][..4];
        for x in [2, 4098, 8194] {
            assert_eq!(pixel(x, 3), [187, 51, 0, 255], "{name}, x={x}");
            assert_eq!(pixel(x, 12), [17, 51, 187, 255], "{name}, x={x}");
            assert_eq!(pixel(x + 3, 12), [0; 4], "{name}, x={x}");
        }
    }
    Ok(())
}

fn exercise_far_tiled_export(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    // The second GPU readback tile crosses a logical coordinate block.
    const FAR_ORIGIN: i64 = 1536 * 65_536 - 3275;
    let input = Interaction::default();
    let directory = tempfile::tempdir()?;
    let mut reference = Vec::new();
    for origin in [0, FAR_ORIGIN] {
        let mut aot = canvas_effects_ui::CanvasFarTiledExportProbe::new();
        let dynamic = program.create("CanvasFarTiledExportProbe")?;
        aot.set_origin(origin);
        dynamic.set("origin", HostValue::Int(origin))?;
        let prefix = |mode| {
            directory
                .path()
                .join(format!("{origin}-{mode}"))
                .to_string_lossy()
                .into_owned()
        };
        aot.invoke_queue(prefix("aot"));
        dynamic.invoke("queue", &[HostValue::String(prefix("interpreter"))])?;
        for scene in [&aot.render(), dynamic.try_render()?.as_ref()] {
            let frame = renderer.snapshot(scene, 64, 64, 1.0, &input)?;
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
        assert_eq!(aot.get_saved(), 0);
        assert_eq!(dynamic.get("saved")?, HostValue::Int(0));
        aot.invoke_mutate();
        dynamic.invoke("mutate", &[])?;
        wait_for_file(|| {
            for scene in [&aot.render(), dynamic.try_render()?.as_ref()] {
                let frame = renderer.snapshot(scene, 64, 64, 1.0, &input)?;
                renderer.finish_canvas_frame(scene, &frame.layout);
            }
            assert_eq!(aot.get_failure(), "");
            assert_eq!(dynamic.get("failure")?, HostValue::String(String::new()));
            Ok(aot.get_saved() == 2 && dynamic.get("saved")? == HostValue::Int(2))
        })?;
        for (index, (suffix, height, tolerance)) in [("scaled", 80, 1), ("sized", 91, 0)]
            .into_iter()
            .enumerate()
        {
            let decode = |mode| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
                let file = std::fs::File::open(format!("{}-{suffix}.png", prefix(mode)))?;
                let mut reader = png::Decoder::new(std::io::BufReader::new(file)).read_info()?;
                let mut bytes =
                    vec![0; reader.output_buffer_size().ok_or("invalid export extent")?];
                let frame = reader.next_frame(&mut bytes)?;
                assert_eq!([frame.width, frame.height], [10_245, height]);
                assert_eq!(frame.color_type, png::ColorType::Rgba);
                assert_eq!(frame.bit_depth, png::BitDepth::Eight);
                let sample = (10 * frame.width as usize + 9912) * 4;
                assert_eq!(&bytes[sample..sample + 4], &[40, 0, 255, 255]);
                Ok(bytes)
            };
            let aot = decode("aot")?;
            let interpreted = decode("interpreter")?;
            assert_same_pixels(&aot, &interpreted);
            if origin == 0 {
                reference.push(aot);
            } else {
                // The scaled raster can differ by one 8-bit coverage step.
                let mismatch = aot
                    .iter()
                    .zip(&reference[index])
                    .enumerate()
                    .find(|(_, (actual, expected))| actual.abs_diff(**expected) > tolerance);
                assert!(
                    mismatch.is_none(),
                    "far Canvas {suffix} export: {mismatch:?}"
                );
            }
        }
    }
    Ok(())
}

fn exercise_canvas_export_extent(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut aot = CanvasExportExtentProbe::new();
    let dynamic = program.create("CanvasExportExtentProbe")?;
    let directory = tempfile::tempdir()?;
    aot.invoke_queue(directory.path().join("aot").to_string_lossy().into_owned());
    dynamic.invoke(
        "queue",
        &[HostValue::String(
            directory
                .path()
                .join("dynamic")
                .to_string_lossy()
                .into_owned(),
        )],
    )?;
    let input = Interaction::default();
    wait_for_file(|| {
        for scene in [&aot.render(), dynamic.try_render()?.as_ref()] {
            let frame = renderer.snapshot(scene, 36, 36, 1.1, &input)?;
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
        assert_eq!(aot.get_failure(), "");
        assert_eq!(dynamic.get("failure")?, HostValue::String(String::new()));
        Ok(aot.get_saved() == 3 && dynamic.get("saved")? == HostValue::Int(3))
    })?;

    let url = aot.get_data_url();
    assert_eq!(dynamic.get("data-url")?, HostValue::String(url.clone()));
    let encoded = url
        .strip_prefix("data:image/png;base64,")
        .ok_or("missing scaled PNG data URL")?;
    let png =
        xrack_assets::decode_png(&base64::engine::general_purpose::STANDARD.decode(encoded)?)?;
    assert_eq!(
        png.size,
        [12, 23],
        "genuinely fractional pixels must round up"
    );

    for mode in ["aot", "dynamic"] {
        for (name, [width, height]) in
            [("wide", [4510, 22]), ("tiny", [7, 7]), ("window", [11, 22])]
        {
            let file = std::io::BufReader::new(std::fs::File::open(
                directory.path().join(format!("{mode}-{name}.png")),
            )?);
            let mut reader = png::Decoder::new(file).read_info()?;
            assert_eq!(
                [reader.info().width, reader.info().height],
                [width, height],
                "{mode} {name}"
            );
            let mut bytes = vec![
                0;
                reader
                    .output_buffer_size()
                    .ok_or("invalid exported extent")?
            ];
            let frame = reader.next_frame(&mut bytes)?;
            assert_eq!(frame.color_type, png::ColorType::Rgba);
            assert_eq!(
                &bytes[frame.buffer_size() - 4..frame.buffer_size()],
                &[192, 39, 72, 255],
                "{mode} {name} last pixel"
            );
        }
    }
    renderer.set_canvas_device_scale(1.0);
    Ok(())
}

fn exercise_snapshot_sources(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = CanvasSnapshotSources::new();
    let interpreted = program.create("CanvasSnapshotSources")?;

    // Requests also work before the first scene has been drawn.
    compiled.invoke_capture();
    interpreted.invoke("capture", &[])?;
    wait_for_file(|| {
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let frame = draw_canvas_at_scale(renderer, scene, 1.0)?;
            assert_eq!(frame.pixel(35, 3), Some([0, 0, 255, 255]));
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
        assert_eq!(compiled.get_failure(), "");
        assert_eq!(
            interpreted.get("failure")?,
            HostValue::String(String::new())
        );
        Ok(compiled.get_after() != Color(0)
            && interpreted.get("after")? != HostValue::Color(Color(0)))
    })?;
    assert_eq!(compiled.get_before(), Color(0xff0000ff));
    assert_eq!(compiled.get_after(), Color(0x0000ffff));
    assert_eq!(
        interpreted.get("before")?,
        HostValue::Color(compiled.get_before())
    );
    assert_eq!(
        interpreted.get("after")?,
        HostValue::Color(compiled.get_after())
    );
    let before = compiled.get_paints();
    assert_eq!(interpreted.get("paints")?, HostValue::Int(before));
    compiled.invoke_restore_original();
    interpreted.invoke("restore-original", &[])?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        for pass in 0..2 {
            let frame = draw_canvas_at_scale(renderer, scene, 1.0)?;
            assert_eq!(frame.pixel(35, 3), Some([255, 0, 0, 255]));
            let notified = renderer.finish_canvas_frame(scene, &frame.layout);
            if pass == 1 {
                assert!(!notified);
            }
        }
    }
    assert_eq!(compiled.get_paints(), before + 1);
    assert_eq!(interpreted.get("paints")?, HostValue::Int(before + 1));
    Ok(())
}

#[test]
fn canvas_texture_snapshots_keep_the_source_items_clip() -> Result<(), Box<dyn std::error::Error>> {
    let path = Runfiles::create()?
        .rlocation(std::env::var("XRACK_CANVAS_EFFECTS_SOURCE")?)
        .ok_or("missing Canvas effects test source")?;
    let program = load_canvas_program(&path)?;
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(gpu)?;
    let input = Interaction::default();
    for (width, radius, consumer_width, [x, y], expected) in [
        (40.0, 4.0, 40, [30, 6], [0; 4]),
        (40.0, 4.0, 40, [19, 0], [0; 4]),
        (16.0, 4.0, 40, [15, 0], [255, 0, 0, 255]),
        (40.0, 0.0, 40, [30, 6], [0, 0, 255, 255]),
        (40.0, 0.0, 12, [9, 6], [0, 0, 255, 255]),
    ] {
        let mut aot = canvas_effects_ui::CanvasSnapshotSourceClipProbe::new();
        let interpreted = program.create("CanvasSnapshotSourceClipProbe")?;
        aot.set_viewport_width(Length(width));
        aot.set_consumer_width(Length(f64::from(consumer_width)));
        aot.set_radius(Length(radius));
        interpreted.set("viewport-width", HostValue::Length(Length(width)))?;
        interpreted.set(
            "consumer-width",
            HostValue::Length(Length(f64::from(consumer_width))),
        )?;
        interpreted.set("radius", HostValue::Length(Length(radius)))?;
        for scene in [&aot.render(), interpreted.try_render()?.as_ref()] {
            let frame = renderer.snapshot(scene, 64, 48, 1.0, &input)?;
            let shown = if expected[3] == 0 { [255; 4] } else { expected };
            assert_eq!(frame.pixel(5, 30), Some([255, 0, 0, 255]));
            assert_eq!(frame.pixel(x, y + 24), Some(shown));
        }
        for prepared in [false, true] {
            if prepared {
                for scene in [&aot.render(), interpreted.try_render()?.as_ref()] {
                    let layout = renderer.layout_with_input(scene, Size::new(64.0, 48.0), &input);
                    LayoutObservers::default().sync(scene, &layout);
                    renderer.prepare_canvas_frame(scene);
                }
            }
            {
                let _scope = renderer.canvas_callback_scope(aot.render_shared());
                aot.invoke_capture();
            }
            {
                let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
                interpreted.invoke("capture", &[])?;
            }
            let HostValue::TextureData2D(other) = interpreted.get("pixels")? else {
                return Err("missing interpreted Canvas pixels".into());
            };
            let HostValue::String(other_png) = interpreted.get("png")? else {
                return Err("missing interpreted Canvas PNG".into());
            };
            for (pixels, png) in [
                (aot.get_pixels(), aot.get_png().to_string()),
                (other, other_png),
            ] {
                assert_eq!(
                    [pixels.width(), pixels.height()],
                    [i64::from(consumer_width), 20]
                );
                assert_eq!(
                    pixels.pixel(i64::from(x), i64::from(y)).0.to_be_bytes(),
                    expected,
                    "prepared {prepared}, view {width}, radius {radius} at ({x}, {y})"
                );
                let encoded = png
                    .strip_prefix("data:image/png;base64,")
                    .ok_or("missing PNG data")?;
                let png = base64::engine::general_purpose::STANDARD.decode(encoded)?;
                let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info()?;
                let mut bytes = vec![0; reader.output_buffer_size().ok_or("invalid PNG extent")?];
                let info = reader.next_frame(&mut bytes)?;
                assert_eq!([info.width, info.height], [consumer_width, 20]);
                assert_eq!(info.color_type, png::ColorType::Rgba);
                let offset = ((y * info.width + x) * 4) as usize;
                assert_eq!(&bytes[offset..offset + 4], &expected);
            }
        }
    }
    Ok(())
}

#[test]
fn queued_canvas_readbacks_freeze_texture_source_geometry() -> Result<(), Box<dyn std::error::Error>>
{
    let path = Runfiles::create()?
        .rlocation(std::env::var("XRACK_CANVAS_EFFECTS_SOURCE")?)
        .ok_or("missing Canvas effects test source")?;
    let program = load_canvas_program(&path)?;
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(gpu)?;
    let mut aot = canvas_effects_ui::CanvasQueuedSourceClipProbe::new();
    let interpreted = program.create("CanvasQueuedSourceClipProbe")?;
    aot.invoke_queue();
    interpreted.invoke("queue", &[])?;
    wait_for_file(|| {
        for scene in [&aot.render(), interpreted.try_render()?.as_ref()] {
            let frame = draw_canvas_at_scale(&mut renderer, scene, 1.0)?;
            assert_eq!(frame.pixel(30, 30), Some([0, 0, 255, 255]));
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
        assert_eq!(aot.get_failure(), "");
        assert_eq!(
            interpreted.get("failure")?,
            HostValue::String(String::new())
        );
        Ok(aot.get_completed() == 5 && interpreted.get("completed")? == HostValue::Int(5))
    })?;
    let blue = Color(0x0000ffff);
    assert_eq!(
        [
            aot.get_narrow(),
            aot.get_wide(),
            aot.get_square(),
            aot.get_legacy_pixel(),
            aot.get_default_pixel()
        ],
        [Color(0), blue, blue, Color(0xff0000ff), Color(0x00ff00ff)]
    );
    for (property, expected) in [
        ("narrow", Color(0)),
        ("wide", blue),
        ("square", blue),
        ("legacy-pixel", Color(0xff0000ff)),
        ("default-pixel", Color(0x00ff00ff)),
    ] {
        assert_eq!(interpreted.get(property)?, HostValue::Color(expected));
    }
    Ok(())
}

#[test]
fn queued_canvas_source_reads_keep_the_submitted_viewport_history()
-> Result<(), Box<dyn std::error::Error>> {
    let path = Runfiles::create()?
        .rlocation(std::env::var("XRACK_CANVAS_EFFECTS_SOURCE")?)
        .ok_or("missing Canvas effects test source")?;
    let program = load_canvas_program(&path)?;
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(gpu)?;
    let red = Color(0xff0000ff);
    let blue = Color(0x0000ffff);
    let green = Color(0x00ff00ff);
    for (initially_presented, textured) in [(true, false), (false, false), (true, true)] {
        let mut aot = canvas_effects_ui::CanvasQueuedViewportHistoryProbe::new();
        let interpreted = program.create("CanvasQueuedViewportHistoryProbe")?;
        aot.set_textured(textured);
        interpreted.set("textured", HostValue::Bool(textured))?;
        for scene in [&aot.render(), interpreted.try_render()?.as_ref()] {
            assert!(renderer.prepare_canvas_frame(scene));
            if initially_presented {
                let frame = draw_canvas_at_scale(&mut renderer, scene, 1.0)?;
                assert_eq!(
                    frame.pixel(27, 3),
                    Some(red.0.to_be_bytes()),
                    "textured {textured}"
                );
            }
        }
        for (tag, next_ink) in [(1, blue), (2, green)] {
            {
                let _scope = renderer.canvas_callback_scope(aot.render_shared());
                aot.invoke_queue(tag, next_ink);
            }
            {
                let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
                interpreted.invoke("queue", &[HostValue::Int(tag), HostValue::Color(next_ink)])?;
            }
            for scene in [&aot.render(), interpreted.try_render()?.as_ref()] {
                // Let the window update before starting either queued read.
                let frame = draw_canvas_at_scale(&mut renderer, scene, 1.0)?;
                assert_eq!(frame.pixel(27, 3), Some(next_ink.0.to_be_bytes()));
            }
        }
        wait_for_file(|| {
            for scene in [&aot.render(), interpreted.try_render()?.as_ref()] {
                let frame = draw_canvas_at_scale(&mut renderer, scene, 1.0)?;
                renderer.finish_canvas_frame(scene, &frame.layout);
            }
            assert_eq!(aot.get_failure(), "");
            assert_eq!(
                interpreted.get("failure")?,
                HostValue::String(String::new())
            );
            Ok(aot.get_completed() == 2 && interpreted.get("completed")? == HostValue::Int(2))
        })?;
        let first = if initially_presented { red } else { Color(0) };
        assert_eq!(
            [aot.get_first(), aot.get_second()],
            [first, blue],
            "presented {initially_presented}, textured {textured}"
        );
        assert_eq!(interpreted.get("first")?, HostValue::Color(first));
        assert_eq!(interpreted.get("second")?, HostValue::Color(blue));
    }
    Ok(())
}

fn exercise_staged_readback(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    type Probe = canvas_effects_ui::CanvasStagedReadbackProbe;
    let width: u32 = 8196;
    let side = renderer
        .device
        .limits()
        .max_texture_dimension_2d
        .saturating_sub(4)
        .clamp(1, 4096);
    let batches = width.div_ceil(side);
    for use_interpreter in [false, true] {
        let mut compiled = Probe::new();
        let interpreted = program.create("CanvasStagedReadbackProbe")?;
        let pixels = |compiled: &Probe| {
            if use_interpreter {
                assert_eq!(
                    interpreted.get("failure")?,
                    HostValue::String(String::new())
                );
                let HostValue::TextureData2D(pixels) = interpreted.get("pixels")? else {
                    return Err("missing interpreted staged Canvas pixels".into());
                };
                Ok::<_, Box<dyn std::error::Error>>(pixels)
            } else {
                assert_eq!(compiled.get_failure(), "");
                Ok(compiled.get_pixels())
            }
        };
        let frame = |renderer: &mut Renderer, compiled: &Probe| {
            let scene = if use_interpreter {
                interpreted.try_render()?
            } else {
                compiled.render_shared()
            };
            let snapshot = draw_canvas_at_scale(renderer, &scene, 1.0)?;
            renderer.finish_canvas_frame(&scene, &snapshot.layout);
            Ok::<_, Box<dyn std::error::Error>>(snapshot)
        };
        let finish_mapping = |renderer: &Renderer| {
            renderer.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
        };
        if use_interpreter {
            interpreted.invoke("first-request", &[])?;
        } else {
            compiled.invoke_first_request();
        }
        let original = frame(renderer, &compiled)?;
        assert_eq!(original.pixel(33, 5), Some([0, 0, 255, 255]));
        assert!(!pixels(&compiled)?.is_valid());

        if use_interpreter {
            interpreted.invoke("advance", &[])?;
        } else {
            compiled.invoke_advance();
        }
        for _ in 1..batches {
            finish_mapping(renderer)?;
            let updated = frame(renderer, &compiled)?;
            assert_eq!(updated.pixel(33, 5), Some([255, 255, 0, 255]));
            assert!(
                !pixels(&compiled)?.is_valid(),
                "more than one tile was mapped per frame"
            );
        }
        finish_mapping(renderer)?;
        frame(renderer, &compiled)?;
        let original = pixels(&compiled)?;
        assert_eq!([original.width(), original.height()], [8196, 8]);
        for x in [1, 4097, 8193] {
            assert_eq!(original.pixel(x, 1), Color(0xff0000ff));
            assert_eq!(original.pixel(x, 5), Color(0x0000ffff));
        }

        if use_interpreter {
            interpreted.invoke("next-request", &[])?;
        } else {
            compiled.invoke_next_request();
        }
        wait_for_file(|| {
            frame(renderer, &compiled)?;
            Ok(pixels(&compiled)?.is_valid())
        })?;
        let updated = pixels(&compiled)?;
        for x in [1, 4097, 8193] {
            assert_eq!(updated.pixel(x, 1), Color(0x00ff00ff));
            assert_eq!(updated.pixel(x, 5), Color(0xffff00ff));
        }
    }
    Ok(())
}

fn exercise_qt_compositing(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let compiled = CanvasQtCompositing::new();
    let interpreted = program.create("CanvasQtCompositing")?;
    let input = Interaction::default();
    let scene = compiled.render();
    let interpreted = interpreted.try_render()?;
    let aot = renderer.snapshot(&scene, 96, 48, 1.0, &input)?;
    let dynamic = renderer.snapshot(&interpreted, 96, 48, 1.0, &input)?;
    assert_same_pixels(&aot.rgba, &dynamic.rgba);

    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    let white = [255; 4];
    for (x, inside) in [(0, blue), (16, blue), (32, red), (48, white), (64, red)] {
        assert_eq!(aot.pixel(x + 4, 4), Some(inside), "inside panel {x}");
        assert_eq!(aot.pixel(x + 12, 4), Some(red), "outside panel {x}");
    }
    let alpha = aot.pixel(84, 4).ok_or("missing half-opacity copy pixel")?;
    assert!(
        alpha
            .iter()
            .zip([128, 128, 255, 255])
            .all(|(a, b)| a.abs_diff(b) <= 1),
        "{alpha:?}"
    );
    assert_eq!(aot.pixel(92, 4), Some(red));
    assert_eq!(aot.pixel(6, 21), Some([0, 128, 0, 255]));
    assert_eq!(aot.pixel(23, 24), Some(white));
    assert_eq!(aot.pixel(30, 24), Some(red));
    assert_eq!(aot.pixel(36, 20), Some(blue));
    assert_eq!(aot.pixel(40, 24), Some(red));
    assert_eq!(aot.pixel(33, 17), Some(red));
    assert_eq!(aot.pixel(52, 28), Some(white));
    assert_eq!(aot.pixel(60, 28), Some(red));
    // Qt's sharp shadow applies the operator over its own image rectangle.
    assert_eq!(aot.pixel(68, 20), Some(blue));
    assert_eq!(aot.pixel(73, 20), Some([0, 0, 0, 255]));
    assert_eq!(aot.pixel(78, 20), Some(red));
    assert_eq!(aot.pixel(68, 28), Some(white));
    assert_eq!(aot.pixel(76, 28), Some(red));
    assert_eq!(aot.pixel(92, 20), Some(red));
    assert_eq!(aot.pixel(82, 28), Some(blue));
    assert_eq!(aot.pixel(88, 28), Some(red));
    for (x, pixel) in [
        (15, blue),
        (17, [0, 0, 0, 255]),
        (21, [0, 0, 0, 255]),
        (22, white),
    ] {
        assert_eq!(aot.pixel(x, 36), Some(pixel), "scaled shadow at {x}");
    }
    let hidpi = renderer.snapshot(&scene, 192, 96, 2.0, &input)?;
    let hidpi_dynamic = renderer.snapshot(&interpreted, 192, 96, 2.0, &input)?;
    assert_same_pixels(&hidpi.rgba, &hidpi_dynamic.rgba);
    assert_eq!(hidpi.pixel(42, 72), Some([0, 0, 0, 255]));
    assert_eq!(hidpi.pixel(44, 72), Some(white));
    let dual_source = wgpu::Features::DUAL_SOURCE_BLENDING;
    assert_eq!(
        renderer.device.features().contains(dual_source),
        std::env::var_os("XRACK_DISABLE_DUAL_SOURCE_BLENDING").is_none()
            && renderer.adapter.features().contains(dual_source)
    );
    // Qt 6.8.3, antialiasing enabled, at scale 1. Include repeated Copy on
    // the same region to ensure each draw sees the previous draw's result.
    for (x, y, expected) in [
        (50, 20, [64, 0, 191, 255]),
        (82, 20, [255, 96, 96, 255]),
        (83, 20, [255, 128, 128, 255]),
        (34, 36, [112, 191, 144, 255]),
        (35, 36, [128, 255, 128, 255]),
        (66, 36, [159, 127, 223, 255]),
        (67, 36, [127, 127, 255, 255]),
    ] {
        let actual = aot.pixel(x, y).ok_or("missing coverage pixel")?;
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 1),
            "pixel {x},{y}: {actual:?}, Qt {expected:?}"
        );
    }
    Ok(())
}

fn exercise_qt_primitive_blend(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let compiled = canvas_effects_ui::CanvasPrimitiveBlendParity::new();
    let interpreted = program.create("CanvasPrimitiveBlendParity")?;
    let input = Interaction::default();
    let aot = renderer.snapshot(&compiled.render(), 264, 48, 1.0, &input)?;
    let dynamic = renderer.snapshot(interpreted.try_render()?.as_ref(), 264, 48, 1.0, &input)?;
    assert_same_pixels(&aot.rgba, &dynamic.rgba);

    let expect = |x, y, rgb: [u8; 3]| {
        let actual = aot.pixel(x, y).ok_or("missing blend comparison pixel")?;
        assert!(
            actual[3] == 255 && actual[..3].iter().zip(rgb).all(|(a, b)| a.abs_diff(b) <= 2),
            "pixel {x},{y}: {actual:?}, Qt {rgb:?}",
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    // From Qt 6.8.3: foreground only, foreground over the shadow, shadow only.
    let modes = [
        [[178, 124, 76], [111, 77, 48], [127, 95, 64]],
        [[223, 185, 140], [223, 185, 140], [204, 153, 102]],
        [[217, 166, 102], [203, 129, 64], [185, 115, 64]],
        [[198, 153, 102], [127, 95, 64], [127, 95, 64]],
        [[204, 156, 115], [204, 156, 115], [204, 153, 102]],
        [[230, 204, 153], [230, 204, 153], [204, 153, 102]],
        [[195, 122, 51], [106, 47, 32], [127, 95, 64]],
        [[217, 166, 102], [159, 115, 64], [127, 95, 64]],
        [[210, 158, 102], [195, 135, 78], [188, 129, 78]],
        [[108, 79, 64], [108, 79, 64], [204, 153, 102]],
        [[146, 137, 115], [146, 137, 115], [204, 153, 102]],
    ];
    for (index, mode) in modes.into_iter().enumerate() {
        let x = index as u32 * 24;
        expect(x + 1, 7, [204, 153, 102])?;
        for (offset, rgb) in [4, 7, 16].into_iter().zip(mode) {
            expect(x + offset, 7, rgb)?;
        }
    }
    for (x, y, rgb) in [
        (3, 31, [111, 108, 62]),
        (6, 31, [69, 48, 30]),
        (8, 31, [111, 77, 48]),
        (14, 31, [69, 67, 39]),
        (17, 31, [79, 59, 40]),
    ] {
        expect(x, y, rgb)?;
    }
    Ok(())
}

fn exercise_current_path(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasCurrentPathParity::new();
    let interpreted = program.create("CanvasCurrentPathParity")?;
    compiled.invoke_check_curve_hits();
    interpreted.invoke("check-curve-hits", &[])?;
    assert!(compiled.get_curved_hits());
    assert!(compiled.get_transformed_curve_hits());
    for name in ["curved-hits", "transformed-curve-hits"] {
        assert_eq!(interpreted.get(name)?, HostValue::Bool(true), "{name}");
    }
    compiled.invoke_draw_samples();
    interpreted.invoke("draw-samples", &[])?;

    for name in ["translated-hit", "restored-hit"] {
        assert_eq!(interpreted.get(name)?, HostValue::Bool(true), "{name}");
    }
    assert!(compiled.get_translated_hit());
    assert!(compiled.get_restored_hit());
    assert!(!compiled.get_singular_hit());
    assert_eq!(interpreted.get("singular-hit")?, HostValue::Bool(false));
    assert!(!compiled.get_path().is_empty());
    assert_eq!(
        interpreted.get("path")?,
        HostValue::String(compiled.get_path())
    );

    let aot = draw_canvas_at_scale(renderer, &compiled.render(), 1.0)?;
    let interpreted_frame =
        draw_canvas_at_scale(renderer, interpreted.try_render()?.as_ref(), 1.0)?;
    // Independently rasterized curve edges can differ by one RGBA8 step.
    assert_eq!(aot.rgba.len(), interpreted_frame.rgba.len());
    let different = aot
        .rgba
        .iter()
        .zip(&interpreted_frame.rgba)
        .position(|(a, b)| a.abs_diff(*b) > 1);
    assert_eq!(
        different, None,
        "current-path raster differs at {different:?}"
    );
    // Qt 6.8.3 keeps the initial edges while translating the final vertex.
    assert_eq!(aot.pixel(8, 3), Some([255, 0, 0, 255]));
    assert_eq!(aot.pixel(23, 5), Some([255; 4]));
    assert_eq!(aot.pixel(37, 5), Some([255, 0, 0, 255]));
    assert_eq!(aot.pixel(27, 8), Some([255; 4]));
    assert_eq!(aot.pixel(40, 19), Some([0, 255, 0, 255]));
    assert_eq!(aot.pixel(53, 22), Some([255; 4]));
    assert_eq!(aot.pixel(54, 8), Some([255, 128, 0, 255]));
    assert_eq!(aot.pixel(49, 24), Some([0, 0, 255, 255]));
    assert_eq!(aot.pixel(49, 29), Some([0, 0, 255, 255]));
    assert_eq!(aot.pixel(14, 40), Some([0, 0, 255, 255]));
    assert_eq!(aot.pixel(48, 40), Some([0, 0, 255, 255]));
    assert_eq!(aot.pixel(56, 27), Some([0, 0, 255, 255]));
    for (x, y) in [(5, 16), (17, 17), (26, 36), (28, 14)] {
        assert_eq!(aot.pixel(x, y), Some([128, 0, 128, 255]));
    }

    compiled.invoke_clear_all();
    interpreted.invoke("clear-all", &[])?;
    assert!(compiled.get_path().is_empty());
    assert_eq!(interpreted.get("path")?, HostValue::String(String::new()));
    let aot = draw_canvas_at_scale(renderer, &compiled.render(), 1.0)?;
    let interpreted_frame =
        draw_canvas_at_scale(renderer, interpreted.try_render()?.as_ref(), 1.0)?;
    assert_same_pixels(&aot.rgba, &interpreted_frame.rgba);
    assert!(aot.rgba.iter().all(|value| *value == 255));
    Ok(())
}

fn exercise_canvas_gradient_edits(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasGradientEdits::new();
    let interpreted = program.create("CanvasGradientEdits")?;
    compiled.invoke_draw_samples();
    interpreted.invoke("draw-samples", &[])?;
    let aot = draw_canvas_at_scale(renderer, &compiled.render(), 1.0)?;
    let dynamic = draw_canvas_at_scale(renderer, interpreted.try_render()?.as_ref(), 1.0)?;
    assert_same_pixels(&aot.rgba, &dynamic.rgba);
    // Qt Quick 6.11.3, offscreen software rendering at 1x.
    for (x, y, qt) in [
        (0, 1, [16, 16, 16, 255]),
        (3, 1, [112, 112, 112, 255]),
        (7, 1, [239, 239, 239, 255]),
        (3, 3, [112, 112, 112, 255]),
        (3, 5, [255, 0, 0, 255]),
        (0, 7, [255, 0, 0, 255]),
        (3, 7, [159, 0, 96, 255]),
        (7, 7, [0, 0, 255, 255]),
        (0, 9, [0, 255, 0, 255]),
        (3, 9, [0, 159, 96, 255]),
        (7, 9, [0, 0, 255, 255]),
        (3, 11, [112, 112, 112, 255]),
        (0, 15, [0, 255, 0, 255]),
        (7, 15, [0, 0, 255, 255]),
        (16, 5, [96, 32, 255, 255]),
        (28, 5, [0, 174, 64, 255]),
        (18, 28, [255, 128, 0, 255]),
        (9, 28, [255; 4]),
        (34, 24, [0, 255, 255, 255]),
        (28, 24, [255; 4]),
        (3, 35, [255, 112, 112, 255]),
    ] {
        let actual = aot.pixel(x, y).ok_or("missing Canvas gradient pixel")?;
        assert!(
            actual.iter().zip(qt).all(|(a, b)| a.abs_diff(b) <= 1),
            "({x}, {y}): {actual:?} != {qt:?}"
        );
    }
    Ok(())
}

fn exercise_create_canvas_image_data(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasCreateImageData::new();
    let interpreted = program.create("CanvasCreateImageData")?;
    {
        let _scope = renderer.canvas_callback_scope(compiled.render_shared());
        compiled.invoke_draw_samples();
    }
    {
        let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
        interpreted.invoke("draw-samples", &[])?;
    }

    assert!(compiled.get_pixels_ok());
    assert_eq!(interpreted.get("pixels-ok")?, HostValue::Bool(true));
    let aot = draw_canvas_at_scale(renderer, &compiled.render(), 1.0)?;
    let dynamic = draw_canvas_at_scale(renderer, interpreted.try_render()?.as_ref(), 1.0)?;
    assert_same_pixels(&aot.rgba, &dynamic.rgba);
    assert_eq!(aot.pixel(2, 2), Some([255, 127, 127, 255]));
    assert_eq!(aot.pixel(3, 2), Some([255; 4]));
    assert_eq!(aot.pixel(10, 2), Some([252, 136, 109, 255]));
    Ok(())
}

fn exercise_sync_canvas_pixels(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    renderer.set_canvas_device_scale(1.0);
    let mut compiled = canvas_effects_ui::CanvasSyncPixels::new();
    let interpreted = program.create("CanvasSyncPixels")?;
    {
        let _scope = renderer.canvas_callback_scope(compiled.render_shared());
        compiled.invoke_draw_samples();
    }
    {
        let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
        interpreted.invoke("draw-samples", &[])?;
    }

    for (name, actual, expected) in [
        ("first", compiled.get_first(), 0xff0000ff),
        ("changed", compiled.get_changed(), 0x0000ffff),
        ("frozen", compiled.get_frozen(), 0xff0000ff),
        ("latest", compiled.get_latest(), 0x0000ffff),
        ("outside", compiled.get_outside(), 0x00000000),
        (
            "current-texture",
            compiled.get_current_texture(),
            0x0000ffff,
        ),
        ("offscreen", compiled.get_offscreen(), 0x00ff00ff),
        ("viewport", compiled.get_viewport(), 0x00ff00ff),
        ("partial-alpha", compiled.get_partial_alpha(), 0xff800080),
        ("transformed", compiled.get_transformed(), 0x00ff00ff),
        ("clipped", compiled.get_clipped(), 0xff0000ff),
        ("multiplied", compiled.get_multiplied(), 0x00ff00ff),
        ("cleared", compiled.get_cleared(), 0x00000000),
    ] {
        assert_eq!(actual, Color(expected), "{name}");
        assert_eq!(
            interpreted.get(name)?,
            HostValue::Color(Color(expected)),
            "{name}"
        );
    }
    assert!(compiled.get_invalid_region());
    assert_eq!(interpreted.get("invalid-region")?, HostValue::Bool(true));
    assert!(compiled.get_padded_range());
    assert_eq!(interpreted.get("padded-range")?, HostValue::Bool(true));
    assert!(compiled.get_top_to_bottom());
    assert_eq!(interpreted.get("top-to-bottom")?, HostValue::Bool(true));
    let aot = draw_canvas_at_scale(renderer, &compiled.render(), 1.0)?;
    let dynamic = draw_canvas_at_scale(renderer, interpreted.try_render()?.as_ref(), 1.0)?;
    assert_same_pixels(&aot.rgba, &dynamic.rgba);
    assert_eq!(aot.pixel(1, 1), Some([0, 255, 0, 255]));
    assert_eq!(aot.pixel(13, 1), Some([255, 0, 0, 255]));
    assert_eq!(aot.pixel(23, 1), Some([0, 0, 255, 255]));
    Ok(())
}

fn exercise_sync_gpu_canvas(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    use xrack_renderer_wgpu::{
        SceneTextureContext, SceneTextureDescriptor, SceneTextureFormat, SceneTextureProvider,
        register_scene_texture,
    };

    struct Feed(wgpu::Texture);
    impl SceneTextureProvider for Feed {
        fn descriptor(&self) -> SceneTextureDescriptor {
            SceneTextureDescriptor {
                size: [8, 8],
                format: SceneTextureFormat::Srgb8,
                mipmaps: false,
                storage: false,
            }
        }

        fn record(&self, ctx: SceneTextureContext<'_>) -> Result<(), String> {
            ctx.encoder.copy_texture_to_texture(
                self.0.as_image_copy(),
                ctx.texture.as_image_copy(),
                self.0.size(),
            );
            Ok(())
        }
    }

    let mut compiled = canvas_effects_ui::CanvasGpuReadbackProbe::new();
    let interpreted = program.create("CanvasGpuReadbackProbe")?;
    let texture = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Canvas external GPU-only test source"),
        size: wgpu::Extent3d {
            width: 8,
            height: 8,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let register = register_scene_texture("canvas-gpu-test", Feed(texture.clone()))?;
    let view = texture.create_view(&Default::default());
    for (clear, tint, expected) in [
        (wgpu::Color::GREEN, Color(0x0000ffff), Color(0x00ff00ff)),
        (wgpu::Color::BLUE, Color(0xffff00ff), Color(0x0000ffff)),
    ] {
        let mut encoder = renderer.device.create_command_encoder(&Default::default());
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        }));
        renderer.queue.submit([encoder.finish()]);
        register.invalidate();
        compiled.set_scene_tint(tint);
        interpreted.set("scene-tint", HostValue::Color(tint))?;
        {
            let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(compiled.render()));
            compiled.invoke_capture();
        }
        {
            let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
            interpreted.invoke("capture", &[])?;
        }
        assert_eq!(compiled.get_scene_edge(), tint);
        assert_eq!(compiled.get_scene_center(), Color(0xff0000ff));
        assert_eq!(compiled.get_native_pixel(), expected);
        assert_eq!(compiled.get_native_snapshot(), expected);
        for (name, color) in [
            ("scene-edge", tint),
            ("scene-center", Color(0xff0000ff)),
            ("native-pixel", expected),
            ("native-snapshot", expected),
        ] {
            assert_eq!(interpreted.get(name)?, HostValue::Color(color), "{name}");
        }
    }
    Ok(())
}

fn exercise_sync_canvas_export(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    for scale in [1.0, 2.0] {
        let mut compiled = canvas_effects_ui::CanvasSyncExportProbe::new();
        let interpreted = program.create("CanvasSyncExportProbe")?;
        renderer.set_canvas_device_scale(scale);
        let directory = tempfile::tempdir()?;
        let paths = |stem: &str| {
            ["default", "sized", "ignored"].map(|kind| {
                directory
                    .path()
                    .join(format!("{stem}-{kind} #%25.png"))
                    .to_string_lossy()
                    .into_owned()
            })
        };
        let [default_file, sized_file, ignored_file] = paths("aot");
        {
            let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(compiled.render()));
            compiled.invoke_capture(
                default_file.clone(),
                sized_file.clone(),
                ignored_file.clone(),
            );
        }
        assert!(compiled.get_saved() && compiled.get_sized());
        assert!(!compiled.get_invalid_file());
        assert_eq!(compiled.get_failed_url(), "data:,");

        let dynamic_files = paths("interpreter");
        {
            let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
            interpreted.invoke("capture", &dynamic_files.clone().map(HostValue::String))?;
        }
        assert_eq!(interpreted.get("saved")?, HostValue::Bool(true));
        assert_eq!(interpreted.get("sized")?, HostValue::Bool(true));
        assert_eq!(interpreted.get("invalid-file")?, HostValue::Bool(false));
        assert_eq!(
            interpreted.get("failed-url")?,
            HostValue::String("data:,".into())
        );
        let url = compiled.get_data_url();
        assert_eq!(interpreted.get("data-url")?, HostValue::String(url.clone()));
        let bytes = [default_file, sized_file, ignored_file].map(std::fs::read);
        let [default, sized, ignored] = bytes;
        let files = [default?, sized?, ignored?];
        for (file, expected) in dynamic_files.iter().zip(&files) {
            assert_eq!(&std::fs::read(file)?, expected);
        }
        let payload = url
            .strip_prefix("data:image/png;base64,")
            .ok_or("missing PNG data URL")?;
        assert_eq!(
            base64::engine::general_purpose::STANDARD.decode(payload)?,
            files[0]
        );

        let default = xrack_assets::decode_png(&files[0])?;
        let side = (16.0 * scale) as usize;
        assert_eq!(default.size, [side as u32; 2]);
        assert_eq!(&default.rgba[..4], &[0, 0, 255, 128]);
        assert_eq!(&default.rgba[(side - 1) * 4..side * 4], &[0; 4]);
        let sized = xrack_assets::decode_png(&files[1])?;
        assert_eq!(sized.size, [12, 4]);
        assert_eq!(&sized.rgba[..4], &[0, 255, 0, 255]);
        let last_pixel = if scale == 1.0 {
            [0, 0, 255, 128]
        } else {
            [0, 255, 0, 255]
        };
        assert_eq!(&sized.rgba[44..48], &last_pixel);
        let ignored = xrack_assets::decode_png(&files[2])?;
        assert_eq!(ignored.size, [3, 2]);
    }
    renderer.set_canvas_device_scale(1.0);
    Ok(())
}

fn exercise_canvas_availability(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasReadyProbe::new();
    let interpreted = program.create("CanvasReadyProbe")?;
    assert!(!compiled.get_ready());
    assert_eq!(interpreted.get("ready")?, HostValue::Bool(false));
    assert!(renderer.prepare_canvas_frame(&compiled.render()));
    assert!(renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref()));
    assert!(compiled.get_ready());
    assert_eq!(interpreted.get("ready")?, HostValue::Bool(true));
    assert!(compiled.get_readable());
    assert_eq!(interpreted.get("readable")?, HostValue::Bool(true));
    assert_eq!(compiled.get_paints(), 0);
    assert_eq!(interpreted.get("paints")?, HostValue::Int(0));

    compiled.set_extent(Length(20.0));
    interpreted.set("extent", HostValue::Length(Length(20.0)))?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        assert!(!renderer.prepare_canvas_frame(scene));
        let layout = renderer.layout(scene, Size::new(64.0, 48.0));
        let now = std::time::Instant::now();
        let mut timers = TimerQueue::default();
        timers.sync(now, WindowEffects::collect(scene, &layout).timers());
        for delivery in timers.frame_deliveries(now) {
            delivery.fire();
        }
    }

    assert_eq!(compiled.get_ready_events(), 1);
    assert_eq!(compiled.get_hidden_ready_events(), 1);
    assert_eq!(interpreted.get("ready-events")?, HostValue::Int(1));
    assert_eq!(interpreted.get("hidden-ready-events")?, HostValue::Int(1));
    assert_eq!(compiled.get_paints(), 1);
    assert_eq!(interpreted.get("paints")?, HostValue::Int(1));
    assert!(compiled.get_paint_saw_ready());
    assert_eq!(interpreted.get("paint-saw-ready")?, HostValue::Bool(true));
    Ok(())
}

#[test]
fn canvas_offscreen_paint_waits_for_gpu_completion() -> Result<(), Box<dyn std::error::Error>> {
    let path = Runfiles::create()?
        .rlocation(std::env::var("XRACK_CANVAS_EFFECTS_SOURCE")?)
        .ok_or("missing Canvas effects test source")?;
    let program = load_canvas_program(&path)?;
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(gpu)?;
    let size = Size::new(64.0, 48.0);
    let wait_for_gpu = |renderer: &Renderer| {
        renderer.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(5)),
        })
    };
    #[derive(Clone, Copy, Debug)]
    enum Offscreen {
        TransparentCanvas,
        TransparentAncestor,
        ClippedAncestor,
        RotatedOutsideRoundedClip,
        NestedRoundedClips,
        TextureOnlyCanvas,
        TextureOnlyAncestor,
        ResizedCanvas { explicit_viewport: bool },
    }
    let offscreen = |mut scene: Node, placement| {
        let parent = &mut scene.children[0];
        match placement {
            Offscreen::TransparentCanvas => {
                parent.children[0].properties.insert("opacity", 0.0.into());
            }
            Offscreen::TransparentAncestor => {
                parent.properties.insert("opacity", 0.0.into());
            }
            Offscreen::ClippedAncestor => {
                parent.properties.insert("x", Length(100.0).into());
            }
            Offscreen::RotatedOutsideRoundedClip => {
                parent.properties.insert("height", Length(32.0).into());
                parent
                    .properties
                    .insert("border-radius", Length(16.0).into());
                parent.properties.insert("clip", true.into());
                let drawing = &mut parent.children[0];
                drawing.properties.insert("x", Length(17.0).into());
                drawing.properties.insert("y", Length(-18.0).into());
                drawing.properties.insert(
                    "transform",
                    xrack_runtime::Transform2D::rotation(15.0).into(),
                );
            }
            Offscreen::NestedRoundedClips => {
                let mut nested = Node::new(xrack_runtime::ItemKind::Rectangle, None);
                for source in [&mut *parent, &mut nested] {
                    source.properties.insert("width", Length(32.0).into());
                    source.properties.insert("height", Length(32.0).into());
                    source
                        .properties
                        .insert("border-radius", Length(16.0).into());
                    source.properties.insert("clip", true.into());
                }
                nested.properties.insert("x", Length(24.0).into());
                nested.properties.insert("y", Length(24.0).into());
                nested.children.push(parent.children.remove(0));
                parent.children.push(nested);
            }
            Offscreen::TextureOnlyCanvas | Offscreen::TextureOnlyAncestor => {
                let source = if matches!(placement, Offscreen::TextureOnlyCanvas) {
                    &mut parent.children[0]
                } else {
                    parent
                };
                source.properties.insert("texture-only", true.into());
                source
                    .properties
                    .insert("texture-source", "unused-paint-output".to_owned().into());
            }
            Offscreen::ResizedCanvas { explicit_viewport } => {
                for axis in ["width", "height"] {
                    let fill = xrack_runtime::Percent(1.0).into();
                    parent.properties.insert(axis, fill);
                    parent.children[0]
                        .properties
                        .insert(axis, xrack_runtime::Percent(1.0).into());
                }
                let canvas = &mut parent.children[0];
                canvas.properties.insert("opacity", 0.0.into());
                if explicit_viewport {
                    for (name, value) in [
                        ("canvas-view-w", 50.0),
                        ("canvas-view-h", 40.0),
                        ("border-radius", 4.0),
                    ] {
                        canvas.properties.insert(name, Length(value).into());
                    }
                }
            }
        }
        scene
    };
    for placement in [
        Offscreen::TransparentCanvas,
        Offscreen::TransparentAncestor,
        Offscreen::ClippedAncestor,
        Offscreen::RotatedOutsideRoundedClip,
        Offscreen::NestedRoundedClips,
        Offscreen::TextureOnlyCanvas,
        Offscreen::TextureOnlyAncestor,
        Offscreen::ResizedCanvas {
            explicit_viewport: false,
        },
        Offscreen::ResizedCanvas {
            explicit_viewport: true,
        },
    ] {
        let mut aot = canvas_effects_ui::CanvasOffscreenPaintProbe::new();
        let interpreted = program.create("CanvasOffscreenPaintProbe")?;
        aot.set_show_drawing(true);
        interpreted.set("show-drawing", HostValue::Bool(true))?;
        for scene in [aot.render(), interpreted.try_render()?.as_ref().clone()] {
            let scene = std::rc::Rc::new(offscreen(scene, placement));
            assert!(renderer.prepare_canvas_frame(&scene));
            let layout = renderer.layout(&scene, size);
            let effects = WindowEffects::collect(&scene, &layout);
            let now = std::time::Instant::now();
            let mut timers = TimerQueue::default();
            timers.sync(now, effects.timers());
            let _scope = renderer.canvas_callback_scope(scene);
            assert_eq!(
                timers
                    .frame_deliveries(now)
                    .into_iter()
                    .map(|delivery| usize::from(delivery.fire()))
                    .sum::<usize>(),
                1
            );
        }
        assert_eq!(aot.get_paints(), 1);
        assert_eq!(interpreted.get("paints")?, HostValue::Int(1));
        assert_eq!(aot.get_sampled(), Color(0xff0000ff));
        assert_eq!(
            interpreted.get("sampled")?,
            HostValue::Color(Color(0xff0000ff))
        );

        let scenes = [
            offscreen(aot.render(), placement),
            offscreen(interpreted.try_render()?.as_ref().clone(), placement),
        ];
        let mut frames = [
            renderer.snapshot(&scenes[0], 64, 48, 1.0, &Interaction::default())?,
            renderer.snapshot(&scenes[1], 64, 48, 1.0, &Interaction::default())?,
        ];
        for (scene, frame) in scenes.iter().zip(&frames) {
            if matches!(placement, Offscreen::ResizedCanvas { .. }) {
                let bounds = frame.layout.children[0].children[0].bounds;
                assert_eq!([bounds.width, bounds.height], [64.0, 48.0]);
            }
            assert_eq!(frame.pixel(1, 1), frame.pixel(60, 40));
            if matches!(
                placement,
                Offscreen::RotatedOutsideRoundedClip | Offscreen::NestedRoundedClips
            ) {
                let clear = frame.pixel(60, 40).ok_or("missing window background")?;
                assert!(frame.rgba.chunks_exact(4).all(|pixel| pixel == clear));
            }
            assert!(
                renderer.finish_canvas_frame(scene, &frame.layout),
                "{placement:?}"
            );
        }
        assert_eq!(aot.get_paint_completions(), 0, "{placement:?}");
        assert_eq!(interpreted.get("paint-completions")?, HostValue::Int(0));
        wait_for_gpu(&renderer)?;
        if matches!(placement, Offscreen::ResizedCanvas { .. }) {
            for (scene, frame) in scenes.iter().zip(&mut frames) {
                *frame = renderer.snapshot(scene, 40, 36, 1.0, &Interaction::default())?;
                let bounds = frame.layout.children[0].children[0].bounds;
                assert_eq!([bounds.width, bounds.height], [40.0, 36.0]);
                assert!(renderer.finish_canvas_frame(scene, &frame.layout));
            }
            assert_eq!(
                aot.get_paint_completions(),
                0,
                "resized viewport is still drawing"
            );
            assert_eq!(interpreted.get("paint-completions")?, HostValue::Int(0));
            wait_for_gpu(&renderer)?;
        }
        for (scene, frame) in scenes.iter().zip(&frames) {
            renderer.finish_canvas_frame(scene, &frame.layout);
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
        assert_eq!(aot.get_paint_completions(), 1);
        assert_eq!(interpreted.get("paint-completions")?, HostValue::Int(1));
    }
    Ok(())
}

#[test]
fn offscreen_canvas_painted_waits_for_the_current_texture_revision()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::Cell, rc::Rc};
    use xrack_renderer_wgpu::{
        SceneTextureContext, SceneTextureDescriptor, SceneTextureFormat, SceneTextureProvider,
        register_scene_texture,
    };

    struct Feed {
        color: Rc<Cell<wgpu::Color>>,
        submissions: Rc<Cell<u32>>,
    }
    impl SceneTextureProvider for Feed {
        fn descriptor(&self) -> SceneTextureDescriptor {
            SceneTextureDescriptor {
                size: [8, 8],
                format: SceneTextureFormat::Srgb8,
                mipmaps: false,
                storage: false,
            }
        }

        fn record(&self, ctx: SceneTextureContext<'_>) -> Result<(), String> {
            self.submissions.set(self.submissions.get() + 1);
            drop(ctx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: ctx.target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(self.color.get()),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            }));
            Ok(())
        }
    }

    let path = Runfiles::create()?
        .rlocation(std::env::var("XRACK_CANVAS_EFFECTS_SOURCE")?)
        .ok_or("missing Canvas effects test source")?;
    let program = load_canvas_program(&path)?;
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(gpu)?;
    for texture_only in [false, true] {
        let aot = canvas_effects_ui::CanvasOffscreenTexturePaintProbe::new();
        let interpreted = program.create("CanvasOffscreenTexturePaintProbe")?;
        let color = Rc::new(Cell::new(wgpu::Color::RED));
        let submissions = Rc::new(Cell::new(0));
        let registration = register_scene_texture(
            "offscreen-paint-revision",
            Feed {
                color: color.clone(),
                submissions: submissions.clone(),
            },
        )?;
        let scene_for_paint = |scene: Rc<Node>| {
            if !texture_only {
                return scene;
            }
            let mut scene = scene.as_ref().clone();
            scene.children[0].properties.insert("visible", false.into());
            let drawing = &mut scene.children[1];
            drawing.properties.insert("visible", true.into());
            drawing.properties.insert("texture-only", true.into());
            drawing.properties.insert(
                "texture-source",
                "texture-only-paint-revision".to_owned().into(),
            );
            Rc::new(scene)
        };
        for scene in [aot.render_shared(), interpreted.try_render()?].map(scene_for_paint) {
            assert!(renderer.prepare_canvas_frame(&scene));
            let layout = renderer.layout(&scene, Size::new(64.0, 48.0));
            let effects = WindowEffects::collect(&scene, &layout);
            let now = std::time::Instant::now();
            let mut timers = TimerQueue::default();
            timers.sync(now, effects.timers());
            for delivery in timers.frame_deliveries(now) {
                delivery.fire();
            }
        }
        let scenes = [aot.render_shared(), interpreted.try_render()?].map(scene_for_paint);
        for scene in &scenes {
            assert!(
                scene
                    .find("drawing")
                    .and_then(Node::window_registrations)
                    .is_some_and(|registrations| {
                        registrations
                            .canvas
                            .as_ref()
                            .is_some_and(|canvas| canvas.pending_paint())
                    })
            );
            let frame = draw_canvas_at_scale(&mut renderer, scene, 1.0)?;
            if texture_only {
                assert_eq!(frame.pixel(3, 3), frame.pixel(50, 30));
            } else {
                assert_eq!(frame.pixel(3, 3), Some([255, 0, 0, 255]));
            }
            assert!(renderer.finish_canvas_frame(scene, &frame.layout));
        }
        let wait_for_gpu = |renderer: &Renderer| {
            renderer.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(5)),
            })
        };
        wait_for_gpu(&renderer)?;
        let initial_submissions = submissions.get();
        assert!(initial_submissions > 0, "texture-only {texture_only}");
        color.set(wgpu::Color::BLUE);
        registration.invalidate();
        let mut layouts = Vec::new();
        for scene in &scenes {
            let frame = draw_canvas_at_scale(&mut renderer, scene, 1.0)?;
            if texture_only {
                assert_eq!(frame.pixel(3, 3), frame.pixel(50, 30));
            } else {
                assert_eq!(frame.pixel(3, 3), Some([0, 0, 255, 255]));
            }
            assert!(renderer.finish_canvas_frame(scene, &frame.layout));
            layouts.push(frame.layout);
        }
        assert!(
            submissions.get() > initial_submissions,
            "texture-only {texture_only}"
        );
        assert_eq!(aot.get_completed(), 0);
        assert_eq!(interpreted.get("completed")?, HostValue::Int(0));
        wait_for_gpu(&renderer)?;
        for (scene, layout) in scenes.iter().zip(&layouts) {
            renderer.finish_canvas_frame(scene, layout);
            renderer.finish_canvas_frame(scene, layout);
        }
        assert_eq!(aot.get_completed(), 1);
        assert_eq!(interpreted.get("completed")?, HostValue::Int(1));
    }
    Ok(())
}

fn exercise_offscreen_canvas_paint(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasOffscreenPaintProbe::new();
    let interpreted = program.create("CanvasOffscreenPaintProbe")?;
    let layout_size = Size::new(64.0, 48.0);
    let fire_frames = |renderer: &mut Renderer, scene: &Node| {
        let layout = renderer.layout(scene, layout_size);
        let effects = WindowEffects::collect(scene, &layout);
        let now = std::time::Instant::now();
        let mut timers = TimerQueue::default();
        timers.sync(now, effects.timers());
        let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(scene.clone()));
        timers
            .frame_deliveries(now)
            .into_iter()
            .map(|delivery| usize::from(delivery.fire()))
            .sum::<usize>()
    };

    let run_frame = |renderer: &mut Renderer, scene: &Node, scale: u32| {
        let frame = renderer.snapshot(
            scene,
            64 * scale,
            48 * scale,
            scale as f32,
            &Interaction::default(),
        )?;
        Ok::<_, String>(renderer.finish_canvas_frame(scene, &frame.layout))
    };
    let wait_for_gpu = |renderer: &Renderer| {
        renderer.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(5)),
        })
    };
    assert!(renderer.prepare_canvas_frame(&compiled.render()));
    assert!(renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref()));

    compiled.invoke_queue_frame();
    interpreted.invoke("queue-frame", &[])?;
    assert_eq!(fire_frames(renderer, &compiled.render()), 1);
    assert_eq!(fire_frames(renderer, interpreted.try_render()?.as_ref()), 1);
    assert_eq!(compiled.get_paints(), 1);
    assert_eq!(compiled.get_sampled(), Color(0xff0000ff));
    assert_eq!(interpreted.get("paints")?, HostValue::Int(1));
    assert_eq!(
        interpreted.get("sampled")?,
        HostValue::Color(Color(0xff0000ff))
    );
    assert_eq!(fire_frames(renderer, &compiled.render()), 0);
    assert_eq!(fire_frames(renderer, interpreted.try_render()?.as_ref()), 0);
    assert_eq!(compiled.get_animations(), 0);
    assert_eq!(interpreted.get("animations")?, HostValue::Int(0));

    // Wait for each submission to finish on the device before changing the
    // display settings. The UI still has to acknowledge the latest raster.
    for (scale, text_scale) in [(1, 1.0), (2, 1.0), (2, 1.5)] {
        renderer.set_text_scale(text_scale);
        assert!(run_frame(renderer, &compiled.render(), scale)?);
        assert!(run_frame(
            renderer,
            interpreted.try_render()?.as_ref(),
            scale
        )?);
        assert_eq!(
            compiled.get_paint_completions(),
            0,
            "scale {scale}, text {text_scale}"
        );
        assert_eq!(interpreted.get("paint-completions")?, HostValue::Int(0));
        wait_for_gpu(renderer)?;
    }
    assert!(run_frame(renderer, &compiled.render(), 2)?);
    assert!(run_frame(renderer, interpreted.try_render()?.as_ref(), 2)?);
    assert_eq!(compiled.get_paint_completions(), 1);
    assert_eq!(interpreted.get("paint-completions")?, HostValue::Int(1));
    assert!(!run_frame(renderer, &compiled.render(), 2)?);
    assert!(!run_frame(renderer, interpreted.try_render()?.as_ref(), 2)?);
    renderer.set_text_scale(1.0);

    compiled.set_hide_canvas(true);
    interpreted.set("hide-canvas", HostValue::Bool(true))?;
    compiled.invoke_repaint_region();
    interpreted.invoke("repaint-region", &[])?;
    assert_eq!(fire_frames(renderer, &compiled.render()), 1);
    assert_eq!(fire_frames(renderer, interpreted.try_render()?.as_ref()), 1);
    assert_eq!(compiled.get_paints(), 2);
    assert_eq!(compiled.get_region_x(), Length(2.0));
    assert_eq!(compiled.get_sampled(), Color(0x00ff00ff));
    assert_eq!(interpreted.get("paints")?, HostValue::Int(2));
    assert_eq!(interpreted.get("region-x")?, HostValue::Length(Length(2.0)));
    assert_eq!(
        interpreted.get("sampled")?,
        HostValue::Color(Color(0x00ff00ff))
    );

    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        assert_eq!(
            renderer
                .read_canvas_pixels(scene, "drawing", [1, 1], [1, 1])?
                .pixel(0, 0),
            Color(0x00ff00ff)
        );
        assert!(run_frame(renderer, scene, 1)?);
    }
    wait_for_gpu(renderer)?;
    assert!(run_frame(renderer, &compiled.render(), 1)?);
    assert!(run_frame(renderer, interpreted.try_render()?.as_ref(), 1)?);
    assert_eq!(compiled.get_paint_completions(), 2);
    assert_eq!(interpreted.get("paint-completions")?, HostValue::Int(2));

    compiled.set_hide_canvas(false);
    interpreted.set("hide-canvas", HostValue::Bool(false))?;
    compiled.set_show_drawing(true);
    interpreted.set("show-drawing", HostValue::Bool(true))?;
    compiled.invoke_repaint_region();
    interpreted.invoke("repaint-region", &[])?;
    assert_eq!(fire_frames(renderer, &compiled.render()), 1);
    assert_eq!(fire_frames(renderer, interpreted.try_render()?.as_ref()), 1);
    assert_eq!(compiled.get_animations(), 1);
    assert_eq!(interpreted.get("animations")?, HostValue::Int(1));
    assert_eq!(compiled.get_paints(), 2);
    assert_eq!(interpreted.get("paints")?, HostValue::Int(2));
    assert_eq!(fire_frames(renderer, &compiled.render()), 0);
    assert_eq!(fire_frames(renderer, interpreted.try_render()?.as_ref()), 0);
    compiled.invoke_repaint_region();
    interpreted.invoke("repaint-region", &[])?;
    assert_eq!(fire_frames(renderer, &compiled.render()), 1);
    assert_eq!(fire_frames(renderer, interpreted.try_render()?.as_ref()), 1);
    assert_eq!(compiled.get_paints(), 3);
    assert_eq!(interpreted.get("paints")?, HostValue::Int(3));
    assert_eq!(fire_frames(renderer, &compiled.render()), 0);
    assert_eq!(fire_frames(renderer, interpreted.try_render()?.as_ref()), 0);
    Ok(())
}

fn exercise_canvas_frame_schedule(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    type Compiled = canvas_effects_ui::CanvasFrameScheduleProbe;
    let mut compiled = Compiled::new();
    let interpreted = program.create("CanvasFrameScheduleProbe")?;
    renderer.prepare_canvas_frame(&compiled.render());
    renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref());
    let tick = |renderer: &mut Renderer,
                compiled: &Compiled,
                interpreted: &xrack_interpreter::Instance,
                deliveries: usize,
                trace: i64|
     -> Result<(), Box<dyn std::error::Error>> {
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let layout = renderer.layout(scene, Size::new(64.0, 48.0));
            let effects = WindowEffects::collect(scene, &layout);
            let now = std::time::Instant::now();
            let mut timers = TimerQueue::default();
            timers.sync(now, effects.timers());
            let batch = timers.frame_deliveries(now);
            assert_eq!(batch.len(), deliveries, "expected trace {trace}");
            for delivery in batch {
                assert!(delivery.fire());
            }
        }
        assert_eq!(compiled.get_trace(), trace);
        assert_eq!(interpreted.get("trace")?, HostValue::Int(trace));
        Ok(())
    };
    let region = |compiled: &Compiled,
                  interpreted: &xrack_interpreter::Instance,
                  x,
                  width|
     -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(compiled.get_region_x(), Length(x));
        assert_eq!(compiled.get_region_width(), Length(width));
        assert_eq!(interpreted.get("region-x")?, HostValue::Length(Length(x)));
        assert_eq!(
            interpreted.get("region-width")?,
            HostValue::Length(Length(width))
        );
        Ok(())
    };
    tick(renderer, &compiled, &interpreted, 1, 1)?;
    region(&compiled, &interpreted, 0.0, 16.0)?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let frame = renderer.snapshot(scene, 64, 48, 1.0, &Interaction::default())?;
        assert!(renderer.finish_canvas_frame(scene, &frame.layout));
    }
    assert_eq!(compiled.get_completions(), 1);
    assert_eq!(interpreted.get("completions")?, HostValue::Int(1));
    // Each row selects a fresh input batch, then samples host frames in order.
    for (tag, samples) in [
        (0, [(1, 2), (0, 2)]),
        (1, [(1, 21), (0, 21)]),
        (2, [(1, 2), (1, 23)]),
        (3, [(1, 21), (1, 213)]),
    ] {
        compiled.invoke_clear_trace();
        interpreted.invoke("clear-trace", &[])?;
        compiled.invoke_start(tag);
        interpreted.invoke("start", &[HostValue::Int(tag)])?;
        for (deliveries, trace) in samples {
            tick(renderer, &compiled, &interpreted, deliveries, trace)?;
        }
        match tag {
            0 => {
                // An unrelated window draw does not schedule the pending repaint.
                for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
                    let frame = renderer.snapshot(scene, 64, 48, 1.0, &Interaction::default())?;
                    renderer.finish_canvas_frame(scene, &frame.layout);
                }
                tick(renderer, &compiled, &interpreted, 0, 2)?;
                assert_eq!(compiled.get_completions(), 1);
                assert_eq!(interpreted.get("completions")?, HostValue::Int(1));
                compiled.invoke_mark_next();
                interpreted.invoke("mark-next", &[])?;
                tick(renderer, &compiled, &interpreted, 1, 21)?;
                region(&compiled, &interpreted, 1.0, 6.0)?;
            }
            2 => {
                tick(renderer, &compiled, &interpreted, 0, 23)?;
                compiled.invoke_cancelled_wake();
                interpreted.invoke("cancelled-wake", &[])?;
                tick(renderer, &compiled, &interpreted, 1, 231)?;
                region(&compiled, &interpreted, 1.0, 2.0)?;
            }
            _ => region(&compiled, &interpreted, 1.0, 6.0)?,
        }
    }
    for animate in [false, true] {
        compiled.invoke_clear_trace();
        interpreted.invoke("clear-trace", &[])?;
        compiled.invoke_repeat_paint(animate);
        interpreted.invoke("repeat-paint", &[HostValue::Bool(animate)])?;
        tick(renderer, &compiled, &interpreted, 1, 11)?;
        region(&compiled, &interpreted, 5.0, 2.0)?;
        if animate {
            tick(renderer, &compiled, &interpreted, 1, 113)?;
        } else {
            tick(renderer, &compiled, &interpreted, 0, 11)?;
        }
    }

    compiled.invoke_clear_trace();
    interpreted.invoke("clear-trace", &[])?;
    compiled.set_continuous(true);
    interpreted.set("continuous", HostValue::Bool(true))?;
    compiled.invoke_start(0);
    interpreted.invoke("start", &[HostValue::Int(0)])?;
    tick(renderer, &compiled, &interpreted, 1, 2)?;
    tick(renderer, &compiled, &interpreted, 1, 21)?;
    region(&compiled, &interpreted, 0.0, 16.0)?;
    Ok(())
}

fn exercise_canvas_frame_relay(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let tick = |renderer: &mut Renderer, scene: &Node, count: usize| {
        let layout = renderer.layout(scene, Size::new(32.0, 16.0));
        let effects = WindowEffects::collect(scene, &layout);
        let now = std::time::Instant::now();
        let mut timers = TimerQueue::default();
        timers.sync(now, effects.timers());
        let deliveries = timers.frame_deliveries(now);
        assert_eq!(deliveries.len(), count);
        for delivery in deliveries {
            assert!(delivery.fire());
        }
    };
    for (include_existing, current, next) in [(false, 21, 213), (true, 24, 243)] {
        let mut aot = canvas_effects_ui::CanvasFrameRelayProbe::new();
        let interpreted = program.create("CanvasFrameRelayProbe")?;
        renderer.prepare_canvas_frame(&aot.render());
        renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref());
        for scene in [&aot.render(), interpreted.try_render()?.as_ref()] {
            tick(renderer, scene, 2);
        }
        aot.invoke_queue(include_existing);
        interpreted.invoke("queue", &[HostValue::Bool(include_existing)])?;
        for (count, trace) in [(2, current), (1, next), (0, next)] {
            for scene in [&aot.render(), interpreted.try_render()?.as_ref()] {
                tick(renderer, scene, count);
            }
            assert_eq!(aot.get_trace(), trace);
            assert_eq!(interpreted.get("trace")?, HostValue::Int(trace));
        }
    }
    Ok(())
}

fn exercise_canvas_frame_handles(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasFrameHandleProbe::new();
    let interpreted = program.create("CanvasFrameHandleProbe")?;
    renderer.prepare_canvas_frame(&compiled.render());
    renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref());
    compiled.invoke_start();
    interpreted.invoke("start", &[])?;
    let mut handles =
        std::collections::BTreeSet::from([compiled.get_left_handle(), compiled.get_right_handle()]);
    for name in ["left-handle", "right-handle"] {
        let HostValue::Int(handle) = interpreted.get(name)? else {
            return Err(format!("missing Canvas {name}").into());
        };
        assert!(handles.insert(handle));
    }
    assert_eq!(handles.len(), 4);
    assert!(handles.into_iter().all(|handle| handle > 0));

    let now_millis = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    };
    let tick = |renderer: &mut Renderer, scene: &Node| {
        let layout = renderer.layout(scene, Size::new(64.0, 48.0));
        let effects = WindowEffects::collect(scene, &layout);
        let mut timers = TimerQueue::default();
        let now = std::time::Instant::now();
        timers.sync(now, effects.timers());
        for delivery in timers.frame_deliveries(now) {
            assert!(delivery.fire());
        }
    };
    let before = now_millis();
    tick(renderer, &compiled.render());
    tick(renderer, interpreted.try_render()?.as_ref());
    let after = now_millis();
    assert_eq!(compiled.get_left_callbacks(), 2);
    assert_eq!(compiled.get_right_callbacks(), 1);
    assert_eq!(compiled.get_hidden_callbacks(), 0);
    assert_eq!(compiled.get_zero_callbacks(), 1);
    assert!(compiled.get_common_batch_timestamp());
    for (name, count) in [
        ("left-callbacks", 2),
        ("right-callbacks", 1),
        ("hidden-callbacks", 0),
        ("zero-callbacks", 1),
    ] {
        assert_eq!(interpreted.get(name)?, HostValue::Int(count), "{name}");
    }
    assert_eq!(
        interpreted.get("common-batch-timestamp")?,
        HostValue::Bool(true)
    );
    for (name, timestamp) in [
        ("left-timestamp", compiled.get_left_timestamp()),
        ("right-timestamp", compiled.get_right_timestamp()),
    ] {
        assert!((before..=after).contains(&timestamp), "{name}: {timestamp}");
        let HostValue::Int(timestamp) = interpreted.get(name)? else {
            return Err(format!("missing Canvas {name}").into());
        };
        assert!((before..=after).contains(&timestamp), "{name}: {timestamp}");
    }
    compiled.set_reveal(true);
    interpreted.set("reveal", HostValue::Bool(true))?;
    tick(renderer, &compiled.render());
    tick(renderer, interpreted.try_render()?.as_ref());
    assert_eq!(compiled.get_hidden_callbacks(), 1);
    assert_eq!(interpreted.get("hidden-callbacks")?, HostValue::Int(1));
    Ok(())
}

fn exercise_canvas_dirty_regions(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    type Compiled = canvas_effects_ui::CanvasDirtyRegionProbe;
    let mut compiled = Compiled::new();
    let interpreted = program.create("CanvasDirtyRegionProbe")?;
    renderer.prepare_canvas_frame(&compiled.render());
    renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref());
    let tick = |renderer: &mut Renderer,
                compiled: &Compiled,
                interpreted: &xrack_interpreter::Instance,
                count: usize,
                expected: [&str; 3]|
     -> Result<(), Box<dyn std::error::Error>> {
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let layout = renderer.layout(scene, Size::new(64.0, 48.0));
            let now = std::time::Instant::now();
            let effects = WindowEffects::collect(scene, &layout);
            let mut timers = TimerQueue::default();
            timers.sync(now, effects.timers());
            let deliveries = timers.frame_deliveries(now);
            assert_eq!(deliveries.len(), count, "dirty rectangle {expected:?}");
            for delivery in deliveries {
                assert!(delivery.fire());
            }
        }
        assert_eq!(
            [
                compiled.get_plain_region(),
                compiled.get_tiled_region(),
                compiled.get_empty_region()
            ],
            expected
        );
        for (property, value) in ["plain-region", "tiled-region", "empty-region"]
            .into_iter()
            .zip(expected)
        {
            assert_eq!(
                interpreted.get(property)?,
                HostValue::String(value.to_string()),
                "{property}"
            );
        }
        Ok(())
    };
    let mark =
        |compiled: &mut Compiled, interpreted: &xrack_interpreter::Instance, values: [f64; 4]| {
            let [x, y, width, height] = values.map(Length);
            compiled.invoke_mark(x, y, width, height);
            interpreted.invoke(
                "mark",
                &values.map(|value| HostValue::Length(Length(value))),
            )
        };
    tick(
        renderer,
        &compiled,
        &interpreted,
        2,
        ["0,0,16,16", "0,0,24,24", ""],
    )?;
    compiled.set_record_pixels(true);
    interpreted.set("record-pixels", HostValue::Bool(true))?;
    mark(&mut compiled, &interpreted, [14.0, 2.0, 10.0, 3.0])?;
    tick(
        renderer,
        &compiled,
        &interpreted,
        3,
        ["14,2,10,3", "8,0,16,8", "14,2,10,3"],
    )?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let frame = renderer.snapshot(scene, 64, 48, 1.0, &Interaction::default())?;
        assert_eq!(frame.pixel(15, 3), Some([255, 0, 0, 255]));
        assert_eq!(frame.pixel(17, 3), Some([255; 4]));
        assert_eq!(frame.pixel(25, 3), Some([255; 4]));
        assert_eq!(frame.pixel(32, 3), Some([0, 255, 0, 255]));
        assert_eq!(frame.pixel(42, 3), Some([255; 4]));
        renderer.finish_canvas_frame(scene, &frame.layout);
    }
    compiled.set_record_pixels(false);
    interpreted.set("record-pixels", HostValue::Bool(false))?;
    for (values, expected) in [
        (
            [24.0, 2.0, 10.0, 3.0],
            ["24,2,10,3", "0,0,0,0", "24,2,10,3"],
        ),
        ([-1.5, 2.25, 5.5, 5.5], ["-2,2,6,6", "0,0,8,8", "-2,2,6,6"]),
        ([0.2, 0.3, 0.3, 0.2], ["0,0,0,0", "0,0,0,0", "0,0,0,0"]),
        ([8.0, 2.0, -4.0, 3.0], ["", "", ""]),
        ([18.0, 2.0, 0.6, 2.0], ["4,2,15,3", "0,0,24,8", "4,2,15,3"]),
    ] {
        compiled.invoke_clear_regions();
        interpreted.invoke("clear-regions", &[])?;
        mark(&mut compiled, &interpreted, values)?;
        tick(renderer, &compiled, &interpreted, 3, expected)?;
        tick(renderer, &compiled, &interpreted, 0, expected)?;
    }
    mark(&mut compiled, &interpreted, [24.0, 2.0, 10.0, 3.0])?;
    compiled.invoke_repaint();
    interpreted.invoke("repaint", &[])?;
    tick(
        renderer,
        &compiled,
        &interpreted,
        3,
        ["0,0,34,16", "0,0,24,24", "24,2,10,3"],
    )?;
    compiled.invoke_clear_regions();
    interpreted.invoke("clear-regions", &[])?;
    compiled.set_scroll_x(Length(20.0));
    interpreted.set("scroll-x", HostValue::Length(Length(20.0)))?;
    tick(renderer, &compiled, &interpreted, 1, ["", "", ""])?;
    mark(&mut compiled, &interpreted, [42.0, 2.0, 3.0, 4.0])?;
    compiled.set_scroll_x(Length(38.0));
    interpreted.set("scroll-x", HostValue::Length(Length(38.0)))?;
    tick(
        renderer,
        &compiled,
        &interpreted,
        3,
        ["42,2,3,4", "40,0,8,8", "42,2,3,4"],
    )?;
    Ok(())
}

fn exercise_dirty_tile_writes(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasDirtyTileWrites::new();
    let interpreted = program.create("CanvasDirtyTileWrites")?;
    renderer.prepare_canvas_frame(&compiled.render());
    renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref());
    let white = [255; 4];
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    let green = [0, 255, 0, 255];
    let yellow = [255, 255, 0, 255];
    let magenta = [255, 0, 255, 255];
    for (index, (stage, view_x, dirty, tile_edge, samples)) in [
        (
            0,
            0.0,
            None,
            8.0,
            [(1, 1, red), (9, 1, red), (1, 9, red), (9, 9, red)],
        ),
        (
            1,
            0.0,
            Some([1.0, 1.0]),
            8.0,
            [(1, 1, blue), (9, 1, red), (1, 9, red), (9, 9, red)],
        ),
        (
            2,
            0.0,
            Some([1.0, 1.0]),
            8.0,
            [(6, 1, green), (7, 1, white), (8, 1, red), (1, 9, red)],
        ),
        (
            3,
            0.0,
            Some([28.0, 1.0]),
            8.0,
            [(6, 1, green), (7, 1, white), (8, 1, red), (1, 9, red)],
        ),
        (
            4,
            8.0,
            Some([9.0, 1.0]),
            8.0,
            [(1, 1, yellow), (9, 1, yellow), (1, 9, red), (9, 9, yellow)],
        ),
        (
            4,
            16.0,
            None,
            8.0,
            [(1, 1, yellow), (9, 1, white), (1, 9, yellow), (9, 9, white)],
        ),
        (
            3,
            16.0,
            Some([17.0, 1.0]),
            8.0,
            [
                (1, 1, magenta),
                (9, 1, white),
                (1, 9, yellow),
                (9, 9, white),
            ],
        ),
        (
            3,
            8.0,
            None,
            8.0,
            [
                (1, 1, white),
                (9, 1, magenta),
                (2, 4, green),
                (9, 9, yellow),
            ],
        ),
        (
            3,
            80.0,
            None,
            8.0,
            [
                (1, 1, white),
                (9, 1, magenta),
                (2, 4, green),
                (9, 9, yellow),
            ],
        ),
        (
            3,
            8.0,
            None,
            8.0,
            [(1, 1, white), (9, 1, white), (2, 4, green), (9, 9, white)],
        ),
        (
            1,
            8.0,
            Some([9.0, 1.0]),
            8.0,
            [(1, 1, blue), (9, 1, white), (1, 9, white), (9, 9, white)],
        ),
        (
            1,
            8.0,
            None,
            4.0,
            [(1, 1, white), (9, 1, white), (2, 4, green), (9, 9, white)],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        compiled.set_stage(stage);
        interpreted.set("stage", HostValue::Int(stage))?;
        compiled.set_scroll_x(Length(view_x));
        interpreted.set("scroll-x", HostValue::Length(Length(view_x)))?;
        compiled.set_tile_edge(Length(tile_edge));
        interpreted.set("tile-edge", HostValue::Length(Length(tile_edge)))?;
        if index == 7 {
            compiled.invoke_append_retained_marker();
            interpreted.invoke("append-retained-marker", &[])?;
        }
        if let Some([x, y]) = dirty {
            compiled.invoke_mark(Length(x), Length(y));
            interpreted.invoke(
                "mark",
                &[HostValue::Length(Length(x)), HostValue::Length(Length(y))],
            )?;
        }
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let layout = renderer.layout(scene, Size::new(16.0, 16.0));
            let effects = WindowEffects::collect(scene, &layout);
            let now = std::time::Instant::now();
            let mut timers = TimerQueue::default();
            timers.sync(now, effects.timers());
            let deliveries = timers.frame_deliveries(now);
            assert_eq!(deliveries.len(), 1, "stage {stage}");
            for delivery in deliveries {
                assert!(delivery.fire());
            }
        }
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let frame = renderer.snapshot(scene, 16, 16, 1.0, &Interaction::default())?;
            for (x, y, value) in samples {
                assert_eq!(
                    frame.pixel(x, y),
                    Some(value),
                    "step {index}, stage {stage}, offset {view_x}, ({x}, {y})"
                );
            }
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
        let completed = index as i64 + i64::from(index < 8);
        assert_eq!(compiled.get_painted_count(), completed);
        assert_eq!(interpreted.get("painted-count")?, HostValue::Int(completed));
    }
    {
        let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(compiled.render()));
        compiled.invoke_read_content();
    }
    {
        let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
        interpreted.invoke("read-content", &[])?;
    }
    assert_eq!(compiled.get_offscreen_color(), Color(0));
    assert_eq!(
        interpreted.get("offscreen-color")?,
        HostValue::Color(Color(0))
    );
    Ok(())
}

fn exercise_signed_canvas_viewports(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasSignedViewportProbe::new();
    let interpreted = program.create("CanvasSignedViewportProbe")?;
    renderer.prepare_canvas_frame(&compiled.render());
    renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref());
    let input = Interaction::default();
    let tick = |renderer: &mut Renderer, scene: &Node, count: usize| {
        let layout = renderer.layout(scene, Size::new(80.0, 32.0));
        let effects = WindowEffects::collect(scene, &layout);
        let now = std::time::Instant::now();
        let mut timers = TimerQueue::default();
        timers.sync(now, effects.timers());
        let deliveries = timers.frame_deliveries(now);
        assert_eq!(deliveries.len(), count);
        for delivery in deliveries {
            assert!(delivery.fire());
        }
    };
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        tick(renderer, scene, 5);
    }
    let regions = [
        "0,0,16,16",
        "56,24,24,24",
        "80,64,16,16",
        "-4,-3,16,16",
        "-4,-3,16,16",
    ];
    assert_eq!(
        [
            compiled.get_left_region(),
            compiled.get_partial_region(),
            compiled.get_outside_region(),
            compiled.get_ordinary_region(),
            compiled.get_untiled_region(),
        ],
        regions
    );
    for (property, value) in [
        "left-region",
        "partial-region",
        "outside-region",
        "ordinary-region",
        "untiled-region",
    ]
    .into_iter()
    .zip(regions)
    {
        assert_eq!(
            interpreted.get(property)?,
            HostValue::String(value.into()),
            "{property}"
        );
    }
    let generated = renderer.snapshot(&compiled.render(), 80, 32, 1.0, &input)?;
    let dynamic = renderer.snapshot(interpreted.try_render()?.as_ref(), 80, 32, 1.0, &input)?;
    assert_same_pixels(&generated.rgba, &dynamic.rgba);
    renderer.finish_canvas_frame(&compiled.render(), &generated.layout);
    renderer.finish_canvas_frame(interpreted.try_render()?.as_ref(), &dynamic.layout);
    assert_eq!(compiled.get_left_painted(), 1);
    assert_eq!(compiled.get_untiled_painted(), 1);
    let white = [255, 255, 255, 255];
    let red = [255, 0, 0, 255];
    for (x, y, pixel) in [
        (1, 1, white),
        (5, 1, white),
        (1, 5, white),
        (5, 5, red),
        (17, 1, red),
        (21, 5, red),
        (24, 5, white),
        (17, 8, white),
        (34, 2, white),
        (49, 1, red),
        (65, 1, white),
        (69, 5, red),
    ] {
        assert_eq!(
            generated.pixel(x, y),
            Some(pixel),
            "viewport pixel ({x}, {y})"
        );
    }
    let read = |renderer: &mut Renderer,
                compiled: &mut canvas_effects_ui::CanvasSignedViewportProbe,
                viewport: Color,
                content: Color|
     -> Result<(), Box<dyn std::error::Error>> {
        {
            let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(compiled.render()));
            compiled.invoke_read_left();
        }
        {
            let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
            interpreted.invoke("read-left", &[])?;
        }
        assert_eq!(compiled.get_snapshot_gutter(), Color(0));
        assert_eq!(compiled.get_snapshot_overlap(), viewport);
        assert_eq!(compiled.get_device_overlap(), viewport);
        assert_eq!(compiled.get_content_origin(), content);
        for (property, pixel) in [
            ("snapshot-gutter", Color(0)),
            ("snapshot-overlap", viewport),
            ("device-overlap", viewport),
            ("content-origin", content),
        ] {
            assert_eq!(
                interpreted.get(property)?,
                HostValue::Color(pixel),
                "{property}"
            );
        }
        Ok(())
    };
    let red_color = Color(0xff0000ff);
    let blue_color = Color(0x0000ffff);
    read(renderer, &mut compiled, red_color, red_color)?;
    compiled.set_left_x(Length(80.0));
    compiled.set_left_y(Length(64.0));
    interpreted.set("left-x", HostValue::Length(Length(80.0)))?;
    interpreted.set("left-y", HostValue::Length(Length(64.0)))?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        tick(renderer, scene, 2);
        let frame = renderer.snapshot(scene, 80, 32, 1.0, &input)?;
        assert_eq!(frame.pixel(5, 5), Some(red));
        assert_eq!(frame.pixel(69, 5), Some(red));
        assert_eq!(frame.pixel(34, 2), Some(white));
        renderer.finish_canvas_frame(scene, &frame.layout);
    }
    assert_eq!(compiled.get_left_region(), "0,0,16,16");
    compiled.set_left_ink(blue_color);
    interpreted.set("left-ink", HostValue::Color(blue_color))?;
    compiled.invoke_repaint_left();
    interpreted.invoke("repaint-left", &[])?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        tick(renderer, scene, 2);
    }
    assert_eq!(compiled.get_left_region(), "80,64,16,16");
    assert_eq!(
        interpreted.get("left-region")?,
        HostValue::String("80,64,16,16".into())
    );
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let frame = renderer.snapshot(scene, 80, 32, 1.0, &input)?;
        assert_eq!(frame.pixel(5, 5), Some(red));
        assert_eq!(frame.pixel(69, 5), Some(red));
        renderer.finish_canvas_frame(scene, &frame.layout);
    }
    assert_eq!(compiled.get_left_painted(), 1);
    assert_eq!(compiled.get_untiled_painted(), 1);
    for property in ["left-painted", "untiled-painted"] {
        assert_eq!(interpreted.get(property)?, HostValue::Int(1));
    }
    read(renderer, &mut compiled, red_color, blue_color)?;
    compiled.set_left_x(Length(-4.0));
    compiled.set_left_y(Length(-3.0));
    interpreted.set("left-x", HostValue::Length(Length(-4.0)))?;
    interpreted.set("left-y", HostValue::Length(Length(-3.0)))?;
    compiled.invoke_repaint_left();
    interpreted.invoke("repaint-left", &[])?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        tick(renderer, scene, 2);
    }
    let blue = [0, 0, 255, 255];
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let frame = renderer.snapshot(scene, 80, 32, 1.0, &input)?;
        assert_eq!(frame.pixel(5, 5), Some(blue));
        assert_eq!(frame.pixel(69, 5), Some(blue));
        renderer.finish_canvas_frame(scene, &frame.layout);
    }
    assert_eq!(compiled.get_left_painted(), 2);
    assert_eq!(compiled.get_untiled_painted(), 2);
    for property in ["left-painted", "untiled-painted"] {
        assert_eq!(interpreted.get(property)?, HostValue::Int(2));
    }
    read(renderer, &mut compiled, blue_color, blue_color)?;
    Ok(())
}

fn exercise_canvas_reset_tiles(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasResetTilesProbe::new();
    let interpreted = program.create("CanvasResetTilesProbe")?;
    renderer.prepare_canvas_frame(&compiled.render());
    renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref());
    let input = Interaction::default();
    let red = [255, 0, 0, 255];
    for after_reset in [false, true] {
        if after_reset {
            compiled.invoke_erase();
            interpreted.invoke("erase", &[])?;
        }
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let layout = renderer.layout(scene, Size::new(32.0, 20.0));
            let effects = WindowEffects::collect(scene, &layout);
            let now = std::time::Instant::now();
            let mut timers = TimerQueue::default();
            timers.sync(now, effects.timers());
            let paints = timers.frame_deliveries(now);
            assert_eq!(paints.len(), 2);
            for paint in paints {
                assert!(paint.fire());
            }
        }
        let expected = if after_reset {
            [[255; 4], [0, 0, 0, 255], [255; 4], red]
        } else {
            [red; 4]
        };
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let frame = renderer.snapshot(scene, 32, 20, 1.0, &input)?;
            for offset in [0, 10] {
                for ((x, y), pixel) in [(1, 1), (2, 2), (4, 2), (10, 1)].into_iter().zip(expected) {
                    assert_eq!(
                        frame.pixel(x, offset + y),
                        Some(pixel),
                        "reset={after_reset}, ({x}, {})",
                        offset + y
                    );
                }
            }
        }
    }
    for (name, path) in [
        ("first-path", compiled.get_first_path()),
        ("shifted-path", compiled.get_shifted_path()),
    ] {
        assert!(path.is_empty());
        assert_eq!(interpreted.get(name)?, HostValue::String(path));
    }
    Ok(())
}

fn exercise_canvas_viewport_bitmap(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasViewportBitmapProbe::new();
    let interpreted = program.create("CanvasViewportBitmapProbe")?;
    renderer.prepare_canvas_frame(&compiled.render());
    renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref());
    let input = Interaction::default();
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let frame = renderer.snapshot(scene, 48, 16, 1.0, &input)?;
        for left in [0, 24] {
            assert_eq!(frame.pixel(left + 3, 1), Some([255, 0, 0, 255]));
            assert_eq!(frame.pixel(left + 4, 1), Some([255; 4]));
        }
        renderer.finish_canvas_frame(scene, &frame.layout);
    }
    assert_eq!(compiled.get_completed(), 2);
    assert_eq!(interpreted.get("completed")?, HostValue::Int(2));

    compiled.set_viewport_x(Length(48.0));
    compiled.set_ink(Color(0x0000ffff));
    interpreted.set("viewport-x", HostValue::Length(Length(48.0)))?;
    interpreted.set("ink", HostValue::Color(Color(0x0000ffff)))?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let frame = renderer.snapshot(scene, 48, 16, 1.0, &input)?;
        for left in [0, 24] {
            assert_eq!(frame.pixel(left + 3, 1), Some([255, 0, 0, 255]));
            assert_eq!(frame.pixel(left + 4, 1), Some([255; 4]));
        }
        renderer.finish_canvas_frame(scene, &frame.layout);
    }
    compiled.set_viewport_width(Length(18.0));
    interpreted.set("viewport-width", HostValue::Length(Length(18.0)))?;
    for smooth in [true, false, true] {
        compiled.set_smooth_viewport(smooth);
        interpreted.set("smooth-viewport", HostValue::Bool(smooth))?;
        let edges = if smooth {
            [(3, 0), (4, 0), (5, 42), (6, 213), (10, 255)]
        } else {
            [(3, 0), (4, 0), (5, 0), (6, 255), (10, 255)]
        };
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let frame = renderer.snapshot(scene, 48, 16, 1.0, &input)?;
            for left in [0, 24] {
                for (x, channel) in edges {
                    let pixel = frame
                        .pixel(left + x, 1)
                        .ok_or("missing Canvas viewport pixel")?;
                    assert_eq!(
                        [pixel[0], pixel[3]],
                        [255, 255],
                        "resized viewport with smooth={smooth} at {left}+{x}"
                    );
                    assert!(
                        pixel[1].abs_diff(channel) <= 1 && pixel[2].abs_diff(channel) <= 1,
                        "resized viewport with smooth={smooth} at {left}+{x}: {pixel:?}"
                    );
                }
            }
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
        assert_eq!(compiled.get_completed(), 2);
        assert_eq!(interpreted.get("completed")?, HostValue::Int(2));
        {
            let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(compiled.render()));
            compiled.invoke_sample();
        }
        {
            let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
            interpreted.invoke("sample", &[])?;
        }
        for pixels in [compiled.get_old_textured(), compiled.get_old_vector()] {
            assert_eq!([pixels.width(), pixels.height()], [18, 1]);
            assert_eq!(pixels.pixel(3, 0), Color(0xff0000ff));
            assert_eq!(pixels.pixel(4, 0), Color(0));
            assert_eq!(pixels.pixel(5, 0), Color(0));
        }
        for (name, expected) in [
            ("old-textured", compiled.get_old_textured()),
            ("old-vector", compiled.get_old_vector()),
        ] {
            let HostValue::TextureData2D(actual) = interpreted.get(name)? else {
                return Err(format!("{name} did not return pixels").into());
            };
            assert_eq!(
                [actual.width(), actual.height()],
                [expected.width(), expected.height()]
            );
            assert_eq!(actual.rgba(), expected.rgba(), "{name}");
        }
        assert_eq!(compiled.get_current_content(), Color(0x0000ffff));
        assert_eq!(
            interpreted.get("current-content")?,
            HostValue::Color(Color(0x0000ffff))
        );
    }

    compiled.set_viewport_x(Length(0.0));
    interpreted.set("viewport-x", HostValue::Length(Length(0.0)))?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let frame = renderer.snapshot(scene, 48, 16, 1.0, &input)?;
        for left in [0, 24] {
            assert_eq!(frame.pixel(left + 3, 1), Some([0, 0, 255, 255]));
            assert_eq!(frame.pixel(left + 4, 1), Some([255; 4]));
        }
        renderer.finish_canvas_frame(scene, &frame.layout);
    }
    assert_eq!(compiled.get_completed(), 4);
    assert_eq!(interpreted.get("completed")?, HostValue::Int(4));
    Ok(())
}

fn exercise_canvas_layout_viewport(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasLayoutViewportProbe::new();
    let interpreted = program.create("CanvasLayoutViewportProbe")?;
    let mut aot_layout = LayoutObservers::default();
    let mut interpreted_layout = LayoutObservers::default();
    let input = Interaction::default();
    let red = Color(0xff0000ff);
    for (width, height, virtual_canvas, far) in [
        (64, 40, false, red),
        (40, 24, false, Color(0)),
        (40, 24, true, red),
    ] {
        let width = Length(f64::from(width));
        let height = Length(f64::from(height));
        compiled.set_window_width(width);
        compiled.set_window_height(height);
        compiled.set_virtual(virtual_canvas);
        interpreted.set("window-width", HostValue::Length(width))?;
        interpreted.set("window-height", HostValue::Length(height))?;
        interpreted.set("virtual", HostValue::Bool(virtual_canvas))?;
        let viewport = Size::new(width.0 as f32, height.0 as f32);
        for (observers, scene) in [
            (&mut aot_layout, &compiled.render()),
            (&mut interpreted_layout, interpreted.try_render()?.as_ref()),
        ] {
            let layout = renderer.layout_with_input(scene, viewport, &input);
            assert_eq!(layout.children[0].bounds.width, viewport.width);
            assert_eq!(layout.children[0].bounds.height, viewport.height);
            observers.sync(scene, &layout);
            renderer.prepare_canvas_frame(scene);
        }

        let offset = Length(if virtual_canvas { 16.0 } else { 0.0 });
        if virtual_canvas {
            compiled.invoke_repaint();
            interpreted.invoke("repaint", &[])?;
        }
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let layout = renderer.layout_with_input(scene, viewport, &input);
            let effects = WindowEffects::collect(scene, &layout);
            let now = std::time::Instant::now();
            let mut timers = TimerQueue::default();
            timers.sync(now, effects.timers());
            let paints = timers.frame_deliveries(now);
            assert_eq!(paints.len(), 1, "viewport {viewport:?}");
            for paint in paints {
                assert!(paint.fire());
            }
            let width_px = width.0 as u32;
            let height_px = height.0 as u32;
            let snapshot = renderer.snapshot(scene, width_px, height_px, 1.0, &input)?;
            assert_eq!(snapshot.pixel(0, 0), Some([255, 0, 0, 255]));
            let origin = if virtual_canvas { [1, 1] } else { [17, 1] };
            let marker = renderer.snapshot_canvas(scene, "drawing", origin, [1, 1], 1.0)?;
            assert_eq!(marker.pixel(0, 0), Some([0, 255, 0, 255]));
        }
        assert_eq!(compiled.get_paint_x(), offset);
        assert_eq!(compiled.get_paint_width(), width);
        assert_eq!(compiled.get_paint_height(), height);
        for (name, value) in [
            ("paint-x", offset),
            ("paint-width", width),
            ("paint-height", height),
        ] {
            assert_eq!(interpreted.get(name)?, HostValue::Length(value), "{name}");
        }

        {
            let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(compiled.render()));
            compiled.invoke_sample();
        }
        {
            let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
            interpreted.invoke("sample", &[])?;
        }
        assert_eq!(compiled.get_read_width(), width.0 as i64);
        assert_eq!(compiled.get_read_height(), height.0 as i64);
        assert_eq!(compiled.get_far_content(), far);
        for (name, value) in [
            ("read-width", HostValue::Int(width.0 as i64)),
            ("read-height", HostValue::Int(height.0 as i64)),
            ("far-content", HostValue::Color(far)),
        ] {
            assert_eq!(interpreted.get(name)?, value, "{name}");
        }
    }
    Ok(())
}

fn exercise_canvas_explicit_viewport(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasExplicitViewportProbe::new();
    let mut interpreted = program.create("CanvasExplicitViewportProbe")?;
    let mut clicks = 0;
    for (index, (width, height, tiles, visible_height, paint_width, paint_height, ink)) in [
        (40.0, 10.0, 0.0, 10, 20.0, 10.0, Color(0xff0000ff)),
        (48.0, 10.0, 0.0, 10, 20.0, 10.0, Color(0xff0000ff)),
        (48.0, 11.0, 8.0, 11, 24.0, 16.0, Color(0xff9900ff)),
        (48.0, -1.0, 0.0, 20, 20.0, 20.0, Color(0x996600ff)),
    ]
    .into_iter()
    .enumerate()
    {
        compiled.set_item_width(Length(width));
        compiled.set_viewport_height(Length(height));
        compiled.set_tiles(Length(tiles));
        compiled.set_ink(ink);
        interpreted.set("item-width", HostValue::Length(Length(width)))?;
        interpreted.set("viewport-height", HostValue::Length(Length(height)))?;
        interpreted.set("tiles", HostValue::Length(Length(tiles)))?;
        interpreted.set("ink", HostValue::Color(ink))?;

        let input = Interaction::default();
        let container = Size::new(64.0, 40.0);
        let render = |renderer: &mut Renderer, scene: &Node| {
            let layout = renderer.layout_with_input(scene, container, &input);
            assert_eq!(f64::from(layout.children[0].bounds.width), width);
            assert_eq!(layout.children[0].bounds.height, 20.0);
            LayoutObservers::default().sync(scene, &layout);
            renderer.prepare_canvas_frame(scene);
            let now = std::time::Instant::now();
            let effects = WindowEffects::collect(scene, &layout);
            let mut timers = TimerQueue::default();
            timers.sync(now, effects.timers());
            for paint in timers.frame_deliveries(now) {
                assert!(paint.fire());
            }
            renderer.snapshot(scene, 64, 40, 1.0, &input)
        };
        // Rebuild the scene after layout feedback so the automatic axis and
        // paint callback use the mounted dimensions.
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let layout = renderer.layout_with_input(scene, container, &input);
            LayoutObservers::default().sync(scene, &layout);
        }
        let aot = render(renderer, &compiled.render())?;
        let dynamic = render(renderer, interpreted.try_render()?.as_ref())?;
        let paint_count = index as i64 + 1;
        assert_eq!(compiled.get_paint_count(), paint_count);
        assert_eq!(interpreted.get("paint-count")?, HostValue::Int(paint_count));
        assert_eq!(aot.rgba, dynamic.rgba);
        assert_eq!(aot.pixel(6, 5), Some([255, 0, 255, 255]));
        assert_eq!(aot.pixel(35, 6), Some([255, 0, 255, 255]));
        assert_eq!(aot.pixel(17, 5), Some([0, 0, 255, 255]));
        assert_eq!(aot.pixel(26, 5), Some([255, 255, 255, 255]));
        assert_eq!(aot.pixel(7, 31), Some(ink.0.to_be_bytes()));
        assert_eq!(aot.pixel(19, 31), Some([0, 0, 255, 255]));
        assert_eq!(aot.pixel(6, 3 + visible_height), Some([255, 255, 255, 255]));
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let drawing = renderer.snapshot_canvas(scene, "drawing", [2, 2], [1, 1], 1.0)?;
            assert_eq!(drawing.pixel(0, 0), Some(ink.0.to_be_bytes()));
        }
        assert_eq!(compiled.get_paint_width(), Length(paint_width));
        assert_eq!(compiled.get_paint_height(), Length(paint_height));
        assert_eq!(
            interpreted.get("paint-width")?,
            HostValue::Length(Length(paint_width))
        );
        assert_eq!(
            interpreted.get("paint-height")?,
            HostValue::Length(Length(paint_height))
        );

        {
            let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(compiled.render()));
            compiled.invoke_sample();
        }
        {
            let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
            interpreted.invoke("sample", &[])?;
        }
        let pixels = compiled.get_viewport_pixels();
        let HostValue::TextureData2D(dynamic_pixels) = interpreted.get("viewport-pixels")? else {
            return Err("missing interpreted Canvas viewport".into());
        };
        for pixels in [&pixels, &dynamic_pixels] {
            assert_eq!(
                [pixels.width(), pixels.height()],
                [20, i64::from(visible_height)]
            );
            assert_eq!(pixels.pixel(2, 2), ink);
            assert_eq!(pixels.pixel(15, 2), Color(0x0000ffff));
        }
        assert_eq!(pixels.rgba(), dynamic_pixels.rgba());
        assert_eq!(compiled.get_outside_content(), Color(0x00ff00ff));
        assert_eq!(
            interpreted.get("outside-content")?,
            HostValue::Color(Color(0x00ff00ff))
        );
        let png = compiled.get_png();
        assert_eq!(interpreted.get("png")?, HostValue::String(png.clone()));
        let encoded = png
            .strip_prefix("data:image/png;base64,")
            .ok_or("missing viewport PNG")?;
        let png =
            xrack_assets::decode_png(&base64::engine::general_purpose::STANDARD.decode(encoded)?)?;
        assert_eq!(png.size, [20, visible_height]);

        let click = |renderer: &mut Renderer, scene: &Node| {
            let mut input = Interaction::default();
            let layout = renderer.layout_with_input(scene, container, &input);
            input.pointer_move(scene, &layout, xrack_layout::Point { x: 7.0, y: 6.0 });
            input.pointer_press();
            input.pointer_release_target().map(|target| target.path)
        };
        let scene = compiled.render();
        let marker = click(renderer, &scene).ok_or("Canvas child missed the AOT click")?;
        assert!(compiled.dispatch_at(&scene, &marker, "clicked"));
        let scene = interpreted.try_render()?;
        let marker = click(renderer, &scene).ok_or("Canvas child missed the interpreted click")?;
        assert!(interpreted.dispatch_at(&scene, &marker, "clicked"));
        clicks += 1;
        assert_eq!(compiled.get_child_clicks(), clicks);
        assert_eq!(interpreted.get("child-clicks")?, HostValue::Int(clicks));
    }
    // An item-only resize does not implicitly repaint a hidden Canvas.
    compiled.set_shown(false);
    compiled.set_item_width(Length(50.0));
    interpreted.set("shown", HostValue::Bool(false))?;
    interpreted.set("item-width", HostValue::Length(Length(50.0)))?;
    let size = Size::new(64.0, 40.0);
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let layout = renderer.layout(scene, size);
        LayoutObservers::default().sync(scene, &layout);
    }
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let layout = renderer.layout(scene, size);
        let effects = WindowEffects::collect(scene, &layout);
        let now = std::time::Instant::now();
        let mut timers = TimerQueue::default();
        timers.sync(now, effects.timers());
        for paint in timers.frame_deliveries(now) {
            assert!(paint.fire());
        }
    }
    assert_eq!(compiled.get_paint_count(), 4);
    assert_eq!(interpreted.get("paint-count")?, HostValue::Int(4));
    Ok(())
}

fn exercise_canvas_empty_viewport(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasEmptyViewportProbe::new();
    let interpreted = program.create("CanvasEmptyViewportProbe")?;
    let input = Interaction::default();
    for (size, ink, completed) in [
        ([20, 10], Color(0xff0000ff), 1),
        ([0, 10], Color(0xff0000ff), 1),
        ([20, 10], Color(0xff0000ff), 2),
        ([20, 0], Color(0x0000ffff), 2),
        ([20, 10], Color(0x0000ffff), 3),
    ] {
        let [width, height] = size.map(|side| Length(f64::from(side)));
        compiled.set_viewport_width(width);
        compiled.set_viewport_height(height);
        compiled.set_ink(ink);
        interpreted.set("viewport-width", HostValue::Length(width))?;
        interpreted.set("viewport-height", HostValue::Length(height))?;
        interpreted.set("ink", HostValue::Color(ink))?;
        let displayed = if size.contains(&0) {
            [255; 4]
        } else {
            ink.0.to_be_bytes()
        };
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let frame = renderer.snapshot(scene, 64, 48, 1.0, &input)?;
            assert_eq!(frame.pixel(2, 2), Some(displayed));
            renderer.finish_canvas_frame(scene, &frame.layout);
            assert!(!renderer.finish_canvas_frame(scene, &frame.layout));
        }
        assert_eq!(compiled.get_completed(), completed);
        assert_eq!(interpreted.get("completed")?, HostValue::Int(completed));

        {
            let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(compiled.render()));
            compiled.invoke_sample();
        }
        {
            let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
            interpreted.invoke("sample", &[])?;
        }
        let pixels = compiled.get_viewport_pixels();
        let HostValue::TextureData2D(dynamic) = interpreted.get("viewport-pixels")? else {
            return Err("missing Canvas viewport pixels".into());
        };
        if size.contains(&0) {
            assert!(!pixels.is_valid());
            assert!(!dynamic.is_valid());
        } else {
            for pixels in [&pixels, &dynamic] {
                assert_eq!([pixels.width(), pixels.height()], size.map(i64::from));
                assert_eq!(pixels.pixel(2, 2), ink);
            }
        }
        assert_eq!(compiled.get_content_pixel(), ink);
        assert_eq!(interpreted.get("content-pixel")?, HostValue::Color(ink));
    }

    let mut compiled = canvas_effects_ui::CanvasEmptyViewportProbe::new();
    let interpreted = program.create("CanvasEmptyViewportProbe")?;
    compiled.set_showing(false);
    interpreted.set("showing", HostValue::Bool(false))?;
    let fire_paint = |renderer: &mut Renderer, scene: &Node| {
        let layout = renderer.layout(scene, Size::new(64.0, 48.0));
        let effects = WindowEffects::collect(scene, &layout);
        let now = std::time::Instant::now();
        let mut timers = TimerQueue::default();
        timers.sync(now, effects.timers());
        let deliveries = timers.frame_deliveries(now);
        assert_eq!(deliveries.len(), 1);
        for delivery in deliveries {
            assert!(delivery.fire());
        }
    };
    let finish = |renderer: &mut Renderer, scene: &Node| {
        let frame = renderer.snapshot(scene, 64, 48, 1.0, &input)?;
        Ok::<_, String>(renderer.finish_canvas_frame(scene, &frame.layout))
    };
    let wait_gpu = |renderer: &Renderer| {
        renderer.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(5)),
        })
    };
    compiled.invoke_repaint();
    interpreted.invoke("repaint", &[])?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        fire_paint(renderer, scene);
    }
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        assert!(finish(renderer, scene)?);
    }
    assert_eq!(compiled.get_completed(), 0);
    assert_eq!(interpreted.get("completed")?, HostValue::Int(0));

    compiled.set_viewport_width(Length(0.0));
    interpreted.set("viewport-width", HostValue::Length(Length(0.0)))?;
    wait_gpu(renderer)?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        assert!(!finish(renderer, scene)?);
    }
    assert_eq!(compiled.get_completed(), 0);
    assert_eq!(interpreted.get("completed")?, HostValue::Int(0));

    compiled.set_viewport_width(Length(20.0));
    interpreted.set("viewport-width", HostValue::Length(Length(20.0)))?;
    compiled.invoke_repaint();
    interpreted.invoke("repaint", &[])?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        fire_paint(renderer, scene);
    }
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        assert!(finish(renderer, scene)?);
        wait_gpu(renderer)?;
        assert!(finish(renderer, scene)?);
        assert!(!finish(renderer, scene)?);
    }
    assert_eq!(compiled.get_completed(), 1);
    assert_eq!(interpreted.get("completed")?, HostValue::Int(1));
    Ok(())
}

fn exercise_canvas_overflow_history(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasOverflowHistoryProbe::new();
    let interpreted = program.create("CanvasOverflowHistoryProbe")?;
    let input = Interaction::default();
    for (offset, width, blue_x) in [(0.0, 40.0, 30), (100.0, 40.0, 30), (100.0, 50.0, 45)] {
        compiled.set_offset(Length(offset));
        compiled.set_viewport_width(Length(width));
        interpreted.set("offset", HostValue::Length(Length(offset)))?;
        interpreted.set("viewport-width", HostValue::Length(Length(width)))?;
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let frame = renderer.snapshot(scene, 64, 48, 1.0, &input)?;
            assert_eq!(frame.pixel(5, 6), Some([255, 0, 0, 255]));
            assert_eq!(frame.pixel(blue_x, 6), Some([0, 0, 255, 255]));
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
        assert_eq!(compiled.get_completed(), 1);
        assert_eq!(interpreted.get("completed")?, HostValue::Int(1));
    }
    Ok(())
}

#[test]
fn canvas_retains_the_item_clip_inside_an_explicit_larger_viewport()
-> Result<(), Box<dyn std::error::Error>> {
    let path = Runfiles::create()?
        .rlocation(std::env::var("XRACK_CANVAS_EFFECTS_SOURCE")?)
        .ok_or("missing Canvas effects test source")?;
    let program = load_canvas_program(&path)?;
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(gpu)?;
    let input = Interaction::default();
    let blue = [0, 0, 255, 255];
    let white = [255; 4];
    for budget in [0, 1024 * 1024] {
        renderer.set_layer_budget(budget);
        for initially_rounded in [true, false] {
            let mut aot = canvas_effects_ui::CanvasOverflowHistoryProbe::new();
            let interpreted = program.create("CanvasOverflowHistoryProbe")?;
            let radius = if initially_rounded { 4.0 } else { 0.0 };
            aot.set_radius(Length(radius));
            interpreted.set("radius", HostValue::Length(Length(radius)))?;
            let expected = if initially_rounded { white } else { blue };
            let original_readback = if initially_rounded { [0; 4] } else { blue };
            for scene in [&aot.render(), interpreted.try_render()?.as_ref()] {
                let frame = renderer.snapshot(scene, 64, 48, 1.0, &input)?;
                assert_eq!(frame.pixel(30, 6), Some(expected), "original window");
            }

            let new_radius = if initially_rounded { 0.0 } else { 4.0 };
            aot.set_offset(Length(100.0));
            aot.set_radius(Length(new_radius));
            interpreted.set("offset", HostValue::Length(Length(100.0)))?;
            interpreted.set("radius", HostValue::Length(Length(new_radius)))?;
            for width in [40.0, 50.0] {
                aot.set_viewport_width(Length(width));
                interpreted.set("viewport-width", HostValue::Length(Length(width)))?;
                for scene in [&aot.render(), interpreted.try_render()?.as_ref()] {
                    let frame = renderer.snapshot(scene, 64, 48, 1.0, &input)?;
                    assert_eq!(frame.pixel(5, 6), Some([255, 0, 0, 255]));
                    assert_eq!(
                        frame.pixel(30, 6),
                        Some(expected),
                        "window replay at budget {budget} and width {width}"
                    );
                    let readback =
                        renderer.snapshot_canvas(scene, "drawing", [0, 0], [40, 20], 1.0)?;
                    assert_eq!(readback.pixel(30, 6), Some(original_readback));
                }
            }
        }
    }
    Ok(())
}

#[test]
fn live_canvas_readbacks_use_the_item_clip_with_an_explicit_viewport()
-> Result<(), Box<dyn std::error::Error>> {
    let path = Runfiles::create()?
        .rlocation(std::env::var("XRACK_CANVAS_EFFECTS_SOURCE")?)
        .ok_or("missing Canvas effects test source")?;
    let program = load_canvas_program(&path)?;
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(gpu)?;
    let transparent = [0; 4];
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    for (width, radius, [x, y], expected) in [
        (40, 4.0, [30, 6], transparent),
        (40, 4.0, [19, 0], transparent),
        (16, 4.0, [15, 0], red),
        (40, 0.0, [30, 6], blue),
    ] {
        let mut aot = canvas_effects_ui::CanvasOverflowHistoryProbe::new();
        let interpreted = program.create("CanvasOverflowHistoryProbe")?;
        aot.set_viewport_width(Length(f64::from(width)));
        aot.set_radius(Length(radius));
        interpreted.set(
            "viewport-width",
            HostValue::Length(Length(f64::from(width))),
        )?;
        interpreted.set("radius", HostValue::Length(Length(radius)))?;

        for prepared in [false, true] {
            if prepared {
                let input = Interaction::default();
                let viewport = Size::new(64.0, 48.0);
                for scene in [&aot.render(), interpreted.try_render()?.as_ref()] {
                    let layout = renderer.layout_with_input(scene, viewport, &input);
                    LayoutObservers::default().sync(scene, &layout);
                    renderer.prepare_canvas_frame(scene);
                }
            }

            let native_aot =
                renderer.snapshot_canvas(&aot.render(), "drawing", [0, 0], [width, 20], 1.0)?;
            let native_interpreted = renderer.snapshot_canvas(
                interpreted.try_render()?.as_ref(),
                "drawing",
                [0, 0],
                [width, 20],
                1.0,
            )?;
            {
                let _scope = renderer.canvas_callback_scope(aot.render_shared());
                aot.invoke_sample_live();
            }
            {
                let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
                interpreted.invoke("sample-live", &[])?;
            }
            let aot_pixels = aot.get_viewport_pixels();
            let HostValue::TextureData2D(interpreted_pixels) =
                interpreted.get("viewport-pixels")?
            else {
                return Err("missing interpreter Canvas pixels".into());
            };
            for pixels in [&aot_pixels, &interpreted_pixels] {
                assert_eq!([pixels.width(), pixels.height()], [i64::from(width), 20]);
            }
            assert_eq!(
                [
                    native_aot.pixel(x, y),
                    native_interpreted.pixel(x, y),
                    Some(aot_pixels.pixel(i64::from(x), i64::from(y)).0.to_be_bytes()),
                    Some(
                        interpreted_pixels
                            .pixel(i64::from(x), i64::from(y))
                            .0
                            .to_be_bytes()
                    ),
                ],
                [Some(expected); 4],
                "prepared {prepared}, viewport {width}, radius {radius} at ({x}, {y})"
            );
            assert_eq!(aot.get_content_pixel(), Color(0x0000ffff));
            assert_eq!(
                interpreted.get("content-pixel")?,
                HostValue::Color(Color(0x0000ffff))
            );
        }
    }
    Ok(())
}

fn click_repeated_canvas_child(
    renderer: &mut Renderer,
    ui: &mut impl Component,
    x: f32,
    y: f32,
) -> Result<(Snapshot, xrack_runtime::MountedItem), Box<dyn std::error::Error>> {
    let mut input = Interaction::default();
    let viewport = Size::new(64.0, 48.0);
    let (scene, layout) = renderer.prepare_scene(ui, ui.render_shared(), viewport, &input);
    let image = renderer.snapshot_prepared(&scene, layout.clone(), 64, 48, 1.0, &input)?;
    input.pointer_move(&scene, &layout, xrack_layout::Point { x, y });
    input.pointer_press();
    let target = input
        .pointer_release_target()
        .ok_or("repeated Canvas missed click")?;
    let mount = scene
        .at_path(&target.path)
        .and_then(Node::mounted_item)
        .ok_or("repeated Canvas child has no instance identity")?
        .clone();
    assert!(ui.dispatch_at(&scene, &target.path, "clicked"));
    Ok((image, mount))
}

fn exercise_canvas_repeated_children(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasRepeatedChildrenProbe::new();
    let mut interpreted = program.create("CanvasRepeatedChildrenProbe")?;
    let (first, aot_mount) = click_repeated_canvas_child(renderer, &mut compiled, 5.0, 5.0)?;
    let (dynamic, interpreted_mount) =
        click_repeated_canvas_child(renderer, &mut interpreted, 5.0, 5.0)?;
    assert_eq!(first.rgba, dynamic.rgba);
    assert_eq!(first.pixel(4, 5), Some([255, 0, 255, 255]));
    assert_eq!(first.pixel(20, 5), Some([255, 0, 0, 255]));
    assert_eq!(first.pixel(20, 29), Some([0, 255, 0, 255]));
    assert_eq!([compiled.get_last_id(), compiled.get_last_index()], [1, 0]);
    assert_eq!(interpreted.get("last-id")?, HostValue::Int(1));
    assert_eq!(interpreted.get("last-index")?, HostValue::Int(0));
    assert!(compiled.get_shared_selected());
    assert_eq!(interpreted.get("shared-selected")?, HostValue::Bool(true));
    click_repeated_canvas_child(renderer, &mut compiled, 33.0, 12.0)?;
    click_repeated_canvas_child(renderer, &mut interpreted, 33.0, 12.0)?;
    assert!(compiled.get_first_selected());
    assert!(!compiled.get_second_selected());
    assert_eq!(interpreted.get("first-selected")?, HostValue::Bool(true));
    assert_eq!(interpreted.get("second-selected")?, HostValue::Bool(false));

    compiled.set_accent(Color(0x0000ffff));
    interpreted.set("accent", HostValue::Color(Color(0x0000ffff)))?;
    compiled.invoke_reorder();
    interpreted.invoke("reorder", &[])?;

    let (moved, next_aot_mount) = click_repeated_canvas_child(renderer, &mut compiled, 5.0, 29.0)?;
    let (dynamic, next_interpreted_mount) =
        click_repeated_canvas_child(renderer, &mut interpreted, 5.0, 29.0)?;
    assert_eq!(moved.rgba, dynamic.rgba);
    assert_eq!(moved.pixel(4, 29), Some([0, 0, 255, 255]));
    assert_eq!(moved.pixel(20, 5), Some([0, 255, 0, 255]));
    assert_eq!(moved.pixel(20, 29), Some([255, 0, 0, 255]));
    assert_eq!(aot_mount.id(), next_aot_mount.id());
    assert_eq!(interpreted_mount.id(), next_interpreted_mount.id());
    assert_eq!([compiled.get_last_id(), compiled.get_last_index()], [1, 1]);
    assert_eq!(interpreted.get("last-id")?, HostValue::Int(1));
    assert_eq!(interpreted.get("last-index")?, HostValue::Int(1));
    assert!(!compiled.get_shared_selected());
    assert_eq!(interpreted.get("shared-selected")?, HostValue::Bool(false));
    assert!(!compiled.get_first_selected());
    assert!(compiled.get_second_selected());
    assert_eq!(interpreted.get("first-selected")?, HostValue::Bool(false));
    assert_eq!(interpreted.get("second-selected")?, HostValue::Bool(true));

    click_repeated_canvas_child(renderer, &mut compiled, 33.0, 36.0)?;
    click_repeated_canvas_child(renderer, &mut interpreted, 33.0, 36.0)?;
    assert!(!compiled.get_first_selected());
    assert!(!compiled.get_second_selected());
    assert_eq!(interpreted.get("first-selected")?, HostValue::Bool(false));
    assert_eq!(interpreted.get("second-selected")?, HostValue::Bool(false));
    Ok(())
}

fn exercise_canvas_layout_children(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasLayoutChildrenProbe::new();
    let mut interpreted = program.create("CanvasLayoutChildrenProbe")?;
    let (first, first_mount) = click_repeated_canvas_child(renderer, &mut compiled, 10.0, 5.0)?;
    let (dynamic, first_dynamic_mount) =
        click_repeated_canvas_child(renderer, &mut interpreted, 10.0, 5.0)?;
    assert_same_pixels(&first.rgba, &dynamic.rgba);
    let x = |frame: &Snapshot, path: &[usize]| frame.layout.at_path(path).unwrap().bounds.x;
    for frame in [&first, &dynamic] {
        assert_eq!(x(frame, &[0, 1, 0]), 6.0);
        assert_eq!(x(frame, &[0, 1, 1]), 32.0);
        assert_eq!(x(frame, &[0, 2]), 58.0);
    }
    assert_eq!(first.pixel(2, 5), Some([255, 255, 0, 255]));
    assert_eq!(first.pixel(10, 5), Some([255, 0, 255, 255]));
    assert_eq!(first.pixel(10, 18), Some([255, 0, 0, 255]));
    assert_eq!(first.pixel(36, 18), Some([0, 255, 0, 255]));
    assert_eq!(first.pixel(59, 5), Some([0, 255, 255, 255]));
    assert_eq!([compiled.get_last_id(), compiled.get_last_index()], [1, 0]);
    assert_eq!(interpreted.get("last-id")?, HostValue::Int(1));
    assert_eq!(interpreted.get("last-index")?, HostValue::Int(0));

    click_repeated_canvas_child(renderer, &mut compiled, 25.0, 12.0)?;
    click_repeated_canvas_child(renderer, &mut interpreted, 25.0, 12.0)?;
    assert!(compiled.get_first_selected());
    assert_eq!(interpreted.get("first-selected")?, HostValue::Bool(true));

    compiled.invoke_reorder();
    interpreted.invoke("reorder", &[])?;
    let (moved, moved_mount) = click_repeated_canvas_child(renderer, &mut compiled, 36.0, 5.0)?;
    let (dynamic, moved_dynamic_mount) =
        click_repeated_canvas_child(renderer, &mut interpreted, 36.0, 5.0)?;
    assert_same_pixels(&moved.rgba, &dynamic.rgba);
    assert_eq!(moved.pixel(10, 18), Some([0, 255, 0, 255]));
    assert_eq!(moved.pixel(36, 18), Some([255, 0, 0, 255]));
    assert_eq!(moved.pixel(10, 5), Some([255, 0, 255, 255]));
    assert_eq!(moved.pixel(36, 5), Some([0, 0, 255, 255]));
    assert_eq!(moved_mount.id(), first_mount.id());
    assert_eq!(moved_dynamic_mount.id(), first_dynamic_mount.id());
    assert_eq!([compiled.get_last_id(), compiled.get_last_index()], [1, 1]);
    assert_eq!(interpreted.get("last-id")?, HostValue::Int(1));
    assert_eq!(interpreted.get("last-index")?, HostValue::Int(1));
    assert!(!compiled.get_first_selected());
    assert!(compiled.get_second_selected());
    assert_eq!(interpreted.get("first-selected")?, HostValue::Bool(false));
    assert_eq!(interpreted.get("second-selected")?, HostValue::Bool(true));

    compiled.invoke_remove_last();
    interpreted.invoke("remove-last", &[])?;
    let (remaining, _) = click_repeated_canvas_child(renderer, &mut compiled, 10.0, 5.0)?;
    let (dynamic, _) = click_repeated_canvas_child(renderer, &mut interpreted, 10.0, 5.0)?;
    assert_same_pixels(&remaining.rgba, &dynamic.rgba);
    for frame in [&remaining, &dynamic] {
        assert_eq!(x(frame, &[0, 1, 0]), 6.0);
        assert_eq!(x(frame, &[0, 2]), 32.0);
    }
    assert_eq!(remaining.pixel(10, 18), Some([0, 255, 0, 255]));
    assert_eq!(remaining.pixel(33, 5), Some([0, 255, 255, 255]));
    assert_eq!(remaining.pixel(59, 5), Some([255; 4]));
    assert!(!first_mount.is_live());
    assert!(!first_dynamic_mount.is_live());
    assert_eq!([compiled.get_last_id(), compiled.get_last_index()], [2, 0]);
    assert_eq!(interpreted.get("last-id")?, HostValue::Int(2));
    assert_eq!(interpreted.get("last-index")?, HostValue::Int(0));
    Ok(())
}

fn exercise_canvas_repeat_stacking(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    fn check(
        renderer: &mut Renderer,
        compiled: &mut impl Component,
        interpreted: &mut xrack_interpreter::Instance,
        pixel: [u8; 4],
        row: i64,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (aot, _) = click_repeated_canvas_child(renderer, compiled, 59.0, 5.0)?;
        let (dynamic, _) = click_repeated_canvas_child(renderer, interpreted, 59.0, 5.0)?;
        assert_same_pixels(&aot.rgba, &dynamic.rgba);
        assert_eq!(aot.pixel(57, 5), Some([0, 255, 0, 255]));
        assert_eq!(aot.pixel(59, 5), Some(pixel));
        assert_eq!(interpreted.get("clicked-row")?, HostValue::Int(row));
        Ok(())
    }

    let mut compiled = canvas_effects_ui::CanvasRepeatStackingProbe::new();
    let mut absolute = canvas_effects_ui::CanvasAbsoluteStackingProbe::new();
    let mut interpreted = program.create("CanvasRepeatStackingProbe")?;
    let mut absolute_dynamic = program.create("CanvasAbsoluteStackingProbe")?;
    for (z, pixel, row) in [
        (2.0, [0, 255, 0, 255], 1),
        (0.0, [0, 255, 255, 255], 9),
        (-2.0, [0, 255, 255, 255], 9),
        (3.0, [0, 255, 0, 255], 1),
    ] {
        compiled.set_row_z(z);
        absolute.set_row_z(z);
        interpreted.set("row-z", HostValue::Float(z))?;
        absolute_dynamic.set("row-z", HostValue::Float(z))?;
        check(renderer, &mut compiled, &mut interpreted, pixel, row)?;
        check(renderer, &mut absolute, &mut absolute_dynamic, pixel, row)?;
        assert_eq!(compiled.get_clicked_row(), row, "layout z={z}");
        assert_eq!(absolute.get_clicked_row(), row, "positioned z={z}");
    }
    Ok(())
}

fn exercise_canvas_antialiasing(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasAntialiasProbe::new();
    let interpreted = program.create("CanvasAntialiasProbe")?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        renderer.prepare_canvas_frame(scene);
        let smoothed = renderer.snapshot_canvas(scene, "drawing", [0, 0], [64, 48], 1.0)?;
        assert!(
            smoothed
                .pixel(4, 4)
                .is_some_and(|rgba| (1..255).contains(&rgba[3]))
        );
    }
    compiled.invoke_capture_and_disable();
    interpreted.invoke("capture-and-disable", &[])?;

    let verify_hard_edges = |snapshot: &Snapshot| {
        // Qt 6.11.3 without antialiasing covers these same integer centers.
        assert_eq!(snapshot.pixel(1, 1), Some([255, 0, 0, 255]));
        assert_eq!(snapshot.pixel(4, 4), Some([0; 4]));
        assert_eq!(snapshot.pixel(13, 3), Some([0, 255, 0, 255]));
        assert_eq!(snapshot.pixel(43, 4), Some([255, 0, 255, 255]));
        assert_eq!(snapshot.pixel(47, 7), Some([0; 4]));
        assert_eq!(snapshot.pixel(55, 3), Some([0, 255, 255, 255]));
        assert_eq!(snapshot.pixel(42, 19), Some([255, 128, 0, 255]));
        assert!((15..32).any(|y| (1..38).any(|x| snapshot.pixel(x, y) == Some([255; 4]))));
        let partial = snapshot
            .rgba
            .chunks_exact(4)
            .position(|pixel| (1..255).contains(&pixel[3]));
        assert!(
            partial.is_none(),
            "unexpected partial Canvas coverage at {partial:?}"
        );
    };
    let scene = compiled.render();
    let isolated = renderer.snapshot_canvas(&scene, "drawing", [0, 0], [64, 48], 1.0)?;
    verify_hard_edges(&isolated);
    let immediate = draw_canvas_at_scale(renderer, &scene, 1.0)?;
    assert_eq!(immediate.pixel(1, 1), Some([255, 0, 0, 255]));
    assert_eq!(immediate.pixel(4, 4), Some([0, 0, 0, 255]));
    let dynamic = draw_canvas_at_scale(renderer, interpreted.try_render()?.as_ref(), 1.0)?;
    assert_same_pixels(&dynamic.rgba, &immediate.rgba);
    {
        let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(compiled.render()));
        compiled.invoke_capture_current();
    }
    {
        let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
        interpreted.invoke("capture-current", &[])?;
    }
    let current = compiled.get_current_pixels();
    assert_eq!(current.pixel(1, 1), Color(0xff0000ff));
    assert_eq!(current.pixel(4, 4), Color(0));
    let HostValue::TextureData2D(interpreted_current) = interpreted.get("current-pixels")? else {
        return Err("missing interpreted Canvas current pixels".into());
    };
    assert_same_pixels(
        interpreted_current
            .image()
            .ok_or("empty interpreted Canvas current readback")?
            .rgba(),
        current
            .image()
            .ok_or("empty compiled Canvas current readback")?
            .rgba(),
    );

    wait_for_file(|| {
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let frame = draw_canvas_at_scale(renderer, scene, 1.0)?;
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
        assert_eq!(compiled.get_read_error(), "");
        assert_eq!(
            interpreted.get("read-error")?,
            HostValue::String(String::new())
        );
        Ok(compiled.get_queued_pixels().is_valid()
            && matches!(interpreted.get("queued-pixels")?, HostValue::TextureData2D(pixels) if pixels.is_valid()))
    })?;
    let queued = compiled.get_queued_pixels();
    assert!((1..255).contains(&(queued.pixel(4, 4).0 & 255)));
    let HostValue::TextureData2D(interpreted_queued) = interpreted.get("queued-pixels")? else {
        return Err("missing interpreted Canvas queued pixels".into());
    };
    assert_same_pixels(
        interpreted_queued
            .image()
            .ok_or("empty interpreted Canvas queued readback")?
            .rgba(),
        queued
            .image()
            .ok_or("empty compiled Canvas queued readback")?
            .rgba(),
    );

    compiled.set_tiles(Length(16.0));
    interpreted.set("tiles", HostValue::Length(Length(16.0)))?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let tiled = draw_canvas_at_scale(renderer, scene, 1.0)?;
        assert_same_pixels(&tiled.rgba, &immediate.rgba);
    }
    for threaded in [false, true] {
        let worker = program.create("CanvasAntialiasProbe")?;
        worker.set("tiles", HostValue::Length(Length(16.0)))?;
        worker.set("threaded", HostValue::Bool(threaded))?;
        renderer.prepare_canvas_frame(worker.try_render()?.as_ref());
        let render = |renderer: &mut Renderer| {
            let scene = worker.try_render()?;
            if threaded {
                let complete = renderer.canvas_tile_stats().background + 1;
                Ok::<_, Box<dyn std::error::Error>>(wait_for_canvas(
                    renderer, &scene, complete, 1.0,
                )?)
            } else {
                Ok(draw_canvas_at_scale(renderer, &scene, 1.0)?)
            }
        };
        let smoothed = render(renderer)?;
        assert!(
            smoothed
                .pixel(4, 4)
                .is_some_and(|rgba| (1..255).contains(&rgba[0]))
        );
        worker.set("edge-smoothing", HostValue::Bool(false))?;
        let hard = render(renderer)?;
        assert_same_pixels(&hard.rgba, &immediate.rgba);
    }
    Ok(())
}

fn exercise_canvas_small_caps(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_text_ui::CanvasSmallCapsProbe::new();
    let interpreted = program.create("CanvasSmallCapsProbe")?;
    {
        let _scope = renderer.text.canvas_text_scope(&compiled.render());
        compiled.invoke_exercise();
    }
    {
        let scene = interpreted.try_render()?;
        let _scope = renderer.text.canvas_text_scope(scene.as_ref());
        interpreted.invoke("exercise", &[])?;
    }
    assert!(compiled.get_uppercase_unchanged());
    assert!(compiled.get_restored());
    assert!(!compiled.get_expected_path().is_empty());
    assert!(
        (compiled.get_measured().0 - compiled.get_expected().0).abs() < 0.00001,
        "measured {:?}, expected {:?}",
        compiled.get_measured(),
        compiled.get_expected(),
    );
    assert_eq!(
        compiled.get_rounded(),
        Length(compiled.get_measured().0.round())
    );
    assert_eq!(
        compiled.get_path(),
        xrack_runtime::canvas_transform_path(
            &compiled.get_expected_path(),
            xrack_runtime::Transform2D::IDENTITY
        ),
    );
    for (name, value) in [
        ("uppercase-unchanged", HostValue::Bool(true)),
        ("restored", HostValue::Bool(true)),
        ("measured", HostValue::Length(compiled.get_measured())),
        ("rounded", HostValue::Length(compiled.get_rounded())),
        ("path", HostValue::String(compiled.get_path())),
        (
            "expected-path",
            HostValue::String(compiled.get_expected_path()),
        ),
    ] {
        assert_eq!(interpreted.get(name)?, value, "{name}");
    }
    let input = Interaction::default();
    for _ in 0..3 {
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let image = renderer.snapshot(scene, 104, 72, 1.0, &input)?;
            for y in 0..image.height {
                for x in 0..52 {
                    assert_eq!(
                        image.pixel(x, y),
                        image.pixel(x + 52, y),
                        "small caps ({x}, {y})"
                    );
                }
            }
            assert!(image.rgba.chunks_exact(4).any(|p| p == [255, 0, 0, 255]));
            renderer.finish_canvas_frame(scene, &image.layout);
        }
    }
    assert_eq!(compiled.get_async_width(), compiled.get_measured());
    assert_eq!(compiled.get_async_path(), compiled.get_expected_path());
    assert_eq!(
        interpreted.get("async-width")?,
        HostValue::Length(compiled.get_measured())
    );
    assert_eq!(
        interpreted.get("async-path")?,
        HostValue::String(compiled.get_expected_path())
    );
    Ok(())
}

fn exercise_canvas_font_family_fallback(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_text_ui::CanvasFontFallbackProbe::new();
    let interpreted = program.create("CanvasFontFallbackProbe")?;
    {
        let _scope = renderer.text.canvas_text_scope(&compiled.render());
        compiled.invoke_exercise();
    }
    {
        let scene = interpreted.try_render()?;
        let _scope = renderer.text.canvas_text_scope(scene.as_ref());
        interpreted.invoke("exercise", &[])?;
    }
    assert!(!compiled.get_preferred_outline().is_empty());
    assert_eq!(
        compiled.get_missing_first_outline(),
        compiled.get_preferred_outline()
    );
    assert_eq!(
        compiled.get_missing_first_width(),
        compiled.get_preferred_face_width()
    );
    assert!((compiled.get_mixed_width().0 - compiled.get_expected_mixed_width().0).abs() < 0.00001);
    assert!((compiled.get_caps_width().0 - compiled.get_expected_caps_width().0).abs() < 0.00001);
    assert!(!compiled.get_mixed_outline().is_empty());
    for (name, value) in [
        (
            "missing-first-outline",
            HostValue::String(compiled.get_missing_first_outline()),
        ),
        (
            "missing-first-width",
            HostValue::Length(compiled.get_missing_first_width()),
        ),
        ("mixed-width", HostValue::Length(compiled.get_mixed_width())),
        ("caps-width", HostValue::Length(compiled.get_caps_width())),
        (
            "mixed-outline",
            HostValue::String(compiled.get_mixed_outline()),
        ),
    ] {
        assert_eq!(interpreted.get(name)?, value, "{name}");
    }
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let frame = renderer.snapshot(scene, 104, 78, 1.0, &Interaction::default())?;
        for y in 0..frame.height {
            for x in 0..52 {
                assert_eq!(
                    frame.pixel(x, y),
                    frame.pixel(x + 52, y),
                    "font fallback ({x}, {y})"
                );
            }
        }
        assert!(frame.rgba.chunks_exact(4).any(|p| p == [255, 0, 0, 255]));
        renderer.finish_canvas_frame(scene, &frame.layout);
    }
    assert!(!compiled.get_requested_outline().is_empty());
    assert_eq!(
        compiled.get_async_outline(),
        compiled.get_requested_outline()
    );
    assert_eq!(
        interpreted.get("async-outline")?,
        HostValue::String(compiled.get_requested_outline())
    );
    Ok(())
}

fn exercise_canvas_oblique(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_text_ui::CanvasObliqueProbe::new();
    let interpreted = program.create("CanvasObliqueProbe")?;
    {
        let _scope = renderer.text.canvas_text_scope(&compiled.render());
        compiled.invoke_exercise();
    }
    {
        let scene = interpreted.try_render()?;
        let _scope = renderer.text.canvas_text_scope(scene.as_ref());
        interpreted.invoke("exercise", &[])?;
    }
    assert!(compiled.get_italic_selected());
    assert!(compiled.get_style_restored());
    assert_eq!(compiled.get_advance(), compiled.get_normal_advance());
    assert!(!compiled.get_oblique_outline().is_empty());
    assert_ne!(
        compiled.get_oblique_outline(),
        compiled.get_upright_outline()
    );
    assert_eq!(
        compiled.get_current_outline(),
        xrack_runtime::canvas_transform_path(
            &compiled.get_oblique_outline(),
            xrack_runtime::Transform2D::IDENTITY
        )
    );
    for (name, value) in [
        ("italic-selected", HostValue::Bool(true)),
        ("style-restored", HostValue::Bool(true)),
        ("advance", HostValue::Length(compiled.get_advance())),
        (
            "oblique-outline",
            HostValue::String(compiled.get_oblique_outline()),
        ),
        (
            "current-outline",
            HostValue::String(compiled.get_current_outline()),
        ),
    ] {
        assert_eq!(interpreted.get(name)?, value, "{name}");
    }
    for _ in 0..2 {
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let frame = renderer.snapshot(scene, 104, 76, 1.0, &Interaction::default())?;
            for y in 0..frame.height {
                for x in 0..52 {
                    assert_eq!(
                        frame.pixel(x, y),
                        frame.pixel(x + 52, y),
                        "oblique ({x}, {y})"
                    );
                }
            }
            assert!(frame.rgba.chunks_exact(4).any(|p| p == [255, 0, 0, 255]));
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
    }
    assert_eq!(compiled.get_async_advance(), compiled.get_advance());
    assert_eq!(compiled.get_async_outline(), compiled.get_oblique_outline());
    assert_eq!(
        interpreted.get("async-advance")?,
        HostValue::Length(compiled.get_advance())
    );
    assert_eq!(
        interpreted.get("async-outline")?,
        HostValue::String(compiled.get_oblique_outline())
    );
    Ok(())
}

fn exercise_canvas_text_parity(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_text_ui::CanvasTextParityProbe::new();
    let interpreted = program.create("CanvasTextParityProbe")?;
    {
        let _scope = renderer.text.canvas_text_scope(&compiled.render());
        compiled.invoke_exercise();
    }
    {
        let scene = interpreted.try_render()?;
        let _scope = renderer.text.canvas_text_scope(scene.as_ref());
        interpreted.invoke("exercise", &[])?;
    }
    assert!(compiled.get_advances_match());
    assert!(compiled.get_outlines_match());
    assert!(compiled.get_italic_outline_changed());
    assert!(!compiled.get_outline().is_empty());
    for (name, value) in [
        ("advances-match", HostValue::Bool(true)),
        ("outlines-match", HostValue::Bool(true)),
        ("italic-outline-changed", HostValue::Bool(true)),
        ("advance", HostValue::Length(compiled.get_advance())),
        ("outline", HostValue::String(compiled.get_outline())),
    ] {
        assert_eq!(interpreted.get(name)?, value, "{name}");
    }
    for _ in 0..2 {
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let frame = renderer.snapshot(scene, 168, 124, 1.0, &Interaction::default())?;
            for (top, bottom) in [(0, 25), (25, 49), (49, 73), (73, 98)] {
                let mut has_ink = false;
                let mut differs_from_control = false;
                for y in top..bottom {
                    for x in 0..56 {
                        let pixel = frame.pixel(x, y);
                        assert_eq!(pixel, frame.pixel(x + 56, y), "text parity ({x}, {y})");
                        has_ink |= pixel != Some([255, 255, 255, 255]);
                        differs_from_control |= pixel != frame.pixel(x + 112, y);
                    }
                }
                assert!(has_ink && differs_from_control, "text row {top}..{bottom}");
            }
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
    }
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        // Read the two gradients at the same raster origin, avoiding differences
        // from the window-space floating-point interpolation of color stops.
        let actual = renderer.snapshot_canvas(scene, "drawing", [0, 98], [56, 26], 1.0)?;
        let reference = renderer.snapshot_canvas(scene, "reference", [0, 98], [56, 26], 1.0)?;
        let control = renderer.snapshot_canvas(scene, "control", [0, 98], [56, 26], 1.0)?;
        assert_eq!(
            actual.rgba, reference.rgba,
            "synthetic slant moved the gradient"
        );
        assert!(actual.rgba.chunks_exact(4).any(|pixel| pixel[3] != 0));
        assert_ne!(actual.rgba, control.rgba, "gradient paint was skipped");
    }
    assert_eq!(compiled.get_async_advance(), compiled.get_advance());
    assert_eq!(compiled.get_async_outline(), compiled.get_outline());
    assert_eq!(
        interpreted.get("async-advance")?,
        HostValue::Length(compiled.get_advance())
    );
    assert_eq!(
        interpreted.get("async-outline")?,
        HostValue::String(compiled.get_outline())
    );
    Ok(())
}

fn exercise_canvas_tabs(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_text_ui::CanvasTabProbe::new();
    let interpreted = program.create("CanvasTabProbe")?;
    {
        let _scope = renderer.text.canvas_text_scope(&compiled.render());
        compiled.invoke_exercise();
    }
    {
        let scene = interpreted.try_render()?;
        let _scope = renderer.text.canvas_text_scope(scene.as_ref());
        interpreted.invoke("exercise", &[])?;
    }
    assert!(compiled.get_widths_match());
    assert!(compiled.get_outlines_match());
    for (name, value) in [
        ("widths-match", HostValue::Bool(true)),
        ("outlines-match", HostValue::Bool(true)),
        (
            "width-with-tab",
            HostValue::Length(compiled.get_width_with_tab()),
        ),
        ("outline", HostValue::String(compiled.get_outline())),
    ] {
        assert_eq!(interpreted.get(name)?, value, "{name}");
    }
    for _ in 0..2 {
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let frame = renderer.snapshot(scene, 336, 96, 1.0, &Interaction::default())?;
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
    }
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let actual = renderer.snapshot_canvas(scene, "drawing", [0, 0], [168, 96], 1.0)?;
        let reference = renderer.snapshot_canvas(scene, "reference", [0, 0], [168, 96], 1.0)?;
        for (top, bottom) in [(0, 24), (24, 46), (46, 71), (71, 96)] {
            let range = top * 168 * 4..bottom * 168 * 4;
            let row = &actual.rgba[range.clone()];
            assert!(row.chunks_exact(4).any(|p| p[3] != 0), "text row {top}");
            let first_difference = row
                .chunks_exact(4)
                .zip(reference.rgba[range].chunks_exact(4))
                .position(|(actual, expected)| actual != expected);
            assert_eq!(first_difference, None, "tab drawing at row {top}");
        }
    }
    assert_eq!(compiled.get_async_width(), compiled.get_width_with_tab());
    assert_eq!(compiled.get_async_outline(), compiled.get_outline());
    assert_eq!(
        interpreted.get("async-width")?,
        HostValue::Length(compiled.get_width_with_tab())
    );
    assert_eq!(
        interpreted.get("async-outline")?,
        HostValue::String(compiled.get_outline())
    );
    Ok(())
}

fn exercise_sync_canvas_text(renderer: &mut Renderer) -> Result<(), Box<dyn std::error::Error>> {
    let path = Runfiles::create()?
        .rlocation(std::env::var("XRACK_CANVAS_TEXT_SOURCE")?)
        .ok_or("missing Canvas text test source")?;
    let program = load_canvas_program(&path)?;
    exercise_canvas_small_caps(renderer, &program)?;
    exercise_canvas_font_family_fallback(renderer, &program)?;
    exercise_canvas_oblique(renderer, &program)?;
    exercise_canvas_text_parity(renderer, &program)?;
    exercise_canvas_tabs(renderer, &program)?;
    let mut compiled = canvas_text_ui::CanvasSyncText::new();
    let interpreted = program.create("CanvasSyncText")?;
    let font = Font {
        family: "XRack Outline Example".into(),
        size: Length(20.0),
        ..Font::default()
    };
    assert_eq!(xrack_runtime::canvas_text_width("O", &font), Length(0.0));
    {
        let _scope = renderer.text.canvas_text_scope(&compiled.render());
        let mut fontless = xrack_renderer_wgpu::TextSystem::bundled_only();
        {
            let _nested =
                fontless.canvas_text_scope(&Node::new(xrack_runtime::ItemKind::Window, None));
            assert_eq!(xrack_runtime::canvas_text_width("O", &font), Length(0.0));
        }
        compiled.invoke_draw_samples();
    }
    {
        let scene = interpreted.try_render()?;
        let _scope = renderer.text.canvas_text_scope(scene.as_ref());
        interpreted.invoke("draw-samples", &[])?;
    }
    assert_eq!(compiled.get_advance(), Length(18.0));
    assert_eq!(interpreted.get("advance")?, HostValue::Length(Length(18.0)));
    assert_eq!(compiled.get_empty_advance(), Length(0.0));
    assert_eq!(
        interpreted.get("empty-advance")?,
        HostValue::Length(Length(0.0))
    );
    assert_eq!(
        interpreted.get("path")?,
        HostValue::String(compiled.get_path())
    );
    assert_eq!(xrack_runtime::canvas_text_width("O", &font), Length(0.0));

    let aot = draw_canvas_at_scale(renderer, &compiled.render(), 1.0)?;
    let dynamic = draw_canvas_at_scale(renderer, interpreted.try_render()?.as_ref(), 1.0)?;
    assert_same_pixels(&aot.rgba, &dynamic.rgba);
    // The same 20px embedded face measures 18px on Qt 6.11.3.
    for (point, pixel) in [
        ((3, 3), [255, 0, 0, 255]),
        ((15, 18), [255, 0, 0, 255]),
        ((20, 22), [255; 4]),
        ((15, 31), [255; 4]),
        ((29, 42), [255; 4]),
        ((31, 40), [255, 0, 0, 255]),
        ((46, 40), [255, 0, 0, 255]),
    ] {
        assert_eq!(aot.pixel(point.0, point.1), Some(pixel), "{point:?}");
    }

    renderer.set_text_scale(1.5);
    {
        let _scope = renderer.text.canvas_text_scope(&compiled.render());
        let unrounded = xrack_runtime::canvas_text_width("O", &font);
        assert!((unrounded.0 - 26.4).abs() < 0.01, "{unrounded:?}");
        compiled.invoke_draw_samples();
    }
    assert_eq!(compiled.get_advance(), Length(26.0));
    renderer.set_text_scale(1.0);
    Ok(())
}

fn exercise_canvas_context_styles(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasContextStyles::new();
    let interpreted = program.create("CanvasContextStyles")?;
    compiled.invoke_draw_samples();
    interpreted.invoke("draw-samples", &[])?;

    for (name, checked) in [
        ("defaults-ok", compiled.get_defaults_ok()),
        ("restored-ok", compiled.get_restored_ok()),
        ("dash-copy-ok", compiled.get_dash_copy_ok()),
        ("rule-ok", compiled.get_rule_ok()),
        ("path-ok", compiled.get_path_ok()),
    ] {
        assert!(checked, "{name}");
        assert_eq!(interpreted.get(name)?, HostValue::Bool(true), "{name}");
    }
    let input = Interaction::default();
    let aot = renderer.snapshot(&compiled.render(), 128, 64, 1.0, &input)?;
    let dynamic = renderer.snapshot(interpreted.try_render()?.as_ref(), 128, 64, 1.0, &input)?;
    assert_same_pixels(&aot.rgba, &dynamic.rgba);
    for (x, y, expected) in [
        (5, 5, [0, 0, 0, 255]),
        (17, 5, [0, 255, 0, 255]),
        (41, 5, [0, 255, 0, 255]),
        (58, 5, [255, 0, 0, 255]),
        (65, 10, [255; 4]),
        (58, 13, [0, 0, 255, 255]),
        (65, 13, [255; 4]),
        (19, 21, [255, 0, 0, 255]),
        (30, 21, [128, 0, 128, 255]),
        (5, 31, [0, 0, 255, 255]),
        (8, 31, [0, 0, 255, 255]),
        (12, 31, [255; 4]),
        (87, 5, [0, 0, 255, 255]),
        (87, 8, [128, 0, 128, 255]),
        (89, 8, [255; 4]),
    ] {
        assert_eq!(aot.pixel(x, y), Some(expected), "({x}, {y})");
    }
    let first_gradient = aot.pixel(27, 5).ok_or("Canvas fill gradient is absent")?;
    let last_gradient = aot.pixel(32, 5).ok_or("Canvas fill gradient is absent")?;
    assert!(first_gradient[1] < last_gradient[1]);
    assert_eq!(first_gradient[2], 255);
    assert_eq!(last_gradient[2], 255);
    assert!((8..28).any(|x| (39..63).any(|y| aot.pixel(x, y) == Some([255, 0, 0, 255]))));
    assert!((37..59).any(|x| (39..63).any(|y| aot.pixel(x, y) == Some([0, 0, 255, 255]))));
    assert!((13..32).any(|x| (33..44).any(|y| aot.pixel(x, y) == Some([255, 0, 0, 255]))));

    compiled.invoke_reset_styles();
    interpreted.invoke("reset-styles", &[])?;
    let aot = renderer.snapshot(&compiled.render(), 128, 64, 1.0, &input)?;
    let dynamic = renderer.snapshot(interpreted.try_render()?.as_ref(), 128, 64, 1.0, &input)?;
    assert_same_pixels(&aot.rgba, &dynamic.rgba);
    assert_eq!(aot.pixel(117, 5), Some([0, 0, 0, 255]));
    assert_eq!(aot.pixel(19, 21), Some([255, 0, 0, 255]));
    Ok(())
}

fn exercise_qt_shadow_blur(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasShadowBlurParity::new();
    let interpreted = program.create("CanvasShadowBlurParity")?;
    let input = Interaction::default();
    let scene = compiled.render();
    let interpreted_scene = interpreted.try_render()?;
    let aot = renderer.snapshot(&scene, 160, 64, 1.0, &input)?;
    let dynamic = renderer.snapshot(&interpreted_scene, 160, 64, 1.0, &input)?;
    assert_same_pixels(&aot.rgba, &dynamic.rgba);

    // Gray values measured on Qt 6.8.3 with an RGBA8 Canvas and smoothing.
    let expect_gray = |frame: &Snapshot, x, y, expected: &[u8]| {
        let actual: Vec<_> = (0..expected.len())
            .map(|index| frame.pixel(x + index as u32, y).map(|pixel| pixel[0]))
            .collect();
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(a, b)| a.is_some_and(|a| a.abs_diff(*b) <= 2)),
            "shadow row at {x},{y}: {actual:?}, Qt {expected:?}",
        );
    };
    expect_gray(
        &aot,
        30,
        12,
        &[76, 93, 114, 136, 159, 182, 203, 220, 233, 242, 249, 252],
    );
    expect_gray(
        &aot,
        124,
        12,
        &[75, 82, 90, 100, 110, 121, 132, 143, 155, 166, 178, 189],
    );
    expect_gray(
        &aot,
        30,
        44,
        &[167, 175, 185, 196, 208, 219, 229, 238, 244, 249, 252, 254],
    );
    let hidpi = renderer.snapshot(&scene, 320, 128, 2.0, &input)?;
    let hidpi_dynamic = renderer.snapshot(&interpreted_scene, 320, 128, 2.0, &input)?;
    assert_same_pixels(&hidpi.rgba, &hidpi_dynamic.rgba);
    expect_gray(
        &hidpi,
        60,
        24,
        &[76, 83, 91, 101, 111, 122, 133, 144, 156, 167, 178, 189],
    );
    compiled.set_blur(Length(26.0));
    interpreted.set("blur", HostValue::Length(Length(26.0)))?;
    let large = renderer.snapshot(&compiled.render(), 160, 64, 1.0, &input)?;
    let large_dynamic =
        renderer.snapshot(interpreted.try_render()?.as_ref(), 160, 64, 1.0, &input)?;
    assert_same_pixels(&large.rgba, &large_dynamic.rgba);

    // Independent Qt 6.11.3 results for the larger box, including scaling
    // and partial opacity. The browser render path uses a summed-area table.
    expect_gray(
        &large,
        30,
        12,
        &[233, 233, 233, 234, 234, 235, 235, 236, 237, 238, 239, 240],
    );
    expect_gray(
        &large,
        124,
        12,
        &[233, 233, 233, 233, 233, 234, 234, 234, 234, 235, 235, 235],
    );
    expect_gray(
        &large,
        30,
        44,
        &[244, 244, 244, 245, 245, 245, 245, 246, 246, 247, 247, 248],
    );
    Ok(())
}

fn exercise_wide_pixels(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = CanvasWidePixels::new();
    let interpreted = program.create("CanvasWidePixels")?;
    compiled.invoke_capture();
    interpreted.invoke("capture", &[])?;
    wait_for_file(|| {
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let frame = draw_canvas_at_scale(renderer, scene, 1.0)?;
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
        assert_eq!(compiled.get_failure(), "");
        assert_eq!(
            interpreted.get("failure")?,
            HostValue::String(String::new())
        );
        Ok(compiled.get_result().is_valid()
            && matches!(interpreted.get("result")?, HostValue::TextureData2D(pixels) if pixels.is_valid()))
    })?;
    let aot = compiled.get_result();
    let HostValue::TextureData2D(interpreted) = interpreted.get("result")? else {
        return Err("missing interpreted wide readback".into());
    };
    assert_eq!((aot.width(), aot.height()), (3000, 1));
    assert_eq!((interpreted.width(), interpreted.height()), (3000, 1));
    assert_eq!(aot.pixel(2999, 0), Color(0xff0000ff));
    assert_eq!(interpreted.pixel(2999, 0), aot.pixel(2999, 0));
    assert_eq!(aot.pixel(2700, 0), Color(0));
    assert_eq!(interpreted.pixel(2700, 0), Color(0));
    Ok(())
}

fn exercise_large_pixels(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasLargePixelsProbe::new();
    let interpreted = program.create("CanvasLargePixelsProbe")?;
    renderer.set_canvas_device_scale(1.0);
    let read_interpreted = |property: &str| {
        let HostValue::TextureData2D(data) = interpreted.get(property)? else {
            return Err(format!("missing interpreted Canvas data {property}").into());
        };
        Ok::<_, Box<dyn std::error::Error>>(data)
    };
    let assert_region = |pixels: &TextureData2D, red, purple, yellow| {
        assert_eq!([pixels.width(), pixels.height()], [8200, 8000]);
        assert_eq!(pixels.rgba().len(), 262_400_000);
        assert_eq!(pixels.pixel(5, 5), red);
        assert_eq!(pixels.pixel(4095, 4095), purple);
        assert_eq!(pixels.pixel(4096, 4095), purple);
        assert_eq!(pixels.pixel(4095, 4096), purple);
        assert_eq!(pixels.pixel(4096, 4096), purple);
        assert_eq!(pixels.pixel(8199, 7999), yellow);
        assert_eq!(pixels.pixel(2000, 2000), Color(0));
    };
    let red = Color(0xff0000ff);
    let purple = Color(0x8000ff80);
    let yellow = Color(0xffff00ff);
    {
        let _scope = renderer.canvas_callback_scope(compiled.render_shared());
        compiled.invoke_read_content();
        compiled.invoke_copy_corner();
    }
    {
        let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
        interpreted.invoke("read-content", &[])?;
        interpreted.invoke("copy-corner", &[])?;
    }
    assert_region(&compiled.get_pixels(), red, purple, yellow);
    assert_same_pixels(
        compiled.get_pixels().rgba(),
        read_interpreted("pixels")?.rgba(),
    );
    let corner = compiled.get_corner();
    assert_eq!(corner.pixel(0, 0), Color(0));
    assert_eq!(corner.pixel(3, 3), yellow);
    assert_same_pixels(corner.rgba(), read_interpreted("corner")?.rgba());
    {
        let _scope = renderer.canvas_callback_scope(compiled.render_shared());
        compiled.invoke_edit_last_pixel();
    }
    {
        let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
        interpreted.invoke("edit-last-pixel", &[])?;
    }
    let edited = Color(0x128fd7ff);
    assert_region(&compiled.get_edited(), red, purple, edited);
    assert_same_pixels(
        compiled.get_edited().rgba(),
        read_interpreted("edited")?.rgba(),
    );
    assert_eq!(compiled.get_corner().pixel(0, 0), edited);
    assert_eq!(read_interpreted("corner")?.pixel(0, 0), edited);
    assert_eq!(compiled.get_pixels().pixel(8199, 7999), yellow);
    assert_eq!(read_interpreted("pixels")?.pixel(8199, 7999), yellow);
    compiled.invoke_release();
    interpreted.invoke("release", &[])?;

    {
        let _scope = renderer.canvas_callback_scope(compiled.render_shared());
        compiled.invoke_read_viewport();
    }
    {
        let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
        interpreted.invoke("read-viewport", &[])?;
    }
    assert_region(&compiled.get_pixels(), red, Color(0), Color(0));
    assert_same_pixels(
        compiled.get_pixels().rgba(),
        read_interpreted("pixels")?.rgba(),
    );
    compiled.invoke_release();
    interpreted.invoke("release", &[])?;

    compiled.invoke_blank();
    assert_region(&compiled.get_pixels(), Color(0), Color(0), Color(0));
    compiled.invoke_release();
    interpreted.invoke("blank", &[])?;
    assert_region(&read_interpreted("pixels")?, Color(0), Color(0), Color(0));
    interpreted.invoke("release", &[])?;

    compiled.invoke_queue_read();
    wait_for_file(|| {
        let scene = compiled.render_shared();
        let frame = draw_canvas_at_scale(renderer, &scene, 1.0)?;
        renderer.finish_canvas_frame(&scene, &frame.layout);
        assert_eq!(compiled.get_failure(), "");
        Ok(compiled.get_pixels().is_valid())
    })?;
    interpreted.invoke("queue-read", &[])?;
    wait_for_file(|| {
        let scene = interpreted.try_render()?;
        let frame = draw_canvas_at_scale(renderer, &scene, 1.0)?;
        renderer.finish_canvas_frame(&scene, &frame.layout);
        assert_eq!(
            interpreted.get("failure")?,
            HostValue::String(String::new())
        );
        Ok(read_interpreted("pixels")?.is_valid())
    })?;
    assert_region(&compiled.get_pixels(), red, purple, yellow);
    assert_same_pixels(
        compiled.get_pixels().rgba(),
        read_interpreted("pixels")?.rgba(),
    );
    let png = tempfile::tempdir()?;
    let path = png.path().join("large.png");
    let expected = compiled.get_pixels();
    compiled.invoke_release();
    interpreted.invoke("release", &[])?;
    let tick = |renderer: &mut Renderer, scene: std::rc::Rc<Node>| {
        let frame = draw_canvas_at_scale(renderer, &scene, 1.0)?;
        let _scope = renderer.canvas_callback_scope(scene.clone());
        renderer.finish_canvas_frame(&scene, &frame.layout);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let source = path.to_string_lossy().into_owned();
    compiled.invoke_save_png(source.clone());
    wait_for_file(|| {
        tick(renderer, compiled.render_shared())?;
        assert_eq!(compiled.get_failure(), "");
        Ok(compiled.get_saved())
    })?;
    compiled.invoke_load_png(source.clone());
    wait_for_file(|| {
        tick(renderer, compiled.render_shared())?;
        assert_eq!(compiled.get_failure(), "");
        Ok(compiled.get_pixels().is_valid())
    })?;
    assert_same_pixels(expected.rgba(), compiled.get_pixels().rgba());
    compiled.invoke_release();
    interpreted.invoke("load-png", &[HostValue::String(source)])?;
    wait_for_file(|| {
        tick(renderer, interpreted.try_render()?)?;
        assert_eq!(
            interpreted.get("failure")?,
            HostValue::String(String::new())
        );
        Ok(read_interpreted("pixels")?.is_valid())
    })?;
    assert_same_pixels(expected.rgba(), read_interpreted("pixels")?.rgba());
    Ok(())
}

fn exercise_canvas_pixel_bounds(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasPixelBoundsProbe::new();
    let interpreted = program.create("CanvasPixelBoundsProbe")?;
    {
        let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(compiled.render()));
        compiled.invoke_read();
    }
    {
        let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
        interpreted.invoke("read", &[])?;
    }
    let view =
        |property: &str| -> Result<xrack_runtime::TextureData2D, Box<dyn std::error::Error>> {
            let HostValue::TextureData2D(data) = interpreted.get(property)? else {
                return Err(format!("missing Canvas pixels: {property}").into());
            };
            Ok(data)
        };
    for (property, compiled, size) in [
        ("aligned-left", compiled.get_aligned_left(), [2, 1]),
        ("aligned-right", compiled.get_aligned_right(), [1, 1]),
        ("padded-left", compiled.get_padded_left(), [2, 1]),
        ("tiny-copy", compiled.get_tiny_copy(), [8, 8]),
        ("tiny-blank", compiled.get_tiny_blank(), [1, 1]),
        ("blank", compiled.get_blank(), [3, 2]),
        ("wide-blank", compiled.get_wide_blank(), [32769, 1]),
        ("wide", compiled.get_wide(), [32770, 2]),
        ("tall", compiled.get_tall(), [1, 8195]),
    ] {
        let dynamic = view(property)?;
        assert_eq!([compiled.width(), compiled.height()], size, "{property}");
        assert_eq!([dynamic.width(), dynamic.height()], size, "{property}");
        assert_same_pixels(compiled.rgba(), dynamic.rgba());
    }
    let red = Color(0xff0000ff);
    let green = Color(0x00ff00ff);
    let blue = Color(0x0000ffff);
    let yellow = Color(0xffff00ff);
    let transparent = Color(0);
    assert_eq!(compiled.get_aligned_left().pixel(0, 0), red);
    assert_eq!(compiled.get_aligned_left().pixel(1, 0), green);
    assert_eq!(compiled.get_aligned_right().pixel(0, 0), green);
    assert_eq!(compiled.get_padded_left().pixel(0, 0), transparent);
    assert_eq!(compiled.get_padded_left().pixel(1, 0), red);
    assert_eq!(compiled.get_tiny_copy().pixel(0, 0), red);
    assert_eq!(compiled.get_tiny_blank().pixel(0, 0), transparent);
    assert_eq!(compiled.get_blank().pixel(2, 1), transparent);
    assert_eq!(compiled.get_wide_blank().pixel(32768, 0), transparent);
    assert!(compiled.get_invalid_create());
    assert!(compiled.get_invalid_read());
    assert_eq!(interpreted.get("invalid-create")?, HostValue::Bool(true));
    assert_eq!(interpreted.get("invalid-read")?, HostValue::Bool(true));

    let wide = compiled.get_wide();
    assert_eq!(wide.pixel(0, 0), transparent);
    assert_eq!(wide.pixel(4096, 0), red);
    assert_eq!(wide.pixel(4097, 0), green);
    assert_eq!(wide.pixel(4096, 1), blue);
    assert_eq!(wide.pixel(4097, 1), blue);
    assert_eq!(wide.pixel(32769, 0), yellow);
    let tall = compiled.get_tall();
    assert_eq!(tall.pixel(0, 0), transparent);
    assert_eq!(tall.pixel(0, 4096), yellow);
    assert_eq!(tall.pixel(0, 4097), Color(0x00ffffff));
    assert_eq!(tall.pixel(0, 8194), Color(0xff00ffff));

    let scene = compiled.render();
    let host = renderer.read_canvas_pixels(&scene, "copied", [0, 0], [32769, 2])?;
    assert_eq!([host.width(), host.height()], [32769, 2]);
    assert_eq!(host.pixel(3, 0), red);
    assert_eq!(host.pixel(4, 0), green);
    assert_eq!(host.pixel(32768, 0), transparent);

    compiled.invoke_queue_read();
    interpreted.invoke("queue-read", &[])?;
    wait_for_file(|| {
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let frame = draw_canvas_at_scale(renderer, scene, 1.0)?;
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
        assert_eq!(compiled.get_read_error(), "");
        assert_eq!(
            interpreted.get("read-error")?,
            HostValue::String(String::new())
        );
        Ok(compiled.get_queued().is_valid() && view("queued")?.is_valid())
    })?;
    for queued in [compiled.get_queued(), view("queued")?] {
        assert_eq!([queued.width(), queued.height()], [32770, 2]);
        assert_same_pixels(queued.rgba(), wide.rgba());
    }
    Ok(())
}

fn exercise_canvas_device_pixels(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasDeviceReadProbe::new();
    let interpreted = program.create("CanvasDeviceReadProbe")?;
    let read = |renderer: &mut Renderer,
                compiled: &mut canvas_effects_ui::CanvasDeviceReadProbe|
     -> Result<(), Box<dyn std::error::Error>> {
        {
            let _scope = renderer.canvas_callback_scope(compiled.render_shared());
            compiled.invoke_read();
        }
        {
            let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
            interpreted.invoke("read", &[])?;
        }
        for (name, aot) in [
            ("first-pixels", compiled.get_first_pixels()),
            ("edge-pixels", compiled.get_edge_pixels()),
            ("whole-viewport", compiled.get_whole_viewport()),
            ("logical-snapshot", compiled.get_logical_snapshot()),
        ] {
            let HostValue::TextureData2D(dynamic) = interpreted.get(name)? else {
                return Err(format!("missing interpreted Canvas pixels: {name}").into());
            };
            assert!(aot.is_valid());
            assert_eq!(
                [aot.width(), aot.height()],
                [dynamic.width(), dynamic.height()]
            );
            assert_same_pixels(aot.rgba(), dynamic.rgba());
        }
        assert_eq!(compiled.get_content_origin(), Color(0xff0000ff));
        assert_eq!(
            interpreted.get("content-origin")?,
            HostValue::Color(Color(0xff0000ff))
        );
        Ok(())
    };
    let green = Color(0x00ff00ff);
    let blue = Color(0x0000ffff);
    let yellow = Color(0xffff00ff);
    let red = Color(0xff0000ff);
    let clear = Color(0);
    for (scale, first, edge, size) in [
        (1.0, [green, blue, yellow], [yellow, clear, clear], [8, 4]),
        (2.0, [green, green, blue], [yellow, yellow, yellow], [16, 8]),
    ] {
        renderer.set_canvas_device_scale(scale);
        read(renderer, &mut compiled)?;
        assert_eq!(
            [0, 1, 2].map(|x| compiled.get_first_pixels().pixel(x, 0)),
            first
        );
        assert_eq!(
            [0, 1, 2].map(|x| compiled.get_edge_pixels().pixel(x, 0)),
            edge
        );
        let whole = compiled.get_whole_viewport();
        assert_eq!([whole.width(), whole.height()], size);
        assert_eq!(whole.pixel(0, 0), green);
        assert_eq!(whole.pixel(size[0] - 1, size[1] - 1), yellow);
        let logical = compiled.get_logical_snapshot();
        assert_eq!([logical.width(), logical.height()], [8, 4]);
        assert_eq!(logical.pixel(1, 0), blue);
    }
    renderer.set_canvas_device_scale(1.5);
    read(renderer, &mut compiled)?;
    let whole = compiled.get_whole_viewport();
    assert_eq!([whole.width(), whole.height()], [12, 6]);
    assert_eq!(whole.pixel(0, 0), green);
    assert_eq!(whole.pixel(2, 0), blue);
    assert_eq!(whole.pixel(11, 5), yellow);

    renderer.set_canvas_device_scale(2.0);
    compiled.set_viewport_x(Length(-4.0));
    interpreted.set("viewport-x", HostValue::Length(Length(-4.0)))?;
    read(renderer, &mut compiled)?;
    assert_eq!(
        [0, 1, 2].map(|x| compiled.get_first_pixels().pixel(x, 0)),
        [clear; 3]
    );
    assert_eq!(
        [0, 1, 2].map(|x| compiled.get_edge_pixels().pixel(x, 0)),
        [clear, red, red]
    );
    assert_eq!(compiled.get_whole_viewport().pixel(7, 0), clear);
    assert_eq!(compiled.get_whole_viewport().pixel(8, 0), red);
    renderer.set_canvas_device_scale(1.0);
    Ok(())
}

fn exercise_canvas_fractional_viewport_read(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasFractionalViewportReadProbe::new();
    let interpreted = program.create("CanvasFractionalViewportReadProbe")?;
    let directory = tempfile::tempdir()?;
    let aot_path = directory.path().join("aot.png");
    let interpreter_path = directory.path().join("interpreted.png");
    assert!(renderer.prepare_canvas_frame(&compiled.render_shared()));
    assert!(renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref()));
    let read = |renderer: &mut Renderer,
                compiled: &mut canvas_effects_ui::CanvasFractionalViewportReadProbe,
                [width, height]: [i64; 2]|
     -> Result<(), Box<dyn std::error::Error>> {
        {
            let _scope = renderer.canvas_callback_scope(compiled.render_shared());
            compiled.invoke_read(width, height, aot_path.to_string_lossy().into_owned());
        }
        {
            let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
            interpreted.invoke(
                "read",
                &[
                    HostValue::Int(width),
                    HostValue::Int(height),
                    HostValue::String(interpreter_path.to_string_lossy().into_owned()),
                ],
            )?;
        }
        let whole = compiled.get_whole();
        assert_eq!([whole.width(), whole.height()], [width, height]);
        assert_eq!(whole.pixel(0, 0), Color(0xff0000ff));
        for (name, aot, [x, y], size) in [
            ("whole", whole.clone(), [0, 0], [width, height]),
            ("edge", compiled.get_edge(), [width - 2, height - 2], [5, 5]),
            ("negative", compiled.get_negative(), [-1, -2], [4, 4]),
            ("outside", compiled.get_outside(), [width, 0], [3, 2]),
        ] {
            let HostValue::TextureData2D(dynamic) = interpreted.get(name)? else {
                return Err(format!("missing interpreted Canvas pixels: {name}").into());
            };
            assert_eq!([aot.width(), aot.height()], size);
            assert_eq!([dynamic.width(), dynamic.height()], size);
            assert_same_pixels(aot.rgba(), dynamic.rgba());
            for row in 0..size[1] {
                for column in 0..size[0] {
                    assert_eq!(
                        aot.pixel(column, row),
                        whole.pixel(x + column, y + row),
                        "Canvas read {name} at ({column}, {row}) from {width}×{height}"
                    );
                }
            }
        }
        assert!(compiled.get_saved());
        assert_eq!(interpreted.get("saved")?, HostValue::Bool(true));
        let exported = std::fs::read(&aot_path)?;
        assert_eq!(exported, std::fs::read(&interpreter_path)?);
        let png = xrack_assets::decode_png(&exported)?;
        assert_eq!(png.size, [(width + 3) as u32, (height + 3) as u32]);
        let exported = TextureData2D::from_rgba8(width + 3, height + 3, png.rgba);
        for row in 0..height + 3 {
            for column in 0..width + 3 {
                assert_eq!(exported.pixel(column, row), whole.pixel(column, row));
            }
        }
        Ok(())
    };
    for (scale, size) in [(1.0, [80, 32]), (1.1, [88, 35]), (2.0, [161, 65])] {
        renderer.set_canvas_device_scale(scale);
        read(renderer, &mut compiled, size)?;
    }
    for scene in [compiled.render_shared(), interpreted.try_render()?] {
        renderer.snapshot(&scene, 120, 80, 1.25, &Interaction::default())?;
    }
    compiled.set_viewport_x(Length(200.0));
    compiled.set_viewport_width(Length(20.0));
    interpreted.set("viewport-x", HostValue::Length(Length(200.0)))?;
    interpreted.set("viewport-width", HostValue::Length(Length(20.0)))?;
    for scene in [compiled.render_shared(), interpreted.try_render()?] {
        renderer.snapshot(&scene, 192, 128, 2.0, &Interaction::default())?;
    }
    read(renderer, &mut compiled, [100, 40])?;
    renderer.set_canvas_device_scale(1.0);
    Ok(())
}

fn exercise_canvas_gradient_readback(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasGradientReadProbe::new();
    let interpreted = program.create("CanvasGradientReadProbe")?;
    let premultiplied = |pixel: Color| {
        let [r, g, b, a] = pixel.0.to_be_bytes();
        let [r, g, b] = [r, g, b].map(|ch| ((u16::from(ch) * u16::from(a) + 127) / 255) as u8);
        [r, g, b, a]
    };
    for (scale, width, [x, y], content) in [
        (1.0, 80.0, [7, 8], false),
        (1.1, 80.0, [22, 11], false),
        (1.25, 80.0, [29, 13], false),
        (2.0, 80.0, [31, 24], false),
        (1.0, 80.0, [-2, 10], false),
        (1.0, 4120.0, [4076, 8], false),
        (1.0, 4120.0, [4076, 8], true),
    ] {
        renderer.set_canvas_device_scale(scale);
        compiled.set_extent(Length(width));
        interpreted.set("extent", HostValue::Length(Length(width)))?;
        {
            let _scope = renderer.canvas_callback_scope(compiled.render_shared());
            compiled.invoke_read(x, y, content);
        }
        {
            let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
            interpreted.invoke(
                "read",
                &[
                    HostValue::Int(x),
                    HostValue::Int(y),
                    HostValue::Bool(content),
                ],
            )?;
        }
        let whole = compiled.get_whole();
        let crop = compiled.get_crop();
        assert_eq!([crop.width(), crop.height()], [23, 18]);
        assert_ne!(whole.pixel(x.max(0), y), Color(0));
        for (name, aot) in [("whole", &whole), ("crop", &crop)] {
            let HostValue::TextureData2D(dynamic) = interpreted.get(name)? else {
                return Err(format!("missing interpreted gradient pixels: {name}").into());
            };
            assert_eq!(
                [aot.width(), aot.height()],
                [dynamic.width(), dynamic.height()]
            );
            assert_same_pixels(aot.rgba(), dynamic.rgba());
        }
        let flat_band_end = (14.0 * f64::from(scale)).floor() as i64 - 1;
        for row in 0..crop.height() {
            for column in 0..crop.width() {
                let actual = crop.pixel(column, row);
                let expected = whole.pixel(x + column, y + row);
                if y + row < flat_band_end {
                    // Identical stops isolate dither from interpolation roundoff.
                    assert_eq!(actual, expected, "dither at ({}, {})", x + column, y + row);
                } else {
                    assert!(
                        premultiplied(actual)
                            .into_iter()
                            .zip(premultiplied(expected))
                            .all(|(actual, expected)| actual.abs_diff(expected) <= 1),
                        "gradient at scale {scale} and ({}, {}): {actual:?} vs {expected:?}",
                        x + column,
                        y + row
                    );
                }
            }
        }
    }
    renderer.set_canvas_device_scale(1.0);
    Ok(())
}

fn exercise_canvas_put_image_data(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasPutImageProbe::new();
    let interpreted = program.create("CanvasPutImageProbe")?;
    {
        let _scope = renderer.canvas_callback_scope(compiled.render_shared());
        compiled.invoke_exercise();
    }
    {
        let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
        interpreted.invoke("exercise", &[])?;
    }
    let drawn = compiled.get_drawn();
    let shadowed = compiled.get_shadowed();
    for (property, aot) in [("drawn", &drawn), ("shadowed", &shadowed)] {
        let HostValue::TextureData2D(data) = interpreted.get(property)? else {
            return Err(format!("missing Canvas pixels: {property}").into());
        };
        assert_eq!([aot.width(), aot.height()], [data.width(), data.height()]);
        assert_same_pixels(aot.rgba(), data.rgba());
    }
    assert_eq!([drawn.width(), drawn.height()], [16, 14]);
    let background = 0x112233ff;
    let red = 0xff0000ff;
    let green = 0x00ff00ff;
    let blue = 0x0000ffff;
    let yellow = 0xffff00ff;
    let clear = 0;
    // These positions were captured from Qt Quick 6.11.3 at 1x.
    for (x, y, expected) in [
        (1, 1, red),
        (2, 1, green),
        (3, 1, blue),
        (4, 1, yellow),
        (3, 2, background),
        (6, 1, blue),
        (7, 1, yellow),
        (8, 1, background),
        (6, 2, blue),
        (7, 2, yellow),
        (8, 2, clear),
        (10, 2, clear),
        (1, 3, blue),
        (2, 3, background),
        (6, 3, red),
        (7, 3, green),
        (1, 4, red),
        (2, 4, background),
        (6, 4, red),
        (9, 4, yellow),
        (11, 4, red),
        (12, 4, green),
        (13, 4, background),
        (0, 5, background),
        (0, 6, background),
        (3, 7, background),
        (6, 7, background),
        (5, 8, background),
        (1, 9, background),
        (6, 9, clear),
        (9, 9, clear),
        (10, 9, background),
        (11, 10, red),
        (13, 11, clear),
        (14, 11, 0xffffffff),
    ] {
        assert_eq!(drawn.pixel(x, y), Color(expected), "pixel ({x}, {y})");
    }
    for (x, y, qt) in [
        (4, 7, 0x098f1aff_u32),
        (5, 7, 0x091198ff),
        (4, 8, 0x871198ff),
    ] {
        let actual = drawn.pixel(x, y).0.to_be_bytes();
        assert!(
            actual
                .into_iter()
                .zip(qt.to_be_bytes())
                .all(|(a, b)| a.abs_diff(b) <= 1),
            "opacity pixel ({x}, {y}): {actual:?}"
        );
    }
    assert_eq!(shadowed.pixel(1, 1), Color(clear));
    assert_eq!(shadowed.pixel(1, 2), Color(red));
    assert_eq!(shadowed.pixel(3, 2), Color(red));
    Ok(())
}

fn exercise_canvas_tiled_bitmaps(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::TextureData2D;

    let pixels = |first: u32, count: u32, vertical: bool| {
        let size = if vertical { [4, count] } else { [count, 4] };
        let bytes = (0..size[1])
            .flat_map(|y| {
                (0..size[0]).flat_map(move |x| {
                    let index = first + if vertical { y } else { x };
                    let line = if vertical { x } else { y };
                    [
                        (index % 5 * 55) as u8,
                        (index % 7 * 36) as u8,
                        (160 - line * 40) as u8,
                        [0, 96, 255, 255][(index % 4) as usize],
                    ]
                })
            })
            .collect::<Vec<_>>();
        TextureData2D::from_rgba8(size[0].into(), size[1].into(), bytes)
    };
    let mut compiled = canvas_effects_ui::CanvasTiledBitmapProbe::new();
    let mut reference = canvas_effects_ui::CanvasTiledBitmapProbe::new();
    let interpreted = program.create("CanvasTiledBitmapProbe")?;
    let wide = pixels(0, 32769, false);
    let tall = pixels(0, 32769, true);
    compiled.set_wide(wide.clone());
    compiled.set_head(wide.clone());
    compiled.set_tall(tall.clone());
    let reduced_pixels = |width: usize, start: usize| {
        let stripe = [255, 160, 72, 255].repeat(3072);
        let mut rgba = vec![0; width * 4 * 4];
        for row in rgba.chunks_exact_mut(width * 4) {
            row[start * 4..(start + 3072) * 4].copy_from_slice(&stripe);
        }
        TextureData2D::from_rgba8(width as i64, 4, rgba)
    };
    let reduced = reduced_pixels(32769, 16384);
    compiled.set_reduced(reduced.clone());
    interpreted.set("reduced", HostValue::TextureData2D(reduced))?;
    reference.set_reduced(reduced_pixels(4096, 512));
    reference.set_reduced_offset(15872);
    for (name, data) in [("wide", wide.clone()), ("head", wide), ("tall", tall)] {
        interpreted.set(name, HostValue::TextureData2D(data))?;
    }
    // The reference covers the same visible texels in one ordinary texture.
    reference.set_wide(pixels(4064, 80, false));
    reference.set_tall(pixels(4064, 80, true));
    reference.set_head(pixels(0, 16, false));
    reference.set_offset(4064);

    let tolerances = [
        (("plain", [16, 8]), 0),
        (("rotated", [18, 18]), 1),
        (("vertical", [10, 18]), 1),
        (("shadowed", [20, 18]), 1),
        (("reduced-shadow", [36, 18]), 1),
    ];
    for blur in [0.0, 4.0] {
        compiled.set_blur(Length(blur));
        reference.set_blur(Length(blur));
        interpreted.set("blur", HostValue::Length(Length(blur)))?;
        // Use fresh command lists when switching shadow mode.
        compiled.invoke_exercise();
        reference.invoke_exercise();
        interpreted.invoke("exercise", &[])?;
        let aot = compiled.render();
        let dynamic = interpreted.try_render()?;
        let small = reference.render();
        for scale in [1.0, 2.0] {
            for ((id, size), tolerance) in tolerances {
                let expected = renderer.snapshot_canvas(&small, id, [0, 0], size, scale)?;
                let actual = renderer.snapshot_canvas(&aot, id, [0, 0], size, scale)?;
                let interpreted =
                    renderer.snapshot_canvas(dynamic.as_ref(), id, [0, 0], size, scale)?;
                assert_same_pixels(&actual.rgba, &interpreted.rgba);
                if id == "reduced-shadow" {
                    let alpha = actual
                        .pixel((22.0 * scale) as u32, (10.0 * scale) as u32)
                        .ok_or("missing shadow pixel")?[3];
                    assert!(alpha > 0, "the large source must cast a visible shadow");
                }
                // GPU stores premultiplied bytes. A one-step difference can
                // expand after unpremultiplying pixels with very low alpha.
                let premultiply = |pixel: &[u8]| {
                    let alpha = u16::from(pixel[3]);
                    [0, 1, 2].map(|i| ((u16::from(pixel[i]) * alpha + 127) / 255) as u8)
                };
                let difference = actual
                    .rgba
                    .chunks_exact(4)
                    .zip(expected.rgba.chunks_exact(4))
                    .enumerate()
                    .find(|(_, (a, b))| {
                        a[3].abs_diff(b[3]) > tolerance
                            || premultiply(a)
                                .into_iter()
                                .zip(premultiply(b))
                                .any(|(a, b)| a.abs_diff(b) > tolerance)
                    });
                assert!(
                    difference.is_none(),
                    "{id} at {scale}x with blur {blur}: {difference:?}"
                );
            }
        }
    }
    compiled.set_blur(Length(26.0));
    interpreted.set("blur", HostValue::Length(Length(26.0)))?;
    compiled.invoke_exercise();
    interpreted.invoke("exercise", &[])?;
    let a =
        renderer.snapshot_canvas(&compiled.render(), "reduced-shadow", [0, 0], [36, 18], 1.0)?;
    let b = renderer.snapshot_canvas(
        interpreted.try_render()?.as_ref(),
        "reduced-shadow",
        [0, 0],
        [36, 18],
        1.0,
    )?;
    assert_same_pixels(&a.rgba, &b.rgba);
    // Qt 6.11.3 samples with a logical bitmap stretched 0.001 along x.
    // The shadow's rising edge crosses an internal output tile here.
    for (y, expected) in [25u8, 26, 26, 26, 26, 26, 26, 26].into_iter().enumerate() {
        let pixel = a
            .pixel(20, y as u32 + 7)
            .ok_or("missing reduced shadow pixel")?;
        assert!(
            pixel[3].abs_diff(expected) <= 2,
            "shadow alpha at row {}: {pixel:?}",
            y + 7
        );
    }
    Ok(())
}

fn exercise_canvas_packed_patterns(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::TextureData2D;
    let make_pixels = |width: u32, height: u32| {
        let bytes = (0..height)
            .flat_map(|y| {
                (0..width).flat_map(move |x| {
                    let x = x % 7;
                    let y = y % 4;
                    [
                        (20 + x * 32) as u8,
                        (30 + y * 65) as u8,
                        (255 - x * 27) as u8,
                        [0, 96, 190, 255][((x + y) % 4) as usize],
                    ]
                })
            })
            .collect::<Vec<_>>();
        TextureData2D::from_rgba8(width.into(), height.into(), bytes)
    };
    let mut compiled = canvas_effects_ui::CanvasPackedPatternProbe::new();
    let mut reference = canvas_effects_ui::CanvasPackedPatternProbe::new();
    let interpreted = program.create("CanvasPackedPatternProbe")?;
    let wide = make_pixels(32767, 4);
    let tall = make_pixels(7, 32768);
    compiled.set_wide(wide.clone());
    compiled.set_tall(tall.clone());
    interpreted.set("wide", HostValue::TextureData2D(wide))?;
    interpreted.set("tall", HostValue::TextureData2D(tall))?;
    let small = make_pixels(7, 4);
    reference.set_wide(small.clone());
    reference.set_tall(small);
    // Use fractional offsets away from exact nearest-neighbor ties.
    // The origins differ from the large image by whole source periods.
    reference.set_wide_seam(Length(-3.125));
    reference.set_tall_seam(Length(-0.125));
    reference.set_atlas_seam(Length(-0.125));

    for linear_sampling in [true, false] {
        compiled.set_linear_sampling(linear_sampling);
        reference.set_linear_sampling(linear_sampling);
        interpreted.set("linear-sampling", HostValue::Bool(linear_sampling))?;
        compiled.invoke_exercise();
        reference.invoke_exercise();
        interpreted.invoke("exercise", &[])?;
        let aot = compiled.render();
        let dynamic = interpreted.try_render()?;
        let small = reference.render();
        for scale in [1.0, 2.0] {
            for (id, size) in [
                ("repeat-x", [18, 8]),
                ("repeat-y", [10, 18]),
                ("clipped", [14, 9]),
                ("decorations", [52, 24]),
            ] {
                let actual = renderer.snapshot_canvas(&aot, id, [0, 0], size, scale)?;
                let dynamic =
                    renderer.snapshot_canvas(dynamic.as_ref(), id, [0, 0], size, scale)?;
                let expected = renderer.snapshot_canvas(&small, id, [0, 0], size, scale)?;
                assert_same_pixels(&actual.rgba, &dynamic.rgba);
                assert!(
                    actual.rgba.chunks_exact(4).any(|px| px[3] > 0),
                    "empty {id}"
                );
                let premultiply = |pixel: &[u8]| {
                    let alpha = u16::from(pixel[3]);
                    [0, 1, 2, 3].map(|i| {
                        if i == 3 {
                            pixel[3]
                        } else {
                            ((u16::from(pixel[i]) * alpha + 127) / 255) as u8
                        }
                    })
                };
                let difference = actual
                    .rgba
                    .chunks_exact(4)
                    .zip(expected.rgba.chunks_exact(4))
                    .enumerate()
                    .find(|(_, (a, b))| {
                        premultiply(a)
                            .into_iter()
                            .zip(premultiply(b))
                            .any(|(a, b)| a.abs_diff(b) > 1)
                    });
                assert!(
                    difference.is_none(),
                    "{id}, linear={linear_sampling}, {scale}x: {difference:?}"
                );
            }
        }
    }
    Ok(())
}

fn exercise_canvas_oversize_pattern(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let limit = renderer.device.limits().max_texture_dimension_2d;
    if u64::from(limit).pow(2) >= 17000 * 16000 {
        return Ok(());
    }
    let make_pixels = |width: usize, height: usize| {
        let mut bytes = vec![0; width * height * 4];
        for y in 0..24 {
            for x in 0..8 {
                let at = (y * width + x) * 4;
                let alpha = if x >= 2 && y != 0 { 128 } else { 255 };
                bytes[at..at + 4].copy_from_slice(&[18, 143, 215, alpha]);
            }
        }
        bytes[(width - 1) * 4..width * 4].copy_from_slice(&[255, 0, 0, 255]);
        bytes[(width * height - 1) * 4..].copy_from_slice(&[255, 0, 0, 255]);
        TextureData2D::from_rgba8(width as i64, height as i64, bytes)
    };
    let large = make_pixels(17000, 16000);
    assert!(large.is_valid());
    let mut compiled = canvas_effects_ui::CanvasOversizePatternProbe::new();
    compiled.set_pixels(large.clone());
    let interpreted = program.create("CanvasOversizePatternProbe")?;
    interpreted.set("pixels", HostValue::TextureData2D(large))?;
    let mut reference = canvas_effects_ui::CanvasOversizePatternProbe::new();
    reference.set_pixels(make_pixels(32, 32));

    for pixelated in [true, false] {
        compiled.set_nearest_sampling(pixelated);
        interpreted.set("nearest-sampling", HostValue::Bool(pixelated))?;
        reference.set_nearest_sampling(pixelated);
        for scale in [1.0, 2.0] {
            let actual =
                renderer.snapshot_canvas(&compiled.render(), "drawing", [0, 0], [24, 24], scale)?;
            let dynamic = renderer.snapshot_canvas(
                interpreted.try_render()?.as_ref(),
                "drawing",
                [0, 0],
                [24, 24],
                scale,
            )?;
            let expected = renderer.snapshot_canvas(
                &reference.render(),
                "drawing",
                [0, 0],
                [24, 24],
                scale,
            )?;
            assert_same_pixels(&actual.rgba, &dynamic.rgba);
            let difference = actual
                .rgba
                .iter()
                .zip(&expected.rgba)
                .enumerate()
                .find(|(_, (a, b))| a.abs_diff(**b) > 1);
            assert!(
                difference.is_none(),
                "pattern fallback at {scale}x, nearest={pixelated}: {difference:?}"
            );
            if scale == 1.0 {
                assert_eq!(actual.pixel(0, 0), Some([18, 143, 215, 255]));
                assert_eq!(actual.pixel(0, 5), Some([255, 0, 0, 255]));
            }
        }
    }
    Ok(())
}

fn exercise_canvas_minified_pattern(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let limit = renderer.device.limits().max_texture_dimension_2d;
    if u64::from(limit).pow(2) >= 17000 * 16000 {
        return Ok(());
    }
    let make = |width: usize, height: usize| {
        let row = [255u8, 0, 0, 255, 0, 0, 255, 128].repeat(width / 2);
        TextureData2D::from_rgba8(width as i64, height as i64, row.repeat(height))
    };
    let large = make(17000, 16000);
    let small = make(32, 32);
    let mut compiled = canvas_effects_ui::CanvasMinifiedPatternProbe::new();
    compiled.set_pixels(large.clone());
    let mut reference = canvas_effects_ui::CanvasMinifiedPatternProbe::new();
    reference.set_pixels(small);
    let interpreted = program.create("CanvasMinifiedPatternProbe")?;
    interpreted.set("pixels", HostValue::TextureData2D(large))?;
    for mode in 0..5 {
        compiled.set_mode(mode);
        interpreted.set("mode", HostValue::Int(mode))?;
        reference.set_mode(mode);
        for nearest in [true, false] {
            compiled.set_nearest_sampling(nearest);
            interpreted.set("nearest-sampling", HostValue::Bool(nearest))?;
            reference.set_nearest_sampling(nearest);
            let actual =
                renderer.snapshot_canvas(&compiled.render(), "drawing", [0, 0], [24, 16], 1.0)?;
            let dynamic = renderer.snapshot_canvas(
                interpreted.try_render()?.as_ref(),
                "drawing",
                [0, 0],
                [24, 16],
                1.0,
            )?;
            let expected =
                renderer.snapshot_canvas(&reference.render(), "drawing", [0, 0], [24, 16], 1.0)?;
            assert_same_pixels(&actual.rgba, &dynamic.rgba);
            assert!(
                actual.rgba.chunks_exact(4).any(|rgba| rgba[3] != 0),
                "mode {mode} painted nothing"
            );
            let premultiply = |pixel: &[u8]| {
                [0, 1, 2, 3].map(|channel| {
                    if channel == 3 {
                        pixel[3]
                    } else {
                        ((u16::from(pixel[channel]) * u16::from(pixel[3]) + 127) / 255) as u8
                    }
                })
            };
            let difference = actual
                .rgba
                .chunks_exact(4)
                .zip(expected.rgba.chunks_exact(4))
                .enumerate()
                .find(|(_, (a, b))| {
                    premultiply(a)
                        .into_iter()
                        .zip(premultiply(b))
                        .any(|(a, b)| a.abs_diff(b) > 2)
                });
            assert!(
                difference.is_none(),
                "pattern mode {mode}, nearest={nearest}: {difference:?}"
            );
        }
    }
    Ok(())
}

fn exercise_output_sizing(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = CanvasOutputSizing::new();
    let interpreted = program.create("CanvasOutputSizing")?;
    let directory = tempfile::tempdir()?;
    let aot_path = directory.path().join("aot.png");
    let interpreted_path = directory.path().join("interpreted.png");
    compiled.invoke_capture(aot_path.to_string_lossy().into_owned());
    interpreted.invoke(
        "capture",
        &[HostValue::String(
            interpreted_path.to_string_lossy().into_owned(),
        )],
    )?;
    let mut wait_for_output = |compiled: &CanvasOutputSizing, invalid: bool| {
        wait_for_file(|| {
            for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
                let frame = draw_canvas_at_scale(renderer, scene, 2.0)?;
                renderer.finish_canvas_frame(scene, &frame.layout);
            }
            if invalid {
                Ok(!compiled.get_failure().is_empty()
                    && interpreted.get("failure")? != HostValue::String(String::new()))
            } else {
                assert_eq!(compiled.get_failure(), "");
                assert_eq!(
                    interpreted.get("failure")?,
                    HostValue::String(String::new())
                );
                Ok(!compiled.get_url().is_empty()
                    && interpreted.get("url")? != HostValue::String(String::new()))
            }
        })
    };
    wait_for_output(&compiled, false)?;
    assert!(compiled.get_saved());
    assert_eq!(interpreted.get("saved")?, HostValue::Bool(true));
    for path in [aot_path, interpreted_path] {
        let png = xrack_assets::decode_png(&std::fs::read(path)?)?;
        assert_eq!(png.size, [12, 8]);
        assert_eq!(&png.rgba[0..4], &[255, 0, 0, 255]);
        assert_eq!(&png.rgba[44..48], &[0, 255, 0, 255]);
    }
    assert_eq!(
        interpreted.get("url")?,
        HostValue::String(compiled.get_url())
    );
    let url = compiled.get_url();
    let payload = url
        .strip_prefix("data:image/png;base64,")
        .ok_or("missing output PNG")?;
    let png =
        xrack_assets::decode_png(&base64::engine::general_purpose::STANDARD.decode(payload)?)?;
    assert_eq!(png.size, [8, 8]);

    compiled.invoke_invalid_size();
    interpreted.invoke("invalid-size", &[])?;
    wait_for_output(&compiled, true)?;
    assert_eq!(compiled.get_failure(), "invalid Canvas output size");
    assert_eq!(
        interpreted.get("failure")?,
        HostValue::String(compiled.get_failure())
    );
    Ok(())
}

fn exercise_wide_exports(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasWideExportProbe::new();
    let interpreted = program.create("CanvasWideExportProbe")?;
    let dir = tempfile::tempdir()?;
    let paths = ["aot-sync", "ir-sync", "aot-scaled", "ir-scaled"].map(|name| {
        dir.path()
            .join(format!("{name}.png"))
            .to_string_lossy()
            .into_owned()
    });
    let [sync, ir_sync, scaled, ir_scaled] = paths;
    renderer.set_canvas_device_scale(1.0);
    {
        let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(compiled.render()));
        compiled.invoke_save_wide(sync.clone());
    }
    {
        let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
        interpreted.invoke("save-wide", &[HostValue::String(ir_sync.clone())])?;
    }
    assert!(compiled.get_saved());
    assert_eq!(interpreted.get("saved")?, HostValue::Bool(true));

    compiled.invoke_queue(scaled.clone());
    interpreted.invoke("queue", &[HostValue::String(ir_scaled.clone())])?;
    let mut tick = |scene: &Node| {
        let frame = draw_canvas_at_scale(renderer, scene, 1.0)?;
        let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(scene.clone()));
        renderer.finish_canvas_frame(scene, &frame.layout);
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    wait_for_file(|| {
        tick(&compiled.render())?;
        tick(interpreted.try_render()?.as_ref())?;
        assert_eq!(compiled.get_failure(), "");
        assert_eq!(
            interpreted.get("failure")?,
            HostValue::String(String::new())
        );
        Ok(compiled.get_async_saved()
            && !compiled.get_sized_url().is_empty()
            && !compiled.get_tall_url().is_empty()
            && interpreted.get("tall-url")? != HostValue::String(String::new()))
    })?;
    assert_eq!(interpreted.get("async-saved")?, HostValue::Bool(true));
    assert_eq!(std::fs::read(&sync)?, std::fs::read(ir_sync)?);
    assert_eq!(std::fs::read(&scaled)?, std::fs::read(ir_scaled)?);

    let sized = compiled.get_sized_url();
    let tall = compiled.get_tall_url();
    assert_eq!(
        interpreted.get("sized-url")?,
        HostValue::String(sized.clone())
    );
    assert_eq!(
        interpreted.get("tall-url")?,
        HostValue::String(tall.clone())
    );
    let mut decode = |source: String, size: [i64; 2]| {
        // One renderer belongs to one window while its image subscriptions are active.
        compiled.invoke_decode(source.clone());
        wait_for_file(|| {
            tick(&compiled.render())?;
            assert_eq!(compiled.get_failure(), "");
            Ok(compiled.get_decoded().is_valid())
        })
        .map_err(|error| format!("decoding a {} × {} AOT export: {error}", size[0], size[1]))?;
        interpreted.invoke("decode", &[HostValue::String(source)])?;
        wait_for_file(|| {
            tick(interpreted.try_render()?.as_ref())?;
            assert_eq!(interpreted.get("failure")?, HostValue::String(String::new()));
            Ok(matches!(interpreted.get("decoded")?, HostValue::TextureData2D(data) if data.is_valid()))
        })
        .map_err(|error| format!("decoding a {} × {} interpreted export: {error}", size[0], size[1]))?;
        let data = compiled.get_decoded();
        let HostValue::TextureData2D(dynamic) = interpreted.get("decoded")? else {
            return Err("missing interpreted Canvas export".into());
        };
        assert_eq!([data.width(), data.height()], size);
        assert_eq!([dynamic.width(), dynamic.height()], size);
        assert_same_pixels(data.rgba(), dynamic.rgba());
        Ok::<_, Box<dyn std::error::Error>>(data)
    };
    let sync = decode(sync, [20000, 8])?;
    assert_eq!(sync.pixel(0, 0), Color(0xff0000ff));
    assert_eq!(sync.pixel(15, 0), Color(0x00ff00ff));
    assert_eq!(sync.pixel(64, 0), Color(0));
    assert_eq!(sync.pixel(19999, 7), Color(0));

    let scaled = decode(scaled, [25000, 10])?;
    assert_eq!(scaled.pixel(0, 2), Color(0));
    assert_eq!(scaled.pixel(3, 2), Color(0xff0000ff));
    for x in [4095, 4096, 4097] {
        assert_eq!(scaled.pixel(x, 2), Color(0x0000ff80), "scaled seam at {x}");
    }
    assert_eq!(scaled.pixel(24996, 2), Color(0xffff00ff));

    let sized = decode(sized, [20000, 6])?;
    for x in [4095, 4096, 7499] {
        assert_eq!(sized.pixel(x, 2), Color(0xff0000ff), "exact crop at {x}");
    }
    assert_eq!(sized.pixel(7500, 2), Color(0x00ff00ff));
    assert_eq!(sized.pixel(19999, 2), Color(0x00ff00ff));
    let tall = decode(tall, [8, 20000])?;
    for y in [4095, 4096, 8192, 19999] {
        assert_eq!(tall.pixel(1, y), Color(0xff0000ff), "tall seam at {y}");
        assert_eq!(tall.pixel(6, y), Color(0x00ff00ff), "tall seam at {y}");
    }
    Ok(())
}

fn exercise_crop_and_state(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = CanvasCropAndState::new();
    let interpreted = program.create("CanvasCropAndState")?;
    compiled.invoke_add_opacity_test();
    interpreted.invoke("add-opacity-test", &[])?;
    let aot = draw_canvas_at_scale(renderer, &compiled.render(), 1.0)?;
    let interpreted = draw_canvas_at_scale(renderer, interpreted.try_render()?.as_ref(), 1.0)?;
    assert_same_pixels(&aot.rgba, &interpreted.rgba);
    assert_eq!(aot.pixel(3, 4), Some([255; 4]));
    assert_eq!(aot.pixel(11, 4), Some([255, 0, 0, 255]));
    assert_eq!(aot.pixel(17, 4), Some([255, 0, 0, 255]));
    assert_eq!(aot.pixel(25, 4), Some([0, 0, 255, 255]));
    assert_eq!(aot.pixel(5, 13), Some([191, 191, 191, 255]));
    assert!((18..30).any(|y| (0..16).any(|x| aot.pixel(x, y) != Some([255; 4]))));
    for y in 18..30 {
        for x in 0..16 {
            assert_eq!(aot.pixel(x, y), aot.pixel(x + 16, y));
        }
    }
    Ok(())
}

fn exercise_canvas_compaction(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = CanvasCompaction::new();
    let interpreted = program.create("CanvasCompaction")?;
    compiled.invoke_prepare();
    interpreted.invoke("prepare", &[])?;
    compiled.invoke_compact();
    interpreted.invoke("compact", &[])?;
    compiled.invoke_continue_drawing();
    interpreted.invoke("continue-drawing", &[])?;
    assert_eq!(compiled.get_count(), 4);
    let before = draw_canvas_at_scale(renderer, &compiled.render(), 1.0)?;
    let mut wait_for_both = |compiled: &CanvasCompaction, completed, verify: &dyn Fn(&Snapshot)| {
        wait_for_file(|| {
            for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
                let frame = draw_canvas_at_scale(renderer, scene, 1.0)?;
                verify(&frame);
                renderer.finish_canvas_frame(scene, &frame.layout);
            }
            Ok(compiled.get_completed() == completed
                && interpreted.get("completed")? == HostValue::Int(completed))
        })
    };
    wait_for_both(&compiled, 1, &|frame| {
        assert_same_pixels(&frame.rgba, &before.rgba)
    })?;
    assert_eq!(compiled.get_failure(), "");
    assert_eq!(
        interpreted.get("failure")?,
        HostValue::String(String::new())
    );
    assert_eq!(compiled.get_count(), 2);
    assert_eq!(interpreted.get("count")?, HostValue::Int(2));

    compiled.invoke_compact();
    interpreted.invoke("compact", &[])?;
    compiled.invoke_replace_drawing();
    interpreted.invoke("replace-drawing", &[])?;
    wait_for_both(&compiled, 2, &|frame| {
        assert_eq!(frame.pixel(3, 3), Some([0, 0, 255, 255]));
        assert_eq!(frame.pixel(12, 3), Some([0, 0, 255, 255]));
    })?;
    assert_eq!(
        compiled.get_failure(),
        "Canvas changed before compaction completed"
    );
    assert_eq!(compiled.get_count(), 1);
    assert_eq!(
        interpreted.get("failure")?,
        HostValue::String(compiled.get_failure())
    );
    assert_eq!(interpreted.get("count")?, HostValue::Int(1));

    compiled.invoke_clear_drawing();
    interpreted.invoke("clear-drawing", &[])?;
    compiled.invoke_compact();
    interpreted.invoke("compact", &[])?;
    assert_eq!(compiled.get_completed(), 2);
    assert_eq!(interpreted.get("completed")?, HostValue::Int(2));
    wait_for_both(&compiled, 3, &|frame| {
        assert_eq!(frame.pixel(3, 3), Some([255; 4]));
    })?;
    assert_eq!(compiled.get_failure(), "");
    assert_eq!(compiled.get_count(), 0);
    assert_eq!(
        interpreted.get("failure")?,
        HostValue::String(String::new())
    );
    assert_eq!(interpreted.get("count")?, HostValue::Int(0));
    Ok(())
}

fn exercise_canvas_paths(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = CanvasPathGallery::new();
    let interpreted = program.create("CanvasPathGallery")?;
    compiled.invoke_request_outline();
    interpreted.invoke("request-outline", &[])?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let frame = draw_canvas_at_scale(renderer, scene, 1.0)?;
        assert_eq!(frame.pixel(8, 8), Some([255, 0, 0, 255]));
        assert_eq!(frame.pixel(2, 2), Some([255; 4]));
        assert_eq!(frame.pixel(34, 6), Some([0, 170, 0, 255]));
        assert_eq!(frame.pixel(35, 4), Some([255; 4]));
        assert_eq!(frame.pixel(50, 10), Some([0, 0, 255, 255]));
        assert_eq!(frame.pixel(41, 20), Some([255, 128, 0, 255]));
        assert_eq!(frame.pixel(48, 22), Some([255; 4]));
        assert_eq!(frame.pixel(32, 35), Some([51, 51, 51, 255]));
        assert!(renderer.finish_canvas_frame(scene, &frame.layout));
    }
    assert_eq!(compiled.get_outline_error(), "");
    assert!(compiled.get_outline().contains('C') || compiled.get_outline().contains('Q'));
    assert_eq!(
        interpreted.get("outline")?,
        HostValue::String(compiled.get_outline())
    );
    let aot = draw_canvas_at_scale(renderer, &compiled.render(), 1.0)?;
    let interpreter = draw_canvas_at_scale(renderer, interpreted.try_render()?.as_ref(), 1.0)?;
    let difference = aot
        .rgba
        .iter()
        .zip(&interpreter.rgba)
        .enumerate()
        .find(|(_, (a, b))| a.abs_diff(**b) > 1);
    assert!(
        difference.is_none(),
        "glyph path pixel mismatch: {difference:?}"
    );
    // An outlined O has an interior hole between both sides of the contour.
    assert!((23..43).any(|y| {
        let ink: Vec<_> = (8..24)
            .filter(|&x| aot.pixel(x, y).is_some_and(|pixel| pixel[1] < 240))
            .collect();
        ink.first().zip(ink.last()).is_some_and(|(&first, &last)| {
            (first + 1..last).any(|x| aot.pixel(x, y) == Some([255; 4]))
        })
    }));
    Ok(())
}

fn exercise_canvas_context_images(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasContextImages::new();
    let interpreted = program.create("CanvasContextImages")?;
    compiled.invoke_draw_samples();
    interpreted.invoke("draw-samples", &[])?;
    let aot = draw_canvas_at_scale(renderer, &compiled.render(), 1.0)?;
    let dynamic = draw_canvas_at_scale(renderer, interpreted.try_render()?.as_ref(), 1.0)?;
    assert_same_pixels(&aot.rgba, &dynamic.rgba);
    // Qt Quick 6.11.3 reference pixels for native size, cropping, nearest
    // sampling, clip and translation, and the mask of a transparent image.
    for (x, y, expected) in [
        (2, 2, [252, 136, 109, 255]),
        (9, 2, [57, 214, 188, 255]),
        (10, 2, [255; 4]),
        (12, 2, [255; 4]),
        (22, 2, [255, 0, 0, 255]),
        (23, 2, [255; 4]),
        (26, 2, [0, 0, 255, 255]),
        (27, 2, [255; 4]),
        (19, 19, [255, 0, 0, 255]),
        (20, 19, [0, 0, 255, 255]),
        (34, 3, [81, 108, 254, 255]),
        (38, 3, [57, 214, 188, 255]),
        (42, 2, [255, 0, 0, 255]),
        (19, 31, [255, 0, 0, 255]),
    ] {
        assert_eq!(aot.pixel(x, y), Some(expected), "({x}, {y})");
    }
    let filtered = aot.pixel(19, 25).ok_or("missing smooth image pixel")?;
    assert!(filtered[0] < 255 && filtered[2] > 0, "{filtered:?}");
    let translucent = aot.pixel(46, 2).ok_or("missing translucent image pixel")?;
    for (actual, qt) in translucent.into_iter().zip([255, 129, 129, 255]) {
        assert!(actual.abs_diff(qt) <= 2, "{translucent:?}");
    }
    Ok(())
}

fn exercise_canvas_image_sources(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = CanvasImageSources::new();
    let interpreted = program.create("CanvasImageSources")?;
    let cold = renderer.snapshot_canvas(&compiled.render(), "destination", [0, 0], [16, 8], 1.0)?;
    assert_eq!(cold.pixel(3, 3), Some([255, 0, 0, 255]));
    let start = renderer.canvas_tile_stats();
    compiled.invoke_capture();
    interpreted.invoke("capture", &[])?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let frame = draw_canvas_at_scale(renderer, scene, 1.0)?;
        assert_eq!(frame.pixel(28, 7), Some([255, 0, 0, 255]));
        assert_eq!(frame.pixel(28, 18), Some([255; 4]));
        assert!(renderer.finish_canvas_frame(scene, &frame.layout));
    }
    wait_for_file(|| {
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let frame = draw_canvas_at_scale(renderer, scene, 1.0)?;
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
        Ok(compiled.get_bitmap().is_valid()
            && matches!(interpreted.get("bitmap")?, HostValue::TextureData2D(data) if data.is_valid()))
    })?;
    assert_eq!(compiled.get_capture_error(), "");
    let warm = wait_for_canvas(renderer, &compiled.render(), start.background + 1, 1.0)?;
    let warm_interpreted = wait_for_canvas(
        renderer,
        interpreted.try_render()?.as_ref(),
        start.background + 1,
        1.0,
    )?;
    assert_same_pixels(&warm.rgba, &warm_interpreted.rgba);
    assert_eq!(warm.pixel(27, 36), Some([255, 128, 0, 255]));
    let warmed = renderer.canvas_tile_stats();
    compiled.set_alternate(true);
    interpreted.set("alternate", HostValue::Bool(true))?;
    let aot = draw_canvas_at_scale(renderer, &compiled.render(), 1.0)?;
    let interpreter = draw_canvas_at_scale(renderer, interpreted.try_render()?.as_ref(), 1.0)?;
    assert_same_pixels(&aot.rgba, &interpreter.rgba);
    assert_eq!(aot.pixel(28, 7), Some([0, 255, 0, 255]));
    assert_eq!(aot.pixel(38, 7), Some([0, 255, 0, 255]));
    assert_eq!(aot.pixel(25, 18), Some([255; 4]));
    assert_eq!(aot.pixel(28, 18), Some([255, 0, 0, 255]));
    assert_eq!(aot.pixel(27, 36), Some([255, 128, 0, 255]));
    let updated = renderer.canvas_tile_stats();
    assert_eq!(updated.background, warmed.background);
    assert!(updated.reused > warmed.reused);
    assert!(updated.rasterized > warmed.rasterized);

    compiled.invoke_capture_destination();
    interpreted.invoke("capture-destination", &[])?;
    wait_for_file(|| {
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let frame = draw_canvas_at_scale(renderer, scene, 1.0)?;
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
        Ok(compiled.get_destination_bitmap().is_valid()
            && matches!(interpreted.get("destination-bitmap")?, HostValue::TextureData2D(data) if data.is_valid()))
    })?;
    assert_eq!(
        compiled.get_destination_bitmap().pixel(4, 4),
        Color(0x00ff00ff)
    );
    assert!(
        matches!(interpreted.get("destination-bitmap")?, HostValue::TextureData2D(data)
        if data.pixel(4, 4) == Color(0x00ff00ff))
    );

    let directory = tempfile::tempdir()?;
    let file = directory.path().join("canvas-2x.png");
    compiled.invoke_save_destination(file.to_string_lossy().into_owned(), 2.0);
    interpreted.invoke("export-destination", &[HostValue::Float(3.0)])?;
    wait_for_file(|| {
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let frame = draw_canvas_at_scale(renderer, scene, 1.0)?;
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
        assert_eq!(compiled.get_destination_error(), "");
        assert_eq!(
            interpreted.get("destination-error")?,
            HostValue::String(String::new())
        );
        Ok(compiled.get_destination_saved()
            && interpreted.get("destination-url")? != HostValue::String(String::new()))
    })?;
    assert!(
        compiled.get_destination_saved(),
        "{}",
        compiled.get_destination_error()
    );
    let saved = xrack_assets::decode_png(&std::fs::read(file)?)?;
    assert_eq!(saved.size, [32, 16]);
    assert!(
        saved
            .rgba
            .chunks_exact(4)
            .all(|pixel| pixel == [0, 255, 0, 255])
    );
    let HostValue::String(url) = interpreted.get("destination-url")? else {
        return Err("expected Canvas data URL".into());
    };
    let payload = url
        .strip_prefix("data:image/png;base64,")
        .ok_or("missing PNG data")?;
    let exported =
        xrack_assets::decode_png(&base64::engine::general_purpose::STANDARD.decode(payload)?)?;
    assert_eq!(exported.size, [48, 24]);
    assert!(
        exported
            .rgba
            .chunks_exact(4)
            .all(|pixel| pixel == [0, 255, 0, 255])
    );
    Ok(())
}

fn exercise_canvas_patterns(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let compiled = CanvasPatternPrecision::new();
    let interpreted = program.create("CanvasPatternPrecision")?;
    let aot = draw_canvas_at_scale(renderer, &compiled.render(), 1.0)?;
    let interpreted = draw_canvas_at_scale(renderer, interpreted.try_render()?.as_ref(), 1.0)?;
    assert_same_pixels(&aot.rgba, &interpreted.rgba);
    assert_eq!(aot.pixel(1, 7), Some([0, 0, 0, 255]));
    let edge = aot.pixel(2, 7).ok_or("missing fractional dash")?;
    assert!(edge[0] > 0 && edge[0] < 255, "{edge:?}");
    assert_eq!(aot.pixel(3, 7), Some([255; 4]));
    assert_eq!(aot.pixel(5, 7), Some([0, 0, 0, 255]));
    assert_eq!(aot.pixel(1, 18), Some([255, 0, 0, 255]));
    assert_eq!(aot.pixel(2, 18), Some([0, 0, 255, 255]));
    assert_eq!(aot.pixel(3, 18), aot.pixel(1, 18));
    assert_eq!(aot.pixel(2, 27), Some([0, 128, 0, 255]));
    assert_eq!(aot.pixel(5, 29), Some([0, 128, 0, 255]));
    assert_eq!(aot.pixel(2, 29), Some([255; 4]));
    assert_eq!(aot.pixel(10, 35), aot.pixel(2, 27));
    Ok(())
}

fn exercise_cooperative_canvas(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = CanvasEffects::new();
    let interpreted = program.create("CanvasEffects")?;
    let reference = draw_canvas_at_scale(renderer, &CanvasEffects::new().render(), 1.0)?;
    compiled.set_cooperative(true);
    interpreted.set("cooperative", HostValue::Bool(true))?;
    assert!(renderer.prepare_canvas_frame(&compiled.render()));
    assert!(renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref()));
    let before = renderer.canvas_tile_stats();
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let cooperative = draw_canvas_at_scale(renderer, scene, 1.0)?;
        assert_same_pixels(&cooperative.rgba, &reference.rgba);
        assert!(!renderer.needs_redraw());
        let reused = renderer.canvas_tile_stats().reused;
        let second = draw_canvas_at_scale(renderer, scene, 1.0)?;
        assert_same_pixels(&second.rgba, &reference.rgba);
        assert!(renderer.canvas_tile_stats().reused > reused);
    }
    let after = renderer.canvas_tile_stats();
    assert_eq!(after.background, before.background);
    assert_eq!(after.rasterized, before.rasterized + 2);
    Ok(())
}

fn exercise_canvas_effective_strategy(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let draw = |renderer: &mut Renderer, scene: &Node| {
        let frame = renderer.snapshot(scene, 64, 48, 1.0, &Interaction::default())?;
        renderer.finish_canvas_frame(scene, &frame.layout);
        Ok::<_, String>(())
    };
    for (selected, tiled, after_read) in [
        (0, false, -1),
        (2, false, -1),
        (2, true, -1),
        (1, false, 2),
        (1, true, -1),
    ] {
        let mut compiled = canvas_effects_ui::CanvasStrategyProbe::new();
        let interpreted = program.create("CanvasStrategyProbe")?;
        compiled.set_tiled(tiled);
        compiled.set_choose_on_ready(selected);
        compiled.set_after_read(after_read);
        interpreted.set("tiled", HostValue::Bool(tiled))?;
        interpreted.set("choose-on-ready", HostValue::Int(selected))?;
        interpreted.set("after-read", HostValue::Int(after_read))?;
        assert_eq!(compiled.get_selected(), 0);
        assert_eq!(interpreted.get("selected")?, HostValue::Int(0));
        assert!(renderer.prepare_canvas_frame(&compiled.render()));
        assert!(renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref()));
        assert_eq!(compiled.get_read_at_ready(), after_read >= 0);
        assert_eq!(
            interpreted.get("read-at-ready")?,
            HostValue::Bool(after_read >= 0)
        );
        assert_eq!(
            compiled.get_requested(),
            if after_read >= 0 {
                after_read
            } else {
                selected
            }
        );

        let changed_request = (selected + 1) % 3;
        compiled.set_requested(changed_request);
        interpreted.set("requested", HostValue::Int(changed_request))?;
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            draw(renderer, scene)?;
            draw(renderer, scene)?;
        }
        let changes = i64::from(selected != 0);
        assert_eq!(compiled.get_selected(), selected);
        assert_eq!(compiled.get_actual(), selected);
        assert_eq!(compiled.get_last_change(), selected);
        assert_eq!(compiled.get_changes(), changes);
        for (name, value) in [
            ("selected", selected),
            ("actual", selected),
            ("last-change", selected),
            ("changes", changes),
        ] {
            assert_eq!(interpreted.get(name)?, HostValue::Int(value), "{name}");
        }
        if selected == 1 && tiled {
            compiled.set_use_texture(true);
            interpreted.set("use-texture", HostValue::Bool(true))?;
            for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
                draw(renderer, scene)?;
                draw(renderer, scene)?;
            }
            assert_eq!(compiled.get_selected(), 1);
            assert_eq!(compiled.get_actual(), 0);
            assert_eq!(compiled.get_last_change(), 0);
            assert_eq!(compiled.get_changes(), 2);
            assert_eq!(interpreted.get("selected")?, HostValue::Int(1));
            assert_eq!(interpreted.get("actual")?, HostValue::Int(0));
            assert_eq!(interpreted.get("last-change")?, HostValue::Int(0));
            assert_eq!(interpreted.get("changes")?, HostValue::Int(2));
        }
    }
    Ok(())
}

fn exercise_canvas_deferred_context(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let input = Interaction::default();
    let red = Color(0xff0000ff);
    let tick = |renderer: &mut Renderer, scene: &Node| {
        let layout = renderer.layout(scene, Size::new(32.0, 16.0));
        let effects = WindowEffects::collect(scene, &layout);
        let now = std::time::Instant::now();
        let mut timers = TimerQueue::default();
        timers.sync(now, effects.timers());
        let paints = timers.frame_deliveries(now);
        assert_eq!(paints.len(), 1);
        for paint in paints {
            assert!(paint.fire());
        }
    };
    for first_use in [
        "explicit-activation",
        "draw-first",
        "read-first",
        "queue-first",
        "draw-on-repaint",
    ] {
        let mut compiled = canvas_effects_ui::CanvasDeferredContextProbe::new();
        let interpreted = program.create("CanvasDeferredContextProbe")?;
        renderer.prepare_canvas_frame(&compiled.render());
        renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref());
        assert!(compiled.get_ready());
        assert_eq!(interpreted.get("ready")?, HostValue::Bool(true));
        assert!(!compiled.get_active());
        assert_eq!(interpreted.get("active")?, HostValue::Bool(false));

        compiled.invoke_repaint();
        interpreted.invoke("repaint", &[])?;
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            tick(renderer, scene);
        }
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let frame = renderer.snapshot(scene, 32, 16, 1.0, &input)?;
            assert_eq!(frame.pixel(2, 2), Some([255; 4]));
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
        assert_eq!(compiled.get_paints(), 1);
        assert_eq!(interpreted.get("paints")?, HostValue::Int(1));
        assert_eq!(compiled.get_completions(), 0);
        assert_eq!(interpreted.get("completions")?, HostValue::Int(0));
        assert!(!compiled.get_active());
        assert_eq!(interpreted.get("active")?, HostValue::Bool(false));

        compiled.set_requested(2);
        interpreted.set("requested", HostValue::Int(2))?;
        let expected = match first_use {
            "explicit-activation" => {
                compiled.invoke_explicit_activation();
                [255, 0, 0, 255]
            }
            "draw-first" => {
                compiled.invoke_draw_first();
                [0, 255, 0, 255]
            }
            "read-first" => {
                let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(compiled.render()));
                compiled.invoke_read_first();
                assert_eq!(compiled.get_sampled(), red);
                [255, 0, 0, 255]
            }
            "queue-first" => {
                compiled.invoke_queue_first();
                [255, 0, 0, 255]
            }
            "draw-on-repaint" => {
                compiled.invoke_draw_on_repaint();
                [0, 255, 0, 255]
            }
            _ => unreachable!(),
        };
        {
            let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
            interpreted.invoke(first_use, &[])?;
        }
        if first_use == "draw-on-repaint" {
            for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
                tick(renderer, scene);
            }
        }
        if first_use == "read-first" {
            assert_eq!(interpreted.get("sampled")?, HostValue::Color(red));
        }
        compiled.set_requested(1);
        interpreted.set("requested", HostValue::Int(1))?;
        assert!(compiled.get_active(), "{first_use}");
        assert_eq!(
            interpreted.get("active")?,
            HostValue::Bool(true),
            "{first_use}"
        );
        assert_eq!(compiled.get_selected(), 2);
        assert_eq!(interpreted.get("selected")?, HostValue::Int(2));

        for _ in 0..16 {
            for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
                let frame = renderer.snapshot(scene, 32, 16, 1.0, &input)?;
                assert_eq!(frame.pixel(2, 2), Some(expected), "{first_use}");
                renderer.finish_canvas_frame(scene, &frame.layout);
            }
            if first_use != "queue-first"
                || (compiled.get_reads() == 1 && interpreted.get("reads")? == HostValue::Int(1))
            {
                break;
            }
        }
        assert_eq!(compiled.get_effective(), 2);
        assert_eq!(interpreted.get("effective")?, HostValue::Int(2));
        assert_eq!(compiled.get_completions(), 1);
        assert_eq!(interpreted.get("completions")?, HostValue::Int(1));
        if first_use == "queue-first" {
            assert_eq!(compiled.get_reads(), 1);
            assert_eq!(interpreted.get("reads")?, HostValue::Int(1));
            assert_eq!(compiled.get_sampled(), red);
            assert_eq!(interpreted.get("sampled")?, HostValue::Color(red));
        }
    }
    Ok(())
}

fn exercise_canvas_signed_ellipses(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasSignedEllipseProbe::new();
    let interpreted = program.create("CanvasSignedEllipseProbe")?;
    compiled.invoke_exercise();
    interpreted.invoke("exercise", &[])?;
    assert!(compiled.get_hit_horizontal());
    assert!(compiled.get_hit_both());
    assert!(compiled.get_opposite_winding_cancelled());
    for name in ["hit-horizontal", "hit-both", "opposite-winding-cancelled"] {
        assert_eq!(interpreted.get(name)?, HostValue::Bool(true), "{name}");
    }
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let frame = renderer.snapshot(scene, 40, 32, 1.0, &Interaction::default())?;
        for (x, y, expected) in [
            (10, 10, [255, 0, 0, 255]),
            (26, 10, [255, 0, 0, 255]),
            (24, 20, [0, 0, 255, 255]),
            (6, 4, [255; 4]),
            (34, 7, [0, 255, 0, 255]),
            (7, 25, [0, 255, 0, 255]),
        ] {
            assert_eq!(
                frame.pixel(x, y),
                Some(expected),
                "ellipse pixel ({x}, {y})"
            );
        }
    }
    Ok(())
}

fn exercise_canvas_pixmap_exports(
    renderer: &mut Renderer,
    program: &Program,
    directory: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasPixmapExport::new();
    let interpreted = program.create("CanvasPixmapExport")?;
    let check = |ppm: &std::path::Path,
                 xpm: &std::path::Path,
                 urls: [String; 2]|
     -> Result<(), Box<dyn std::error::Error>> {
        let ppm_data = base64::engine::general_purpose::STANDARD.decode(
            urls[0]
                .strip_prefix("data:image/x-portable-pixmap;base64,")
                .ok_or("wrong PPM MIME type")?,
        )?;
        let xpm_data = base64::engine::general_purpose::STANDARD.decode(
            urls[1]
                .strip_prefix("data:image/xpm;base64,")
                .ok_or("wrong XPM MIME type")?,
        )?;
        let pixel_start = ppm_data.len().checked_sub(9).ok_or("truncated PPM image")?;
        let (header, pixels) = ppm_data.split_at(pixel_start);
        assert_eq!(
            std::str::from_utf8(header)?
                .split_ascii_whitespace()
                .collect::<Vec<_>>(),
            ["P6", "3", "1", "255"],
        );
        assert_eq!(pixels, b"\xff\0\0\0\0\xff\0\0\0");
        let xpm_text = std::str::from_utf8(&xpm_data)?;
        assert!(xpm_text.starts_with("/* XPM */"));
        assert_eq!(
            xpm_text.split('"').skip(1).step_by(2).collect::<Vec<_>>(),
            ["3 1 3 1", "a c #800000", "b c #0000ff", "c c None", "abc"],
        );
        assert_eq!(std::fs::read(ppm)?, ppm_data);
        assert_eq!(std::fs::read(xpm)?, xpm_data);
        Ok(())
    };
    let ppm = directory.join("aot.PPM");
    let xpm = directory.join("aot.XPM");
    compiled.invoke_export_pixmaps(
        ppm.to_string_lossy().into_owned(),
        xpm.to_string_lossy().into_owned(),
    );
    wait_for_file(|| {
        let scene = compiled.render();
        let frame = draw_canvas_at_scale(renderer, &scene, 1.0)?;
        renderer.finish_canvas_frame(&scene, &frame.layout);
        assert_eq!(compiled.get_error(), "");
        Ok(compiled.get_saved() == 2 && !compiled.get_xpm_url().is_empty())
    })?;
    check(&ppm, &xpm, [compiled.get_ppm_url(), compiled.get_xpm_url()])?;

    let ppm = directory.join("interpreter.ppm");
    let xpm = directory.join("interpreter.xpm");
    interpreted.invoke(
        "export-pixmaps",
        &[
            HostValue::String(ppm.to_string_lossy().into_owned()),
            HostValue::String(xpm.to_string_lossy().into_owned()),
        ],
    )?;
    wait_for_file(|| {
        let scene = interpreted.try_render()?;
        let frame = draw_canvas_at_scale(renderer, &scene, 1.0)?;
        renderer.finish_canvas_frame(&scene, &frame.layout);
        assert_eq!(interpreted.get("error")?, HostValue::String(String::new()));
        Ok(interpreted.get("saved")? == HostValue::Int(2)
            && matches!(interpreted.get("xpm-url")?, HostValue::String(url) if !url.is_empty()))
    })?;
    let (HostValue::String(ppm_url), HostValue::String(xpm_url)) =
        (interpreted.get("ppm-url")?, interpreted.get("xpm-url")?)
    else {
        return Err("missing Canvas pixmap export URLs".into());
    };
    check(&ppm, &xpm, [ppm_url, xpm_url])
}

// Qt Quick 6.11.3 Canvas.save, with the same 9 by 2 source pixels.
const QT_PBM: &[u8] = b"P4\n9 2\n\xa6\x80\x55\x00";
const QT_PGM: &[u8] =
    b"P5\n9 2\n65535\n\x7f\xa3\xdc\xca\x4c\x2f\xff\xff\xff\xff\x00\x00\x7f\x81\x80\x85\x00\x00\
    \x80\x85\x80\x85\x80\x85\x80\x85\x80\x85\x80\x85\x80\x85\x80\x85\x80\x85";
const QT_WBMP: &[u8] = b"\x00\x00\x09\x02\x59\x7f\xaa\xff";
const QT_XBM: &[u8] =
    b"#define _width 9\n#define _height 2\nstatic char _bits[] = {\n 0x65,0x01,0xaa,0x00 };\n";

fn exercise_canvas_bitmap_formats(
    renderer: &mut Renderer,
    program: &Program,
    directory: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = CanvasBitmapExport::new();
    let interpreted = program.create("CanvasBitmapExport")?;
    for (suffix, mime, expected) in [
        ("PBM", "image/x-portable-bitmap", QT_PBM),
        ("PGM", "image/x-portable-graymap", QT_PGM),
        ("WBMP", "image/vnd.wap.wbmp", QT_WBMP),
        ("XBM", "image/x-xbitmap", QT_XBM),
    ] {
        let compiled_path = directory.join(format!("aot.{suffix}"));
        let interpreted_path = directory.join(format!("interpreter.{suffix}"));
        compiled.invoke_export_bitmap(compiled_path.to_string_lossy().into_owned(), mime.into());
        interpreted.invoke(
            "export-bitmap",
            &[
                HostValue::String(interpreted_path.to_string_lossy().into_owned()),
                HostValue::String(mime.into()),
            ],
        )?;
        wait_for_file(|| {
            for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
                let frame = draw_canvas_at_scale(renderer, scene, 1.0)?;
                renderer.finish_canvas_frame(scene, &frame.layout);
            }
            assert_eq!(compiled.get_error(), "", "{suffix}");
            assert_eq!(
                interpreted.get("error")?,
                HostValue::String(String::new()),
                "{suffix}"
            );
            Ok(compiled.get_saved()
                && !compiled.get_data_url().is_empty()
                && interpreted.get("saved")? == HostValue::Bool(true)
                && matches!(interpreted.get("data-url")?, HostValue::String(url) if !url.is_empty()))
        })?;
        let prefix = format!("data:{mime};base64,");
        let compiled_url = compiled.get_data_url();
        assert_eq!(
            interpreted.get("data-url")?,
            HostValue::String(compiled_url.clone())
        );
        let encoded = base64::engine::general_purpose::STANDARD.decode(
            compiled_url
                .strip_prefix(&prefix)
                .ok_or("wrong monochrome MIME type")?,
        )?;
        assert_eq!(std::fs::read(compiled_path)?, encoded, "{suffix}");
        assert_eq!(std::fs::read(interpreted_path)?, encoded, "{suffix}");
        if suffix == "XBM" {
            let parts = |data: &[u8]| -> Result<_, Box<dyn std::error::Error>> {
                let (header, data) = std::str::from_utf8(data)?
                    .split_once('{')
                    .ok_or("missing XBM data")?;
                let mut defines = header
                    .lines()
                    .filter_map(|line| line.strip_prefix("#define "))
                    .filter_map(|line| line.split_ascii_whitespace().next_back())
                    .map(str::to_owned);
                let dimensions = [defines.next(), defines.next()];
                let pixels: Vec<_> = data
                    .split(|ch: char| ch == ',' || ch == '}' || ch.is_ascii_whitespace())
                    .filter(|s| s.starts_with("0x"))
                    .map(str::to_owned)
                    .collect();
                Ok((dimensions, pixels))
            };
            assert_eq!(parts(&encoded)?, parts(expected)?);
        } else {
            assert_eq!(encoded, expected, "{suffix}");
        }
    }
    Ok(())
}

fn exercise_canvas_shader_effect(
    renderer: &mut Renderer,
    program: &Program,
    source_path: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let wrong_kind = r#"export component WrongShader inherits Window {
        SceneView3D { scene-effect: @shader-url("canvas-color.wgsl"); }
    }"#;
    let filename = source_path.to_string_lossy();
    let aot_error = xrack_compiler::compile(wrong_kind, &filename)
        .err()
        .map(|error| error.to_string());
    let mut preview = xrack_compiler::prepare_preview(wrong_kind, &filename, Default::default())?;
    let translations = preview.take_translation_catalog();
    let interpreted_error =
        Program::from_module_with_file_resources(&preview.module, source_path, translations)
            .err()
            .map(|error| error.to_string());
    for error in [aot_error, interpreted_error] {
        assert!(
            error
                .as_deref()
                .is_some_and(|error| error.contains("requires scene_effect")),
            "expected a 3D shader interface diagnostic: {error:?}",
        );
    }
    let wrong_type = r#"
        struct WrongUniforms { tint: int }
        export component WrongUniformType inherits Window {
            CustomRender {
                fragment-shader: @shader-url("canvas-color.wgsl");
                shader-uniforms: WrongUniforms { tint: 1 };
            }
        }
    "#;
    let Err(error) = xrack_compiler::compile(wrong_type, &filename) else {
        return Err("a shader uniform with the wrong type was accepted".into());
    };
    assert!(
        error.to_string().contains("expects Vec4, got int"),
        "{error}"
    );
    let mut compiled = canvas_effects_ui::CanvasShaderProbe::new();
    let interpreted = program.create("CanvasShaderProbe")?;
    let check =
        |renderer: &mut Renderer, aot: &Node, interpreted: &Node, left: [u8; 4], right: [u8; 4]| {
            let aot = draw_canvas_at_scale(renderer, aot, 1.0)?;
            let interpreted = draw_canvas_at_scale(renderer, interpreted, 1.0)?;
            assert_same_pixels(&aot.rgba, &interpreted.rgba);
            for x in [8usize, 32] {
                for (dx, expected) in [(3, left), (12, right)] {
                    let offset = (12 * 64 + x + dx) * 4;
                    let actual = &aot.rgba[offset..offset + 4];
                    // UNORM conversion can round fractional colors in either direction.
                    assert!(
                        actual.iter().zip(expected).all(|(&actual, expected)| {
                            actual.abs_diff(expected) <= u8::from((1..255).contains(&expected))
                        }),
                        "shader pixel at {}: {actual:?} != {expected:?}",
                        x + dx
                    );
                }
            }
            Ok::<_, String>(())
        };
    check(
        renderer,
        &compiled.render(),
        interpreted.try_render()?.as_ref(),
        [0, 255, 0, 255],
        [128, 0, 0, 255],
    )?;
    compiled.set_tint(Color(0x00ff00ff));
    interpreted.set("tint", HostValue::Color(Color(0x00ff00ff)))?;
    check(
        renderer,
        &compiled.render(),
        interpreted.try_render()?.as_ref(),
        [0, 0, 255, 255],
        [128, 0, 0, 255],
    )?;
    compiled.set_shader_input("missing".into());
    interpreted.set("shader-input", HostValue::String("missing".into()))?;
    check(
        renderer,
        &compiled.render(),
        interpreted.try_render()?.as_ref(),
        [0, 0, 0, 255],
        [0, 0, 0, 255],
    )?;
    let textures = vec!["drawing".to_owned(), "accent".to_owned()];
    compiled.set_shader_textures(textures.clone().into());
    interpreted.set("shader-textures", HostValue::StringList(textures))?;
    compiled.set_blend_enabled(true);
    interpreted.set("blend-enabled", HostValue::Bool(true))?;
    check(
        renderer,
        &compiled.render(),
        interpreted.try_render()?.as_ref(),
        [0, 128, 128, 255],
        [0, 0, 192, 255],
    )?;

    compiled.set_accent(Color(0xff0000ff));
    interpreted.set("accent", HostValue::Color(Color(0xff0000ff)))?;
    check(
        renderer,
        &compiled.render(),
        interpreted.try_render()?.as_ref(),
        [128, 128, 0, 255],
        [96, 0, 96, 255],
    )?;

    compiled.set_blend_amount(1.0);
    interpreted.set("blend-amount", HostValue::Float(1.0))?;
    check(
        renderer,
        &compiled.render(),
        interpreted.try_render()?.as_ref(),
        [255, 0, 0, 255],
        [255, 0, 0, 255],
    )?;

    let mut textures = vec![String::new(); xrack_runtime::SHADER_EFFECT_TEXTURE_LIMIT];
    textures[1] = "accent".to_owned();
    compiled.set_shader_textures(textures.clone().into());
    interpreted.set("shader-textures", HostValue::StringList(textures))?;
    compiled.set_blend_tint(Color(0x80ffffff));
    interpreted.set("blend-tint", HostValue::Color(Color(0x80ffffff)))?;
    check(
        renderer,
        &compiled.render(),
        interpreted.try_render()?.as_ref(),
        [128, 0, 0, 255],
        [128, 0, 0, 255],
    )?;
    Ok(())
}

fn exercise_canvas_url_drawing(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let source = "source sprite.png";
    let alias = "./source%20sprite.png";
    let png = base64::engine::general_purpose::STANDARD.decode(concat!(
        "iVBORw0KGgoAAAANSUhEUgAAAAQAAAACCAYAAAB/qH1jAAAACXBIWXMAAA7EAAAOxAGVKw4bAAAA",
        "GklEQVQImV3BMQEAAAwCIFz/zvoPQgsacJ4BVSgDAkccccEAAAAASUVORK5CYII=",
    ))?;
    std::fs::write(directory.path().join(source), png)?;
    let directory_name = directory.path().to_string_lossy();
    let mut compiled = canvas_effects_ui::CanvasUrlDrawing::new();
    let interpreted = program.create("CanvasUrlDrawing")?;
    compiled.set_asset_directory(directory_name.to_string());
    compiled.set_source(source.into());
    compiled.set_alias(alias.into());
    for (name, value) in [
        ("asset-directory", directory_name.as_ref()),
        ("source", source),
        ("alias", alias),
    ] {
        interpreted.set(name, HostValue::String(value.into()))?;
    }
    compiled.invoke_try_drawing();
    interpreted.invoke("try-drawing", &[])?;
    assert!(compiled.get_pending());
    assert!(compiled.get_empty_draw_ignored());
    for name in ["pending", "empty-draw-ignored"] {
        assert_eq!(interpreted.get(name)?, HostValue::Bool(true), "{name}");
    }
    let frame = |renderer: &mut Renderer, scene: &Node| {
        let snapshot = draw_canvas_at_scale(renderer, scene, 1.0)?;
        for point in [(1, 1), (8, 1), (1, 8)] {
            assert_eq!(
                snapshot.pixel(point.0, point.1),
                Some([255; 4]),
                "{point:?}"
            );
        }
        renderer.finish_canvas_frame(scene, &snapshot.layout);
        Ok::<_, String>(())
    };
    wait_for_file(|| {
        frame(renderer, &compiled.render())?;
        assert!(!compiled.get_failed());
        Ok(compiled.get_loaded())
    })?;
    wait_for_file(|| {
        frame(renderer, interpreted.try_render()?.as_ref())?;
        assert_eq!(interpreted.get("failed")?, HostValue::Bool(false));
        Ok(interpreted.get("loaded")? == HostValue::Bool(true))
    })?;
    assert_eq!(compiled.get_load_events(), 1);
    assert_eq!(compiled.get_notified_source(), source);
    assert_eq!(interpreted.get("load-events")?, HostValue::Int(1));
    assert_eq!(
        interpreted.get("notified-source")?,
        HostValue::String(source.into())
    );
    compiled.invoke_draw_loaded();
    interpreted.invoke("draw-loaded", &[])?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let frame = draw_canvas_at_scale(renderer, scene, 1.0)?;
        for (x, y, expected) in [
            (1, 1, [0, 0, 255, 255]),
            (3, 1, [0, 255, 0, 255]),
            (5, 1, [255; 4]),
            (9, 2, [0, 0, 255, 255]),
            (14, 2, [0, 255, 0, 255]),
            (19, 2, [0, 255, 0, 255]),
            (21, 2, [255; 4]),
            (5, 10, [0, 0, 255, 255]),
            (7, 10, [0, 255, 0, 255]),
        ] {
            assert_eq!(frame.pixel(x, y), Some(expected), "({x}, {y})");
        }
    }
    Ok(())
}

fn exercise_canvas_icon_and_tga_loading(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let base64 = base64::engine::general_purpose::STANDARD;
    // The first image is blue and 2x2. The larger second entry is green.
    let ico = base64.decode(concat!(
        "AAABAAIAAgIAAAEAIABiAAAAJgAAAAQEAAABACAAYwAAAIgAAACJUE5HDQoaCgAAAA1JSERSAAAA",
        "AgAAAAIIBgAAAHK2DSQAAAAJcEhZcwAADsQAAA7EAZUrDhsAAAAUSURBVAiZY2Rg+P+fgYGBgYkB",
        "CgAdGQICxRTIpQAAAABJRU5ErkJggolQTkcNChoKAAAADUlIRFIAAAAEAAAABAgGAAAAqfGefgAA",
        "AAlwSFlzAAAOxAAADsQBlSsOGwAAABVJREFUCJljZPjP8J8BCTAxoAHCAgCC0gIGuz443QAAAABJ",
        "RU5ErkJggg==",
    ))?;
    let mut cur = ico.clone();
    cur[2] = 2;
    cur[10..14].fill(0);
    cur[26..30].fill(0);
    let tga = base64.decode(concat!(
        "AAACAAAAAAAAAAAABAACACAo/wAA//8AAP8A/wCAAP8AgAAA//8AAP//AP8A/wD/AP8AAAAAAAAA",
        "AFRSVUVWSVNJT04tWEZJTEUuAA==",
    ))?;
    let directory = tempfile::tempdir()?;
    for (name, bytes) in [
        ("multi.ico", &ico),
        ("multi.cur", &cur),
        ("sprite.tga", &tga),
    ] {
        std::fs::write(directory.path().join(name), bytes)?;
    }

    let mut compiled = CanvasFiles::new();
    let interpreted = program.create("CanvasFiles")?;
    let frame = |renderer: &mut Renderer, scene: &Node| {
        let snapshot = draw_canvas_at_scale(renderer, scene, 1.0)?;
        let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(scene.clone()));
        renderer.finish_canvas_frame(scene, &snapshot.layout);
        Ok::<_, String>(())
    };
    for (name, size) in [
        ("multi.ico", [2, 2]),
        ("multi.cur", [2, 2]),
        ("sprite.tga", [4, 2]),
        ("sprite", [4, 2]),
    ] {
        let source = directory.path().join(name).to_string_lossy().into_owned();
        compiled.set_source(source.clone());
        interpreted.set("source", HostValue::String(source))?;
        compiled.invoke_load();
        interpreted.invoke("load", &[])?;
        wait_for_file(|| {
            frame(renderer, &compiled.render())?;
            assert_eq!(compiled.get_load_error(), "", "{name}");
            Ok(compiled.get_loaded())
        })?;
        wait_for_file(|| {
            frame(renderer, interpreted.try_render()?.as_ref())?;
            assert_eq!(
                interpreted.get("load-error")?,
                HostValue::String(String::new()),
                "{name}"
            );
            Ok(interpreted.get("loaded")? == HostValue::Bool(true))
        })?;
        let actual = compiled.get_decoded_pixels();
        let HostValue::TextureData2D(dynamic) = interpreted.get("decoded-pixels")? else {
            return Err("missing decoded Canvas icon or TGA".into());
        };
        for pixels in [&actual, &dynamic] {
            assert_eq!([pixels.width(), pixels.height()], size, "{name}");
            assert_eq!(pixels.pixel(0, 0), Color(0x0000ffff), "{name}");
            if size[0] == 4 {
                assert_eq!(pixels.pixel(3, 0), Color(0x00ff0080), "{name}");
                assert_eq!(pixels.pixel(0, 1), Color(0xff0000ff), "{name}");
            }
        }
        assert_eq!(actual.rgba(), dynamic.rgba(), "{name}");
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let drawn = draw_canvas_at_scale(renderer, scene, 1.0)?;
            assert_eq!(drawn.pixel(8, 8), Some([0, 0, 255, 255]), "{name}");
        }
    }
    Ok(())
}

fn exercise_canvas_extensionless_images(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let png = base64::engine::general_purpose::STANDARD.decode(concat!(
        "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAECAYAAACzzX7wAAAACXBIWXMAAA7EAAAOxAGVKw4bAAAA",
        "FUlEQVQImWNkYPj/nwEPYMInSR0FAAKiAgbFCD0iAAAAAElFTkSuQmCC",
    ))?;
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="2"><rect width="4" height="2" fill="red"/></svg>"#;
    for name in [
        "palette label.png",
        "exact.png",
        ".hidden.png",
        "explicit.jpg.png",
        "trailing..png",
    ] {
        std::fs::write(directory.path().join(name), &png)?;
    }
    for name in ["palette label.svg", "vector.svg", "exact", "broken.svg"] {
        std::fs::write(directory.path().join(name), svg)?;
    }
    std::fs::write(directory.path().join("broken.png"), b"not a picture")?;

    let mut compiled = CanvasFiles::new();
    let interpreted = program.create("CanvasFiles")?;
    let frame = |renderer: &mut Renderer, scene: &Node| {
        let snapshot = draw_canvas_at_scale(renderer, scene, 1.0)?;
        let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(scene.clone()));
        renderer.finish_canvas_frame(scene, &snapshot.layout);
        Ok::<_, String>(())
    };
    for (name, expected) in [
        ("palette label", Some(([8, 4], Color(0x0000ffff)))),
        ("vector", Some(([4, 2], Color(0xff0000ff)))),
        ("exact", Some(([4, 2], Color(0xff0000ff)))),
        ("trailing.", Some(([8, 4], Color(0x0000ffff)))),
        (".hidden", None),
        ("explicit.jpg", None),
        ("broken", None),
    ] {
        let path = directory.path().join(name).to_string_lossy().into_owned();
        compiled.set_source(path.clone());
        interpreted.set("source", HostValue::String(path))?;
        compiled.invoke_load();
        interpreted.invoke("load", &[])?;
        wait_for_file(|| {
            frame(renderer, &compiled.render())?;
            Ok(compiled.get_loaded() || compiled.get_failed())
        })?;
        wait_for_file(|| {
            frame(renderer, interpreted.try_render()?.as_ref())?;
            Ok(interpreted.get("loading")? == HostValue::Bool(false))
        })?;
        let loaded = expected.is_some();
        assert_eq!(compiled.get_loaded(), loaded, "{name}");
        assert_eq!(compiled.get_failed(), !loaded, "{name}");
        assert_eq!(
            interpreted.get("loaded")?,
            HostValue::Bool(loaded),
            "{name}"
        );
        assert_eq!(
            interpreted.get("failed")?,
            HostValue::Bool(!loaded),
            "{name}"
        );
        if let Some((size, color)) = expected {
            let HostValue::TextureData2D(dynamic) = interpreted.get("decoded-pixels")? else {
                return Err("missing interpreted Canvas file pixels".into());
            };
            let actual = compiled.get_decoded_pixels();
            for pixels in [&actual, &dynamic] {
                assert_eq!([pixels.width(), pixels.height()], size, "{name}");
                assert_eq!(pixels.pixel(0, 0), color, "{name}");
            }
        }
    }
    Ok(())
}

fn exercise_canvas_wide_files(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasWideFileImage::new();
    let interpreted = program.create("CanvasWideFileImage")?;
    let mut row = [0, 0, 255, 255].repeat(10_000);
    row.extend([0, 255, 0, 255].repeat(10_000));
    let mut png = Vec::new();
    Snapshot {
        width: 20_000,
        height: 4,
        rgba: row.repeat(4),
        layout: renderer.layout(&compiled.render(), Size::new(64.0, 48.0)),
    }
    .write_png(&mut png)?;
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20000" height="4"><rect width="20000" height="4" fill="blue"/><rect x="10000" width="10000" height="4" fill="lime"/></svg>"#;

    let frame = |renderer: &mut Renderer, scene: &Node| {
        let snapshot = draw_canvas_at_scale(renderer, scene, 1.0)?;
        let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(scene.clone()));
        renderer.finish_canvas_frame(scene, &snapshot.layout);
        Ok::<_, String>(())
    };
    for (kind, bytes) in [("png", png.as_slice()), ("svg+xml", svg.as_slice())] {
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        let url = format!("data:image/{kind};base64,{data}");
        compiled.set_source(url.clone());
        interpreted.set("source", HostValue::String(url))?;
        compiled.invoke_load();
        interpreted.invoke("load", &[])?;
        wait_for_file(|| {
            frame(renderer, &compiled.render())?;
            assert_eq!(compiled.get_load_error(), "", "{kind}");
            Ok(compiled.get_loaded())
        })?;
        wait_for_file(|| {
            frame(renderer, interpreted.try_render()?.as_ref())?;
            assert_eq!(
                interpreted.get("load-error")?,
                HostValue::String(String::new()),
                "{kind}"
            );
            Ok(interpreted.get("loaded")? == HostValue::Bool(true))
        })?;
        let HostValue::TextureData2D(dynamic) = interpreted.get("pixels")? else {
            return Err("missing interpreted wide Canvas image pixels".into());
        };
        let pixels = compiled.get_pixels();
        for buffer in [&pixels, &dynamic] {
            assert_eq!([buffer.width(), buffer.height()], [20_000, 4], "{kind}");
            assert_eq!(buffer.pixel(9999, 0), Color(0x0000ffff));
            assert_eq!(buffer.pixel(10_000, 0), Color(0x00ff00ff));
        }
        assert_eq!(pixels.rgba(), dynamic.rgba());
        compiled.invoke_draw_samples();
        interpreted.invoke("draw-samples", &[])?;
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let snapshot = draw_canvas_at_scale(renderer, scene, 1.0)?;
            let blue = [0, 0, 255, 255];
            let green = [0, 255, 0, 255];
            for (x, y, expected) in [
                (1, 1, blue),
                (2, 1, green),
                (9, 1, blue),
                (10, 1, green),
                (8, 8, blue),
                (15, 8, green),
                (1, 16, blue),
                (2, 16, green),
            ] {
                assert_eq!(snapshot.pixel(x, y), Some(expected), "{kind} at ({x}, {y})");
            }
        }
    }
    Ok(())
}

fn exercise_canvas_sized_images(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    const PNG: &str = concat!(
        "data:image/png;base64,",
        "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAECAYAAACzzX7wAAAACXBIWXMAAA7EAAAOxAGVKw4bAAAA",
        "FUlEQVQImWNkYPj/nwEPYMInSR0FAAKiAgbFCD0iAAAAAElFTkSuQmCC",
    );
    let image_url = |format: &str, bytes: &[u8]| {
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        format!("data:image/{format};base64,{data}")
    };
    let svg = image_url("svg+xml",
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="5" viewBox="0 0 9 5"><rect width="9" height="5" fill="red"/><rect width="3" height="5" fill="blue"/></svg>"#,
    );
    let mut compiled = CanvasFiles::new();
    let interpreted = program.create("CanvasFiles")?;
    let wide_svg = image_url("svg+xml",
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="5120" height="1024"><rect width="5120" height="1024" fill="blue"/><rect x="2560" width="2560" height="1024" fill="lime"/></svg>"#,
    );
    let mut wide_png = Vec::new();
    let mut row = [0, 0, 255, 255].repeat(2560);
    row.extend([0, 255, 0, 255].repeat(2560));
    Snapshot {
        width: 5120,
        height: 1024,
        rgba: row.repeat(1024),
        layout: renderer.layout(&compiled.render(), Size::new(64.0, 48.0)),
    }
    .write_png(&mut wide_png)?;
    let wide_png = image_url("png", &wide_png);
    let frame = |renderer: &mut Renderer, scene: &Node| {
        let snapshot = draw_canvas_at_scale(renderer, scene, 1.0)?;
        let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(scene.clone()));
        renderer.finish_canvas_frame(scene, &snapshot.layout);
        Ok::<_, String>(())
    };
    for (index, (source, request, expected)) in [
        (PNG, None, [8, 4]),
        (PNG, Some([16, 16]), [8, 4]),
        (PNG, Some([20_000, 20_000]), [8, 4]),
        (PNG, Some([0, 3]), [6, 3]),
        (PNG, Some([16, 3]), [6, 3]),
        (PNG, Some([-1, 3]), [8, 4]),
        (svg.as_str(), Some([4, 4]), [4, 4]),
        (svg.as_str(), Some([16, 0]), [16, 9]),
        (svg.as_str(), Some([16, 3]), [16, 3]),
        (svg.as_str(), Some([-1, 3]), [9, 5]),
        (wide_png.as_str(), Some([640, 640]), [640, 128]),
        (wide_png.as_str(), Some([20_000, 100]), [500, 100]),
        (wide_png.as_str(), Some([128, 0]), [128, 26]),
        (wide_svg.as_str(), Some([640, 640]), [640, 640]),
        (wide_svg.as_str(), Some([128, 0]), [128, 26]),
        (wide_svg.as_str(), Some([5000, 5000]), [5000, 5000]),
    ]
    .into_iter()
    .enumerate()
    {
        compiled.set_source(source.into());
        interpreted.set("source", HostValue::String(source.into()))?;
        if let Some([width, height]) = request {
            compiled.invoke_sized(width, height);
            interpreted.invoke("sized", &[HostValue::Int(width), HostValue::Int(height)])?;
        } else {
            for _ in 0..2 {
                compiled.invoke_read_source();
                interpreted.invoke("read-source", &[])?;
                assert_eq!(compiled.get_decoded_pixels().width(), 0);
            }
        }
        assert!(compiled.get_loading());
        assert_eq!(interpreted.get("loading")?, HostValue::Bool(true));
        wait_for_file(|| {
            frame(renderer, &compiled.render())?;
            assert!(!compiled.get_failed(), "{}", compiled.get_load_error());
            Ok(compiled.get_loaded())
        })
        .map_err(|error| format!("AOT image sizing {request:?}: {error}"))?;
        wait_for_file(|| {
            frame(renderer, interpreted.try_render()?.as_ref())?;
            assert_eq!(interpreted.get("failed")?, HostValue::Bool(false));
            Ok(interpreted.get("loaded")? == HostValue::Bool(true))
        })
        .map_err(|error| format!("interpreted image sizing {request:?}: {error}"))?;
        let expected_events = (index + 1) as i64;
        assert_eq!(compiled.get_load_events(), expected_events);
        assert_eq!(
            interpreted.get("load-events")?,
            HostValue::Int(expected_events)
        );
        assert_eq!(compiled.get_decoded().size(), expected, "{request:?}");
        let actual = compiled.get_decoded_pixels();
        let [width, height] = expected.map(i64::from);
        assert_eq!(
            [actual.width(), actual.height()],
            [width, height],
            "{request:?}"
        );
        let HostValue::TextureData2D(dynamic) = interpreted.get("decoded-pixels")? else {
            return Err("missing interpreted Canvas image pixels".into());
        };
        assert_eq!(
            [dynamic.width(), dynamic.height()],
            [width, height],
            "{request:?}"
        );
        assert_eq!(dynamic.rgba(), actual.rgba(), "{request:?}");
        if source == svg {
            assert_eq!(actual.pixel(0, 0), Color(0x0000ffff));
            assert_eq!(actual.pixel(width - 1, height - 1), Color(0xff0000ff));
        } else if source == wide_png || source == wide_svg {
            assert_eq!(actual.pixel(0, 0), Color(0x0000ffff));
            assert_eq!(actual.pixel(width - 1, height - 1), Color(0x00ff00ff));
        }
    }
    let mut packed = b"P6\n2400 2400\n255\n".to_vec();
    packed.extend([18, 143, 215].repeat(2400 * 2400));
    assert!(packed.len() > 16 * 1024 * 1024);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("large.ppm");
    std::fs::write(&path, &packed)?;
    let data = image_url("x-portable-pixmap", &packed);
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let remote = format!("http://{}/large.ppm", listener.local_addr()?);
    // This response has no freshness lifetime. Give each backend a distinct URL
    // so both exercise the HTTP decoder, regardless of cache or view lifetime.
    let server = std::thread::spawn(move || {
        serve_canvas_image(listener.try_clone()?, &packed, || Ok(()))?;
        serve_canvas_image(listener, &packed, || Ok(()))
    });
    let local = path.to_string_lossy().into_owned();
    for (aot, dynamic) in [
        (local.clone(), local),
        (data.clone(), data),
        (format!("{remote}?aot"), format!("{remote}?interpreter")),
    ] {
        compiled.set_source(aot);
        compiled.invoke_sized(8, 8);
        wait_for_file(|| {
            frame(renderer, &compiled.render())?;
            assert!(!compiled.get_failed(), "{}", compiled.get_load_error());
            Ok(compiled.get_loaded())
        })?;
        interpreted.set("source", HostValue::String(dynamic))?;
        interpreted.invoke("sized", &[HostValue::Int(8), HostValue::Int(8)])?;
        wait_for_file(|| {
            frame(renderer, interpreted.try_render()?.as_ref())?;
            assert_eq!(
                interpreted.get("load-error")?,
                HostValue::String(String::new())
            );
            Ok(interpreted.get("loaded")? == HostValue::Bool(true))
        })?;
        let HostValue::TextureData2D(dynamic) = interpreted.get("decoded-pixels")? else {
            return Err("missing interpreted large Canvas image pixels".into());
        };
        let actual = compiled.get_decoded_pixels();
        assert_eq!([actual.width(), actual.height()], [8, 8]);
        assert_eq!(actual.pixel(7, 7), Color(0x128fd7ff));
        assert_same_pixels(actual.rgba(), dynamic.rgba());
    }
    server.join().map_err(|_| "test image server panicked")??;
    compiled.set_source(wide_svg.clone());
    interpreted.set("source", HostValue::String(wide_svg))?;
    compiled.invoke_sized(8193, 8192);
    interpreted.invoke("sized", &[HostValue::Int(8193), HostValue::Int(8192)])?;
    wait_for_file(|| {
        frame(renderer, &compiled.render())?;
        Ok(compiled.get_failed())
    })?;
    wait_for_file(|| {
        frame(renderer, interpreted.try_render()?.as_ref())?;
        Ok(interpreted.get("failed")? == HostValue::Bool(true))
    })?;
    assert!(
        compiled
            .get_load_error()
            .contains("decoded Canvas image must have between 1 and 67108864 pixels")
    );
    assert_eq!(
        interpreted.get("load-error")?,
        HostValue::String(compiled.get_load_error())
    );
    Ok(())
}

fn exercise_canvas_host_images(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    const PROVIDER: &str = "image://CanvasFixtures/Icons/Red%20Boat%2F%E8%89%B2?theme=Light#view";
    const ALIAS: &str = "image://CANVASFIXTURES/Icons/Red Boat%2F色?theme=Light#view";
    const SLOW: &str = "image://canvasfixtures/slow";
    let ui_thread = std::thread::current().id();
    let (started, did_start) = std::sync::mpsc::sync_channel(2);
    let (dropped, did_drop) = std::sync::mpsc::sync_channel(2);

    struct ReportDrop(CanvasImageRequest, std::sync::mpsc::SyncSender<bool>);
    impl Drop for ReportDrop {
        fn drop(&mut self) {
            let _ = self.1.try_send(self.0.is_cancelled());
        }
    }

    let provider = register_canvas_image_provider("CanvasFixtures", move |request| {
        let started = started.clone();
        let dropped = dropped.clone();
        async move {
            if std::thread::current().id() == ui_thread {
                return Err("Canvas image provider should run on an image worker".into());
            }
            if request.id == "slow" {
                let _report = ReportDrop(request, dropped);
                started.try_send(()).map_err(|error| error.to_string())?;
                std::future::pending::<()>().await;
                return Err("pending image provider resumed".into());
            }
            if request.id != "Icons/Red Boat%2F色?theme=Light#view" || request.size != [5, 3] {
                return Err(format!(
                    "unexpected Canvas provider request {:?} {:?}",
                    request.id, request.size
                ));
            }
            Ok(TextureData2D::from_rgba8(
                5,
                3,
                [0x33, 0x66, 0x99, 0xff].repeat(15),
            ))
        }
    })?;
    assert!(
        register_canvas_image_provider("canvasfixtures", |_| async { unreachable!() }).is_err()
    );

    let mut compiled = CanvasFiles::new();
    let interpreted = program.create("CanvasFiles")?;
    let frame = |renderer: &mut Renderer, scene: &Node| {
        let snapshot = draw_canvas_at_scale(renderer, scene, 1.0)?;
        let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(scene.clone()));
        renderer.finish_canvas_frame(scene, &snapshot.layout);
        Ok::<_, String>(snapshot)
    };
    let timeout = std::time::Duration::from_secs(3);

    compiled.set_source(SLOW.into());
    compiled.invoke_load();
    frame(renderer, &compiled.render())?;
    did_start.recv_timeout(timeout)?;
    compiled.invoke_unload();
    frame(renderer, &compiled.render())?;
    assert!(did_drop.recv_timeout(timeout)?);
    assert!(!compiled.get_loading());
    assert_eq!(compiled.get_load_events(), 0);
    assert_eq!(compiled.get_load_errors(), 0);

    interpreted.set("source", HostValue::String(SLOW.into()))?;
    interpreted.invoke("load", &[])?;
    frame(renderer, interpreted.try_render()?.as_ref())?;
    did_start.recv_timeout(timeout)?;
    interpreted.invoke("unload", &[])?;
    frame(renderer, interpreted.try_render()?.as_ref())?;
    assert!(did_drop.recv_timeout(timeout)?);
    assert_eq!(interpreted.get("loading")?, HostValue::Bool(false));
    assert_eq!(interpreted.get("load-events")?, HostValue::Int(0));
    assert_eq!(interpreted.get("load-errors")?, HostValue::Int(0));

    compiled.set_source(PROVIDER.into());
    compiled.invoke_sized(5, 3);
    compiled.set_source(ALIAS.into());
    interpreted.set("source", HostValue::String(PROVIDER.into()))?;
    interpreted.invoke("sized", &[HostValue::Int(5), HostValue::Int(3)])?;
    interpreted.set("source", HostValue::String(ALIAS.into()))?;
    assert!(compiled.get_loading());
    assert_eq!(interpreted.get("loading")?, HostValue::Bool(true));
    wait_for_file(|| {
        frame(renderer, &compiled.render())?;
        assert!(!compiled.get_failed(), "{}", compiled.get_load_error());
        Ok(compiled.get_loaded())
    })?;
    wait_for_file(|| {
        frame(renderer, interpreted.try_render()?.as_ref())?;
        assert_eq!(
            interpreted.get("load-error")?,
            HostValue::String(String::new())
        );
        Ok(interpreted.get("loaded")? == HostValue::Bool(true))
    })?;

    let pixels = compiled.get_decoded_pixels();
    assert_eq!([pixels.width(), pixels.height()], [5, 3]);
    assert_eq!(pixels.pixel(0, 0), Color(0x336699ff));
    let HostValue::TextureData2D(interpreted_pixels) = interpreted.get("decoded-pixels")? else {
        return Err("Canvas provider did not yield interpreted pixels".into());
    };
    assert_eq!(
        [interpreted_pixels.width(), interpreted_pixels.height()],
        [5, 3]
    );
    assert_eq!(pixels.rgba(), interpreted_pixels.rgba());
    assert_eq!(compiled.get_load_events(), 1);
    assert_eq!(interpreted.get("load-events")?, HostValue::Int(1));
    let compiled_frame = frame(renderer, &compiled.render())?;
    let interpreted_frame = frame(renderer, interpreted.try_render()?.as_ref())?;
    assert_eq!(compiled_frame.pixel(8, 8), Some([0x33, 0x66, 0x99, 0xff]));
    assert_eq!(compiled_frame.rgba, interpreted_frame.rgba);

    drop(provider);
    compiled.invoke_unload();
    compiled.invoke_load();
    wait_for_file(|| {
        frame(renderer, &compiled.render())?;
        Ok(compiled.get_failed())
    })?;
    assert!(compiled.get_load_error().contains("not registered"));
    interpreted.invoke("unload", &[])?;
    interpreted.invoke("load", &[])?;
    wait_for_file(|| {
        frame(renderer, interpreted.try_render()?.as_ref())?;
        Ok(interpreted.get("failed")? == HostValue::Bool(true))
    })?;
    assert!(matches!(
        interpreted.get("load-error")?,
        HostValue::String(error) if error.contains("not registered")
    ));
    Ok(())
}

fn exercise_canvas_shared_images(
    renderer: &mut Renderer,
    program: &Program,
    gpu: RenderDevice,
) -> Result<(), Box<dyn std::error::Error>> {
    use std::sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    let starts = Arc::new(AtomicUsize::new(0));
    let ready = Arc::new((Mutex::new(false), Condvar::new()));
    let provider = register_canvas_image_provider("SharedCanvasImages", {
        let starts = starts.clone();
        let ready = ready.clone();
        move |request| {
            let starts = starts.clone();
            let ready = ready.clone();
            async move {
                starts.fetch_add(1, Ordering::Relaxed);
                let (gate, notify) = &*ready;
                let gate = gate.lock().map_err(|error| error.to_string())?;
                let (gate, _) = notify
                    .wait_timeout_while(gate, std::time::Duration::from_secs(3), |open| !*open)
                    .map_err(|error| error.to_string())?;
                if !*gate || request.is_cancelled() {
                    return Err("shared Canvas image request was cancelled".into());
                }
                Ok(TextureData2D::from_rgba8(1, 1, vec![32, 96, 192, 255]))
            }
        }
    })?;
    let release = |open| -> Result<(), Box<dyn std::error::Error>> {
        *ready.0.lock().map_err(|error| error.to_string())? = open;
        ready.1.notify_all();
        Ok(())
    };
    let frame = |renderer: &mut Renderer, scene: &Node| {
        let snapshot = draw_canvas_at_scale(renderer, scene, 1.0)?;
        let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(scene.clone()));
        renderer.finish_canvas_frame(scene, &snapshot.layout);
        Ok::<_, String>(snapshot)
    };

    let mut compiled = CanvasSharedFiles::new();
    compiled.set_source("image://SharedCanvasImages/aot".into());
    compiled.invoke_load_both();
    wait_for_file(|| {
        frame(renderer, &compiled.render())?;
        assert!(compiled.get_second_loading());
        Ok(starts.load(Ordering::Relaxed) != 0)
    })?;
    compiled.invoke_unload_first();
    frame(renderer, &compiled.render())?;
    assert!(compiled.get_second_loading());
    release(true)?;
    wait_for_file(|| {
        frame(renderer, &compiled.render())?;
        Ok(compiled.get_second_loaded())
    })?;
    assert!(!compiled.get_first_loaded());
    assert_eq!(starts.load(Ordering::Relaxed), 1);
    compiled.invoke_load_first();
    frame(renderer, &compiled.render())?;
    assert!(compiled.get_first_loaded());
    assert_eq!(compiled.get_first_image(), compiled.get_second_image());
    let compiled_frame = frame(renderer, &compiled.render())?;
    assert_eq!(compiled_frame.pixel(3, 3), Some([32, 96, 192, 255]));
    assert_eq!(compiled_frame.pixel(27, 3), Some([32, 96, 192, 255]));
    assert_eq!(starts.load(Ordering::Relaxed), 1);

    release(false)?;
    let interpreted = program.create("CanvasSharedFiles")?;
    interpreted.set(
        "source",
        HostValue::String("image://SharedCanvasImages/interpreter".into()),
    )?;
    interpreted.invoke("load-both", &[])?;
    wait_for_file(|| {
        frame(renderer, interpreted.try_render()?.as_ref())?;
        assert_eq!(interpreted.get("second-loading")?, HostValue::Bool(true));
        Ok(starts.load(Ordering::Relaxed) > 1)
    })?;
    interpreted.invoke("unload-first", &[])?;
    frame(renderer, interpreted.try_render()?.as_ref())?;
    assert_eq!(interpreted.get("second-loading")?, HostValue::Bool(true));
    release(true)?;
    wait_for_file(|| {
        frame(renderer, interpreted.try_render()?.as_ref())?;
        Ok(interpreted.get("second-loaded")? == HostValue::Bool(true))
    })?;
    assert_eq!(interpreted.get("first-loaded")?, HostValue::Bool(false));
    assert_eq!(starts.load(Ordering::Relaxed), 2);
    interpreted.invoke("load-first", &[])?;
    frame(renderer, interpreted.try_render()?.as_ref())?;
    assert_eq!(interpreted.get("first-loaded")?, HostValue::Bool(true));
    assert_eq!(
        interpreted.get("first-image")?,
        interpreted.get("second-image")?
    );
    let interpreted_frame = frame(renderer, interpreted.try_render()?.as_ref())?;
    assert_eq!(interpreted_frame.rgba, compiled_frame.rgba);
    assert_eq!(starts.load(Ordering::Relaxed), 2);

    const SHARED_URL: &str = "image://SharedCanvasImages/multiple-windows";
    release(false)?;
    let mut origin_renderer = Renderer::with_device(gpu.clone())?;
    let mut origin = CanvasSharedFiles::new();
    origin.set_source(SHARED_URL.into());
    origin.invoke_load_first();
    wait_for_file(|| {
        frame(&mut origin_renderer, &origin.render())?;
        Ok(starts.load(Ordering::Relaxed) > 2)
    })?;

    let receiver = program.create("CanvasSharedFiles")?;
    receiver.set("source", HostValue::String(SHARED_URL.into()))?;
    receiver.invoke("load-first", &[])?;
    frame(renderer, receiver.try_render()?.as_ref())?;
    assert_eq!(receiver.get("first-loaded")?, HostValue::Bool(false));
    drop(origin);
    drop(origin_renderer);
    release(true)?;
    wait_for_file(|| {
        frame(renderer, receiver.try_render()?.as_ref())?;
        Ok(receiver.get("first-loaded")? == HostValue::Bool(true))
    })?;
    assert_eq!(starts.load(Ordering::Relaxed), 3);

    let mut later_renderer = Renderer::with_device(gpu)?;
    let mut later = CanvasSharedFiles::new();
    later.set_source(SHARED_URL.into());
    later.invoke_load_first();
    frame(&mut later_renderer, &later.render())?;
    assert!(later.get_first_loaded());
    let reused = frame(&mut later_renderer, &later.render())?;
    assert_eq!(reused.pixel(3, 3), Some([32, 96, 192, 255]));
    assert_eq!(
        reused.rgba,
        frame(renderer, receiver.try_render()?.as_ref())?.rgba
    );
    assert_eq!(starts.load(Ordering::Relaxed), 3);

    drop(provider);
    let _replacement = register_canvas_image_provider("SharedCanvasImages", |_| async {
        Ok(TextureData2D::from_rgba8(1, 1, vec![192, 96, 32, 255]))
    })?;
    compiled.invoke_unload_first();
    compiled.invoke_load_first();
    wait_for_file(|| {
        frame(renderer, &compiled.render())?;
        Ok(compiled.get_first_loaded())
    })?;
    let replaced = frame(renderer, &compiled.render())?;
    assert_eq!(replaced.pixel(3, 3), Some([192, 96, 32, 255]));
    assert_eq!(replaced.pixel(27, 3), Some([32, 96, 192, 255]));
    Ok(())
}

fn exercise_canvas_files(
    renderer: &mut Renderer,
    program: &Program,
    fixture: &std::path::Path,
    pixmaps: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = CanvasFiles::new();
    let interpreted = program.create("CanvasFiles")?;
    let run_frame = |renderer: &mut Renderer, scene: &Node| {
        let snapshot = draw_canvas_at_scale(renderer, scene, 1.0)?;
        let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(scene.clone()));
        Ok::<_, String>(renderer.finish_canvas_frame(scene, &snapshot.layout))
    };

    let directory = tempfile::tempdir()?;
    let formats: &[(&str, &[u8])] = &[
        ("PNG", b"\x89PNG"),
        ("jpg", b"\xff\xd8\xff"),
        ("webp", b"RIFF"),
        ("bmp", b"BM"),
        ("gif", b"GIF89a"),
        ("tiff", b"II*\0"),
        ("ico", b"\0\0\x01\0"),
    ];
    for (ext, signature) in formats {
        let output = directory.path().join(format!("output.{ext}"));
        compiled.invoke_save_format(output.to_string_lossy().into_owned());
        wait_for_file(|| {
            run_frame(renderer, &compiled.render())?;
            assert_eq!(compiled.get_export_error(), "", "{ext}");
            Ok(compiled.get_saved())
        })?;
        assert!(
            compiled.get_saved(),
            "{ext}: {}",
            compiled.get_export_error()
        );
        let encoded = std::fs::read(output)?;
        assert!(
            encoded.starts_with(signature),
            "wrong file format for {ext}"
        );
        if *ext == "webp" {
            assert_eq!(&encoded[8..12], b"WEBP");
        }
    }
    let unknown = directory.path().join("keep.unknown");
    std::fs::write(&unknown, b"keep")?;
    compiled.invoke_save_format(unknown.to_string_lossy().into_owned());
    assert!(run_frame(renderer, &compiled.render())?);
    assert!(!compiled.get_saved());
    assert!(!compiled.get_export_error().is_empty());
    assert_eq!(std::fs::read(unknown)?, b"keep");

    let interpreted_file = directory.path().join("interpreted.jpeg");
    interpreted.invoke(
        "save-format",
        &[HostValue::String(
            interpreted_file.to_string_lossy().into_owned(),
        )],
    )?;
    wait_for_file(|| {
        run_frame(renderer, interpreted.try_render()?.as_ref())?;
        assert_eq!(
            interpreted.get("export-error")?,
            HostValue::String(String::new())
        );
        Ok(interpreted.get("saved")? == HostValue::Bool(true))
    })?;
    assert_eq!(interpreted.get("saved")?, HostValue::Bool(true));
    assert!(std::fs::read(interpreted_file)?.starts_with(b"\xff\xd8\xff"));
    for mime in ["image/webp", "image/jpeg", "image/png"] {
        let mime_value = HostValue::String(mime.into());
        compiled.invoke_export_format(mime.into());
        interpreted.invoke("export-format", &[mime_value])?;
        wait_for_file(|| {
            run_frame(renderer, &compiled.render())?;
            run_frame(renderer, interpreted.try_render()?.as_ref())?;
            assert_eq!(compiled.get_export_error(), "");
            assert_eq!(
                interpreted.get("export-error")?,
                HostValue::String(String::new())
            );
            Ok(!compiled.get_data_url().is_empty()
                && interpreted.get("data-url")? != HostValue::String(String::new()))
        })?;
        assert!(
            compiled
                .get_data_url()
                .starts_with(&format!("data:{mime};base64,"))
        );
        assert_eq!(
            interpreted.get("data-url")?,
            HostValue::String(compiled.get_data_url())
        );
    }

    let exported_png = compiled.get_data_url();
    let sprite = std::fs::read(
        fixture
            .parent()
            .ok_or("missing fixture directory")?
            .join("../media/assets/sprite-atlas.png"),
    )?;
    let local = directory.path().join("retry image.png");
    let path = local
        .to_string_lossy()
        .replace('\\', "/")
        .replace(' ', "%20");
    let slash = if path.starts_with('/') { "" } else { "/" };
    let url = format!("file://{slash}{path}");
    compiled.set_source(url);
    compiled.invoke_load();
    assert!(compiled.get_loading());
    wait_for_file(|| {
        run_frame(renderer, &compiled.render())?;
        Ok(compiled.get_failed())
    })?;
    assert!(!compiled.get_load_error().is_empty());
    std::fs::write(local, &sprite)?;
    compiled.invoke_sized(4, 0);
    assert!(compiled.get_loading());
    wait_for_file(|| {
        run_frame(renderer, &compiled.render())?;
        Ok(compiled.get_loaded())
    })?;
    assert_eq!(compiled.get_decoded().size(), [4, 4]);
    let pixels = compiled.get_decoded_pixels();
    assert_eq!((pixels.width(), pixels.height()), (4, 4));
    assert_eq!(pixels.pixel(0, 0).0 & 0xff, 255);
    assert_eq!(compiled.get_load_events(), 1);
    compiled.invoke_sized(4, 0);
    run_frame(renderer, &compiled.render())?;
    assert!(!run_frame(renderer, &compiled.render())?);
    assert_eq!(compiled.get_load_events(), 1);
    compiled.invoke_unload();
    assert!(!compiled.get_loaded());
    assert_eq!(compiled.get_decoded().size(), [0, 0]);
    compiled.invoke_load();
    assert!(run_frame(renderer, &compiled.render())?);
    compiled.invoke_unload();
    run_frame(renderer, &compiled.render())?;
    assert!(!compiled.get_loaded());
    assert_eq!(compiled.get_load_events(), 1);

    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let source = format!("http://{}/sprite.png", listener.local_addr()?);
    let served = sprite.clone();
    let server = std::thread::spawn(move || serve_canvas_image(listener, &served, || Ok(())));
    interpreted.set("source", HostValue::String(source))?;
    let blank = draw_canvas_at_scale(renderer, interpreted.try_render()?.as_ref(), 1.0)?;
    interpreted.invoke("load", &[])?;
    assert_eq!(interpreted.get("loading")?, HostValue::Bool(true));
    wait_for_file(|| {
        run_frame(renderer, interpreted.try_render()?.as_ref())?;
        Ok(interpreted.get("loaded")? == HostValue::Bool(true))
    })?;
    server.join().map_err(|_| "test image server panicked")??;
    assert_eq!(interpreted.get("load-events")?, HostValue::Int(1));
    let HostValue::TextureData2D(pixels) = interpreted.get("decoded-pixels")? else {
        return Err("missing Canvas image pixels".into());
    };
    assert_eq!((pixels.width(), pixels.height()), (8, 8));
    assert_eq!(pixels.pixel(0, 0), Color(0xfc886dff));
    let drawn = draw_canvas_at_scale(renderer, interpreted.try_render()?.as_ref(), 1.0)?;
    assert_ne!(drawn.rgba, blank.rgba);
    interpreted.invoke("unload", &[])?;
    assert_eq!(interpreted.get("loaded")?, HostValue::Bool(false));

    let bitmap_pixels: Vec<i64> = [
        0, 255, 0, 255, 255, 0, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255,
    ]
    .into_iter()
    .flat_map(|value| [value, value, value, 255])
    .collect();
    let grayscale_pixels: Vec<i64> = [
        127, 220, 76, 255, 255, 0, 127, 128, 0, 128, 128, 128, 128, 128, 128, 128, 128, 128,
    ]
    .into_iter()
    .flat_map(|value| [value, value, value, 255])
    .collect();
    let xrack_wbmp = std::fs::read(pixmaps.join("aot.WBMP"))?;
    let xrack_xbm = std::fs::read(pixmaps.join("aot.XBM"))?;
    let mut wide_wbmp = vec![0, 0, 0x81, 2, 1];
    wide_wbmp.extend([0xff; 16]);
    wide_wbmp.push(0x40);
    let mut wide_pixels = vec![255; 130 * 4];
    wide_pixels[128 * 4..128 * 4 + 3].fill(0);
    let xrack_xpm = std::fs::read(pixmaps.join("aot.XPM"))?;
    let images: &[(&str, &[u8], [i64; 2], &[i64])] = &[
        ("qt-export.pbm", QT_PBM, [9, 2], &bitmap_pixels),
        ("qt-export.pgm", QT_PGM, [9, 2], &grayscale_pixels),
        ("qt-export.wbmp", QT_WBMP, [9, 2], &bitmap_pixels),
        ("qt-export.xbm", QT_XBM, [9, 2], &bitmap_pixels),
        ("xrack-export.wbmp", &xrack_wbmp, [9, 2], &bitmap_pixels),
        ("xrack-export.xbm", &xrack_xbm, [9, 2], &bitmap_pixels),
        ("wide.wbmp", &wide_wbmp, [130, 1], &wide_pixels),
        (
            "qt-export.xpm",
            br##"/* XPM */
static char *dummy[]={
"3 1 3 1",
"a c None",
". c #800000",
"# c #0000ff",
".#a"};"##,
            [3, 1],
            &[128, 0, 0, 255, 0, 0, 255, 255, 0, 0, 0, 0],
        ),
        (
            "indexed.xpm",
            br##"/* XPM */
static const char *example[] = {
/* palette indices are two characters */
"4 1 4 2 0 0",
"   g Light Sky Blue",
"aa s symbol m black c #0f0",
"bb c NoNe",
"cc g4 #12345678",
"  aabbcc"};"##,
            [4, 1],
            &[135, 206, 250, 255, 0, 255, 0, 255, 0, 0, 0, 0, 18, 52, 86, 255],
        ),
        (
            "xrack-export.xpm",
            &xrack_xpm,
            [3, 1],
            &[128, 0, 0, 255, 0, 0, 255, 255, 0, 0, 0, 0],
        ),
        (
            "half-alpha.svg",
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"><rect width="2" height="2" fill="red" opacity=".5"/></svg>"#,
            [2, 2],
            &[255, 0, 0, 128, 255, 0, 0, 128, 255, 0, 0, 128, 255, 0, 0, 128],
        ),
        (
            "qt-reference.ppm",
            b"P6\n3 1\n255\n\xff\0\0\0\0\xff\0\0\0",
            [3, 1],
            &[255, 0, 0, 255, 0, 0, 255, 255, 0, 0, 0, 255],
        ),
    ];
    let mut check_image = |renderer: &mut Renderer,
                           source: String,
                           dimensions: [i64; 2],
                           expected: &[i64]|
     -> Result<(), Box<dyn std::error::Error>> {
        compiled.set_source(source.clone());
        interpreted.set("source", HostValue::String(source))?;
        compiled.invoke_load();
        wait_for_file(|| {
            run_frame(renderer, &compiled.render())?;
            assert!(!compiled.get_failed(), "{}", compiled.get_load_error());
            Ok(compiled.get_loaded())
        })?;
        let aot = compiled.get_decoded_pixels();
        interpreted.invoke("load", &[])?;
        wait_for_file(|| {
            run_frame(renderer, interpreted.try_render()?.as_ref())?;
            assert_eq!(
                interpreted.get("load-error")?,
                HostValue::String(String::new())
            );
            Ok(interpreted.get("loaded")? == HostValue::Bool(true))
        })?;
        let HostValue::TextureData2D(dynamic) = interpreted.get("decoded-pixels")? else {
            return Err("missing Canvas image pixels".into());
        };
        for pixels in [aot, dynamic] {
            assert_eq!([pixels.width(), pixels.height()], dimensions);
            assert_eq!(pixels.rgba_bytes().snapshot(), expected);
        }
        Ok(())
    };
    for &(filename, encoded, dimensions, expected) in images {
        let file = directory.path().join(filename);
        std::fs::write(&file, encoded)?;
        check_image(
            renderer,
            file.to_string_lossy().into_owned(),
            dimensions,
            expected,
        )?;
    }
    check_image(
        renderer,
        exported_png,
        [2, 1],
        &[255, 0, 0, 255, 255, 0, 0, 255],
    )?;
    check_image(
        renderer,
        "data:image/svg+xml;charset=utf-8,%3Csvg%20xmlns=%22http://www.w3.org/2000/svg%22%20width=%221%22%20height=%221%22%3E%3Crect%20width=%221%22%20height=%221%22%20fill=%22%2300ff00%22/%3E%3C/svg%3E#preview".into(),
        [1, 1],
        &[0, 255, 0, 255],
    )?;
    let malformed = directory.path().join("malformed.xpm");
    std::fs::write(
        &malformed,
        br##"/* XPM */
static const char *malformed[] = {"2 1 1 1", "a c #fff", "ab"};"##,
    )?;
    let short_xbm = directory.path().join("short.xbm");
    let short_wbmp = directory.path().join("short.wbmp");
    std::fs::write(
        &short_xbm,
        b"#define icon_width 9\n#define icon_height 1\nstatic char icon_bits[] = {0x5a};\n",
    )?;
    std::fs::write(&short_wbmp, b"\x00\x00\x09\x01\xff")?;
    for (path, error) in [
        (
            short_xbm.to_string_lossy().into_owned(),
            "truncated bitmap pixels",
        ),
        (
            short_wbmp.to_string_lossy().into_owned(),
            "truncated bitmap pixels",
        ),
        (
            malformed.to_string_lossy().into_owned(),
            "unknown XPM pixel symbol",
        ),
        (
            "data:image/png;base64".into(),
            "invalid Canvas image data URL",
        ),
    ] {
        compiled.set_source(path.clone());
        compiled.invoke_load();
        wait_for_file(|| {
            run_frame(renderer, &compiled.render())?;
            Ok(compiled.get_failed())
        })?;
        assert_eq!(compiled.get_load_error(), error);
        interpreted.set("source", HostValue::String(path))?;
        interpreted.invoke("load", &[])?;
        wait_for_file(|| {
            run_frame(renderer, interpreted.try_render()?.as_ref())?;
            Ok(interpreted.get("failed")? == HostValue::Bool(true))
        })?;
        assert_eq!(
            interpreted.get("load-error")?,
            HostValue::String(error.into())
        );
    }
    exercise_parallel_canvas_images(renderer, program, &sprite)?;
    exercise_canvas_http_cancellation(renderer, program)
}

fn accept_canvas_image_request(
    listener: std::net::TcpListener,
) -> std::io::Result<std::net::TcpStream> {
    let (mut connection, _) = listener.accept()?;
    connection.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
    let mut request = Vec::new();
    loop {
        let mut chunk = [0; 512];
        let count = connection.read(&mut chunk)?;
        request.extend_from_slice(&chunk[..count]);
        if count == 0 || request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
            break;
        }
    }
    Ok(connection)
}

fn serve_canvas_image(
    listener: std::net::TcpListener,
    sprite: &[u8],
    wait_before_response: impl FnOnce() -> std::io::Result<()>,
) -> std::io::Result<()> {
    let mut connection = accept_canvas_image_request(listener)?;
    wait_before_response()?;
    write!(
        connection,
        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        sprite.len()
    )?;
    connection.write_all(sprite)
}

fn exercise_canvas_http_cancellation(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let timeout = std::time::Duration::from_secs(3);
    let finish = |renderer: &mut Renderer, scene: &Node| {
        let snapshot = draw_canvas_at_scale(renderer, scene, 1.0)?;
        let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(scene.clone()));
        renderer.finish_canvas_frame(scene, &snapshot.layout);
        Ok::<_, String>(())
    };
    for interpreted in [false, true] {
        for body in [false, true] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
            let source = format!("http://{}/stalled.png", listener.local_addr()?);
            let (started, did_start) = std::sync::mpsc::sync_channel(1);
            let server = std::thread::spawn(move || {
                let mut connection = accept_canvas_image_request(listener)?;
                connection.set_read_timeout(Some(timeout))?;
                if body {
                    connection.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 8192\r\n\r\n\x89PNG\r\n\x1a\n")?;
                }
                started.send(()).map_err(std::io::Error::other)?;
                match connection.read(&mut [0]) {
                    Ok(0) => Ok(()),
                    Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => Ok(()),
                    Err(error) => Err(error),
                    Ok(_) => Err(std::io::Error::other(
                        "expected the Canvas HTTP peer to close",
                    )),
                }
            });
            if interpreted {
                let ui = program.create("CanvasFiles")?;
                ui.set("source", HostValue::String(source))?;
                ui.invoke("load", &[])?;
                finish(renderer, ui.try_render()?.as_ref())?;
                did_start.recv_timeout(timeout)?;
                assert_eq!(ui.get("loading")?, HostValue::Bool(true));
                ui.invoke("unload", &[])?;
                finish(renderer, ui.try_render()?.as_ref())?;
                assert_eq!(ui.get("loading")?, HostValue::Bool(false));
                assert_eq!(ui.get("load-events")?, HostValue::Int(0));
                assert_eq!(ui.get("load-errors")?, HostValue::Int(0));
            } else {
                let mut ui = CanvasFiles::new();
                ui.set_source(source);
                ui.invoke_load();
                finish(renderer, &ui.render())?;
                did_start.recv_timeout(timeout)?;
                assert!(ui.get_loading());
                ui.invoke_unload();
                finish(renderer, &ui.render())?;
                assert!(!ui.get_loading());
                assert_eq!(ui.get_load_events(), 0);
                assert_eq!(ui.get_load_errors(), 0);
            }
            server
                .join()
                .map_err(|_| "Canvas HTTP server panicked")?
                .map_err(|error| {
                    format!("unloading Canvas HTTP image (interpreted={interpreted}, body={body}): {error}")
                })?;
        }
    }
    Ok(())
}

fn exercise_parallel_canvas_images(
    renderer: &mut Renderer,
    program: &Program,
    sprite: &[u8],
) -> Result<(), Box<dyn std::error::Error>> {
    for interpreted in [false, true] {
        let slow_listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let fast_listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let slow = format!("http://{}/slow.png", slow_listener.local_addr()?);
        let fast = format!("http://{}/fast.png", fast_listener.local_addr()?);
        let (started, did_start) = std::sync::mpsc::sync_channel(1);
        let (release, released) = std::sync::mpsc::sync_channel(1);
        let served = sprite.to_vec();
        let slow_server = std::thread::spawn(move || {
            serve_canvas_image(slow_listener, &served, || {
                started.send(()).map_err(std::io::Error::other)?;
                released
                    .recv_timeout(std::time::Duration::from_secs(8))
                    .map_err(std::io::Error::other)
            })
        });
        let served = sprite.to_vec();
        let fast_server =
            std::thread::spawn(move || serve_canvas_image(fast_listener, &served, || Ok(())));
        let run_frame = |renderer: &mut Renderer, scene: &Node| {
            let snapshot = draw_canvas_at_scale(renderer, scene, 1.0)?;
            let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(scene.clone()));
            renderer.finish_canvas_frame(scene, &snapshot.layout);
            Ok::<_, String>(())
        };
        if interpreted {
            let ui = program.create("CanvasFiles")?;
            ui.set("source", HostValue::String(slow.clone()))?;
            ui.invoke("load", &[])?;
            ui.set("source", HostValue::String(fast))?;
            ui.invoke("load", &[])?;
            ui.invoke("export-format", &[HostValue::String("image/png".into())])?;
            wait_for_file(|| {
                run_frame(renderer, ui.try_render()?.as_ref())?;
                Ok(ui.get("loaded")? == HostValue::Bool(true)
                    && matches!(ui.get("data-url")?, HostValue::String(url) if url.starts_with("data:image/png;")))
            })?;
            did_start.recv_timeout(std::time::Duration::from_secs(2))?;
            assert_eq!(ui.get("load-events")?, HostValue::Int(1));
            ui.set("source", HostValue::String(slow))?;
            assert_eq!(ui.get("loading")?, HostValue::Bool(true));
            release.send(())?;
            wait_for_file(|| {
                run_frame(renderer, ui.try_render()?.as_ref())?;
                Ok(ui.get("loaded")? == HostValue::Bool(true))
            })?;
            assert_eq!(ui.get("load-events")?, HostValue::Int(2));
        } else {
            let mut ui = CanvasFiles::new();
            ui.set_source(slow.clone());
            ui.invoke_load();
            ui.set_source(fast);
            ui.invoke_load();
            ui.invoke_export_format("image/png".into());
            wait_for_file(|| {
                run_frame(renderer, &ui.render())?;
                Ok(ui.get_loaded() && ui.get_data_url().starts_with("data:image/png;"))
            })?;
            did_start.recv_timeout(std::time::Duration::from_secs(2))?;
            assert_eq!(ui.get_load_events(), 1);
            ui.set_source(slow);
            assert!(ui.get_loading());
            release.send(())?;
            wait_for_file(|| {
                run_frame(renderer, &ui.render())?;
                Ok(ui.get_loaded())
            })?;
            assert_eq!(ui.get_load_events(), 2);
        }
        slow_server
            .join()
            .map_err(|_| "slow Canvas image server panicked")??;
        fast_server
            .join()
            .map_err(|_| "fast Canvas image server panicked")??;
    }
    Ok(())
}

#[track_caller]
fn wait_for_file(
    mut frame: impl FnMut() -> Result<bool, Box<dyn std::error::Error>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        if frame()? {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    Err(format!(
        "Canvas file operation did not complete at {}",
        std::panic::Location::caller()
    )
    .into())
}

fn exercise_canvas_jobs(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = CanvasJobs::new();
    let interpreted = program.create("CanvasJobs")?;
    compiled.invoke_queue();
    interpreted.invoke("queue", &[])?;
    let input = Interaction::default();
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let layout = renderer.layout(scene, Size::new(64.0, 48.0));
        let now = std::time::Instant::now();
        let mut timers = TimerQueue::default();
        timers.sync(now, WindowEffects::collect(scene, &layout).timers());
        let delivery = timers
            .frame_deliveries(now)
            .pop()
            .ok_or("missing Canvas paint request")?;
        assert!(delivery.fire());
    }
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let snapshot = renderer.snapshot(scene, 64, 48, 1.0, &input)?;
        assert!(renderer.finish_canvas_frame(scene, &snapshot.layout));
    }
    assert_eq!(compiled.get_completed(), 0);
    assert_eq!(interpreted.get("completed")?, HostValue::Int(0));
    compiled.invoke_recolor();
    interpreted.invoke("recolor", &[])?;
    for index in 1..=4 {
        wait_for_file(|| {
            if compiled.get_completed() < index {
                let scene = compiled.render();
                let snapshot = renderer.snapshot(&scene, 64, 48, 1.0, &input)?;
                renderer.finish_canvas_frame(&scene, &snapshot.layout);
            }
            if interpreted.get("completed")? != HostValue::Int(index) {
                let scene = interpreted.try_render()?;
                let snapshot = renderer.snapshot(&scene, 64, 48, 1.0, &input)?;
                renderer.finish_canvas_frame(&scene, &snapshot.layout);
            }
            Ok(compiled.get_completed() == index
                && interpreted.get("completed")? == HostValue::Int(index))
        })?;
    }
    assert_eq!(compiled.get_painted_count(), 2);
    assert_eq!(interpreted.get("painted-count")?, HostValue::Int(2));
    assert_eq!(
        compiled
            .get_data()
            .image()
            .ok_or("missing readback")?
            .rgba(),
        &[255, 0, 0, 255, 255, 0, 0, 255]
    );
    let HostValue::TextureData2D(readback) = interpreted.get("data")? else {
        return Err("missing interpreted Canvas readback".into());
    };
    assert_eq!(
        readback.image().ok_or("invalid interpreted pixels")?.rgba(),
        &[255, 0, 0, 255, 255, 0, 0, 255]
    );
    assert!(
        compiled
            .get_png()
            .starts_with("data:image/png;base64,iVBORw0KGgo")
    );
    assert_eq!(
        interpreted.get("png")?,
        HostValue::String(compiled.get_png())
    );
    assert!(compiled.get_text_width().0 > 0.0);
    assert_eq!(
        interpreted.get("text-width")?,
        HostValue::Length(compiled.get_text_width())
    );
    assert!(!compiled.get_failure().is_empty());
    assert_eq!(
        interpreted.get("failure")?,
        HostValue::String(compiled.get_failure())
    );
    assert_eq!(compiled.get_sampled(), Color(0xff0000ff));
    assert_eq!(
        interpreted.get("sampled")?,
        HostValue::Color(Color(0xff0000ff))
    );
    assert_eq!(compiled.get_outside(), Color(0));
    assert_eq!(interpreted.get("outside")?, HostValue::Color(Color(0)));

    let directory = tempfile::tempdir()?;
    let aot_path = directory.path().join("compiled.png");
    let interpreted_path = directory.path().join("interpreted.png");
    compiled.invoke_save_to(aot_path.to_string_lossy().into_owned());
    interpreted.invoke(
        "save-to",
        &[HostValue::String(
            interpreted_path.to_string_lossy().into_owned(),
        )],
    )?;
    wait_for_file(|| {
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let snapshot = renderer.snapshot(scene, 64, 48, 1.0, &input)?;
            renderer.finish_canvas_frame(scene, &snapshot.layout);
        }
        Ok(compiled.get_saved() && interpreted.get("saved")? == HostValue::Bool(true))
    })?;
    assert!(compiled.get_saved());
    assert_eq!(interpreted.get("saved")?, HostValue::Bool(true));
    let png = std::fs::read(aot_path)?;
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(std::fs::read(interpreted_path)?, png);
    Ok(())
}

fn exercise_canvas_tiles(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = CanvasTileDemo::new();
    let input = Interaction::default();
    let draw = |renderer: &mut Renderer, node: &Node| renderer.snapshot(node, 64, 48, 1.0, &input);
    let before = renderer.canvas_tile_stats();
    let first = draw(renderer, &compiled.render())?;
    assert_eq!(first.pixel(4, 4), Some([255, 0, 0, 255]));
    assert_eq!(first.pixel(20, 4), Some([0, 0, 255, 255]));
    assert_eq!(first.pixel(36, 4), Some([255, 128, 0, 255]));
    assert_eq!(
        renderer.canvas_tile_stats().rasterized - before.rasterized,
        4
    );
    compiled.invoke_recolor();
    let changed = draw(renderer, &compiled.render())?;
    assert_eq!(changed.pixel(4, 4), Some([0, 255, 0, 255]));
    let after_edit = renderer.canvas_tile_stats();
    assert_eq!(after_edit.rasterized - before.rasterized, 5);
    compiled.set_location(Length(16.0));
    let scrolled = draw(renderer, &compiled.render())?;
    assert_eq!(scrolled.pixel(4, 4), Some([0, 0, 255, 255]));
    assert_eq!(scrolled.pixel(20, 4), Some([255, 128, 0, 255]));
    assert_eq!(
        renderer.canvas_tile_stats().rasterized,
        after_edit.rasterized
    );

    let interpreted = program.create("CanvasTileDemo")?;
    compiled.set_location(Length(80.0));
    compiled.invoke_capture_content();
    interpreted.set("location", HostValue::Length(Length(80.0)))?;
    interpreted.invoke("capture-content", &[])?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let frame = draw(renderer, scene)?;
        assert_eq!(frame.pixel(36, 4), Some([255, 255, 255, 255]));
        assert!(renderer.finish_canvas_frame(scene, &frame.layout));
    }
    wait_for_file(|| {
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let frame = draw(renderer, scene)?;
            renderer.finish_canvas_frame(scene, &frame.layout);
        }
        Ok(compiled.get_captured_color() == Color(0xff8000ff)
            && interpreted.get("captured-color")? == HostValue::Color(Color(0xff8000ff)))
    })?;
    assert_eq!(compiled.get_captured_color(), Color(0xff8000ff));
    assert_eq!(
        interpreted.get("captured-color")?,
        HostValue::Color(Color(0xff8000ff))
    );
    let threaded = program.create("CanvasTileDemo")?;
    threaded.set("threaded", HostValue::Bool(true))?;
    assert!(renderer.prepare_canvas_frame(threaded.try_render()?.as_ref()));
    let scene = threaded.try_render()?;
    let old = renderer.canvas_tile_stats();
    let cold = draw(renderer, &scene)?;
    assert_eq!(cold.pixel(36, 4), Some([255; 4]));
    assert!(renderer.needs_redraw());
    let ready = wait_for_canvas(renderer, &scene, old.background + 4, 1.0)?;
    assert_same_pixels(&ready.rgba, &first.rgba);
    assert_eq!(renderer.canvas_tile_stats().rasterized, old.rasterized);
    threaded.set("location", HostValue::Length(Length(16.0)))?;
    let threaded_scroll = draw(renderer, threaded.try_render()?.as_ref())?;
    assert!(!renderer.needs_redraw());
    assert_same_pixels(&threaded_scroll.rgba, &scrolled.rgba);
    Ok(())
}

fn exercise_canvas_alias_forwarding(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasAliasForwardingProbe::new();
    let interpreted = program.create("CanvasAliasForwardingProbe")?;
    let interaction = Interaction::default();
    for (tint, expected) in [
        (Color(0xff0000ff), [255, 0, 0, 255]),
        (Color(0x0000ffff), [0, 0, 255, 255]),
    ] {
        compiled.set_tint(tint);
        interpreted.set("tint", HostValue::Color(tint))?;
        let aot = renderer.snapshot(&compiled.render(), 48, 48, 1.0, &interaction)?;
        let ir = renderer.snapshot(
            interpreted.try_render()?.as_ref(),
            48,
            48,
            1.0,
            &interaction,
        )?;
        assert_same_pixels(&aot.rgba, &ir.rgba);
        for (x, y) in [(5, 5), (29, 5), (5, 29), (29, 29)] {
            assert_eq!(aot.pixel(x, y), Some(expected), "pixel ({x}, {y})");
        }
        for (x, y) in [(26, 2), (26, 26)] {
            assert_eq!(aot.pixel(x, y), Some([255; 4]), "child at ({x}, {y})");
        }
    }
    Ok(())
}

fn exercise_rectangular_tiles(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = canvas_effects_ui::CanvasRectangularTiles::new();
    let interpreted = program.create("CanvasRectangularTiles")?;
    let input = Interaction::default();
    let before = renderer.canvas_tile_stats();
    let aot = renderer.snapshot(&compiled.render(), 24, 16, 1.0, &input)?;
    assert_eq!(
        renderer.canvas_tile_stats().rasterized - before.rasterized,
        2
    );
    assert_eq!(aot.pixel(3, 3), Some([255, 0, 0, 255]));
    assert_eq!(aot.pixel(15, 11), Some([0, 0, 255, 255]));
    let dynamic = renderer.snapshot(interpreted.try_render()?.as_ref(), 24, 16, 1.0, &input)?;
    assert_same_pixels(&aot.rgba, &dynamic.rgba);

    let cached = renderer.canvas_tile_stats();
    compiled.set_view_x(Length(6.0));
    interpreted.set("view-x", HostValue::Length(Length(6.0)))?;
    let aot = renderer.snapshot(&compiled.render(), 24, 16, 1.0, &input)?;
    let dynamic = renderer.snapshot(interpreted.try_render()?.as_ref(), 24, 16, 1.0, &input)?;
    assert_same_pixels(&aot.rgba, &dynamic.rgba);
    assert_eq!(aot.pixel(3, 3), Some([255; 4]));
    assert_eq!(aot.pixel(9, 11), Some([0, 0, 255, 255]));
    assert_eq!(renderer.canvas_tile_stats().rasterized, cached.rasterized);
    assert_eq!(renderer.canvas_tile_stats().reused - cached.reused, 2);

    let aot = renderer.snapshot(&compiled.render(), 48, 32, 2.0, &input)?;
    let dynamic = renderer.snapshot(interpreted.try_render()?.as_ref(), 48, 32, 2.0, &input)?;
    assert_same_pixels(&aot.rgba, &dynamic.rgba);
    assert_eq!(aot.pixel(19, 23), Some([0, 0, 255, 255]));
    Ok(())
}

fn exercise_canvas_relative_paths(
    renderer: &mut Renderer,
) -> Result<(), Box<dyn std::error::Error>> {
    use std::rc::Rc;
    let directory = tempfile::tempdir()?;
    let runfiles = Runfiles::create()?;
    for (location, name) in [
        (
            "XRACK_CANVAS_PATHS_SOURCE",
            "examples/charts/canvas_paths.xr",
        ),
        (
            "XRACK_CANVAS_PATHS_LIBRARY",
            "examples/charts/canvas_paths/library.xr",
        ),
        (
            "XRACK_CANVAS_PATHS_RED",
            "examples/charts/canvas-path-color.xpm",
        ),
        (
            "XRACK_CANVAS_PATHS_GREEN",
            "examples/charts/canvas_paths/canvas-path-color.xpm",
        ),
        ("XRACK_CANVAS_PATHS_MODULE", "crates/xrack/ui/canvas.xr"),
    ] {
        let source = runfiles
            .rlocation(std::env::var(location)?)
            .ok_or("missing Canvas path fixture")?;
        let file = directory.path().join(name);
        std::fs::create_dir_all(file.parent().ok_or("fixture has no parent")?)?;
        std::fs::copy(source, file)?;
    }
    let source = directory.path().join("examples/charts/canvas_paths.xr");
    let output = directory.path().join("examples/charts/canvas_paths");
    let program = load_canvas_program(&source)?;
    let mut compiled = canvas_paths_ui::CanvasPathProbe::new();
    let interpreted = program.create("CanvasPathProbe")?;
    compiled.set_override_directory(output.to_string_lossy().into_owned());
    interpreted.set(
        "override-directory",
        HostValue::String(output.to_string_lossy().into_owned()),
    )?;
    compiled.invoke_load_all();
    interpreted.invoke("load-all", &[])?;
    let draw = |renderer: &mut Renderer, scene: Rc<Node>| -> Result<(), String> {
        let frame = renderer.snapshot(&scene, 64, 48, 1.0, &Interaction::default())?;
        let _scope = renderer.canvas_callback_scope(scene.clone());
        renderer.finish_canvas_frame(&scene, &frame.layout);
        Ok(())
    };
    let properties = [
        "direct-color",
        "inherited-color",
        "nested-color",
        "override-color",
    ];
    let compiled_colors = || {
        [
            compiled.get_direct_color(),
            compiled.get_inherited_color(),
            compiled.get_nested_color(),
            compiled.get_override_color(),
        ]
    };
    wait_for_file(|| {
        draw(renderer, Rc::new(compiled.render()))?;
        Ok(compiled_colors().iter().all(|color| *color != Color(0)))
    })
    .map_err(|error| {
        format!(
            "AOT relative Canvas images: {error}, {:?}",
            compiled_colors()
        )
    })?;
    wait_for_file(|| {
        draw(renderer, interpreted.try_render()?)?;
        for name in properties {
            if interpreted.get(name)? == HostValue::Color(Color(0)) {
                return Ok(false);
            }
        }
        Ok(true)
    })
    .map_err(|error| {
        format!(
            "interpreted relative Canvas images: {error}, {:?}",
            properties.map(|name| interpreted.get(name))
        )
    })?;
    let red = Color(0xff0000ff);
    let green = Color(0x00ff00ff);
    assert_eq!(compiled.get_direct_color(), red);
    assert_eq!(compiled.get_inherited_color(), red);
    assert_eq!(compiled.get_nested_color(), green);
    assert_eq!(compiled.get_override_color(), green);
    for (property, expected) in [
        ("direct-color", red),
        ("inherited-color", red),
        ("nested-color", green),
        ("override-color", green),
    ] {
        assert_eq!(
            interpreted.get(property)?,
            HostValue::Color(expected),
            "{property}"
        );
    }
    {
        let _scope = renderer.canvas_callback_scope(Rc::new(compiled.render()));
        compiled.invoke_save_override();
        assert!(compiled.get_saved());
    }
    let override_file =
        xrack_assets::decode_png(&std::fs::read(output.join("override #%25.png"))?)?;
    assert_eq!(override_file.size, [4, 4]);
    {
        let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
        interpreted.invoke("save-direct", &[])?;
    }
    assert_eq!(interpreted.get("saved")?, HostValue::Bool(true));
    wait_for_file(|| {
        draw(renderer, interpreted.try_render()?)?;
        Ok(interpreted.get("queued-save")? == HostValue::Bool(true))
    })
    .map_err(|error| format!("relative Canvas async save: {error}"))?;
    let folder = source.parent().ok_or("fixture has no directory")?;
    for file in ["sync #%25.png", "queued #%25.png"] {
        let image = xrack_assets::decode_png(&std::fs::read(folder.join(file))?)?;
        assert_eq!(image.size, [8, 8]);
        assert_eq!(&image.rgba[..4], &red.0.to_be_bytes());
    }
    Ok(())
}

fn exercise_canvas_url_aliases(renderer: &mut Renderer) -> Result<(), Box<dyn std::error::Error>> {
    let runfiles = Runfiles::create()?;
    let source = runfiles
        .rlocation(std::env::var("XRACK_CANVAS_PATHS_SOURCE")?)
        .ok_or("missing Canvas URL fixture")?;
    let image = runfiles
        .rlocation(std::env::var("XRACK_CANVAS_PATHS_GREEN")?)
        .ok_or("missing Canvas image fixture")?;
    let directory = tempfile::tempdir()?;
    std::fs::copy(image, directory.path().join("sample image.xpm"))?;
    let base = directory.path().to_string_lossy().into_owned();
    let program = load_canvas_program(&source)?;
    let interpreted = program.create("CanvasUrlAliasProbe")?;
    let mut compiled = canvas_paths_ui::CanvasUrlAliasProbe::new();
    compiled.set_directory(base.clone());
    interpreted.set("directory", HostValue::String(base))?;
    let draw = |renderer: &mut Renderer, scene: &Node| {
        let frame = renderer.snapshot(scene, 64, 48, 1.0, &Interaction::default())?;
        renderer.finish_canvas_frame(scene, &frame.layout);
        Ok::<_, String>(frame)
    };

    compiled.invoke_load_both();
    assert!(compiled.get_loading());
    wait_for_file(|| {
        draw(renderer, &compiled.render())?;
        Ok(compiled.get_loaded())
    })?;
    assert_eq!(compiled.get_loads(), 1);
    assert_eq!(compiled.get_completed_source(), "sample image.xpm");
    assert!(!compiled.get_loaded_query());
    compiled.invoke_paint_alias();
    assert_eq!(
        draw(renderer, &compiled.render())?.pixel(2, 2),
        Some([0, 255, 0, 255])
    );
    compiled.invoke_unload_alias();
    assert!(!compiled.get_loaded() && !compiled.get_loading());
    compiled.invoke_cancel_and_reload();
    wait_for_file(|| {
        draw(renderer, &compiled.render())?;
        Ok(compiled.get_loaded())
    })?;
    assert_eq!(compiled.get_loads(), 2);
    assert_eq!(
        compiled.get_completed_source(),
        "./sub/../%73ample%20image.xpm"
    );
    compiled.invoke_load_query();
    wait_for_file(|| {
        draw(renderer, &compiled.render())?;
        Ok(compiled.get_loaded_query())
    })?;
    assert_eq!(compiled.get_loads(), 3);
    assert_eq!(compiled.get_failures(), 0);

    interpreted.invoke("load-both", &[])?;
    assert_eq!(interpreted.get("loading")?, HostValue::Bool(true));
    wait_for_file(|| {
        draw(renderer, interpreted.try_render()?.as_ref())?;
        Ok(interpreted.get("loaded")? == HostValue::Bool(true))
    })?;
    assert_eq!(interpreted.get("loads")?, HostValue::Int(1));
    assert_eq!(
        interpreted.get("completed-source")?,
        HostValue::String("sample image.xpm".into())
    );
    assert_eq!(interpreted.get("loaded-query")?, HostValue::Bool(false));
    interpreted.invoke("paint-alias", &[])?;
    assert_eq!(
        draw(renderer, interpreted.try_render()?.as_ref())?.pixel(2, 2),
        Some([0, 255, 0, 255])
    );
    interpreted.invoke("unload-alias", &[])?;
    assert_eq!(interpreted.get("loaded")?, HostValue::Bool(false));
    assert_eq!(interpreted.get("loading")?, HostValue::Bool(false));
    interpreted.invoke("cancel-and-reload", &[])?;
    wait_for_file(|| {
        draw(renderer, interpreted.try_render()?.as_ref())?;
        Ok(interpreted.get("loaded")? == HostValue::Bool(true))
    })?;
    assert_eq!(interpreted.get("loads")?, HostValue::Int(2));
    assert_eq!(
        interpreted.get("completed-source")?,
        HostValue::String("./sub/../%73ample%20image.xpm".into())
    );
    interpreted.invoke("load-query", &[])?;
    wait_for_file(|| {
        draw(renderer, interpreted.try_render()?.as_ref())?;
        Ok(interpreted.get("loaded-query")? == HostValue::Bool(true))
    })?;
    assert_eq!(interpreted.get("loads")?, HostValue::Int(3));
    assert_eq!(interpreted.get("failures")?, HostValue::Int(0));
    Ok(())
}

fn exercise_threaded_surfaces(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let input = Interaction::default();
    let mut effects = CanvasEffects::new();
    let immediate = renderer.snapshot(&CanvasEffects::new().render(), 64, 48, 1.0, &input)?;
    effects.set_threaded(true);
    assert!(renderer.prepare_canvas_frame(&effects.render()));
    effects.invoke_request_paint();
    let scene = effects.render();
    let layout = renderer.layout(&scene, Size::new(64.0, 48.0));
    let now = std::time::Instant::now();
    let mut timers = TimerQueue::default();
    timers.sync(now, WindowEffects::collect(&scene, &layout).timers());
    assert!(
        timers
            .frame_deliveries(now)
            .pop()
            .ok_or("missing threaded paint request")?
            .fire()
    );
    let scene = effects.render();
    let before = renderer.canvas_tile_stats();
    let cold = renderer.snapshot(&scene, 64, 48, 1.0, &input)?;
    assert_eq!(cold.pixel(10, 10), Some([255; 4]));
    // The first frame reports the worker strategy before the raster is ready.
    assert!(renderer.finish_canvas_frame(&scene, &cold.layout));
    assert!(!renderer.finish_canvas_frame(&scene, &cold.layout));
    assert_eq!(effects.get_paints(), 0);
    assert_eq!(
        renderer
            .read_canvas_pixels(&scene, "drawing", [1, 1], [1, 1])?
            .pixel(0, 0),
        Color(0xcc8040ff)
    );
    let ready = wait_for_canvas(renderer, &scene, before.background + 1, 1.0)?;
    assert!(renderer.finish_canvas_frame(&scene, &ready.layout));
    assert_eq!(effects.get_paints(), 1);
    assert_same_pixels(&ready.rgba, &immediate.rgba);

    effects.invoke_add_clipped_eraser();
    let scene = effects.render();
    let before = renderer.canvas_tile_stats().background;
    let pending = draw_canvas_at_scale(renderer, &scene, 1.0)?;
    assert_same_pixels(&pending.rgba, &ready.rgba);
    let erased = wait_for_canvas(renderer, &scene, before + 1, 1.0)?;
    assert_eq!(erased.pixel(12, 12), Some([255; 4]));
    assert_eq!(erased.pixel(9, 9), Some([204, 128, 64, 255]));

    for (name, scale) in [
        ("CanvasEffects", 1.0),
        ("CanvasBrushes", 2.0),
        ("CanvasViewport", 1.0),
    ] {
        let reference = program.create(name)?;
        let interpreted = program.create(name)?;
        if name == "CanvasViewport" {
            for component in [&reference, &interpreted] {
                component.set("location", HostValue::Length(Length(1040.0)))?;
            }
        }
        let immediate = draw_canvas_at_scale(renderer, reference.try_render()?.as_ref(), scale)?;
        interpreted.set("threaded", HostValue::Bool(true))?;
        assert!(renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref()));
        let scene = interpreted.try_render()?;
        let before = renderer.canvas_tile_stats().background;
        let cold = draw_canvas_at_scale(renderer, &scene, scale)?;
        assert_ne!(cold.rgba, immediate.rgba, "{name} painted synchronously");
        let ready = wait_for_canvas(renderer, &scene, before + 1, scale)?;
        // The offscreen surface keeps float coverage until the final blend.
        let tolerance = u8::from(matches!(name, "CanvasBrushes" | "CanvasViewport"));
        let difference = ready
            .rgba
            .iter()
            .zip(&immediate.rgba)
            .enumerate()
            .find(|(_, (a, b))| a.abs_diff(**b) > tolerance);
        assert!(
            difference.is_none(),
            "{name} Canvas worker pixel mismatch: {difference:?}"
        );
    }
    Ok(())
}

fn draw_canvas_at_scale(
    renderer: &mut Renderer,
    scene: &Node,
    scale: f32,
) -> Result<Snapshot, String> {
    renderer.snapshot(
        scene,
        (64.0 * scale) as u32,
        (48.0 * scale) as u32,
        scale,
        &Interaction::default(),
    )
}

fn wait_for_canvas(
    renderer: &mut Renderer,
    scene: &Node,
    completed: u64,
    scale: f32,
) -> Result<Snapshot, String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        let snapshot = draw_canvas_at_scale(renderer, scene, scale)?;
        if renderer.canvas_tile_stats().background >= completed && !renderer.needs_redraw() {
            return Ok(snapshot);
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    Err(format!(
        "missing Canvas worker result {completed}: {:?}",
        renderer.canvas_tile_stats()
    ))
}

fn assert_same_pixels(actual: &[u8], expected: &[u8]) {
    assert_eq!(actual.len(), expected.len());
    let difference = actual
        .iter()
        .zip(expected)
        .enumerate()
        .find(|(_, (a, b))| a != b);
    assert!(
        difference.is_none(),
        "Canvas worker pixel mismatch: {difference:?}"
    );
}

fn exercise_fine_drawing(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = CanvasFineDrawing::new();
    let interpreted = program.create("CanvasFineDrawing")?;
    for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
        let frame = draw_canvas_at_scale(renderer, scene, 1.0)?;
        assert!(renderer.finish_canvas_frame(scene, &frame.layout));
        assert!(!renderer.finish_canvas_frame(scene, &frame.layout));
    }
    compiled.invoke_add_geometry();
    interpreted.invoke("add-geometry", &[])?;
    let comp_scene = compiled.render();
    let interp_scene = interpreted.try_render()?;
    let comp = draw_canvas_at_scale(renderer, &comp_scene, 1.0)?;
    let interp = draw_canvas_at_scale(renderer, &interp_scene, 1.0)?;
    assert_same_pixels(&comp.rgba, &interp.rgba);
    assert_eq!(comp.pixel(13, 5), Some([255, 0, 0, 255]));
    assert_eq!(comp.pixel(2, 5), Some([255; 4]));
    assert_eq!(comp.pixel(32, 8), Some([0, 170, 0, 255]));
    assert_eq!(comp.pixel(27, 3), Some([255; 4]));
    assert_eq!(comp.pixel(4, 14), Some([255; 4]));
    assert_eq!(comp.pixel(5, 14), Some([0, 255, 0, 255]));
    assert_eq!(comp.pixel(6, 14), Some([255; 4]));
    let left = comp.pixel(4, 24).ok_or("missing left gradient")?;
    assert!(
        left[0].abs_diff(237) <= 1 && left[2].abs_diff(18) <= 1,
        "{left:?}"
    );
    let shared = comp.pixel(32, 24).ok_or("missing right gradient")?;
    assert!(
        shared[0].abs_diff(126) <= 1 && shared[2].abs_diff(129) <= 1,
        "{shared:?}"
    );
    assert_ne!(comp.pixel(48, 24), comp.pixel(59, 30));
    assert!(comp.pixel(4, 35).ok_or("missing gradient stroke")?[0] > 225);
    assert!(comp.pixel(56, 35).ok_or("missing gradient stroke")?[2] > 215);
    assert_eq!(comp.pixel(2, 42), comp.pixel(10, 42));
    assert_ne!(comp.pixel(2, 42), Some([255; 4]));
    assert!((40..48).any(|y| (47..54).any(|x| {
        comp.pixel(x, y)
            .is_some_and(|pixel| pixel[2] > pixel[0] && pixel[0] > pixel[1])
    })));
    assert!(renderer.finish_canvas_frame(&comp_scene, &comp.layout));
    assert!(renderer.finish_canvas_frame(&interp_scene, &interp.layout));
    assert_eq!(compiled.get_paints(), 2);
    assert_eq!(interpreted.get("paints")?, HostValue::Int(2));

    compiled.invoke_queue_frames();
    interpreted.invoke("queue-frames", &[])?;
    for expected in [908, 90811] {
        for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
            let layout = renderer.layout(scene, Size::new(64.0, 48.0));
            let now = std::time::Instant::now();
            let mut timers = TimerQueue::default();
            timers.sync(now, WindowEffects::collect(scene, &layout).timers());
            assert!(
                timers
                    .frame_deliveries(now)
                    .pop()
                    .ok_or("missing Canvas frame request")?
                    .fire()
            );
        }
        assert_eq!(compiled.get_frames(), expected);
        assert_eq!(interpreted.get("frames")?, HostValue::Int(expected));
    }
    Ok(())
}

fn exercise_canvas_large_viewport(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    const DISTANT_SAMPLE: i64 = 150_000_008;
    let reference = canvas_effects_ui::CanvasLargeViewportProbe::new();
    for scale in [1.0, 1.25] {
        let expected = draw_canvas_at_scale(renderer, &reference.render(), scale)?;
        assert!(
            expected
                .rgba
                .chunks_exact(4)
                .any(|pixel| pixel == [255, 0, 0, 255]),
            "the reference must contain the rectangle"
        );
        for origin in [1_048_560_i64, 100_000_004] {
            for (tile, threaded) in [(0.0, false), (12.0, false), (12.0, true)] {
                let mut compiled = canvas_effects_ui::CanvasLargeViewportProbe::new();
                let interpreted = program.create("CanvasLargeViewportProbe")?;
                compiled.set_location(Length(origin as f64));
                interpreted.set("location", HostValue::Length(Length(origin as f64)))?;
                compiled.set_tiles(Length(tile));
                compiled.set_threaded(threaded);
                interpreted.set("tiles", HostValue::Length(Length(tile)))?;
                interpreted.set("threaded", HostValue::Bool(threaded))?;
                renderer.prepare_canvas_frame(&compiled.render());
                renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref());
                let before = renderer.canvas_tile_stats();
                let mut aot_pixels: Option<Vec<u8>> = None;
                for scene in [&compiled.render(), interpreted.try_render()?.as_ref()] {
                    let actual = if threaded {
                        wait_for_canvas(renderer, scene, before.background, scale)?
                    } else {
                        draw_canvas_at_scale(renderer, scene, scale)?
                    };
                    if let Some(first) = &aot_pixels {
                        assert_same_pixels(first, &actual.rgba);
                    }
                    if tile > 0.0 && scale != 1.0 {
                        // Intermediate textures can change edge coverage by one step.
                        let mismatch = actual
                            .rgba
                            .iter()
                            .zip(&expected.rgba)
                            .enumerate()
                            .find(|(_, (actual, expected))| actual.abs_diff(**expected) > 1);
                        assert!(
                            mismatch.is_none(),
                            "large tiled Canvas at {scale}x: {mismatch:?}"
                        );
                    } else {
                        assert_same_pixels(&actual.rgba, &expected.rgba);
                    }
                    aot_pixels = Some(actual.rgba);
                }
                let after = renderer.canvas_tile_stats();
                if threaded {
                    assert!(
                        after.background > before.background,
                        "worker did not rasterize at {scale}x"
                    );
                } else if tile > 0.0 {
                    assert!(after.rasterized > before.rasterized);
                }
                if threaded && scale == 1.0 {
                    for (x, expected) in [
                        (origin + 7, Color(0xff0000ff)),
                        (DISTANT_SAMPLE, Color(0xbf20c0ff)),
                    ] {
                        {
                            let _scope =
                                renderer.canvas_callback_scope(std::rc::Rc::new(compiled.render()));
                            compiled.invoke_sample(x);
                        }
                        {
                            let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
                            interpreted.invoke("sample", &[HostValue::Int(x)])?;
                        }
                        assert_eq!(
                            compiled.get_content_sample(),
                            expected,
                            "content crop at {x}"
                        );
                        assert_eq!(
                            interpreted.get("content-sample")?,
                            HostValue::Color(expected)
                        );
                        assert_eq!(compiled.get_viewport_sample(), Color(0xff0000ff));
                        assert_eq!(
                            interpreted.get("viewport-sample")?,
                            HostValue::Color(Color(0xff0000ff))
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

fn exercise_complex_tiles(
    renderer: &mut Renderer,
    program: &Program,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut compiled = CanvasEffects::new();
    let interpreted = program.create("CanvasEffects")?;
    let mut reference_ui = CanvasEffects::new();
    let reference = draw_canvas_at_scale(renderer, &reference_ui.render(), 1.0)?;
    compiled.set_tiles(Length(16.0));
    compiled.set_cooperative(true);
    assert!(renderer.prepare_canvas_frame(&compiled.render()));
    let before = renderer.canvas_tile_stats();
    let scene = compiled.render();
    let tiled = draw_canvas_at_scale(renderer, &scene, 1.0)?;
    assert_same_pixels(&tiled.rgba, &reference.rgba);
    let after = renderer.canvas_tile_stats();
    assert!(after.rasterized > before.rasterized + 1);
    let reused = draw_canvas_at_scale(renderer, &scene, 1.0)?;
    assert_same_pixels(&reused.rgba, &reference.rgba);
    assert_eq!(renderer.canvas_tile_stats().rasterized, after.rasterized);

    compiled.invoke_add_small_mark();
    let updated = draw_canvas_at_scale(renderer, &compiled.render(), 1.0)?;
    assert_eq!(updated.pixel(5, 5), Some([0, 255, 255, 255]));
    let delta = renderer.canvas_tile_stats().rasterized - after.rasterized;
    assert!(
        delta > 0 && delta < after.rasterized - before.rasterized,
        "rebuilt {delta} complex tiles"
    );
    reference_ui.invoke_add_small_mark();
    let updated_reference = draw_canvas_at_scale(renderer, &reference_ui.render(), 1.0)?;
    assert_same_pixels(&updated.rgba, &updated_reference.rgba);

    interpreted.set("tiles", HostValue::Length(Length(16.0)))?;
    interpreted.set("threaded", HostValue::Bool(true))?;
    assert!(renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref()));
    let scene = interpreted.try_render()?;
    let before = renderer.canvas_tile_stats();
    let ready = wait_for_canvas(renderer, &scene, before.background + 2, 1.0)?;
    assert_same_pixels(&ready.rgba, &reference.rgba);
    assert_eq!(renderer.canvas_tile_stats().rasterized, before.rasterized);

    let mut blurred_reference = CanvasEffects::new();
    blurred_reference.set_shadow_blur(Length(4.0));
    let full = draw_canvas_at_scale(renderer, &blurred_reference.render(), 1.0)?;
    let mut blurred = CanvasEffects::new();
    blurred.set_shadow_blur(Length(4.0));
    blurred.set_tiles(Length(16.0));
    blurred.set_cooperative(true);
    assert!(renderer.prepare_canvas_frame(&blurred.render()));
    let before = renderer.canvas_tile_stats();
    let tiled = draw_canvas_at_scale(renderer, &blurred.render(), 1.0)?;
    let mismatch = tiled
        .rgba
        .iter()
        .zip(&full.rgba)
        .enumerate()
        .find(|(_, (a, b))| a.abs_diff(**b) > 1);
    assert!(mismatch.is_none(), "blur across a tile edge: {mismatch:?}");
    assert!(renderer.canvas_tile_stats().rasterized > before.rasterized + 1);
    Ok(())
}
