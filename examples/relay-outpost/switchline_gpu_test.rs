use std::time::{Duration, Instant};
use switchline_ui::Switchline;
use xrack_interpreter::{Instance, Program};
use xrack_layout::Point;
use xrack_renderer_wgpu::{
    RenderDevice, Renderer,
    preview::{PointerContact, PreviewScene},
};
use xrack_runtime::{PointerButton, PointerEvent, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
type View = (PreviewScene, Renderer);

fn frame(views: &mut [View; 2], game: &Switchline, live: &Instance) -> TestResult<Vec<u8>> {
    let [(aot, ra), (dynamic, rb)] = views;
    let pixels = aot.draw_prepared(ra)?.to_vec();
    let rendered = dynamic.draw_prepared(rb)?;
    assert!(
        pixels == rendered,
        "pixel mismatch at step {}",
        game.get_frames()
    );
    assert_eq!(live.get("blue")?, Value::Point3D(game.get_blue()));
    assert_eq!(live.get("gold")?, Value::Point3D(game.get_gold()));
    assert_eq!(live.get("revision")?, game.get_revision().into());
    assert_eq!(live.get("coral")?, Value::Point3D(game.get_coral()));
    assert_eq!(live.get("reserved")?, game.get_reserved().into());
    assert_eq!(live.get("slot")?, game.get_slot().into());
    assert_eq!(live.take_error(), None);
    Ok(pixels)
}

fn tap(views: &mut [View; 2], now: Instant, x: f32, y: f32, touch: bool) {
    for (view, renderer) in views {
        let point = Point { x, y };
        let contact = PointerContact {
            id: 1,
            primary: true,
            event: PointerEvent {
                button: PointerButton::Primary,
                is_touch: touch,
                ..Default::default()
            },
        };
        view.press_contact(contact, point, false);
        view.finish_contact(contact, point, true, false);
        view.advance_at(renderer, now);
    }
}

fn program() -> TestResult<Program> {
    let path = "examples/relay-outpost/switchline.xr";
    let prepared =
        xrack_compiler::prepare_preview(include_str!("switchline.xr"), path, Default::default())?;
    Ok(Program::from_module(&prepared.module)?)
}

fn mount(
    app: Switchline,
    live: &Instance,
    device: RenderDevice,
    now: Instant,
) -> TestResult<(Switchline, [View; 2])> {
    let game = app.as_weak().upgrade().ok_or("missing Switchline window")?;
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
    for (view, renderer) in &mut views {
        view.set_simulation_paused(true);
        view.advance_at(renderer, now);
    }
    Ok((game, views))
}

fn tick(views: &mut [View; 2], now: &mut Instant) -> TestResult {
    *now += Duration::from_millis(34);
    for (view, renderer) in views {
        view.step_simulation(view.next_game_step().ok_or("stopped clock")?);
        view.advance_at(renderer, *now);
    }
    Ok(())
}

#[test]
fn the_siding_and_overpass_share_poses_with_the_dispatch_map() -> TestResult {
    let live = program()?.create("Switchline")?;
    let mut app = Switchline::new();
    assert!(app.invoke_reset());
    assert_eq!(live.invoke("reset", &[])?, Some(true.into()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut now = Instant::now();
    let (mut game, mut views) = mount(app, &live, device, now)?;
    let initial = frame(&mut views, &game, &live)?;
    tap(&mut views, now, 824., 149., true);
    assert!(game.get_blocked());
    let closed = frame(&mut views, &game, &live)?;
    assert!(initial != closed);
    tap(&mut views, now, 351., 225., false);
    assert!(game.get_passable());
    tap(&mut views, now, 737., 175., true);
    assert!(game.get_raised());
    let mut previous = frame(&mut views, &game, &live)?;
    assert!(previous != initial);
    tap(&mut views, now, 96., 509., false);
    assert!(game.get_running());
    for i in 1..=120 {
        tick(&mut views, &mut now)?;
        if matches!(i, 8 | 53 | 60 | 120) {
            let before = frame(&mut views, &game, &live)?;
            let saved = game.invoke_export_save();
            assert_eq!(
                live.invoke("export-save", &[])?,
                Some(Value::StringList(saved.clone()))
            );
            let commits = game.get_commits();
            assert!(game.invoke_import_save(saved.clone()));
            assert_eq!(
                live.invoke("import-save", &[Value::StringList(saved)])?,
                Some(true.into())
            );
            for (view, renderer) in &mut views {
                view.advance_at(renderer, now);
            }
            assert_eq!(game.get_commits(), commits);
            assert_eq!(game.get_frames(), i);
            assert!(
                before == frame(&mut views, &game, &live)?,
                "changed pixels when loading frame {i}"
            );
        }
        if i == 60 {
            assert!(game.get_reserved());
            tap(&mut views, now, 351., 225., false);
            assert!(!game.get_closed());
        }
        if [8, 15, 44, 60, 71, 90, 120].contains(&i) {
            let current = frame(&mut views, &game, &live)?;
            assert!(current != previous, "unchanged frame {i}");
            previous = current;
        }
    }
    assert!(game.get_arrived());
    assert_eq!(game.get_slot(), 8);
    assert_eq!(live.get("arrived")?, true.into());
    Ok(())
}

// Cross-load the two exports into new windows with cold renderers. The pending
// reversal is accepted at tick 53 and applied just after the slot at tick 60.
#[test]
fn a_fresh_checkpoint_replays_the_same_dispatch_pixels() -> TestResult {
    let program = program()?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut now = Instant::now();
    let live = program.create("Switchline")?;
    let mut app = Switchline::new();
    assert!(app.invoke_reset());
    assert_eq!(live.invoke("reset", &[])?, Some(true.into()));
    app.invoke_play();
    live.invoke("play", &[])?;
    let (mut game, mut views) = mount(app, &live, device.clone(), now)?;
    for _ in 0..53 {
        tick(&mut views, &mut now)?;
    }
    assert!(game.get_reserved());
    let outbound = frame(&mut views, &game, &live)?;
    assert!(game.invoke_reverse());
    assert_eq!(live.invoke("reverse", &[])?, Some(true.into()));
    for (view, renderer) in &mut views {
        view.advance_at(renderer, now);
    }
    let from_app = game.invoke_export_save();
    let Some(Value::StringList(from_live)) = live.invoke("export-save", &[])? else {
        return Err("missing live save".into());
    };
    assert!(from_app == from_live);
    let mut fresh = Switchline::new();
    let restored = program.create("Switchline")?;
    assert!(fresh.invoke_import_save(from_live));
    assert_eq!(
        restored.invoke("import-save", &[Value::StringList(from_app)])?,
        Some(true.into())
    );
    let (cold, mut replay) = mount(fresh, &restored, device, now)?;
    let mut replay_time = now;
    for i in 53..=120 {
        if i != 53 {
            tick(&mut views, &mut now)?;
            tick(&mut replay, &mut replay_time)?;
        }
        assert_eq!(game.get_frames(), i);
        assert_eq!(cold.get_frames(), i);
        assert_eq!(cold.get_pending(), i <= 60);
        if matches!(i, 53 | 60 | 61 | 120) {
            let pixels = frame(&mut views, &game, &live)?;
            if i == 53 {
                assert!(pixels != outbound, "the queued order should be visible");
            }
            assert!(
                pixels == frame(&mut replay, &cold, &restored)?,
                "cold checkpoint changed pixels at tick {i}"
            );
        }
    }
    assert!(cold.get_returning() && cold.get_arrived());
    Ok(())
}
