use canvas_clear_ui::{
    CanvasClearProbe, CanvasClippedCompositeProbe, CanvasCompoundPathProbe, CanvasCoverageProbe,
    CanvasDisplacedShadowProbe, CanvasImageTransformProbe, CanvasOversizedInkProbe,
    CanvasPathRebaseProbe, CanvasPorterDuffProbe, CanvasProjectedPathProbe,
    CanvasRasterizationProbe, CanvasRectangleTransformProbe, CanvasSharpShadowAuditProbe,
    CanvasSharpShadowProbe, CanvasSharpShadowReference, CanvasTransformedArcProbe,
    CanvasTransformedPaintProbe, CanvasVariableCoverageProbe, CanvasWideCurveProbe,
    CanvasWideStrokeProbe,
};
use xrack_interpreter::{Instance, load_mlir};
use xrack_layout::Interaction;
use xrack_renderer_femtovg::{Renderer, Snapshot};
use xrack_runtime::Node;

#[test]
fn clear_uses_geometry_for_transparent_canvas_paths() -> Result<(), Box<dyn std::error::Error>> {
    let compiled =
        xrack_compiler::compile(include_str!("canvas_clear.xr"), "tests/canvas_clear.xr")?;
    let interpreted = load_mlir(&compiled.mlir)?.create("CanvasClearProbe")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    let aot = renderer.snapshot(&CanvasClearProbe::new().render(), 80, 40, 1.0, &input)?;
    let dynamic = renderer.snapshot(interpreted.try_render()?.as_ref(), 80, 40, 1.0, &input)?;
    assert_eq!(aot.rgba, dynamic.rgba);

    let red = Some([255, 0, 0, 255]);
    let white = Some([255; 4]);
    assert_eq!(aot.pixel(16, 16), white, "transparent ellipse");
    assert_eq!(aot.pixel(8, 8), red, "outside the ellipse");
    assert_eq!(aot.pixel(36, 16), white, "inside the clipped path");
    assert_eq!(aot.pixel(44, 16), red, "outside the clip");
    assert_eq!(aot.pixel(57, 16), white, "transparent stroke");
    assert_eq!(aot.pixel(64, 16), red, "stroke-only interior");
    Ok(())
}

#[test]
fn bitmap_clear_and_curved_copy_respect_geometry_coverage() -> Result<(), Box<dyn std::error::Error>>
{
    let compiled =
        xrack_compiler::compile(include_str!("canvas_clear.xr"), "tests/canvas_clear.xr")?;
    let interpreted = load_mlir(&compiled.mlir)?.create("CanvasCoverageProbe")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    let aot = renderer.snapshot(&CanvasCoverageProbe::new().render(), 112, 40, 1.0, &input)?;
    let dynamic = renderer.snapshot(interpreted.try_render()?.as_ref(), 112, 40, 1.0, &input)?;
    assert_eq!(aot.rgba, dynamic.rgba);

    let red = Some([255, 0, 0, 255]);
    let white = Some([255; 4]);
    assert_eq!(aot.pixel(16, 16), white, "transparent bitmap Clear");
    assert_eq!(aot.pixel(7, 16), red, "outside the bitmap");
    assert_eq!(aot.pixel(36, 16), red, "outside the valid source region");
    assert_eq!(aot.pixel(44, 16), white, "inside the valid source region");
    assert_eq!(aot.pixel(65, 16), Some([0, 0, 255, 255]));
    let mut has_fractional_edge = false;
    for y in 6..29 {
        for x in 55..78 {
            let [red, green, blue, alpha] = aot.pixel(x, y).ok_or("missing ellipse pixel")?;
            assert_eq!(
                green, 0,
                "ellipse edge leaked the white background at {x},{y}"
            );
            assert_eq!(alpha, 255);
            assert!((u16::from(red) + u16::from(blue)).abs_diff(255) <= 1);
            has_fractional_edge |= red > 0 && blue > 0;
        }
    }
    assert!(
        has_fractional_edge,
        "the ellipse's antialiasing must be preserved"
    );
    assert_eq!(aot.pixel(90, 16), white, "transparent bitmap Copy");
    assert_eq!(
        aot.pixel(84, 16),
        red,
        "Copy must preserve uncovered pixels"
    );
    Ok(())
}

