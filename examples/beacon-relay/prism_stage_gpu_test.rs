use prism_stage_ui::PrismStage;
use std::time::Instant;
use xrack_interpreter::Program;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};

#[test]
fn clip_crossfades_match_both_performers_and_hud_pixel_for_pixel()
-> Result<(), Box<dyn std::error::Error>> {
    let path = "examples/beacon-relay/prism-stage.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("prism-stage.xr"), path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let app = PrismStage::new();
    let mut handle = app.as_weak().upgrade().ok_or("missing game")?;
    let live = program.create("PrismStage")?;
    let mut native = PreviewScene::new(Box::new(app));
    let mut dynamic = PreviewScene::new(Box::new(live.clone()));
    let mut a = Renderer::with_device(device.clone())?;
    let mut b = Renderer::with_device(device)?;
    native.set_simulation_paused(true);
    dynamic.set_simulation_paused(true);
    let now = Instant::now();
    let mut first: Option<Vec<u8>> = None;
    for t in [0., 0.75, 1., 1.75, 2.25, 2.75, 3., 3.5, 4.5] {
        handle.invoke_seek(t);
        live.invoke("seek", &[t.into()])?;
        native.advance_at(&mut a, now);
        dynamic.advance_at(&mut b, now);
        if t == 1. {
            assert_ne!(handle.get_height_sample(), handle.get_echo_height());
        }
        assert_eq!(live.get("seconds")?, t.into());
        let left = native.draw_prepared(&mut a)?.to_vec();
        let right = dynamic.draw_prepared(&mut b)?;
        assert!(left == right, "AOT and interpreter images differ at {t}");
        let mut decoder = png::Decoder::new(std::io::Cursor::new(left)).read_info()?;
        let mut pixels = vec![0; decoder.output_buffer_size().ok_or("invalid PNG size")?];
        let info = decoder.next_frame(&mut pixels)?;
        assert_eq!((info.width, info.height), (800, 450));
        let stride = info.line_size;
        let channels = stride / 800;
        if let Some(ref initial) = first {
            for region in [55..300, 309..372] {
                assert!(
                    region.clone().any(|y| {
                        let row = y * stride + 18 * channels..y * stride + 782 * channels;
                        initial[row.clone()] != pixels[row]
                    }),
                    "missing motion in {region:?} at {t}"
                );
            }
        } else {
            first = Some(pixels);
        }
    }
    Ok(())
}
