use duo_relay_ui::DuoRelay;
use xrack_assets::{Raster, decode_png};
use xrack_interpreter::Program;
use xrack_layout::Point;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};

fn pixel(image: &Raster, x: usize, y: usize) -> &[u8] {
    let offset = (y * image.size[0] as usize + x) * 4;
    &image.rgba[offset..offset + 4]
}

#[test]
fn two_cameras_render_the_same_match_in_aot_and_interpreter()
-> Result<(), Box<dyn std::error::Error>> {
    let filename = "examples/beacon-relay/duo-relay.xr";
    let source = include_str!("duo-relay.xr");
    let preview = xrack_compiler::prepare_preview(source, filename, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, filename, None)?;
    let live = program.create("DuoRelay")?;
    let mut native = DuoRelay::new();
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    let weak = native.as_weak();
    let mut aot = PreviewScene::new(Box::new(native));
    let mut interpreter = PreviewScene::new(Box::new(live.clone()));
    let mut native = weak.upgrade().ok_or("rover demo detached")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    assert_eq!(aot.render(&mut gpu)?, interpreter.render(&mut other)?);

    native.invoke_toggle_sim_player(2);
    live.invoke("toggle-sim-player", &[2_i64.into()])?;
    native.invoke_toggle_drive(2);
    live.invoke("toggle-drive", &[2_i64.into()])?;
    native.invoke_advance(1.6);
    live.invoke("advance", &[1.6_f64.into()])?;
    native.invoke_toggle_drive(2);
    live.invoke("toggle-drive", &[2_i64.into()])?;
    assert_eq!(native.get_split_progress(), 1.0);
    assert_eq!(live.get("split-progress")?, 1.0_f64.into());
    let split_map = aot.render(&mut gpu)?;
    assert_eq!(split_map, interpreter.render(&mut other)?);
    assert_eq!(pixel(&decode_png(split_map)?, 360, 174), [16, 32, 44, 255]);

    for scene in [&mut aot, &mut interpreter] {
        scene.click(Point { x: 76.0, y: 433.0 });
    }
    assert!(native.get_spatial());
    let side_by_side = aot.render(&mut gpu)?.to_vec();
    assert_eq!(side_by_side, interpreter.render(&mut other)?);
    let spatial = decode_png(&side_by_side)?;
    let cyan = pixel(&spatial, 188, 167);
    let amber = pixel(&spatial, 531, 167);
    assert!(i32::from(cyan[2]) > i32::from(cyan[0]) + 45, "{cyan:?}");
    assert!(i32::from(amber[0]) > i32::from(amber[2]) + 45, "{amber:?}");

    for scene in [&mut aot, &mut interpreter] {
        scene.click(Point { x: 206.0, y: 433.0 });
    }
    let stacked = aot.render(&mut gpu)?;
    assert_eq!(stacked, interpreter.render(&mut other)?);
    assert_eq!(pixel(&decode_png(stacked)?, 390, 173), [16, 32, 44, 255]);
    assert_ne!(side_by_side, stacked);

    for scene in [&mut aot, &mut interpreter] {
        scene.click(Point { x: 328.0, y: 433.0 });
    }
    native.invoke_advance(0.5);
    live.invoke("advance", &[0.5_f64.into()])?;
    assert_eq!(native.get_split_progress(), 0.0);
    assert_eq!(live.get("split-progress")?, 0.0_f64.into());
    assert_eq!(native.get_player_two(), 2_147_483_602);
    assert_eq!(live.get("player-two")?, native.get_player_two().into());
    assert_eq!(aot.render(&mut gpu)?, interpreter.render(&mut other)?);
    assert_eq!(live.take_error(), None);
    Ok(())
}
