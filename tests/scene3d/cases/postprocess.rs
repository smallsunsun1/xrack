use crate::*;

#[test]
fn scene_lut_uses_all_three_axes_and_reuses_uploaded_pngs() -> TestResult {
    const NAME: &str = "examples/puzzle3d/lut.xr";
    const VIEW_BYTES: usize = 480 * 248 * 4;
    let invalid = r#"
        export component Invalid inherits Window {
            SceneView3D { scene-lut <- @image-url("models/lut-identity.png"); scene-lut-size <- 4; }
        }
    "#;
    let preview = xrack_compiler::prepare_preview(invalid, NAME, Default::default())?;
    let error = xrack_compiler::check_resources(&preview.module, NAME, None)
        .err()
        .ok_or("accepted a mismatched LUT size")?
        .to_string();
    assert!(
        error.contains("256×16") && error.contains("scene-lut-size 4"),
        "{error}"
    );

    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    for file in ["lut-identity.png", "lut-invert.png", "lut-warm.png"] {
        assert!(inputs.iter().any(|path| path.ends_with(file)), "{file}");
    }
    let interpreted = program.create("LutDemo")?;
    let generated = lut_ui::LutDemo::new();
    let weak = generated.as_weak();
    let mut dynamic_view = PreviewScene::new(Box::new(interpreted.clone()));
    let mut aot_view = PreviewScene::new(Box::new(generated));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    #[derive(Clone, Copy)]
    struct View {
        preset: i64,
        strength: f64,
        size: i64,
        hdr: bool,
        saturation: f64,
    }
    let base = View {
        preset: 0,
        strength: 1.0,
        size: 0,
        hdr: false,
        saturation: 1.0,
    };
    let mut render = |view: View| -> TestResult<_> {
        let mut aot = weak.upgrade().ok_or("missing generated LUT demo")?;
        aot.set_preset(view.preset);
        aot.set_strength(view.strength);
        aot.set_requested_size(view.size);
        aot.set_hdr(view.hdr);
        aot.set_saturation(view.saturation);
        for (name, value) in [
            ("preset", Value::Int(view.preset)),
            ("strength", Value::Float(view.strength)),
            ("requested-size", Value::Int(view.size)),
            ("hdr", Value::Bool(view.hdr)),
            ("saturation", Value::Float(view.saturation)),
        ] {
            interpreted.set(name, value)?;
        }
        let before = renderer.scene_draw_stats();
        let png = aot_view.render(&mut renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert!(
            png.as_slice() == dynamic_view.render(&mut renderer)?,
            "LUT output has AOT/Interpreter parity"
        );
        assert_eq!(
            after.hdr_resolves - before.hdr_resolves,
            u64::from(view.hdr)
        );
        let image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [480, 300]);
        Ok((
            image,
            [
                after.lut_resolves - before.lut_resolves,
                after.lut_uploads - before.lut_uploads,
                after.color_draws - before.color_draws,
                after.bloom_stages() - before.bloom_stages(),
            ],
        ))
    };
    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| -> [u8; 3] {
        std::array::from_fn(|channel| image.rgba[4 * (480 * y + x) + channel])
    };
    let assert_close = |actual: [u8; 3], expected: [u8; 3]| {
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 1),
            "{actual:?} vs {expected:?}"
        );
    };
    let (plain, work) = render(base)?;
    assert_eq!(&work[..2], &[0, 0]);
    let (identity, active) = render(View { preset: 1, ..base })?;
    assert_eq!(active, [1, 1, work[2], 0]);
    let (inverted, active) = render(View { preset: 3, ..base })?;
    assert_eq!(active, [1, 1, work[2], 0]);
    let (mixed, reused) = render(View {
        preset: 3,
        strength: 0.5,
        ..base
    })?;
    assert_eq!(reused, [1, 0, work[2], 0]);
    for (x, y) in [
        (8, 8),
        (62, 81),
        (240, 87),
        (240, 163),
        (310, 77),
        (370, 159),
    ] {
        let expected = pixel(&plain, x, y);
        assert_close(pixel(&identity, x, y), expected);
        assert_close(pixel(&inverted, x, y), expected.map(|v| 255 - v));
        assert_close(pixel(&mixed, x, y), [128; 3]);
    }
    let (warm, first) = render(View {
        preset: 2,
        size: 4,
        ..base
    })?;
    assert_eq!(first, [1, 1, work[2], 0]);
    let [r, g, b] = pixel(&plain, 8, 8).map(f32::from);
    assert_close(
        pixel(&warm, 8, 8),
        [23.0 + 0.9 * r, 10.0 + 0.86 * g, 7.0 + 0.69 * b].map(|channel| channel.round() as u8),
    );
    let (unmatched, rejected) = render(View {
        preset: 2,
        size: 16,
        ..base
    })?;
    assert_eq!(rejected, work);
    assert!(
        unmatched.rgba[..VIEW_BYTES] == plain.rgba[..VIEW_BYTES],
        "invalid dimensions preserve original pixels"
    );
    let (neutral, neutral_pass) = render(View {
        preset: 3,
        strength: 0.0,
        ..base
    })?;
    assert_eq!(neutral_pass, work);
    assert!(
        neutral.rgba[..VIEW_BYTES] == plain.rgba[..VIEW_BYTES],
        "zero LUT strength preserves original pixels"
    );

    let hdr = View {
        hdr: true,
        saturation: 0.0,
        ..base
    };
    let (gray_hdr, _) = render(hdr)?;
    let (graded_hdr, hdr_work) = render(View { preset: 3, ..hdr })?;
    assert_eq!(
        hdr_work,
        [1, 0, work[2], 9],
        "LUT follows bloom in the same resolve"
    );
    for (x, y) in [(8, 8), (240, 164), (240, 87)] {
        assert_close(
            pixel(&graded_hdr, x, y),
            pixel(&gray_hdr, x, y).map(|v| 255 - v),
        );
    }
    eprintln!("LUT validated three RGB axes, 16- and 4-point strips, and GPU texture reuse");
    Ok(())
}

