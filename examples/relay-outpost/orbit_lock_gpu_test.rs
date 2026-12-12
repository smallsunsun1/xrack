use orbit_lock_ui::OrbitLock;
use std::time::{Duration, Instant};
use xrack_interpreter::{Instance, Program};
use xrack_layout::Point;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn compare(native: &OrbitLock, live: &Instance) -> TestResult {
    for (name, value) in [
        ("phase", native.get_phase().into()),
        ("angle", native.get_angle().into()),
        ("age", native.get_age().into()),
        ("remaining", native.get_remaining().into()),
        ("locks", native.get_locks().into()),
        ("misses", native.get_misses().into()),
        ("ticket", native.get_ticket().into()),
        ("play-tick", native.get_play_tick().into()),
        ("playing", native.get_playing().into()),
    ] {
        assert_eq!(live.get(name)?, value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn paused_clock_drives_identical_dial_and_hud_through_all_three_locks() -> TestResult {
    let module = xrack_compiler::prepare_preview(
        include_str!("orbit-lock.xr"),
        "examples/relay-outpost/orbit-lock.xr",
        Default::default(),
    )?;
    let live = Program::from_module(&module.module)?.create("OrbitLock")?;
    let app = OrbitLock::new();
    let mut native = app.as_weak().upgrade().ok_or("missing AOT window")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut views = [
        (
            PreviewScene::new(Box::new(app)),
            Renderer::with_device(device.clone())?,
        ),
        (
            PreviewScene::new(Box::new(live.clone())),
            Renderer::with_device(device)?,
        ),
    ];
    let start = Instant::now();
    let button = Point { x: 650.0, y: 350.0 };
    for (view, renderer) in &mut views {
        view.set_simulation_paused(true);
        view.advance_at(renderer, start);
        view.click(button);
        view.advance_at(renderer, start);
    }
    let mut saved = Vec::new();
    let mut saved_frame = Vec::new();
    let mut previous = Vec::new();
    for tick in 1..=88 {
        let now = start + Duration::from_millis(tick * 50);
        for (view, renderer) in &mut views {
            let delta = view.next_game_step().ok_or("missing game clock")?;
            assert_eq!(delta, Duration::from_millis(50));
            view.step_simulation(delta);
            view.advance_at(renderer, now);
        }
        compare(&native, &live)?;
        assert_eq!(native.get_remaining(), 180 - tick as i64);
        if tick == 58 {
            saved = native.invoke_export_save();
            assert_eq!(
                live.invoke("export-save", &[])?,
                Some(xrack_interpreter::HostValue::StringList(saved.clone()))
            );
            let [(view, device), _] = &mut views;
            saved_frame = view.draw_prepared(device)?.to_vec();
        }
        if matches!(tick, 24 | 56 | 88) {
            assert!(native.get_aligned());
            assert_eq!(native.get_angle(), if tick == 56 { 60.0 } else { -60.0 });
            for (view, renderer) in &mut views {
                // Use both input targets, with the same button focused at save and restore.
                // Keyboard focus belongs to the current window, outside game state.
                view.click(if tick == 24 {
                    Point { x: 210.0, y: 181.0 }
                } else {
                    button
                });
                view.advance_at(renderer, now);
            }
            compare(&native, &live)?;
        }
        if matches!(tick, 1 | 23 | 24 | 55 | 56 | 87 | 88) {
            let [(aot, aot_device), (interpreter, live_device)] = &mut views;
            let image = aot.draw_prepared(aot_device)?;
            assert!(
                image == interpreter.draw_prepared(live_device)?,
                "frame mismatch at {tick}"
            );
            assert!(image != previous, "frame did not change at {tick}");
            previous = image.to_vec();
        }
    }
    assert_eq!(native.get_phase(), "open");
    assert_eq!(native.get_locks(), 3);
    assert!(!native.get_playing());
    let previous_ticket = native.get_ticket();
    assert!(native.invoke_import_save(saved.clone()));
    assert_eq!(
        live.invoke(
            "import-save",
            &[xrack_interpreter::HostValue::StringList(saved)]
        )?,
        Some(true.into())
    );
    for (view, renderer) in &mut views {
        view.advance_at(renderer, start + Duration::from_secs(6));
        assert_eq!(view.game_clocks().next().unwrap().0, 58);
        assert!(
            view.draw_prepared(renderer)? == saved_frame,
            "restored dial or score changed"
        );
        view.step_simulation(view.next_game_step().unwrap());
        view.advance_at(renderer, start + Duration::from_secs(7));
    }
    compare(&native, &live)?;
    assert_eq!(native.get_play_tick(), 59);
    assert!(native.get_ticket() > previous_ticket);
    assert_eq!(native.get_locks(), 2);
    assert_eq!(native.get_age(), 3);
    assert_eq!(native.get_remaining(), 121);
    Ok(())
}
