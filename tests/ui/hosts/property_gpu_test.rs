//! Compare actual rendered pixels, including cached transitions across old
//! and new property snapshots. All three hosts share the same font context.
mod property_scenes;
use xrack::{layout::Interaction, renderer::Renderer};

#[test]
fn typed_inputs_preserve_host_pixel_parity() -> Result<(), String> {
    let scenes = property_scenes::snapshots();
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut expected = Vec::new();
    for (host, frames) in scenes.iter().enumerate() {
        for (index, scene) in frames.iter().chain([&frames[0]]).enumerate() {
            let sample = renderer.snapshot(scene, 320, 160, 1.0, &Interaction::default())?;
            if host == 0 && index < frames.len() {
                expected.push(sample.rgba);
                continue;
            }
            let reference = &expected[index % frames.len()];
            assert_eq!(reference.len(), sample.rgba.len());
            let mismatch = reference
                .chunks_exact(4)
                .zip(sample.rgba.chunks_exact(4))
                .position(|(a, b)| a != b);
            assert!(
                mismatch.is_none(),
                "host {host}, frame {index}: first differing pixel {mismatch:?}"
            );
        }
    }
    for pair in expected.windows(2) {
        assert!(
            pair[0] != pair[1],
            "the scripted change must alter visible pixels"
        );
    }
    Ok(())
}