#[test]
fn curved_porter_duff_modes_preserve_coverage_and_shadow_order()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled =
        xrack_compiler::compile(include_str!("canvas_clear.xr"), "tests/canvas_clear.xr")?;
    let interpreted = load_mlir(&compiled.mlir)?.create("CanvasPorterDuffProbe")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    let aot = renderer.snapshot(&CanvasPorterDuffProbe::new().render(), 336, 32, 1.0, &input)?;
    let dynamic = renderer.snapshot(interpreted.try_render()?.as_ref(), 336, 32, 1.0, &input)?;
    assert_eq!(aot.rgba, dynamic.rgba);

    let pixel =
        |panel: u32, x: u32, y: u32| aot.pixel(panel * 28 + x, y).ok_or("missing blend pixel");
    let close = |actual: [u8; 4], expected: [u8; 4], context: &str, x, y| {
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 1),
            "{context} at {x},{y}: {actual:?} vs {expected:?}",
        );
    };
    let mut antialiased = false;
    for y in 0..32 {
        for x in 0..28 {
            let source_in = pixel(0, x, y)?;
            assert_eq!(
                source_in[1], 0,
                "SourceIn leaked the white background at {x},{y}"
            );
            antialiased |= source_in[0] > 0 && source_in[2] > 0;
            close(
                pixel(1, x, y)?,
                pixel(4, x, y)?,
                "SourceOut matches Clear on opaque red",
                x,
                y,
            );
            for (panel, mode) in [(2, "DestinationIn"), (3, "DestinationAtop")] {
                close(pixel(panel, x, y)?, [255, 0, 0, 255], mode, x, y);
            }
            close(
                pixel(5, x, y)?,
                pixel(6, x, y)?,
                "offscreen Copy shadow",
                x,
                y,
            );
            let half = pixel(4, x, y)?[1].div_ceil(2);
            close(
                pixel(7, x, y)?,
                [255, half, half, 255],
                "translucent DestinationIn",
                x,
                y,
            );
            close(
                pixel(8, x, y)?,
                pixel(9, x, y)?,
                "visible Copy shadow before foreground",
                x,
                y,
            );
        }
    }
    assert!(antialiased);
    assert_eq!(pixel(0, 13, 16)?, [0, 0, 255, 255]);
    close(
        pixel(10, 13, 16)?,
        [127, 127, 255, 255],
        "SourceIn uses destination alpha",
        13,
        16,
    );
    close(
        pixel(11, 13, 16)?,
        [128, 128, 255, 255],
        "SourceOut uses destination alpha",
        13,
        16,
    );
    Ok(())
}

#[test]
fn variable_alpha_canvas_blends_and_shadows_preserve_coverage()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled =
        xrack_compiler::compile(include_str!("canvas_clear.xr"), "tests/canvas_clear.xr")?;
    let interpreted = load_mlir(&compiled.mlir)?.create("CanvasVariableCoverageProbe")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    let aot = renderer.snapshot(
        &CanvasVariableCoverageProbe::new().render(),
        336,
        124,
        1.0,
        &input,
    )?;
    let dynamic = renderer.snapshot(interpreted.try_render()?.as_ref(), 336, 124, 1.0, &input)?;
    assert_eq!(aot.rgba, dynamic.rgba);
    let sample =
        |column: u32, y: u32, x: u32| aot.pixel(column * 28 + x, y).ok_or("missing blend pixel");
    let close = |actual: [u8; 4], expected: [u8; 4], context: &str, x, y| {
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 3),
            "{context} at {x},{y}: {actual:?} vs {expected:?}",
        );
    };
    let rgba = |values: [f32; 3]| {
        let [red, green, blue] = values.map(|value| value.round().clamp(0.0, 255.0) as u8);
        [red, green, blue, 255]
    };
    let red = [255, 0, 0, 255];

    for row in [0, 32] {
        for y in row..row + 32 {
            for x in 0..28 {
                let clear = sample(0, y, x)?;
                let coverage = f32::from(clear[1]);
                let blue = f32::from(sample(1, y, x)?[2]);
                let alpha = f32::from(255 - sample(2, y, x)?[0]);
                let fade = coverage - alpha;
                let source_in = rgba([255.0 - alpha, fade, blue + fade]);
                close(sample(3, y, x)?, source_in, "SourceIn", x, y);
                close(sample(4, y, x)?, clear, "SourceOut", x, y);
                let dst = rgba([255.0, fade, fade]);
                close(sample(5, y, x)?, dst, "DestinationIn", x, y);
                close(sample(6, y, x)?, dst, "DestinationAtop", x, y);
                close(sample(7, y, x)?, source_in, "Copy", x, y);
                if row == 0 {
                    // Keep the reference destination's original alpha when
                    // building the Porter-Duff term, even at fractional C.
                    let dst_alpha = 128.0 / 255.0;
                    let source_in_alpha = alpha * dst_alpha;
                    let source_out_alpha = alpha * (1.0 - dst_alpha);
                    close(
                        sample(9, y, x)?,
                        rgba([
                            255.0 - source_in_alpha,
                            255.0 - (255.0 - coverage) * dst_alpha - source_in_alpha,
                            255.0 - (255.0 - coverage) * dst_alpha - source_in_alpha
                                + blue * dst_alpha,
                        ]),
                        "SourceIn over translucent red",
                        x,
                        y,
                    );
                    close(
                        sample(10, y, x)?,
                        rgba([
                            255.0 - source_out_alpha,
                            255.0 - (255.0 - coverage) * dst_alpha - source_out_alpha,
                            255.0 - (255.0 - coverage) * dst_alpha - source_out_alpha
                                + blue * (1.0 - dst_alpha),
                        ]),
                        "SourceOut over translucent red",
                        x,
                        y,
                    );
                    close(
                        sample(11, y, x)?,
                        rgba([
                            255.0 - source_out_alpha,
                            255.0 - (255.0 - coverage) * dst_alpha - alpha,
                            255.0 - (255.0 - coverage) * dst_alpha - alpha
                                + blue * (1.0 - dst_alpha),
                        ]),
                        "DestinationAtop over translucent red",
                        x,
                        y,
                    );
                } else {
                    close(
                        sample(8, y, x)?,
                        source_in,
                        "offscreen gradient shadow",
                        x,
                        y,
                    );
                    close(
                        sample(9, y, x)?,
                        sample(10, y, x)?,
                        "opaque gradient Copy and SourceIn",
                        x,
                        y,
                    );
                    close(
                        sample(11, y, x)?,
                        if x < 13 { source_in } else { red },
                        "clip constrains only the requested half",
                        x,
                        y,
                    );
                }
            }
        }
    }
    let color = sample(9, 48, 13)?;
    assert_eq!(color[0], 0);
    assert!(color[1] > 100 && color[2] > 100);

    for y in 64..124 {
        for x in 0..28 {
            close(
                sample(1, y, x)?,
                sample(0, y, x)?,
                "offscreen blurred Copy",
                x,
                y,
            );
            close(
                sample(2, y, x)?,
                red,
                "offscreen blurred DestinationIn",
                x,
                y,
            );
            close(
                sample(3, y, x)?,
                sample(4, y, x)?,
                "visible blurred Copy",
                x,
                y,
            );
            let expected = if y >= 94 {
                let ink = sample(6, y - 30, x)?;
                // The black shadow covers the red backdrop in proportion
                // to the opacity of the paint casting it.
                [ink[1], 0, 0, 255]
            } else {
                sample(6, y, x)?
            };
            if y >= 94 {
                assert_eq!(sample(7, y, x)?, red, "transparent ink casts no shadow");
            }
            if y < 94 || sample(0, y - 30, x)? == [0, 0, 255, 255] {
                close(sample(5, y, x)?, expected, "visible gradient shadow", x, y);
            }
        }
    }
    assert!(sample(3, 110, 13)?[0] < 10);
    Ok(())
}

