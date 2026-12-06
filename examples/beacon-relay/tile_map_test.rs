use std::io::Cursor;

use tile_map_ui::TileMapProbe;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};
use xrack_runtime::{Length, Point2D, Value, Vector2D};

fn point(x: f64, y: f64) -> Point2D {
    Point2D::new(Length(x), Length(y))
}

#[test]
fn tile_map_batches_visible_cells_and_sweeps_against_the_same_map()
-> Result<(), Box<dyn std::error::Error>> {
    const SOURCE: &str = "examples/beacon-relay/tile-map.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("tile-map.xr"), SOURCE, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("TileMapProbe")?;
    let native = TileMapProbe::new();
    let weak = native.as_weak();
    let mut aot_scene = PreviewScene::new(Box::new(native));
    let mut interp_scene = PreviewScene::new(Box::new(dynamic.clone()));
    let mut native = weak.upgrade().ok_or("tile map detached")?;

    // A large step hits the first solid tile. Y motion still proceeds along its edge.
    assert_eq!(native.get_stopped(), point(0.75, 1.5));
    assert_eq!(
        dynamic.get("stopped")?,
        Value::Point2D(native.get_stopped())
    );
    assert_eq!(native.get_first(), 1);
    assert_eq!(dynamic.get("first")?, Value::Int(1));
    assert_eq!(native.get_empty(), -1);
    assert_eq!(dynamic.get("empty")?, Value::Int(-1));
    assert_eq!(native.get_index(), 1);
    assert_eq!(dynamic.get("index")?, Value::Int(1));
    assert_eq!(native.model_route().snapshot(), [0, 3, 4]);
    assert_eq!(dynamic.get("route")?, Value::IntList(vec![0, 3, 4]));
    native.invoke_check_route_ownership();
    dynamic.invoke("check-route-ownership", &[])?;
    assert_eq!(native.get_other_route_start(), 0);
    assert_eq!(dynamic.get("other-route-start")?, Value::Int(0));
    let motion = Vector2D::new(Length(-8.0), Length(0.0));
    native.set_start(point(2.5, 0.5));
    native.set_motion(motion);
    dynamic.set("start", point(2.5, 0.5).into())?;
    dynamic.set("motion", motion.into())?;
    assert_eq!(native.get_stopped(), point(2.25, 0.5));
    assert_eq!(
        dynamic.get("stopped")?,
        Value::Point2D(native.get_stopped())
    );

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let initial = aot_scene.render(&mut gpu)?;
    assert_eq!(initial, interp_scene.render(&mut other)?);
    assert_eq!(native.get_natural_width(), Length(10.0));
    assert_eq!(dynamic.get("natural-height")?, Value::Length(Length(12.0)));
    let mut reader = png::Decoder::new(Cursor::new(initial)).read_info()?;
    let mut pixels = vec![0; 80 * 48 * 4];
    let frame = reader.next_frame(&mut pixels)?;
    assert_eq!(
        (frame.width, frame.height, frame.color_type),
        (80, 48, png::ColorType::Rgba)
    );
    let pixel = |x: usize, y: usize| &pixels[(y * 80 + x) * 4..(y * 80 + x) * 4 + 4];
    assert_eq!(pixel(5, 5), [255, 0, 0, 255]);
    assert_eq!(pixel(21, 5), [0, 255, 255, 255]);
    assert_eq!(pixel(5, 21), [0, 255, 0, 255]);
    assert_eq!(pixel(33, 33), [0, 0, 255, 255]);
    assert_eq!(pixel(34, 21), [0, 0, 0, 255]);

    native.invoke_clear_wall();
    dynamic.invoke("clear-wall", &[])?;
    assert_eq!(native.model_route().snapshot(), [0, 1, 4]);
    assert_eq!(dynamic.get("route")?, Value::IntList(vec![0, 1, 4]));

    // Viewport size determines the submitted quads, even for a dense 128×128 map.
    native.set_columns(128);
    native.set_map(vec![0; 128 * 128].into());
    dynamic.set("columns", Value::Int(128))?;
    dynamic.set("map", Value::IntList(vec![0; 128 * 128]))?;
    let before = gpu.display_batch_stats();
    assert_eq!(
        aot_scene.render(&mut gpu)?,
        interp_scene.render(&mut other)?
    );
    let after = gpu.display_batch_stats();
    assert_eq!(after.images - before.images, 4);
    assert_eq!(after.image_batches - before.image_batches, 1);
    assert_eq!(native.model_route().snapshot(), [0, 1, 2, 3, 4]);
    assert_eq!(dynamic.get("route")?, Value::IntList(vec![0, 1, 2, 3, 4]));
    assert_eq!(dynamic.take_error(), None);
    Ok(())
}
