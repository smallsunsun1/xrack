use std::time::{Duration, Instant};
use wall_chamber_ui::{AuthoredWallProbe, WallChamber};
use xrack_interpreter::{Instance, Program};
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(component: &str) -> TestResult<Instance> {
    let compiled = xrack_compiler::prepare_preview(
        include_str!("wall-chamber.xr"),
        "examples/puzzle3d/wall-chamber.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&compiled.module)?.create(component)?)
}

#[test]
fn practice_reaches_the_beacon_with_wall_jumps_in_both_backends() -> TestResult {
    let live = interpret("WallChamber")?;
    let mut native = WallChamber::new();
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    native.invoke_start_practice();
    live.invoke("start-practice", &[])?;
    for _ in 0..300 {
        native.invoke_advance();
        live.invoke("advance", &[])?;
        assert_eq!(live.get("position")?, native.get_position().into());
        assert_eq!(live.get("wall-normal")?, native.get_wall_normal().into());
        assert_eq!(live.get("wall-jumps")?, native.get_wall_jumps().into());
        if native.get_won() {
            break;
        }
    }
    assert!(native.get_won(), "{:?}", native.get_position());
    assert!(native.get_wall_jumps() >= 3);
    assert_eq!(live.get("won")?, true.into());
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn authored_capsules_mount_with_wall_motion_in_both_backends() -> TestResult {
    let live = interpret("AuthoredWallProbe")?;
    let native = AuthoredWallProbe::new();
    let native_world = native.get_world();
    let Value::PhysicsWorld3D(live_world) = live.get("world")? else {
        return Err("missing interpreted physics world".into());
    };
    let worlds = [&native_world, &live_world];
    let mut native_scene = PreviewScene::new(Box::new(native));
    let mut live_scene = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut native_gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let riders = loop {
        assert_eq!(
            native_scene.render_animated(&mut native_gpu)?,
            live_scene.render_animated(&mut live_gpu)?,
        );
        let riders = worlds.map(|world| world.body_by_id("pilot"));
        if riders.iter().all(|&rider| rider > 0) {
            break riders;
        }
        assert!(Instant::now() < deadline, "riders did not mount");
    };
    for (world, rider) in worlds.into_iter().zip(riders) {
        for _ in 0..40 {
            assert!(world.step());
            if world.character_wall_sliding(rider) {
                break;
            }
        }
        assert!(world.character_wall_sliding(rider));
        let before = world.position(rider);
        assert!(world.jump_character(rider, 4.6));
        assert!(world.step());
        assert!(world.position(rider).x > before.x + 0.03);
        assert_eq!(world.character_wall_jump_count(rider), 1);
    }
    assert_eq!(
        native_world.position(riders[0]),
        live_world.position(riders[1])
    );
    assert_eq!(live.take_error(), None);
    Ok(())
}