#[test]
fn canvas_tiles_and_clips_preserve_device_coverage() -> Result<(), Box<dyn std::error::Error>> {
    let compiled =
        xrack_compiler::compile(include_str!("canvas_clear.xr"), "tests/canvas_clear.xr")?;
    let program = load_mlir(&compiled.mlir)?;
    let tiled = program.create("CanvasRasterizationProbe")?;
    let clipped = program.create("CanvasClippedCompositeProbe")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let app = CanvasRasterizationProbe::new();
    for scale in [1.25, 2.0] {
        let before = renderer.canvas_tile_stats();
        let frame =
            snapshot_canvas_raster(&mut renderer, &app.render(), &tiled, [192, 192], scale)?;
        let after = renderer.canvas_tile_stats();
        assert!(
            after.rasterized > before.rasterized,
            "tiles not used at {scale}"
        );
        let width = (96.0 * scale) as u32;
        let midpoint = (48.0 * scale) as u32;
        let center = ((64.0 + 30.0) * scale) as u32;
        assert_eq!(frame.pixel(midpoint, center), Some([255; 4]));
        assert_ne!(
            frame.pixel(midpoint, center - (64.0 * scale) as u32),
            Some([255; 4])
        );
        for y in 0..frame.height {
            for x in 0..width {
                let sample = frame.pixel(x + width, y).ok_or("missing tile")?;
                let direct = frame.pixel(x, y).ok_or("missing direct draw")?;
                assert_pixel_close(sample, direct, "aligned tiles", x, y);
            }
        }
    }

    let app = CanvasClippedCompositeProbe::new();
    for scale in [1.0, 1.25, 2.0] {
        let frame =
            snapshot_canvas_raster(&mut renderer, &app.render(), &clipped, [768, 192], scale)?;
        let width = (96.0 * scale) as u32;
        let pixel = |column: u32, x, y| {
            frame
                .pixel(column * width + x, y)
                .ok_or("missing clip pixel")
        };
        for y in 0..frame.height {
            for x in 0..width {
                let coverage = pixel(0, x, y)?;
                let black = pixel(1, x, y)?;
                let white = pixel(2, x, y)?;
                let alpha = 255 - i32::from(white[0]) + i32::from(black[0]);
                let exposed = i32::from(coverage[1]) - alpha;
                let source_in = [
                    255 - alpha + i32::from(black[0]),
                    exposed + i32::from(black[1]),
                    exposed + i32::from(black[2]),
                    255,
                ]
                .map(|value| value.clamp(0, 255) as u8);
                let destination_in =
                    [255, exposed, exposed, 255].map(|value| value.clamp(0, 255) as u8);
                for (column, expected, label) in [
                    (3, source_in, "clipped Copy"),
                    (4, source_in, "clipped SourceIn"),
                    (5, destination_in, "clipped DestinationIn"),
                    (6, destination_in, "clipped DestinationAtop"),
                    (7, coverage, "clipped SourceOut"),
                ] {
                    assert_pixel_close(pixel(column, x, y)?, expected, label, x, y);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_sharp_shadow_rasterizes_at_its_transformed_offset()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled =
        xrack_compiler::compile(include_str!("canvas_clear.xr"), "tests/canvas_clear.xr")?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let reference = snapshot_canvas_raster(
        &mut renderer,
        &CanvasSharpShadowReference::new().render(),
        &program.create("CanvasSharpShadowReference")?,
        [96, 64],
        1.0,
    )?;
    assert!(reference.pixel(80, 31).is_some_and(|pixel| pixel[0] < 24));
    let shadow = snapshot_canvas_raster(
        &mut renderer,
        &CanvasSharpShadowProbe::new().render(),
        &program.create("CanvasSharpShadowProbe")?,
        [96, 64],
        1.0,
    )?;
    assert_canvas_pixels(&shadow, &reference.rgba, "transformed sharp shadow");
    Ok(())
}

fn snapshot_canvas_raster(
    renderer: &mut Renderer,
    scene: &Node,
    interpreted: &Instance,
    size: [u32; 2],
    scale: f32,
) -> Result<Snapshot, Box<dyn std::error::Error>> {
    let [width, height] = size.map(|edge| (edge as f32 * scale).round() as u32);
    let input = Interaction::default();
    let aot = renderer.snapshot(scene, width, height, scale, &input)?;
    let dynamic = renderer.snapshot(
        interpreted.try_render()?.as_ref(),
        width,
        height,
        scale,
        &input,
    )?;
    assert_eq!(aot.rgba, dynamic.rgba);
    Ok(aot)
}

fn assert_canvas_pixels(actual: &Snapshot, expected: &[u8], label: &str) {
    assert_eq!(actual.rgba.len(), expected.len());
    for (index, (actual, expected)) in actual
        .rgba
        .chunks_exact(4)
        .zip(expected.chunks_exact(4))
        .enumerate()
    {
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(*b) <= 3),
            "{label} at pixel {index}: {actual:?} vs {expected:?}",
        );
    }
}

fn assert_pixel_close(actual: [u8; 4], expected: [u8; 4], label: &str, x: u32, y: u32) {
    assert!(
        actual
            .into_iter()
            .zip(expected)
            .all(|(a, b)| a.abs_diff(b) <= 3),
        "{label} at ({x}, {y}): {actual:?} vs {expected:?}",
    );
}

#[test]
fn canvas_sharp_shadows_use_displaced_geometry_and_ignore_inactive_shadows()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled =
        xrack_compiler::compile(include_str!("canvas_clear.xr"), "tests/canvas_clear.xr")?;
    let interpreted = load_mlir(&compiled.mlir)?.create("CanvasSharpShadowAuditProbe")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let scene = CanvasSharpShadowAuditProbe::new().render();
    for scale in [1.0, 1.25] {
        let frame = snapshot_canvas_raster(&mut renderer, &scene, &interpreted, [192, 448], scale)?;
        let panel = (96.0 * scale) as u32;
        for y in 0..frame.height {
            for x in 0..panel {
                let shadow = frame.pixel(x, y).ok_or("missing Canvas shadow")?;
                let reference = frame
                    .pixel(x + panel, y)
                    .ok_or("missing shadow reference")?;
                assert_pixel_close(shadow, reference, "sharp shadow", x, y);
            }
        }
        // The first and third rows cast shadows from sources wholly outside
        // their Canvas. Check that the reference actually contains their ink.
        for y in [23.0, 151.0] {
            let pixel = frame
                .pixel(panel + (22.0 * scale) as u32, (y * scale) as u32)
                .ok_or("missing visible shadow")?;
            assert!(pixel[0] < 26, "offscreen caster at {scale}: {pixel:?}");
        }
    }
    Ok(())
}

#[test]
fn canvas_shadows_can_enter_the_viewport_when_ink_bounds_are_unknown()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled =
        xrack_compiler::compile(include_str!("canvas_clear.xr"), "tests/canvas_clear.xr")?;
    let interpreted = load_mlir(&compiled.mlir)?.create("CanvasDisplacedShadowProbe")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let scene = CanvasDisplacedShadowProbe::new().render();
    for scale in [1.0, 1.25] {
        let frame = snapshot_canvas_raster(&mut renderer, &scene, &interpreted, [192, 256], scale)?;
        let panel = (96.0 * scale) as u32;
        let row = (64.0 * scale) as u32;
        let mut filled_pixels = [0; 4];
        for y in 0..frame.height {
            for x in 0..panel {
                let actual = frame.pixel(x, y).ok_or("missing shadow pixel")?;
                let expected = frame
                    .pixel(x + panel, y)
                    .ok_or("missing shadow reference")?;
                assert_pixel_close(actual, expected, "offscreen shadow", x, y);
                if expected[0] < 26 {
                    filled_pixels[(y / row) as usize] += 1;
                }
            }
        }
        assert!(
            filled_pixels.iter().all(|count| *count >= 20),
            "{filled_pixels:?}"
        );
    }
    Ok(())
}

