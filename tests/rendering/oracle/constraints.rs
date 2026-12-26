//! Compare a full pass with frame reuse across resize, scale and direction changes.
use frame_cases::{Result, seeds};
use xrack_layout::{
    FrameCache, Interaction, Point, RowLayoutCache, Size, TextMeasurer, layout_with_input_cached,
};
use xrack_renderer_wgpu::Renderer;
use xrack_runtime::{Component, Length, Value};

#[test]
fn grid_wrapping_anchors_and_device_coordinates_agree() -> Result {
    let compiled = xrack_compiler::compile(include_str!("responsive.xr"), "responsive.xr")?;
    let live = xrack_interpreter::load_mlir(&compiled.mlir)?.create("ConstraintGrid")?;
    let mut native = responsive_layout_ui::ConstraintGrid::new();
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    let mut caches = [FrameCache::default(), FrameCache::default()];
    let mut rows = [RowLayoutCache::default(), RowLayoutCache::default()];
    for seed in seeds(&[7, 513, 2026])? {
        let mut bits = seed;
        let mut first = None;
        for step in 0..=17 {
            bits = bits.wrapping_mul(6364136223846793005).wrapping_add(1);
            let (width, scale, rtl, inset) = match step {
                0 | 17 => (160u32, 2f32, false, 4f64),
                1 => (160, 1., true, 4.),
                2 => (200, 1.25, true, 7.),
                3 => (320, 1.5, false, 0.),
                _ => (
                    160 + 4 * ((bits >> 23) % 118) as u32,
                    [1., 1.25, 1.5, 2.][(bits >> 60) as usize % 4],
                    bits & 1 != 0,
                    ((bits >> 33) % 12) as f64,
                ),
            };
            native.set_rtl(rtl);
            native.set_inset(Length(inset));
            live.set("rtl", Value::Bool(rtl))?;
            live.set("inset", Length(inset).into())?;
            let size = Size::new(width as f32, 60.);
            let mut pixels: Option<Vec<u8>> = None;
            let context = format!(
                "seed={seed} step={step} width={width} scale={scale} rtl={rtl} inset={inset}"
            );
            for (backend, scene) in [native.render_shared(), live.try_render()?]
                .into_iter()
                .enumerate()
            {
                let cache = &mut caches[backend];
                let frame = cache.prepare(scene.clone(), size, &input, |s| {
                    let tree = layout_with_input_cached(
                        &s,
                        size,
                        &mut renderer.text,
                        &input,
                        &mut rows[backend],
                    );
                    (s, tree)
                });
                let [w, h] = [size.width, size.height].map(|n| (n * scale).round() as u32);
                let image = renderer.snapshot(&scene, w, h, scale, &input)?;
                assert_eq!(frame.layout().as_ref(), &image.layout, "{context}");
                let cells = &frame.layout().children[0].children;
                let label = cells[1].bounds;
                let required = renderer
                    .text
                    .measure_label(&scene.children[0].children[1], label.width)
                    .height;
                assert!(
                    label.height + 0.001 >= required,
                    "{context}: {label:?} cannot hold {required}"
                );
                assert!((40.0..=190.0).contains(&label.width), "{context}");
                assert!(
                    cells[2].bounds.y >= label.y + label.height - 0.001,
                    "{context}"
                );
                let target = cells[2].children[0].bounds;
                assert!(
                    (target.width - cells[2].bounds.width + 2. * inset as f32).abs() < 0.001,
                    "{context}"
                );
                let [px, py] = [
                    target.x + target.width * 0.5,
                    target.y + target.height * 0.5,
                ]
                .map(|n| (n * scale).floor() as u32);
                let logical = Point {
                    x: (px as f32 + 0.5) / scale,
                    y: (py as f32 + 0.5) / scale,
                };
                let hit = input
                    .target_at(&scene, frame.layout(), logical)
                    .ok_or_else(|| format!("{context} missing hit"))?;
                assert_eq!(hit.element_id(), Some("hit"), "{context}");
                assert_eq!(
                    image.pixel(px, py),
                    Some([0xdf, 0xb3, 0x5a, 255]),
                    "{context}"
                );
                if let Some(expected) = pixels.as_ref() {
                    assert!(expected == &image.rgba, "{context} AOT/MLIR differ");
                } else {
                    pixels = Some(image.rgba);
                }
            }
            if step == 0 {
                first = pixels;
            } else if step == 17 {
                assert!(first == pixels, "{context} cumulative drift");
            }
        }
    }
    Ok(())
}
