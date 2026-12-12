use std::time::{Duration, Instant};
use stride_run_ui::StrideRun;
use xrack_interpreter::{Instance, Program};
use xrack_layout::Point;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
type View = (PreviewScene, Renderer);

fn frame(views: &mut [View; 2], native: &StrideRun, live: &Instance) -> TestResult<Vec<u8>> {
    let [(aot, ra), (dynamic, rb)] = views;
    let pixels = aot.draw_prepared(ra)?.to_vec();
    assert!(
        pixels == dynamic.draw_prepared(rb)?,
        "frame mismatch at step {}",
        native.get_steps()
    );
    let body = native.get_character_center();
    let node = native.get_visual_root();
    // If the sampled root translation leaked through the override, the
    // character mesh would pull away from its physics body during each lap.
    assert!(node.valid());
    assert!(
        (node.origin.x - body.x).abs() < 1e-5 && (node.origin.z - body.z).abs() < 1e-5,
        "{node:?} {body:?}"
    );
    assert_eq!(live.get("visual-root")?, Value::MeshNode3D(node));
    assert_eq!(live.get("frame-index")?, native.get_frame_index().into());
    assert_eq!(
        live.get("map-position")?,
        Value::Point2D(native.get_map_position())
    );
    assert_eq!(live.take_error(), None);
    Ok(pixels)
}

#[test]
fn clicking_either_view_drives_a_single_collider_and_in_place_pose() -> TestResult {
    let path = "examples/relay-outpost/stride-run.xr";
    let prepared =
        xrack_compiler::prepare_preview(include_str!("stride-run.xr"), path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&prepared.module, path, None)?;
    let live = program.create("StrideRun")?;
    let app = StrideRun::new();
    let native = app.as_weak().upgrade().ok_or("missing native view")?;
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
        view.step_simulation(view.next_game_step().ok_or("initial step")?);
        view.advance_at(renderer, now);
    }
    let mut last = frame(&mut views, &native, &live)?;
    for (x, y, score, legs) in [
        (859., 237., 0, 3),
        (143., 205., 1, 2),
        (859., 157., 2, 1),
        (859., 237., 3, 1),
    ] {
        for (view, renderer) in &mut views {
            let point = Point { x, y };
            let contact = xrack_renderer_wgpu::preview::PointerContact {
                id: 1,
                primary: true,
                event: xrack_runtime::PointerEvent {
                    button: xrack_runtime::PointerButton::Primary,
                    is_touch: x > 600.0,
                    ..Default::default()
                },
            };
            view.press_contact(contact, point, false);
            view.finish_contact(contact, point, true, false);
            view.advance_at(renderer, now);
        }
        assert!(native.get_navigating(), "no target at {x}, {y}");
        assert_eq!(native.get_waypoints(), legs);
        let mut remaining = legs;
        for i in 0..320 {
            now += Duration::from_millis(34);
            for (view, renderer) in &mut views {
                view.step_simulation(view.next_game_step().ok_or("missing game clock")?);
                view.advance_at(renderer, now);
            }
            let arrived = !native.get_navigating();
            if i == 17 || remaining != native.get_waypoints() {
                remaining = native.get_waypoints();
                assert_eq!(live.get("waypoints")?, remaining.into());
                let image = frame(&mut views, &native, &live)?;
                assert!(image != last);
                last = image;
            }
            if arrived {
                break;
            }
        }
        assert!(!native.get_navigating());
        assert_eq!(native.get_score(), score);
        assert!(!native.get_blocked());
    }
    assert!(native.get_won());
    assert_eq!(live.get("won")?, true.into());
    Ok(())
}