#[test]
fn canvas_paths_survive_small_invertible_transforms() -> Result<(), Box<dyn std::error::Error>> {
    let compiled =
        xrack_compiler::compile(include_str!("canvas_clear.xr"), "tests/canvas_clear.xr")?;
    let interpreted = load_mlir(&compiled.mlir)?.create("CanvasPathRebaseProbe")?;
    let mut aot = CanvasPathRebaseProbe::new();
    aot.invoke_exercise();
    interpreted.invoke("exercise", &[])?;
    assert!(aot.get_hits_before_scale());
    assert!(aot.get_hits_during_scale());
    assert!(aot.get_hits_after_restore());
    for property in [
        "hits-before-scale",
        "hits-during-scale",
        "hits-after-restore",
    ] {
        assert_eq!(
            interpreted.get(property)?,
            xrack_interpreter::HostValue::Bool(true),
            "{property}"
        );
    }
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let scene = aot.render();
    let frame = snapshot_canvas_raster(&mut renderer, &scene, &interpreted, [96, 48], 1.0)?;
    assert_eq!(
        frame.pixel(24, 16),
        Some([34, 170, 51, 255]),
        "fill while scaled"
    );
    assert_eq!(
        frame.pixel(64, 28),
        Some([0, 0, 0, 255]),
        "appended path after restore"
    );
    assert_eq!(
        frame.pixel(52, 28),
        Some([255; 4]),
        "gap outside the path clip"
    );
    assert_eq!(
        frame.pixel(17, 40),
        Some([0, 0, 0, 255]),
        "stroke while scaled"
    );
    assert_eq!(frame.pixel(21, 40), Some([255; 4]), "dash gap while scaled");
    aot.invoke_draw_dense_stroke();
    interpreted.invoke("draw-dense-stroke", &[])?;
    let input = Interaction::default();
    for scene in [&aot.render(), interpreted.try_render()?.as_ref()] {
        let Err(error) = renderer.snapshot(scene, 96, 48, 1.0, &input) else {
            panic!("unrepresentably dense dashes should report a drawing error");
        };
        assert!(error.contains("dash pattern is too dense"), "{error}");
    }
    Ok(())
}

