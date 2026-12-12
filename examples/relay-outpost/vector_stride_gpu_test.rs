use std::time::{Duration, Instant};
use vector_stride_ui::VectorStride;
use xrack_interpreter::{HostValue, Instance, Program};
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn parity(native: &VectorStride, live: &Instance) -> TestResult {
    for (name, value) in [
        ("ready", native.get_ready().into()),
        ("phase", native.get_phase().into()),
        ("contacts", native.get_contacts().into()),
        ("clip", native.get_clip().into()),
        ("sprite-frame", native.get_sprite_frame().into()),
        ("port-boot", HostValue::MeshNode3D(native.get_port_boot())),
    ] {
        assert_eq!(live.get(name)?, value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn rig_uses_three_independently_timed_poses_and_sprite_shares_their_phase() -> TestResult {
    const PATH: &str = "examples/relay-outpost/vector-stride.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("vector-stride.xr"),
        PATH,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, PATH, None)?;
    let live = program.create("VectorStride")?;
    let app = VectorStride::new();
    let mut native = app.as_weak().upgrade().ok_or("detached AOT component")?;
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
    for (view, _) in &mut views {
        view.set_simulation_paused(true);
    }
    let mut now = Instant::now();
    let mut previous = Vec::new();
    for (x, y, phase, frame) in [
        (0.25, 0.5, 0.25, 10),
        (0.25, 0.5, 0.75, 14),
        (-1.0, 0.0, 0.25, 34),
        (0.0, 0.0, 0.25, 2),
        (0.0, -1.0, 0.25, 26),
    ] {
        assert!(native.invoke_steer(x, y));
        assert_eq!(
            live.invoke("steer", &[x.into(), y.into()])?,
            Some(true.into())
        );
        native.set_phase(phase);
        live.set("phase", phase.into())?;
        now += Duration::from_millis(35);
        for (view, renderer) in &mut views {
            view.advance_at(renderer, now);
        }
        assert!(native.get_ready());
        parity(&native, &live)?;
        assert_eq!(native.get_sprite_frame(), frame);
        let foot = native.get_port_boot();
        assert!(foot.valid());
        // The port boot moves 0.126 units sideways and 0.28 forward at full
        // weight. Its idle clip has no boot translation track.
        let swing = if phase == 0.25 { -1.0 } else { 1.0 };
        assert!(
            (foot.origin.x - (-0.21 + swing * x * 0.126)).abs() < 1e-5,
            "{foot:?}"
        );
        assert!(
            (foot.origin.z - (0.047 + swing * y * 0.28)).abs() < 1e-5,
            "{foot:?}"
        );
        let [(aot, aot_renderer), (interpreted, renderer)] = &mut views;
        let pixels = aot.draw_prepared(aot_renderer)?;
        assert!(
            pixels == interpreted.draw_prepared(renderer)?,
            "different frames for {x}, {y}"
        );
        assert!(pixels != previous);
        previous = pixels.to_vec();
    }
    assert_eq!(native.get_contacts(), 0);
    let stored = native.invoke_export_save();
    assert_eq!(
        live.invoke("export-save", &[])?,
        Some(HostValue::StringList(stored.clone()))
    );
    let other = program.create("VectorStride")?;
    assert_eq!(
        other.invoke("import-save", &[HostValue::StringList(stored)])?,
        Some(true.into())
    );
    assert_eq!(other.get("phase")?, native.get_phase().into());
    assert_eq!(other.get("clip")?, native.get_clip().into());
    Ok(())
}
