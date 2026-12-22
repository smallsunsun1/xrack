use std::{
    fs,
    io::Cursor,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use outpost_traverse_ui::OutpostTraverse;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn await_streaming(
    ui: &OutpostTraverse,
    scene: &mut PreviewScene,
    renderer: &mut Renderer,
) -> TestResult {
    // Start the streaming deadline after the first frame has submitted the
    // requests. Cold software shader compilation can take longer than the I/O.
    scene.render_animated(renderer)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert_eq!(ui.get_import_errors(), 0, "{}", ui.get_load_error());
        if ui.get_waiting() == 0 && ui.get_player_ready() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("portable terrain did not finish streaming".into());
        }
        thread::sleep(Duration::from_millis(4));
        scene.render_animated(renderer)?;
    }
}

fn check_player_pixels(png: &[u8], ui: &OutpostTraverse) -> TestResult {
    let mut decoder = png::Decoder::new(Cursor::new(png)).read_info()?;
    let mut pixels = vec![0; 816 * 535 * 4];
    let frame = decoder.next_frame(&mut pixels)?;
    assert_eq!(
        (frame.width, frame.height, frame.color_type),
        (816, 535, png::ColorType::Rgba)
    );
    let player = ui.get_player();
    let world_x = (ui.get_sector_column() as f64 + 0.5) * 4.0;
    let world_z = (ui.get_sector_row() as f64 + 0.5) * 4.0;
    let x = (210.0 + (player.x - world_x) * 25.0).round() as usize;
    let y = (217.0 + (player.z - world_z) * 25.0).round() as usize;
    let marker = (y * 816 + x) * 4;
    assert_eq!(
        &pixels[marker..marker + 4],
        &[124, 195, 255, 255],
        "player marker at {x},{y}"
    );

    let mut visible_player = 0;
    for row in 79..355 {
        for column in 418..794 {
            let pixel = (row * 816 + column) * 4;
            let [red, green, blue] = [pixels[pixel], pixels[pixel + 1], pixels[pixel + 2]];
            if green > 135 && blue > 185 && blue.saturating_sub(red) > 55 {
                visible_player += 1;
            }
        }
    }
    assert!(
        visible_player > 10,
        "expected the player geometry in the spatial viewport"
    );
    Ok(())
}

#[test]
fn a_portable_aot_game_restores_and_renders_a_disk_save() -> TestResult {
    xrack_scene_import::install_mesh_importer();
    let directory = tempfile::tempdir()?;
    let save = directory.path().join("outpost.save.json");
    let executable = std::env::current_exe()?;
    let [ridge, basin] = outpost_host::asset_paths(&executable)?;
    let relocation = directory.path().join("Outpost Traverse");
    let assets = relocation.join("sector-assets");
    fs::create_dir_all(&assets)?;
    fs::copy(ridge, assets.join("ridge.gltf"))?;
    fs::copy(basin, assets.join("basin.gltf"))?;
    let portable = relocation.join("play_outpost_traverse");
    let [portable_ridge, portable_basin] = outpost_host::asset_paths(&portable)?;
    assert_eq!(portable_ridge, assets.canonicalize()?.join("ridge.gltf"));
    assert_eq!(portable_basin, assets.canonicalize()?.join("basin.gltf"));

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(device)?;
    let mut original = outpost_host::prepare(&executable, Some(save.clone()))?;
    assert!(original.invoke_go(0, 0, false));
    let weak = original.as_weak();
    let mut scene = PreviewScene::new(Box::new(original));
    let mut active = weak.upgrade().ok_or("original Outpost instance detached")?;
    await_streaming(&active, &mut scene, &mut renderer)?;
    assert!(active.invoke_toggle_hatch());
    assert!(active.invoke_walk_step(3.08, 0.0));
    assert_eq!(active.get_sector(), "1:0");
    assert!(active.invoke_save_world());
    assert!(save.is_file());
    let position = active.get_player();
    assert!(position.x > 4.0 && position.x < 4.2);
    drop(scene);
    drop(active);

    let restored = outpost_host::prepare(&portable, Some(save))?;
    let weak = restored.as_weak();
    let mut scene = PreviewScene::new(Box::new(restored));
    let mut active = weak.upgrade().ok_or("restored Outpost instance detached")?;
    await_streaming(&active, &mut scene, &mut renderer)?;
    assert_eq!(active.get_save_message(), "World restored");
    assert_eq!(active.get_sector(), "1:0");
    assert_eq!(active.get_imported(), 9);
    let restored_position = active.get_player();
    assert!((restored_position.x - position.x).abs() < 1e-5);
    assert!((restored_position.y - position.y).abs() < 1e-5);
    assert!((restored_position.z - position.z).abs() < 1e-5);
    let png = scene.render(&mut renderer)?;
    check_player_pixels(png, &active)?;
    if let Some(directory) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
        fs::write(PathBuf::from(directory).join("aot-restored.png"), png)?;
    }

    assert!(active.invoke_go(0, 0, true));
    await_streaming(&active, &mut scene, &mut renderer)?;
    assert!(active.get_hatch_open());
    let png = scene.render(&mut renderer)?;
    check_player_pixels(png, &active)?;
    if let Some(directory) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
        fs::write(PathBuf::from(directory).join("aot-restored-hatch.png"), png)?;
    }
    Ok(())
}