#[test]
fn canvas_extreme_transforms_preserve_geometry_and_gradient_pixels()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled =
        xrack_compiler::compile(include_str!("canvas_clear.xr"), "tests/canvas_clear.xr")?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut render = |scenario| {
        let mut aot = CanvasTransformedPaintProbe::new();
        aot.set_scenario(scenario);
        aot.invoke_exercise();
        let interpreted = program.create("CanvasTransformedPaintProbe")?;
        interpreted.set("scenario", xrack_interpreter::HostValue::Int(scenario))?;
        interpreted.invoke("exercise", &[])?;
        snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [96, 64], 1.0)
    };
    let reference = render(0)?;
    let first = reference
        .pixel(20, 16)
        .ok_or("missing red gradient sample")?;
    let last = reference
        .pixel(44, 16)
        .ok_or("missing blue gradient sample")?;
    assert!(first[0] > first[2] && last[0] < last[2]);
    assert_eq!(reference.pixel(64, 16), Some([34, 170, 51, 255]));
    let radial = reference
        .pixel(32, 48)
        .ok_or("missing radial gradient sample")?;
    assert!(radial[1] > radial[2]);
    assert_eq!(reference.pixel(56, 42), Some([255, 0, 0, 255]));
    assert_eq!(reference.pixel(57, 42), Some([0, 0, 255, 255]));
    for (scenario, label) in [
        (1, "small-scale gradient"),
        (2, "large-translation gradient and fill"),
    ] {
        assert_canvas_pixels(&render(scenario)?, &reference.rgba, label);
    }
    Ok(())
}

#[test]
fn canvas_arcs_authored_under_extreme_transforms_match_reference()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled =
        xrack_compiler::compile(include_str!("canvas_clear.xr"), "tests/canvas_clear.xr")?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut render = |scenario| {
        let mut aot = CanvasTransformedArcProbe::new();
        aot.set_scenario(scenario);
        aot.invoke_exercise();
        assert!(aot.get_circle_hit(), "circle center in scenario {scenario}");
        assert!(aot.get_tangent_hit(), "tangent arc in scenario {scenario}");
        assert!(
            aot.get_corner_rejected(),
            "rounded corner in scenario {scenario}"
        );

        let interpreted = program.create("CanvasTransformedArcProbe")?;
        interpreted.set("scenario", xrack_interpreter::HostValue::Int(scenario))?;
        interpreted.invoke("exercise", &[])?;
        for property in ["circle-hit", "tangent-hit", "corner-rejected"] {
            assert_eq!(
                interpreted.get(property)?,
                xrack_interpreter::HostValue::Bool(true),
                "{property} in scenario {scenario}"
            );
        }
        snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [96, 48], 1.0)
    };
    let reference = render(0)?;
    assert_eq!(reference.pixel(16, 20), Some([34, 170, 51, 255]));
    assert_eq!(reference.pixel(67, 14), Some([34, 68, 221, 255]));
    assert_eq!(reference.pixel(71, 9), Some([255; 4]));
    for (scenario, label) in [(1, "small-scale arcs"), (2, "large-translation arcs")] {
        assert_canvas_pixels(&render(scenario)?, &reference.rgba, label);
    }
    Ok(())
}

