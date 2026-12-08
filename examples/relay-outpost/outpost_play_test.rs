use std::time::{Duration, Instant};

use outpost_ui::RelayOutpost;
use xrack_interpreter::{Instance, Program};
use xrack_layout::Point;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};
use xrack_runtime::{KeyEvent, Value};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn check_parity(native: &RelayOutpost, interpreted: &Instance) -> TestResult {
    for (property, expected) in [
        ("position", Value::Point3D(native.get_position())),
        ("blocked", Value::Bool(native.get_blocked())),
        ("camera-length", Value::Float(native.get_camera_length())),
        ("recovering", Value::Bool(native.get_recovering())),
        ("eye", Value::Point3D(native.get_eye())),
        ("won", Value::Bool(native.get_won())),
    ] {
        assert_eq!(interpreted.get(property)?, expected, "{property}");
    }
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

#[test]
fn outpost_plays_with_matching_camera_frames_on_both_backends() -> TestResult {
    const PATH: &str = "examples/relay-outpost/outpost.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("outpost.xr"), PATH, Default::default())?;
    let interpreted = Program::from_module(&preview.module)?.create("RelayOutpost")?;
    let native = RelayOutpost::new();
    let weak = native.as_weak();
    let mut aot_scene = PreviewScene::new(Box::new(native));
    let mut interpreter_scene = PreviewScene::new(Box::new(interpreted.clone()));
    let mut native = weak.upgrade().ok_or("AOT window detached")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot_renderer = Renderer::with_device(device.clone())?;
    let mut interpreter_renderer = Renderer::with_device(device)?;
    let started = Instant::now();
    for tick in 0..4 {
        let at = started + Duration::from_millis(tick * 17);
        aot_scene.advance_at(&mut aot_renderer, at);
        interpreter_scene.advance_at(&mut interpreter_renderer, at);
    }
    check_parity(&native, &interpreted)?;
    assert!(native.get_blocked());
    let sheltered = aot_scene.draw_prepared(&mut aot_renderer)?.to_vec();
    assert_eq!(
        sheltered,
        interpreter_scene.draw_prepared(&mut interpreter_renderer)?
    );

    native.set_avoidance(false);
    interpreted.set("avoidance", false.into())?;
    aot_scene.advance_at(&mut aot_renderer, started + Duration::from_millis(68));
    interpreter_scene.advance_at(
        &mut interpreter_renderer,
        started + Duration::from_millis(68),
    );
    check_parity(&native, &interpreted)?;
    assert!(!native.get_blocked());
    let exposed = aot_scene.draw_prepared(&mut aot_renderer)?.to_vec();
    assert_eq!(
        exposed,
        interpreter_scene.draw_prepared(&mut interpreter_renderer)?
    );
    assert_ne!(exposed, sheltered);
    native.set_avoidance(true);
    interpreted.set("avoidance", true.into())?;

    let viewport = Point { x: 140.0, y: 165.0 };
    aot_scene.click(viewport);
    interpreter_scene.click(viewport);
    let focused_at = started + Duration::from_millis(85);
    aot_scene.advance_at(&mut aot_renderer, focused_at);
    interpreter_scene.advance_at(&mut interpreter_renderer, focused_at);
    let right = KeyEvent {
        key: "ArrowRight".into(),
        ..Default::default()
    };
    assert!(aot_scene.keyboard(&mut aot_renderer, &right, true));
    assert!(interpreter_scene.keyboard(&mut interpreter_renderer, &right, true));
    let mut cleared = false;
    let mut recovering = false;
    for tick in 6..150 {
        let at = started + Duration::from_millis(tick * 17);
        aot_scene.advance_at(&mut aot_renderer, at);
        interpreter_scene.advance_at(&mut interpreter_renderer, at);
        check_parity(&native, &interpreted)?;
        cleared |= !native.get_blocked() && native.get_position().x > 2.4;
        recovering |= !native.get_blocked() && native.get_recovering();
        if native.get_won() {
            break;
        }
    }
    assert!(cleared && recovering && native.get_won());
    assert_eq!(
        aot_scene.draw_prepared(&mut aot_renderer)?,
        interpreter_scene.draw_prepared(&mut interpreter_renderer)?
    );
    Ok(())
}
