use std::io::Cursor;

use particles_2d_ui::Particles2DProbe;
use xrack_interpreter::Program;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};
use xrack_runtime::{Length, Point2D};

#[test]
fn particles_move_fade_and_clear_with_matching_rendered_frames()
-> Result<(), Box<dyn std::error::Error>> {
    const SOURCE: &str = "examples/beacon-relay/particles-2d.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("particles-2d.xr"),
        SOURCE,
        Default::default(),
    )?;
    let interpreted = Program::from_module(&preview.module)?.create("Particles2DProbe")?;
    let native = Particles2DProbe::new();
    let weak = native.as_weak();
    let mut aot_scene = PreviewScene::new(Box::new(native));
    let mut interpreter_scene = PreviewScene::new(Box::new(interpreted.clone()));
    let mut native = weak.upgrade().ok_or("2D particle view detached")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut native_renderer = Renderer::with_device(device.clone())?;
    let mut interpreter_renderer = Renderer::with_device(device)?;

    let origin = Point2D::new(Length(40.0), Length(40.0));
    native.invoke_fire(origin, false);
    interpreted.invoke("fire", &[origin.into(), false.into()])?;
    for (time, lit) in [(0.0, (40, 40)), (0.5, (50, 42)), (1.0, (50, 42))] {
        let step = if time == 0.0 { 0.0 } else { 0.5 };
        native.invoke_advance(step);
        interpreted.invoke("advance", &[step.into()])?;
        let image = aot_scene.render(&mut native_renderer)?;
        assert!(
            image == interpreter_scene.render(&mut interpreter_renderer)?,
            "particle frame differs at {time}"
        );
        let mut reader = png::Decoder::new(Cursor::new(image)).read_info()?;
        let mut pixels = vec![0; 160 * 112 * 4];
        let frame = reader.next_frame(&mut pixels)?;
        assert_eq!(
            (frame.width, frame.height, frame.color_type),
            (160, 112, png::ColorType::Rgba)
        );
        let pixel = |x: usize, y: usize| &pixels[(y * 160 + x) * 4..(y * 160 + x + 1) * 4];
        if time == 0.0 {
            assert_eq!(pixel(lit.0, lit.1), [80, 215, 160, 255]);
        } else if time == 0.5 {
            assert_eq!(pixel(40, 40), [21, 36, 50, 255]);
            assert!(
                (37..215).contains(&pixel(lit.0, lit.1)[1]),
                "particle should be partially transparent"
            );
        } else {
            assert_eq!(pixel(lit.0, lit.1), [21, 36, 50, 255]);
        }
    }
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}