#[test]
fn canvas_compound_paths_preserve_visible_winding_and_pixels()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled =
        xrack_compiler::compile(include_str!("canvas_clear.xr"), "tests/canvas_clear.xr")?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for (clipped, hard_clip) in [(false, false), (true, false), (true, true)] {
        for enclosing in [false, true] {
            for even_odd in [false, true] {
                let expected = [!enclosing || !even_odd, !even_odd, enclosing];
                let mut render = |translated, distant| {
                    let mut aot = CanvasCompoundPathProbe::new();
                    aot.set_translated(translated);
                    aot.set_enclosing(enclosing);
                    aot.set_even_odd(even_odd);
                    aot.set_clipped(clipped);
                    aot.set_hard_clip(hard_clip);
                    aot.set_distant(distant);
                    aot.invoke_exercise();
                    assert_eq!(
                        [
                            aot.get_strip_hit(),
                            aot.get_overlap_hit(),
                            aot.get_outside_hit()
                        ],
                        expected,
                        "enclosing={enclosing} even_odd={even_odd} translated={translated}",
                    );
                    let interpreted = program.create("CanvasCompoundPathProbe")?;
                    for (property, value) in [
                        ("translated", translated),
                        ("enclosing", enclosing),
                        ("even-odd", even_odd),
                        ("clipped", clipped),
                        ("hard-clip", hard_clip),
                        ("distant", distant),
                    ] {
                        interpreted.set(property, xrack_interpreter::HostValue::Bool(value))?;
                    }
                    interpreted.invoke("exercise", &[])?;
                    for (property, expected) in ["strip-hit", "overlap-hit", "outside-hit"]
                        .into_iter()
                        .zip(expected)
                    {
                        assert_eq!(
                            interpreted.get(property)?,
                            xrack_interpreter::HostValue::Bool(expected),
                            "{property} with enclosing={enclosing} even_odd={even_odd} translated={translated}",
                        );
                    }
                    snapshot_canvas_raster(
                        &mut renderer,
                        &aot.render(),
                        &interpreted,
                        [96, 48],
                        1.0,
                    )
                };
                let reference = render(false, false)?;
                let corner = if enclosing {
                    [34, 170, 51, 255]
                } else {
                    [255; 4]
                };
                assert_eq!(reference.pixel(0, 0), Some(corner));
                for (x, painted) in [20, 32, 8].into_iter().zip(expected) {
                    let color = if painted {
                        [34, 170, 51, 255]
                    } else {
                        [255; 4]
                    };
                    assert_eq!(reference.pixel(x, 16), Some(color));
                }
                assert_canvas_pixels(
                    &render(true, false)?,
                    &reference.rgba,
                    &format!(
                        "compound path with enclosing={enclosing} even_odd={even_odd} clipped={clipped} hard={hard_clip}"
                    ),
                );
                for translated in [false, true] {
                    assert_canvas_pixels(
                        &render(translated, true)?,
                        &reference.rgba,
                        &format!(
                            "compound path beyond range enclosing={enclosing} even_odd={even_odd} clipped={clipped} hard={hard_clip} translated={translated}"
                        ),
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_winding_remains_finite_for_large_lines_and_curves() {
    use xrack_runtime::{Length, Point2D, canvas_path_contains};
    let point = |x, y| Point2D::new(Length(x), Length(y));
    let diamond = "M 0 -1e200 L 1e200 0 L 0 1e200 L -1e200 0 Z";
    assert!(canvas_path_contains(diamond, point(2e199, 2e199), false));
    assert!(!canvas_path_contains(diamond, point(6e199, 6e199), true));

    let enclosing = "M -1e200 -1e200 L 1e200 -1e200 Q 1e200 0 1e200 1e200 L -1e200 1e200 Z";
    let with_hole = format!("{enclosing} M 8 8 L 8 24 L 24 24 L 24 8 Z");
    for even_odd in [false, true] {
        assert!(canvas_path_contains(&with_hole, point(0.0, 0.0), even_odd));
        assert!(!canvas_path_contains(
            &with_hole,
            point(16.0, 16.0),
            even_odd
        ));
    }
}

#[test]
fn canvas_offscreen_contours_preserve_visible_strokes_and_shadow_casters()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled =
        xrack_compiler::compile(include_str!("canvas_clear.xr"), "tests/canvas_clear.xr")?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut render = |distant| {
        let mut aot = CanvasOversizedInkProbe::new();
        aot.set_distant(distant);
        aot.invoke_exercise();
        let interpreted = program.create("CanvasOversizedInkProbe")?;
        interpreted.set("distant", xrack_interpreter::HostValue::Bool(distant))?;
        interpreted.invoke("exercise", &[])?;
        snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [96, 48], 1.0)
    };
    let reference = render(false)?;
    assert_eq!(reference.pixel(14, 14), Some([34, 170, 51, 255]));
    assert_eq!(reference.pixel(27, 14), Some([255; 4]));
    assert_ne!(
        reference.pixel(14, 0),
        Some([255; 4]),
        "offscreen centerline casts visible ink"
    );
    assert!(reference.pixel(18, 34).ok_or("missing shadow sample")?[0] < 70);
    assert_canvas_pixels(
        &render(true)?,
        &reference.rgba,
        "offscreen stroke and shadow",
    );
    Ok(())
}

#[test]
fn canvas_wide_curved_boundary_preserves_visible_fill_and_clip()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled =
        xrack_compiler::compile(include_str!("canvas_clear.xr"), "tests/canvas_clear.xr")?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for clipped in [false, true] {
        let mut render = |wide| {
            let mut aot = CanvasWideCurveProbe::new();
            aot.set_wide(wide);
            aot.set_clipped(clipped);
            aot.invoke_exercise();
            let interpreted = program.create("CanvasWideCurveProbe")?;
            interpreted.set("wide", xrack_interpreter::HostValue::Bool(wide))?;
            interpreted.set("clipped", xrack_interpreter::HostValue::Bool(clipped))?;
            interpreted.invoke("exercise", &[])?;
            snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [96, 48], 1.0)
        };
        let reference = render(false)?;
        let wide = render(true)?;
        for ([x, y], painted) in [
            ([12, 12], true),
            ([32, 16], false),
            ([32, 23], true),
            ([72, 12], true),
            ([72, 41], false),
        ] {
            let expected = reference.pixel(x, y).ok_or("missing normal path pixel")?;
            assert_eq!(
                expected != [255; 4],
                painted,
                "invalid reference at ({x}, {y})"
            );
            let actual = wide.pixel(x, y).ok_or("missing wide path pixel")?;
            assert_pixel_close(actual, expected, "wide curved fill and clip", x, y);
        }
    }
    Ok(())
}

#[test]
fn canvas_wide_strokes_preserve_dash_phase_caps_and_joins() -> Result<(), Box<dyn std::error::Error>>
{
    let compiled =
        xrack_compiler::compile(include_str!("canvas_clear.xr"), "tests/canvas_clear.xr")?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for scaled in [false, true] {
        let mut render = |wide, curved, long| {
            let mut aot = CanvasWideStrokeProbe::new();
            aot.set_wide(wide);
            aot.set_scaled(scaled);
            aot.set_curved(curved);
            aot.set_long(long);
            aot.invoke_exercise();
            let interpreted = program.create("CanvasWideStrokeProbe")?;
            interpreted.set("wide", xrack_interpreter::HostValue::Bool(wide))?;
            interpreted.set("scaled", xrack_interpreter::HostValue::Bool(scaled))?;
            interpreted.set("curved", xrack_interpreter::HostValue::Bool(curved))?;
            interpreted.set("long", xrack_interpreter::HostValue::Bool(long))?;
            interpreted.invoke("exercise", &[])?;
            snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [96, 48], 1.0)
        };
        let reference = render(false, false, false)?;
        if !scaled {
            assert_eq!(reference.pixel(14, 12), Some([34, 170, 51, 255]));
            assert_eq!(reference.pixel(24, 12), Some([255; 4]));
            assert_eq!(reference.pixel(38, 21), Some([34, 68, 221, 255]));
        }
        assert_eq!(reference.pixel(24, 42), Some([136, 17, 51, 255]));
        assert_eq!(reference.pixel(24, 45), Some([238, 153, 119, 255]));
        assert_canvas_pixels(
            &render(true, false, false)?,
            &reference.rgba,
            "wide Canvas stroke",
        );
        assert_canvas_pixels(
            &render(false, false, true)?,
            &reference.rgba,
            "long on-screen dash phase within coordinate range",
        );
        if !scaled {
            let reference = render(false, true, false)?;
            let wide = render(true, true, false)?;
            for ([x, y], color) in [([36, 28], [34, 68, 221, 255]), ([36, 34], [255; 4])] {
                assert_eq!(reference.pixel(x, y), Some(color));
                let pixel = wide
                    .pixel(x, y)
                    .ok_or("missing clipped curve stroke pixel")?;
                assert_pixel_close(pixel, color, "wide curved Canvas stroke", x, y);
            }
        }
    }
    let mut aot = CanvasWideStrokeProbe::new();
    aot.invoke_draw_dense();
    let interpreted = program.create("CanvasWideStrokeProbe")?;
    interpreted.invoke("draw-dense", &[])?;
    let input = Interaction::default();
    for scene in [&aot.render(), interpreted.try_render()?.as_ref()] {
        let Err(error) = renderer.snapshot(scene, 96, 48, 1.0, &input) else {
            panic!("unrepresentably dense visible Canvas dashes must report an error");
        };
        assert!(error.contains("dash pattern is too dense"), "{error}");
    }
    Ok(())
}

