use std::io::Cursor;

use tile_map_ui::{TileMapProbe, TileTransformProbe};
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

#[test]
fn tile_orientations_share_one_batch_and_retain_their_uvs_when_clipped()
-> Result<(), Box<dyn std::error::Error>> {
    const SOURCE: &str = "examples/beacon-relay/tile-map.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("tile-map.xr"), SOURCE, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let interpreted = program.create("TileTransformProbe")?;
    let compiled = TileTransformProbe::new();
    let weak = compiled.as_weak();
    let mut aot_scene = PreviewScene::new(Box::new(compiled));
    let mut interp_scene = PreviewScene::new(Box::new(interpreted.clone()));
    let mut compiled = weak.upgrade().ok_or("tile map detached")?;

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot_gpu = Renderer::with_device(device.clone())?;
    let mut interp_gpu = Renderer::with_device(device)?;
    let before = aot_gpu.display_batch_stats();
    let initial = aot_scene.render(&mut aot_gpu)?;
    assert_eq!(initial, interp_scene.render(&mut interp_gpu)?);
    let after = aot_gpu.display_batch_stats();
    assert_eq!(after.images - before.images, 8);
    assert_eq!(after.image_batches - before.image_batches, 1);

    let mut reader = png::Decoder::new(Cursor::new(initial)).read_info()?;
    let mut pixels = vec![0; 72 * 36 * 4];
    let frame = reader.next_frame(&mut pixels)?;
    assert_eq!((frame.width, frame.height), (72, 36));
    let colours = [
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [255, 255, 0, 255],
    ];
    let expected = [
        [0, 1, 2, 3],
        [1, 0, 3, 2],
        [2, 3, 0, 1],
        [3, 2, 1, 0],
        [0, 2, 1, 3],
        [1, 3, 0, 2],
        [2, 0, 3, 1],
        [3, 1, 2, 0],
    ];
    let pixel = |x, y| &pixels[(y * 72 + x) * 4..(y * 72 + x) * 4 + 4];
    for (index, corners) in expected.into_iter().enumerate() {
        let column = index % 4;
        let row = index / 4;
        let x = 4 + column * 16;
        let y = 4 + row * 12;
        let right = if column == 3 { 9 } else { 12 };
        for ([dx, dy], colour) in [[3, 2], [right, 2], [3, 9], [right, 9]]
            .into_iter()
            .zip(corners)
        {
            assert_eq!(
                pixel(x + dx, y + dy),
                colours[colour],
                "tile {index} at {dx},{dy}"
            );
        }
    }
    assert_eq!(pixel(62, 11), [0, 0, 0, 255]);

    compiled.invoke_mirror_first();
    interpreted.invoke("mirror-first", &[])?;
    let updated = aot_scene.render(&mut aot_gpu)?;
    assert_eq!(updated, interp_scene.render(&mut interp_gpu)?);
    png::Decoder::new(Cursor::new(updated))
        .read_info()?
        .next_frame(&mut pixels)?;
    assert_eq!(&pixels[(6 * 72 + 7) * 4..(6 * 72 + 7) * 4 + 4], colours[1]);
    Ok(())
}

#[test]
fn moving_camera_preserves_chunk_contents_and_clipped_transforms()
-> Result<(), Box<dyn std::error::Error>> {
    const FILE: &str = "examples/beacon-relay/tile-map.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("tile-map.xr"), FILE, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, FILE, None)?;
    let live = program.create("TileCameraProbe")?;
    let native = tile_map_ui::TileCameraProbe::new();
    let weak = native.as_weak();
    let mut scene = PreviewScene::new(Box::new(native));
    let mut other = PreviewScene::new(Box::new(live.clone()));
    let mut ui = weak.upgrade().ok_or("missing tile camera")?;
    let mut cells: Vec<i64> = (0..256 * 320 - 3).map(|i| i % 5 - 1).collect();
    let mut transforms: Vec<i64> = (0..cells.len() as i64).map(|i| i % 8).collect();
    ui.set_cells(cells.clone());
    ui.set_flips(transforms.clone());
    live.set("cells", Value::IntList(cells.clone()))?;
    live.set("flips", Value::IntList(transforms.clone()))?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(device.clone())?;
    let mut interpreted = Renderer::with_device(device.clone())?;
    for (step, (x, y)) in [
        (126.5, 78.5),
        (111.75, 86.25),
        (112., 96.),
        (112., 96.),
        (126.5, 78.5),
        (96.5, 78.5),
        (1668., 1827.),
        (1668., 1827.),
        (0., 0.),
    ]
    .into_iter()
    .enumerate()
    {
        if step == 3 {
            // Column 36 is outside the clip, but its chunk was populated
            // at step zero and the cell is visible again at step four.
            for i in [18 * 256 + 18, 17 * 256 + 36] {
                let tile = -1;
                cells[i] = tile;
                transforms[i] = 5;
                ui.invoke_edit(i as i64, tile, 5);
                live.invoke("edit", &[(i as i64).into(), tile.into(), 5i64.into()])?;
            }
        }
        if step == 5 {
            // Same dimensions, different row identities and offsets.
            cells.remove(1);
            transforms.remove(1);
            ui.invoke_remove_cell(1);
            live.invoke("remove-cell", &[1i64.into()])?;
        }
        if step == 7 {
            // A new level with the same atlas, clip and dimensions.
            cells.fill(3);
            transforms.fill(6);
            ui.set_cells(cells.clone());
            ui.set_flips(transforms.clone());
            live.set("cells", Value::IntList(cells.clone()))?;
            live.set("flips", Value::IntList(transforms.clone()))?;
        }
        ui.set_scroll_x(Length(x));
        ui.set_scroll_y(Length(y));
        live.set("scroll-x", Length(x).into())?;
        live.set("scroll-y", Length(y).into())?;
        let other_before = interpreted.display_batch_stats();
        let before = renderer.display_batch_stats();
        let frame = scene.render(&mut renderer)?;
        let after = renderer.display_batch_stats();
        assert!(
            frame == other.render(&mut interpreted)?,
            "backend mismatch {step}"
        );
        let mut snapshot = tile_map_ui::TileCameraProbe::new();
        snapshot.set_scroll_x(Length(x));
        snapshot.set_scroll_y(Length(y));
        snapshot.set_cells(cells.clone());
        snapshot.set_flips(transforms.clone());
        let mut cold = PreviewScene::new(Box::new(snapshot));
        let mut fresh = Renderer::with_device(device.clone())?;
        assert!(frame == cold.render(&mut fresh)?, "stale page {step}");
        if step == 1 {
            assert!(
                after.reused_tile_sources > before.reused_tile_sources,
                "no overlapping AOT tiles retained"
            );
            assert!(
                interpreted.display_batch_stats().reused_tile_sources
                    > other_before.reused_tile_sources,
                "no overlapping interpreter tiles retained"
            );
        }
        if step == 3 {
            assert_eq!(after.patched_tile_cells - before.patched_tile_cells, 1);
            assert_eq!(
                interpreted.display_batch_stats().patched_tile_cells
                    - other_before.patched_tile_cells,
                1
            );
        }
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}
