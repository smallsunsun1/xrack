use canvas_clear_ui::{
    CanvasAffineStrokeProbe, CanvasBlurredShadowBlendProbe, CanvasBuiltPathPrecisionProbe,
    CanvasClearProbe, CanvasClipPressureProbe, CanvasClippedCompositeProbe,
    CanvasCompoundPathProbe, CanvasContinuousDirtyProbe, CanvasCoverageProbe, CanvasDashJoinProbe,
    CanvasDefaultFontProbe, CanvasDensePathProbe, CanvasDisplacedShadowProbe,
    CanvasExportTypographyProbe, CanvasFractionalCompositeViewportProbe,
    CanvasFractionalTilePaintProbe, CanvasGeometricClipProbe, CanvasGlyphClipProbe,
    CanvasImageTransformProbe, CanvasLongHairlineProbe, CanvasMaskPressureProbe,
    CanvasMinifiedPhaseProbe, CanvasMirroredPixelTilesProbe, CanvasMutableCommandInputsProbe,
    CanvasNarrowRectangleProbe, CanvasNestedClipProbe, CanvasOffscreenCurveStrokeProbe,
    CanvasOpenStrokeProbe, CanvasOverflowGradientProbe, CanvasOversizedInkProbe,
    CanvasPaintBlendProbe, CanvasPaintedPresentationProbe, CanvasPathAuthoringProbe,
    CanvasPathDrawProbe, CanvasPathEditProbe, CanvasPathRebaseProbe, CanvasPathStateProbe,
    CanvasPatternTransformProbe, CanvasPenProbe, CanvasPixelReplaceEdgeProbe,
    CanvasPorterDuffProbe, CanvasPrimitiveTransformProbe, CanvasProjectedBlurredShadowProbe,
    CanvasProjectedBoxGradientProbe, CanvasProjectedCurveStrokeProbe, CanvasProjectedDashProbe,
    CanvasProjectedGradientProbe, CanvasProjectedPaintProbe, CanvasProjectedPathProbe,
    CanvasProjectedPolylineDashProbe, CanvasProjectedPolylineProbe,
    CanvasProjectedPrimitiveBorderProbe, CanvasRasterizationProbe, CanvasRectangleTransformProbe,
    CanvasReentrantTileProbe, CanvasResizeTileProbe, CanvasRetainedOutlineProbe,
    CanvasRoundHairlineProbe, CanvasShadowReadbackProbe, CanvasSharpShadowAuditProbe,
    CanvasSharpShadowProbe, CanvasSharpShadowReference, CanvasShortFlatStrokeProbe,
    CanvasSmoothAlphaProbe, CanvasSparseClipProbe, CanvasStrokedClipProbe,
    CanvasSubnormalPaintProbe, CanvasSubnormalRetainedPathProbe, CanvasSvgArcScaleProbe,
    CanvasSvgPathPrecisionProbe, CanvasTextDirectionProbe, CanvasTextJoinProbe,
    CanvasTextRasterProbe, CanvasTextScaleProbe, CanvasTextTranslationProbe, CanvasTiledTextProbe,
    CanvasTransformedArcProbe, CanvasTransformedPaintProbe, CanvasTransformedViewportProbe,
    CanvasVariableCoverageProbe, CanvasViewportCompactionProbe, CanvasViewportFontProbe,
    CanvasWideCurveProbe, CanvasWideStrokeProbe, CanvasWindingPixelProbe, CanvasZeroDashProbe,
};
use xrack_interpreter::{Instance, load_mlir};
use xrack_layout::Interaction;
use xrack_renderer_wgpu::{Renderer, Snapshot};
use xrack_runtime::Node;

