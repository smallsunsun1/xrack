//! Play a complete round without teleporting or bypassing the collision solver.
use lantern_relay_ui::LanternRelay;
use xrack_interpreter::Program;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};
use xrack_runtime::{Component, EventResult, KeyEvent, Point2D, Value};
use xrack_testing::{ContactPhase, PointerDevice, PointerStep, Size, UiDriver};

type ResultBox<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[test]
fn three_beacons_jump_route_and_restart_match_the_interpreter() -> ResultBox {
    let classic = run_route(false)?;
    let night = run_route(true)?;
    assert_eq!(
        classic, night,
        "changing the visual effects changed gameplay"
    );
    Ok(())
}

fn run_route(moonlight: bool) -> ResultBox<Vec<(Point2D, i64, bool)>> {
    const FILE: &str = "examples/beacon-relay/lantern-relay.xr";
    let fixture = xrack_compiler::prepare_preview(
        include_str!("lantern-relay.xr"),
        FILE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&fixture.module, FILE, None)?;
    let live = program.create("LanternRelay")?;
    live.set("realtime", false.into())?;
    lantern_relay_ui::xrack_assets()?.verify()?;
    let mut ui = LanternRelay::new();
    ui.set_realtime(false);
    ui.set_moonlight(moonlight);
    live.set("moonlight", moonlight.into())?;
    let weak = ui.as_weak();
    let mut native = PreviewScene::new(Box::new(ui));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let mut ui = weak.upgrade().ok_or("detached player")?;
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut a = Renderer::with_device(gpu.clone())?;
    let mut b = Renderer::with_device(gpu)?;
    let mut draw = |name: &str| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let bytes = native.render(&mut a)?;
        assert!(
            bytes == interpreted.render(&mut b)?,
            "backend mismatch at {name}"
        );
        if let Some(dir) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
            let prefix = if moonlight { "moonlight" } else { "lantern" };
            std::fs::write(
                std::path::PathBuf::from(dir).join(format!("{prefix}-{name}.png")),
                bytes,
            )?;
        }
        Ok(bytes.to_vec())
    };
    let first = draw("start")?;
    ui.set_materials(false);
    live.set("materials", false.into())?;
    assert!(
        first != draw("flat")?,
        "normal and ORM toggles have no effect"
    );
    ui.set_materials(true);
    live.set("materials", true.into())?;
    let mut route = Vec::new();
    let mut cuts = 0;
    let mut peak = 0;
    let mut jumped = 0;
    let mut goals = 0;
    let mut pulse = None;
    for frame in 0..360 {
        let p = ui.get_position();
        let leap = jumped < 3 && p.x.0 >= [108., 332., 556.][jumped] && ui.get_grounded();
        let axis = if p.x.0 < 876. { 1. } else { 0. };
        if leap {
            jumped += 1;
        }
        ui.invoke_step(axis, leap);
        live.invoke("step", &[Value::Float(axis), leap.into()])?;
        assert!(ui.get_ready(), "bad appearance or pose at {frame}");
        for (key, expected) in [
            ("position", Value::Point2D(ui.get_position())),
            ("score", ui.get_score().into()),
            ("won", ui.get_won().into()),
            ("grounded", ui.get_grounded().into()),
            ("live-sparks", ui.get_live_sparks().into()),
            ("trail-count", ui.get_trail_count().into()),
            ("blending", ui.get_blending().into()),
            ("lantern", Value::Point2D(ui.get_lantern())),
        ] {
            assert_eq!(live.get(key)?, expected, "{key} at {frame}");
        }
        route.push((ui.get_position(), ui.get_score(), ui.get_grounded()));
        cuts += u64::from(ui.get_blending());
        peak = peak.max(ui.get_trail_count());
        if frame == 21 {
            draw("air")?;
        }
        if goals != ui.get_score() {
            goals += 1;
            assert_eq!(ui.get_score(), goals);
            assert!(ui.get_live_sparks() > 0);
            pulse = Some(frame + 8);
        }
        if pulse == Some(frame) {
            draw(&format!("burst-{goals}"))?;
        }
        if ui.get_won() {
            break;
        }
    }
    assert_eq!(cuts > 0, moonlight);
    assert_eq!(peak > 0, moonlight);
    assert!(peak <= 32);
    assert_eq!(goals, 3, "last position {:?}", ui.get_position());
    assert!(ui.get_won());
    draw("complete")?;
    let won_tick = ui.get_ticks();
    ui.invoke_step(-1., true);
    live.invoke("step", &[Value::Float(-1.), true.into()])?;
    assert_eq!(ui.get_ticks(), won_tick);
    for _ in 0..24 {
        ui.invoke_step(0., false);
        live.invoke("step", &[0_f64.into(), false.into()])?;
    }
    assert_eq!(ui.get_trail_count(), 0);
    assert_eq!(live.get("trail-count")?, 0_i64.into());
    ui.invoke_reset();
    live.invoke("reset", &[])?;
    assert_eq!(
        (
            ui.get_score(),
            ui.get_ticks(),
            ui.get_live_sparks(),
            ui.get_won()
        ),
        (0, 0, 0, false)
    );
    assert_eq!(live.take_error(), None);
    assert!(first == draw("reset")?);
    assert_eq!(ui.get_moonlight(), moonlight);
    assert!(!ui.get_blending());
    assert_eq!(ui.get_trail_count(), 0);
    Ok(route)
}

