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
    native.invoke_toggle_recording();
    interpreted.invoke("toggle-recording", &[])?;
    native.invoke_queue_dispatch();
    interpreted.invoke("queue-dispatch", &[])?;
    native.invoke_queue_crate();
    interpreted.invoke("queue-crate", &[])?;

    let mut previous = Vec::new();
    for bypass in [false, true] {
        if bypass {
            native.invoke_queue_gate();
            interpreted.invoke("queue-gate", &[])?;
            native.invoke_queue_crate();
            interpreted.invoke("queue-crate", &[])?;
        }
        for _ in 0..160 {
            native.invoke_sample_step();
            interpreted.invoke("sample-step", &[])?;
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
        assert!(
            viewport_pixels(image)?
                .chunks_exact(4)
                .any(|pixel| pixel == [109, 240, 213, 255]),
            "worker mesh missing at bypass={bypass}"
        );
        previous = image.to_vec();
    }
    let recorded = viewport_pixels(&previous)?;
    native.invoke_toggle_recording();
    interpreted.invoke("toggle-recording", &[])?;
    native.invoke_start_replay();
    interpreted.invoke("start-replay", &[])?;
    native.invoke_toggle_pause();
    interpreted.invoke("toggle-pause", &[])?;
    assert_eq!(native.get_replay_cursor(), 0);
    let ticks = native.get_replay_ticks();
    for cursor in 1..=ticks {
        native.invoke_single_step();
        interpreted.invoke("single-step", &[])?;
        assert_eq!(native.get_replay_cursor(), cursor);
    }
    let image = aot_scene.render(&mut native_renderer)?;
    assert!(
        image == interpreter_scene.render(&mut interpreter_renderer)?,
        "replay draw mismatch"
    );
    assert!(
        recorded == viewport_pixels(image)?,
        "single-stepped replay changed the recorded 3D viewport"
    );
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

fn viewport_pixels(image: &[u8]) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let mut reader = png::Decoder::new(Cursor::new(image)).read_info()?;
    let mut pixels = vec![0; 760 * 482 * 4];
    let frame = reader.next_frame(&mut pixels)?;
    assert_eq!(
        (frame.width, frame.height, frame.color_type),
        (760, 482, png::ColorType::Rgba)
    );
    Ok((83..411)
        .flat_map(|y| {
            pixels[(y * 760 + 22) * 4..(y * 760 + 738) * 4]
                .iter()
                .copied()
        })
        .collect())
}
