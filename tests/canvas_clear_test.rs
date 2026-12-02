use canvas_clear_ui::{
    CanvasClearProbe, CanvasClippedCompositeProbe, CanvasCoverageProbe, CanvasPorterDuffProbe,
    CanvasRasterizationProbe, CanvasSharpShadowProbe, CanvasSharpShadowReference,
    CanvasVariableCoverageProbe,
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