// Drive the public window just as a player would, including the first key
// before any mouse click and a tap while another finger holds a direction.
fn routed_round<C: Component>(
    app: C,
    read: impl Fn(&C) -> ResultBox<(Point2D, bool, i64)>,
    light: impl Fn(&C) -> ResultBox<bool>,
) -> ResultBox<Vec<(Point2D, bool, i64)>> {
    let mut driver = UiDriver::headless(app, Size::new(960., 576.));
    assert!(!driver.component().scene_dirty(), "mount never settled");
    assert_eq!(driver.focused(), Some("keys"));
    let mut trace = vec![read(driver.component())?];
    let key = |d: &mut UiDriver<C>, name: &str, pressed| {
        let event = KeyEvent {
            key: name.to_owned(),
            ..Default::default()
        };
        assert_eq!(
            d.dispatch_focus_key(&event, pressed),
            EventResult::Accept,
            "{name} pressed={pressed}"
        );
    };
    let touch = |d: &mut UiDriver<C>, contact, x, phase| {
        d.dispatch_pointer_event(PointerStep {
            device: PointerDevice::Touch,
            contact,
            phase,
            at: [x, 544.],
            button: Default::default(),
        })
    };
    let tick = |d: &mut UiDriver<C>| -> ResultBox<_> {
        assert!(d.advance_tick());
        read(d.component())
    };
    key(&mut driver, "d", true);
    let moved = tick(&mut driver)?;
    assert!(moved.0.x.0 > trace[0].0.x.0 && moved.2 == 1);
    trace.push(moved);
    key(&mut driver, "d", false);
    key(&mut driver, "Space", true);
    key(&mut driver, "Space", false);
    let jumped = tick(&mut driver)?;
    assert!(jumped.0.y.0 < moved.0.y.0);
    trace.push(jumped);
    key(&mut driver, "r", true);
    key(&mut driver, "r", false);
    assert_eq!(tick(&mut driver)?, trace[0]);
    touch(&mut driver, 1, 130., ContactPhase::Down)?;
    let walked = tick(&mut driver)?;
    assert_eq!(walked, moved);
    touch(&mut driver, 2, 210., ContactPhase::Down)?;
    touch(&mut driver, 2, 210., ContactPhase::Up)?;
    let raised = tick(&mut driver)?;
    assert!(
        raised.0.x.0 > walked.0.x.0 && raised.0.y.0 < walked.0.y.0,
        "{walked:?} {raised:?}"
    );
    trace.push(raised);
    touch(&mut driver, 1, 130., ContactPhase::Up)?;
    touch(&mut driver, 8, 802., ContactPhase::Down)?;
    touch(&mut driver, 8, 802., ContactPhase::Cancel)?;
    assert!(read(driver.component())?.1);
    touch(&mut driver, 3, 802., ContactPhase::Down)?;
    touch(&mut driver, 3, 802., ContactPhase::Up)?;
    let flat = tick(&mut driver)?;
    assert!(!flat.1 && flat.0.x == raised.0.x);
    trace.push(flat);
    touch(&mut driver, 4, 894., ContactPhase::Down)?;
    touch(&mut driver, 4, 894., ContactPhase::Up)?;
    assert_eq!(read(driver.component())?, (trace[0].0, false, 0));
    key(&mut driver, "ArrowRight", true);
    let resumed = tick(&mut driver)?;
    assert_eq!(resumed, (moved.0, false, 1));
    trace.push(resumed);
    key(&mut driver, "ArrowRight", false);

    // Repeat the same right-pad gesture after letterboxing, downscaling
    // and a 4K desktop resize. Input must resolve through the scene transform.
    for (width, height, x, y) in [
        (1280., 720., 202.5, 680.),
        (480., 420., 65., 338.),
        (3840., 2160., 607.5, 2040.),
    ] {
        driver.resize(Size::new(width, height));
        key(&mut driver, "r", true);
        key(&mut driver, "r", false);
        assert_eq!(tick(&mut driver)?, (trace[0].0, false, 0));
        let event = PointerStep {
            contact: 9,
            device: PointerDevice::Touch,
            phase: ContactPhase::Down,
            at: [x, y],
            button: Default::default(),
        };
        driver.dispatch_pointer_event(event)?;
        let after = tick(&mut driver)?;
        assert_eq!(after, resumed, "{width}x{height}");
        trace.push(after);
        driver.dispatch_pointer_event(PointerStep {
            phase: ContactPhase::Cancel,
            ..event
        })?;
        assert_eq!(tick(&mut driver)?.0.x, after.0.x);
    }
    driver.resize(Size::new(960., 576.));
    assert!(!light(driver.component())?);
    key(&mut driver, "n", true);
    tick(&mut driver)?;
    assert!(light(driver.component())?);
    tick(&mut driver)?;
    assert!(light(driver.component())?);
    key(&mut driver, "n", false);
    for phase in [
        ContactPhase::Down,
        ContactPhase::Cancel,
        ContactPhase::Down,
        ContactPhase::Up,
    ] {
        let up = phase == ContactPhase::Up;
        driver.dispatch_pointer_event(PointerStep {
            contact: 11,
            device: PointerDevice::Touch,
            phase,
            at: [555., 31.],
            button: Default::default(),
        })?;
        assert_eq!(light(driver.component())?, !up);
    }
    Ok(trace)
}

