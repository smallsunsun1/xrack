use std::io::Cursor;

use sprite_animation_ui::SpriteAnimationProbe;
use sprite_atlas_ui::SpriteAtlasProbe;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};
use xrack_runtime::{Length, Value};

#[test]
fn sprite_atlas_selects_and_flips_frames_on_both_backends() -> Result<(), Box<dyn std::error::Error>>
{
    const SOURCE: &str = "examples/beacon-relay/sprite-atlas.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("sprite-atlas.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("SpriteAtlasProbe")?;
    let native = SpriteAtlasProbe::new();
    let weak = native.as_weak();
    let mut aot_scene = PreviewScene::new(Box::new(native));
    let mut interp_scene = PreviewScene::new(Box::new(dynamic.clone()));
    let mut native = weak.upgrade().ok_or("sprite fixture detached")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot_renderer = Renderer::with_device(device.clone())?;
    let mut interp_renderer = Renderer::with_device(device)?;

    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const YELLOW: [u8; 4] = [255, 255, 0, 255];
    const WHITE: [u8; 4] = [255, 255, 255, 255];
    const CYAN: [u8; 4] = [0, 255, 255, 255];

    for (frame, expected) in [
        (i64::MIN, [RED, GREEN, BLUE, YELLOW]),
        (1, [CYAN, WHITE, GREEN, RED]),
        (2, [GREEN, BLUE, CYAN, WHITE]),
        (i64::MAX, [YELLOW, CYAN, WHITE, BLUE]),
    ] {
        native.set_index(frame);
        dynamic.set("index", Value::Int(frame))?;
        let before = aot_renderer.display_batch_stats();
        let image = aot_scene.render(&mut aot_renderer)?;
        assert_eq!(image, interp_scene.render(&mut interp_renderer)?);
        assert_eq!(native.get_natural_width(), Length(2.0));
        assert_eq!(dynamic.get("natural-height")?, Value::Length(Length(2.0)));
        let mut reader = png::Decoder::new(Cursor::new(image)).read_info()?;
        let mut pixels = vec![0; 128 * 56 * 4];
        let info = reader.next_frame(&mut pixels)?;
        assert_eq!(
            (info.width, info.height, info.color_type),
            (128, 56, png::ColorType::Rgba)
        );
        let pixel = |x: usize, y: usize| {
            let offset = (y * 128 + x) * 4;
            &pixels[offset..offset + 4]
        };
        for (x, order) in [(4, [0, 1, 2, 3]), (44, [3, 2, 1, 0]), (84, [1, 0, 3, 2])] {
            for ((dx, dy), texel) in [(1, 1), (30, 1), (1, 30), (30, 30)].into_iter().zip(order) {
                assert_eq!(
                    pixel(x + dx, 4 + dy),
                    expected[texel],
                    "frame {frame}, cell at {x}, texel {texel}"
                );
            }
        }
        let after = aot_renderer.display_batch_stats();
        let images = after.images - before.images;
        let batches = after.image_batches - before.image_batches;
        assert!(
            images >= 2 && batches < images,
            "nearest sprites should batch from the shared atlas, drew {images} images in {batches} batches"
        );
    }

    native.set_columns(0);
    dynamic.set("columns", Value::Int(0))?;
    assert_eq!(
        aot_scene.render(&mut aot_renderer)?,
        interp_scene.render(&mut interp_renderer)?
    );
    assert_eq!(native.get_natural_width(), Length(0.0));
    assert_eq!(dynamic.get("natural-height")?, Value::Length(Length(0.0)));
    assert_eq!(dynamic.take_error(), None);
    Ok(())
}

#[test]
fn animated_sprite_changes_atlas_pixels_on_both_backends() -> Result<(), Box<dyn std::error::Error>>
{
    const SOURCE: &str = "examples/beacon-relay/sprite-animation.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("sprite-animation.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("SpriteAnimationProbe")?;
    let native = SpriteAnimationProbe::new();
    let weak = native.as_weak();
    let mut aot_scene = PreviewScene::new(Box::new(native));
    let mut interp_scene = PreviewScene::new(Box::new(dynamic.clone()));
    let mut native = weak.upgrade().ok_or("animated sprite fixture detached")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot_renderer = Renderer::with_device(device.clone())?;
    let mut interp_renderer = Renderer::with_device(device)?;

    for (clip, time, expected) in [
        ("walk", 0.0, [0, 255, 0, 255]),
        ("walk", 0.25, [255, 0, 0, 255]),
        ("walk", 0.5, [255, 255, 0, 255]),
        ("blink", 0.0, [21, 36, 50, 255]),
        ("blink", 0.25, [255, 0, 0, 255]),
    ] {
        native.set_selection(clip.into());
        dynamic.set("selection", Value::String(clip.into()))?;
        native.invoke_seek(time);
        dynamic.invoke("seek", &[time.into()])?;
        let image = aot_scene.render(&mut aot_renderer)?;
        assert_eq!(image, interp_scene.render(&mut interp_renderer)?);
        let mut reader = png::Decoder::new(Cursor::new(image)).read_info()?;
        let mut pixels = vec![0; 96 * 104 * 4];
        let info = reader.next_frame(&mut pixels)?;
        assert_eq!(
            (info.width, info.height, info.color_type),
            (96, 104, png::ColorType::Rgba)
        );
        let offset = (10 * 96 + 18) * 4;
        assert_eq!(pixels[offset..offset + 4], expected, "{clip} at {time}");
    }
    assert_eq!(dynamic.take_error(), None);
    Ok(())
}
