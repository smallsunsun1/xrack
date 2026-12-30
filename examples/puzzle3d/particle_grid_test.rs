//! A 3×2 sheet with one texel per cell makes bleeding immediately visible.
use particle_grid_ui::ParticleGrid;
use xrack_interpreter::Program;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};
use xrack_runtime::{Image, ImageFormat, LoadedImage, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[derive(Debug, Clone, Copy)]
struct Frame {
    age: f64,
    mode: &'static str,
    tween: bool,
    ribbon: bool,
    weighted: bool,
    grid: [i64; 2],
    first: i64,
    frames: i64,
}

fn center(rgba: &[u8]) -> [u8; 3] {
    let i = 4 * (320 * 80 + 80);
    [rgba[i], rgba[i + 1], rgba[i + 2]]
}

#[test]
fn multirow_range_interpolation_and_wrapped_ribbons_keep_their_cells() -> TestResult {
    const FILE: &str = "examples/puzzle3d/particle_grid.xr";
    let fixture = xrack_compiler::prepare_preview(
        include_str!("particle_grid.xr"),
        FILE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&fixture.module, FILE, None)?;
    let live = program.create("ParticleGrid")?;
    let mut scene = ParticleGrid::new();
    let mut png = Vec::new();
    xrack_assets::write_rgba_png(
        &mut png,
        [3, 2],
        &[
            255, 0, 0, 255, 255, 255, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 0, 255, 255,
            255, 255, 255, 255,
        ],
    )?;
    let image = Image::Loaded(LoadedImage::new(ImageFormat::Png, png, [3, 2]));
    scene.set_sheet(image.clone());
    live.set("sheet", Value::Image(image))?;
    let weak = scene.as_weak();
    let mut aot = PreviewScene::new(Box::new(scene));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut a = Renderer::with_device(gpu.clone())?;
    let mut b = Renderer::with_device(gpu)?;
    let mut initial_uploads = None;
    let mut draw = |f: Frame| -> TestResult<Vec<u8>> {
        let mut scene = weak.upgrade().ok_or("detached UI")?;
        scene.set_age(f.age);
        scene.set_mode(f.mode.into());
        scene.set_tween(f.tween);
        scene.set_ribbon(f.ribbon);
        scene.set_weighted(f.weighted);
        scene.set_columns(f.grid[0]);
        scene.set_rows(f.grid[1]);
        scene.set_first(f.first);
        scene.set_frames(f.frames);
        for (key, val) in [
            ("age", Value::Float(f.age)),
            ("mode", Value::String(f.mode.into())),
            ("tween", f.tween.into()),
            ("ribbon", f.ribbon.into()),
            ("weighted", f.weighted.into()),
            ("columns", f.grid[0].into()),
            ("rows", f.grid[1].into()),
            ("first", f.first.into()),
            ("frames", f.frames.into()),
        ] {
            live.set(key, val)?;
        }
        let png = aot.render(&mut a)?;
        assert!(
            png == interpreted.render(&mut b)?,
            "interpreter differs at {f:?}"
        );
        let uploads = a.scene_draw_stats().particle_texture_uploads;
        assert!(uploads > 0);
        assert_eq!(uploads, b.scene_draw_stats().particle_texture_uploads);
        assert_eq!(
            uploads,
            *initial_uploads.get_or_insert(uploads),
            "re-upload at {f:?}"
        );
        let image = xrack_assets::decode_png(png)?;
        assert_eq!(image.rgba.len(), 320 * 160 * 4);
        for (row, line) in image.rgba.chunks_exact(320 * 4).enumerate() {
            let (record, node) = line.split_at(160 * 4);
            assert!(
                record == node,
                "record and scene node differ at row {row} in {f:?}"
            );
        }
        Ok(image.rgba.to_vec())
    };
    let base = Frame {
        age: 0.1,
        mode: "loop",
        tween: false,
        ribbon: false,
        weighted: false,
        grid: [3, 2],
        first: 2,
        frames: 3,
    };
    let green = [0, 255, 0];
    let blue = [0, 0, 255];
    let pink = [255, 0, 255];
    for (age, mode, expected) in [
        (0.1, "loop", green),
        (1.1, "loop", blue),
        (2.1, "loop", pink),
        (3.1, "loop", green),
        (0.1, "reverse", pink),
        (2.1, "reverse", green),
        (3.1, "once", pink),
        (2.4, "ping-pong", blue),
        (0.2, "ping-pong-reverse", pink),
    ] {
        let rgba = draw(Frame { age, mode, ..base })?;
        assert_eq!(center(&rgba), expected, "{age} {mode}");
        assert!(
            rgba.chunks_exact(4)
                .all(|p| p[..3] == expected || p[..3] == [0; 3]),
            "adjacent color at edge {age} {mode}"
        );
    }
    // An omitted physical column count preserves the original strip.
    let strip = Frame {
        first: 0,
        grid: [0, 1],
        ..base
    };
    assert!(
        draw(strip)?
            == draw(Frame {
                grid: [3, 1],
                ..strip
            })?
    );
    for weighted in [false, true] {
        let rgba = draw(Frame {
            age: 0.5,
            tween: true,
            weighted,
            ..base
        })?;
        let [r, g, b] = center(&rgba);
        assert!(
            r <= 1 && g.abs_diff(188) <= 2 && b.abs_diff(188) <= 2,
            "linear mix {r}/{g}/{b}"
        );
        // Last-to-first interpolation stays inside the three-frame subset.
        let wrap = draw(Frame {
            age: 2.5,
            tween: true,
            weighted,
            ..base
        })?;
        assert!(center(&wrap).iter().all(|value| value.abs_diff(188) <= 2));
        let trail = draw(Frame {
            age: 0.95,
            ribbon: true,
            weighted,
            ..base
        })?;
        let count = trail.chunks_exact(4).filter(|p| p[1] > 200).count();
        assert!(count > 300, "empty ribbon {count}");
        assert!(
            trail.chunks_exact(4).all(|p| p[0] < 2 && p[2] < 2),
            "ribbon crossed the end of a cell"
        );
    }
    assert_eq!(
        center(&draw(Frame {
            first: 3,
            frames: 1,
            ..base
        })?),
        blue
    );
    let wide = draw(Frame {
        grid: [1, 2],
        first: 0,
        frames: 2,
        ..base
    })?;
    let width = wide
        .chunks_exact(4)
        .skip(320 * 80)
        .take(160)
        .filter(|p| p[0] > 0 || p[1] > 0)
        .count();
    let height = wide
        .chunks_exact(4)
        .skip(80)
        .step_by(320)
        .filter(|p| p[0] > 0 || p[1] > 0)
        .count();
    assert!(
        width.abs_diff(3 * height) <= 3 && height > 10,
        "cell aspect {width}x{height}"
    );
    // As with invalid legacy strips, reject the texture and keep the white soft sprite.
    for f in [
        Frame { first: 4, ..base },
        Frame { first: -1, ..base },
        Frame {
            first: i64::from(u32::MAX),
            ..base
        },
        Frame {
            grid: [3, 0],
            ..base
        },
        Frame {
            grid: [3, 3],
            ..base
        },
        Frame {
            grid: [-1, 2],
            ..base
        },
        Frame {
            grid: [2, 2],
            ..base
        },
        Frame { frames: 0, ..base },
        Frame {
            frames: 257,
            ..base
        },
    ] {
        let rgba = draw(f)?;
        assert_eq!(center(&rgba), [255; 3], "{f:?}");
        assert!(
            rgba.chunks_exact(4)
                .any(|p| p[0] > 10 && p[0] < 240 && p[0] == p[1] && p[1] == p[2])
        );
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[derive(Clone, Copy, Debug)]
struct Flight {
    time: f64,
    carry: f64,
    spacing: f64,
    offset: f64,
    cut: f64,
    repeat: bool,
    fast: bool,
    segments: i64,
    model: &'static str,
}

fn flight_span(rgba: &[u8], pane: usize) -> Option<(usize, usize)> {
    (0..192)
        .filter(|&x| {
            (0..192).any(|y| {
                let i = 4 * (384 * y + 192 * pane + x);
                rgba[i] > 40
            })
        })
        .fold(None, |range: Option<(usize, usize)>, x| {
            Some((range.map_or(x, |v| v.0), x))
        })
}

#[test]
fn moving_nozzles_affect_birth_velocity_and_culling_without_reuploading_keys() -> TestResult {
    const FILE: &str = "examples/puzzle3d/particle_grid.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("particle_grid.xr"),
        FILE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, FILE, None)?;
    let live = program.create("TrackFlight")?;
    let original = particle_grid_ui::TrackFlight::new();
    let weak = original.as_weak();
    let mut native = PreviewScene::new(Box::new(original));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut a = Renderer::with_device(device.clone())?;
    let mut b = Renderer::with_device(device)?;
    let mut render =
        |name: &str, f: Flight| -> TestResult<(Vec<u8>, Option<(usize, usize)>, u64)> {
            let mut app = weak.upgrade().ok_or("missing flight probe")?;
            app.set_time(f.time);
            app.set_carry(f.carry);
            app.set_spacing(f.spacing);
            app.set_offset(f.offset);
            app.set_cut(f.cut);
            app.set_repeat_path(f.repeat);
            app.set_fast(f.fast);
            app.set_segments(f.segments);
            app.set_model_name(f.model.into());
            for (field, value) in [
                ("time", Value::Float(f.time)),
                ("carry", Value::Float(f.carry)),
                ("spacing", Value::Float(f.spacing)),
                ("offset", Value::Float(f.offset)),
                ("cut", Value::Float(f.cut)),
                ("repeat-path", f.repeat.into()),
                ("fast", f.fast.into()),
                ("segments", f.segments.into()),
                ("model-name", Value::String(f.model.into())),
            ] {
                live.set(field, value)?;
            }
            let png = native.render(&mut a)?.to_vec();
            assert!(png == interpreted.render(&mut b)?, "interpreted {f:?}");
            assert_eq!(live.take_error(), None);
            let uploads = a.scene_draw_stats().particle_track_uploads;
            assert_eq!(uploads, b.scene_draw_stats().particle_track_uploads);
            if let Some(dir) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
                std::fs::write(
                    std::path::PathBuf::from(dir).join(format!("track-{name}.png")),
                    &png,
                )?;
            }
            let image = xrack_assets::decode_png(&png)?;
            assert_eq!(image.size, [384, 192]);
            let span = flight_span(&image.rgba, 0);
            assert_eq!(span, flight_span(&image.rgba, 1), "record vs item {f:?}");
            for row in image.rgba.chunks_exact(384 * 4) {
                assert!(
                    row[..192 * 4]
                        .iter()
                        .zip(&row[192 * 4..])
                        .all(|(&a, &b)| a.abs_diff(b) <= 1),
                    "pane color {f:?}"
                );
            }
            Ok((png, span, uploads))
        };
    let stationary = Flight {
        time: 1.5,
        carry: 0.,
        spacing: 0.,
        offset: 0.,
        cut: 0.,
        repeat: false,
        fast: false,
        segments: 0,
        model: "",
    };
    let moving = Flight {
        carry: 1.,
        ..stationary
    };
    let (initial, span, uploaded) = render("stationary", stationary)?;
    assert!(matches!(span,Some((x,y)) if x<96 && y>96), "{span:?}");
    assert_eq!(uploaded, 1);
    for (name, f, x) in [
        ("moving", moving, 128),
        (
            "local-offset",
            Flight {
                offset: -1.,
                ..stationary
            },
            64,
        ),
        (
            "offset-moving",
            Flight {
                offset: 0.5,
                ..moving
            },
            144,
        ),
        (
            "loop",
            Flight {
                time: 3.5,
                repeat: true,
                ..moving
            },
            128,
        ),
        (
            "half",
            Flight {
                carry: 0.5,
                ..moving
            },
            112,
        ),
        ("jump", Flight { cut: 3.9, ..moving }, 32),
        (
            "end",
            Flight {
                cut: 3.9,
                time: 2.5,
                ..moving
            },
            160,
        ),
        ("boundary", Flight { cut: 4., ..moving }, 128),
        (
            "model",
            Flight {
                model: "primitive:box",
                ..moving
            },
            128,
        ),
    ] {
        let (_, span, uploads) = render(name, f)?;
        let (a, b) = span.ok_or_else(|| format!("missing {name}"))?;
        assert!(
            a < x && b > x && (a + b).abs_diff(2 * x - 1) <= 2,
            "{name}: {a}..{b}"
        );
        assert_eq!(uploads, uploaded);
    }
    let (_, ribbon, uploads) = render(
        "ribbon",
        Flight {
            segments: 8,
            ..moving
        },
    )?;
    assert!(
        matches!(ribbon,Some((a,b)) if a<110 && b>=126),
        "{ribbon:?}"
    );
    assert_eq!(uploads, uploaded);
    assert!(render("scrub", stationary)?.0 == initial);
    let spaced = Flight {
        spacing: 1.,
        ..stationary
    };
    // Two live births at x=0 and x=1. A seek, loop or lower distance
    // threshold must not re-upload the immutable pose keys.
    let (dots, span, count) = render("distance", spaced)?;
    assert!(matches!(span,Some((a,b)) if a<96 && b>128), "{span:?}");
    assert_eq!(count, uploaded);
    let (repeated, _, count) = render(
        "distance-loop",
        Flight {
            time: 3.5,
            repeat: true,
            ..spaced
        },
    )?;
    assert!(repeated == dots);
    assert_eq!(count, uploaded);
    let (_, end, _) = render(
        "distance-end",
        Flight {
            time: 2.25,
            repeat: true,
            ..spaced
        },
    )?;
    assert!(matches!(end,Some((a,b)) if a>120 && b>160), "{end:?}");
    let (_, cut, _) = render("distance-cut", Flight { cut: 3.9, ..spaced })?;
    assert!(cut.is_none());
    assert!(render("distance-rewind", spaced)?.0 == dots);
    let (_, shifted, _) = render(
        "distance-offset",
        Flight {
            offset: -0.5,
            ..spaced
        },
    )?;
    assert!(
        matches!(shifted, Some((a,b)) if a<80 && b>112 && b<119),
        "{shifted:?}"
    );
    let (_, with_carry, _) = render(
        "distance-carry",
        Flight {
            carry: 1.,
            ..spaced
        },
    )?;
    assert!(
        matches!(with_carry,Some((a,b)) if a>120 && a<128 && b>128),
        "{with_carry:?}"
    );
    let (_, mixed, _) = render(
        "distance-model",
        Flight {
            model: "primitive:box",
            ..spaced
        },
    )?;
    assert!(matches!(mixed,Some((a,b)) if a<96 && b>128), "{mixed:?}");
    let (_, trails, _) = render(
        "distance-trails",
        Flight {
            segments: 8,
            carry: 1.,
            time: 1.75,
            ..spaced
        },
    )?;
    // The 0.36 s tail spans 23.04 pixels and ends at the boundary
    // x=144. The final covered pixel center is 143.5.
    assert!(
        matches!(trails,Some((a,b)) if a.abs_diff(121)<=2 && b.abs_diff(143)<=1),
        "{trails:?}"
    );
    // The birth is at x=-4, outside the camera's [-3,3] extent.
    let (_, hidden, _) = render(
        "outside",
        Flight {
            fast: true,
            ..stationary
        },
    )?;
    assert!(hidden.is_none());
    let (_, visible, _) = render(
        "incoming",
        Flight {
            fast: true,
            ..moving
        },
    )?;
    assert!(matches!(visible,Some((a,b)) if a<96 && b>96));
    assert_eq!(
        render(
            "invalid",
            Flight {
                carry: 1.1,
                ..moving
            }
        )?
        .1,
        None
    );
    Ok(())
}

#[test]
fn a_variable_speed_nozzle_can_trade_time_for_distance_at_equal_population() -> TestResult {
    const FILE: &str = "examples/puzzle3d/particle_trails.xr";
    particle_trails_ui::xrack_assets()?.verify()?;
    let preview = xrack_compiler::prepare_preview(
        include_str!("particle_trails.xr"),
        FILE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, FILE, None)?;
    let live = program.create("ParticleBirthTrackDemo")?;
    let mut original = particle_trails_ui::ParticleBirthTrackDemo::new();
    original.set_uneven(true);
    live.set("uneven", true.into())?;
    let weak = original.as_weak();
    let mut native = PreviewScene::new(Box::new(original));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut a = Renderer::with_device(device.clone())?;
    let mut b = Renderer::with_device(device)?;
    let mut draw =
        |name: &str, time: f64, spacing: bool, carry: bool| -> TestResult<(Vec<u8>, u64)> {
            let mut app = weak.upgrade().ok_or("missing variable speed demo")?;
            app.set_time(time);
            app.set_by_distance(spacing);
            app.set_carry(carry);
            live.set("time", Value::Float(time))?;
            live.set("by-distance", spacing.into())?;
            live.set("carry", carry.into())?;
            let before = a.scene_draw_stats();
            let png = native.render(&mut a)?.to_vec();
            assert!(
                png == interpreted.render(&mut b)?,
                "AOT and interpreter differ at {name}"
            );
            assert_eq!(live.take_error(), None);
            let after = a.scene_draw_stats();
            assert_eq!(after.particle_track_uploads, 1);
            if let Some(dir) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
                std::fs::write(
                    std::path::PathBuf::from(dir).join(format!("spacing-{name}.png")),
                    &png,
                )?;
            }
            let image = xrack_assets::decode_png(&png)?;
            assert_eq!(image.size, [624, 396]);
            Ok((
                image.rgba[..624 * 284 * 4].to_vec(),
                after.particle_instances - before.particle_instances,
            ))
        };
    let (timed, n) = draw("time", 2., false, false)?;
    assert_eq!(n, 13);
    let (spaced, n) = draw("distance", 2., true, false)?;
    assert_eq!(n, 13);
    assert!(timed != spaced);
    let (drift, n) = draw("carry", 2., true, true)?;
    assert_eq!(n, 13);
    assert!(drift != spaced);
    // By the midpoint the nozzle has covered only half of the path.
    assert_eq!(draw("half-time", 1.5, false, false)?.1, 10);
    assert_eq!(draw("half-distance", 1.5, true, false)?.1, 7);
    let replay = draw("seek", 2., true, false)?.0;
    // Temporal ray lighting changes the opaque guide independently of
    // the emitter. Compare the complete particle footprint and colors on
    // replay. AOT and the live interpreter match the full PNG at each step.
    let particles = |pixels: &[u8]| {
        pixels
            .chunks_exact(4)
            .enumerate()
            .filter(|(_, p)| p[0] > 170 && p[1] < 145 && p[2] > 125)
            .map(|(i, p)| (i, [p[0], p[1], p[2], p[3]]))
            .collect::<Vec<_>>()
    };
    let expected = particles(&spaced);
    assert!(expected.len() > 450 && expected == particles(&replay));
    if a.scene_draw_stats().ray_frames == 0 {
        assert!(spaced == replay);
    }
    Ok(())
}

