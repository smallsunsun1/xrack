//! A retained swapchain and a full offscreen pass must agree on every update.
//! Three independently authored PNGs protect against shared renderer defects.
mod constraints;
mod pixels;
mod rich;

use frame_cases::{BACKENDS, HEIGHT, Result, WIDTH, exercise, seeds};
use xrack_layout::{Interaction, PreparedFrame, StackTransitions};
use xrack_renderer_wgpu::{RenderDevice, Renderer, WindowDamage};

fn golden(data: &[u8]) -> Result<Vec<u8>> {
    pixels::decode(data, [WIDTH, HEIGHT])
}

fn compare(context: &str, actual: &[u8], reference: &[u8]) -> Result {
    pixels::compare(
        [WIDTH, HEIGHT],
        "hud",
        context,
        actual,
        reference,
        pixels::Policy::Exact,
    )
}

fn draw(renderer: &mut Renderer, frame: &PreparedFrame) -> Result<(WindowDamage, Vec<u8>)> {
    let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Retained frame oracle"),
        size: wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let work = renderer.draw_window_prepared(
        frame.scene(),
        frame.layout(),
        &target,
        1.,
        &Interaction::default(),
        &StackTransitions::default(),
    )?;
    let mut pixels = gpu_readback::read_texture(renderer, &target)?;
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Ok((work, pixels))
}

#[test]
fn retained_damage_equals_full_redraw_and_reviewed_pngs() -> Result {
    let initial = golden(include_bytes!("golden/initial.png"))?;
    let shifted = golden(include_bytes!("golden/translated.png"))?;
    let clipped = golden(include_bytes!("golden/alert.png"))?;
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut retained = [
        Renderer::with_device(gpu.clone())?,
        Renderer::with_device(gpu.clone())?,
    ];
    for renderer in &mut retained {
        renderer.set_window_damage_forced(true);
    }
    let mut full = Renderer::with_device(gpu)?;
    let mut partial = [false; 2];
    let mut verify =
        |frames: &frame_cases::Comparison, context: String, golden: Option<&[u8]>| -> Result {
            let mut native: Option<Vec<u8>> = None;
            for (i, backend) in BACKENDS.iter().enumerate() {
                let reference = &frames.rebuilt[i];
                let (damage, actual) = draw(&mut retained[i], &frames.incremental[i])?;
                partial[i] |= matches!(
                    damage,
                    WindowDamage::Partial { .. } | WindowDamage::PartialRegions(_)
                );
                let rendered = full.snapshot_prepared(
                    reference.scene(),
                    reference.layout().as_ref().clone(),
                    WIDTH,
                    HEIGHT,
                    1.,
                    &Interaction::default(),
                )?;
                let label = format!("{context} {backend} {damage:?}");
                compare(
                    &format!("{label} retained vs full"),
                    &actual,
                    &rendered.rgba,
                )?;
                if let Some(other) = native.as_deref() {
                    compare(&format!("{label} interpreter vs AOT"), &actual, other)?;
                }
                if let Some(expected) = golden {
                    compare(&format!("{label} vs golden"), &actual, expected)?;
                }
                native = Some(actual);
            }
            Ok(())
        };
    exercise(&seeds(&[42, 2026])?, 12, |seed, step, state, frames| {
        let expected = match step {
            0 | 5 | 6 | 7 | 9 | 11 | 12 => Some(initial.as_slice()),
            2 => Some(shifted.as_slice()),
            4 => Some(clipped.as_slice()),
            _ => None,
        };
        verify(
            frames,
            format!("seed={seed} step={step} {state:?}"),
            expected,
        )
    })?;
    frame_cases::translated(|step, frames| {
        verify(frames, format!("reprojection step={step}"), None)
    })?;
    assert_eq!(
        partial,
        [true, true],
        "both backends must exercise partial damage"
    );
    Ok(())
}
