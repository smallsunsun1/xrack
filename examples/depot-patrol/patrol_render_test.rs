use std::io::Cursor;

use patrol_ui::DepotPatrol;
use xrack_interpreter::Program;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};

#[test]
fn patrol_draws_the_stopped_and_detouring_character_with_backend_parity()
-> Result<(), Box<dyn std::error::Error>> {
    const SOURCE: &str = "examples/depot-patrol/patrol.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("patrol.xr"), SOURCE, Default::default())?;
    let interpreted = Program::from_module(&preview.module)?.create("DepotPatrol")?;
    let native = DepotPatrol::new();
    let weak = native.as_weak();
    let mut aot_scene = PreviewScene::new(Box::new(native));
    let mut interpreter_scene = PreviewScene::new(Box::new(interpreted.clone()));
    let mut native = weak.upgrade().ok_or("Depot Patrol detached")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut native_renderer = Renderer::with_device(device.clone())?;
    let mut interpreter_renderer = Renderer::with_device(device)?;
    native.set_running(false);
    interpreted.set("running", false.into())?;
    native.invoke_dispatch();
    interpreted.invoke("dispatch", &[])?;
    native.invoke_set_crate(true);
    interpreted.invoke("set-crate", &[true.into()])?;

    let mut previous = Vec::new();
    for bypass in [false, true] {
        if bypass {
            native.invoke_set_gate(false);
            interpreted.invoke("set-gate", &[false.into()])?;
            native.invoke_set_crate(false);
            interpreted.invoke("set-crate", &[false.into()])?;
        }
        for _ in 0..160 {
            native.invoke_advance();
            interpreted.invoke("advance", &[])?;
            if bypass && native.get_position().z < -1.15 || !bypass && native.get_blocked() {
                break;
            }
        }
        if bypass {
            assert!(!native.get_direct_clear());
            assert!(native.get_position().z < -1.15);
        } else {
            assert!(native.get_blocked());
        }
        let image = aot_scene.render(&mut native_renderer)?;
        assert!(
            image == interpreter_scene.render(&mut interpreter_renderer)?,
            "draw mismatch at bypass={bypass}"
        );
        assert!(
            image != previous.as_slice(),
            "the rendered position should change with the route"
        );
        let mut reader = png::Decoder::new(Cursor::new(image)).read_info()?;
        let mut pixels = vec![0; 760 * 482 * 4];
        let frame = reader.next_frame(&mut pixels)?;
        assert_eq!(
            (frame.width, frame.height, frame.color_type),
            (760, 482, png::ColorType::Rgba)
        );
        assert!(
            pixels
                .chunks_exact(4)
                .any(|pixel| pixel == [109, 240, 213, 255]),
            "worker mesh missing at bypass={bypass}"
        );
        previous = image.to_vec();
    }
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}