#[test]
fn routed_keyboard_and_two_contacts_work_on_first_launch() -> ResultBox {
    const FILE: &str = "examples/beacon-relay/lantern-relay.xr";
    let fixture = xrack_compiler::prepare_preview(
        include_str!("lantern-relay.xr"),
        FILE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&fixture.module, FILE, None)?;
    let live = program.create("LanternRelay")?;
    lantern_relay_ui::xrack_assets()?.verify()?;
    let aot = routed_round(
        LanternRelay::new(),
        |c| Ok((c.get_position(), c.get_materials(), c.get_ticks())),
        |c| Ok(c.get_moonlight()),
    )?;
    let dynamic = routed_round(
        live.clone(),
        |c| {
            let (Value::Point2D(position), Value::Bool(materials), Value::Int(ticks)) =
                (c.get("position")?, c.get("materials")?, c.get("ticks")?)
            else {
                return Err("bad public state".into());
            };
            Ok((position, materials, ticks))
        },
        |c| match c.get("moonlight")? {
            Value::Bool(on) => Ok(on),
            _ => Err("missing moonlight switch".into()),
        },
    )?;
    assert_eq!(aot, dynamic);
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn window_scaling_keeps_all_material_inputs_and_light_positions() -> ResultBox {
    lantern_relay_ui::xrack_assets()?.verify()?;
    let mut ui = LanternRelay::new();
    ui.set_realtime(false);
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    // An exhausted optional layer cache must not hide required textures.
    gpu.set_layer_budget(0);
    gpu.set_frame_cache_budget(Some(0));
    let mut host = UiDriver::headless(ui, Size::new(1024., 576.));
    let mut previous: Option<[[u8; 3]; 5]> = None;
    let mut native: Option<Vec<u8>> = None;
    for (width, height, dpi) in [
        (3840., 2160., 3.75),
        (3840., 2160., 1.),
        (1920., 1080., 1.5),
    ] {
        host.resize(Size::new(width / dpi, height / dpi));
        let zoom = host.component().get_stage_zoom();
        let scale = height / 576.;
        assert!((zoom * dpi as f64 - scale as f64).abs() < 1e-6);
        let offset = host.component().get_stage_origin();
        assert!((offset.x.0 * dpi as f64 - 32. * scale as f64).abs() < 1e-6);
        // The beacon borders and HUD are independent foreground draws.
        // Isolate the actual material pass so the complete 4K layer can
        // be compared without mixing in transformed UI antialiasing.
        let mut scene = host.component().render();
        let mut stage = scene.find("keys").ok_or("missing stage")?.clone();
        let mut hall = scene.find("hall").ok_or("missing hall")?.clone();
        hall.set_property("y", xrack_runtime::Length(64.).into());
        stage.children = vec![hall];
        scene.children = vec![stage];
        let image = gpu.snapshot(
            &scene,
            width as u32,
            height as u32,
            dpi,
            &Default::default(),
        )?;
        let sample = |x: f32, y: f32| {
            let col = ((32. + x) * scale) as usize;
            let row = ((64. + y) * scale) as usize;
            let i = 4 * (row * width as usize + col);
            [image.rgba[i], image.rgba[i + 1], image.rgba[i + 2]]
        };
        if previous.is_none() {
            let inputs = gpu.scene_draw_stats().lit_layer_texels * 4;
            assert!(inputs > 0);
            let usage = gpu.managed_gpu_usage().frames;
            assert!(usage.ui_bytes >= inputs && usage.over_budget() >= inputs);
        }
        let moon = sample(518., 92.);
        let arch = sample(410., 70.);
        assert!(
            moon[0] > 155 && moon[1] > 155 && arch[2] > 95,
            "{width} at {dpi}, {moon:?}, {arch:?}"
        );
        let samples = [
            moon,
            arch,
            sample(128., 346.),
            sample(268., 321.),
            sample(482., 255.),
        ];
        if let Some(expected) = previous {
            for (actual, original) in samples.into_iter().zip(expected) {
                for (a, b) in actual.into_iter().zip(original) {
                    assert!(
                        a.abs_diff(b) < 12,
                        "light position changed at {width} dpi {dpi}: {actual:?} vs {original:?}"
                    );
                }
            }
        }
        previous = Some(samples);
        if width == 3840. {
            if let Some(reference) = &native {
                for y in 240..1920 {
                    let range = 4 * (y * 3840 + 120)..4 * (y * 3840 + 3720);
                    let peak = image.rgba[range.clone()]
                        .iter()
                        .zip(&reference[range])
                        .map(|(&a, &b)| a.abs_diff(b))
                        .max()
                        .unwrap_or_default();
                    assert!(
                        peak <= 1,
                        "UHD material samples diverged by {peak} levels on row {y}"
                    );
                }
            } else {
                native = Some(image.rgba);
            }
        }
    }
    assert!(gpu.scene_draw_stats().item_texture_allocations >= 5);
    let active = gpu.frame_cache_usage().ui_bytes;
    gpu.snapshot(
        &xrack_runtime::Node::new("Window", None),
        16,
        16,
        1.,
        &Default::default(),
    )?;
    assert!(
        gpu.frame_cache_usage().ui_bytes < active,
        "unused light buffers were still charged"
    );
    Ok(())
}

#[test]
fn moving_shadow_region_tracks_the_same_occluders_as_a_full_canvas() -> ResultBox {
    lantern_relay_ui::xrack_assets()?.verify()?;
    let mut local = LanternRelay::new();
    let mut full = LanternRelay::new();
    local.set_realtime(false);
    full.set_realtime(false);
    full.set_local_shadows(false);
    local.set_grid_shadows(false);
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut region = Renderer::with_device(device.clone())?;
    let mut whole = Renderer::with_device(device)?;
    let mut frames = 0;
    for tick in 1..=300 {
        local.invoke_demo_step();
        full.invoke_demo_step();
        assert_eq!(local.get_position(), full.get_position());
        let a = region.snapshot(&local.render(), 960, 576, 1., &Default::default())?;
        let b = whole.snapshot(&full.render(), 960, 576, 1., &Default::default())?;
        // Integer-aligned translations preserve the shadow silhouette.
        // Sample interpolation can differ by one 8-bit level at an edge.
        if a.rgba != b.rgba {
            let peak = a
                .rgba
                .iter()
                .zip(&b.rgba)
                .map(|(&x, &y)| x.abs_diff(y))
                .max()
                .unwrap_or_default();
            assert!(peak <= 1, "frame {tick} shifted a shadow by {peak} levels");
        }
        frames += 1;
        if local.get_won() {
            break;
        }
    }
    assert!(local.get_won() && full.get_won());
    let regional = region.scene_draw_stats().lit_layer_texels;
    let original = whole.scene_draw_stats().lit_layer_texels;
    assert_eq!(frames, 221);
    assert!(
        regional > 0 && regional * 2 < original,
        "{regional} vs {original} texels"
    );
    Ok(())
}

#[test]
fn shared_grid_keeps_the_route_lit_without_repainting_moving_shadow_maps() -> ResultBox {
    lantern_relay_ui::xrack_assets()?.verify()?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut grid = Renderer::with_device(device.clone())?;
    let mut local = Renderer::with_device(device)?;
    let mut game = LanternRelay::new();
    let mut reference = LanternRelay::new();
    game.set_realtime(false);
    reference.set_realtime(false);
    reference.set_grid_shadows(false);
    for night in [false, true] {
        game.set_moonlight(night);
        reference.set_moonlight(night);
        game.invoke_reset();
        reference.invoke_reset();
        let mut first = None;
        let mut worst = (0, 0, 0);
        let mut sum = 0_u64;
        for tick in 1..=221 {
            game.invoke_demo_step();
            reference.invoke_demo_step();
            assert_eq!(game.get_position(), reference.get_position());
            let a = grid.snapshot(&game.render(), 960, 576, 1., &Default::default())?;
            let b = local.snapshot(&reference.render(), 960, 576, 1., &Default::default())?;
            let writes = grid.scene_draw_stats().lit_layer_texels;
            assert_eq!(
                writes,
                *first.get_or_insert(writes),
                "grid redrawn at {tick}"
            );
            let mut changed = 0;
            let mut delta = 0_u64;
            for (u, v) in a.rgba.chunks_exact(4).zip(b.rgba.chunks_exact(4)) {
                assert_eq!(u[3], v[3]);
                let diff = [0, 1, 2].map(|c| u[c].abs_diff(v[c]));
                if diff.iter().any(|&d| d > 4) {
                    changed += 1;
                }
                delta += diff.into_iter().map(u64::from).sum::<u64>();
            }
            sum += delta;
            worst = worst.max((changed, tick, delta));
        }
        assert!(game.get_won() && reference.get_won());
        let mae = sum as f64 / (960. * 576. * 221. * 3.);
        eprintln!(
            "grid night={night}, worst over four levels {worst:?}, mean channel difference {mae:.6}"
        );
        assert!(mae < 0.04 && worst.0 < 1200);
    }
    assert!(
        grid.scene_draw_stats().lit_layer_texels * 8 < local.scene_draw_stats().lit_layer_texels
    );
    Ok(())
}

#[test]
fn moving_polygon_keeps_the_static_occupancy_texture_and_lamp_pose() -> ResultBox {
    const FILE: &str = "examples/beacon-relay/lantern-relay.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("lantern-relay.xr"),
        FILE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, FILE, None)?;
    let live = program.create("LanternRelay")?;
    live.set("realtime", false.into())?;
    lantern_relay_ui::xrack_assets()?.verify()?;
    let mut game = LanternRelay::new();
    game.set_realtime(false);
    game.invoke_reset();
    live.invoke("reset", &[])?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut a = Renderer::with_device(device.clone())?;
    let mut b = Renderer::with_device(device)?;
    let mut run = |opening: f64| -> ResultBox<(Vec<u8>, u64)> {
        game.set_gate_opening(opening);
        live.set("gate-opening", Value::Float(opening))?;
        assert!(game.get_ready() && live.get("ready")? == Value::Bool(true));
        let left = a.snapshot(&game.render(), 960, 576, 1., &Default::default())?;
        let right = b.snapshot(&live.render(), 960, 576, 1., &Default::default())?;
        assert!(left.rgba == right.rgba, "live polygon at {opening}");
        assert_eq!(live.take_error(), None);
        Ok((left.rgba, a.scene_draw_stats().lit_layer_texels))
    };
    let (original, writes) = run(1.)?;
    let (closed, after_close) = run(0.)?;
    let (part, after_motion) = run(0.5)?;
    let (restored, after_open) = run(1.)?;
    assert_eq!([after_close, after_motion, after_open], [writes; 3]);
    assert!(original == restored);
    let changed = |a: &[u8], b: &[u8]| {
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .filter(|(x, y)| x[0].abs_diff(y[0]) > 5)
            .count()
    };
    assert!(changed(&original, &closed) > 256);
    assert!(changed(&part, &closed) > 32 && changed(&part, &original) > 32);
    Ok(())
}

