use pocket_port_ui::PocketPort;
use std::time::Instant;
use xrack_interpreter::Program;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};

#[test]
fn both_views_follow_transfer_and_restore_across_rooms() -> Result<(), Box<dyn std::error::Error>> {
    let path = "examples/beacon-relay/pocket-port.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("pocket-port.xr"), path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let app = PocketPort::new();
    let mut handle = app.as_weak().upgrade().ok_or("missing game")?;
    let live = program.create("PocketPort")?;
    let mut native = PreviewScene::new(Box::new(app));
    let mut dynamic = PreviewScene::new(Box::new(live.clone()));
    let mut a = Renderer::with_device(device.clone())?;
    let mut b = Renderer::with_device(device)?;
    native.set_simulation_paused(true);
    dynamic.set_simulation_paused(true);
    let now = Instant::now();
    let mut first: Option<Vec<u8>> = None;
    let mut charged: Option<Vec<u8>> = None;
    for (t, action) in [
        "start",
        "charge-cell",
        "lift",
        "ridge",
        "drop",
        "harbor",
        "ridge",
        "recall",
        "deploy",
        "retire-beacon",
        "respawn",
        "recall",
    ]
    .into_iter()
    .enumerate()
    {
        match action {
            "start" => handle.invoke_start(),
            "charge-cell" => assert!(handle.invoke_charge_cell()),
            "lift" => assert!(handle.invoke_lift()),
            "drop" => assert!(handle.invoke_drop()),
            "recall" => assert!(handle.invoke_recall()),
            "deploy" => assert!(handle.invoke_deploy("reserve".into(), "Beacon".into())),
            "retire-beacon" => assert!(handle.invoke_retire_beacon()),
            "respawn" => assert!(handle.invoke_respawn("reserve".into())),
            room => assert!(handle.invoke_travel(room.into())),
        }
        if matches!(action, "harbor" | "ridge") {
            live.invoke("travel", &[xrack_runtime::Value::String(action.into())])?;
        } else if action == "respawn" {
            let args = [xrack_runtime::Value::String("reserve".into())];
            assert_eq!(live.invoke(action, &args)?, Some(true.into()));
        } else if action == "deploy" {
            let args = ["reserve", "Beacon"].map(|v| xrack_runtime::Value::String(v.into()));
            assert_eq!(live.invoke(action, &args)?, Some(true.into()));
        } else {
            live.invoke(action, &[])?;
        }
        if action == "charge-cell" {
            handle.invoke_remember();
            live.invoke("remember", &[])?;
        }
        native.advance_at(&mut a, now);
        dynamic.advance_at(&mut b, now);
        let left = native.draw_prepared(&mut a)?.to_vec();
        let right = dynamic.draw_prepared(&mut b)?;
        assert!(left == right, "AOT and interpreter images differ at {t}");
        let mut decoder = png::Decoder::new(std::io::Cursor::new(left)).read_info()?;
        let mut pixels = vec![0; decoder.output_buffer_size().ok_or("invalid PNG size")?];
        let info = decoder.next_frame(&mut pixels)?;
        assert_eq!((info.width, info.height), (812, 478));
        let stride = info.line_size;
        let channels = stride / 812;
        if action == "charge-cell" {
            charged = Some(pixels.clone());
        }
        if let Some(reference) = &charged
            && matches!(action, "recall" | "deploy" | "retire-beacon" | "respawn")
        {
            for region in [18..334, 346..794] {
                let changed = (96..258).any(|y| {
                    let row =
                        y * stride + region.start * channels..y * stride + region.end * channels;
                    reference[row.clone()] != pixels[row]
                });
                assert_eq!(
                    changed,
                    matches!(action, "deploy" | "respawn"),
                    "{action} in {region:?}"
                );
            }
        }
        if let Some(ref initial) = first {
            for region in [18..334, 346..794] {
                assert!(
                    (96..258).any(|y| {
                        let row = y * stride + region.start * channels
                            ..y * stride + region.end * channels;
                        initial[row.clone()] != pixels[row]
                    }),
                    "missing motion in {region:?} at {t}"
                );
            }
        } else {
            first = Some(pixels);
        }
    }
    Ok(())
}
