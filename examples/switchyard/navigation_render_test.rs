use std::io::Cursor;

use switchyard_ui::Switchyard;
use xrack_interpreter::Program;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};

#[test]
fn switchyard_draws_the_drone_on_both_levels_with_backend_parity()
-> Result<(), Box<dyn std::error::Error>> {
    const SOURCE: &str = "examples/switchyard/switchyard.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("switchyard.xr"), SOURCE, Default::default())?;
    let interpreted = Program::from_module(&preview.module)?.create("Switchyard")?;
    let aot = Switchyard::new();
    let weak = aot.as_weak();
    let mut aot_scene = PreviewScene::new(Box::new(aot));
    let mut interpreter_scene = PreviewScene::new(Box::new(interpreted.clone()));
    let mut aot = weak.upgrade().ok_or("Switchyard detached")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot_renderer = Renderer::with_device(device.clone())?;
    let mut interpreter_renderer = Renderer::with_device(device)?;

    aot.set_running(false);
    interpreted.set("running", false.into())?;
    aot.invoke_dispatch();
    interpreted.invoke("dispatch", &[])?;
    let mut previous = Vec::new();
    for upper in [false, true] {
        if upper {
            aot.invoke_set_gate(false);
            interpreted.invoke("set-gate", &[false.into()])?;
            for _ in 0..2 {
                aot.invoke_advance(2.0);
                interpreted.invoke("advance", &[2.0.into()])?;
            }
        }
        assert_eq!(aot.get_position().y, if upper { 2.1 } else { 0.55 });
        let image = aot_scene.render(&mut aot_renderer)?;
        assert!(
            image == interpreter_scene.render(&mut interpreter_renderer)?,
            "render mismatch at upper={upper}"
        );
        assert!(
            image != previous,
            "changing levels should change the rendered frame"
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
                .any(|pixel| pixel == [115, 241, 204, 255]),
            "drone wing is absent at upper={upper}"
        );
        previous = image.to_vec();
    }
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}
