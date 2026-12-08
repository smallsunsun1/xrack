use character_controller_ui::CharacterControllerDemo;
use physics_character_ui::PhysicsCharacterDemo;
use std::time::{Duration, Instant};
use xrack_interpreter::{Instance, Program};
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(source: &str, path: &str, component: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(source, path, Default::default())?;
    Ok(Program::from_module(&preview.module)?.create(component)?)
}

#[test]
fn the_shuttle_jump_uses_the_same_departure_velocity_in_aot_and_preview() -> TestResult {
    let live = interpret(
        include_str!("physics_character.xr"),
        "examples/puzzle3d/physics_character.xr",
        "PhysicsCharacterDemo",
    )?;
    let mut native = PhysicsCharacterDemo::new();
    for enabled in [false, true] {
        native.invoke_set_platform_inertia(enabled);
        live.invoke("set-platform-inertia", &[enabled.into()])?;
        native.invoke_start_platform_jump();
        live.invoke("start-platform-jump", &[])?;
        native.set_running(false);
        live.set("running", false.into())?;
        for _ in 0..20 {
            native.invoke_advance();
            live.invoke("advance", &[])?;
            assert_eq!(live.get("position")?, native.get_position().into());
            assert_eq!(live.get("support")?, native.get_support().into());
        }
        assert_eq!(native.get_support(), native.get_platform());
        let before = native.get_position();
        native.invoke_advance();
        live.invoke("advance", &[])?;
        let launch = native.get_position();
        assert!(!native.get_grounded());
        assert_eq!(live.get("position")?, launch.into());
        assert_eq!(live.get("grounded")?, false.into());
        let expected_x = if enabled { 0.025 } else { 0.0 };
        let expected_y = (3.2 - 9.81 * 0.016) * 0.016 + if enabled { 0.012 } else { 0.0 };
        assert!((launch.x - before.x - expected_x).abs() < 0.002);
        assert!((launch.y - before.y - expected_y).abs() < 0.002);
        assert_eq!(live.take_error(), None);
    }
    Ok(())
}

#[test]
fn the_declared_controller_applies_the_binding_without_replacing_the_rider() -> TestResult {
    let live = interpret(
        include_str!("character_controller.xr"),
        "examples/puzzle3d/character_controller.xr",
        "CharacterControllerDemo",
    )?;
    let native = CharacterControllerDemo::new();
    let native_world = native.get_world();
    let Value::PhysicsWorld3D(live_world) = live.get("world")? else {
        return Err("missing interpreted physics world".into());
    };
    let weak = native.as_weak();
    let mut native_scene = PreviewScene::new(Box::new(native));
    let mut live_scene = PreviewScene::new(Box::new(live.clone()));
    let mut native = weak.upgrade().ok_or("missing native controller")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut native_gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut render = || -> TestResult {
        assert_eq!(
            native_scene.render_animated(&mut native_gpu)?,
            live_scene.render_animated(&mut live_gpu)?,
        );
        Ok(())
    };
    let worlds = [&native_world, &live_world];
    let deadline = Instant::now() + Duration::from_secs(5);
    let riders = loop {
        render()?;
        let riders = worlds.map(|world| world.body_by_id("rider"));
        if riders.iter().all(|&rider| rider > 0) {
            break riders;
        }
        assert!(Instant::now() < deadline, "riders did not mount");
    };
    for (world, rider) in worlds.into_iter().zip(riders) {
        assert_eq!(world.advance(0.4, 40), 40);
        assert_eq!(world.character_support(rider), world.body_by_id("platform"));
    }
    native.set_platform_inertia(true);
    live.set("platform-inertia", true.into())?;
    native.set_platform_x(0.02);
    live.set("platform-x", 0.02.into())?;
    render()?;

    for (world, rider) in worlds.into_iter().zip(riders) {
        assert_eq!(world.body_by_id("rider"), rider);
        assert!(world.step());
        let before = world.position(rider);
        assert!(world.jump_character(rider, 3.2));
        assert!(world.step());
        let launch = world.position(rider);
        assert!((launch.x - before.x - 0.02).abs() < 0.001, "{launch:?}");
        assert!(launch.y > before.y);
        assert!(!world.character_grounded(rider));
    }
    assert_eq!(
        native_world.position(riders[0]),
        live_world.position(riders[1])
    );
    render()?;
    assert_eq!(live.take_error(), None);
    Ok(())
}
