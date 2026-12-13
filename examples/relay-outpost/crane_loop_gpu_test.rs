use crane_loop_ui::CraneLoop;
use std::time::Instant;
use xrack_interpreter::Program;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};

#[test]
fn same_pixels_for_planar_and_skinned_chain_at_authored_and_interpolated_times()
-> Result<(), Box<dyn std::error::Error>> {
    let path = "examples/relay-outpost/crane-loop.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("crane-loop.xr"), path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let app = CraneLoop::new();
    let mut handle = app.as_weak().upgrade().ok_or("missing game")?;
    let live = program.create("CraneLoop")?;
    let mut native = PreviewScene::new(Box::new(app));
    let mut dynamic = PreviewScene::new(Box::new(live.clone()));
    let mut a = Renderer::with_device(device.clone())?;
    let mut b = Renderer::with_device(device)?;
    native.set_simulation_paused(true);
    dynamic.set_simulation_paused(true);
    let now = Instant::now();
    let mut first: Option<Vec<u8>> = None;
    for t in [0., 0.25, 1., 1.75, 2., 3., 4.] {
        handle.invoke_seek(t);
        live.invoke("seek", &[t.into()])?;
        native.advance_at(&mut a, now);
        dynamic.advance_at(&mut b, now);
        let left = native.draw_prepared(&mut a)?.to_vec();
        let right = dynamic.draw_prepared(&mut b)?;
        assert!(left == right, "AOT and interpreter images differ at {t}");
        let mut decoder = png::Decoder::new(std::io::Cursor::new(left)).read_info()?;
        let mut pixels = vec![0; decoder.output_buffer_size().ok_or("invalid PNG size")?];
        let info = decoder.next_frame(&mut pixels)?;
        assert_eq!((info.width, info.height), (760, 430));
        let stride = info.line_size;
        let channels = stride / 760;
        if let Some(ref initial) = first {
            // The two viewports repeat their starting pose at four seconds.
            // The time display and progress bar below them do not.
            for x in [20, 390] {
                let same = (62..280).all(|y| {
                    let start = y * stride + x * channels;
                    let row = start..start + 350 * channels;
                    initial[row.clone()] == pixels[row]
                });
                assert_eq!(same, t == 4., "unexpected motion at {t}, viewport {x}");
            }
        } else {
            first = Some(pixels);
        }
    }
    Ok(())
}
