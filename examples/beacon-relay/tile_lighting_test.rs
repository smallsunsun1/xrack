use tile_fabric_ui::TileFabric;
use xrack_assets::decode_png;
use xrack_interpreter::{HostValue, Program};
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};

#[test]
fn a_moving_gate_changes_light_and_exploration_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    let source = "examples/beacon-relay/tile-fabric.xr";
    let compiled = xrack_compiler::prepare_preview(
        include_str!("tile-fabric.xr"),
        source,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&compiled.module, source, None)?;
    let live = program.create("TileFabric")?;
    let native = TileFabric::new();
    let weak = native.as_weak();
    let mut native_scene = PreviewScene::new(Box::new(native));
    let mut live_scene = PreviewScene::new(Box::new(live.clone()));
    let mut native = weak.upgrade().ok_or("missing AOT tile fabric")?;
    native.invoke_setup();
    live.invoke("setup", &[])?;
    native.set_lighting(true);
    live.set("lighting", true.into())?;

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut native_gpu = Renderer::with_device(device.clone())?;
    let mut live_gpu = Renderer::with_device(device)?;
    let mut pixels = || -> Result<(u16, u16), Box<dyn std::error::Error>> {
        let png = native_scene.render(&mut native_gpu)?;
        assert_eq!(png, live_scene.render(&mut live_gpu)?);
        let raster = decode_png(png)?;
        assert_eq!(raster.size, [780, 469]);
        let lightness = |x: usize, y: usize| {
            let index = (y * 780 + x) * 4;
            raster.rgba[index..index + 3]
                .iter()
                .map(|&byte| u16::from(byte))
                .sum::<u16>()
        };
        // The far sample is behind the gate. The near one receives both lights.
        Ok((lightness(251, 200), lightness(128, 169)))
    };
    assert!(native.get_beacon_visible());
    assert_eq!(live.get("beacon-visible")?, true.into());
    let open = pixels()?;
    native.invoke_edit(17, true);
    live.invoke("edit", &[17_i64.into(), true.into()])?;
    assert!(!native.get_beacon_visible());
    assert_eq!(live.get("beacon-visible")?, false.into());
    let closed = pixels()?;
    assert!(open.0 > closed.0 + 10, "{open:?}, {closed:?}");
    assert_eq!(open.1, closed.1);
    native.invoke_edit(17, false);
    live.invoke("edit", &[17_i64.into(), false.into()])?;
    assert_eq!(pixels()?, open);

    native.set_lighting(false);
    live.set("lighting", false.into())?;
    native.invoke_edit(17, true);
    live.invoke("edit", &[17_i64.into(), true.into()])?;
    native.invoke_set_fog(true);
    live.invoke("set-fog", &[true.into()])?;
    assert!(native.get_camera_visible());
    assert_eq!(live.get("camera-visible")?, true.into());
    assert_eq!(native.get_beacon_sight(), "Unexplored");
    assert_eq!(
        live.get("beacon-sight")?,
        HostValue::String("Unexplored".into())
    );
    let hidden = pixels()?.0;

    native.invoke_edit(17, false);
    live.invoke("edit", &[17_i64.into(), false.into()])?;
    assert_eq!(native.get_beacon_sight(), "In view");
    assert_eq!(
        live.get("beacon-sight")?,
        HostValue::String("In view".into())
    );
    let visible = pixels()?.0;
    let saved = native.invoke_save_exploration().snapshot();
    assert_eq!(
        live.invoke("save-exploration", &[])?,
        Some(HostValue::StringList(saved.clone()))
    );
    assert!(saved.iter().any(|cell| cell == "18"));

    native.invoke_edit(17, true);
    live.invoke("edit", &[17_i64.into(), true.into()])?;
    assert_eq!(native.get_beacon_sight(), "Remembered");
    assert_eq!(
        live.get("beacon-sight")?,
        HostValue::String("Remembered".into())
    );
    let remembered = pixels()?.0;
    assert!(
        hidden + 10 < remembered && remembered + 10 < visible,
        "{hidden}, {remembered}, {visible}"
    );

    let mut malformed = saved.clone();
    malformed[1] = "unrelated-map".into();
    assert!(!native.invoke_load_exploration(malformed.clone().into()));
    assert_eq!(
        live.invoke("load-exploration", &[HostValue::StringList(malformed)])?,
        Some(false.into())
    );
    assert_eq!(pixels()?.0, remembered);

    assert!(native.invoke_load_exploration(saved.clone().into()));
    assert_eq!(
        live.invoke("load-exploration", &[HostValue::StringList(saved)])?,
        Some(true.into())
    );
    assert_eq!(native.get_beacon_sight(), "Remembered");
    assert_eq!(pixels()?.0, remembered);
    assert_eq!(live.take_error(), None);
    Ok(())
}