#[test]
fn canvas_projected_paths_preserve_visible_geometry_and_paints()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled =
        xrack_compiler::compile(include_str!("canvas_clear.xr"), "tests/canvas_clear.xr")?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for (ambient, paint_mode) in [
        (false, 0),
        (false, 1),
        (false, 2),
        (false, 3),
        (false, 4),
        (true, 0),
    ] {
        let mut render = |projected| {
            let mut aot = CanvasProjectedPathProbe::new();
            aot.set_projected(projected);
            aot.set_ambient(ambient);
            aot.set_paint_mode(paint_mode);
            aot.invoke_exercise();
            let interpreted = program.create("CanvasProjectedPathProbe")?;
            interpreted.set("projected", xrack_interpreter::HostValue::Bool(projected))?;
            interpreted.set("ambient", xrack_interpreter::HostValue::Bool(ambient))?;
            interpreted.set("paint-mode", xrack_interpreter::HostValue::Int(paint_mode))?;
            interpreted.invoke("exercise", &[])?;
            snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [96, 48], 1.0)
        };
        let reference = render(false)?;
        let projected = render(true)?;
        if paint_mode != 3 {
            let (outside, inside) = if ambient { (8, 24) } else { (24, 40) };
            assert_eq!(
                reference.pixel(outside, 16),
                Some([255; 4]),
                "reference outside ambient={ambient} paint={paint_mode}"
            );
            assert_ne!(
                reference.pixel(inside, 16),
                Some([255; 4]),
                "reference inside ambient={ambient} paint={paint_mode}"
            );
        } else {
            assert_eq!(reference.pixel(24, 20), Some([34, 170, 51, 255]));
            assert_eq!(reference.pixel(30, 20), Some([255; 4]));
        }
        assert_canvas_pixels(
            &projected,
            &reference.rgba,
            &format!("projected Canvas path with ambient={ambient} paint={paint_mode}"),
        );
    }
    Ok(())
}