#[test]
fn lens_flare_shares_highlights_and_keeps_optical_inputs_resident() -> TestResult {
    use lens_flare_ui::LensFlareDemo;

    const SOURCE: &str = "examples/puzzle3d/lens_flare.xr";
    let prepared = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    let dynamic = program.create("LensFlareDemo")?;
    let generated = LensFlareDemo::new();
    let weak = generated.as_weak();
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);

    #[derive(Clone, Copy)]
    struct State {
        flare: bool,
        glow: bool,
        covered: bool,
        artwork: bool,
        grading: bool,
        gain: f64,
        threshold: f64,
        bias: f64,
        scale: f64,
        blur: f64,
        aspect: f64,
        dirt: bool,
        starburst: bool,
        heading: xrack_runtime::Vector3D,
        ghosts: i64,
        halo: f64,
        distortion: f64,
        spin: f64,
    }
    #[derive(Debug)]
    struct Work {
        flare: u64,
        pixels: u64,
        highlight: u64,
        shared: u64,
        bloom: u64,
        display: u64,
        reuse: u64,
        uploads: u64,
        geometry: u64,
    }
    let mut draw = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing lens flare example")?;
        app.set_flare_enabled(state.flare);
        app.set_glow(state.glow);
        app.set_covered(state.covered);
        app.set_artwork(state.artwork);
        app.set_grading(state.grading);
        app.set_gain(state.gain);
        app.set_threshold(state.threshold);
        app.set_color_bias(state.bias);
        app.set_source_scale(state.scale);
        app.set_detail_blur(state.blur);
        app.set_aspect(state.aspect);
        app.set_dirt(state.dirt);
        app.set_starburst(state.starburst);
        app.set_camera_heading(state.heading);
        app.set_ghost_count(state.ghosts);
        app.set_halo(state.halo);
        app.set_distortion(state.distortion);
        app.set_spin(state.spin);
        for (field, value) in [
            ("flare-enabled", Value::Bool(state.flare)),
            ("glow", Value::Bool(state.glow)),
            ("covered", Value::Bool(state.covered)),
            ("artwork", Value::Bool(state.artwork)),
            ("grading", Value::Bool(state.grading)),
            ("gain", Value::Float(state.gain)),
            ("threshold", Value::Float(state.threshold)),
            ("color-bias", Value::Float(state.bias)),
            ("source-scale", Value::Float(state.scale)),
            ("detail-blur", Value::Float(state.blur)),
            ("aspect", Value::Float(state.aspect)),
            ("dirt", Value::Bool(state.dirt)),
            ("starburst", Value::Bool(state.starburst)),
            ("camera-heading", Value::Vector3D(state.heading)),
            ("ghost-count", Value::Int(state.ghosts)),
            ("halo", Value::Float(state.halo)),
            ("distortion", Value::Float(state.distortion)),
            ("spin", Value::Float(state.spin)),
        ] {
            dynamic.set(field, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        let after = gpu.scene_draw_stats();
        assert!(png.as_slice() == interpreted.render(&mut preview_gpu)?);
        let image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [384, 264]);
        Ok((
            image.rgba[..384 * 176 * 4].to_vec(),
            Work {
                flare: after.lens_flare_passes - before.lens_flare_passes,
                pixels: after.lens_flare_pixels - before.lens_flare_pixels,
                // Compare logical stages even if a tile pipeline becomes ready
                // between the independent authored and generated draws.
                highlight: after.flare_highlight_stages() - before.flare_highlight_stages(),
                shared: after.lens_flare_shared_highlights - before.lens_flare_shared_highlights,
                bloom: after.bloom_stages() - before.bloom_stages(),
                display: after.display_resolves - before.display_resolves,
                reuse: after.display_input_cache_hits - before.display_input_cache_hits,
                uploads: after.lens_flare_image_uploads - before.lens_flare_image_uploads,
                geometry: after.color_draws - before.color_draws,
            },
        ))
    };
    let base = State {
        flare: true,
        glow: false,
        covered: false,
        artwork: false,
        grading: false,
        gain: 1.25,
        threshold: 1.0,
        bias: -1.0,
        scale: 1.0,
        blur: 0.0,
        aspect: 1.0,
        dirt: true,
        starburst: true,
        heading: xrack_runtime::Vector3D::new(0.0, 0.0, -1.0),
        ghosts: 4,
        halo: 0.65,
        distortion: 1.0,
        spin: 0.0,
    };
    let (plain, work) = draw(State {
        flare: false,
        ..base
    })?;
    assert_eq!([work.flare, work.highlight, work.pixels], [0; 3]);
    let (flared, work) = draw(base)?;
    assert_eq!(
        [
            work.flare,
            work.highlight,
            work.shared,
            work.bloom,
            work.pixels,
            work.display
        ],
        [1, 5, 0, 0, 96 * 44, 1],
        "{work:?}"
    );
    let opposite = |frame: &[u8]| {
        frame
            .chunks_exact(384 * 4)
            .skip(76)
            .take(75)
            .flat_map(|row| row[4 * 215..4 * 350].iter().copied())
            .collect::<Vec<_>>()
    };
    assert_ne!(opposite(&flared), opposite(&plain));
    let (stronger, work) = draw(State { gain: 2.0, ..base })?;
    assert_ne!(stronger, flared);
    assert_eq!(
        [
            work.display,
            work.reuse,
            work.flare,
            work.highlight,
            work.geometry
        ],
        [1, 1, 0, 0, 0]
    );

    let (ghosts, _) = draw(State {
        halo: 0.0,
        distortion: 0.0,
        ..base
    })?;
    let (halo, _) = draw(State { ghosts: 0, ..base })?;
    assert_ne!(opposite(&ghosts), opposite(&halo));
    assert_ne!(opposite(&halo), opposite(&plain));
    let (disabled, work) = draw(State {
        ghosts: 0,
        halo: 0.0,
        ..base
    })?;
    assert_eq!(disabled, plain);
    assert_eq!(work.flare, 0);

    let combined = State { glow: true, ..base };
    let (shared, work) = draw(combined)?;
    assert_eq!(
        [
            work.bloom,
            work.flare,
            work.highlight,
            work.shared,
            work.display
        ],
        [5, 1, 0, 1, 1]
    );
    let (separate, work) = draw(State {
        threshold: 8.0,
        ..combined
    })?;
    assert_ne!(shared, separate);
    assert_eq!(
        [work.bloom, work.flare, work.highlight, work.shared],
        [0, 1, 5, 0]
    );
    let (masked, work) = draw(State {
        artwork: true,
        grading: true,
        ..combined
    })?;
    assert_eq!(work.uploads, 3);
    let (rotated, work) = draw(State {
        spin: 47.0,
        artwork: true,
        grading: true,
        ..combined
    })?;
    assert_ne!(masked, rotated);
    assert_eq!(
        [
            work.uploads,
            work.highlight,
            work.bloom,
            work.geometry,
            work.reuse
        ],
        [0, 0, 0, 0, 1]
    );
    let optics = State {
        artwork: true,
        grading: true,
        ..combined
    };
    let (headed, work) = draw(State {
        heading: xrack_runtime::Vector3D::new(1.0, 0.0, -1.0),
        ..optics
    })?;
    assert_ne!(headed, masked);
    let assert_optics_only = |work: &Work| {
        assert_eq!(
            [
                work.highlight,
                work.bloom,
                work.geometry,
                work.reuse,
                work.uploads
            ],
            [0, 0, 0, 1, 0],
            "{work:?}"
        );
    };
    assert_optics_only(&work);
    for (state, before) in [
        (
            State {
                dirt: false,
                ..optics
            },
            &masked,
        ),
        (
            State {
                starburst: false,
                ..optics
            },
            &masked,
        ),
        (
            State {
                aspect: 0.25,
                ..optics
            },
            &masked,
        ),
    ] {
        let (image, work) = draw(state)?;
        assert_ne!(&image, before);
        assert_optics_only(&work);
    }
    let biased = State {
        bias: 0.95,
        ..combined
    };
    let (clipped_channels, work) = draw(biased)?;
    assert_ne!(clipped_channels, shared);
    assert_eq!(
        [
            work.flare,
            work.highlight,
            work.bloom,
            work.geometry,
            work.reuse
        ],
        [1, 5, 0, 0, 1]
    );
    let (softened, work) = draw(State {
        blur: 20.0,
        ..biased
    })?;
    assert_ne!(softened, clipped_channels);
    assert_optics_only(&work);
    assert_eq!([work.flare, work.pixels], [3, 3 * 96 * 44]);
    let (bright, work) = draw(State {
        scale: 2.0,
        ..biased
    })?;
    assert_ne!(bright, clipped_channels);
    assert_eq!(
        [work.highlight, work.bloom, work.geometry, work.reuse],
        [5, 0, 0, 1]
    );
    let (off, work) = draw(State {
        scale: 0.0,
        ..biased
    })?;
    assert_eq!([work.flare, work.highlight], [0, 0]);
    assert_eq!(
        off,
        draw(State {
            flare: false,
            ..combined
        })?
        .0
    );

    let (occluded, _) = draw(State {
        covered: true,
        ..base
    })?;
    let (occluded_plain, _) = draw(State {
        covered: true,
        flare: false,
        ..base
    })?;
    assert_eq!(
        occluded, occluded_plain,
        "only visible HDR radiance produces flares"
    );
    Ok(())
}

