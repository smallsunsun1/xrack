//! Time the native frame and compare its encoded pixels with the interpreter.
mod projection;
use projection_fixtures::TestResult;
use xrack_renderer_wgpu::{Renderer, preview::PreviewScene};
use xrack_runtime::Value;

#[test]
fn spatial_items() -> TestResult {
    use spatial_items_ui::SpatialItemsDemo;
    use std::time::{Duration, Instant};
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/spatial_items.xr";
    let prepared = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&prepared.module)?.create("SpatialItemsDemo")?;
    let native = SpatialItemsDemo::new();
    let weak = native.as_weak();
    let mut native_view = PreviewScene::new(Box::new(native));
    let mut preview = PreviewScene::new(Box::new(dynamic.clone()));
    let mut app = weak.upgrade().ok_or("missing spatial demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let adapter = device.adapter_info();
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some() {
        assert!(
            matches!(
                adapter.device_type,
                wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
            ),
            "hardware GPU required: {adapter:?}",
        );
    }
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut draw = |aot: &mut PreviewScene, preview: &mut PreviewScene| -> TestResult<_> {
        let start = Instant::now();
        let bytes = aot.render(&mut gpu)?;
        let elapsed = start.elapsed();
        assert_eq!(bytes, preview.render(&mut preview_gpu)?);
        Ok((xrack_assets::decode_png(bytes)?, elapsed))
    };
    app.set_covered(false);
    dynamic.set("covered", Value::Bool(false))?;
    app.set_glass(-1);
    dynamic.set("glass", Value::Int(-1))?;
    app.set_lamp_on(true);
    dynamic.set("lamp-on", Value::Bool(true))?;
    let (_, cold) = draw(&mut native_view, &mut preview)?;
    let mut idle = Vec::new();
    let mut changing = Vec::new();
    for _ in 0..12 {
        idle.push(draw(&mut native_view, &mut preview)?.1);
    }
    for frame in 0..12 {
        let warm = frame % 2 == 0;
        app.set_warm(warm);
        dynamic.set("warm", Value::Bool(warm))?;
        changing.push(draw(&mut native_view, &mut preview)?.1);
    }
    let median_ms = |mut values: Vec<Duration>| {
        values.sort_unstable();
        values[values.len() / 2].as_secs_f64() * 1000.0
    };
    println!(
        "spatial backend={:?} adapter={} cold_ms={:.2} steady_median_ms={:.2} changing_median_ms={:.2}",
        adapter.backend,
        adapter.name,
        cold.as_secs_f64() * 1000.0,
        median_ms(idle),
        median_ms(changing),
    );
    Ok(())
}