#[test]
fn canvas_rectangles_preserve_geometry_brush_bounds_and_inset_borders()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled =
        xrack_compiler::compile(include_str!("canvas_clear.xr"), "tests/canvas_clear.xr")?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..4 {
        let mut render = |pose| {
            let mut aot = CanvasRectangleTransformProbe::new();
            aot.set_pose(pose);
            aot.set_mode(mode);
            aot.invoke_exercise();
            let interpreted = program.create("CanvasRectangleTransformProbe")?;
            interpreted.set("pose", xrack_interpreter::HostValue::Int(pose))?;
            interpreted.set("mode", xrack_interpreter::HostValue::Int(mode))?;
            interpreted.invoke("exercise", &[])?;
            snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [96, 48], 1.0)
        };
        let reference = render(0)?;
        assert_eq!(
            reference.pixel(24, 20),
            Some(if mode == 3 {
                [255, 34, 0, 255]
            } else {
                [255; 4]
            })
        );
        match mode {
            0 | 2 => assert_eq!(reference.pixel(40, 21), Some([34, 170, 51, 255])),
            1 => {
                let left = reference
                    .pixel(36, 22)
                    .ok_or("missing left gradient pixel")?;
                let right = reference
                    .pixel(80, 22)
                    .ok_or("missing right gradient pixel")?;
                assert!(left[0] > right[0] && left[2] < right[2]);
            }
            _ => assert_eq!(reference.pixel(40, 21), Some([255; 4])),
        }
        for pose in [1, 2, 3] {
            let transformed = render(pose)?;
            if mode == 2 {
                for [x, y] in [
                    [32, 12],
                    [33, 24],
                    [34, 24],
                    [36, 24],
                    [40, 21],
                    [80, 22],
                    [88, 24],
                ] {
                    let actual = transformed
                        .pixel(x, y)
                        .ok_or("missing transformed rectangle pixel")?;
                    let expected = reference
                        .pixel(x, y)
                        .ok_or("missing rounded rectangle reference")?;
                    assert_pixel_close(actual, expected, "rounded fill and inset border", x, y);
                }
            } else {
                assert_canvas_pixels(
                    &transformed,
                    &reference.rgba,
                    &format!("rectangle mode={mode} pose={pose}"),
                );
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_images_keep_destination_and_sampling_under_extreme_transforms()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled =
        xrack_compiler::compile(include_str!("canvas_clear.xr"), "tests/canvas_clear.xr")?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..5 {
        let mut render = |pose| {
            let mut aot = CanvasImageTransformProbe::new();
            aot.set_pose(pose);
            aot.set_mode(mode);
            aot.invoke_exercise();
            let interpreted = program.create("CanvasImageTransformProbe")?;
            interpreted.set("pose", xrack_interpreter::HostValue::Int(pose))?;
            interpreted.set("mode", xrack_interpreter::HostValue::Int(mode))?;
            interpreted.invoke("exercise", &[])?;
            snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [96, 48], 1.0)
        };
        let reference = render(0)?;
        assert_eq!(
            reference.pixel(24, 20),
            Some(if mode == 4 {
                [255, 34, 0, 255]
            } else {
                [255; 4]
            }),
            "outside mode={mode}"
        );
        let sample = reference
            .pixel(44, 20)
            .ok_or("missing reference image sample")?;
        match mode {
            0 => assert_eq!(sample, [34, 170, 51, 255]),
            4 => assert_eq!(sample, [255; 4]),
            _ => assert_ne!(sample, [255; 4], "image is missing in mode={mode}"),
        }
        if (1..=3).contains(&mode) {
            assert_ne!(
                reference.pixel(40, 16),
                reference.pixel(80, 16),
                "image has no source variation"
            );
        }
        for pose in [1, 2, 3] {
            assert_canvas_pixels(
                &render(pose)?,
                &reference.rgba,
                &format!("Canvas image mode={mode} pose={pose}"),
            );
        }
    }
    Ok(())
}