#[test]
fn docking_reuses_the_gltf_clock_and_preserves_both_nozzle_offsets() -> TestResult {
    const FILE: &str = "examples/puzzle3d/animation_cues.xr";
    animation_cues_ui::xrack_assets()?.verify()?;
    let preview = xrack_compiler::prepare_preview(
        include_str!("animation_cues.xr"),
        FILE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, FILE, None)?;
    let live = program.create("MotionDock")?;
    let mut original = animation_cues_ui::MotionDock::new();
    original.set_auto_clock(false);
    live.set("auto-clock", false.into())?;
    let weak = original.as_weak();
    let mut native = PreviewScene::new(Box::new(original));
    let mut interpreter = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut a = Renderer::with_device(device.clone())?;
    let mut b = Renderer::with_device(device)?;
    let mut frame = |name: &str, warp: bool, pad_b: bool, jets: bool| -> TestResult<Vec<u8>> {
        let mut app = weak.upgrade().ok_or("missing dock")?;
        app.set_alternate(pad_b);
        app.set_warped(warp);
        app.set_exhaust(jets);
        live.set("warped", warp.into())?;
        live.set("alternate", pad_b.into())?;
        live.set("exhaust", jets.into())?;
        let png = native.render(&mut a)?.to_vec();
        assert!(png == interpreter.render(&mut b)?, "flight {name}");
        assert_eq!(live.take_error(), None);
        assert_eq!(live.get("location")?, Value::Point3D(app.get_location()));
        assert_eq!(live.get("heading")?, Value::Vector3D(app.get_heading()));
        assert_eq!(live.get("aligned")?, Value::Bool(app.get_aligned()));
        assert_eq!(live.get("remaining")?, Value::Float(app.get_remaining()));
        assert_eq!(live.get("playing")?, Value::Bool(app.get_playing()));
        if let Some(dir) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
            std::fs::write(
                std::path::PathBuf::from(dir).join(format!("dock-{name}.png")),
                &png,
            )?;
        }
        let image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [888, 540]);
        Ok(image.rgba.to_vec())
    };
    let flight = frame("flight", true, false, true)?;
    let quiet = frame("quiet", true, false, false)?;
    // At this point both exhaust streams are clear of the vehicle.
    // One collapsed stream at the center must not pass this check.
    let rows: Vec<usize> = (135..278)
        .filter(|y| {
            (308..348)
                .filter(|x| {
                    let i = (y * 888 + x) * 4;
                    i32::from(flight[i + 2]) > i32::from(quiet[i + 2]) + 54
                        && i32::from(flight[i + 1]) > i32::from(quiet[i + 1]) + 45
                })
                .count()
                >= 3
        })
        .collect();
    assert!(
        rows.len() >= 4 && rows.windows(2).any(|y| y[1] - y[0] > 20),
        "{rows:?}"
    );
    let mut app = weak.upgrade().ok_or("missing dock")?;
    app.set_time(1.);
    live.set("time", Value::Float(1.))?;
    frame("raw", false, false, true)?;
    assert!(!app.get_aligned());
    assert!((app.get_remaining() - 3.32f64.hypot(1.14)).abs() < 1e-5);
    for (name, pad_b, sign) in [("a", false, -1.), ("b", true, 1.)] {
        frame(name, true, pad_b, true)?;
        let p = app.get_location();
        assert!(app.get_aligned() && app.get_remaining() < 1e-5);
        assert!((p.x - 2.52).abs() < 1e-5 && (p.z - sign * 1.14).abs() < 1e-5);
        let d = app.get_heading();
        assert!((d.x - 22f64.to_radians().cos()).abs() < 1e-5);
        assert!((d.z - sign * 22f64.to_radians().sin()).abs() < 1e-5);
    }
    app.invoke_toggle();
    live.invoke("toggle", &[])?;
    assert!(app.get_playing() && app.get_time() == 0.);
    app.invoke_advance(0.64);
    live.invoke("advance", &[Value::Float(0.64)])?;
    // Only compare the scene. The button and slider show the playing state.
    let again = frame("replay", true, false, true)?;
    let viewport = 74 * 888 * 4..400 * 888 * 4;
    assert!(flight[viewport.clone()] == again[viewport]);
    app.invoke_advance(1.);
    live.invoke("advance", &[Value::Float(1.)])?;
    frame("settled", true, false, true)?;
    assert!(!app.get_playing() && app.get_time() == 1.);
    Ok(())
}

