use lane_shift_ui::LaneShift;
use std::time::{Duration, Instant};
use xrack_interpreter::{Instance, Program};
use xrack_layout::Point;
use xrack_renderer_wgpu::{
    RenderDevice, Renderer,
    preview::{PointerContact, PreviewScene},
};
use xrack_runtime::{PointerButton, PointerEvent, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
type View = (PreviewScene, Renderer);

fn frame(views: &mut [View; 2], game: &LaneShift, live: &Instance) -> TestResult<Vec<u8>> {
    let [(aot, ra), (dynamic, rb)] = views;
    let pixels = aot.draw_prepared(ra)?.to_vec();
    let rendered = dynamic.draw_prepared(rb)?;
    assert!(
        pixels == rendered,
        "pixel mismatch at step {}",
        game.get_steps()
    );
    assert_eq!(
        live.get("blue-position")?,
        Value::Point3D(game.get_blue_position())
    );
    assert_eq!(
        live.get("gold-position")?,
        Value::Point3D(game.get_gold_position())
    );
    assert_eq!(live.get("revision")?, game.get_revision().into());
    assert_eq!(live.get("waiting")?, game.get_waiting().into());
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
fn deck_and_radar_drive_the_same_two_gates_and_render_matching_frames() -> TestResult {
    let path = "examples/relay-outpost/lane-shift.xr";
    let prepared =
        xrack_compiler::prepare_preview(include_str!("lane-shift.xr"), path, Default::default())?;
    let live = Program::from_module(&prepared.module)?.create("LaneShift")?;
    let mut app = LaneShift::new();
    assert!(app.invoke_launch());
    assert_eq!(live.invoke("launch", &[])?, Some(true.into()));
    let game = app.as_weak().upgrade().ok_or("missing Lane Shift window")?;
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
    let mut previous = frame(&mut views, &game, &live)?;
    for i in 1..=200 {
        if i == 18 {
            tap(&mut views, now, 326., 322., false);
            assert!(game.get_express_closed());
        }
        if i == 31 || i == 41 {
            tap(&mut views, now, 816., 154., true);
            assert_eq!(game.get_bypass_closed(), i == 31);
        }
        now += Duration::from_millis(34);
        for (view, renderer) in &mut views {
            view.step_simulation(view.next_game_step().ok_or("missing navigation clock")?);
            view.advance_at(renderer, now);
        }
        if [12, 18, 30, 31, 41, 65, 82, 95, 126].contains(&i) || game.get_complete() {
            let pixels = frame(&mut views, &game, &live)?;
            assert!(previous != pixels, "no visible change at {i}");
            previous = pixels;
        }
        if game.get_complete() {
            break;
        }
    }
    assert!(game.get_complete() && game.get_diversions() > 0);
    assert_eq!(game.get_revision(), 4);
    assert_eq!(live.get("complete")?, true.into());
    Ok(())
}
