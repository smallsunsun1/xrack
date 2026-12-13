use sky_rings_ui::SkyRings;
use std::time::Instant;
use xrack_interpreter::Program;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};

#[test]
fn curve_driven_hud_and_3d_ring_scene_match_at_keys_and_midpoints()
-> Result<(), Box<dyn std::error::Error>> {
    let path = "examples/beacon-relay/sky-rings.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("sky-rings.xr"), path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let app = SkyRings::new();
    let mut handle = app.as_weak().upgrade().ok_or("missing game")?;
    let live = program.create("SkyRings")?;
    let mut native = PreviewScene::new(Box::new(app));
    let mut dynamic = PreviewScene::new(Box::new(live.clone()));
    let mut a = Renderer::with_device(device.clone())?;
    let mut b = Renderer::with_device(device)?;
    native.set_simulation_paused(true);
    dynamic.set_simulation_paused(true);
    let now = Instant::now();
    let mut first: Option<Vec<u8>> = None;
    for t in [0., 0.25, 1., 1.75, 2., 3., 4., 5., 6.] {
        handle.invoke_seek(t);
        live.invoke("seek", &[t.into()])?;
        native.advance_at(&mut a, now);
        dynamic.advance_at(&mut b, now);
        let actor = handle.get_visual_root();
        let hit = handle.get_center();
        assert!(actor.valid());
        assert!(
            (actor.origin.x - hit.x).abs() < 1e-5
                && (actor.origin.y + 0.69 - hit.y).abs() < 1e-5
                && actor.origin.z.abs() < 1e-5,
            "rendered character diverged from ring tests at {t}"
        );
        let left = native.draw_prepared(&mut a)?.to_vec();
        let right = dynamic.draw_prepared(&mut b)?;
        assert!(left == right, "AOT and interpreter images differ at {t}");
        let mut decoder = png::Decoder::new(std::io::Cursor::new(left)).read_info()?;
        let mut pixels = vec![0; decoder.output_buffer_size().ok_or("invalid PNG size")?];
        let info = decoder.next_frame(&mut pixels)?;
        assert_eq!((info.width, info.height), (800, 454));
        let stride = info.line_size;
        let channels = stride / 800;
        if let Some(ref initial) = first {
            for region in [55..295, 304..378] {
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