#[test]
fn impact_study_reconstructs_impacts_and_smoke_at_the_same_playhead() -> TestResult {
    const FILE: &str = "examples/puzzle3d/impact_study.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("impact_study.xr"), FILE, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, FILE, None)?;
    let live = program.create("ImpactStudy")?;
    let mut app = impact_study_ui::ImpactStudy::new();
    // Compare the deterministic particle clock independently of a stochastic
    // scene lighting history. Check the ray path on both backends below.
    app.set_traced(false);
    live.set("traced", false.into())?;
    app.set_auto_clock(false);
    live.set("auto-clock", false.into())?;
    let weak = app.as_weak();
    let mut native = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut a = Renderer::with_device(device.clone())?;
    let mut b = Renderer::with_device(device)?;
    let mut sample = |name: &str,
                      seconds: f64,
                      contact: bool,
                      smoke: bool,
                      trails: bool,
                      lighting: bool|
     -> TestResult<Vec<u8>> {
        let mut ui = weak.upgrade().ok_or("impact view")?;
        ui.set_time(seconds);
        ui.set_traced(name == "traced");
        live.set("traced", Value::Bool(name == "traced"))?;
        let bounces = if name == "settled" { 0 } else { 3 };
        let friction = if name == "sticky" { 1.0 } else { 0.18 };
        ui.set_bounces(bounces);
        ui.set_friction(friction);
        live.set("bounces", Value::Int(bounces))?;
        live.set("friction", Value::Float(friction))?;
        ui.set_contact(contact);
        ui.set_smoke(smoke);
        ui.set_trails(trails);
        ui.set_illuminated(lighting);
        live.set("time", Value::Float(seconds))?;
        for (k, x) in [
            ("contact", contact),
            ("smoke", smoke),
            ("trails", trails),
            ("illuminated", lighting),
        ] {
            live.set(k, Value::Bool(x))?;
        }
        let before = a.scene_draw_stats();
        let png = native.render(&mut a)?;
        assert!(png == interpreted.render(&mut b)?, "impact {name}");
        assert_eq!(live.take_error(), None);
        let after = a.scene_draw_stats();
        assert_eq!(
            after.particle_depth_captures - before.particle_depth_captures,
            1
        );
        assert_eq!(
            after.particle_trail_segments > before.particle_trail_segments,
            trails
        );
        if let Some(folder) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
            std::fs::write(
                std::path::PathBuf::from(folder).join(format!("impact-{name}.png")),
                png,
            )?;
        }
        let frame = xrack_assets::decode_png(png)?;
        assert_eq!(frame.size, [920, 548]);
        Ok(frame.rgba[4 * 920 * 60..4 * 920 * 474].to_vec())
    };
    let original = sample("study", 1.8, true, true, true, true)?;
    let clear = sample("clear", 1.8, true, false, true, true)?;
    let fall = sample("fall", 1.8, false, false, true, true)?;
    let settled = sample("settled", 1.8, true, false, true, true)?;
    let sticky = sample("sticky", 1.8, true, false, true, true)?;
    // The near edge of the workbench ends just above this strip. A full
    // ballistic step would miss the slab and show sparks below that edge.
    let sparks_below = |frame: &[u8]| {
        frame
            .as_chunks::<{ 920 * 4 }>()
            .0
            .iter()
            .skip(459 - 60)
            .flat_map(|row| row[330 * 4..585 * 4].as_chunks::<4>().0)
            .filter(|px| px[0] > 170 && px[1] > 70 && px[2] < 180)
            .count()
    };
    let blocked = sparks_below(&clear);
    let free = sparks_below(&fall);
    assert!(
        free > 30 && blocked * 8 < free,
        "sparks below platform: {blocked} with contact, {free} without"
    );
    let unlit = sample("unlit", 1.8, true, true, true, false)?;
    let dot = sample("sprites", 1.8, true, true, false, true)?;
    let next = sample("next", 2.1, true, true, true, true)?;
    let rewind = sample("rewind", 1.8, true, true, true, true)?;
    assert!(original == rewind, "replay depends on frame history");
    sample("traced", 1.8, true, true, true, true)?;
    let difference = |x: &[u8], y: &[u8]| {
        x.as_chunks::<4>()
            .0
            .iter()
            .zip(y.as_chunks::<4>().0)
            .filter(|(x, y)| (0..3).any(|k| x[k].abs_diff(y[k]) > 3))
            .count()
    };
    for (name, a, b) in [
        ("impact", &clear, &fall),
        ("contact limit", &clear, &settled),
        ("impact friction", &clear, &sticky),
        ("smoke", &original, &clear),
        ("lighting", &original, &unlit),
        ("trails", &original, &dot),
        ("motion", &original, &next),
    ] {
        let n = difference(a, b);
        eprintln!("{name} changed {n} pixels");
        assert!(n > 100, "{name}: {n}");
    }
    Ok(())
}