#[test]
fn canvas_pixel_replacement_erases_the_original_ink_at_fractional_edges()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_runtime::{Color, TextureData2D};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for placement in 0..3 {
        for (color, rgba) in [
            (Color(0), [0, 0, 0, 0]),
            (Color(0x0000_ffff), [0, 0, 255, 255]),
            (Color(0x0000_ff80), [0, 0, 255, 128]),
        ] {
            let pixels = TextureData2D::from_rgba8(16, 16, rgba.repeat(256));
            for scale in [1.0, 1.25, 2.0] {
                let mut render = |replacing| -> Result<Snapshot, Box<dyn std::error::Error>> {
                    let mut aot = CanvasPixelReplaceEdgeProbe::new();
                    let dynamic = program.create("CanvasPixelReplaceEdgeProbe")?;
                    aot.set_placement(placement);
                    aot.set_ink(color);
                    aot.set_pixels(pixels.clone());
                    aot.set_replacing(replacing);
                    dynamic.set("placement", HostValue::Int(placement))?;
                    dynamic.set("ink", HostValue::Color(color))?;
                    dynamic.set("pixels", HostValue::TextureData2D(pixels.clone()))?;
                    dynamic.set("replacing", HostValue::Bool(replacing))?;
                    snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [30, 24], scale)
                };
                let reference = render(false)?;
                let actual = render(true)?;
                for y in 0..actual.height {
                    for x in 0..actual.width {
                        let pixel = actual.pixel(x, y).ok_or("missing replaced pixel")?;
                        let expected = reference.pixel(x, y).ok_or("missing reference pixel")?;
                        assert_pixel_close(pixel, expected, "replace pixel at clipped edge", x, y);
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_mirrored_pixel_tile_seam_samples_the_same_texel_as_one_upload()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_runtime::TextureData2D;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let palette = [
        [0, 240, 20, 255],
        [0, 30, 255, 192],
        [255, 220, 0, 127],
        [0, 0, 0, 0],
        [90, 10, 120, 255],
    ];
    let mut render = |offset: i64, width: i64| -> Result<Snapshot, Box<dyn std::error::Error>> {
        let pixels = (0..3)
            .flat_map(|y| {
                (offset..offset + width)
                    .flat_map(move |x| palette[(x + y) as usize % palette.len()])
            })
            .collect::<Vec<_>>();
        let pixels = TextureData2D::from_rgba8(width, 3, pixels);
        let mut aot = CanvasMirroredPixelTilesProbe::new();
        let dynamic = program.create("CanvasMirroredPixelTilesProbe")?;
        aot.set_offset(offset);
        aot.set_pixels(pixels.clone());
        dynamic.set("offset", HostValue::Int(offset))?;
        dynamic.set("pixels", HostValue::TextureData2D(pixels))?;
        snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [590, 32], 1.0)
    };
    let reference = render(4032, 128)?;
    let tiled = render(0, 4160)?;
    // At this magnification the center of x=38 lands on source x=4096.
    for y in 11..22 {
        for x in 36..41 {
            let actual = tiled.pixel(x, y).ok_or("missing tiled pixel")?;
            let expected = reference.pixel(x, y).ok_or("missing reference pixel")?;
            assert_pixel_close(actual, expected, "mirrored replacement seam", x, y);
        }
    }
    Ok(())
}

#[test]
fn canvas_composite_layers_keep_fractional_viewport_coverage()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let dynamic = load_mlir(&compiled.mlir)?.create("CanvasFractionalCompositeViewportProbe")?;
    let mut aot = CanvasFractionalCompositeViewportProbe::new();
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for scale in [1.0_f32, 1.25, 2.0] {
        let right = 4.375 * scale;
        let bottom = 6.625 * scale;
        aot.set_placement(0);
        dynamic.set("placement", xrack_interpreter::HostValue::Int(0))?;
        for mode in 0..4 {
            aot.set_mode(mode);
            dynamic.set("mode", xrack_interpreter::HostValue::Int(mode))?;
            let frame =
                snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [12, 10], scale)?;
            for (x, y) in [
                (right.floor() as u32, 0),
                (0, bottom.floor() as u32),
                (right.floor() as u32, bottom.floor() as u32),
            ] {
                let coverage =
                    (right - x as f32).clamp(0.0, 1.0) * (bottom - y as f32).clamp(0.0, 1.0);
                let uncovered = ((1.0 - coverage) * 255.0).round() as u8;
                let pixel = frame
                    .pixel(x, y)
                    .ok_or("missing fractional viewport edge")?;
                assert_pixel_close(
                    pixel,
                    [255, uncovered, uncovered, 255],
                    &format!("Canvas viewport edge at {scale}x, blend {mode}"),
                    x,
                    y,
                );
            }
            let center = (1.75 * scale).floor() as u32;
            let expected = match mode {
                0 => [127, 0, 128, 255],
                1 | 2 => [127, 127, 255, 255],
                _ => [255; 4],
            };
            let pixel = frame
                .pixel(center, center)
                .ok_or("missing blended interior pixel")?;
            assert_pixel_close(
                pixel,
                expected,
                &format!("Canvas viewport interior at {scale}x, blend {mode}"),
                center,
                center,
            );
        }
        aot.set_placement(1);
        dynamic.set("placement", xrack_interpreter::HostValue::Int(1))?;
        aot.set_mode(0);
        dynamic.set("mode", xrack_interpreter::HostValue::Int(0))?;
        let baseline =
            snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [12, 10], scale)?;
        for mode in 1..=6 {
            aot.set_mode(mode);
            dynamic.set("mode", xrack_interpreter::HostValue::Int(mode))?;
            let frame =
                snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [12, 10], scale)?;
            assert_canvas_pixels(
                &frame,
                &baseline.rgba,
                &format!("draw outside the Canvas viewport at {scale}x, blend {mode}"),
            );
        }

        for (placement, y) in [(2, (3.0 * scale) as u32), (3, bottom.floor() as u32)] {
            aot.set_placement(placement);
            dynamic.set("placement", xrack_interpreter::HostValue::Int(placement))?;
            let x = right.floor() as u32;
            let viewport = right.fract() * (bottom - y as f32).clamp(0.0, 1.0);
            let intersection = (right - (4.25 * scale).max(x as f32))
                * if placement == 3 {
                    bottom - (6.25 * scale).max(y as f32)
                } else {
                    1.0
                };
            let source_alpha = 128.0 / 255.0;
            for mode in 1..=6 {
                aot.set_mode(mode);
                dynamic.set("mode", xrack_interpreter::HostValue::Int(mode))?;
                let frame = snapshot_canvas_raster(
                    &mut renderer,
                    &aot.render(),
                    &dynamic,
                    [12, 10],
                    scale,
                )?;
                let (red, blue) = match mode {
                    1 | 2 => (viewport - intersection, intersection * source_alpha),
                    3 | 4 => (viewport - intersection, 0.0),
                    _ => (viewport - intersection * (1.0 - source_alpha), 0.0),
                };
                let backdrop = 1.0 - red - blue;
                let expected = [red + backdrop, backdrop, blue + backdrop, 1.0]
                    .map(|value| (value * 255.0).round() as u8);
                let pixel = frame.pixel(x, y).ok_or("missing blended viewport edge")?;
                assert_pixel_close(
                    pixel,
                    expected,
                    &format!("Canvas viewport overlap at {scale}x, blend {mode}"),
                    x,
                    y,
                );
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_source_over_keeps_alpha_within_fractional_viewport_edges()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let dynamic = load_mlir(&compiled.mlir)?.create("CanvasFractionalCompositeViewportProbe")?;
    let mut aot = CanvasFractionalCompositeViewportProbe::new();
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    for virtual_content in [false, true] {
        aot.set_virtual_content(virtual_content);
        dynamic.set(
            "virtual-content",
            xrack_interpreter::HostValue::Bool(virtual_content),
        )?;
        for scale in [1.0_f32, 1.25, 2.0] {
            let right = 4.375 * scale;
            let bottom = 6.625 * scale;
            let x = right.floor() as u32;
            for (placement, y) in [(2, (3.0 * scale) as u32), (3, bottom.floor() as u32)] {
                aot.set_placement(placement);
                dynamic.set("placement", xrack_interpreter::HostValue::Int(placement))?;
                let frame = snapshot_canvas_raster(
                    &mut renderer,
                    &aot.render(),
                    &dynamic,
                    [12, 10],
                    scale,
                )?;
                let visible = right.fract() * (bottom - y as f32).clamp(0.0, 1.0);
                let overlap = (right - (4.25 * scale).max(x as f32))
                    * if placement == 3 {
                        bottom - (6.25 * scale).max(y as f32)
                    } else {
                        1.0
                    };
                let blue = overlap * (128.0 / 255.0);
                let expected = [1.0 - blue, 1.0 - visible, 1.0 - visible + blue, 1.0]
                    .map(|value| (value * 255.0).round() as u8);
                let pixel = frame.pixel(x, y).ok_or("missing SourceOver edge pixel")?;
                assert_pixel_close(
                    pixel,
                    expected,
                    &format!("Canvas SourceOver at {scale}x, virtual content {virtual_content}"),
                    x,
                    y,
                );
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_fractional_viewport_matches_across_rasterization_strategies()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_runtime::Length;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    for mode in [0, 1] {
        // Both widths allocate the same number of pixels; the cache must
        // still use their different fractional edge coverage.
        let widths = [Length(4.375), Length(4.625)];
        let mut baseline = CanvasFractionalCompositeViewportProbe::new();
        baseline.set_placement(2);
        baseline.set_mode(mode);
        let mut expected = Vec::new();
        for width in widths {
            baseline.set_viewport_width(width);
            expected.push(snapshot_with_canvas_strategy(
                &mut renderer,
                &baseline.render(),
                [12, 10],
                0,
            )?);
        }
        for policy in 1..=4 {
            let mut aot = CanvasFractionalCompositeViewportProbe::new();
            aot.set_placement(2);
            aot.set_mode(mode);
            aot.set_policy(policy);
            let dynamic = program.create("CanvasFractionalCompositeViewportProbe")?;
            dynamic.set("placement", HostValue::Int(2))?;
            dynamic.set("mode", HostValue::Int(mode))?;
            dynamic.set("policy", HostValue::Int(policy))?;
            for (width, expected) in widths.into_iter().zip(&expected) {
                aot.set_viewport_width(width);
                dynamic.set("viewport-width", HostValue::Length(width))?;
                renderer.prepare_canvas_frame(&aot.render());
                renderer.prepare_canvas_frame(dynamic.try_render()?.as_ref());
                let dynamic_scene = dynamic.try_render()?;
                for scene in [&aot.render(), dynamic_scene.as_ref()] {
                    let actual =
                        snapshot_with_canvas_strategy(&mut renderer, scene, [12, 10], policy)?;
                    assert_canvas_pixels(
                        &actual,
                        &expected.rgba,
                        &format!(
                            "fractional Canvas width {}, policy {policy}, blend {mode}",
                            width.0
                        ),
                    );
                    if policy == 3 {
                        let readback =
                            renderer.snapshot_canvas(scene, "drawing", [0, 0], [6, 8], 1.0)?;
                        let [red, green, blue, alpha] = readback
                            .pixel(4, 3)
                            .ok_or("missing Canvas readback pixel")?;
                        let white = |channel: u8| {
                            (255 - u16::from(alpha)
                                + (u16::from(channel) * u16::from(alpha) + 127) / 255)
                                as u8
                        };
                        assert_pixel_close(
                            [white(red), white(green), white(blue), 255],
                            expected
                                .pixel(4, 3)
                                .ok_or("missing Canvas viewport pixel")?,
                            "Canvas viewport readback composited on white",
                            4,
                            3,
                        );
                        assert_eq!(readback.pixel(5, 3), Some([0; 4]));
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_rounded_viewport_clips_ink_before_mixing_on_every_strategy()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_runtime::Length;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let viewport = [0.0, 0.0, 12.0, 8.0];
    let outline = |y: f64| {
        let edge = 4.0 - (16.0 - (y - 4.0).powi(2)).max(0.0).sqrt();
        [edge, 12.0 - edge]
    };
    for policy in 0..=4 {
        for mode in 0..4 {
            let mut aot = CanvasFractionalCompositeViewportProbe::new();
            aot.set_policy(policy);
            aot.set_mode(mode);
            aot.set_viewport_width(Length(12.0));
            aot.set_viewport_height(Length(8.0));
            aot.set_radius(Length(4.0));
            let dynamic = program.create("CanvasFractionalCompositeViewportProbe")?;
            dynamic.set("policy", HostValue::Int(policy))?;
            dynamic.set("mode", HostValue::Int(mode))?;
            dynamic.set("viewport-width", HostValue::Length(Length(12.0)))?;
            dynamic.set("viewport-height", HostValue::Length(Length(8.0)))?;
            dynamic.set("radius", HostValue::Length(Length(4.0)))?;
            for (placement, ink) in [
                (4, [0.125, 1.0, 0.625, 1.25]),
                (5, [0.75, 1.625, 1.25, 2.125]),
            ] {
                aot.set_placement(placement);
                dynamic.set("placement", HostValue::Int(placement))?;
                renderer.prepare_canvas_frame(&aot.render());
                renderer.prepare_canvas_frame(dynamic.try_render()?.as_ref());
                let dynamic_scene = dynamic.try_render()?;
                let aot =
                    snapshot_with_canvas_strategy(&mut renderer, &aot.render(), [12, 10], policy)?;
                let interpreted = snapshot_with_canvas_strategy(
                    &mut renderer,
                    dynamic_scene.as_ref(),
                    [12, 10],
                    policy,
                )?;
                assert_canvas_pixels(
                    &aot,
                    &interpreted.rgba,
                    &format!(
                        "rounded Canvas AOT and interpreter, policy {policy}, blend {mode}, placement {placement}"
                    ),
                );
                for y in 0..4 {
                    for x in 0..4 {
                        let pixel = [f64::from(x), f64::from(y)];
                        let visible = integrate_stroke_clip(pixel, 1.0, viewport, outline);
                        let overlap = integrate_stroke_clip(pixel, 1.0, ink, outline);
                        let blue = overlap * (128.0 / 255.0);
                        let (red, blue) = match mode {
                            0 => (visible - blue, blue),
                            1 | 2 => (visible - overlap, blue),
                            _ => (visible - overlap, 0.0),
                        };
                        let white = 1.0 - red - blue;
                        let expected = [red + white, white, blue + white, 1.0]
                            .map(|channel| (channel * 255.0).round() as u8);
                        let actual = aot.pixel(x, y).ok_or("missing Canvas corner pixel")?;
                        assert_pixel_close(
                            actual,
                            expected,
                            &format!(
                                "rounded Canvas placement {placement}, policy {policy}, blend {mode}"
                            ),
                            x,
                            y,
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn transformed_canvas_viewports_preserve_pixels_outside_the_clip()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_runtime::Length;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    for (pose, nested) in [(0, false), (1, false), (2, false), (0, true), (1, true)] {
        for radius in [Length(0.0), Length(4.0)] {
            let mut baseline = CanvasTransformedViewportProbe::new();
            baseline.set_pose(pose);
            baseline.set_nested(nested);
            baseline.set_radius(radius);
            let expected =
                renderer.snapshot(&baseline.render(), 26, 22, 1.0, &Interaction::default())?;
            assert!(
                expected
                    .rgba
                    .chunks_exact(4)
                    .any(|pixel| pixel == [255, 0, 0, 255])
            );
            for policy in 0..4 {
                let mut aot = CanvasTransformedViewportProbe::new();
                let dynamic = program.create("CanvasTransformedViewportProbe")?;
                aot.set_pose(pose);
                aot.set_nested(nested);
                aot.set_radius(radius);
                aot.set_policy(policy);
                dynamic.set("pose", HostValue::Int(pose))?;
                dynamic.set("nested", HostValue::Bool(nested))?;
                dynamic.set("radius", HostValue::Length(radius))?;
                dynamic.set("policy", HostValue::Int(policy))?;
                for mode in 1..=4 {
                    aot.set_mode(mode);
                    dynamic.set("mode", HostValue::Int(mode))?;
                    renderer.prepare_canvas_frame(&aot.render());
                    renderer.prepare_canvas_frame(dynamic.try_render()?.as_ref());
                    let dynamic_scene = dynamic.try_render()?;
                    let surface_policy = if pose == 2 { policy } else { 0 };
                    for scene in [&aot.render(), dynamic_scene.as_ref()] {
                        let pixels = snapshot_with_canvas_strategy(
                            &mut renderer,
                            scene,
                            [26, 22],
                            surface_policy,
                        )?;
                        assert_canvas_pixels(
                            &pixels,
                            &expected.rgba,
                            &format!(
                                "outside transformed Canvas, pose {pose}, nested {nested}, radius {}, policy {policy}, mode {mode}",
                                radius.0
                            ),
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn transformed_canvas_blending_uses_the_visible_area_of_each_pixel()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_layout::{Point, Size};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let dynamic = load_mlir(&compiled.mlir)?.create("CanvasTransformedViewportProbe")?;
    let mut aot = CanvasTransformedViewportProbe::new();
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    aot.set_overlaps(true);
    aot.set_mode(1);
    dynamic.set("overlaps", HostValue::Bool(true))?;
    dynamic.set("mode", HostValue::Int(1))?;
    for (pose, nested) in [(0, false), (1, false), (0, true)] {
        aot.set_pose(pose);
        aot.set_nested(nested);
        dynamic.set("pose", HostValue::Int(pose))?;
        dynamic.set("nested", HostValue::Bool(nested))?;
        let scene = aot.render();
        let layout = renderer.layout(&scene, Size::new(26.0, 22.0));
        let drawing = layout
            .child_at(0)
            .and_then(|parent| parent.child_at(0))
            .ok_or("missing transformed Canvas layout")?;
        let quad = |[x0, y0, x1, y1]: [f32; 4]| {
            [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|[x, y]| {
                let point = drawing.map_to_window(Point {
                    x: drawing.bounds.x + x,
                    y: drawing.bounds.y + y,
                });
                [f64::from(point.x), f64::from(point.y)]
            })
        };
        let viewport = quad([0.0, 0.0, 12.0, 8.0]);
        let overlap = quad([11.75, 1.0, 12.0, 6.0]);
        let clipped_span = |shape, y| {
            let [left, right] = quad_span(shape, y);
            if !nested {
                return [left, right];
            }
            if !(0.0..16.0).contains(&y) {
                return [0.0, 0.0];
            }
            let edge_distance = y - y.clamp(5.0_f64, 11.0);
            let edge = 5.0 - (25.0 - edge_distance.powi(2)).sqrt();
            [left.max(edge), right.min(19.0 - edge)]
        };
        let pixels = snapshot_canvas_raster(&mut renderer, &scene, &dynamic, [26, 22], 1.0)?;
        let mut partial_pixels = 0;
        for y in 0..pixels.height {
            for x in 0..pixels.width {
                let pixel = [f64::from(x), f64::from(y)];
                let bounds = [pixel[0], pixel[1], pixel[0] + 1.0, pixel[1] + 1.0];
                let visible =
                    integrate_stroke_clip(pixel, 1.0, bounds, |y| clipped_span(viewport, y));
                let ink = integrate_stroke_clip(pixel, 1.0, bounds, |y| clipped_span(overlap, y));
                partial_pixels += usize::from(visible < 0.99 && ink > 0.025);
                let blue = ink * (128.0 / 255.0);
                let red = visible - ink;
                let white = 1.0 - red - blue;
                let expected = [red + white, white, blue + white, 1.0]
                    .map(|channel| (channel * 255.0).round() as u8);
                let actual = pixels
                    .pixel(x, y)
                    .ok_or("missing transformed Canvas pixel")?;
                assert_pixel_close(
                    actual,
                    expected,
                    &format!("transformed Canvas pixel area, pose {pose}, nested {nested}"),
                    x,
                    y,
                );
            }
        }
        assert!(
            partial_pixels > 3,
            "missing partially covered pixels for pose {pose}, nested {nested}"
        );
    }
    Ok(())
}

fn quad_span(quad: [[f64; 2]; 4], y: f64) -> [f64; 2] {
    let mut span = [f64::INFINITY, f64::NEG_INFINITY];
    for ([x0, y0], [x1, y1]) in quad.into_iter().zip(quad.into_iter().cycle().skip(1)) {
        if y >= y0.min(y1) && y < y0.max(y1) {
            let x = x0 + (x1 - x0) * (y - y0) / (y1 - y0);
            span = [span[0].min(x), span[1].max(x)];
        }
    }
    span
}

fn snapshot_with_canvas_strategy(
    renderer: &mut Renderer,
    node: &Node,
    [width, height]: [u32; 2],
    policy: i64,
) -> Result<Snapshot, String> {
    let input = Interaction::default();
    let before = renderer.canvas_tile_stats();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let image = renderer.snapshot(node, width, height, 1.0, &input)?;
        renderer.finish_canvas_frame(node, &image.layout);
        let stats = renderer.canvas_tile_stats();
        if policy < 3
            || !renderer.needs_redraw()
                && (stats.background > before.background || stats.reused > before.reused)
        {
            if policy == 2 {
                assert!(stats.rasterized > before.rasterized || stats.reused > before.reused);
            }
            return Ok(image);
        }
        assert!(
            std::time::Instant::now() < deadline,
            "fractional Canvas worker did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn canvas_glyphs_at_fractional_clips_match_their_outlines() -> Result<(), Box<dyn std::error::Error>>
{
    use std::rc::Rc;
    use xrack_interpreter::HostValue;
    use xrack_runtime::Length;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for scale in [1.0_f32, 1.25, 2.0] {
        let mut render = |right: f64,
                          outline: bool,
                          tiled: bool,
                          multi_glyph: bool,
                          rect_clip: bool|
         -> Result<Snapshot, Box<dyn std::error::Error>> {
            let mut aot = CanvasGlyphClipProbe::new();
            aot.set_right(Length(right));
            aot.set_outline(outline);
            aot.set_tiled(tiled);
            aot.set_multi_glyph(multi_glyph);
            aot.set_rect_clip(rect_clip);
            {
                let _scope = renderer.canvas_callback_scope(Rc::new(aot.render()));
                aot.invoke_exercise();
            }
            let dynamic = program.create("CanvasGlyphClipProbe")?;
            dynamic.set("right", HostValue::Length(Length(right)))?;
            dynamic.set("outline", HostValue::Bool(outline))?;
            dynamic.set("tiled", HostValue::Bool(tiled))?;
            dynamic.set("multi-glyph", HostValue::Bool(multi_glyph))?;
            dynamic.set("rect-clip", HostValue::Bool(rect_clip))?;
            {
                let _scope = renderer.canvas_callback_scope(dynamic.try_render()?);
                dynamic.invoke("exercise", &[])?;
            }
            snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [80, 48], scale)
        };
        let whole = render(80.0, true, false, false, false)?;
        let first = (0..whole.width)
            .find(|&x| {
                (0..whole.height).any(|y| whole.pixel(x, y).is_some_and(|pixel| pixel != [255; 4]))
            })
            .ok_or("missing Canvas glyph outline")?;
        let mut saw_blank = false;
        let mut saw_ink = false;
        // Font selection can move the first covered pixel on each platform.
        // Probe the partial pixels around the actual outline's left edge.
        for offset in [-0.25, 0.125, 0.25, 0.375, 0.5, 0.75, 1.125] {
            let edge = (f64::from(first) + offset) / f64::from(scale);
            let expected = render(edge, true, false, false, false)?;
            let blank = expected.rgba.chunks_exact(4).all(|pixel| pixel == [255; 4]);
            saw_blank |= blank;
            saw_ink |= !blank;
            let label = format!("fractional glyph clip at {scale}x and {edge}px");
            let actual = render(edge, false, false, false, false)?;
            assert_canvas_pixels(&actual, &expected.rgba, &label);
            let tiled = render(edge, false, true, false, false)?;
            assert_canvas_pixels(&tiled, &expected.rgba, &label);
        }
        assert!(
            saw_blank && saw_ink,
            "expected both empty and partial glyph clips at {scale}x"
        );
        let reference = render(50.375, false, false, true, false)?;
        for rect_clip in [false, true] {
            for tiled in [false, true] {
                let actual = render(50.375, false, tiled, true, rect_clip)?;
                assert_canvas_pixels(
                    &actual,
                    &reference.rgba,
                    &format!("glyph run at {scale}x with rect_clip={rect_clip}, tiled={tiled}"),
                );
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_retained_outlines_preserve_pixel_coverage_and_fractional_clipping()
-> Result<(), Box<dyn std::error::Error>> {
    use std::rc::Rc;
    use xrack_interpreter::HostValue;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::Length;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut direct = Renderer::with_device(device.clone())?;
    let mut retained = Renderer::with_device(device)?;
    direct.set_vector_mask_cache_enabled(false);
    let input = Interaction::default();
    for scale in [1.0_f32, 1.25, 2.0] {
        let [width, height] = [128.0, 64.0].map(|side| (side * scale).round() as u32);
        for (right, rect_clip) in [(128.0, false), (50.375, false), (50.375, true)] {
            let mut aot = CanvasRetainedOutlineProbe::new();
            aot.set_right(Length(right));
            aot.set_rect_clip(rect_clip);
            {
                let _scope = direct.canvas_callback_scope(Rc::new(aot.render()));
                aot.invoke_exercise();
            }
            let dynamic = program.create("CanvasRetainedOutlineProbe")?;
            dynamic.set("right", HostValue::Length(Length(right)))?;
            dynamic.set("rect-clip", HostValue::Bool(rect_clip))?;
            {
                let _scope = direct.canvas_callback_scope(dynamic.try_render()?);
                dynamic.invoke("exercise", &[])?;
            }

            let native = aot.render();
            let interpreted = dynamic.try_render()?;
            let reference = direct.snapshot(&native, width, height, scale, &input)?;
            assert!(
                reference
                    .rgba
                    .chunks_exact(4)
                    .any(|pixel| pixel != [255; 4])
            );
            let before = retained.vector_mask_stats();
            for (backend, scene) in [("AOT", &native), ("interpreter", interpreted.as_ref())] {
                for frame in 0..3 {
                    let actual = retained.snapshot(scene, width, height, scale, &input)?;
                    assert_canvas_pixels(
                        &actual,
                        &reference.rgba,
                        &format!(
                            "{backend} at {scale}x, clip {right}, rect {rect_clip}, frame {frame}"
                        ),
                    );
                }
            }
            let after = retained.vector_mask_stats();
            if right == 128.0 {
                assert_eq!(after.rasterized - before.rasterized, 1);
                assert!(after.reused > before.reused);
            } else {
                assert_eq!(after.rasterized, before.rasterized);
                assert_eq!(after.reused, before.reused);
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_clips_round_caps_dashes_and_joins_as_stroke_geometry()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let dynamic = load_mlir(&compiled.mlir)?.create("CanvasStrokedClipProbe")?;
    dynamic.invoke("exercise", &[])?;
    let mut aot = CanvasStrokedClipProbe::new();
    aot.invoke_exercise();
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for scale in [1.0_f32, 1.25, 1.5, 2.0, 3.0] {
        let frame =
            snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [104, 42], scale)?;
        let scale = f64::from(scale);
        for y in 0..frame.height {
            for x in 0..frame.width {
                let pixel = [f64::from(x), f64::from(y)];
                let mut area = 0.0;
                for (center, clip) in [
                    ([24.125, 8.0], [20.0, 4.25, 23.375, 11.75]),
                    ([-0.625, 8.0], [0.375, 5.625, 1.625, 10.375]),
                    ([23.5, 28.0], [20.0, 24.0, 22.375, 32.0]),
                    ([88.0, 14.0], [88.375, 12.125, 90.375, 13.875]),
                ] {
                    area += clipped_disk_area(pixel, scale, center, clip);
                }
                area +=
                    integrate_stroke_clip(pixel, scale, [48.375, 12.125, 50.375, 13.875], |_| {
                        [48.0 * scale, 50.0 * scale]
                    });
                area +=
                    integrate_stroke_clip(pixel, scale, [68.375, 12.125, 70.375, 13.875], |y| {
                        [68.0 * scale, 68.0 * scale + (y - 12.0 * scale)]
                    });
                let expected = [34.0, 170.0, 85.0, 255.0]
                    .map(|ink| (ink * area + 255.0 * (1.0 - area)).round() as u8);
                let actual = frame.pixel(x, y).ok_or("missing clipped stroke pixel")?;
                assert_pixel_close(actual, expected, &format!("stroke clip at {scale}x"), x, y);
            }
        }
    }
    Ok(())
}

fn clipped_disk_area(pixel: [f64; 2], scale: f64, center: [f64; 2], clip: [f64; 4]) -> f64 {
    let [cx, cy] = center.map(|coordinate| coordinate * scale);
    let radius = 2.0 * scale;
    integrate_stroke_clip(pixel, scale, clip, |y| {
        let span = (radius * radius - (y - cy).powi(2)).max(0.0).sqrt();
        [cx - span, cx + span]
    })
}

fn integrate_stroke_clip(
    [x, y]: [f64; 2],
    scale: f64,
    clip: [f64; 4],
    span: impl Fn(f64) -> [f64; 2],
) -> f64 {
    let [left, top, right, bottom] = clip.map(|coordinate| coordinate * scale);
    let left = left.max(x);
    let right = right.min(x + 1.0);
    let top = top.max(y);
    let bottom = bottom.min(y + 1.0);
    if left >= right || top >= bottom {
        return 0.0;
    }
    let step = (bottom - top) / 128.0;
    (0..128)
        .map(|i| {
            let [a, b] = span(top + (f64::from(i) + 0.5) * step);
            (right.min(b) - left.max(a)).max(0.0) * step
        })
        .sum()
}

#[test]
fn canvas_resolves_subpixel_winding_before_accumulating_coverage()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    const FILLED_RECTS: [[f64; 4]; 5] = [
        [4.125, 1.0, 4.875, 4.0],
        [4.125, 5.0, 4.375, 8.0],
        [4.625, 5.0, 4.875, 8.0],
        [4.125, 9.0, 4.375, 12.0],
        [4.625, 9.0, 4.875, 12.0],
    ];
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in [0, 1, 2, 3] {
        let mut aot = CanvasWindingPixelProbe::new();
        aot.set_mode(mode);
        aot.invoke_exercise();
        let interpreted = program.create("CanvasWindingPixelProbe")?;
        interpreted.set("mode", HostValue::Int(mode))?;
        interpreted.invoke("exercise", &[])?;
        for scale in [1.0_f32, 1.25, 1.5, 2.0, 3.0] {
            let image = snapshot_canvas_raster(
                &mut renderer,
                &aot.render(),
                &interpreted,
                [24, 20],
                scale,
            )?;
            let scale = f64::from(scale);
            let clip_right = if mode == 1 { 4.8125 } else { 24.0 };
            for y in 0..image.height {
                for x in 0..image.width {
                    let [px, py] = [f64::from(x), f64::from(y)];
                    let rectangles = FILLED_RECTS
                        .iter()
                        .map(|[l, t, r, b]| {
                            let w = ((r.min(clip_right) * scale).min(px + 1.0)
                                - (l * scale).max(px))
                            .max(0.0);
                            let h = ((b * scale).min(py + 1.0) - (t * scale).max(py)).max(0.0);
                            w * h
                        })
                        .sum::<f64>();
                    let crossed = integrate_stroke_clip(
                        [px, py],
                        scale,
                        [0.0, 13.0, clip_right, 17.0],
                        |y| {
                            let span = 0.1875 * (y - 15.0 * scale).abs();
                            [4.5 * scale - span, 4.5 * scale + span]
                        },
                    );
                    let triangle = integrate_stroke_clip(
                        [px, py],
                        scale,
                        [0.0, 0.625, clip_right, 2.125],
                        |y| {
                            let y = y / scale;
                            let left = if y < 0.875 {
                                11.0 - 9.0 * (y - 0.625)
                            } else {
                                8.75 + 1.1 * (y - 0.875)
                            };
                            let right = 11.0 - (0.875 / 1.5) * (y - 0.625);
                            [left * scale, right * scale]
                        },
                    );
                    let area = rectangles + crossed + triangle;
                    let expected = [34.0, 170.0, 85.0, 255.0]
                        .map(|ink| (ink * area + 255.0 * (1.0 - area)).round() as u8);
                    assert_pixel_close(
                        image.pixel(x, y).ok_or("missing Canvas winding pixel")?,
                        expected,
                        &format!("winding mode {mode} at {scale}x"),
                        x,
                        y,
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_dense_outlines_preserve_winding_and_intersections()
-> Result<(), Box<dyn std::error::Error>> {
    use std::fmt::Write;
    use xrack_interpreter::HostValue;
    use xrack_runtime::Length;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut parallel = String::new();
    for i in 0..1027 {
        let left = 8.125 + f64::from(i) / 64.0;
        let right = left + 65.0 / 256.0;
        write!(parallel, "M{left} 0 H{right} V4 H{left} Z ")?;
    }
    let repeated = "M1.25 0 H1.5 V4 H1.25 Z ".repeat(1027)
        + &"M3.25 0 H3.5 V4 H3.25 Z M3.25 0 V4 H3.5 V0 Z ".repeat(1027);
    let mut horizontal = String::new();
    let mut vertical = String::new();
    for cell in 0..800 {
        let base = f64::from(cell * 2);
        let [a, b, c, d] = [0.125, 0.375, 0.625, 0.875].map(|x| x + base);
        write!(
            horizontal,
            "M{a} 0 H{c} L{d} 4 H{a} Z M{b} 0 H{d} L{c} 4 H{b} Z "
        )?;
        write!(
            vertical,
            "M0 {a} V{c} L4 {d} V{a} Z M0 {b} V{d} L4 {c} V{b} Z "
        )?;
    }
    let mut crossed = String::new();
    // The distant square keeps the tall mask in its original orientation.
    const TALL_ANCHOR: &str = "M252 1 H253 V2 H252 Z ";
    let mut tall = TALL_ANCHOR.to_owned();
    for i in 0..600 {
        let a = 1.25 + f64::from(i % 96) / 256.0;
        let b = 1.875 + f64::from((i * 7 + i / 96) % 96) / 256.0;
        for (a, b) in [(a, b), (b, a)] {
            for (outline, width, bottom) in
                [(&mut crossed, 0.125, 4), (&mut tall, 5.0 / 256.0, 248)]
            {
                let right_top = a + width;
                let right_bottom = b + width;
                write!(
                    outline,
                    "M{a} 0 H{right_top} L{right_bottom} {bottom} H{b} Z "
                )?;
            }
        }
    }
    let mut crowded_row = tall.clone() + "M30 93.0078125 H34 V93.0546875 H30 Z ";
    for i in 0..12 {
        let x = 50 + i * 2;
        let top = 93.25 + f64::from(i) / 32.0;
        let bottom = top + 1.0 / 64.0;
        write!(crowded_row, "M{x} {top} H{} V{bottom} H{x} Z ", x + 1)?;
    }
    let mut clipped_tall = tall.clone();
    let mut path_clip = "M0 0 H5 V248 H0 Z ".to_owned();
    for base in [30.0, 300.0] {
        write!(
            clipped_tall,
            "M{} 93 H{} V94 H{} Z M{} 93 H{} V94 H{} Z ",
            base + 0.125,
            base + 0.375,
            base + 0.125,
            base + 12.125,
            base + 12.625,
            base + 12.125,
        )?;
        write!(
            path_clip,
            "M{} 92 H{} V96 H{} Z M{} 92 H{} V96 H{} Z ",
            base + 0.625,
            base + 6.0,
            base + 0.625,
            base + 12.375,
            base + 18.0,
            base + 12.375,
        )?;
    }
    let mut tile_pressure = tall.clone();
    let mut busy_clip = "M0 0 H5 V248 H0 Z ".to_owned();
    for tile in 0..14 {
        let x = f64::from(30 + tile * 256);
        write!(
            tile_pressure,
            "M{} 93 H{} V94 H{} Z ",
            x + 0.125,
            x + 0.375,
            x + 0.125
        )?;
        write!(
            busy_clip,
            "M{} 92 H{} V96 H{} Z ",
            x + 0.625,
            x + 6.0,
            x + 0.625
        )?;
    }
    // All of these contours share just one tile with the fill.
    for y in 10..110 {
        for x in 400..500 {
            write!(busy_clip, "M{x} {y} h0.25 v0.25 h-0.25 Z ")?;
        }
    }

    for even_odd in [false, true] {
        let outline = repeated.clone() + &parallel;
        // The parallel rectangles start on a 1/256px grid. Between those
        // points the winding is constant throughout the sampled row.
        let parallel_coverage = (0..256)
            .filter(|sample| {
                let point = 8.0 + (f64::from(*sample) + 0.5) / 256.0;
                let winding = (0..1027)
                    .filter(|i| {
                        let left = 8.125 + f64::from(*i) / 64.0;
                        (left..left + 65.0 / 256.0).contains(&point)
                    })
                    .count();
                if even_odd {
                    winding % 2 == 1
                } else {
                    winding > 0
                }
            })
            .count() as f64
            / 256.0;
        let crossing_coverage = if even_odd { 0.3125 } else { 0.65625 };
        let crossing_samples = [0, 2, 510, 512, 798, 1024, 1598];
        let mut render = |outline: &str,
                          clip: &str,
                          size: [u32; 2]|
         -> Result<Snapshot, Box<dyn std::error::Error>> {
            let [width, height] = size.map(|side| Length(f64::from(side)));
            let mut aot = CanvasDensePathProbe::new();
            aot.set_outline(outline.into());
            aot.set_path_clip(clip.into());
            aot.set_even_odd(even_odd);
            aot.set_draw_width(width);
            aot.set_draw_height(height);
            aot.invoke_exercise();
            let interpreted = program.create("CanvasDensePathProbe")?;
            interpreted.set("outline", HostValue::String(outline.into()))?;
            interpreted.set("path-clip", HostValue::String(clip.into()))?;
            interpreted.set("even-odd", HostValue::Bool(even_odd))?;
            interpreted.set("draw-width", HostValue::Length(width))?;
            interpreted.set("draw-height", HostValue::Length(height))?;
            interpreted.invoke("exercise", &[])?;
            snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, size, 1.0)
        };
        let assert_coverage = |image: &Snapshot, x, y, coverage: f64| {
            let expected = [34.0_f64, 170.0, 85.0, 255.0]
                .map(|ink| (ink * coverage + 255.0 * (1.0 - coverage)).round() as u8);
            assert_pixel_close(
                image.pixel(x, y).expect("Canvas dense path pixel"),
                expected,
                &format!("dense path, even-odd={even_odd}"),
                x,
                y,
            );
        };
        let image = render(&outline, "", [1604, 8])?;
        assert_coverage(&image, 1, 1, 0.25);
        assert_coverage(&image, 3, 1, 0.0);
        assert_coverage(&image, 8, 1, parallel_coverage);
        for (outline, transpose) in [(&horizontal, false), (&vertical, true)] {
            let size = if transpose { [8, 1604] } else { [1604, 8] };
            let image = render(outline, "", size)?;
            for position in crossing_samples {
                let (x, y) = if transpose {
                    (1, position)
                } else {
                    (position, 1)
                };
                assert_coverage(&image, x, y, crossing_coverage);
            }
        }
        // Independent integration of the filled horizontal intervals in
        // each pixel, using 1024 evenly spaced subrow midpoints.
        let short_expected = if even_odd {
            [0.2568, 0.0649]
        } else {
            [0.5156, 0.1343]
        };
        let tall_expected = if even_odd {
            [0.2577, 0.0125]
        } else {
            [0.5144, 0.0276]
        };
        for (outline, size, row, expected) in [
            (&crossed, [1604, 8], 1, short_expected),
            (&tall, [260, 252], 93, tall_expected),
        ] {
            let image = render(outline, "", size)?;
            for (x, coverage) in [1, 2].into_iter().zip(expected) {
                assert_coverage(&image, x, row, coverage);
            }
        }
        let wide = render(&tall, "", [260, 252])?;
        let narrow = render(
            tall.strip_prefix(TALL_ANCHOR)
                .ok_or("missing tall path anchor")?,
            "",
            [260, 252],
        )?;
        for y in 0..248 {
            for x in 1..3 {
                assert_pixel_close(
                    narrow.pixel(x, y).ok_or("missing transposed path pixel")?,
                    wide.pixel(x, y).ok_or("missing untransposed path pixel")?,
                    "sampled coverage across atlas orientations",
                    x,
                    y,
                );
            }
        }
        let image = render(&crowded_row, "", [260, 252])?;
        assert_coverage(&image, 31, 93, 3.0 / 64.0);
        let image = render(&clipped_tall, &path_clip, [320, 252])?;
        for (x, coverage) in [1, 2].into_iter().zip(tall_expected) {
            assert_coverage(&image, x, 93, coverage);
        }
        for (x, coverage) in [(30, 0.0), (42, 0.25), (300, 0.0), (312, 0.25)] {
            assert_coverage(&image, x, 93, coverage);
        }
        let image = render(&tile_pressure, &busy_clip, [3600, 252])?;
        for x in [30, 286, 3358] {
            assert_coverage(&image, x, 93, 0.0);
        }
    }
    Ok(())
}

#[test]
fn canvas_coverage_survives_mask_page_rollover_and_oversized_masks()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_renderer_wgpu::RenderDevice;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for prefill in [0, 250, 270] {
        let mut aot = CanvasMaskPressureProbe::new();
        aot.set_prefill(prefill);
        aot.invoke_exercise();
        let dynamic = program.create("CanvasMaskPressureProbe")?;
        dynamic.set("prefill", HostValue::Int(prefill))?;
        dynamic.invoke("exercise", &[])?;
        let aot = aot.render();
        let interpreted = dynamic.try_render()?;
        for scale in [1.0_f32, 1.25, 2.0] {
            let mut native = Renderer::with_device(device.clone())?;
            let mut interp = Renderer::with_device(device.clone())?;
            let [width, height] = [2604.0, 20.0].map(|side| (side * scale).round() as u32);
            let input = Interaction::default();
            let mut previous: Option<Snapshot> = None;
            for frame in 0..3 {
                let actual = native.snapshot(&aot, width, height, scale, &input)?;
                let dynamic = interp.snapshot(&interpreted, width, height, scale, &input)?;
                assert_canvas_coverage_pixels(&actual, &dynamic);
                if let Some(reference) = &previous {
                    assert_canvas_coverage_pixels(&actual, reference);
                }

                let scale = f64::from(scale);
                let short = format!("mask pressure {prefill}, scale {scale}, frame {frame}");
                let wide = format!("wide mask, pressure {prefill}, scale {scale}, frame {frame}");
                let tint = |coverage: f64| {
                    [34.0, 170.0, 85.0, 255.0]
                        .map(|ink| (ink * coverage + 255.0 * (1.0 - coverage)).round() as u8)
                };
                let y = (2.0 * scale) as u32;
                for x in (16.0 * scale).floor() as u32..(17.0 * scale).ceil() as u32 {
                    let left = f64::from(x);
                    let coverage =
                        ((16.875 * scale).min(left + 1.0) - (16.125 * scale).max(left)).max(0.0);
                    assert_pixel_close(
                        actual.pixel(x, y).ok_or("missing Canvas coverage pixel")?,
                        tint(coverage),
                        &short,
                        x,
                        y,
                    );
                }
                for y in (10.0 * scale).floor() as u32..(11.0 * scale).ceil() as u32 {
                    for x in 0..width {
                        let row = f64::from(y);
                        let bottom = 10.375 * scale + (f64::from(x) + 0.5) * 0.25 / 2600.0;
                        let coverage = if f64::from(x) < 2600.0 * scale {
                            (bottom.min(row + 1.0) - (10.125 * scale).max(row)).max(0.0)
                        } else {
                            0.0
                        };
                        assert_pixel_close(
                            actual.pixel(x, y).ok_or("missing Canvas wide fill pixel")?,
                            tint(coverage),
                            &wide,
                            x,
                            y,
                        );
                    }
                }
                previous = Some(actual);
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_preserves_path_clipping_when_the_mask_cache_is_full()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_runtime::Length;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = CanvasClipPressureProbe::new();
    let dynamic = program.create("CanvasClipPressureProbe")?;

    for scale in [1.0_f32, 1.25] {
        for left in [5.25, 5.375, 5.25] {
            aot.set_clip_x(Length(left));
            aot.invoke_exercise();
            dynamic.set("clip-x", HostValue::Length(Length(left)))?;
            dynamic.invoke("exercise", &[])?;
            let actual = snapshot_canvas_raster(
                &mut renderer,
                &aot.render(),
                &dynamic,
                [1400, 1350],
                scale,
            )?;
            let start = left * f64::from(scale);
            let x = start.floor() as u32;
            let coverage = 1.0 - start.fract();
            let edge = [34.0, 170.0, 85.0, 255.0]
                .map(|ink| (ink * coverage + 255.0 * (1.0 - coverage)).round() as u8);
            for row in 0..12 {
                let y = ((row * 3 + 1) as f32 * scale).ceil() as u32;
                assert_pixel_close(
                    actual.pixel(x, y).ok_or("missing Canvas clip mask pixel")?,
                    edge,
                    &format!("retained or transient clip at row {row}, {scale}x and {left}px"),
                    x,
                    y,
                );
                assert_eq!(actual.pixel(x - 1, y), Some([255; 4]));
                assert_eq!(actual.pixel(x + 1, y), Some([34, 170, 85, 255]));
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_intersects_nested_path_masks_before_sampling_coverage()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for (first_rect, bitmap) in [(false, false), (false, true), (true, false), (true, true)] {
        for disjoint in [false, true] {
            let mut aot = CanvasNestedClipProbe::new();
            aot.set_bitmap(bitmap);
            aot.set_disjoint(disjoint);
            aot.set_first_rect(first_rect);
            aot.invoke_exercise();
            let dynamic = program.create("CanvasNestedClipProbe")?;
            dynamic.set("bitmap", HostValue::Bool(bitmap))?;
            dynamic.set("disjoint", HostValue::Bool(disjoint))?;
            dynamic.set("first-rect", HostValue::Bool(first_rect))?;
            dynamic.invoke("exercise", &[])?;
            for scale in [1.0_f32, 1.25, 2.0] {
                let actual = snapshot_canvas_raster(
                    &mut renderer,
                    &aot.render(),
                    &dynamic,
                    [24, 16],
                    scale,
                )?;
                let scale = f64::from(scale);
                let from = (if disjoint { 4.75 } else { 4.375 }) * scale;
                let to = 4.625 * scale;
                let y = (4.0 * scale) as u32;
                let label = format!(
                    "nested clip {scale}x, first_rect={first_rect}, bitmap={bitmap}, disjoint={disjoint}"
                );
                for x in 0..actual.width {
                    let left = f64::from(x);
                    let coverage = (to.min(left + 1.0) - from.max(left)).max(0.0);
                    let expected = [34.0, 170.0, 85.0, 255.0]
                        .map(|ink| (ink * coverage + 255.0 * (1.0 - coverage)).round() as u8);
                    assert_pixel_close(
                        actual.pixel(x, y).ok_or("missing nested clip pixel")?,
                        expected,
                        &label,
                        x,
                        y,
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_sparse_clipped_paths_preserve_coverage_across_mask_tiles()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let dynamic = load_mlir(&compiled.mlir)?.create("CanvasSparseClipProbe")?;
    dynamic.invoke("exercise", &[])?;
    let mut aot = CanvasSparseClipProbe::new();
    aot.invoke_exercise();
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for scale in [1.0_f32, 1.25, 2.0] {
        let frame =
            snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [480, 220], scale)?;
        let scale = f64::from(scale);
        for y in 0..frame.height {
            for x in 0..frame.width {
                let [px, py] = [f64::from(x), f64::from(y)];
                let area = |[l, t, r, b]: [f64; 4]| {
                    let w = ((r * scale).min(px + 1.0) - (l * scale).max(px)).max(0.0);
                    let h = ((b * scale).min(py + 1.0) - (t * scale).max(py)).max(0.0);
                    w * h
                };
                let base = area([3.125, 190.125, 12.875, 205.375])
                    + area([175.125, 1.25, 460.375, 5.875])
                    - area([247.125, 2.75, 268.625, 4.375]);
                let overlay = area([252.375, 1.625, 260.625, 6.75]) * (128.0 / 255.0);
                let expected = [(34.0, 68.0), (170.0, 102.0), (85.0, 204.0), (255.0, 255.0)].map(
                    |(ink, tint)| {
                        let under = ink * base + 255.0 * (1.0 - base);
                        (tint * overlay + under * (1.0 - overlay)).round() as u8
                    },
                );
                let actual = frame.pixel(x, y).ok_or("missing sparse clip pixel")?;
                assert_pixel_close(actual, expected, "sparse Canvas clip", x, y);
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_clips_intersect_geometry_before_antialiasing() -> Result<(), Box<dyn std::error::Error>> {
    const RECTANGLES: [[f64; 4]; 8] = [
        [20.25, 22.0, 20.5, 26.0],
        [20.25, 30.0, 20.5, 34.0],
        [62.375, 12.75, 64.625, 16.75],
        [55.375, 31.25, 59.625, 33.5],
        [55.375, 39.5, 59.625, 41.75],
        [25.125, 5.75, 28.0, 6.375],
        [5.25, 31.125, 5.375, 34.0],
        [12.625, 31.125, 13.0, 34.0],
    ];
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let dynamic = load_mlir(&compiled.mlir)?.create("CanvasGeometricClipProbe")?;
    dynamic.invoke("exercise", &[])?;
    let mut aot = CanvasGeometricClipProbe::new();
    aot.invoke_exercise();
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for scale in [1.0_f32, 1.25, 1.5, 2.0, 3.0] {
        let frame =
            snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [80, 48], scale)?;
        let scale = f64::from(scale);
        for y in 0..frame.height {
            for x in 0..frame.width {
                let (px, py) = (f64::from(x), f64::from(y));
                let area = RECTANGLES
                    .iter()
                    .map(|[l, t, r, b]| {
                        let w = ((r * scale).min(px + 1.0) - (l * scale).max(px)).max(0.0);
                        let h = ((b * scale).min(py + 1.0) - (t * scale).max(py)).max(0.0);
                        w * h
                    })
                    .sum::<f64>()
                    + clipped_trapezoid_pixel_area(px, py, scale)
                    + clipped_triangle_pixel_area(px, py, scale)
                    + bow_tie_pixel_area(px, py, scale)
                    + clipped_circle_pixel_area(px, py, scale);
                let expected = [34.0, 170.0, 85.0, 255.0]
                    .map(|ink| (ink * area + 255.0 * (1.0 - area)).round() as u8);
                let pixel = frame.pixel(x, y).ok_or("missing Canvas pixel")?;
                assert_pixel_close(pixel, expected, &format!("geometry clip at {scale}x"), x, y);
            }
        }
    }
    Ok(())
}

fn clipped_trapezoid_pixel_area(x: f64, y: f64, scale: f64) -> f64 {
    let left = x.max(40.25 * scale);
    let top = y.max(14.0 * scale);
    let bottom = (y + 1.0).min(18.0 * scale);
    let width = x + 1.0 - left;
    if width <= 0.0 || bottom <= top {
        return 0.0;
    }
    // The slanted right edge is x = y + 28 in logical pixels. Integrate
    // the width it leaves inside this device pixel over the covered rows.
    ramp_integral(bottom + 28.0 * scale - left, width)
        - ramp_integral(top + 28.0 * scale - left, width)
}

fn clipped_triangle_pixel_area(x: f64, y: f64, scale: f64) -> f64 {
    let left = x.max(15.5 * scale);
    let top = y.max(10.25 * scale);
    let bottom = (y + 1.0).min(13.25 * scale);
    let width = (x + 1.0).min(18.5 * scale) - left;
    if width <= 0.0 || bottom <= top {
        return 0.0;
    }
    // The triangle's right edge is x = 28 - y.
    ramp_integral(28.0 * scale - top - left, width)
        - ramp_integral(28.0 * scale - bottom - left, width)
}

fn ramp_integral(end: f64, width: f64) -> f64 {
    (end.max(0.0).powi(2) - (end - width).max(0.0).powi(2)) * 0.5
}

fn bow_tie_pixel_area(x: f64, y: f64, scale: f64) -> f64 {
    let top = y.max(6.0 * scale);
    let bottom = (y + 1.0).min(14.0 * scale);
    let crossing = 10.0 * scale;
    // The two diagonal boundaries exchange sides at y = 10.
    let integral = |lo, hi| {
        ramp_integral(84.0 * scale - lo - x, 1.0)
            - ramp_integral(84.0 * scale - hi - x, 1.0)
            - ramp_integral(64.0 * scale + hi - x, 1.0)
            + ramp_integral(64.0 * scale + lo - x, 1.0)
    };
    let above = if top < bottom.min(crossing) {
        integral(top, bottom.min(crossing))
    } else {
        0.0
    };
    let below = if top.max(crossing) < bottom {
        -integral(top.max(crossing), bottom)
    } else {
        0.0
    };
    above + below
}

fn clipped_circle_pixel_area(x: f64, y: f64, scale: f64) -> f64 {
    let left = x.max(30.125 * scale);
    let right = (x + 1.0).min(30.625 * scale);
    let top = y.max(37.0 * scale);
    let bottom = (y + 1.0).min(39.0 * scale);
    if left >= right || top >= bottom {
        return 0.0;
    }
    // Integrate the circle's right edge over the rows of the flat stroke.
    // At most one device row is integrated, near the circle's widest point.
    let radius = 8.0 * scale;
    let step = (bottom - top) / 128.0;
    (0..128)
        .map(|i| {
            let dy = top + (f64::from(i) + 0.5) * step - 38.0 * scale;
            let edge = 22.375 * scale + (radius * radius - dy * dy).sqrt();
            (right.min(edge) - left).max(0.0) * step
        })
        .sum()
}

#[test]
fn canvas_long_hairlines_preserve_coverage_across_mask_tiles_and_readback()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let dynamic = load_mlir(&compiled.mlir)?.create("CanvasLongHairlineProbe")?;
    let mut aot = CanvasLongHairlineProbe::new();
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let size = [516, 516];
    let origin = [240, 240];
    for scale in [1.0_f32, 1.25, 2.0] {
        aot.set_reference(true);
        dynamic.set("reference", xrack_interpreter::HostValue::Bool(true))?;
        let expected = snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, size, scale)?;
        if scale == 1.0 {
            assert_pixel_close(
                expected.pixel(256, 256).ok_or("missing center pixel")?,
                [172, 172, 172, 255],
                "reference hairline",
                256,
                256,
            );
        }

        aot.set_reference(false);
        dynamic.set("reference", xrack_interpreter::HostValue::Bool(false))?;
        let scene = aot.render();
        let actual = snapshot_canvas_raster(&mut renderer, &scene, &dynamic, size, scale)?;
        assert_canvas_pixels(&actual, &expected.rgba, "long hairline and equivalent fill");

        let dynamic_scene = dynamic.try_render()?;
        let captured = renderer.snapshot_canvas(&scene, "drawing", origin, [48, 48], scale)?;
        let interpreted =
            renderer.snapshot_canvas(&dynamic_scene, "drawing", origin, [48, 48], scale)?;
        assert_canvas_coverage_pixels(&captured, &interpreted);
        let offset = (origin[0] as f32 * scale).round() as u32;
        for y in 0..captured.height {
            for x in 0..captured.width {
                let pixel = captured
                    .pixel(x, y)
                    .ok_or("missing captured hairline pixel")?;
                let reference = expected
                    .pixel(x + offset, y + offset)
                    .ok_or("missing window pixel")?;
                assert_pixel_close(pixel, reference, "cropped hairline", x, y);
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_round_hairline_covers_only_the_capsule_pixels() -> Result<(), Box<dyn std::error::Error>>
{
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let dynamic = load_mlir(&compiled.mlir)?.create("CanvasRoundHairlineProbe")?;
    let aot = CanvasRoundHairlineProbe::new();
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let frame = snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [8, 8], 1.0)?;
    // The short stroke and its two semicircular caps lie in the same pixel.
    let coverage = 0.25 * 0.25 + std::f64::consts::PI * 0.125_f64.powi(2);
    let gray = ((1.0 - coverage) * 255.0).round() as u8;
    for y in 0..frame.height {
        for x in 0..frame.width {
            let actual = frame.pixel(x, y).ok_or("missing round hairline pixel")?;
            if (x, y) == (4, 6) {
                assert_pixel_close(actual, [gray, gray, gray, 255], "round hairline", x, y);
            } else {
                assert_eq!(actual, [255; 4], "round hairline ink leaked at ({x}, {y})");
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_fills_clips_and_short_strokes_match_device_pixel_coverage()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for scale in [1.0_f32, 1.25, 1.5, 2.0, 3.0] {
        for hard in [false, true] {
            let mut render = |reference| -> Result<Snapshot, Box<dyn std::error::Error>> {
                let mut aot = CanvasShortFlatStrokeProbe::new();
                aot.set_hard(hard);
                aot.set_reference(reference);
                aot.invoke_exercise();
                let dynamic = program.create("CanvasShortFlatStrokeProbe")?;
                dynamic.set("hard", HostValue::Bool(hard))?;
                dynamic.set("reference", HostValue::Bool(reference))?;
                dynamic.invoke("exercise", &[])?;
                let input = Interaction::default();
                let size = ((80.0 * scale) as u32, (48.0 * scale) as u32, scale);
                let native = renderer.snapshot(&aot.render(), size.0, size.1, size.2, &input)?;
                let interpreted = renderer.snapshot(
                    dynamic.try_render()?.as_ref(),
                    size.0,
                    size.1,
                    size.2,
                    &input,
                )?;
                assert_canvas_coverage_pixels(&native, &interpreted);
                Ok(native)
            };
            let expected = render(true)?;
            let actual = render(false)?;
            if !hard {
                assert_ne!(
                    actual.pixel((20.8 * scale) as u32, (8.0 * scale) as u32),
                    Some([255; 4]),
                );
                // Check partial pixels at the two sides and at a corner of
                // each rectangle against their geometric overlap.
                for bounds in [[47.125, 53.375, 30.0, 34.0], [7.125, 13.375, 12.0, 20.0]] {
                    let [left, right, top, bottom] = bounds.map(|edge| edge * scale);
                    for x in [left as u32, right as u32] {
                        for y in [top as u32, ((top + bottom) * 0.5) as u32, bottom as u32] {
                            let x_coverage = right.min(x as f32 + 1.0) - left.max(x as f32);
                            let y_coverage = bottom.min(y as f32 + 1.0) - top.max(y as f32);
                            let coverage = x_coverage * y_coverage;
                            let pixel = [34.0, 170.0, 85.0, 255.0].map(|ink| {
                                (ink * coverage + 255.0 * (1.0 - coverage)).round() as u8
                            });
                            for (label, frame) in [("fill", &expected), ("stroke or clip", &actual)]
                            {
                                let rendered = frame.pixel(x, y).ok_or("missing coverage pixel")?;
                                assert_pixel_close(rendered, pixel, label, x, y);
                            }
                        }
                    }
                }
            }
            assert_canvas_pixels(
                &actual,
                &expected.rgba,
                &format!("Canvas coverage at {scale}x, hard coverage {hard}"),
            );
        }
    }
    Ok(())
}

#[test]
fn clear_uses_geometry_for_transparent_canvas_paths() -> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let interpreted = load_mlir(&compiled.mlir)?.create("CanvasClearProbe")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    let aot = renderer.snapshot(&CanvasClearProbe::new().render(), 80, 40, 1.0, &input)?;
    let dynamic = renderer.snapshot(interpreted.try_render()?.as_ref(), 80, 40, 1.0, &input)?;
    assert_canvas_coverage_pixels(&aot, &dynamic);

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
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let interpreted = load_mlir(&compiled.mlir)?.create("CanvasCoverageProbe")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    let aot = renderer.snapshot(&CanvasCoverageProbe::new().render(), 112, 40, 1.0, &input)?;
    let dynamic = renderer.snapshot(interpreted.try_render()?.as_ref(), 112, 40, 1.0, &input)?;
    assert_canvas_coverage_pixels(&aot, &dynamic);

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
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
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
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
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
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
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
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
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
    // About 96.96% of this device pixel is covered by the grey shadow,
    // with the red background visible through the rest.
    assert_pixel_close(
        reference.pixel(80, 31).ok_or("missing shadow edge")?,
        [24, 16, 16, 255],
        "transformed shadow edge coverage",
        80,
        31,
    );
    assert_eq!(reference.pixel(79, 32), Some([17, 17, 17, 255]));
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

fn assert_canvas_coverage_pixels(actual: &Snapshot, reference: &Snapshot) {
    assert_eq!(actual.rgba.len(), reference.rgba.len());
    // Independent Metal draws of the same scene can round an antialiased
    // edge differently by one RGBA8 step.
    let largest_delta = actual
        .rgba
        .iter()
        .zip(&reference.rgba)
        .map(|(left, right)| left.abs_diff(*right))
        .max()
        .unwrap_or_default();
    assert!(
        largest_delta <= 1,
        "Canvas coverage channel difference: {largest_delta}"
    );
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
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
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
fn canvas_readbacks_and_retained_viewport_keep_inherited_text_direction()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_runtime::Length;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let half = |frame: &Snapshot, x: usize| -> Vec<u8> {
        frame
            .rgba
            .chunks_exact(160 * 4)
            .flat_map(|row| row[x * 4..(x + 80) * 4].iter().copied())
            .collect()
    };
    let sample = |renderer: &mut Renderer,
                  aot: &mut CanvasTextDirectionProbe,
                  interpreted: &Instance|
     -> Result<(), Box<dyn std::error::Error>> {
        {
            let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(aot.render()));
            aot.invoke_sample();
        }
        {
            let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
            interpreted.invoke("sample", &[])?;
        }
        Ok(())
    };
    let check_direction = |pixels: &[u8], rtl: bool| {
        for (top, bottom, on_left) in [(0, 23, rtl), (25, 50, !rtl)] {
            let mut counts = [0; 2];
            for row in pixels.chunks_exact(80 * 4).take(bottom).skip(top) {
                for (x, pixel) in row.chunks_exact(4).enumerate() {
                    if pixel != [255; 4] {
                        counts[usize::from(x >= 40)] += 1;
                    }
                }
            }
            assert!(
                counts[usize::from(!on_left)] > 20,
                "Canvas text missing: {counts:?}"
            );
            assert_eq!(
                counts[usize::from(on_left)],
                0,
                "wrong Canvas text side: {counts:?}"
            );
        }
    };
    let draw = |renderer: &mut Renderer, scene: &Node| {
        renderer.snapshot(scene, 160, 50, 1.0, &Interaction::default())
    };

    for rtl in [false, true] {
        let mut aot = CanvasTextDirectionProbe::new();
        aot.set_rtl(rtl);
        let interpreted = program.create("CanvasTextDirectionProbe")?;
        interpreted.set("rtl", HostValue::Bool(rtl))?;
        // Host callbacks can read before the mount ID is delivered.
        sample(&mut renderer, &mut aot, &interpreted)?;
        check_direction(aot.get_current().rgba(), rtl);
        check_direction(aot.get_copied().rgba(), rtl);

        renderer.prepare_canvas_frame(&aot.render());
        renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref());
        let aot_scene = aot.render();
        let dynamic_scene = interpreted.try_render()?;
        let window = draw(&mut renderer, &aot_scene)?;
        let dynamic_window = draw(&mut renderer, &dynamic_scene)?;
        assert_canvas_pixels(
            &dynamic_window,
            &window.rgba,
            "Canvas direction in the window",
        );
        let expected = half(&window, 0);
        check_direction(&expected, rtl);
        check_direction(&half(&window, 80), rtl);
        for scene in [&aot_scene, dynamic_scene.as_ref()] {
            let local = renderer.snapshot_canvas(scene, "drawing", [0, 0], [80, 50], 1.0)?;
            assert_canvas_pixels(&local, &expected, "Canvas inherited direction in snapshot");
        }
        sample(&mut renderer, &mut aot, &interpreted)?;
        for (name, value) in [("current", aot.get_current()), ("copied", aot.get_copied())] {
            assert_eq!([value.width(), value.height()], [80, 50]);
            check_direction(value.rgba(), rtl);
            let HostValue::TextureData2D(dynamic) = interpreted.get(name)? else {
                return Err("missing synchronous Canvas readback".into());
            };
            assert!(
                value.rgba() == dynamic.rgba(),
                "{name} differs in interpreter"
            );
        }

        aot.set_hidden(true);
        interpreted.set("hidden", HostValue::Bool(true))?;
        aot.invoke_capture();
        interpreted.invoke("capture", &[])?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            for scene in [&aot.render(), interpreted.try_render()?.as_ref()] {
                let frame = draw(&mut renderer, scene)?;
                renderer.finish_canvas_frame(scene, &frame.layout);
            }
            assert_eq!(aot.get_failure(), "");
            assert_eq!(
                interpreted.get("failure")?,
                HostValue::String(String::new())
            );
            if let HostValue::TextureData2D(dynamic) = interpreted.get("queued")?
                && dynamic.is_valid()
                && aot.get_queued().is_valid()
            {
                check_direction(aot.get_queued().rgba(), rtl);
                assert!(
                    dynamic.rgba() == aot.get_queued().rgba(),
                    "queued direction differs"
                );
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Canvas readback did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }

        aot.set_hidden(false);
        interpreted.set("hidden", HostValue::Bool(false))?;
        aot.set_location(Length(180.0));
        aot.set_rtl(!rtl);
        interpreted.set("location", HostValue::Length(Length(180.0)))?;
        interpreted.set("rtl", HostValue::Bool(!rtl))?;
        for scene in [&aot.render(), interpreted.try_render()?.as_ref()] {
            let frame = draw(&mut renderer, scene)?;
            assert_eq!(
                half(&frame, 0),
                expected,
                "retained Canvas changed direction"
            );
        }
        sample(&mut renderer, &mut aot, &interpreted)?;
        check_direction(aot.get_current().rgba(), rtl);
        let HostValue::TextureData2D(dynamic) = interpreted.get("current")? else {
            return Err("missing retained Canvas readback".into());
        };
        assert!(
            aot.get_current().rgba() == dynamic.rgba(),
            "retained readback differs"
        );
    }
    Ok(())
}

#[test]
fn canvas_painted_tracks_presented_clips_device_scale_and_typography()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for tiled in [false, true] {
        let mut aot = CanvasPaintedPresentationProbe::new();
        let interpreted = program.create("CanvasPaintedPresentationProbe")?;
        aot.set_tiled(tiled);
        interpreted.set("tiled", HostValue::Bool(tiled))?;
        renderer.prepare_canvas_frame(&aot.render());
        renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref());
        let mut small_text_pixels = 0;
        for (rounded, large_font, scale, expected) in [
            (false, false, 1, [1, 1]),
            (false, true, 1, [1, 2]),
            (true, true, 1, [2, 2]),
            (true, true, 2, [3, 3]),
            (true, true, 2, [3, 3]),
        ] {
            renderer.set_text_scale(if large_font { 1.6 } else { 1.0 });
            aot.set_rounded(rounded);
            interpreted.set("rounded", HostValue::Bool(rounded))?;
            let mut text_pixels = [0; 2];
            for (index, scene) in [&aot.render(), interpreted.try_render()?.as_ref()]
                .into_iter()
                .enumerate()
            {
                let snapshot = renderer.snapshot(
                    scene,
                    64 * scale,
                    28 * scale,
                    scale as f32,
                    &Interaction::default(),
                )?;
                assert_eq!(
                    snapshot.pixel(0, 0),
                    Some(if rounded { [255; 4] } else { [255, 0, 0, 255] })
                );
                text_pixels[index] = snapshot
                    .rgba
                    .chunks_exact(64 * scale as usize * 4)
                    .flat_map(|row| row[20 * scale as usize * 4..].chunks_exact(4))
                    .filter(|pixel| pixel[0] < 128)
                    .count();
                renderer.finish_canvas_frame(scene, &snapshot.layout);
            }
            assert_eq!(text_pixels[0], text_pixels[1]);
            if !large_font {
                small_text_pixels = text_pixels[0];
                assert!(small_text_pixels > 0);
            } else {
                assert!(text_pixels[0] > small_text_pixels);
            }
            assert_eq!(
                [aot.get_rectangle_paints(), aot.get_text_paints()],
                expected
            );
            for (name, count) in ["rectangle-paints", "text-paints"]
                .into_iter()
                .zip(expected)
            {
                assert_eq!(interpreted.get(name)?, HostValue::Int(count), "{name}");
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_painted_tracks_resolved_layout_and_empty_viewport_restoration()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_layout::LayoutObservers;
    use xrack_runtime::Length;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for follow_width in [true, false] {
        let mut aot = canvas_clear_ui::CanvasSnapshotAnchorsProbe::new();
        let dynamic = program.create("CanvasSnapshotAnchorsProbe")?;
        aot.set_follow_width(follow_width);
        aot.set_follow_height(true);
        dynamic.set("follow-width", HostValue::Bool(follow_width))?;
        dynamic.set("follow-height", HostValue::Bool(true))?;
        let mut observers = [LayoutObservers::default(), LayoutObservers::default()];
        for (width, completed, publish_layout) in [
            (0.0, 0, false),
            (12.0, 1, false),
            (26.0, 2, true),
            (26.0, 2, false),
            (0.0, 2, false),
            (26.0, if follow_width { 3 } else { 2 }, false),
        ] {
            aot.set_frame_width(Length(width));
            dynamic.set("frame-width", HostValue::Length(Length(width)))?;
            for (scene, observers) in [&aot.render(), dynamic.try_render()?.as_ref()]
                .into_iter()
                .zip(&mut observers)
            {
                let frame = renderer.snapshot(scene, 84, 20, 1.0, &Interaction::default())?;
                let expected = if width > 16.0 {
                    [255, 0, 0, 255]
                } else {
                    [255; 4]
                };
                assert_eq!(frame.pixel(16, 6), Some(expected));
                renderer.finish_canvas_frame(scene, &frame.layout);
                assert!(!renderer.finish_canvas_frame(scene, &frame.layout));
                if publish_layout {
                    observers.sync(scene, &frame.layout);
                }
            }
            assert_eq!(
                aot.get_completed(),
                completed,
                "AOT layout width {width}, implicit {follow_width}"
            );
            assert_eq!(
                dynamic.get("completed")?,
                HostValue::Int(completed),
                "interpreter layout width {width}, implicit {follow_width}"
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_retained_viewport_keeps_last_visible_typography() -> Result<(), Box<dyn std::error::Error>>
{
    check_retained_viewport_typography(None, false)?;
    check_retained_viewport_typography(Some(0), false)?;
    check_retained_viewport_typography(Some(0), true)
}

fn check_retained_viewport_typography(
    layer_budget: Option<u64>,
    bundled: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::Length;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(device.clone())?;
    if let Some(budget) = layer_budget {
        renderer.set_layer_budget(budget);
    }
    let mut aot = CanvasViewportFontProbe::new();
    let dynamic = program.create("CanvasViewportFontProbe")?;
    let width = if layer_budget == Some(0) {
        // Keep the replay path active even if an auxiliary renderer has its
        // own allocation budget.
        f64::from(renderer.device.limits().max_texture_dimension_2d) + 64.0
    } else {
        80.0
    };
    aot.set_viewport_width(Length(width));
    dynamic.set("viewport-width", HostValue::Length(Length(width)))?;
    if bundled {
        aot.set_sample_text("OORX".into());
        dynamic.set("sample-text", HostValue::String("OORX".into()))?;
    }
    renderer.prepare_canvas_frame(&aot.render());
    renderer.prepare_canvas_frame(dynamic.try_render()?.as_ref());
    let first = snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [80, 50], 1.0)?;
    aot.set_alternate(true);
    dynamic.set("alternate", HostValue::Bool(true))?;
    let visible = if bundled {
        static FONTS: xrack_runtime::EmbeddedFonts =
            xrack_runtime::EmbeddedFonts::new(&[include_bytes!(
                "../../../examples/puzzle3d/fonts/xrack-outline-example.ttf"
            )]);
        let bundled_scene = |mut scene: Node| {
            scene.set_embedded_fonts(&FONTS);
            scene.properties.insert(
                "default-font-family",
                String::from("XRack Outline Example").into(),
            );
            scene
        };
        let input = Interaction::default();
        let aot = renderer.snapshot(&bundled_scene(aot.render()), 80, 50, 1.0, &input)?;
        let interpreted = renderer.snapshot(
            &bundled_scene(dynamic.try_render()?.as_ref().clone()),
            80,
            50,
            1.0,
            &input,
        )?;
        assert_canvas_pixels(&interpreted, &aot.rgba, "bundled Canvas font");
        aot
    } else {
        snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [80, 50], 1.0)?
    };
    assert_ne!(
        first.rgba, visible.rgba,
        "font change must affect the visible Canvas"
    );

    aot.set_alternate(false);
    let outside = Length(width + 100.0);
    aot.set_location(outside);
    dynamic.set("alternate", HostValue::Bool(false))?;
    dynamic.set("location", HostValue::Length(outside))?;
    renderer.set_text_scale(1.35);
    renderer.set_system_bold_text(true);
    let outside = aot.render();
    let interpreted = dynamic.try_render()?;
    // Read before painting the offscreen viewport, while only the saved
    // commands and their typography are available.
    for scene in [&outside, interpreted.as_ref()] {
        let capture = renderer.snapshot_canvas(scene, "drawing", [0, 0], [80, 50], 1.0)?;
        assert_canvas_pixels(&capture, &visible.rgba, "retained Canvas Rust readback");
    }
    {
        let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(outside.clone()));
        aot.invoke_sample();
    }
    {
        let _scope = renderer.canvas_callback_scope(interpreted);
        dynamic.invoke("sample", &[])?;
    }
    assert_eq!(aot.get_pixels().rgba(), visible.rgba);
    let HostValue::TextureData2D(pixels) = dynamic.get("pixels")? else {
        return Err("missing retained Canvas pixels".into());
    };
    assert_eq!(pixels.rgba(), visible.rgba);
    let retained = snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [80, 50], 1.0)?;
    assert_canvas_pixels(&retained, &visible.rgba, "retained Canvas window");

    aot.set_show_live_text(true);
    dynamic.set("show-live-text", HostValue::Bool(true))?;
    let mixed = snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [80, 50], 1.0)?;
    aot.set_location(Length(0.0));
    dynamic.set("location", HostValue::Length(Length(0.0)))?;
    let returned = snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [80, 50], 1.0)?;
    assert_ne!(
        returned.rgba, mixed.rgba,
        "visible Canvas kept its previous typography"
    );
    let live = 80 * 36 * 4;
    assert_ne!(
        &mixed.rgba[live..],
        &retained.rgba[live..],
        "live child text"
    );
    assert_eq!(
        &mixed.rgba[live..],
        &returned.rgba[live..],
        "the child must use the current typography after replay"
    );
    let mut fresh = Renderer::with_device(device)?;
    fresh.set_text_scale(1.35);
    fresh.set_system_bold_text(true);
    let expected = fresh.snapshot(&aot.render(), 80, 50, 1.0, &Interaction::default())?;
    assert_canvas_pixels(
        &returned,
        &expected.rgba,
        "current typography after retained Canvas",
    );
    Ok(())
}

#[test]
fn canvas_snapshots_inherit_the_window_font() -> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let aot = CanvasDefaultFontProbe::new();
    let interpreted = program.create("CanvasDefaultFontProbe")?;
    let aot_scene = aot.render();
    let dynamic_scene = interpreted.try_render()?;
    let reference = snapshot_canvas_raster(&mut renderer, &aot_scene, &interpreted, [80, 44], 1.0)?;
    assert!(
        reference
            .rgba
            .chunks_exact(4)
            .filter(|px| px[0] < 250)
            .count()
            > 20
    );
    for scene in [&aot_scene, dynamic_scene.as_ref()] {
        let canvas = renderer.snapshot_canvas(scene, "drawing", [0, 0], [80, 44], 1.0)?;
        assert_canvas_pixels(&canvas, &reference.rgba, "Canvas default-font snapshot");
    }
    Ok(())
}

#[test]
fn canvas_retained_viewport_reuses_gradient_pixels_after_resizing()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_runtime::{Color, Component, Length, TextureData2D};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for textured in [false, true] {
        let mut aot = canvas_clear_ui::CanvasRetainedGradientProbe::new();
        let dynamic = program.create("CanvasRetainedGradientProbe")?;
        aot.set_textured(textured);
        dynamic.set("textured", HostValue::Bool(textured))?;
        assert!(renderer.prepare_canvas_frame(&aot.render()));
        assert!(renderer.prepare_canvas_frame(dynamic.try_render()?.as_ref()));
        let sample = |renderer: &mut Renderer,
                      aot: &mut canvas_clear_ui::CanvasRetainedGradientProbe|
         -> Result<TextureData2D, Box<dyn std::error::Error>> {
            {
                let _scope = renderer.canvas_callback_scope(aot.render_shared());
                aot.invoke_sample();
            }
            {
                let _scope = renderer.canvas_callback_scope(dynamic.try_render()?);
                dynamic.invoke("sample", &[])?;
            }
            let pixels = aot.get_pixels();
            let HostValue::TextureData2D(other) = dynamic.get("pixels")? else {
                return Err("missing interpreted retained Canvas pixels".into());
            };
            assert_eq!([pixels.width(), pixels.height()], [42, 22]);
            assert_eq!([other.width(), other.height()], [42, 22]);
            assert!(
                pixels.rgba() == other.rgba(),
                "AOT and interpreter pixels differ"
            );
            assert_eq!(
                dynamic.get("content-pixel")?,
                HostValue::Color(aot.get_content_pixel())
            );
            Ok(pixels)
        };
        snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [64, 32], 1.25)?;
        let before = sample(&mut renderer, &mut aot)?;
        assert_eq!(before.pixel(20, 12).0 & 255, 64);
        if textured {
            assert_eq!(before.pixel(12, 5), Color(0x3366ffff));
        }

        aot.set_viewport_x(Length(200.0));
        aot.set_replaced(true);
        dynamic.set("viewport-x", HostValue::Length(Length(200.0)))?;
        dynamic.set("replaced", HostValue::Bool(true))?;
        let offscreen = sample(&mut renderer, &mut aot)?;
        assert_eq!(aot.get_content_pixel(), Color(0x00ff00ff));
        let check = |actual: &TextureData2D, step| {
            let mismatch = actual
                .rgba()
                .chunks_exact(4)
                .zip(before.rgba().chunks_exact(4))
                .enumerate()
                .find(|(index, (a, b))| {
                    let x = index % before.width() as usize;
                    let y = index / before.width() as usize;
                    if textured && (10..=14).contains(&x) && (4..=8).contains(&y) {
                        // Independent draws can round the fractional texture edge by
                        // one step. Compare premultiplied channels at that edge.
                        let premultiply =
                            |channel, alpha| (u16::from(channel) * u16::from(alpha) + 127) / 255;
                        a[3].abs_diff(b[3]) > 1
                            || a[..3].iter().zip(&b[..3]).any(|(&left, &right)| {
                                premultiply(left, a[3]).abs_diff(premultiply(right, b[3])) > 1
                            })
                    } else {
                        a != b
                    }
                });
            assert!(
                mismatch.is_none(),
                "{step}, textured={textured}: pixel {mismatch:?}"
            );
        };
        check(&offscreen, "after moving outside");

        aot.set_viewport_width(Length(20.0));
        dynamic.set("viewport-width", HostValue::Length(Length(20.0)))?;
        snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [64, 32], 2.0)?;
        let resized = sample(&mut renderer, &mut aot)?;
        check(&resized, "after changing size and device scale");
    }
    Ok(())
}

#[test]
fn canvas_retained_viewport_ignores_fully_transparent_frames()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_runtime::{Color, ItemKind, Length};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for transparent_ancestor in [false, true] {
        let mut aot = canvas_clear_ui::CanvasRetainedGradientProbe::new();
        let dynamic = program.create("CanvasRetainedGradientProbe")?;
        assert!(renderer.prepare_canvas_frame(&aot.render()));
        assert!(renderer.prepare_canvas_frame(dynamic.try_render()?.as_ref()));
        let before = snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [64, 32], 1.0)?;

        aot.set_replaced(true);
        dynamic.set("replaced", HostValue::Bool(true))?;
        for mut scene in [aot.render(), dynamic.try_render()?.as_ref().clone()] {
            let index = scene
                .children
                .iter()
                .position(|child| child.element_id() == Some("drawing"))
                .ok_or("missing Canvas drawing")?;
            if transparent_ancestor {
                let mut parent = Node::new(ItemKind::Rectangle, None);
                parent.properties.insert("width", Length(64.0).into());
                parent.properties.insert("height", Length(32.0).into());
                parent.properties.insert("opacity", 0.0.into());
                parent.children.push(scene.children.remove(index));
                scene.children.insert(index, parent);
            } else {
                scene.children[index]
                    .properties
                    .insert("opacity", 0.0.into());
            }
            let clear = renderer.snapshot(&scene, 64, 32, 1.0, &Interaction::default())?;
            assert_eq!(clear.pixel(16, 10), clear.pixel(60, 25));
        }

        aot.set_viewport_x(Length(200.0));
        dynamic.set("viewport-x", HostValue::Length(Length(200.0)))?;
        for scene in [aot.render(), dynamic.try_render()?.as_ref().clone()] {
            let retained = renderer.snapshot(&scene, 64, 32, 1.0, &Interaction::default())?;
            assert_eq!(
                retained.pixel(16, 10),
                before.pixel(16, 10),
                "transparent ancestor: {transparent_ancestor}"
            );
            let pixels = renderer.snapshot_canvas(&scene, "drawing", [0, 0], [24, 16], 1.0)?;
            assert_eq!(pixels.pixel(16, 10).map(|rgba| rgba[3]), Some(64));
        }
        aot.set_viewport_x(Length(9.0));
        dynamic.set("viewport-x", HostValue::Length(Length(9.0)))?;
        let current =
            snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [64, 32], 1.0)?;
        assert_eq!(
            current.pixel(16, 10),
            Some(Color(0x00ff00ff).0.to_be_bytes())
        );
    }
    Ok(())
}

#[test]
fn canvas_named_texture_keeps_its_local_viewport_outside_window_clips()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_runtime::{Color, Length};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut aot = canvas_clear_ui::CanvasSnapshotAnchorsProbe::new();
    let dynamic = program.create("CanvasSnapshotAnchorsProbe")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    let red = [255, 0, 0, 255];
    let white = [255; 4];
    for (width, y, border, completed) in [
        (36.0, 0.0, 0.0, 1),
        (36.0, 0.0, 5.0, 1),
        (28.0, 28.0, 0.0, 2),
    ] {
        aot.set_frame_width(Length(width));
        dynamic.set("frame-width", HostValue::Length(Length(width)))?;
        for mut scene in [aot.render(), dynamic.try_render()?.as_ref().clone()] {
            let parent = scene
                .children
                .first_mut()
                .ok_or("missing parent of Canvas source")?;
            parent.properties.insert("y", Length(y).into());
            parent.properties.insert("clip", true.into());
            parent
                .properties
                .insert("border-width", Length(border).into());
            parent.properties.insert("border-color", Color(0).into());
            let frame = renderer.snapshot(&scene, 84, 20, 1.0, &input)?;
            let label = format!("parent y={y}, border={border}");
            assert_eq!(
                frame.pixel(8, 3),
                Some(if y == 0.0 && border == 0.0 {
                    red
                } else {
                    white
                }),
                "{label}"
            );
            assert_eq!(frame.pixel(52, 3), Some(red), "sampled texture, {label}");
            assert_eq!(
                frame.pixel(74, 6),
                Some(if width > 30.0 { red } else { white }),
                "{label}"
            );
            assert_eq!(frame.pixel(44, 0), Some(white), "source rounding, {label}");
            renderer.finish_canvas_frame(&scene, &frame.layout);
            let sampled = renderer.snapshot_canvas(&scene, "consumer", [0, 0], [40, 20], 1.0)?;
            assert_eq!(sampled.pixel(8, 3), Some(red), "isolated consumer, {label}");
            assert_eq!(
                sampled.pixel(30, 6),
                Some(if width > 30.0 { red } else { [0; 4] }),
                "{label}"
            );
        }
        assert_eq!(aot.get_completed(), completed);
        assert_eq!(dynamic.get("completed")?, HostValue::Int(completed));
    }
    Ok(())
}

#[test]
fn canvas_texture_only_history_requires_a_submitted_texture()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_runtime::{ItemKind, Length};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    let green = [0, 255, 0, 255];
    let name = "canvas-texture-only-history";
    for texture_only_ancestor in [false, true] {
        let with_source = |mut scene: Node, sampled: bool| -> Result<Node, String> {
            let slot = scene
                .children
                .iter()
                .position(|node| node.element_id() == Some("drawing"))
                .ok_or("missing Canvas drawing")?;
            if texture_only_ancestor {
                let mut parent = Node::new(ItemKind::Rectangle, None);
                parent.properties.insert("width", Length(33.25).into());
                parent.properties.insert("height", Length(17.25).into());
                parent.children.push(scene.children.remove(slot));
                scene.children.insert(slot, parent);
            }
            scene.children[slot]
                .properties
                .insert("texture-source", name.to_owned().into());
            scene.children[slot]
                .properties
                .insert("texture-only", true.into());
            if sampled {
                let mut image = Node::new(ItemKind::Image, None);
                image.properties.insert("x", Length(40.0).into());
                image.properties.insert("width", Length(20.0).into());
                image.properties.insert("height", Length(10.0).into());
                image
                    .properties
                    .insert("texture-input", name.to_owned().into());
                scene.children.push(image);
            }
            Ok(scene)
        };
        let mut aot = canvas_clear_ui::CanvasRetainedGradientProbe::new();
        let dynamic = program.create("CanvasRetainedGradientProbe")?;
        aot.set_replaced(true);
        aot.set_viewport_radius(Length(0.0));
        dynamic.set("replaced", HostValue::Bool(true))?;
        dynamic.set("viewport-radius", HostValue::Length(Length(0.0)))?;
        for scene in [aot.render(), dynamic.try_render()?.as_ref().clone()] {
            let scene = with_source(scene, true)?;
            assert!(renderer.prepare_canvas_frame(&scene));
            let frame = renderer.snapshot(&scene, 64, 32, 1.0, &input)?;
            assert_eq!(frame.pixel(46, 5), Some(green));
            assert_eq!(frame.pixel(12, 8), frame.pixel(62, 24));
            renderer.finish_canvas_frame(&scene, &frame.layout);
        }
        assert_eq!(aot.get_completions(), 1);
        assert_eq!(dynamic.get("completions")?, HostValue::Int(1));

        aot.set_replaced(false);
        dynamic.set("replaced", HostValue::Bool(false))?;
        for scene in [aot.render(), dynamic.try_render()?.as_ref().clone()] {
            let scene = with_source(scene, false)?;
            let frame = renderer.snapshot(&scene, 64, 32, 1.0, &input)?;
            assert_eq!(frame.pixel(12, 8), frame.pixel(62, 24));
            renderer.finish_canvas_frame(&scene, &frame.layout);
        }
        assert_eq!(aot.get_completions(), 1);
        assert_eq!(dynamic.get("completions")?, HostValue::Int(1));

        aot.set_viewport_x(Length(200.0));
        dynamic.set("viewport-x", HostValue::Length(Length(200.0)))?;
        for scene in [aot.render(), dynamic.try_render()?.as_ref().clone()] {
            let scene = with_source(scene, false)?;
            let retained = renderer.snapshot_canvas(&scene, "drawing", [0, 0], [24, 16], 1.0)?;
            assert_eq!(retained.pixel(12, 8), Some(green));
        }
    }
    Ok(())
}

#[test]
fn canvas_retained_viewport_applies_the_current_clip_only_to_live_children()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_runtime::{Color, ItemKind, Length};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for (radius, border, budget) in [
        (8.0, 0.0, 0),
        (8.0, 0.0, 1024 * 1024),
        (0.0, 4.0, 0),
        (0.0, 4.0, 1024 * 1024),
    ] {
        renderer.set_layer_budget(budget);
        let mut aot = canvas_clear_ui::CanvasRetainedGradientProbe::new();
        let dynamic = program.create("CanvasRetainedGradientProbe")?;
        aot.set_viewport_radius(Length(0.0));
        aot.set_textured(true);
        dynamic.set("viewport-radius", HostValue::Length(Length(0.0)))?;
        dynamic.set("textured", HostValue::Bool(true))?;
        assert!(renderer.prepare_canvas_frame(&aot.render()));
        assert!(renderer.prepare_canvas_frame(dynamic.try_render()?.as_ref()));
        let first = snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [64, 32], 1.0)?;
        let corner = first.pixel(0, 0).ok_or("missing viewport corner")?;
        assert_ne!(Some(corner), first.pixel(60, 25));
        if budget > 0 {
            assert_eq!(first.pixel(10, 5), Some([51, 102, 255, 255]));
        }

        aot.set_viewport_x(Length(200.0));
        aot.set_viewport_radius(Length(radius));
        aot.set_replaced(true);
        aot.set_show_live_child(true);
        dynamic.set("viewport-x", HostValue::Length(Length(200.0)))?;
        dynamic.set("viewport-radius", HostValue::Length(Length(radius)))?;
        dynamic.set("replaced", HostValue::Bool(true))?;
        dynamic.set("show-live-child", HostValue::Bool(true))?;
        for mut scene in [aot.render(), dynamic.try_render()?.as_ref().clone()] {
            let canvas_index = scene
                .children
                .iter()
                .position(|child| child.element_id() == Some("drawing"))
                .ok_or("missing Canvas drawing")?;
            let canvas = &mut scene.children[canvas_index];
            canvas
                .properties
                .insert("border-width", Length(border).into());
            canvas.properties.insert("border-color", Color(0).into());
            let child = canvas
                .children
                .iter_mut()
                .find(|child| child.kind == ItemKind::Image)
                .ok_or("missing live Canvas child")?;
            // Use solid ink to check the child clip independently of texture capture.
            let mut marker = Node::new(ItemKind::Rectangle, None);
            marker.properties.insert("width", Length(8.0).into());
            marker.properties.insert("height", Length(8.0).into());
            marker
                .properties
                .insert("background", Color(0xff0000ff).into());
            marker.properties.insert("z", 1.0.into());
            *child = marker;
            let retained = renderer.snapshot(&scene, 64, 32, 1.0, &Interaction::default())?;
            let pixel = retained.pixel(0, 0).ok_or("missing replayed corner")?;
            assert!(
                pixel
                    .iter()
                    .zip(corner)
                    .all(|(actual, saved)| actual.abs_diff(saved) <= 1),
                "radius {radius}, border {border}, budget {budget}: replayed corner {pixel:?}, saved corner {corner:?}"
            );
            assert_eq!(retained.pixel(5, 5), Some([255, 0, 0, 255]));
            let pixels = renderer.snapshot_canvas(&scene, "drawing", [0, 0], [8, 8], 1.0)?;
            assert_eq!(pixels.pixel(0, 0).map(|rgba| rgba[3]), Some(64));

            let mut ancestor = Node::new(ItemKind::Rectangle, None);
            for (name, value) in [
                ("width", 64.0),
                ("height", 32.0),
                ("border-width", 2.0),
                ("border-radius", 4.0),
            ] {
                ancestor.properties.insert(name, Length(value).into());
            }
            ancestor.properties.insert("clip", true.into());
            ancestor.properties.insert("border-color", Color(0).into());
            ancestor.children.push(scene.children.remove(canvas_index));
            scene.children.insert(canvas_index, ancestor);
            let composed = renderer.snapshot(&scene, 64, 32, 1.0, &Interaction::default())?;
            assert_eq!(composed.pixel(0, 0), first.pixel(60, 25));
            let actual = composed.pixel(3, 8).ok_or("missing clipped Canvas pixel")?;
            let saved = retained
                .pixel(3, 8)
                .ok_or("missing retained Canvas pixel")?;
            assert!(
                actual
                    .into_iter()
                    .zip(saved)
                    .all(|(a, b)| a.abs_diff(b) <= 1),
                "parent clip changed the interior Canvas pixel: {actual:?} vs {saved:?}"
            );
            let isolated = renderer.snapshot_canvas(&scene, "drawing", [0, 0], [8, 8], 1.0)?;
            assert_eq!(isolated.rgba, pixels.rgba);
        }
    }
    Ok(())
}

#[test]
fn canvas_viewport_intersection_uses_the_measured_width() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_interpreter::HostValue;
    use xrack_runtime::Length;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    for budget in [0, 1024 * 1024] {
        renderer.set_layer_budget(budget);
        let mut aot = canvas_clear_ui::CanvasRetainedGradientProbe::new();
        let dynamic = program.create("CanvasRetainedGradientProbe")?;
        aot.set_viewport_height(Length(16.0));
        aot.set_viewport_radius(Length(0.0));
        dynamic.set("viewport-height", HostValue::Length(Length(16.0)))?;
        dynamic.set("viewport-radius", HostValue::Length(Length(0.0)))?;
        assert!(renderer.prepare_canvas_frame(&aot.render()));
        assert!(renderer.prepare_canvas_frame(dynamic.try_render()?.as_ref()));
        for (requested, measured, offset, replaced, probe, completed, drawing_size) in [
            (16.0, 16.0, 9.0, false, None, 1, [160.0, 40.0]),
            (16.0, 48.0, -24.0, true, Some(32), 2, [160.0, 40.0]),
            (48.0, 16.0, -24.0, false, Some(12), 2, [160.0, 40.0]),
            (33.7, 33.7, 200.0, true, Some(4), 3, [33.7, 16.0]),
        ] {
            aot.set_viewport_width(Length(requested));
            aot.set_viewport_x(Length(offset));
            aot.set_replaced(replaced);
            aot.set_drawing_width(Length(drawing_size[0]));
            aot.set_drawing_height(Length(drawing_size[1]));
            dynamic.set("viewport-width", HostValue::Length(Length(requested)))?;
            dynamic.set("viewport-x", HostValue::Length(Length(offset)))?;
            dynamic.set("replaced", HostValue::Bool(replaced))?;
            dynamic.set("drawing-width", HostValue::Length(Length(drawing_size[0])))?;
            dynamic.set("drawing-height", HostValue::Length(Length(drawing_size[1])))?;
            for mut scene in [aot.render(), dynamic.try_render()?.as_ref().clone()] {
                let index = scene
                    .children
                    .iter()
                    .position(|child| child.element_id() == Some("drawing"))
                    .ok_or("missing Canvas drawing")?;
                let drawing = &mut scene.children[index];
                assert_eq!(drawing.length("canvas-viewport-w"), Some(requested as f32));
                drawing.properties.insert("width", Length(measured).into());
                if let Some(x) = probe {
                    // Readback keeps the saved bitmap's coordinates when the
                    // window is scaling it to a smaller viewport.
                    let read_x = if measured < requested { 32 } else { x };
                    let pixels =
                        renderer.snapshot_canvas(&scene, "drawing", [0, 0], [48, 16], 1.0)?;
                    assert_eq!(
                        pixels.pixel(read_x, 8),
                        Some([0, 255, 0, 255]),
                        "Rust snapshot, requested {requested}, measured {measured}, budget {budget}"
                    );
                }
                let frame = renderer.snapshot(&scene, 64, 32, 1.0, &input)?;
                assert_eq!(frame.layout.children[index].bounds.width, measured as f32);
                if let Some(x) = probe {
                    assert_eq!(
                        frame.pixel(x, 8),
                        Some([0, 255, 0, 255]),
                        "requested {requested}, measured {measured}, budget {budget}"
                    );
                    if drawing_size != [requested, 16.0] {
                        assert_eq!(frame.pixel(2, 8), frame.pixel(62, 24));
                    }
                }
                renderer.finish_canvas_frame(&scene, &frame.layout);
            }
            assert_eq!(aot.get_completions(), completed);
            assert_eq!(dynamic.get("completions")?, HostValue::Int(completed));
        }
    }
    Ok(())
}

#[test]
fn canvas_exact_size_exports_cover_large_content_across_tiles()
-> Result<(), Box<dyn std::error::Error>> {
    use base64::Engine;
    use std::time::{Duration, Instant};
    use xrack_interpreter::HostValue;
    use xrack_layout::Size;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    for [width, height] in [[8192, 12], [12, 8192]] {
        for origin in [0, 3_000_037_379] {
            let mut aot = canvas_clear_ui::CanvasLargeThumbnailProbe::new();
            let dynamic = program.create("CanvasLargeThumbnailProbe")?;
            aot.set_origin(origin);
            dynamic.set("origin", HostValue::Int(origin))?;
            renderer.prepare_canvas_frame(&aot.render());
            renderer.prepare_canvas_frame(dynamic.try_render()?.as_ref());
            aot.invoke_capture(width, height);
            dynamic.invoke("capture", &[HostValue::Int(width), HostValue::Int(height)])?;
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                for scene in [&aot.render(), dynamic.try_render()?.as_ref()] {
                    let layout = renderer.layout_with_input(scene, Size::new(32.0, 24.0), &input);
                    renderer.finish_canvas_frame(scene, &layout);
                }
                assert_eq!(aot.get_failure(), "");
                assert_eq!(dynamic.get("failure")?, HostValue::String(String::new()));
                if aot.get_completed() && dynamic.get("completed")? == HostValue::Bool(true) {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "Canvas resized export did not finish"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
            let HostValue::String(other) = dynamic.get("exported")? else {
                return Err("missing interpreted Canvas PNG".into());
            };
            for exported in [aot.get_exported().as_str(), other.as_str()] {
                let payload = exported
                    .strip_prefix("data:image/png;base64,")
                    .ok_or("missing PNG data URL")?;
                let bytes = base64::engine::general_purpose::STANDARD.decode(payload)?;
                let mut png = png::Decoder::new(std::io::Cursor::new(bytes)).read_info()?;
                let mut rgba = vec![0; png.output_buffer_size().ok_or("invalid Canvas PNG size")?];
                let frame = png.next_frame(&mut rgba)?;
                assert_eq!(
                    [i64::from(frame.width), i64::from(frame.height)],
                    [width, height]
                );
                assert_eq!(frame.color_type, png::ColorType::Rgba);
                for (index, pixel) in rgba[..frame.buffer_size()].chunks_exact(4).enumerate() {
                    let x = index as i64 % width;
                    let y = index as i64 / width;
                    let expected = if y >= height * 3 / 4 {
                        [0, 255, 0, 255]
                    } else if x >= width * 3 / 4 {
                        [0, 0, 255, 255]
                    } else {
                        [255, 0, 0, 255]
                    };
                    assert_eq!(
                        pixel, expected,
                        "origin {origin}, {width}×{height}, pixel {x},{y}"
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_content_reads_and_pngs_accept_wide_origins() -> Result<(), Box<dyn std::error::Error>> {
    use base64::Engine;
    use std::time::{Duration, Instant};
    use xrack_interpreter::HostValue;
    use xrack_runtime::{Component, Length, TextureData2D};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    for (base, sync_delta, queued_delta, width) in [
        (3_000_037_379, 1, 1, 4104),
        (9_007_199_254_740_992, 4, 3, 6),
        (3_000_037_379, -6_000_000_000, -6_000_000_000, 6),
    ] {
        let mut aot = canvas_clear_ui::CanvasWideContentReadProbe::new();
        let dynamic = program.create("CanvasWideContentReadProbe")?;
        aot.set_base(Length(base as f64));
        dynamic.set("base", HostValue::Length(Length(base as f64)))?;
        renderer.prepare_canvas_frame(&aot.render());
        renderer.prepare_canvas_frame(dynamic.try_render()?.as_ref());
        {
            let _scope = renderer.canvas_callback_scope(aot.render_shared());
            aot.invoke_capture(base + sync_delta, base + queued_delta, width);
        }
        {
            let _scope = renderer.canvas_callback_scope(dynamic.try_render()?);
            dynamic.invoke(
                "capture",
                &[
                    HostValue::Int(base + sync_delta),
                    HostValue::Int(base + queued_delta),
                    HostValue::Int(width),
                ],
            )?;
        }
        let check = |pixels: &TextureData2D, delta, label| {
            assert_eq!(
                [pixels.width(), pixels.height()],
                [width, 6],
                "{label}, base {base}, delta {delta}"
            );
            for y in 0..6 {
                for x in 0..width {
                    let expected = if !(2..6).contains(&(y + delta)) {
                        0
                    } else if (2..6).contains(&(x + delta)) {
                        0xff0000ff
                    } else if (4098..4102).contains(&(x + delta)) {
                        0x0000ffff
                    } else {
                        0
                    };
                    assert_eq!(
                        pixels.pixel(x, y).0,
                        expected,
                        "{label}, base {base}, delta {delta} at ({x}, {y})"
                    );
                }
            }
        };
        check(&aot.get_synchronous(), sync_delta, "AOT synchronous");
        let HostValue::TextureData2D(sync) = dynamic.get("synchronous")? else {
            return Err("missing interpreter synchronous pixels".into());
        };
        check(&sync, sync_delta, "interpreter synchronous");

        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            for scene in [&aot.render(), dynamic.try_render()?.as_ref()] {
                let layout =
                    renderer.layout_with_input(scene, xrack_layout::Size::new(32.0, 24.0), &input);
                renderer.finish_canvas_frame(scene, &layout);
            }
            assert_eq!(aot.get_failure(), "");
            assert_eq!(dynamic.get("failure")?, HostValue::String(String::new()));
            if aot.get_completed() == 2 && dynamic.get("completed")? == HostValue::Int(2) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Canvas content requests did not finish"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        check(&aot.get_queued(), queued_delta, "AOT queued");
        let HostValue::TextureData2D(queued) = dynamic.get("queued")? else {
            return Err("missing interpreter queued pixels".into());
        };
        check(&queued, queued_delta, "interpreter queued");
        let HostValue::String(other) = dynamic.get("exported")? else {
            return Err("missing interpreter content PNG".into());
        };
        for png in [aot.get_exported().as_str(), other.as_str()] {
            let payload = png
                .strip_prefix("data:image/png;base64,")
                .ok_or("missing PNG data URL")?;
            let bytes = base64::engine::general_purpose::STANDARD.decode(payload)?;
            let mut png = png::Decoder::new(std::io::Cursor::new(bytes)).read_info()?;
            let mut rgba = vec![0; png.output_buffer_size().ok_or("invalid Canvas PNG size")?];
            let frame = png.next_frame(&mut rgba)?;
            assert_eq!(frame.color_type, png::ColorType::Rgba);
            rgba.truncate(frame.buffer_size());
            check(
                &TextureData2D::from_rgba8(frame.width.into(), frame.height.into(), rgba),
                queued_delta,
                "PNG",
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_png_export_keeps_its_size_at_large_viewport_offsets()
-> Result<(), Box<dyn std::error::Error>> {
    use base64::Engine;
    use xrack_interpreter::HostValue;
    use xrack_runtime::{Component, Length};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut aot = canvas_clear_ui::CanvasRetainedGradientProbe::new();
    let dynamic = program.create("CanvasRetainedGradientProbe")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    aot.set_viewport_width(Length(20.25));
    aot.set_viewport_height(Length(12.25));
    aot.set_drawing_width(Length(2e30));
    aot.set_replaced(true);
    dynamic.set("viewport-width", HostValue::Length(Length(20.25)))?;
    dynamic.set("viewport-height", HostValue::Length(Length(12.25)))?;
    dynamic.set("drawing-width", HostValue::Length(Length(2e30)))?;
    dynamic.set("replaced", HostValue::Bool(true))?;

    for (origin, scale, size) in [
        (3_000_000_000.25, 1.0, [21, 12]),
        (-3_000_000_000.75, 1.0, [20, 12]),
        (4_503_599_627_370_497.0, 1.25, [26, 15]),
        (1e20, 2.0, [41, 25]),
        (-1e20, 2.0, [40, 25]),
        (f64::MAX, 2.0, [41, 25]),
        (-f64::MAX, 2.0, [40, 25]),
    ] {
        renderer.set_canvas_device_scale(scale);
        aot.set_viewport_x(Length(origin));
        dynamic.set("viewport-x", HostValue::Length(Length(origin)))?;
        {
            let _scope = renderer.canvas_callback_scope(aot.render_shared());
            aot.invoke_export_viewport();
        }
        {
            let _scope = renderer.canvas_callback_scope(dynamic.try_render()?);
            dynamic.invoke("export-viewport", &[])?;
        }
        let HostValue::String(other) = dynamic.get("viewport-png")? else {
            return Err("missing interpreter viewport PNG".into());
        };
        for exported in [aot.get_viewport_png().as_str(), other.as_str()] {
            let payload = exported
                .strip_prefix("data:image/png;base64,")
                .ok_or_else(|| format!("missing PNG data URL at origin {origin}, scale {scale}"))?;
            let bytes = base64::engine::general_purpose::STANDARD.decode(payload)?;
            let mut png = png::Decoder::new(std::io::Cursor::new(bytes)).read_info()?;
            let mut rgba = vec![0; png.output_buffer_size().ok_or("invalid Canvas PNG size")?];
            let frame = png.next_frame(&mut rgba)?;
            assert_eq!(
                [frame.width, frame.height],
                size,
                "origin {origin}, scale {scale}"
            );
            assert_eq!(frame.color_type, png::ColorType::Rgba);
            assert!(
                rgba[..frame.buffer_size()]
                    .iter()
                    .all(|&channel| channel == 0)
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_device_pixel_rounding_preserves_fractional_viewport_precision()
-> Result<(), Box<dyn std::error::Error>> {
    use base64::Engine;
    use xrack_interpreter::HostValue;
    use xrack_layout::LayoutObservers;
    use xrack_runtime::{Component, Length, TextureData2D};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    for (explicit, textured, scale, publish_layout) in [
        (true, false, 1, false),
        (false, false, 1, false),
        (true, true, 2, false),
        (false, true, 2, false),
        (false, false, 1, true),
        (false, true, 2, true),
    ] {
        let mut aot = canvas_clear_ui::CanvasRetainedGradientProbe::new();
        let dynamic = program.create("CanvasRetainedGradientProbe")?;
        aot.set_explicit_viewport(explicit);
        aot.set_textured(textured);
        aot.set_replaced(!textured);
        aot.set_viewport_radius(Length(0.0));
        dynamic.set("explicit-viewport", HostValue::Bool(explicit))?;
        dynamic.set("textured", HostValue::Bool(textured))?;
        dynamic.set("replaced", HostValue::Bool(!textured))?;
        dynamic.set("viewport-radius", HostValue::Length(Length(0.0)))?;
        assert!(renderer.prepare_canvas_frame(&aot.render()));
        assert!(renderer.prepare_canvas_frame(dynamic.try_render()?.as_ref()));

        let sample = |renderer: &mut Renderer,
                      aot: &mut canvas_clear_ui::CanvasRetainedGradientProbe,
                      expected: [i64; 2],
                      retained: bool|
         -> Result<(), Box<dyn std::error::Error>> {
            {
                let _scope = renderer.canvas_callback_scope(aot.render_shared());
                aot.invoke_sample();
                if !retained {
                    aot.invoke_export_viewport();
                }
            }
            {
                let _scope = renderer.canvas_callback_scope(dynamic.try_render()?);
                dynamic.invoke("sample", &[])?;
                if !retained {
                    dynamic.invoke("export-viewport", &[])?;
                }
            }
            let check = |pixels: &TextureData2D, label| {
                assert_eq!(
                    [pixels.width(), pixels.height()],
                    expected,
                    "{label}, retained {retained}, explicit {explicit}, scale {scale}, published {publish_layout}"
                );
                assert_ne!(pixels.pixel(5, 5).0 & 0xff, 0, "{label}");
            };
            check(&aot.get_pixels(), "AOT");
            let HostValue::TextureData2D(other) = dynamic.get("pixels")? else {
                return Err("missing interpreter viewport pixels".into());
            };
            check(&other, "interpreter");
            if !retained {
                let HostValue::String(other_png) = dynamic.get("viewport-png")? else {
                    return Err("missing interpreter viewport PNG".into());
                };
                for png in [aot.get_viewport_png().as_str(), other_png.as_str()] {
                    let payload = png
                        .strip_prefix("data:image/png;base64,")
                        .ok_or("missing PNG data URL")?;
                    let bytes = base64::engine::general_purpose::STANDARD.decode(payload)?;
                    let header = png::Decoder::new(std::io::Cursor::new(bytes)).read_info()?;
                    assert_eq!(
                        [
                            i64::from(header.info().width),
                            i64::from(header.info().height)
                        ],
                        expected
                    );
                }
            }
            Ok(())
        };

        let device_scale = f64::from(scale);
        let mut layout_observers = [LayoutObservers::default(), LayoutObservers::default()];
        for (delta, additional_pixel) in [(-0.000_000_1, 0), (0.000_000_1, 1)] {
            let [width, height] = [20.0, 12.0].map(|n| Length(n + 0.5 / device_scale + delta));
            aot.set_viewport_x(Length(0.0));
            aot.set_viewport_width(width);
            aot.set_viewport_height(height);
            dynamic.set("viewport-x", HostValue::Length(Length(0.0)))?;
            dynamic.set("viewport-width", HostValue::Length(width))?;
            dynamic.set("viewport-height", HostValue::Length(height))?;
            let draw = |renderer: &mut Renderer, scene: &Node| {
                renderer.snapshot(
                    scene,
                    64 * scale as u32,
                    32 * scale as u32,
                    scale as f32,
                    &input,
                )
            };
            for (scene, observers) in [&aot.render(), dynamic.try_render()?.as_ref()]
                .into_iter()
                .zip(&mut layout_observers)
            {
                let frame = draw(&mut renderer, scene)?;
                if publish_layout {
                    observers.sync(scene, &frame.layout);
                }
            }
            if publish_layout {
                for scene in [&aot.render(), dynamic.try_render()?.as_ref()] {
                    draw(&mut renderer, scene)?;
                }
            }
            let expected = [20, 12].map(|side| side * i64::from(scale) + additional_pixel);
            sample(&mut renderer, &mut aot, expected, false)?;
            aot.set_viewport_x(Length(200.0));
            dynamic.set("viewport-x", HostValue::Length(Length(200.0)))?;
            sample(&mut renderer, &mut aot, expected, true)?;
        }
    }
    Ok(())
}

#[test]
fn canvas_retained_viewport_preserves_the_original_border_inset()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_runtime::{Color, Length};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    for (textured, budget) in [(false, 0), (true, 1024 * 1024)] {
        renderer.set_layer_budget(budget);
        for radius in [0.0, 6.0] {
            let mut aot = canvas_clear_ui::CanvasRetainedGradientProbe::new();
            let dynamic = program.create("CanvasRetainedGradientProbe")?;
            aot.set_textured(textured);
            aot.set_replaced(!textured);
            aot.set_viewport_radius(Length(radius));
            dynamic.set("textured", HostValue::Bool(textured))?;
            dynamic.set("replaced", HostValue::Bool(!textured))?;
            dynamic.set("viewport-radius", HostValue::Length(Length(radius)))?;
            assert!(renderer.prepare_canvas_frame(&aot.render()));
            assert!(renderer.prepare_canvas_frame(dynamic.try_render()?.as_ref()));

            let mut old = Vec::new();
            for mut scene in [aot.render(), dynamic.try_render()?.as_ref().clone()] {
                let drawing = scene
                    .children
                    .iter_mut()
                    .find(|child| child.element_id() == Some("drawing"))
                    .ok_or("missing Canvas drawing")?;
                drawing
                    .properties
                    .insert("border-width", Length(4.0).into());
                drawing.properties.insert("border-color", Color(0).into());
                let frame = renderer.snapshot(&scene, 64, 32, 1.0, &input)?;
                assert_eq!(frame.pixel(1, 8), frame.pixel(62, 24));
                assert_ne!(frame.pixel(12, 8), frame.pixel(62, 24));
                old.push(frame);
            }

            aot.set_viewport_x(Length(200.0));
            aot.set_replaced(textured);
            dynamic.set("viewport-x", HostValue::Length(Length(200.0)))?;
            dynamic.set("replaced", HostValue::Bool(textured))?;
            for (scene, original) in [&aot.render(), dynamic.try_render()?.as_ref()]
                .into_iter()
                .zip(&old)
            {
                let frame = renderer.snapshot(scene, 64, 32, 1.0, &input)?;
                assert_eq!(
                    frame.pixel(1, 8),
                    original.pixel(1, 8),
                    "retained inset, textured {textured}, radius {radius}"
                );
                let actual = frame.pixel(12, 8).ok_or("missing replayed Canvas pixel")?;
                let saved = original
                    .pixel(12, 8)
                    .ok_or("missing original Canvas pixel")?;
                assert!(
                    actual
                        .into_iter()
                        .zip(saved)
                        .all(|(a, b)| a.abs_diff(b) <= 1)
                );
                let pixels = renderer.snapshot_canvas(scene, "drawing", [0, 0], [20, 12], 1.0)?;
                assert_eq!(pixels.pixel(1, 8), Some([0; 4]));
                assert!(pixels.pixel(12, 8).is_some_and(|rgba| rgba[3] > 0));
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_keeps_the_last_ordinary_frame_when_the_virtual_viewport_moves_outside()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_runtime::Length;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for (textured, budget, original) in [
        (false, 0, [0, 255, 0, 255]),
        (true, 1024 * 1024, [51, 102, 255, 255]),
    ] {
        renderer.set_layer_budget(budget);
        let mut aot = canvas_clear_ui::CanvasRetainedGradientProbe::new();
        let dynamic = program.create("CanvasRetainedGradientProbe")?;
        aot.set_textured(textured);
        dynamic.set("textured", HostValue::Bool(textured))?;
        aot.set_viewport_width(Length(24.0));
        aot.set_viewport_height(Length(16.0));
        dynamic.set("viewport-width", HostValue::Length(Length(24.0)))?;
        dynamic.set("viewport-height", HostValue::Length(Length(16.0)))?;
        assert!(renderer.prepare_canvas_frame(&aot.render()));
        assert!(renderer.prepare_canvas_frame(dynamic.try_render()?.as_ref()));

        for (outside, cleared, replaced, expected) in [
            (false, false, !textured, Some(original)),
            (true, false, textured, Some(original)),
            (false, true, textured, None),
            (true, false, !textured, None),
        ] {
            let [width, height, offset] = if outside {
                [160.0, 40.0, 200.0]
            } else {
                [24.0, 16.0, 0.0]
            };
            aot.set_drawing_width(Length(width));
            aot.set_drawing_height(Length(height));
            aot.set_viewport_x(Length(offset));
            aot.set_cleared(cleared);
            aot.set_replaced(replaced);
            for (name, value) in [
                ("drawing-width", width),
                ("drawing-height", height),
                ("viewport-x", offset),
            ] {
                dynamic.set(name, HostValue::Length(Length(value)))?;
            }
            dynamic.set("cleared", HostValue::Bool(cleared))?;
            dynamic.set("replaced", HostValue::Bool(replaced))?;

            let frame =
                snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [64, 32], 1.0)?;
            assert_eq!(
                frame.pixel(19, 5),
                expected.or_else(|| frame.pixel(62, 24)),
                "outside {outside}, cleared {cleared}, textured {textured}"
            );
            if outside {
                for scene in [&aot.render(), dynamic.try_render()?.as_ref()] {
                    let pixels =
                        renderer.snapshot_canvas(scene, "drawing", [0, 0], [24, 16], 1.0)?;
                    assert_eq!(pixels.pixel(19, 5), Some(expected.unwrap_or([0; 4])));
                }
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_retained_viewport_keeps_texture_versions_without_raster_budget()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::Cell, rc::Rc};
    use xrack_interpreter::HostValue;
    use xrack_renderer_wgpu::{
        SceneTextureContext, SceneTextureDescriptor, SceneTextureFormat, SceneTextureProvider,
        register_scene_texture,
    };
    use xrack_runtime::{Color, Component, Length};

    struct Feed(Rc<Cell<wgpu::Color>>);
    impl SceneTextureProvider for Feed {
        fn descriptor(&self) -> SceneTextureDescriptor {
            SceneTextureDescriptor {
                size: [1, 1],
                format: SceneTextureFormat::Srgb8,
                mipmaps: false,
                storage: false,
            }
        }

        fn record(&self, cx: SceneTextureContext<'_>) -> Result<(), String> {
            clear_canvas_test_texture(cx, self.0.get());
            Ok(())
        }
    }

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    renderer.set_layer_budget(0);
    let ink = Rc::new(Cell::new(wgpu::Color::GREEN));
    let registration = register_scene_texture("canvas-retained-budget", Feed(ink.clone()))?;
    let mut aot = canvas_clear_ui::CanvasRetainedGradientProbe::new();
    let dynamic = program.create("CanvasRetainedGradientProbe")?;
    aot.set_textured(true);
    dynamic.set("textured", HostValue::Bool(true))?;
    aot.set_show_live_child(true);
    dynamic.set("show-live-child", HostValue::Bool(true))?;
    let name = "native:canvas-retained-budget";
    aot.set_texture_name(name.into());
    dynamic.set("texture-name", HostValue::String(name.into()))?;
    assert!(renderer.prepare_canvas_frame(&aot.render()));
    assert!(renderer.prepare_canvas_frame(dynamic.try_render()?.as_ref()));

    let green = Color(0x00ff00ff);
    let first = snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [64, 32], 1.0)?;
    assert_eq!(first.pixel(10, 5), Some(green.0.to_be_bytes()));
    assert_eq!(first.pixel(5, 5), Some(green.0.to_be_bytes()));
    ink.set(wgpu::Color::BLUE);
    registration.invalidate();
    aot.set_viewport_x(Length(200.0));
    dynamic.set("viewport-x", HostValue::Length(Length(200.0)))?;
    aot.set_viewport_radius(Length(0.0));
    dynamic.set("viewport-radius", HostValue::Length(Length(0.0)))?;
    let outside = snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [64, 32], 1.0)?;
    assert_eq!(
        outside.pixel(10, 5),
        first.pixel(10, 5),
        "the retained window must still show the sampled texture"
    );
    assert_eq!(
        outside.pixel(0, 0),
        first.pixel(0, 0),
        "the retained drawing must still use its original rounded corner"
    );
    assert_eq!(
        outside.pixel(5, 5),
        Some([0, 0, 255, 255]),
        "live child texture"
    );

    let check = |renderer: &mut Renderer,
                 aot: &mut canvas_clear_ui::CanvasRetainedGradientProbe|
     -> Result<(), Box<dyn std::error::Error>> {
        {
            let _scope = renderer.canvas_callback_scope(aot.render_shared());
            aot.invoke_sample();
        }
        {
            let _scope = renderer.canvas_callback_scope(dynamic.try_render()?);
            dynamic.invoke("sample", &[])?;
        }
        let pixels = aot.get_pixels();
        let HostValue::TextureData2D(interpreted) = dynamic.get("pixels")? else {
            return Err("missing interpreted retained Canvas pixels".into());
        };
        assert_eq!([pixels.width(), pixels.height()], [33, 17]);
        assert_eq!([interpreted.width(), interpreted.height()], [33, 17]);
        assert_eq!(pixels.pixel(10, 5), green);
        assert_eq!(interpreted.pixel(10, 5), green);
        assert_eq!(pixels.pixel(0, 0), Color(0));
        assert_eq!(interpreted.pixel(0, 0), Color(0));
        Ok(())
    };
    check(&mut renderer, &mut aot)?;

    for (width, height, [x, y]) in [(66.5, 25.875, [20, 7]), (24.9375, 17.25, [7, 5])] {
        aot.set_viewport_width(Length(width));
        aot.set_viewport_height(Length(height));
        dynamic.set("viewport-width", HostValue::Length(Length(width)))?;
        dynamic.set("viewport-height", HostValue::Length(Length(height)))?;
        let resized =
            snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [64, 32], 1.0)?;
        assert_eq!(
            resized.pixel(x, y),
            Some(green.0.to_be_bytes()),
            "replay scales with the resized viewport at zero budget"
        );
        assert_ne!(resized.pixel(10, 5), Some(green.0.to_be_bytes()));
        assert_eq!(
            resized.pixel(5, 5),
            Some([0, 0, 255, 255]),
            "live child position"
        );
        check(&mut renderer, &mut aot)?;
    }

    renderer.set_layer_budget(1024 * 1024);
    aot.set_viewport_width(Length(20.0));
    aot.set_viewport_height(Length(17.25));
    dynamic.set("viewport-width", HostValue::Length(Length(20.0)))?;
    dynamic.set("viewport-height", HostValue::Length(Length(17.25)))?;
    snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [64, 32], 2.0)?;
    check(&mut renderer, &mut aot)?;

    aot.set_viewport_x(Length(9.0));
    dynamic.set("viewport-x", HostValue::Length(Length(9.0)))?;
    let returned = snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [64, 32], 2.0)?;
    assert_eq!(returned.pixel(20, 10), Some([0, 0, 255, 255]));
    Ok(())
}

fn clear_canvas_test_texture(cx: xrack_renderer_wgpu::SceneTextureContext<'_>, color: wgpu::Color) {
    drop(cx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: cx.target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(color),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    }));
}

#[test]
fn canvas_queued_sources_capture_layout_at_submission() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};
    use xrack_interpreter::HostValue;
    use xrack_runtime::{Color, Component, Length, TextureData2D};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    for follows_layout in [false, true] {
        let mut aot = canvas_clear_ui::CanvasSnapshotAnchorsProbe::new();
        let dynamic = program.create("CanvasSnapshotAnchorsProbe")?;
        aot.set_follow_width(follows_layout);
        aot.set_follow_height(follows_layout);
        dynamic.set("follow-width", HostValue::Bool(follows_layout))?;
        dynamic.set("follow-height", HostValue::Bool(follows_layout))?;
        assert!(renderer.prepare_canvas_frame(&aot.render()));
        assert!(renderer.prepare_canvas_frame(dynamic.try_render()?.as_ref()));
        for (tag, width) in [(1, 36.0), (2, 14.0)] {
            aot.set_frame_width(Length(width));
            dynamic.set("frame-width", HostValue::Length(Length(width)))?;
            {
                let _scope = renderer.canvas_callback_scope(aot.render_shared());
                aot.invoke_queue_capture(tag);
            }
            {
                let _scope = renderer.canvas_callback_scope(dynamic.try_render()?);
                dynamic.invoke("queue-capture", &[HostValue::Int(tag)])?;
            }
        }
        aot.set_frame_width(Length(20.0));
        dynamic.set("frame-width", HostValue::Length(Length(20.0)))?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            for scene in [&aot.render(), dynamic.try_render()?.as_ref()] {
                let frame = renderer.snapshot(scene, 84, 20, 1.0, &input)?;
                renderer.finish_canvas_frame(scene, &frame.layout);
            }
            assert_eq!(aot.get_queued_error(), "");
            assert_eq!(
                dynamic.get("queued-error")?,
                HostValue::String(String::new())
            );
            if aot.get_queued_completions() == 2
                && dynamic.get("queued-completions")? == HostValue::Int(2)
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Canvas queued captures did not finish"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        let red = Color(0xff0000ff);
        let check = |pixels: &TextureData2D, first, label| {
            assert_eq!([pixels.width(), pixels.height()], [40, 20], "{label}");
            assert_eq!(pixels.pixel(5, 5), red, "{label}");
            assert_eq!(
                pixels.pixel(30, 6),
                if first { red } else { Color(0) },
                "{label}, follows layout {follows_layout}"
            );
            assert_eq!(pixels.pixel(0, 0), Color(0), "{label}");
        };
        check(&aot.get_first_queued(), true, "AOT first capture");
        check(&aot.get_second_queued(), false, "AOT second capture");
        for (name, first) in [("first-queued", true), ("second-queued", false)] {
            let HostValue::TextureData2D(pixels) = dynamic.get(name)? else {
                return Err(format!("missing interpreter {name} pixels").into());
            };
            check(&pixels, first, name);
        }
    }
    Ok(())
}

#[test]
fn canvas_synchronous_snapshots_use_measured_anchored_bounds()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_runtime::{Color, Component, Length, TextureData2D};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut aot = canvas_clear_ui::CanvasSnapshotAnchorsProbe::new();
    let dynamic = program.create("CanvasSnapshotAnchorsProbe")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let red = Color(0xff0000ff);
    for width in [36.0, 14.0] {
        aot.set_frame_width(Length(width));
        dynamic.set("frame-width", HostValue::Length(Length(width)))?;
        let samples = [
            (5, 5, red),
            (30, 6, if width > 30.0 { red } else { Color(0) }),
            (15, 16, Color(0)),
            (38, 8, Color(0)),
        ];
        let first = snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [84, 20], 1.0)?;
        for (x, y, expected) in samples {
            let rgba = if expected == Color(0) {
                [255; 4]
            } else {
                expected.0.to_be_bytes()
            };
            for offset in [0, 44] {
                assert_eq!(
                    first.pixel(x + offset, y),
                    Some(rgba),
                    "window, frame width {width}"
                );
            }
        }
        {
            let _scope = renderer.canvas_callback_scope(aot.render_shared());
            aot.invoke_capture();
        }
        {
            let _scope = renderer.canvas_callback_scope(dynamic.try_render()?);
            dynamic.invoke("capture", &[])?;
        }
        let check = |pixels: &TextureData2D, label| {
            assert_eq!([pixels.width(), pixels.height()], [40, 20], "{label}");
            for (x, y, expected) in samples {
                assert_eq!(
                    pixels.pixel(x.into(), y.into()),
                    expected,
                    "{label} at ({x}, {y}), frame width {width}"
                );
            }
        };
        for scene in [&aot.render(), dynamic.try_render()?.as_ref()] {
            let pixels = renderer.snapshot_canvas(scene, "source", [0, 0], [40, 20], 1.0)?;
            for (x, y, expected) in samples {
                assert_eq!(
                    pixels.pixel(x, y),
                    Some(expected.0.to_be_bytes()),
                    "Rust snapshot at ({x}, {y}), frame width {width}"
                );
            }
        }
        check(&aot.get_direct(), "AOT direct");
        check(&aot.get_sampled(), "AOT texture");
        for name in ["direct", "sampled"] {
            let HostValue::TextureData2D(pixels) = dynamic.get(name)? else {
                return Err(format!("missing interpreter {name} pixels").into());
            };
            check(&pixels, name);
        }
    }
    Ok(())
}

#[test]
fn canvas_host_readback_resolves_implicit_viewport_axes() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_interpreter::HostValue;
    use xrack_layout::{LayoutObservers, Size};
    use xrack_runtime::{Color, Length};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut aot = canvas_clear_ui::CanvasSnapshotAnchorsProbe::new();
    let dynamic = program.create("CanvasSnapshotAnchorsProbe")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut observers = [LayoutObservers::default(), LayoutObservers::default()];
    for (follow_width, follow_height, frame_width) in [
        (true, false, 36.0),
        (false, true, 36.0),
        (true, true, 36.0),
        (false, false, 36.0),
        (true, true, 14.0),
    ] {
        aot.set_follow_width(follow_width);
        aot.set_follow_height(follow_height);
        aot.set_frame_width(Length(frame_width));
        dynamic.set("follow-width", HostValue::Bool(follow_width))?;
        dynamic.set("follow-height", HostValue::Bool(follow_height))?;
        dynamic.set("frame-width", HostValue::Length(Length(frame_width)))?;
        let red = Color(0xff0000ff);
        let inside = if frame_width > 30.0 { 30 } else { 9 };
        let outside = if frame_width > 30.0 { 37 } else { 16 };
        for (scene, observers) in [&aot.render(), dynamic.try_render()?.as_ref()]
            .into_iter()
            .zip(&mut observers)
        {
            if frame_width == 14.0 {
                assert_eq!(
                    scene
                        .find("source")
                        .and_then(|node| node.length("canvas-item-w")),
                    Some(36.0)
                );
            }
            let whole = renderer.snapshot_canvas(scene, "source", [0, 0], [40, 20], 1.0)?;
            let crop = renderer.read_canvas_pixels(scene, "source", [inside - 2, 4], [12, 12])?;
            let message =
                format!("implicit axes {follow_width}, {follow_height}, width {frame_width}");
            assert_eq!(
                whole.pixel(inside as u32, 6),
                Some(red.0.to_be_bytes()),
                "{message}"
            );
            assert_eq!(whole.pixel(outside as u32, 6), Some([0; 4]), "{message}");
            assert_eq!(whole.pixel(inside as u32, 14), Some([0; 4]), "{message}");
            assert_eq!(crop.pixel(2, 2), red, "{message}");
            assert_eq!(
                crop.pixel(i64::from(outside - inside + 2), 2),
                Color(0),
                "{message}"
            );
            assert_eq!(crop.pixel(2, 10), Color(0), "{message}");
            let layout =
                renderer.layout_with_input(scene, Size::new(84.0, 20.0), &Interaction::default());
            observers.sync(scene, &layout);
        }
    }
    Ok(())
}

#[test]
fn canvas_whole_snapshots_use_layout_for_implicit_viewport_axes()
-> Result<(), Box<dyn std::error::Error>> {
    use base64::Engine;
    use xrack_interpreter::HostValue;
    use xrack_runtime::{Color, Component, TextureData2D};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut aot = canvas_clear_ui::CanvasSnapshotAnchorsProbe::new();
    let dynamic = program.create("CanvasSnapshotAnchorsProbe")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for (follow_width, follow_height, size) in [
        (true, false, [36, 20]),
        (false, true, [40, 12]),
        (true, true, [36, 12]),
        (false, false, [40, 20]),
    ] {
        aot.set_follow_width(follow_width);
        aot.set_follow_height(follow_height);
        dynamic.set("follow-width", HostValue::Bool(follow_width))?;
        dynamic.set("follow-height", HostValue::Bool(follow_height))?;
        renderer.set_canvas_device_scale(2.0);
        {
            let _scope = renderer.canvas_callback_scope(aot.render_shared());
            aot.invoke_capture_whole();
        }
        {
            let _scope = renderer.canvas_callback_scope(dynamic.try_render()?);
            dynamic.invoke("capture-whole", &[])?;
        }
        let check = |pixels: &TextureData2D, label, factor: i64, expected: [i64; 2]| {
            assert_eq!(
                [pixels.width(), pixels.height()],
                expected.map(|n| n * factor),
                "{label} with follow-width={follow_width}, follow-height={follow_height}"
            );
            assert_eq!(
                pixels.pixel(30 * factor, 6 * factor),
                Color(0xff0000ff),
                "{label}"
            );
            assert_eq!(pixels.pixel(0, 0), Color(0), "{label}");
        };
        check(&aot.get_whole(), "AOT snapshot", 1, size);
        check(&aot.get_whole_device(), "AOT device pixels", 2, size);
        check(&aot.get_sampled(), "AOT texture", 1, [40, 20]);
        for (name, factor, expected) in [
            ("whole", 1, size),
            ("whole-device", 2, size),
            ("sampled", 1, [40, 20]),
        ] {
            let HostValue::TextureData2D(pixels) = dynamic.get(name)? else {
                return Err(format!("missing interpreter {name} pixels").into());
            };
            check(&pixels, name, factor, expected);
        }
        let HostValue::String(other) = dynamic.get("exported")? else {
            return Err("missing interpreter Canvas PNG".into());
        };
        for exported in [aot.get_exported().as_str(), other.as_str()] {
            let payload = exported
                .strip_prefix("data:image/png;base64,")
                .ok_or("missing Canvas PNG data URL")?;
            let bytes = base64::engine::general_purpose::STANDARD.decode(payload)?;
            let mut png = png::Decoder::new(std::io::Cursor::new(bytes)).read_info()?;
            let mut rgba = vec![0; png.output_buffer_size().ok_or("invalid Canvas PNG size")?];
            let frame = png.next_frame(&mut rgba)?;
            assert_eq!(frame.color_type, png::ColorType::Rgba);
            rgba.truncate(frame.buffer_size());
            check(
                &TextureData2D::from_rgba8(frame.width.into(), frame.height.into(), rgba),
                "PNG",
                2,
                size,
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_detached_snapshots_respect_saved_item_bounds() -> Result<(), Box<dyn std::error::Error>> {
    use base64::Engine;
    use xrack_interpreter::HostValue;
    use xrack_runtime::{Color, Component, TextureData2D};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut aot = canvas_clear_ui::CanvasDetachedSnapshotProbe::new();
    let dynamic = program.create("CanvasDetachedSnapshotProbe")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for clipped in [true, false] {
        aot.set_clipped(clipped);
        dynamic.set("clipped", HostValue::Bool(clipped))?;
        {
            let _scope = renderer.canvas_callback_scope(aot.render_shared());
            aot.invoke_capture();
        }
        {
            let _scope = renderer.canvas_callback_scope(dynamic.try_render()?);
            dynamic.invoke("capture", &[])?;
        }
        let red = Color(0xff0000ff);
        let outside = if clipped { Color(0) } else { red };
        let check = |pixels: &TextureData2D, label| {
            assert_eq!([pixels.width(), pixels.height()], [20, 16], "{label}");
            assert_eq!(pixels.pixel(4, 5), red, "{label}");
            assert_eq!(pixels.pixel(12, 5), outside, "{label}, clipped {clipped}");
            assert_eq!(pixels.pixel(4, 12), outside, "{label}, clipped {clipped}");
        };
        check(&aot.get_direct(), "AOT direct");
        check(&aot.get_sampled(), "AOT texture");
        for name in ["direct", "sampled"] {
            let HostValue::TextureData2D(pixels) = dynamic.get(name)? else {
                return Err(format!("missing interpreter {name} pixels").into());
            };
            check(&pixels, name);
        }
        let HostValue::String(other) = dynamic.get("exported")? else {
            return Err("missing interpreter Canvas PNG".into());
        };
        for exported in [aot.get_exported().as_str(), other.as_str()] {
            let payload = exported
                .strip_prefix("data:image/png;base64,")
                .ok_or("missing Canvas PNG data URL")?;
            let bytes = base64::engine::general_purpose::STANDARD.decode(payload)?;
            let mut png = png::Decoder::new(std::io::Cursor::new(bytes)).read_info()?;
            let mut rgba = vec![0; png.output_buffer_size().ok_or("invalid Canvas PNG size")?];
            let frame = png.next_frame(&mut rgba)?;
            assert_eq!(frame.color_type, png::ColorType::Rgba);
            rgba.truncate(frame.buffer_size());
            check(
                &TextureData2D::from_rgba8(frame.width.into(), frame.height.into(), rgba),
                "PNG",
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_sync_tiled_texture_readback_pins_source_versions()
-> Result<(), Box<dyn std::error::Error>> {
    use base64::Engine;
    use std::{
        cell::{Cell, OnceCell},
        rc::{Rc, Weak},
    };
    use xrack_interpreter::HostValue;
    use xrack_renderer_wgpu::{
        SceneTextureContext, SceneTextureDescriptor, SceneTextureFormat, SceneTextureProvider,
        SceneTextureRegistration, register_scene_texture,
    };
    use xrack_runtime::{Color, Component, TextureData2D};

    struct Feed {
        captures: Rc<Cell<u32>>,
        registration: Weak<OnceCell<SceneTextureRegistration>>,
    }

    impl SceneTextureProvider for Feed {
        fn descriptor(&self) -> SceneTextureDescriptor {
            SceneTextureDescriptor {
                size: [1, 1],
                format: SceneTextureFormat::Srgb8,
                mipmaps: false,
                storage: false,
            }
        }

        fn record(&self, cx: SceneTextureContext<'_>) -> Result<(), String> {
            let next = self.captures.get() + 1;
            self.captures.set(next);
            let color = if next % 2 != 0 {
                wgpu::Color::GREEN
            } else {
                wgpu::Color::BLUE
            };
            clear_canvas_test_texture(cx, color);
            // The next request may see the new revision. The current request
            // should keep using the texture already sampled by its first tile.
            if let Some(registration) = self.registration.upgrade()
                && let Some(registration) = registration.get()
            {
                registration.invalidate();
            }
            Ok(())
        }
    }

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut aot = canvas_clear_ui::CanvasSyncTiledTextureProbe::new();
    let dynamic = program.create("CanvasSyncTiledTextureProbe")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let registration = Rc::new(OnceCell::new());
    let captures = Rc::new(Cell::new(0));
    let registered = register_scene_texture(
        "canvas-sync-tile-revisions",
        Feed {
            captures: captures.clone(),
            registration: Rc::downgrade(&registration),
        },
    )?;
    assert!(registration.set(registered).is_ok());
    let green = Color(0x00ff00ff);
    let blue = Color(0x0000ffff);
    let check = |pixels: &TextureData2D, color, label| {
        assert_eq!([pixels.width(), pixels.height()], [4104, 4], "{label}");
        assert_eq!(pixels.pixel(128, 1), color, "{label}, first tile");
        assert_eq!(pixels.pixel(4100, 1), color, "{label}, second tile");
    };
    {
        let _scope = renderer.canvas_callback_scope(aot.render_shared());
        aot.invoke_read();
    }
    check(&aot.get_viewport_pixels(), green, "AOT viewport");
    check(&aot.get_content_pixels(), blue, "AOT content");
    let exported = aot.get_exported();
    let payload = exported
        .strip_prefix("data:image/png;base64,")
        .ok_or("missing Canvas PNG data URL")?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(payload)?;
    let mut png = png::Decoder::new(std::io::Cursor::new(bytes)).read_info()?;
    let mut rgba = vec![0; png.output_buffer_size().ok_or("invalid Canvas PNG size")?];
    let frame = png.next_frame(&mut rgba)?;
    assert_eq!(frame.color_type, png::ColorType::Rgba);
    assert_eq!(frame.bit_depth, png::BitDepth::Eight);
    rgba.truncate(frame.buffer_size());
    check(
        &TextureData2D::from_rgba8(frame.width.into(), frame.height.into(), rgba),
        green,
        "AOT PNG",
    );
    assert_eq!(captures.get(), 3);

    captures.set(0);
    {
        let _scope = renderer.canvas_callback_scope(dynamic.try_render()?);
        dynamic.invoke("read", &[])?;
    }
    for (name, color) in [("viewport-pixels", green), ("content-pixels", blue)] {
        let HostValue::TextureData2D(pixels) = dynamic.get(name)? else {
            return Err(format!("missing interpreted Canvas readback: {name}").into());
        };
        check(&pixels, color, name);
    }
    assert_eq!(dynamic.get("exported")?, HostValue::String(exported));
    assert_eq!(captures.get(), 3);

    let scene = aot.render();
    for color in [blue, green] {
        let pixels = renderer.read_canvas_pixels(&scene, "drawing", [0, 0], [4104, 4])?;
        check(&pixels, color, "Rust readback");
    }
    assert_eq!(captures.get(), 5);

    aot.set_show(true);
    let visible = aot.render();
    for expected in [[0, 0, 255, 255], [0, 255, 0, 255]] {
        let snapshot = renderer.snapshot_canvas(&visible, "drawing", [0, 0], [4, 4], 1.0)?;
        assert_eq!(snapshot.pixel(1, 1), Some(expected), "same-scene snapshot");
    }
    assert_eq!(captures.get(), 7);

    let hidden = dynamic.try_render()?;
    let snapshot = renderer.snapshot_canvas(&hidden, "drawing", [0, 0], [4, 4], 1.0)?;
    assert_eq!(
        snapshot.pixel(1, 1),
        Some([0, 0, 255, 255]),
        "hidden snapshot"
    );
    assert_eq!(captures.get(), 8);

    renderer.prepare_canvas_frame(&aot.render());
    aot.invoke_request();
    let pending = aot.render();
    let frame = renderer.snapshot(&pending, 64, 16, 1.0, &Interaction::default())?;
    let unrelated = renderer.snapshot_canvas(&pending, "unrelated", [0, 0], [4, 4], 1.0)?;
    assert_eq!(unrelated.pixel(1, 1), Some([0; 4]));
    renderer.finish_canvas_frame(&pending, &frame.layout);
    renderer.device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(std::time::Duration::from_secs(5)),
    })?;
    renderer.finish_canvas_frame(&pending, &frame.layout);
    assert!(aot.get_async_ready());
    assert!(
        [green, blue].contains(&aot.get_async_pixel()),
        "the unrelated snapshot displaced the requested texture"
    );
    Ok(())
}

#[test]
fn canvas_tiled_readback_freezes_typography_and_texture_sources()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_runtime::{Color, TextureData2D};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot = CanvasExportTypographyProbe::new();
    let interpreted = program.create("CanvasExportTypographyProbe")?;
    let submit = |renderer: &mut Renderer, scene: &Node| -> Result<(), String> {
        let frame = renderer.snapshot(scene, 64, 56, 1.0, &Interaction::default())?;
        renderer.finish_canvas_frame(scene, &frame.layout);
        Ok(())
    };

    aot.invoke_capture();
    interpreted.invoke("capture", &[])?;
    submit(&mut renderer, &aot.render())?;
    submit(&mut renderer, interpreted.try_render()?.as_ref())?;
    assert_eq!(aot.get_completed(), 0);
    assert_eq!(interpreted.get("completed")?, HostValue::Int(0));

    // The first tile has been submitted with the old settings and texture.
    renderer.set_text_scale(2.0);
    renderer.set_system_bold_text(true);
    let new_ink = Color(0x00cc_77ff);
    aot.set_ink(new_ink);
    aot.set_rtl(true);
    interpreted.set("ink", HostValue::Color(new_ink))?;
    interpreted.set("rtl", HostValue::Bool(true))?;

    let glyphs = |pixels: &TextureData2D, offset: i64| {
        (0..46)
            .flat_map(|y| (0..62).map(move |x| pixels.pixel(offset + x, y)))
            .collect::<Vec<_>>()
    };
    let mut first_size = 0;
    for (completed, ink) in [(1, Color(0xcc42_11ff)), (2, new_ink)] {
        if completed == 2 {
            aot.invoke_capture();
            interpreted.invoke("capture", &[])?;
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            submit(&mut renderer, &aot.render())?;
            submit(&mut renderer, interpreted.try_render()?.as_ref())?;
            assert_eq!(aot.get_failure(), "");
            assert_eq!(
                interpreted.get("failure")?,
                HostValue::String(String::new())
            );
            if aot.get_completed() == completed
                && interpreted.get("completed")? == HostValue::Int(completed)
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Canvas tile readback did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let pixels = aot.get_result();
        let HostValue::TextureData2D(dynamic) = interpreted.get("result")? else {
            return Err("missing Canvas tile readback".into());
        };
        assert_eq!([pixels.width(), pixels.height()], [8256, 56]);
        assert!(
            pixels.rgba() == dynamic.rgba(),
            "AOT and interpreter readback differ"
        );
        let first = glyphs(&pixels, 0);
        let ink_pixels = first.iter().filter(|pixel| pixel.0 & 255 != 0).count();
        assert!(ink_pixels > 20);
        let left_ink = first
            .chunks_exact(62)
            .flat_map(|row| &row[..40])
            .filter(|pixel| pixel.0 & 255 != 0)
            .count();
        if completed == 1 {
            assert!(
                left_ink < ink_pixels / 4,
                "the first request lost its LTR direction"
            );
        } else {
            assert!(
                left_ink > ink_pixels * 3 / 4,
                "the next request did not use RTL"
            );
        }
        for offset in [0, 4096, 8192] {
            assert!(
                glyphs(&pixels, offset) == first,
                "typography changed at tile {offset}"
            );
            assert_eq!(
                pixels.pixel(offset + 4, 49),
                ink,
                "texture changed at tile {offset}"
            );
        }
        if completed == 1 {
            first_size = ink_pixels;
        } else {
            assert!(
                ink_pixels > first_size * 2,
                "the next request did not use the live preferences"
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_fractional_dirty_regions_repaint_only_the_intersecting_tiles()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_layout::{Size, WindowEffects};
    use xrack_runtime::{Length, TimerQueue};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let tick = |renderer: &mut Renderer, scene: &Node| {
        let layout = renderer.layout(scene, Size::new(12.0, 10.0));
        let now = std::time::Instant::now();
        let mut timers = TimerQueue::default();
        let effects = WindowEffects::collect(scene, &layout);
        timers.sync(now, effects.timers());
        let deliveries = timers.frame_deliveries(now);
        assert_eq!(deliveries.len(), 1);
        for delivery in deliveries {
            assert!(delivery.fire());
        }
    };
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    let white = [255; 4];

    for (fractional, [width, height], [left, top]) in [
        (false, [8.0, 6.0], [32, 24]),
        (true, [7.75, 5.75], [31, 23]),
    ] {
        let mut aot = CanvasFractionalTilePaintProbe::new();
        let dynamic = program.create("CanvasFractionalTilePaintProbe")?;
        aot.set_fractional(fractional);
        dynamic.set("fractional", HostValue::Bool(fractional))?;
        renderer.prepare_canvas_frame(&aot.render());
        renderer.prepare_canvas_frame(dynamic.try_render()?.as_ref());
        tick(&mut renderer, &aot.render());
        tick(&mut renderer, dynamic.try_render()?.as_ref());
        assert_eq!(aot.get_dirty_width(), Length(width * 2.0));
        assert_eq!(aot.get_dirty_height(), Length(height * 2.0));
        let initial =
            snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [12, 10], 4.0)?;
        for (x, y) in [(0, 0), (32, 0), (0, 24), (32, 24)] {
            assert_eq!(initial.pixel(x, y), Some(red), "unpainted edge at {x},{y}");
        }
        assert_eq!(initial.pixel(33, 25), Some(white));

        aot.invoke_repaint_edge();
        dynamic.invoke("repaint-edge", &[])?;
        tick(&mut renderer, &aot.render());
        tick(&mut renderer, dynamic.try_render()?.as_ref());
        assert_eq!(aot.get_dirty_width(), Length(width));
        assert_eq!(aot.get_dirty_height(), Length(height));
        let repainted =
            snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [12, 10], 4.0)?;
        assert_eq!(repainted.pixel(32, 24), Some(blue));
        assert_eq!(repainted.pixel(left, top), Some(blue));
        assert_eq!(repainted.pixel(left - 1, top), Some(red));
        assert_eq!(repainted.pixel(left, top - 1), Some(red));

        aot.invoke_repaint_outside();
        dynamic.invoke("repaint-outside", &[])?;
        tick(&mut renderer, &aot.render());
        tick(&mut renderer, dynamic.try_render()?.as_ref());
        assert_eq!(aot.get_dirty_width(), Length(0.0));
        assert_eq!(aot.get_dirty_height(), Length(0.0));
        let unchanged =
            snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [12, 10], 4.0)?;
        assert_canvas_pixels(&unchanged, &repainted.rgba, "out-of-viewport repaint");
    }
    Ok(())
}

#[test]
fn canvas_resizing_retires_only_the_discarded_viewport_pixels()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_layout::{Size, WindowEffects};
    use xrack_runtime::{Color, Length, TimerQueue};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let tick = |renderer: &mut Renderer, scene: &Node| {
        let layout = renderer.layout(scene, Size::new(16.0, 16.0));
        let now = std::time::Instant::now();
        let mut timers = TimerQueue::default();
        let effects = WindowEffects::collect(scene, &layout);
        timers.sync(now, effects.timers());
        let deliveries = timers.frame_deliveries(now);
        assert_eq!(deliveries.len(), 1);
        for delivery in deliveries {
            assert!(delivery.fire());
        }
    };
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    let white = [255; 4];
    for (full, shrunk, tile_edge, during_shrink, after_repaint) in [
        (48.0, 16.0, 8.0, [white, red], [red, blue]),
        (19.0, 17.0, 8.0, [red, white], [red, blue]),
        (19.0, 17.0, 0.0, [red, white], [red, blue]),
        (19.0, 17.0, 32.0, [red, white], [blue, blue]),
    ] {
        let mut aot = CanvasResizeTileProbe::new();
        let interpreted = program.create("CanvasResizeTileProbe")?;
        aot.set_extent(Length(full));
        interpreted.set("extent", HostValue::Length(Length(full)))?;
        aot.set_tile_edge(Length(tile_edge));
        interpreted.set("tile-edge", HostValue::Length(Length(tile_edge)))?;
        renderer.prepare_canvas_frame(&aot.render());
        renderer.prepare_canvas_frame(interpreted.try_render()?.as_ref());
        for (step, (width, expected)) in [
            (full, [red, red]),
            (shrunk, during_shrink),
            (full, [red, white]),
            (full, after_repaint),
        ]
        .into_iter()
        .enumerate()
        {
            aot.set_extent(Length(width));
            interpreted.set("extent", HostValue::Length(Length(width)))?;
            if step == 3 {
                aot.invoke_repaint();
                interpreted.invoke("repaint", &[])?;
            }
            tick(&mut renderer, &aot.render());
            tick(&mut renderer, interpreted.try_render()?.as_ref());
            let frame =
                snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [16, 16], 1.0)?;
            assert_eq!(
                frame.pixel(1, 1),
                Some(expected[0]),
                "extent {full}, step {step}"
            );
            assert_eq!(
                frame.pixel(10, 1),
                Some(expected[1]),
                "extent {full}, step {step}"
            );
            if width == full {
                assert_eq!(frame.pixel(10, 10), Some([0, 255, 0, 255]));
            }
            if step == 2 || step == 3 {
                {
                    let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(aot.render()));
                    aot.invoke_sample();
                }
                {
                    let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
                    interpreted.invoke("sample", &[])?;
                }
                let expected = if step == 2 {
                    Color(0)
                } else {
                    Color(0x0000ffff)
                };
                assert_eq!(aot.get_sampled(), expected);
                assert_eq!(interpreted.get("sampled")?, HostValue::Color(expected));
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_reentrant_paint_preserves_viewport_tiles_and_dirty_requests()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_layout::{Size, WindowEffects};
    use xrack_runtime::{Color, Length, TimerQueue};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let tick = |renderer: &mut Renderer, node: &Node| {
        let layout = renderer.layout(node, Size::new(24.0, 8.0));
        let now = std::time::Instant::now();
        let mut timers = TimerQueue::default();
        let effects = WindowEffects::collect(node, &layout);
        timers.sync(now, effects.timers());
        let deliveries = timers.frame_deliveries(now);
        assert_eq!(deliveries.len(), 1);
        for delivery in deliveries {
            assert!(delivery.fire());
        }
    };

    for retile in [false, true] {
        let mut aot = CanvasReentrantTileProbe::new();
        let dynamic = program.create("CanvasReentrantTileProbe")?;
        aot.set_retile(retile);
        dynamic.set("retile", HostValue::Bool(retile))?;
        renderer.prepare_canvas_frame(&aot.render());
        renderer.prepare_canvas_frame(dynamic.try_render()?.as_ref());
        tick(&mut renderer, &aot.render());
        tick(&mut renderer, dynamic.try_render()?.as_ref());
        let initial = snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [24, 8], 1.0)?;
        assert!(
            initial
                .rgba
                .chunks_exact(4)
                .all(|pixel| pixel == [255, 0, 0, 255])
        );

        aot.invoke_repaint();
        dynamic.invoke("repaint", &[])?;
        tick(&mut renderer, &aot.render());
        tick(&mut renderer, dynamic.try_render()?.as_ref());
        let repainted =
            snapshot_canvas_raster(&mut renderer, &aot.render(), &dynamic, [24, 8], 1.0)?;
        assert!(
            repainted
                .rgba
                .chunks_exact(4)
                .all(|pixel| pixel == [0, 0, 255, 255]),
            "the new grid must be painted in full after a paint callback changes the viewport, retile={retile}"
        );
        if !retile {
            {
                let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(aot.render()));
                aot.invoke_sample_old();
            }
            {
                let _scope = renderer.canvas_callback_scope(dynamic.try_render()?);
                dynamic.invoke("sample-old", &[])?;
            }
            assert_eq!(aot.get_old_pixel(), Color(0));
            assert_eq!(dynamic.get("old-pixel")?, HostValue::Color(Color(0)));
        }
    }
    let mut aot = CanvasContinuousDirtyProbe::new();
    let dynamic = program.create("CanvasContinuousDirtyProbe")?;
    renderer.prepare_canvas_frame(&aot.render());
    renderer.prepare_canvas_frame(dynamic.try_render()?.as_ref());
    tick(&mut renderer, &aot.render());
    tick(&mut renderer, dynamic.try_render()?.as_ref());
    assert_eq!(aot.get_widest_region(), Length(16.0));
    assert_eq!(
        dynamic.get("widest-region")?,
        HostValue::Length(Length(16.0))
    );
    aot.invoke_request_from_paint();
    dynamic.invoke("request-from-paint", &[])?;
    tick(&mut renderer, &aot.render());
    tick(&mut renderer, dynamic.try_render()?.as_ref());
    assert_eq!(aot.get_widest_region(), Length(20.0));
    assert_eq!(
        dynamic.get("widest-region")?,
        HostValue::Length(Length(20.0))
    );
    Ok(())
}

#[test]
fn canvas_compaction_preserves_the_lifetime_and_order_of_viewport_writes()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    use xrack_runtime::{Color, Length, TimerQueue};

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let tick = |renderer: &mut Renderer, scene: &Node, timers: &mut TimerQueue, now| {
        renderer.prepare_canvas_frame(scene);
        let layout = renderer.layout(scene, xrack_layout::Size::new(32.0, 16.0));
        timers.sync(
            now,
            xrack_layout::WindowEffects::collect(scene, &layout).timers(),
        );
        for delivery in timers.frame_deliveries(now) {
            delivery.fire();
        }
    };
    let submit = |renderer: &mut Renderer, scene: &Node| -> Result<(), String> {
        let frame = renderer.snapshot(scene, 32, 16, 1.0, &Interaction::default())?;
        renderer.finish_canvas_frame(scene, &frame.layout);
        Ok(())
    };

    for persistent in [false, true] {
        let mut aot = CanvasViewportCompactionProbe::new();
        aot.set_persistent(persistent);
        aot.invoke_boot();
        let interpreted = program.create("CanvasViewportCompactionProbe")?;
        interpreted.set("persistent", HostValue::Bool(persistent))?;
        interpreted.invoke("boot", &[])?;

        let mut now = std::time::Instant::now();
        let mut aot_timers = TimerQueue::default();
        let mut dynamic_timers = TimerQueue::default();
        for _ in 0..3 {
            tick(&mut renderer, &aot.render(), &mut aot_timers, now);
            tick(
                &mut renderer,
                interpreted.try_render()?.as_ref(),
                &mut dynamic_timers,
                now,
            );
            submit(&mut renderer, &aot.render())?;
            submit(&mut renderer, interpreted.try_render()?.as_ref())?;
            now += std::time::Duration::from_millis(17);
        }
        aot.invoke_add_tail();
        interpreted.invoke("add-tail", &[])?;
        let initial_count = if persistent { 4 } else { 2 };
        assert_eq!(aot.get_count(), initial_count);
        assert_eq!(interpreted.get("count")?, HostValue::Int(initial_count));

        aot.invoke_queue();
        interpreted.invoke("queue", &[])?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            submit(&mut renderer, &aot.render())?;
            submit(&mut renderer, interpreted.try_render()?.as_ref())?;
            if aot.get_completed() == 1 && interpreted.get("completed")? == HostValue::Int(1) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Canvas compaction did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(aot.get_failure(), "");
        assert_eq!(
            interpreted.get("failure")?,
            HostValue::String(String::new())
        );
        let compacted_count = if persistent { 3 } else { 2 };
        assert_eq!(aot.get_count(), compacted_count);
        assert_eq!(interpreted.get("count")?, HostValue::Int(compacted_count));

        for moved in [false, true] {
            if moved {
                aot.set_location(Length(64.0));
                interpreted.set("location", HostValue::Length(Length(64.0)))?;
                for _ in 0..3 {
                    tick(&mut renderer, &aot.render(), &mut aot_timers, now);
                    tick(
                        &mut renderer,
                        interpreted.try_render()?.as_ref(),
                        &mut dynamic_timers,
                        now,
                    );
                    submit(&mut renderer, &aot.render())?;
                    submit(&mut renderer, interpreted.try_render()?.as_ref())?;
                    now += std::time::Duration::from_millis(17);
                }
            }
            {
                let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(aot.render()));
                aot.invoke_sample();
            }
            {
                let _scope = renderer.canvas_callback_scope(interpreted.try_render()?);
                interpreted.invoke("sample", &[])?;
            }
            let blue = Color(0x141e_ffff);
            for (property, actual, expected) in [
                (
                    "old-top",
                    aot.get_old_top(),
                    if persistent {
                        Color(0xff35_20ff)
                    } else {
                        Color(0)
                    },
                ),
                (
                    "old-bottom",
                    aot.get_old_bottom(),
                    if moved { Color(0) } else { blue },
                ),
                (
                    "old-underlay",
                    aot.get_old_underlay(),
                    if !moved {
                        blue
                    } else if persistent {
                        Color(0x23d9_40ff)
                    } else {
                        Color(0)
                    },
                ),
                ("old-tail", aot.get_old_tail(), Color(0xffbb_22ff)),
            ] {
                assert_eq!(
                    actual, expected,
                    "{property}, persistent={persistent}, moved={moved}"
                );
                assert_eq!(
                    interpreted.get(property)?,
                    HostValue::Color(expected),
                    "{property}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_cached_commands_follow_nested_models_and_paint_order()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let draw =
        |renderer: &mut Renderer, scene: &Node| -> Result<Snapshot, Box<dyn std::error::Error>> {
            renderer.prepare_canvas_frame(scene);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                let frame = renderer.snapshot(scene, 96, 48, 1.0, &Interaction::default())?;
                let waiting = renderer.needs_redraw();
                renderer.finish_canvas_frame(scene, &frame.layout);
                if !waiting {
                    return Ok(frame);
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "Canvas worker did not finish"
                );
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };

    // Edit before constructing the commands to get an uncached reference.
    let mut reference = CanvasMutableCommandInputsProbe::new();
    reference.invoke_edit_inputs();
    reference.invoke_initialize();
    let edited = draw(&mut renderer, &reference.render())?;
    reference.invoke_reorder();
    let reordered = draw(&mut renderer, &reference.render())?;
    assert_eq!(edited.pixel(10, 5), Some([226, 179, 45, 255]));
    assert_eq!(reordered.pixel(10, 5), Some([213, 0, 85, 255]));
    reference.invoke_remove();
    let removed = draw(&mut renderer, &reference.render())?;
    assert_eq!(removed.pixel(71, 35), Some([255; 4]));

    for (tiled, threaded) in [(false, false), (true, false), (true, true)] {
        let mut aot = CanvasMutableCommandInputsProbe::new();
        aot.set_tiled(tiled);
        aot.set_threaded(threaded);
        aot.invoke_initialize();
        let interpreted = program.create("CanvasMutableCommandInputsProbe")?;
        interpreted.set("tiled", xrack_interpreter::HostValue::Bool(tiled))?;
        interpreted.set("threaded", xrack_interpreter::HostValue::Bool(threaded))?;
        interpreted.invoke("initialize", &[])?;

        let stats = renderer.canvas_tile_stats();
        let before = draw(&mut renderer, &aot.render())?;
        let dynamic = draw(&mut renderer, interpreted.try_render()?.as_ref())?;
        assert_canvas_pixels(&dynamic, &before.rgba, "initial Canvas commands");
        if threaded {
            assert!(renderer.canvas_tile_stats().background > stats.background);
        } else if tiled {
            assert!(renderer.canvas_tile_stats().rasterized > stats.rasterized);
        }
        let before_paints = aot.get_paints();
        for (step, callback, update, expected) in [
            (
                1,
                "edit-inputs",
                CanvasMutableCommandInputsProbe::invoke_edit_inputs
                    as fn(&mut CanvasMutableCommandInputsProbe),
                &edited,
            ),
            (
                2,
                "reorder",
                CanvasMutableCommandInputsProbe::invoke_reorder,
                &reordered,
            ),
            (
                3,
                "remove",
                CanvasMutableCommandInputsProbe::invoke_remove,
                &removed,
            ),
        ] {
            update(&mut aot);
            interpreted.invoke(callback, &[])?;
            let frame = draw(&mut renderer, &aot.render())?;
            let dynamic = draw(&mut renderer, interpreted.try_render()?.as_ref())?;
            let label = format!("Canvas {callback}, tiled={tiled}, threaded={threaded}");
            assert_canvas_pixels(&frame, &expected.rgba, &label);
            assert_canvas_pixels(&dynamic, &frame.rgba, &label);
            assert_eq!(aot.get_paints(), before_paints + step, "{label}");
            assert_eq!(
                interpreted.get("paints")?,
                xrack_interpreter::HostValue::Int(aot.get_paints()),
                "{label}"
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_blurred_shadows_blend_before_the_foreground() -> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let all = std::array::from_fn::<_, 22, _>(|index| index as i64);
    for dpi in [1.0, 1.25, 2.0] {
        for scenario in 0..7 {
            let modes: &[i64] = if scenario <= 3 {
                &all
            } else {
                &[0, 5, 9, 11, 12, 21]
            };
            for &mode in modes {
                let mut render = |reference| {
                    let mut aot = CanvasBlurredShadowBlendProbe::new();
                    aot.set_scenario(scenario);
                    aot.set_mode(mode);
                    aot.set_reference(reference);
                    aot.invoke_exercise();

                    let interpreted = program.create("CanvasBlurredShadowBlendProbe")?;
                    interpreted.set("scenario", xrack_interpreter::HostValue::Int(scenario))?;
                    interpreted.set("mode", xrack_interpreter::HostValue::Int(mode))?;
                    interpreted.set("reference", xrack_interpreter::HostValue::Bool(reference))?;
                    interpreted.invoke("exercise", &[])?;
                    snapshot_canvas_raster(
                        &mut renderer,
                        &aot.render(),
                        &interpreted,
                        [112, 64],
                        dpi,
                    )
                };
                let reference = render(true)?;
                let actual = render(false)?;
                if scenario == 0 && mode == 11 {
                    let at = |x: f32, y: f32| actual.pixel((x * dpi) as u32, (y * dpi) as u32);
                    assert_ne!(
                        at(78.0, 34.0),
                        at(99.0, 34.0),
                        "Multiply shadow was dropped"
                    );
                }
                assert_canvas_pixels(
                    &actual,
                    &reference.rgba,
                    &format!("Canvas blurred shadow scenario={scenario}, mode={mode}, DPI={dpi}"),
                );
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_shadow_outside_readback_crop_keeps_the_pixels_readable()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let interpreted = program.create("CanvasShadowReadbackProbe")?;
    let mut aot = CanvasShadowReadbackProbe::new();
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    const SIZE: [u32; 2] = [4128, 42];
    for location in [0.0, 16.25] {
        let location = xrack_runtime::Length(location);
        aot.set_location(location);
        interpreted.set("location", xrack_interpreter::HostValue::Length(location))?;
        let scene = aot.render();
        let dynamic = interpreted.try_render()?;
        let left = renderer.snapshot_canvas(&scene, "drawing", [-3, 0], [32, SIZE[1]], 1.0)?;
        assert_eq!(left.pixel(0, 15), Some([0; 4]), "outside the viewport");
        assert_eq!(left.pixel(4, 15).map(|pixel| pixel[3]), Some(90));

        let near = renderer.snapshot_canvas(&scene, "drawing", [4076, 0], [40, SIZE[1]], 1.0)?;
        aot.set_shadow(false);
        let no_shadow =
            renderer.snapshot_canvas(&aot.render(), "drawing", [4076, 0], [40, SIZE[1]], 1.0)?;
        assert!(near.rgba != no_shadow.rgba, "shadow never reached the crop");
        aot.set_shadow(true);

        let rust = renderer.read_canvas_pixels(&scene, "drawing", [-3, 0], SIZE)?;
        for (offset, crop) in [(0, &left), (4079, &near)] {
            for (y, (row, expected)) in rust
                .rgba()
                .chunks_exact(SIZE[0] as usize * 4)
                .zip(crop.rgba.chunks_exact(crop.width as usize * 4))
                .enumerate()
            {
                let start = offset * 4;
                for (x, (pixel, reference)) in row[start..start + expected.len()]
                    .chunks_exact(4)
                    .zip(expected.chunks_exact(4))
                    .enumerate()
                {
                    // Different crop origins can round edge coverage by
                    // one step. Compare the colors that reach the backdrop.
                    let premultiply =
                        |color: u8, alpha: u8| (u16::from(color) * u16::from(alpha) + 127) / 255;
                    assert!(
                        pixel[3].abs_diff(reference[3]) <= 1
                            && pixel[..3].iter().zip(&reference[..3]).all(|(a, b)| {
                                premultiply(*a, pixel[3]).abs_diff(premultiply(*b, reference[3]))
                                    <= 2
                            }),
                        "location={location:?} x={} y={y}: {pixel:?} vs {reference:?}",
                        x + offset,
                    );
                }
            }
        }

        {
            let _scope = renderer.canvas_callback_scope(std::rc::Rc::new(scene));
            aot.invoke_sample();
        }
        {
            let _scope = renderer.canvas_callback_scope(dynamic);
            interpreted.invoke("sample", &[])?;
        }
        let xrack_interpreter::HostValue::TextureData2D(dynamic) = interpreted.get("pixels")?
        else {
            return Err("missing Canvas viewport readback".into());
        };
        let aot = aot.get_pixels();
        for pixels in [&aot, &dynamic] {
            assert_eq!([pixels.width(), pixels.height()], SIZE.map(i64::from));
            assert!(
                pixels.rgba() == rust.rgba(),
                "different tiled pixel readback"
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_shadows_can_enter_the_viewport_when_ink_bounds_are_unknown()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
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
fn canvas_path_edits_keep_prior_segments_at_large_translations()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..7 {
        let mut render = |shifted| -> Result<Snapshot, Box<dyn std::error::Error>> {
            let mut aot = CanvasPathEditProbe::new();
            aot.set_mode(mode);
            aot.set_shifted(shifted);
            aot.invoke_exercise();
            let interpreted = program.create("CanvasPathEditProbe")?;
            interpreted.set("mode", HostValue::Int(mode))?;
            interpreted.set("shifted", HostValue::Bool(shifted))?;
            interpreted.invoke("exercise", &[])?;
            assert!(
                aot.get_original_hit(),
                "original path lost in mode={mode}, shifted={shifted}"
            );
            assert_eq!(interpreted.get("original-hit")?, HostValue::Bool(true));
            let input = Interaction::default();
            let frame = renderer.snapshot(&aot.render(), 96, 56, 1.0, &input)?;
            let dynamic =
                renderer.snapshot(interpreted.try_render()?.as_ref(), 96, 56, 1.0, &input)?;
            assert_eq!(frame.rgba.len(), dynamic.rgba.len());
            // Independent rasterizations can round a curve edge by one RGBA8 step.
            let difference = frame
                .rgba
                .iter()
                .zip(&dynamic.rgba)
                .position(|(left, right)| left.abs_diff(*right) > 1);
            assert_eq!(difference, None, "mode={mode}, shifted={shifted}");
            Ok(frame)
        };
        let reference = render(false)?;
        let actual = render(true)?;
        assert_eq!(
            actual.pixel(13, 12),
            Some([34, 169, 104, 255]),
            "mode={mode}"
        );
        let new_pixels = (0..30)
            .flat_map(|y| (30..57).map(move |x| (x, y)))
            .filter(|&(x, y)| actual.pixel(x, y) != Some([255; 4]))
            .count();
        assert!(new_pixels > 20, "missing new geometry in mode={mode}");
        assert_canvas_pixels(
            &actual,
            &reference.rgba,
            &format!("Canvas path edit mode={mode}"),
        );
    }
    Ok(())
}

#[test]
fn canvas_authors_geometry_under_a_large_translation_and_linear_transform()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..9 {
        let mut render = |shifted| -> Result<Snapshot, Box<dyn std::error::Error>> {
            let mut aot = CanvasPathAuthoringProbe::new();
            aot.set_mode(mode);
            aot.set_shifted(shifted);
            aot.invoke_exercise();
            let interpreted = program.create("CanvasPathAuthoringProbe")?;
            interpreted.set("mode", HostValue::Int(mode))?;
            interpreted.set("shifted", HostValue::Bool(shifted))?;
            interpreted.invoke("exercise", &[])?;
            assert_eq!(
                interpreted.get("contour")?,
                HostValue::String(aot.get_contour())
            );
            if mode == 0 {
                assert_eq!(aot.get_contour(), " M 28 32 L 64 32 L 64 40 L 28 40 Z");
            }
            let input = Interaction::default();
            let frame = renderer.snapshot(&aot.render(), 96, 56, 1.0, &input)?;
            let dynamic =
                renderer.snapshot(interpreted.try_render()?.as_ref(), 96, 56, 1.0, &input)?;
            assert_eq!(frame.rgba.len(), dynamic.rgba.len());
            // Rasterizing identical curves independently may differ by one coverage step.
            let difference = frame
                .rgba
                .iter()
                .zip(&dynamic.rgba)
                .position(|(left, right)| left.abs_diff(*right) > 1);
            assert_eq!(difference, None, "mode={mode}, shifted={shifted}");
            Ok(frame)
        };

        let reference = render(false)?;
        let actual = render(true)?;
        let label = format!("authoring a path in mode {mode}");
        assert_canvas_pixels(&actual, &reference.rgba, &label);
        assert_eq!(
            actual.pixel(if mode == 8 { 55 } else { 40 }, 36),
            Some([34, 169, 104, 255]),
            "{label}"
        );
        if mode == 0 {
            assert_eq!(actual.pixel(29, 35), Some([34, 169, 104, 255]));
        }
    }
    Ok(())
}

#[test]
fn canvas_svg_relative_and_arc_commands_keep_their_precision()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..10 {
        let mut render = |shifted| -> Result<Snapshot, Box<dyn std::error::Error>> {
            let mut aot = CanvasSvgPathPrecisionProbe::new();
            aot.set_mode(mode);
            aot.set_shifted(shifted);
            aot.invoke_exercise();
            let interpreted = program.create("CanvasSvgPathPrecisionProbe")?;
            interpreted.set("mode", HostValue::Int(mode))?;
            interpreted.set("shifted", HostValue::Bool(shifted))?;
            interpreted.invoke("exercise", &[])?;
            let contour = aot.get_contour();
            let hit = aot.get_hit();
            if mode == 0 {
                assert_eq!(contour, " M 28 36 L 34 36 L 34 44 L 28 44 Z");
                assert!(hit, "the short relative rectangle must be hittable");
            }
            assert_eq!(interpreted.get("contour")?, HostValue::String(contour));
            assert_eq!(interpreted.get("hit")?, HostValue::Bool(hit));
            let input = Interaction::default();
            let frame = renderer.snapshot(&aot.render(), 96, 56, 1.0, &input)?;
            let dynamic =
                renderer.snapshot(interpreted.try_render()?.as_ref(), 96, 56, 1.0, &input)?;
            assert_canvas_pixels(&frame, &dynamic.rgba, &format!("SVG backend mode {mode}"));
            Ok(frame)
        };
        let reference = render(false)?;
        let actual = render(true)?;
        let label = format!("SVG with a distant origin in mode {mode}");
        let ink = actual
            .rgba
            .chunks_exact(4)
            .filter(|&pixel| pixel != [255; 4])
            .count();
        assert!(ink > 20, "{label}");
        assert_canvas_pixels(&actual, &reference.rgba, &label);
    }
    Ok(())
}

#[test]
fn canvas_path_builders_preserve_geometry_at_distant_origins()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..9 {
        let mut render = |distant| -> Result<Snapshot, Box<dyn std::error::Error>> {
            let mut aot = CanvasBuiltPathPrecisionProbe::new();
            aot.set_mode(mode);
            aot.set_distant(distant);
            aot.invoke_exercise();
            let interpreted = program.create("CanvasBuiltPathPrecisionProbe")?;
            interpreted.set("mode", HostValue::Int(mode))?;
            interpreted.set("distant", HostValue::Bool(distant))?;
            interpreted.invoke("exercise", &[])?;
            let contour = aot.get_contour();
            if mode < 5 || mode == 6 || mode == 8 {
                assert!(contour.contains(" C "), "{contour}");
            }
            match mode {
                0 | 4..=8 => {
                    assert!(
                        aot.get_hit(),
                        "interior missing for mode={mode}, distant={distant}"
                    );
                    assert_eq!(interpreted.get("hit")?, HostValue::Bool(true));
                }
                1 => {
                    assert!(contour.starts_with(" M 28 32 L 43 40 C "), "{contour}");
                }
                2 => {
                    assert!(contour.starts_with(" M 28 40 L 37 40 C "), "{contour}");
                }
                _ => {}
            }
            assert_eq!(interpreted.get("contour")?, HostValue::String(contour));
            let input = Interaction::default();
            let frame = renderer.snapshot(&aot.render(), 96, 56, 1.0, &input)?;
            let dynamic =
                renderer.snapshot(interpreted.try_render()?.as_ref(), 96, 56, 1.0, &input)?;
            assert_canvas_pixels(&frame, &dynamic.rgba, "path builder backends");
            Ok(frame)
        };
        let reference = render(false)?;
        let actual = render(true)?;
        let ink = actual
            .rgba
            .chunks_exact(4)
            .filter(|&pixel| pixel != [255; 4])
            .count();
        assert!(ink >= 8, "path builder mode={mode} lost coverage");
        assert_canvas_pixels(
            &actual,
            &reference.rgba,
            &format!("path builder mode {mode}"),
        );
    }
    Ok(())
}

#[test]
fn canvas_svg_arc_geometry_is_stable_across_scale() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    // The rotated ellipse compares uniform scales. The axis-aligned shapes
    // also cover ellipses whose authored radii differ by 160 orders of magnitude.
    for (shape, modes) in [(0, 4), (1, 3), (2, 4)] {
        for route in 0..3 {
            let mut render = |scale_mode| -> Result<Snapshot, Box<dyn std::error::Error>> {
                let mut aot = CanvasSvgArcScaleProbe::new();
                aot.set_scale_mode(scale_mode);
                aot.set_shape(shape);
                aot.set_route(route);
                aot.invoke_exercise();
                let interpreted = program.create("CanvasSvgArcScaleProbe")?;
                interpreted.set("scale-mode", HostValue::Int(scale_mode))?;
                interpreted.set("shape", HostValue::Int(shape))?;
                interpreted.set("route", HostValue::Int(route))?;
                interpreted.invoke("exercise", &[])?;
                let contour = aot.get_contour();
                assert_eq!(
                    interpreted.get("contour")?,
                    HostValue::String(contour.clone())
                );
                if route == 0 {
                    assert!(
                        aot.get_hit(),
                        "SVG arc lost its interior for shape={shape}, scale={scale_mode}"
                    );
                    assert_eq!(interpreted.get("hit")?, HostValue::Bool(true));
                    assert!(contour.contains(" C "));
                }
                let input = Interaction::default();
                let frame = renderer.snapshot(&aot.render(), 96, 56, 1.0, &input)?;
                let dynamic =
                    renderer.snapshot(interpreted.try_render()?.as_ref(), 96, 56, 1.0, &input)?;
                assert_canvas_pixels(&frame, &dynamic.rgba, "SVG arc backends");
                let center = if shape == 1 { (38, 28) } else { (20, 18) };
                assert_eq!(frame.pixel(center.0, center.1), Some([34, 169, 104, 255]));
                Ok(frame)
            };
            let reference = render(0)?;
            for scale_mode in 1..modes {
                let actual = render(scale_mode)?;
                let label = format!("SVG arc shape={shape}, route={route}, scale={scale_mode}");
                assert_canvas_pixels(&actual, &reference.rgba, &label);
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_current_path_draws_without_a_round_trip_through_the_drawing_origin()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..15 {
        let mut render = |shifted| -> Result<Snapshot, Box<dyn std::error::Error>> {
            let mut aot = CanvasPathDrawProbe::new();
            aot.set_mode(mode);
            aot.set_shifted(shifted);
            aot.invoke_exercise();
            let interpreted = program.create("CanvasPathDrawProbe")?;
            interpreted.set("mode", HostValue::Int(mode))?;
            interpreted.set("shifted", HostValue::Bool(shifted))?;
            interpreted.invoke("exercise", &[])?;
            snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [96, 56], 1.0)
        };
        let reference = render(false)?;
        let actual = render(true)?;
        let label = format!("painting a retained path in mode {mode}");
        assert_canvas_pixels(&actual, &reference.rgba, &label);
        let green = Some([34, 169, 104, 255]);
        let white = Some([255; 4]);
        match mode {
            0 | 1 => assert_eq!(actual.pixel(13, 12), green, "{label}"),
            2 | 3 | 5 => assert_eq!(actual.pixel(13, 8), green, "{label}"),
            4 | 6 | 8 | 11 | 12 => {
                assert_eq!(actual.pixel(13, 12), Some([255, 0, 0, 255]), "{label}");
            }
            13 => assert_eq!(actual.pixel(13, 17), Some([255, 0, 0, 255]), "{label}"),
            9 => assert_eq!(actual.pixel(13, 12), Some([0, 0, 255, 255]), "{label}"),
            10 | 14 => {
                let [red, green, blue, _] =
                    actual.pixel(13, 12).ok_or("missing vertical gradient")?;
                assert!(red > blue && blue > 0 && green == 0, "{label}");
            }
            7 => {
                assert_eq!(actual.pixel(29, 34), Some([255, 0, 0, 255]), "{label}");
                assert_eq!(actual.pixel(32, 34), Some([0, 0, 255, 255]), "{label}");
                assert_eq!(actual.pixel(34, 34), white, "{label}");
            }
            _ => unreachable!(),
        }
        if mode == 1 {
            assert_eq!(actual.pixel(48, 35), white, "even-odd hole");
        }
    }
    Ok(())
}

#[test]
fn canvas_path_state_changes_preserve_existing_geometry() -> Result<(), Box<dyn std::error::Error>>
{
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..3 {
        let mut aot = CanvasPathStateProbe::new();
        aot.set_mode(mode);
        aot.invoke_exercise();
        let interpreted = program.create("CanvasPathStateProbe")?;
        interpreted.set("mode", xrack_interpreter::HostValue::Int(mode))?;
        interpreted.invoke("exercise", &[])?;
        assert!(
            aot.get_before() && aot.get_during() && aot.get_after(),
            "mode={mode}"
        );
        assert_eq!(aot.get_saved(), aot.get_restored(), "mode={mode}");
        for name in ["before", "during", "after"] {
            assert_eq!(
                interpreted.get(name)?,
                xrack_interpreter::HostValue::Bool(true)
            );
        }
        assert_eq!(interpreted.get("saved")?, interpreted.get("restored")?);
        let frame =
            snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [80, 50], 1.0)?;
        assert_eq!(frame.pixel(13, 12), Some([0, 0, 0, 255]), "mode={mode}");
        assert_eq!(frame.pixel(20, 12), Some([255; 4]), "mode={mode}");
    }
    Ok(())
}

#[test]
fn canvas_paths_survive_small_invertible_transforms() -> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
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
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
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
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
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
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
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
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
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
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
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
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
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
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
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
fn canvas_affine_strokes_match_explicit_outlines() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..7 {
        for hard in [false, true] {
            let mut render = |reference| -> Result<Snapshot, Box<dyn std::error::Error>> {
                let mut aot = CanvasAffineStrokeProbe::new();
                aot.set_mode(mode);
                aot.set_hard(hard);
                aot.set_reference(reference);
                aot.invoke_exercise();
                let dynamic = program.create("CanvasAffineStrokeProbe")?;
                dynamic.set("mode", HostValue::Int(mode))?;
                dynamic.set("hard", HostValue::Bool(hard))?;
                dynamic.set("reference", HostValue::Bool(reference))?;
                dynamic.invoke("exercise", &[])?;
                let interaction = Interaction::default();
                let aot = renderer.snapshot(&aot.render(), 96, 56, 1.0, &interaction)?;
                let interpreted =
                    renderer.snapshot(dynamic.try_render()?.as_ref(), 96, 56, 1.0, &interaction)?;
                assert_canvas_coverage_pixels(&aot, &interpreted);
                Ok(aot)
            };
            let reference = render(true)?;
            let actual = render(false)?;
            let [x, y] = match mode {
                2 => [22, 20],
                3 => [33, 35],
                5 => [16, 35],
                _ => [32, 35],
            };
            assert_ne!(
                reference.pixel(x, y),
                Some([255; 4]),
                "empty reference in mode {mode}"
            );
            assert_canvas_pixels(
                &actual,
                &reference.rgba,
                &format!("affine stroke mode {mode}, hard coverage {hard}"),
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_projected_linear_gradients_preserve_color_bands() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..10 {
        for hard in [false, true] {
            let mut render = |reference| -> Result<Snapshot, Box<dyn std::error::Error>> {
                let mut aot = CanvasProjectedGradientProbe::new();
                aot.set_mode(mode);
                aot.set_hard(hard);
                aot.set_reference(reference);
                aot.invoke_exercise();
                let dynamic = program.create("CanvasProjectedGradientProbe")?;
                dynamic.set("mode", HostValue::Int(mode))?;
                dynamic.set("hard", HostValue::Bool(hard))?;
                dynamic.set("reference", HostValue::Bool(reference))?;
                dynamic.invoke("exercise", &[])?;
                let interaction = Interaction::default();
                let aot = renderer.snapshot(&aot.render(), 96, 56, 1.0, &interaction)?;
                let interpreted =
                    renderer.snapshot(dynamic.try_render()?.as_ref(), 96, 56, 1.0, &interaction)?;
                assert_canvas_coverage_pixels(&aot, &interpreted);
                Ok(aot)
            };
            let reference = render(true)?;
            let actual = render(false)?;
            let [x, y] = if mode == 1 { [37, 33] } else { [32, 35] };
            assert_ne!(
                reference.pixel(x, y),
                Some([255; 4]),
                "empty reference in mode {mode}"
            );
            assert_canvas_pixels(
                &actual,
                &reference.rgba,
                &format!("projected linear gradient mode {mode}, hard coverage {hard}"),
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_stroke_respects_open_subpaths_with_coincident_ends()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..7 {
        for hard in [false, true] {
            let mut render = |reference| -> Result<Snapshot, Box<dyn std::error::Error>> {
                let mut aot = CanvasOpenStrokeProbe::new();
                aot.set_mode(mode);
                aot.set_hard(hard);
                aot.set_reference(reference);
                aot.invoke_exercise();
                let dynamic = program.create("CanvasOpenStrokeProbe")?;
                dynamic.set("mode", HostValue::Int(mode))?;
                dynamic.set("hard", HostValue::Bool(hard))?;
                dynamic.set("reference", HostValue::Bool(reference))?;
                dynamic.invoke("exercise", &[])?;
                let input = Interaction::default();
                let aot = renderer.snapshot(&aot.render(), 96, 56, 1.0, &input)?;
                let interpreted =
                    renderer.snapshot(dynamic.try_render()?.as_ref(), 96, 56, 1.0, &input)?;
                assert_canvas_coverage_pixels(&aot, &interpreted);
                Ok(aot)
            };
            let reference = render(true)?;
            let actual = render(false)?;
            let green = Some([34, 170, 85, 255]);
            let blue = Some([34, 68, 204, 255]);
            let white = Some([255; 4]);
            assert_eq!(
                actual.pixel(21, 13),
                if mode == 1 { green } else { white },
                "cap mode {mode}"
            );
            assert_eq!(
                actual.pixel(36, 28),
                if mode == 3 || mode == 4 { blue } else { white },
                "fill mode {mode}"
            );
            if hard || mode == 4 {
                assert_canvas_pixels(
                    &actual,
                    &reference.rgba,
                    &format!("open stroke mode {mode}"),
                );
            } else {
                for (x, y) in [(21, 13), (25, 13), (21, 17), (36, 28), (25, 43)] {
                    assert_eq!(
                        actual.pixel(x, y),
                        reference.pixel(x, y),
                        "stroke mode {mode}, pixel {x},{y}"
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn zero_length_canvas_dashes_use_their_line_caps() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..7 {
        for hard in [false, true] {
            let mut render = |reference| -> Result<Snapshot, Box<dyn std::error::Error>> {
                let mut aot = CanvasZeroDashProbe::new();
                aot.set_mode(mode);
                aot.set_hard(hard);
                aot.set_reference(reference);
                aot.invoke_exercise();
                let dynamic = program.create("CanvasZeroDashProbe")?;
                dynamic.set("mode", HostValue::Int(mode))?;
                dynamic.set("hard", HostValue::Bool(hard))?;
                dynamic.set("reference", HostValue::Bool(reference))?;
                dynamic.invoke("exercise", &[])?;
                let interaction = Interaction::default();
                let aot = renderer.snapshot(&aot.render(), 96, 56, 1.0, &interaction)?;
                let interpreted =
                    renderer.snapshot(dynamic.try_render()?.as_ref(), 96, 56, 1.0, &interaction)?;
                assert_canvas_coverage_pixels(&aot, &interpreted);
                Ok(aot)
            };
            let reference = render(true)?;
            let actual = render(false)?;
            let positive = match mode {
                1 => [24, 24],
                4 => [32, 28],
                6 => [20, 28],
                _ => [16, 28],
            };
            let expected = if mode == 2 {
                [255; 4]
            } else {
                [34, 170, 85, 255]
            };
            assert_eq!(
                actual.pixel(positive[0], positive[1]),
                Some(expected),
                "dash cap mode {mode}"
            );
            if hard || mode == 2 {
                assert_canvas_pixels(
                    &actual,
                    &reference.rgba,
                    &format!("zero-length dash mode {mode}, hard coverage {hard}"),
                );
            } else {
                // The fill and stroke round their fringes independently.
                // Check the complete interior and exterior, away from the fringe.
                for (i, pixel) in reference.rgba.chunks_exact(4).enumerate() {
                    if pixel != [34, 170, 85, 255] && pixel != [255; 4] {
                        continue;
                    }
                    let is_interior = i % 96 > 0
                        && i % 96 < 95
                        && (96..96 * 55).contains(&i)
                        && [i - 1, i + 1, i - 96, i + 96]
                            .into_iter()
                            .all(|j| &reference.rgba[j * 4..j * 4 + 4] == pixel);
                    if is_interior {
                        assert_eq!(
                            &actual.rgba[i * 4..i * 4 + 4],
                            pixel,
                            "dash cap mode {mode} at {i}"
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_dashes_keep_joins_and_closed_seams() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..6 {
        for hard in [false, true] {
            let mut render = |reference| -> Result<Snapshot, Box<dyn std::error::Error>> {
                let mut aot = CanvasDashJoinProbe::new();
                aot.set_mode(mode);
                aot.set_hard(hard);
                aot.set_reference(reference);
                aot.invoke_exercise();
                let interpreted = program.create("CanvasDashJoinProbe")?;
                interpreted.set("mode", HostValue::Int(mode))?;
                interpreted.set("hard", HostValue::Bool(hard))?;
                interpreted.set("reference", HostValue::Bool(reference))?;
                interpreted.invoke("exercise", &[])?;
                let input = Interaction::default();
                let aot = renderer.snapshot(&aot.render(), 96, 56, 1.0, &input)?;
                let dynamic =
                    renderer.snapshot(interpreted.try_render()?.as_ref(), 96, 56, 1.0, &input)?;
                assert_canvas_coverage_pixels(&aot, &dynamic);
                Ok(aot)
            };
            let reference = render(true)?;
            let actual = render(false)?;
            if mode != 5 {
                assert_eq!(reference.pixel(21, 13), Some([34, 170, 85, 255]));
            }
            assert_canvas_pixels(
                &actual,
                &reference.rgba,
                &format!("dash join mode={mode}, hard coverage={hard}"),
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_rebases_multi_segment_strokes_under_tiny_transforms()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..6 {
        for hard in [false, true] {
            let mut render = |reference| -> Result<Snapshot, Box<dyn std::error::Error>> {
                let mut aot = CanvasPenProbe::new();
                aot.set_mode(mode);
                aot.set_hard(hard);
                aot.set_reference(reference);
                aot.invoke_exercise();
                let dynamic = program.create("CanvasPenProbe")?;
                dynamic.set("mode", HostValue::Int(mode))?;
                dynamic.set("hard", HostValue::Bool(hard))?;
                dynamic.set("reference", HostValue::Bool(reference))?;
                dynamic.invoke("exercise", &[])?;
                let input = Interaction::default();
                let native = renderer.snapshot(&aot.render(), 96, 56, 1.0, &input)?;
                let interpreted =
                    renderer.snapshot(dynamic.try_render()?.as_ref(), 96, 56, 1.0, &input)?;
                assert_canvas_coverage_pixels(&native, &interpreted);
                Ok(native)
            };
            let expected = render(true)?;
            assert!(
                expected.rgba.chunks_exact(4).any(|pixel| pixel != [255; 4]),
                "empty reference for mode {mode}"
            );
            let actual = render(false)?;
            assert_canvas_pixels(
                &actual,
                &expected.rgba,
                &format!("rebased pen mode {mode}, hard coverage {hard}"),
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_projects_polyline_strokes_under_unbalanced_transforms()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..6 {
        for hard in [false, true] {
            let mut render = |reference| -> Result<Snapshot, Box<dyn std::error::Error>> {
                let mut aot = CanvasProjectedPolylineProbe::new();
                aot.set_mode(mode);
                aot.set_hard(hard);
                aot.set_reference(reference);
                aot.invoke_exercise();
                let dynamic = program.create("CanvasProjectedPolylineProbe")?;
                dynamic.set("mode", HostValue::Int(mode))?;
                dynamic.set("hard", HostValue::Bool(hard))?;
                dynamic.set("reference", HostValue::Bool(reference))?;
                dynamic.invoke("exercise", &[])?;
                let input = Interaction::default();
                let native = renderer.snapshot(&aot.render(), 96, 56, 1.0, &input)?;
                let interpreted =
                    renderer.snapshot(dynamic.try_render()?.as_ref(), 96, 56, 1.0, &input)?;
                assert_canvas_coverage_pixels(&native, &interpreted);
                Ok(native)
            };
            let expected = render(true)?;
            assert!(
                expected.rgba.chunks_exact(4).any(|pixel| pixel != [255; 4]),
                "empty reference for mode {mode}"
            );
            let actual = render(false)?;
            assert_canvas_pixels(
                &actual,
                &expected.rgba,
                &format!("projected polyline mode {mode}, hard coverage {hard}"),
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_projects_polyline_dash_phase_in_visible_regions() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..6 {
        for hard in [false, true] {
            let mut render = |reference| -> Result<Snapshot, Box<dyn std::error::Error>> {
                let mut aot = CanvasProjectedPolylineDashProbe::new();
                aot.set_mode(mode);
                aot.set_hard(hard);
                aot.set_reference(reference);
                aot.invoke_exercise();
                let dynamic = program.create("CanvasProjectedPolylineDashProbe")?;
                dynamic.set("mode", HostValue::Int(mode))?;
                dynamic.set("hard", HostValue::Bool(hard))?;
                dynamic.set("reference", HostValue::Bool(reference))?;
                dynamic.invoke("exercise", &[])?;
                let input = Interaction::default();
                let native = renderer.snapshot(&aot.render(), 96, 56, 1.0, &input)?;
                let interpreted =
                    renderer.snapshot(dynamic.try_render()?.as_ref(), 96, 56, 1.0, &input)?;
                assert_canvas_coverage_pixels(&native, &interpreted);
                Ok(native)
            };
            let expected = render(true)?;
            assert!(
                expected.rgba.chunks_exact(4).any(|pixel| pixel != [255; 4]),
                "empty reference for mode {mode}"
            );
            let actual = render(false)?;
            assert_canvas_pixels(
                &actual,
                &expected.rgba,
                &format!("projected dash phase mode {mode}, hard coverage {hard}"),
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_projects_primitive_borders_under_unbalanced_transforms()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..8 {
        for hard in [false, true] {
            let mut render = |reference| -> Result<Snapshot, Box<dyn std::error::Error>> {
                let mut aot = CanvasProjectedPrimitiveBorderProbe::new();
                aot.set_mode(mode);
                aot.set_hard(hard);
                aot.set_reference(reference);
                aot.invoke_exercise();

                let dynamic = program.create("CanvasProjectedPrimitiveBorderProbe")?;
                dynamic.set("mode", HostValue::Int(mode))?;
                dynamic.set("hard", HostValue::Bool(hard))?;
                dynamic.set("reference", HostValue::Bool(reference))?;
                dynamic.invoke("exercise", &[])?;
                let input = Interaction::default();
                let native = renderer.snapshot(&aot.render(), 96, 56, 1.0, &input)?;
                let interpreted =
                    renderer.snapshot(dynamic.try_render()?.as_ref(), 96, 56, 1.0, &input)?;
                assert_canvas_coverage_pixels(&native, &interpreted);
                Ok(native)
            };
            let expected = render(true)?;
            let actual = render(false)?;
            let green = Some([34, 170, 85, 255]);
            let blue = Some([34, 68, 204, 255]);
            match mode {
                0 => {
                    assert_eq!(actual.pixel(23, 31), green);
                    assert_eq!(actual.pixel(33, 31), blue);
                }
                3 => assert_eq!(actual.pixel(19, 31), green),
                4 => {
                    assert_eq!(actual.pixel(19, 31), Some([255; 4]));
                    assert_eq!(actual.pixel(21, 31), green);
                    assert_eq!(actual.pixel(25, 31), blue);
                }
                5 => assert_eq!(actual.pixel(33, 31), green),
                6 => assert_eq!(actual.pixel(12, 31), blue),
                _ => {}
            }
            assert_canvas_pixels(
                &actual,
                &expected.rgba,
                &format!("projected primitive border mode {mode}, hard coverage {hard}"),
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_projected_box_gradients_keep_the_authored_brush_rectangle()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..6 {
        for hard in [false, true] {
            let mut render = |reference| -> Result<Snapshot, Box<dyn std::error::Error>> {
                let mut aot = CanvasProjectedBoxGradientProbe::new();
                aot.set_mode(mode);
                aot.set_hard(hard);
                aot.set_reference(reference);
                aot.invoke_exercise();

                let dynamic = program.create("CanvasProjectedBoxGradientProbe")?;
                dynamic.set("mode", HostValue::Int(mode))?;
                dynamic.set("hard", HostValue::Bool(hard))?;
                dynamic.set("reference", HostValue::Bool(reference))?;
                dynamic.invoke("exercise", &[])?;
                let input = Interaction::default();
                let native = renderer.snapshot(&aot.render(), 96, 56, 1.0, &input)?;
                let interpreted =
                    renderer.snapshot(dynamic.try_render()?.as_ref(), 96, 56, 1.0, &input)?;
                assert_canvas_coverage_pixels(&native, &interpreted);
                Ok(native)
            };
            let expected = render(true)?;
            let actual = render(false)?;
            if mode == 0 {
                let top = actual
                    .pixel(36, 33)
                    .ok_or("missing sheared gradient sample")?;
                let bottom = actual
                    .pixel(36, 44)
                    .ok_or("missing sheared gradient sample")?;
                assert!(
                    top[0].saturating_sub(bottom[0]) > 8,
                    "sheared gradient lost its color range"
                );
            } else {
                assert!(actual.pixel(33, 31).is_some_and(|pixel| pixel != [255; 4]));
            }
            assert_canvas_pixels(
                &actual,
                &expected.rgba,
                &format!("projected box gradient mode {mode}, hard coverage {hard}"),
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_samples_gradients_with_unrepresentable_device_spans()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..7 {
        for hard in [false, true] {
            let mut render = |reference| -> Result<Snapshot, Box<dyn std::error::Error>> {
                let mut aot = CanvasOverflowGradientProbe::new();
                aot.set_mode(mode);
                aot.set_hard(hard);
                aot.set_reference(reference);
                aot.invoke_exercise();

                let dynamic = program.create("CanvasOverflowGradientProbe")?;
                dynamic.set("mode", HostValue::Int(mode))?;
                dynamic.set("hard", HostValue::Bool(hard))?;
                dynamic.set("reference", HostValue::Bool(reference))?;
                dynamic.invoke("exercise", &[])?;
                let input = Interaction::default();
                let native = renderer.snapshot(&aot.render(), 96, 56, 1.0, &input)?;
                let interpreted =
                    renderer.snapshot(dynamic.try_render()?.as_ref(), 96, 56, 1.0, &input)?;
                assert_canvas_coverage_pixels(&native, &interpreted);
                Ok(native)
            };
            let expected = render(true)?;
            let actual = render(false)?;
            if matches!(mode, 2 | 3 | 5) {
                assert_eq!(actual.pixel(31, 36), Some([219, 50, 42, 255]));
                assert_eq!(actual.pixel(32, 36), Some([34, 68, 204, 255]));
            } else {
                assert!(actual.pixel(33, 36).is_some_and(|pixel| pixel != [255; 4]));
            }
            assert_canvas_pixels(
                &actual,
                &expected.rgba,
                &format!("overflow gradient mode {mode}, hard coverage {hard}"),
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_samples_paint_with_subnormal_axis_scales() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..5 {
        for hard in [false, true] {
            let mut render = |reference| -> Result<Snapshot, Box<dyn std::error::Error>> {
                let mut aot = CanvasSubnormalPaintProbe::new();
                aot.set_mode(mode);
                aot.set_hard(hard);
                aot.set_reference(reference);
                aot.invoke_exercise();

                let dynamic = program.create("CanvasSubnormalPaintProbe")?;
                dynamic.set("mode", HostValue::Int(mode))?;
                dynamic.set("hard", HostValue::Bool(hard))?;
                dynamic.set("reference", HostValue::Bool(reference))?;
                dynamic.invoke("exercise", &[])?;
                let input = Interaction::default();
                let native = renderer.snapshot(&aot.render(), 96, 56, 1.0, &input)?;
                let interpreted =
                    renderer.snapshot(dynamic.try_render()?.as_ref(), 96, 56, 1.0, &input)?;
                assert_canvas_coverage_pixels(&native, &interpreted);
                Ok(native)
            };
            let expected = render(true)?;
            let actual = render(false)?;
            let (x, y) = if mode == 1 || mode == 2 {
                (24, 32)
            } else {
                (32, 24)
            };
            assert!(actual.pixel(x, y).is_some_and(|pixel| pixel != [255; 4]));
            assert_canvas_pixels(
                &actual,
                &expected.rgba,
                &format!("subnormal paint mode {mode}, hard coverage {hard}"),
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_draws_retained_paths_when_the_pen_inverse_overflows()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..9 {
        for hard in [false, true] {
            let mut render = |reference| -> Result<Snapshot, Box<dyn std::error::Error>> {
                let mut aot = CanvasSubnormalRetainedPathProbe::new();
                aot.set_mode(mode);
                aot.set_hard(hard);
                aot.set_reference(reference);
                aot.invoke_exercise();
                let dynamic = program.create("CanvasSubnormalRetainedPathProbe")?;
                dynamic.set("mode", HostValue::Int(mode))?;
                dynamic.set("hard", HostValue::Bool(hard))?;
                dynamic.set("reference", HostValue::Bool(reference))?;
                dynamic.invoke("exercise", &[])?;
                let input = Interaction::default();
                let native = renderer.snapshot(&aot.render(), 96, 56, 1.0, &input)?;
                let interpreted =
                    renderer.snapshot(dynamic.try_render()?.as_ref(), 96, 56, 1.0, &input)?;
                assert_canvas_coverage_pixels(&native, &interpreted);
                Ok(native)
            };
            let expected = render(true)?;
            let actual = render(false)?;
            let (x, y) = if mode == 6 { (32, 34) } else { (32, 24) };
            assert_eq!(
                actual.pixel(x, y) == Some([255; 4]),
                mode == 7,
                "subnormal path mode {mode}, hard coverage {hard}",
            );
            assert_canvas_pixels(
                &actual,
                &expected.rgba,
                &format!("subnormal path mode {mode}, hard coverage {hard}"),
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_projects_blurred_shadows_with_the_authored_transform()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..6 {
        for hard in [false, true] {
            for scale in [1_u32, 2] {
                let mut render = |reference| -> Result<Snapshot, Box<dyn std::error::Error>> {
                    let mut aot = CanvasProjectedBlurredShadowProbe::new();
                    aot.set_mode(mode);
                    aot.set_hard(hard);
                    aot.set_reference(reference);
                    aot.invoke_exercise();
                    let dynamic = program.create("CanvasProjectedBlurredShadowProbe")?;
                    dynamic.set("mode", HostValue::Int(mode))?;
                    dynamic.set("hard", HostValue::Bool(hard))?;
                    dynamic.set("reference", HostValue::Bool(reference))?;
                    dynamic.invoke("exercise", &[])?;
                    let input = Interaction::default();
                    let native = renderer.snapshot(
                        &aot.render(),
                        96 * scale,
                        56 * scale,
                        scale as f32,
                        &input,
                    )?;
                    let interpreted = renderer.snapshot(
                        dynamic.try_render()?.as_ref(),
                        96 * scale,
                        56 * scale,
                        scale as f32,
                        &input,
                    )?;
                    assert_canvas_coverage_pixels(&native, &interpreted);
                    Ok(native)
                };
                let expected = render(true)?;
                let actual = render(false)?;
                if mode == 0 || mode == 5 {
                    assert_eq!(
                        actual.pixel(32 * scale, 38 * scale),
                        Some([34, 170, 85, 255])
                    );
                    assert!(
                        actual
                            .pixel(40 * scale, 32 * scale)
                            .is_some_and(|pixel| pixel[0] < 247)
                    );
                } else if mode == 1 {
                    assert!(
                        actual
                            .pixel(6 * scale, 27 * scale)
                            .is_some_and(|pixel| pixel[0] < 247)
                    );
                }
                assert_canvas_pixels(
                    &actual,
                    &expected.rgba,
                    &format!("projected shadow mode {mode}, hard coverage {hard}, scale {scale}"),
                );
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_clips_projected_curves_before_spending_the_subdivision_budget()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..4 {
        for hard in [false, true] {
            let mut render = |reference| -> Result<Snapshot, Box<dyn std::error::Error>> {
                let mut aot = CanvasOffscreenCurveStrokeProbe::new();
                aot.set_mode(mode);
                aot.set_hard(hard);
                aot.set_reference(reference);
                aot.invoke_exercise();
                let dynamic = program.create("CanvasOffscreenCurveStrokeProbe")?;
                dynamic.set("mode", HostValue::Int(mode))?;
                dynamic.set("hard", HostValue::Bool(hard))?;
                dynamic.set("reference", HostValue::Bool(reference))?;
                dynamic.invoke("exercise", &[])?;
                let input = Interaction::default();
                let native = renderer.snapshot(&aot.render(), 96, 56, 1.0, &input)?;
                let interpreted =
                    renderer.snapshot(dynamic.try_render()?.as_ref(), 96, 56, 1.0, &input)?;
                assert_canvas_coverage_pixels(&native, &interpreted);
                Ok(native)
            };
            let expected = render(true)?;
            assert!(
                expected.rgba.chunks_exact(4).any(|pixel| pixel != [255; 4]),
                "empty reference for mode {mode}"
            );
            let actual = render(false)?;
            assert_canvas_pixels(
                &actual,
                &expected.rgba,
                &format!("offscreen projected curve mode {mode}, hard coverage {hard}"),
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_projects_curved_strokes_under_unbalanced_transforms()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..5 {
        for hard in [false, true] {
            let mut render = |reference| -> Result<Snapshot, Box<dyn std::error::Error>> {
                let mut aot = CanvasProjectedCurveStrokeProbe::new();
                aot.set_mode(mode);
                aot.set_hard(hard);
                aot.set_reference(reference);
                aot.invoke_exercise();
                let dynamic = program.create("CanvasProjectedCurveStrokeProbe")?;
                dynamic.set("mode", HostValue::Int(mode))?;
                dynamic.set("hard", HostValue::Bool(hard))?;
                dynamic.set("reference", HostValue::Bool(reference))?;
                dynamic.invoke("exercise", &[])?;
                let input = Interaction::default();
                let native = renderer.snapshot(&aot.render(), 96, 56, 1.0, &input)?;
                let interpreted =
                    renderer.snapshot(dynamic.try_render()?.as_ref(), 96, 56, 1.0, &input)?;
                assert_canvas_coverage_pixels(&native, &interpreted);
                Ok(native)
            };
            let expected = render(true)?;
            let actual = render(false)?;
            let largest_contrast = expected
                .rgba
                .chunks_exact(4)
                .map(|pixel| {
                    pixel
                        .iter()
                        .map(|&channel| usize::from(255 - channel))
                        .sum::<usize>()
                })
                .max()
                .unwrap_or(0);
            assert!(
                largest_contrast > 0,
                "empty reference for curve mode {mode}"
            );

            // The renderer flattens the reference Bézier outline separately.
            // Allow at most two pixels' worth of coverage difference, confined
            // to the edge. Keep the stricter interpreter/AOT comparison.
            let mut total_error = 0;
            for (index, (pixel, reference)) in actual
                .rgba
                .chunks_exact(4)
                .zip(expected.rgba.chunks_exact(4))
                .enumerate()
            {
                let errors = pixel.iter().zip(reference).map(|(a, b)| a.abs_diff(*b));
                total_error += errors.clone().map(usize::from).sum::<usize>();
                let largest_error = errors.max().unwrap_or(0);
                if largest_error <= 3 {
                    continue;
                }
                let (x, y) = ((index % 96) as u32, (index / 96) as u32);
                let touches_edge = (y.saturating_sub(1)..=(y + 1).min(55)).any(|y| {
                    (x.saturating_sub(1)..=(x + 1).min(95)).any(|x| {
                        expected.pixel(x, y).is_some_and(|neighbor| {
                            neighbor
                                .iter()
                                .zip(reference)
                                .any(|(a, b)| a.abs_diff(*b) > 3)
                        })
                    })
                });
                assert!(
                    touches_edge,
                    "curve mode {mode}, hard coverage {hard}, pixel {x},{y}"
                );
            }
            assert!(
                total_error <= 2 * largest_contrast,
                "curve mode {mode}, hard coverage {hard}, error {total_error}, peak {largest_contrast}"
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_projected_dashes_keep_length_phase_and_caps() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..8 {
        for hard in [false, true] {
            let mut render = |reference| -> Result<Snapshot, Box<dyn std::error::Error>> {
                let mut aot = CanvasProjectedDashProbe::new();
                aot.set_mode(mode);
                aot.set_hard(hard);
                aot.set_reference(reference);
                aot.invoke_exercise();
                let dynamic = program.create("CanvasProjectedDashProbe")?;
                dynamic.set("mode", HostValue::Int(mode))?;
                dynamic.set("hard", HostValue::Bool(hard))?;
                dynamic.set("reference", HostValue::Bool(reference))?;
                dynamic.invoke("exercise", &[])?;
                let input = Interaction::default();
                let aot = renderer.snapshot(&aot.render(), 96, 56, 1.0, &input);
                let interpreted =
                    renderer.snapshot(dynamic.try_render()?.as_ref(), 96, 56, 1.0, &input);
                if mode == 7 {
                    let diag = "Canvas path dash pattern is too dense";
                    assert!(
                        aot.as_ref().is_err_and(|error| error.contains(diag)),
                        "{:?}",
                        aot.as_ref().err()
                    );
                    assert!(interpreted.is_err_and(|error| error.contains(diag)));
                    return aot.map_err(Into::into);
                }
                let aot = aot?;
                assert_canvas_coverage_pixels(&aot, &interpreted?);
                Ok(aot)
            };
            if mode == 7 {
                assert!(render(false).is_err());
            } else {
                let reference = render(true)?;
                let actual = render(false)?;
                assert!(
                    reference
                        .rgba
                        .chunks_exact(4)
                        .any(|pixel| pixel != [255; 4])
                );
                assert_canvas_pixels(
                    &actual,
                    &reference.rgba,
                    &format!("projected dash mode {mode}, hard coverage {hard}"),
                );
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_projected_patterns_and_curved_gradients_keep_their_samples()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..7 {
        for hard in [false, true] {
            let mut render =
                |reference, intermediate| -> Result<Snapshot, Box<dyn std::error::Error>> {
                    let mut aot = CanvasProjectedPaintProbe::new();
                    aot.set_mode(mode);
                    aot.set_hard(hard);
                    aot.set_reference(reference);
                    aot.set_intermediate(intermediate);
                    aot.invoke_exercise();
                    let dynamic = program.create("CanvasProjectedPaintProbe")?;
                    dynamic.set("mode", HostValue::Int(mode))?;
                    dynamic.set("hard", HostValue::Bool(hard))?;
                    dynamic.set("reference", HostValue::Bool(reference))?;
                    dynamic.set("intermediate", HostValue::Bool(intermediate))?;
                    dynamic.invoke("exercise", &[])?;
                    let input = Interaction::default();
                    let aot = renderer.snapshot(&aot.render(), 96, 56, 1.0, &input)?;
                    let interpreted =
                        renderer.snapshot(dynamic.try_render()?.as_ref(), 96, 56, 1.0, &input)?;
                    assert_canvas_coverage_pixels(&aot, &interpreted);
                    Ok(aot)
                };
            let reference = render(true, false)?;
            assert_ne!(
                reference.pixel(37, 37),
                Some([255; 4]),
                "empty reference in mode {mode}"
            );
            for intermediate in [true, false] {
                let actual = render(false, intermediate)?;
                if mode == 1 {
                    assert_eq!(actual.pixel(36, 37), Some([255; 4]), "nonrepeating axis");
                }
                if mode == 5 {
                    assert_eq!(
                        actual.pixel(37, 35),
                        Some([255; 4]),
                        "outside the swept circles"
                    );
                    assert_eq!(
                        actual.pixel(37, 40),
                        Some([255; 4]),
                        "outside the swept circles"
                    );
                }
                assert_canvas_pixels(
                    &actual,
                    &reference.rgba,
                    &format!(
                        "projected paint mode {mode}, hard coverage {hard}, intermediate scale {intermediate}"
                    ),
                );
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_command_outlines_keep_ellipses_and_lines_at_large_transforms()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..12 {
        let mut render = |pose| -> Result<Snapshot, Box<dyn std::error::Error>> {
            let mut aot = CanvasPrimitiveTransformProbe::new();
            aot.set_pose(pose);
            aot.set_mode(mode);
            aot.invoke_exercise();
            let interpreted = program.create("CanvasPrimitiveTransformProbe")?;
            interpreted.set("pose", HostValue::Int(pose))?;
            interpreted.set("mode", HostValue::Int(mode))?;
            interpreted.invoke("exercise", &[])?;
            let interaction = Interaction::default();
            let frame = renderer.snapshot(&aot.render(), 96, 56, 1.0, &interaction)?;
            let dynamic = renderer.snapshot(
                interpreted.try_render()?.as_ref(),
                96,
                56,
                1.0,
                &interaction,
            )?;
            assert_canvas_pixels(
                &frame,
                &dynamic.rgba,
                &format!("primitive backend mode {mode}"),
            );
            Ok(frame)
        };
        let reference = render(0)?;
        let white = Some([255; 4]);
        let green = Some([34, 169, 104, 255]);
        let covered = reference
            .rgba
            .chunks_exact(4)
            .filter(|pixel| *pixel != [255; 4])
            .count();
        if mode == 10 {
            assert_eq!(covered, 0);
        } else {
            assert!(covered > 8, "missing coverage in mode {mode}");
        }
        match mode {
            0 | 7 | 9 | 11 => assert_eq!(reference.pixel(33, 35), green),
            3 | 4 => assert_eq!(reference.pixel(33, 35), white, "empty ellipse interior"),
            5 | 8 => assert_eq!(reference.pixel(32, 35), green),
            _ => {}
        }
        let poses: &[i64] = match mode {
            0 | 7 | 11 => &[1, 2, 3],
            1 => &[1, 2],
            _ => &[1],
        };
        for &pose in poses {
            let actual = render(pose)?;
            assert_canvas_pixels(
                &actual,
                &reference.rgba,
                &format!("primitive mode={mode}, pose={pose}"),
            );
        }
    }
    Ok(())
}

#[test]
fn narrow_canvas_rectangles_keep_coverage_and_paint_at_large_transforms()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_interpreter::HostValue;

    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..9 {
        let mut render = |pose| -> Result<Snapshot, Box<dyn std::error::Error>> {
            let mut aot = CanvasNarrowRectangleProbe::new();
            aot.set_pose(pose);
            aot.set_mode(mode);
            aot.invoke_exercise();
            let interpreted = program.create("CanvasNarrowRectangleProbe")?;
            interpreted.set("pose", HostValue::Int(pose))?;
            interpreted.set("mode", HostValue::Int(mode))?;
            interpreted.invoke("exercise", &[])?;
            snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [96, 56], 1.0)
        };
        let reference = render(0)?;
        let white = Some([255; 4]);
        let green = Some([34, 169, 104, 255]);
        match mode {
            0 | 1 => assert_eq!(reference.pixel(33, 39), green),
            2 => assert_eq!(reference.pixel(29, 39), green),
            3 => {
                assert_eq!(reference.pixel(33, 39), white);
                assert_eq!(reference.pixel(31, 39), Some([204, 51, 17, 255]));
            }
            7 => {
                assert_eq!(reference.pixel(32, 39), Some([0, 0, 255, 255]));
                assert_eq!(reference.pixel(35, 39), Some([255, 0, 0, 255]));
            }
            _ => assert_ne!(reference.pixel(33, 39), white, "mode {mode}"),
        }
        let poses: &[i64] = match mode {
            4 | 7 | 8 => &[1],
            5 | 6 => &[1, 2],
            _ => &[1, 2, 3],
        };
        for &pose in poses {
            let actual = render(pose)?;
            assert_canvas_pixels(
                &actual,
                &reference.rgba,
                &format!("narrow rectangle mode={mode}, pose={pose}"),
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_rectangles_preserve_geometry_brush_bounds_and_inset_borders()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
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
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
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

#[test]
fn canvas_nearest_image_sampling_keeps_texel_boundaries_at_large_zoom()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let bitmap = xrack_runtime::LoadedImage::from_rgba8(
        [2, 2],
        vec![
            255, 0, 0, 255, 0, 0, 255, 255, 0, 255, 0, 255, 255, 255, 0, 255,
        ],
    )
    .ok_or("invalid test image")?;
    let asset = xrack_runtime::Image::Loaded(bitmap);
    for mode in 0..5 {
        let mut render = |pose| {
            let mut aot = CanvasImageTransformProbe::new();
            aot.set_pose(pose);
            aot.set_mode(mode);
            aot.set_texel_asset(asset.clone());
            aot.invoke_exercise_texels();
            let interpreted = program.create("CanvasImageTransformProbe")?;
            interpreted.set("pose", xrack_interpreter::HostValue::Int(pose))?;
            interpreted.set("mode", xrack_interpreter::HostValue::Int(mode))?;
            interpreted.set("texel-asset", asset.clone().into())?;
            interpreted.invoke("exercise-texels", &[])?;
            snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [96, 48], 1.0)
        };
        let reference = render(0)?;
        let left = if matches!(mode, 1 | 2 | 4) {
            [255, 34, 0, 255]
        } else {
            [255, 0, 0, 255]
        };
        let right = if matches!(mode, 1 | 2 | 4) {
            [34, 68, 238, 255]
        } else {
            [0, 0, 255, 255]
        };
        let seam = if mode == 4 { 52 } else { 53 };
        assert_eq!(
            reference.pixel(seam - 1, 22),
            Some(left),
            "image mode={mode}"
        );
        assert_eq!(reference.pixel(seam, 22), Some(right), "image mode={mode}");
        if matches!(mode, 0 | 3) {
            assert_eq!(reference.pixel(52, 23), Some([0, 255, 0, 255]));
            assert_eq!(reference.pixel(53, 23), Some([255, 255, 0, 255]));
        }
        assert_canvas_pixels(
            &render(1)?,
            &reference.rgba,
            &format!("magnified nearest image mode={mode}"),
        );
    }
    Ok(())
}

#[test]
fn canvas_pattern_sampling_follows_state_and_preserves_visible_texels()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let bitmap = xrack_runtime::LoadedImage::from_rgba8(
        [2, 2],
        vec![
            255, 0, 0, 255, 0, 0, 255, 255, 0, 255, 0, 255, 255, 255, 0, 255,
        ],
    )
    .ok_or("invalid pattern asset")?;
    let asset = xrack_runtime::Image::Loaded(bitmap);
    for mode in 0..5 {
        let mut render = |projected| {
            let mut aot = CanvasPatternTransformProbe::new();
            aot.set_projected(projected);
            aot.set_mode(mode);
            aot.set_asset(asset.clone());
            aot.invoke_exercise();
            let interpreted = program.create("CanvasPatternTransformProbe")?;
            interpreted.set("projected", xrack_interpreter::HostValue::Bool(projected))?;
            interpreted.set("mode", xrack_interpreter::HostValue::Int(mode))?;
            interpreted.set("asset", asset.clone().into())?;
            interpreted.invoke("exercise", &[])?;
            snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [96, 48], 1.0)
        };
        let reference = render(false)?;
        let red = [255, 0, 0, 255];
        let blue = [0, 0, 255, 255];
        let (left, right) = if mode >= 3 { (blue, red) } else { (red, blue) };
        assert_eq!(reference.pixel(52, 22), Some(left), "pattern mode={mode}");
        assert_eq!(reference.pixel(53, 22), Some(right), "pattern mode={mode}");
        assert_canvas_pixels(
            &render(true)?,
            &reference.rgba,
            &format!("transformed nearest pattern mode={mode}"),
        );
    }
    let mut aot = CanvasPatternTransformProbe::new();
    aot.invoke_exercise_sampling();
    let interpreted = program.create("CanvasPatternTransformProbe")?;
    interpreted.invoke("exercise-sampling", &[])?;
    assert!(aot.get_sampling_restored());
    assert_eq!(
        interpreted.get("sampling-restored")?,
        xrack_interpreter::HostValue::Bool(true),
    );
    Ok(())
}

#[test]
fn canvas_linear_sampling_ignores_rgb_in_transparent_texels()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let oversized = renderer.device.limits().max_texture_dimension_2d + 1;
    for mode in 0..6 {
        let width = if mode >= 4 { oversized } else { 2 };
        let mut render = |transparent_rgb: [u8; 3]| {
            let mut bytes = [0, 0, 255, 255].repeat(width as usize);
            bytes[..3].copy_from_slice(&transparent_rgb);
            bytes[3] = 0;
            let image = xrack_runtime::LoadedImage::from_rgba8([2, 1], bytes[..8].to_vec())
                .ok_or("invalid alpha test asset")?;
            let asset = xrack_runtime::Image::Loaded(image);
            let pixels = xrack_runtime::TextureData2D::from_rgba8(i64::from(width), 1, bytes);
            let mut aot = CanvasSmoothAlphaProbe::new();
            aot.set_mode(mode);
            aot.set_asset(asset.clone());
            aot.set_pixels(pixels.clone());
            aot.invoke_exercise();
            let interpreted = program.create("CanvasSmoothAlphaProbe")?;
            interpreted.set("mode", xrack_interpreter::HostValue::Int(mode))?;
            interpreted.set("asset", asset.into())?;
            interpreted.set(
                "pixels",
                xrack_interpreter::HostValue::TextureData2D(pixels),
            )?;
            interpreted.invoke("exercise", &[])?;
            snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [96, 48], 1.0)
        };
        let reference = render([0, 0, 255])?;
        let tinted = render([255, 0, 0])?;
        assert_canvas_pixels(
            &tinted,
            &reference.rgba,
            &format!("transparent source RGB in Canvas mode={mode}"),
        );
        let [red, green, blue, alpha] = tinted.pixel(55, 16).ok_or("missing alpha sample")?;
        assert_eq!(red, green, "a transparent red texel colored mode={mode}");
        assert_eq!([blue, alpha], [255, 255]);
        assert!((64..224).contains(&red), "mode={mode} did not filter");
    }
    Ok(())
}

#[test]
fn canvas_minified_patterns_keep_their_device_pixel_phase() -> Result<(), Box<dyn std::error::Error>>
{
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..6 {
        let mut render = |minified| {
            let mut aot = CanvasMinifiedPhaseProbe::new();
            aot.set_mode(mode);
            aot.set_minified(minified);
            aot.invoke_exercise();
            let interpreted = program.create("CanvasMinifiedPhaseProbe")?;
            interpreted.set("mode", xrack_interpreter::HostValue::Int(mode))?;
            interpreted.set("minified", xrack_interpreter::HostValue::Bool(minified))?;
            interpreted.invoke("exercise", &[])?;
            snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [96, 72], 1.0)
        };
        let reference = render(false)?;
        if mode == 4 {
            assert_eq!(reference.pixel(20, 16), Some([0, 0, 255, 255]));
            assert_eq!(reference.pixel(21, 16), Some([0, 255, 0, 255]));
        } else {
            let sample = match mode {
                2 => [55, 16],
                3 => [20, 21],
                _ => [36, 16],
            };
            let expected = if mode == 5 {
                [64, 64, 255, 255]
            } else {
                [0, 0, 255, 255]
            };
            assert_eq!(
                reference.pixel(sample[0], sample[1]),
                Some(expected),
                "mode={mode}"
            );
        }
        assert_canvas_pixels(
            &render(true)?,
            &reference.rgba,
            &format!("Canvas minification phase mode={mode}"),
        );
    }
    Ok(())
}

#[test]
fn canvas_text_keeps_the_logical_font_size_through_transforms()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..8 {
        let mut render = |transformed| {
            let mut aot = CanvasTextScaleProbe::new();
            aot.set_mode(mode);
            aot.set_transformed(transformed);
            let interpreted = program.create("CanvasTextScaleProbe")?;
            interpreted.set("mode", xrack_interpreter::HostValue::Int(mode))?;
            interpreted.set(
                "transformed",
                xrack_interpreter::HostValue::Bool(transformed),
            )?;
            {
                let _scope = renderer.text.canvas_text_scope(&aot.render());
                aot.invoke_exercise();
            }
            {
                let scene = interpreted.try_render()?;
                let _scope = renderer.text.canvas_text_scope(scene.as_ref());
                interpreted.invoke("exercise", &[])?;
            }
            let frame =
                snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [96, 48], 1.0)?;
            if mode == 6 {
                let advance = aot.get_advance();
                let outline = aot.get_outline();
                assert!(advance.0 > 512.0 && !outline.is_empty());
                for _ in 0..2 {
                    renderer.finish_canvas_frame(&aot.render(), &frame.layout);
                    renderer.finish_canvas_frame(interpreted.try_render()?.as_ref(), &frame.layout);
                }
                assert_eq!(aot.get_async_advance(), advance);
                assert_eq!(aot.get_async_outline(), outline);
                assert!(aot.get_text_error().is_empty());
                assert_eq!(
                    interpreted.get("async-advance")?,
                    xrack_interpreter::HostValue::Length(advance),
                );
                assert_eq!(
                    interpreted.get("async-outline")?,
                    xrack_interpreter::HostValue::String(outline),
                );
            }
            Ok::<_, Box<dyn std::error::Error>>((frame, aot.get_advance()))
        };
        let (reference, advance) = render(false)?;
        assert!(
            reference
                .rgba
                .chunks_exact(4)
                .filter(|pixel| *pixel != [255; 4])
                .count()
                > 20
        );
        let (projected, large_advance) = render(true)?;
        if mode == 6 {
            assert_eq!(large_advance.0, advance.0 * 8.0);
        }
        assert_canvas_pixels(
            &projected,
            &reference.rgba,
            &format!("Canvas text mode={mode}"),
        );
    }
    Ok(())
}

#[test]
fn canvas_antialiased_text_survives_minification() -> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for mode in 0..9 {
        let mut render = |minified| {
            renderer.set_text_scale(if minified && mode == 6 { 2.0 } else { 1.0 });
            let mut aot = CanvasTextRasterProbe::new();
            aot.set_mode(mode);
            aot.set_minified(minified);
            {
                let _scope = renderer.text.canvas_text_scope(&aot.render());
                aot.invoke_exercise();
            }
            let interpreted = program.create("CanvasTextRasterProbe")?;
            interpreted.set("mode", xrack_interpreter::HostValue::Int(mode))?;
            interpreted.set("minified", xrack_interpreter::HostValue::Bool(minified))?;
            {
                let scene = interpreted.try_render()?;
                let _scope = renderer.text.canvas_text_scope(scene.as_ref());
                interpreted.invoke("exercise", &[])?;
            }
            snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [96, 72], 1.0)
        };
        let reference = render(false)?;
        assert!(
            reference
                .rgba
                .chunks_exact(4)
                .filter(|pixel| *pixel != [255; 4])
                .count()
                > 20,
            "reference text is empty in mode={mode}"
        );
        if mode == 0 {
            assert!(
                reference.rgba.chunks_exact(4).any(|pixel| {
                    (1..255).contains(&pixel[0]) && pixel[0] == pixel[1] && pixel[2] == 255
                }),
                "the reference has no antialiased edges"
            );
        }
        let actual = render(true)?;
        assert_canvas_pixels(
            &actual,
            &reference.rgba,
            &format!("minified Canvas text mode={mode}"),
        );
    }
    Ok(())
}

#[test]
fn canvas_text_samples_equal_positions_on_the_same_device_grid()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for dpi in [1.0, 2.0] {
        for mode in 0..10 {
            let mut render = |translated| {
                let mut aot = CanvasTextTranslationProbe::new();
                aot.set_mode(mode);
                aot.set_translated(translated);
                aot.invoke_exercise();
                let interpreted = program.create("CanvasTextTranslationProbe")?;
                interpreted.set("mode", xrack_interpreter::HostValue::Int(mode))?;
                interpreted.set("translated", xrack_interpreter::HostValue::Bool(translated))?;
                interpreted.invoke("exercise", &[])?;
                snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [96, 56], dpi)
            };
            let reference = render(false)?;
            assert!(
                reference
                    .rgba
                    .chunks_exact(4)
                    .filter(|pixel| *pixel != [255; 4])
                    .count()
                    > 20,
                "reference text is empty at {dpi}x in mode={mode}"
            );
            let translated = render(true)?;
            assert_canvas_pixels(
                &translated,
                &reference.rgba,
                &format!("Canvas text translation at {dpi}x in mode={mode}"),
            );
        }
    }
    Ok(())
}

#[test]
fn canvas_text_uses_one_pixel_grid_across_tiles() -> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for dpi in [1.0, 1.25, 2.0] {
        for mode in 0..6 {
            for phase in [0.05, 0.25] {
                let mut render = |tiled| {
                    let mut aot = CanvasTiledTextProbe::new();
                    aot.set_mode(mode);
                    aot.set_phase(xrack_runtime::Length(phase));
                    aot.set_tiled(tiled);
                    aot.invoke_exercise();
                    let interpreted = program.create("CanvasTiledTextProbe")?;
                    interpreted.set("mode", xrack_interpreter::HostValue::Int(mode))?;
                    interpreted.set(
                        "phase",
                        xrack_interpreter::HostValue::Length(xrack_runtime::Length(phase)),
                    )?;
                    interpreted.set("tiled", xrack_interpreter::HostValue::Bool(tiled))?;
                    interpreted.invoke("exercise", &[])?;
                    let before = renderer.canvas_tile_stats().rasterized;
                    let scene = aot.render();
                    let frame = snapshot_canvas_raster(
                        &mut renderer,
                        &scene,
                        &interpreted,
                        [128, 80],
                        dpi,
                    )?;
                    if tiled {
                        assert!(renderer.canvas_tile_stats().rasterized >= before + 24);
                    } else if phase == 0.25 {
                        let premultiply = |[r, g, b, alpha]: [u8; 4]| {
                            let channel = |value: u8| {
                                ((u16::from(value) * u16::from(alpha) + 127) / 255) as u8
                            };
                            [channel(r), channel(g), channel(b), alpha]
                        };
                        for scene in [&scene, interpreted.try_render()?.as_ref()] {
                            let full = renderer.snapshot_canvas(
                                scene,
                                "drawing",
                                [0, 0],
                                [96, 64],
                                dpi,
                            )?;
                            let crop = renderer.snapshot_canvas(
                                scene,
                                "drawing",
                                [16, 0],
                                [32, 64],
                                dpi,
                            )?;
                            let offset = (16.0 * dpi) as u32;
                            for y in 0..crop.height {
                                for x in 0..crop.width {
                                    assert_pixel_close(
                                        premultiply(crop.pixel(x, y).ok_or("missing crop pixel")?),
                                        premultiply(
                                            full.pixel(x + offset, y)
                                                .ok_or("missing full pixel")?,
                                        ),
                                        "Canvas text in a cropped snapshot",
                                        x,
                                        y,
                                    );
                                }
                            }
                        }
                    }
                    Ok::<_, Box<dyn std::error::Error>>(frame)
                };
                let direct = render(false)?;
                assert!(
                    direct
                        .rgba
                        .chunks_exact(4)
                        .filter(|pixel| *pixel != [255; 4] && *pixel != [231, 217, 156, 255])
                        .count()
                        > 20
                );
                assert_canvas_pixels(
                    &render(true)?,
                    &direct.rgba,
                    &format!("Canvas text tile seams at {dpi}x, mode={mode}, phase={phase}"),
                );
            }
        }
    }

    let dpi = 1.25;
    let mut reference = CanvasTiledTextProbe::new();
    reference.set_phase(xrack_runtime::Length(0.25));
    reference.invoke_exercise();
    let [width, height] = [160, 100];
    let input = Interaction::default();
    let direct = renderer.snapshot(&reference.render(), width, height, dpi, &input)?;
    let mut aot = CanvasTiledTextProbe::new();
    aot.set_tiled(true);
    aot.set_threaded(true);
    aot.set_phase(xrack_runtime::Length(0.25));
    aot.invoke_exercise();
    let interpreted = program.create("CanvasTiledTextProbe")?;
    interpreted.set("tiled", xrack_interpreter::HostValue::Bool(true))?;
    interpreted.set("threaded", xrack_interpreter::HostValue::Bool(true))?;
    interpreted.set(
        "phase",
        xrack_interpreter::HostValue::Length(xrack_runtime::Length(0.25)),
    )?;
    interpreted.invoke("exercise", &[])?;
    for scene in [&aot.render(), interpreted.try_render()?.as_ref()] {
        renderer.prepare_canvas_frame(scene);
        let complete = renderer.canvas_tile_stats().background + 24;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let frame = renderer.snapshot(scene, width, height, dpi, &input)?;
            if renderer.canvas_tile_stats().background >= complete && !renderer.needs_redraw() {
                assert_canvas_pixels(&frame, &direct.rgba, "Canvas text in worker tiles");
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Canvas text worker tiles did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    Ok(())
}

#[test]
fn canvas_text_stroke_matches_the_styled_glyph_outline() -> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for dpi in [1.0, 2.0] {
        let mut strokes = Vec::new();
        for mode in 0..10 {
            let mut render = |path_reference| {
                let mut aot = CanvasTextJoinProbe::new();
                aot.set_mode(mode);
                aot.set_path_reference(path_reference);
                {
                    let _scope = renderer.text.canvas_text_scope(&aot.render());
                    aot.invoke_exercise();
                }
                let interpreted = program.create("CanvasTextJoinProbe")?;
                interpreted.set("mode", xrack_interpreter::HostValue::Int(mode))?;
                interpreted.set(
                    "path-reference",
                    xrack_interpreter::HostValue::Bool(path_reference),
                )?;
                {
                    let scene = interpreted.try_render()?;
                    let _scope = renderer.text.canvas_text_scope(scene.as_ref());
                    interpreted.invoke("exercise", &[])?;
                }
                snapshot_canvas_raster(&mut renderer, &aot.render(), &interpreted, [112, 64], dpi)
            };
            let reference = render(true)?;
            assert!(
                reference
                    .rgba
                    .chunks_exact(4)
                    .filter(|pixel| *pixel != [255; 4])
                    .count()
                    > 20,
                "glyph outline is empty in mode={mode}"
            );
            let stroke = render(false)?;
            assert_canvas_pixels(
                &stroke,
                &reference.rgba,
                &format!("Canvas styled text stroke mode={mode}, DPI={dpi}"),
            );
            strokes.push(stroke.rgba);
        }
        assert_ne!(strokes[0], strokes[1], "bevel join has miter coverage");
        assert_ne!(strokes[1], strokes[2], "round join has bevel coverage");
        assert_ne!(strokes[0], strokes[3], "the miter limit has no effect");
        assert_ne!(strokes[4], strokes[5], "round caps have butt coverage");
        assert_ne!(strokes[5], strokes[6], "square caps have round coverage");
    }
    Ok(())
}

#[test]
fn canvas_blend_preserves_the_coverage_and_order_of_each_paint()
-> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("canvas_clear.xr"),
        "tests/rendering/canvas/canvas_clear.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let all_modes = std::array::from_fn::<_, 23, _>(|index| index as i64);
    let cases: &[(i64, &[i64])] = &[
        (0, &all_modes),
        (1, &[0, 1, 2, 5, 7, 9, 11, 22]),
        (2, &[1, 2, 5, 7, 9, 22]),
        (3, &[1, 5, 9, 22]),
        (4, &[3, 4, 6, 8, 10, 11, 12, 22]),
        (5, &[0, 9, 11]),
        (6, &[0, 9, 11]),
        (7, &[0, 5, 9, 11]),
        (8, &all_modes),
        (9, &[0, 5, 9, 11]),
        (10, &[0, 1, 2, 5, 9, 11, 22]),
        (11, &[0, 9, 11]),
        (12, &[0, 9, 11]),
        (13, &[0, 11]),
    ];
    for dpi in [1.0, 2.0] {
        for &(scenario, modes) in cases {
            for &mode in modes {
                let mut render = |reference| {
                    let mut aot = CanvasPaintBlendProbe::new();
                    aot.set_scenario(scenario);
                    aot.set_mode(mode);
                    aot.set_reference(reference);
                    {
                        let _scope = renderer.text.canvas_text_scope(&aot.render());
                        aot.invoke_exercise();
                    }
                    let interpreted = program.create("CanvasPaintBlendProbe")?;
                    interpreted.set("scenario", xrack_interpreter::HostValue::Int(scenario))?;
                    interpreted.set("mode", xrack_interpreter::HostValue::Int(mode))?;
                    interpreted.set("reference", xrack_interpreter::HostValue::Bool(reference))?;
                    {
                        let scene = interpreted.try_render()?;
                        let _scope = renderer.text.canvas_text_scope(scene.as_ref());
                        interpreted.invoke("exercise", &[])?;
                    }
                    snapshot_canvas_raster(
                        &mut renderer,
                        &aot.render(),
                        &interpreted,
                        [112, 64],
                        dpi,
                    )
                };
                let reference = render(true)?;
                let actual = render(false)?;
                if scenario == 12 {
                    // Curved antialiasing may affect boundary pixels. Sample
                    // above the straight border, within the border and within
                    // the fill to check that the authored contour stays fixed.
                    let [outside, border, fill] = [9.0, 12.0, 21.0].map(|y| {
                        (
                            actual.pixel((49.0 * dpi) as u32, (y * dpi) as u32),
                            reference.pixel((49.0 * dpi) as u32, (y * dpi) as u32),
                        )
                    });
                    assert_eq!(outside.0, outside.1, "rounded border spilled outside");
                    assert_eq!(border.0, border.1, "rounded border moved inward");
                    assert_eq!(fill.0, fill.1, "rounded border covered the fill");
                    assert_ne!(outside.0, border.0, "rounded border is empty");
                    assert_ne!(border.0, fill.0, "rounded border has the fill color");
                    continue;
                }
                if scenario == 2 && matches!(mode, 9 | 22) {
                    let [left, top, right, bottom] =
                        [20.0, 10.0, 80.0, 45.0].map(|value| (value * dpi) as u32);
                    assert!(
                        (top..bottom).any(|y| {
                            (left..right).any(|x| actual.pixel(x, y) == Some([255; 4]))
                        }),
                        "transparent text did not clear its glyph coverage"
                    );
                }
                assert_canvas_pixels(
                    &actual,
                    &reference.rgba,
                    &format!("Canvas blend mode={mode} scenario={scenario} DPI={dpi}"),
                );
            }
        }
    }
    Ok(())
}
