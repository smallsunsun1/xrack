use sentry_sweep_ui::SentrySweep;
use xrack_assets::decode_png;
use xrack_interpreter::{Instance, Program};
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn check(native: &SentrySweep, live: &Instance) -> TestResult {
    for (key, value) in [
        ("sees-runner", native.get_sees_runner().into()),
        ("guard-state", native.get_guard_state().into()),
        ("guard-position", native.get_guard_position().into()),
        ("guard-goal", native.get_guard_goal().into()),
        ("acquisitions", native.get_acquisitions().into()),
        ("losses", native.get_losses().into()),
        ("last-seen-cell", native.get_last_seen_cell().into()),
    ] {
        assert_eq!(live.get(key)?, value, "{key}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn step(native: &mut SentrySweep, live: &Instance, seconds: f64) -> TestResult {
    native.invoke_advance(seconds);
    live.invoke("advance", &[seconds.into()])?;
    check(native, live)
}

#[test]
fn a_real_shutter_blocks_sight_cone_pixels_and_triggers_investigation_in_both_backends()
-> TestResult {
    let source = "examples/beacon-relay/sentry-sweep.xr";
    let compiled = xrack_compiler::prepare_preview(
        include_str!("sentry-sweep.xr"),
        source,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&compiled.module, source, None)?;
    let live = program.create("SentrySweep")?;
    let native = SentrySweep::new();
    let weak = native.as_weak();
    let mut native_scene = PreviewScene::new(Box::new(native));
    let mut live_scene = PreviewScene::new(Box::new(live.clone()));
    let mut native = weak.upgrade().ok_or("missing AOT sentry sweep")?;
    native.set_automatic(false);
    live.set("automatic", false.into())?;
    native.invoke_start();
    live.invoke("start", &[])?;
    step(&mut native, &live, 0.25)?;
    assert!(!native.get_sees_runner());

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut native_gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut cone_pixel = || -> TestResult<u16> {
        let image = native_scene.render(&mut native_gpu)?;
        assert_eq!(image, live_scene.render(&mut live_gpu)?);
        let raster = decode_png(image)?;
        assert_eq!(raster.size, [696, 404]);
        let index = (190 * 696 + 264) * 4;
        Ok(raster.rgba[index..index + 3]
            .iter()
            .map(|&byte| u16::from(byte))
            .sum())
    };
    let blocked = cone_pixel()?;
    assert!(native.invoke_set_gate(false));
    assert_eq!(live.invoke("set-gate", &[false.into()])?, Some(true.into()));
    assert!(native.get_sees_runner());
    let clear = cone_pixel()?;
    assert!(clear > blocked + 12, "{clear}, {blocked}");

    step(&mut native, &live, 0.125)?;
    assert_eq!(native.get_guard_state(), "Acquiring");
    assert_eq!(native.get_acquisitions(), 0);
    let post = native.get_guard_position();
    step(&mut native, &live, 0.125)?;
    assert_eq!(native.get_guard_state(), "Pursuing");
    assert_eq!(native.get_guard_goal(), 40);
    assert!(native.get_guard_position().x.0 > post.x.0);
    assert_eq!(native.get_acquisitions(), 1);

    assert!(native.invoke_set_gate(true));
    assert_eq!(live.invoke("set-gate", &[true.into()])?, Some(true.into()));
    assert!(!native.get_sees_runner());
    step(&mut native, &live, 0.125)?;
    assert_eq!(native.get_guard_state(), "Investigating");
    assert_eq!(native.get_last_seen_cell(), 40);
    assert_eq!(native.get_guard_goal(), 40);
    assert_eq!(native.get_losses(), 0);
    for _ in 0..3 {
        step(&mut native, &live, 0.125)?;
    }
    assert_eq!(native.get_guard_state(), "Scanning");
    assert_eq!(native.get_guard_goal(), 36);
    assert_eq!(native.get_losses(), 1);
    assert_eq!(native.get_acquisitions(), 1);
    Ok(())
}