#[test]
fn shadow_windows_cover_only_the_requested_rectangle_of_a_large_map() -> ResultBox {
    const FILE: &str = "examples/beacon-relay/lantern-relay.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("lantern-relay.xr"),
        FILE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, FILE, None)?;
    let live = program.create("ShadowWindowProbe")?;
    let mut native = lantern_relay_ui::ShadowWindowProbe::new();
    let mut cells = vec![0; 320 * 256];
    cells[320 * 138 + 190] = 1;
    native.set_cells(cells.clone());
    live.set("cells", Value::IntList(cells))?;
    for (index, value, expected) in [(3, 1, 5), (319, 1, 5), (3, 0, 4), (318, 1, 4)] {
        native.invoke_edit(index, value);
        live.invoke("edit", &[index.into(), value.into()])?;
        assert_eq!(native.get_spans(), expected);
        assert_eq!(live.get("spans")?, Value::Int(expected));
    }
    for (x, y, w, h, spans) in [
        (0, 0, 7, 4, 4),
        (187, 137, 7, 4, 5),
        (318, 253, 2, 3, 3),
        (320, 0, 0, 0, 0),
        (-1, 2, 0, 0, 0),
    ] {
        native.set_first_x(x);
        native.set_first_y(y);
        live.set("first-x", x.into())?;
        live.set("first-y", y.into())?;
        assert_eq!(
            (
                native.get_visible_columns(),
                native.get_visible_rows(),
                native.get_spans()
            ),
            (w, h, spans)
        );
        assert_eq!(live.get("corner")?, Value::Point2D(native.get_corner()));
        if w > 0 {
            assert_eq!(
                [native.get_corner().x.0, native.get_corner().y.0],
                [x as f64 * 8., y as f64 * 16.]
            );
        }
        for (key, value) in [
            ("visible-columns", w),
            ("visible-rows", h),
            ("spans", spans),
        ] {
            assert_eq!(live.get(key)?, Value::Int(value));
        }
        assert_eq!(live.take_error(), None);
    }
    Ok(())
}