#[test]
fn hdr_bloom_uses_visible_radiance_and_matches_both_backends() -> TestResult {
    const NAME: &str = "examples/puzzle3d/bloom.xr";
    const VIEW_BYTES: usize = 480 * 248 * 4;
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("BloomDemo")?;
    let generated = bloom_ui::BloomDemo::new();
    let weak = generated.as_weak();
    let mut dynamic_view = PreviewScene::new(Box::new(interpreted.clone()));
    let mut aot_view = PreviewScene::new(Box::new(generated));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let mut interpreter_gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    #[derive(Clone, Copy)]
    struct View {
        glow: bool,
        hdr: bool,
        covered: bool,
        glass: bool,
        probe: bool,
        strength: f64,
        threshold: f64,
        levels: i64,
        mask: i64,
        knee: f64,
        highlight_scale: f64,
        highlight_max: f64,
        bleed: f64,
        quality: bool,
        bicubic: bool,
        blend: &'static str,
        retain: bool,
        exposure: f64,
        width: f64,
    }
    let base = View {
        glow: false,
        hdr: true,
        covered: false,
        glass: false,
        probe: false,
        strength: 0.75,
        threshold: 1.0,
        levels: 5,
        mask: -1,
        knee: 0.5,
        highlight_scale: 1.0,
        highlight_max: 65_504.0,
        bleed: 0.0,
        quality: false,
        bicubic: false,
        blend: "additive",
        retain: false,
        exposure: 1.0,
        width: 480.0,
    };
    let mut render = |view: View| -> TestResult<_> {
        let mut aot = weak.upgrade().ok_or("missing generated bloom demo")?;
        aot.set_glow(view.glow);
        aot.set_hdr(view.hdr);
        aot.set_covered(view.covered);
        aot.set_glass(view.glass);
        aot.set_probe(view.probe);
        aot.set_strength(view.strength);
        aot.set_threshold(view.threshold);
        aot.set_levels(view.levels);
        aot.set_level_mask(view.mask);
        aot.set_soft_knee(view.knee);
        aot.set_highlight_scale(view.highlight_scale);
        aot.set_highlight_max(view.highlight_max);
        aot.set_bleed(view.bleed);
        aot.set_high_quality(view.quality);
        aot.set_bicubic(view.bicubic);
        aot.set_blend(view.blend.into());
        aot.set_retain_frame(view.retain);
        aot.set_exposure(view.exposure);
        aot.set_view_width(xrack_runtime::Length(view.width));
        for (name, value) in [
            ("glow", Value::Bool(view.glow)),
            ("hdr", Value::Bool(view.hdr)),
            ("covered", Value::Bool(view.covered)),
            ("glass", Value::Bool(view.glass)),
            ("probe", Value::Bool(view.probe)),
            ("strength", Value::Float(view.strength)),
            ("threshold", Value::Float(view.threshold)),
            ("levels", Value::Int(view.levels)),
            ("level-mask", Value::Int(view.mask)),
            ("soft-knee", Value::Float(view.knee)),
            ("highlight-scale", Value::Float(view.highlight_scale)),
            ("highlight-max", Value::Float(view.highlight_max)),
            ("bleed", Value::Float(view.bleed)),
            ("high-quality", Value::Bool(view.quality)),
            ("bicubic", Value::Bool(view.bicubic)),
            ("blend", Value::String(view.blend.into())),
            ("retain-frame", Value::Bool(view.retain)),
            ("exposure", Value::Float(view.exposure)),
            (
                "view-width",
                Value::Length(xrack_runtime::Length(view.width)),
            ),
        ] {
            interpreted.set(name, value)?;
        }
        let before = renderer.scene_draw_stats();
        let png = aot_view.render(&mut renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert!(
            png.as_slice() == dynamic_view.render(&mut interpreter_gpu)?,
            "the bloom backends diverged"
        );
        let pick = if view.glass {
            "glass"
        } else if view.covered {
            "cover"
        } else {
            "emitter"
        };
        assert_eq!(aot.get_picked(), pick);
        assert_eq!(interpreted.get("picked")?, Value::String(pick.into()));
        assert_eq!(
            after.multisample_resolves - before.multisample_resolves,
            u64::from(view.glass)
        );
        assert_eq!(
            after.transparency_composites - before.transparency_composites,
            u64::from(view.glass)
        );
        let image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [480, 348]);
        Ok((
            image,
            [
                after.hdr_resolves - before.hdr_resolves,
                after.bloom_stages() - before.bloom_stages(),
                after.bloom_pixels - before.bloom_pixels,
                after.color_draws - before.color_draws,
                after.bloom_target_allocations - before.bloom_target_allocations,
                after.display_input_cache_hits - before.display_input_cache_hits,
            ],
        ))
    };
    let halo = |before: &xrack_assets::Raster, after: &xrack_assets::Raster| -> usize {
        (70..150)
            .flat_map(|y| (264..325).map(move |x| 4 * (480 * y + x)))
            .filter(|&offset| after.rgba[offset].saturating_sub(before.rgba[offset]) >= 4)
            .count()
    };
    let same_view = |a: &xrack_assets::Raster, b: &xrack_assets::Raster| {
        a.rgba[..VIEW_BYTES] == b.rgba[..VIEW_BYTES]
    };
    let (plain, ordinary) = render(base)?;
    assert_eq!(
        &ordinary[..3],
        &[1, 0, 0],
        "HDR works without an environment"
    );
    let (ldr, ordinary_ldr) = render(View { hdr: false, ..base })?;
    assert_eq!(&ordinary_ldr[..3], &[0, 0, 0]);
    assert!(!same_view(&plain, &ldr));
    let (exposed, _) = render(View {
        exposure: 0.5,
        ..base
    })?;
    assert!(exposed.rgba[4 * (480 * 110 + 240)] < plain.rgba[4 * (480 * 110 + 240)]);

    let enabled = View { glow: true, ..base };
    let (bright, pyramid) = render(enabled)?;
    assert_eq!(
        &pyramid[..5],
        &[1, 9, 79_200, ordinary[3], 5],
        "all bloom filtering is below full resolution"
    );
    let spread = halo(&plain, &bright);
    assert!(spread > 250, "bloom lights {spread} neighboring pixels");
    let (automatic, _) = render(View {
        hdr: false,
        ..enabled
    })?;
    assert!(
        same_view(&bright, &automatic),
        "bloom turns on HDR independently"
    );
    let (shallow, one_level) = render(View {
        levels: 1,
        ..enabled
    })?;
    assert_eq!(&one_level[..3], &[1, 1, 29_760]);
    assert!(
        halo(&plain, &shallow) < spread,
        "fewer levels narrow the halo"
    );

    let (limited, _) = render(View {
        threshold: 64.0,
        ..enabled
    })?;
    assert!(
        same_view(&plain, &limited),
        "the bright-pass threshold is scene-linear"
    );
    let (zero, skipped) = render(View {
        strength: 0.0,
        ..enabled
    })?;
    assert_eq!(&skipped[..3], &[1, 0, 0]);
    assert!(same_view(&plain, &zero));
    let (masked, _) = render(View {
        covered: true,
        ..base
    })?;
    let (occluded, _) = render(View {
        covered: true,
        ..enabled
    })?;
    assert!(
        same_view(&masked, &occluded),
        "an occluded source contributes no bloom"
    );

    let composite = View {
        glass: true,
        probe: true,
        ..base
    };
    let (clear_glass, _) = render(composite)?;
    let (glow_glass, combined) = render(View {
        glow: true,
        ..composite
    })?;
    assert_eq!(&combined[..3], &pyramid[..3]);
    assert!(halo(&clear_glass, &glow_glass) > 100);
    let (_, smaller) = render(View {
        width: 401.0,
        ..enabled
    })?;
    assert_eq!(smaller[4], 5);
    let (_, reused) = render(enabled)?;
    assert_eq!(
        reused[4], 0,
        "alternating viewport sizes reuses the bloom pyramid"
    );
    let (_, reused_smaller) = render(View {
        width: 401.0,
        ..enabled
    })?;
    assert_eq!(reused_smaller[4], 0);
    let (sparse, work) = render(View {
        mask: 64,
        ..enabled
    })?;
    assert_eq!(work[1], 13);
    assert!(!same_view(&sparse, &bright));
    let (no_levels, work) = render(View { mask: 0, ..enabled })?;
    assert_eq!(work[1], 0);
    assert!(same_view(&plain, &no_levels));
    let (cap, _) = render(View {
        highlight_max: 0.2,
        ..enabled
    })?;
    assert!(halo(&plain, &cap) < spread);
    let (scale, _) = render(View {
        highlight_scale: 2.0,
        ..enabled
    })?;
    assert!(halo(&plain, &scale) >= spread && !same_view(&bright, &scale));
    let (bleed, _) = render(View {
        threshold: 64.0,
        bleed: 0.5,
        ..enabled
    })?;
    assert!(!same_view(&plain, &bleed));
    let (clean_knee, _) = render(View {
        threshold: 12.0,
        knee: 0.0,
        ..enabled
    })?;
    let (soft_knee, _) = render(View {
        threshold: 12.0,
        knee: 1.0,
        ..enabled
    })?;
    assert!(!same_view(&clean_knee, &soft_knee));

    let cached = View {
        retain: true,
        ..enabled
    };
    let (additive, _) = render(cached)?;
    let assert_display_only = |work: [u64; 6]| {
        assert_eq!(
            [work[1], work[2], work[3], work[4], work[5]],
            [0, 0, 0, 0, 1]
        );
    };
    let mut previous = additive;
    for blend in ["screen", "soft-light", "replace", "additive"] {
        let (image, work) = render(View { blend, ..cached })?;
        assert!(!same_view(&previous, &image), "blend mode {blend}");
        assert_display_only(work);
        previous = image;
    }
    let (bicubic, work) = render(View {
        bicubic: true,
        ..cached
    })?;
    assert!(!same_view(&previous, &bicubic));
    assert_display_only(work);
    let (weaker, work) = render(View {
        strength: 0.3,
        bicubic: true,
        ..cached
    })?;
    assert!(!same_view(&bicubic, &weaker));
    assert_display_only(work);
    let (high_quality, work) = render(View {
        quality: true,
        ..cached
    })?;
    assert!(!same_view(&previous, &high_quality));
    assert_eq!(&work[1..3], &[pyramid[1], pyramid[2]]);
    eprintln!(
        "Bloom filtered {} pixels and illuminated {spread} neighboring pixels in the test crop",
        pyramid[2]
    );
    Ok(())
}
