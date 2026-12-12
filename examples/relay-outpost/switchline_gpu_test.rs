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

#[test]
fn the_siding_and_overpass_share_poses_with_the_dispatch_map() -> TestResult {
    let path = "examples/relay-outpost/switchline.xr";
    let prepared =
        xrack_compiler::prepare_preview(include_str!("switchline.xr"), path, Default::default())?;
    let live = Program::from_module(&prepared.module)?.create("Switchline")?;
    let mut app = Switchline::new();
    assert!(app.invoke_reset());
    assert_eq!(live.invoke("reset", &[])?, Some(true.into()));
    let game = app.as_weak().upgrade().ok_or("missing Switchline window")?;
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
    let mut now = Instant::now();
    for (view, renderer) in &mut views {
        view.set_simulation_paused(true);
        view.advance_at(renderer, now);
    }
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
        now += Duration::from_millis(34);
        for (view, renderer) in &mut views {
            view.step_simulation(view.next_game_step().ok_or("stopped clock")?);
            view.advance_at(renderer, now);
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
