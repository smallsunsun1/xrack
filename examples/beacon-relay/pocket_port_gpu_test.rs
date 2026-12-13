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
        "platform",
        "recall",
        "jump",
        "land",
        "recall",
        "link-cell",
        "slide-arm",
        "recall",
        "crew",
        "crew",
        "crew",
        "leave-range",
        "recall",
        "rotate",
        "scale",
        "recall",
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
            "platform" => {
                assert!(handle.invoke_move_platform(1.5));
                for _ in 0..48 {
                    assert!(handle.invoke_simulate());
                }
                assert!(handle.get_travel_height() > 1.3);
            }
            "jump" => {
                assert!(handle.invoke_jump());
                for _ in 0..12 {
                    assert!(handle.invoke_simulate());
                }
                assert!(handle.get_airborne() && handle.get_rising());
            }
            "land" => {
                for _ in 12..59 {
                    assert!(handle.invoke_simulate());
                }
                assert!(handle.get_landed() && handle.get_contact_active());
            }
            "link-cell" => assert!(handle.invoke_link_cell(true)),
            "slide-arm" => assert!(handle.invoke_slide_arm()),
            "crew" => assert!(handle.invoke_shift_crew(0.5)),
            "leave-range" => assert!(handle.invoke_shift_crew(-0.5)),
            "rotate" => assert!(handle.invoke_adjust_battery(38., 1.)),
            "scale" => assert!(handle.invoke_adjust_battery(0., 1.7)),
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
        } else if action == "platform" {
            assert_eq!(
                live.invoke("move-platform", &[xrack_runtime::Value::Float(1.5)])?,
                Some(true.into())
            );
            for _ in 0..48 {
                assert_eq!(live.invoke("simulate", &[])?, Some(true.into()));
            }
            assert_eq!(
                live.get("travel-height")?,
                xrack_runtime::Value::Float(handle.get_travel_height())
            );
        } else if action == "jump" {
            assert_eq!(live.invoke("jump", &[])?, Some(true.into()));
            for _ in 0..12 {
                assert_eq!(live.invoke("simulate", &[])?, Some(true.into()));
            }
            assert_eq!(
                live.get("crew-y")?,
                xrack_runtime::Value::Float(handle.get_crew_y())
            );
        } else if action == "land" {
            for _ in 12..59 {
                assert_eq!(live.invoke("simulate", &[])?, Some(true.into()));
            }
            assert_eq!(
                live.get("landing-impulse")?,
                xrack_runtime::Value::Float(handle.get_landing_impulse())
            );
        } else if action == "link-cell" {
            assert_eq!(live.invoke(action, &[true.into()])?, Some(true.into()));
        } else if matches!(action, "crew" | "leave-range") {
            let delta = if action == "crew" { 0.5 } else { -0.5 };
            assert_eq!(
                live.invoke("shift-crew", &[xrack_runtime::Value::Float(delta)])?,
                Some(true.into())
            );
        } else if matches!(action, "rotate" | "scale") {
            let args = if action == "rotate" {
                [38., 1.]
            } else {
                [0., 1.7]
            };
            assert_eq!(
                live.invoke("adjust-battery", &args.map(xrack_runtime::Value::Float))?,
                Some(true.into())
            );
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
        if action == "platform" {
            let before = charged.as_ref().ok_or("missing lower level")?;
            // Both samples are inside the moving plate, away from labels.
            for area in [276..320, 731..773] {
                let changed = (115..219)
                    .filter(|y| {
                        let span =
                            y * stride + area.start * channels..y * stride + area.end * channels;
                        before[span.clone()] != pixels[span]
                    })
                    .count();
                assert!(changed >= 5, "lift did not move in {area:?}");
            }
        }
        if action == "land" {
            let before = charged.as_ref().ok_or("no resting frame")?;
            assert!(
                (231..258).any(|y| {
                    let label = y * stride + 29 * channels..y * stride + 300 * channels;
                    pixels[label.clone()] != before[label]
                }),
                "missing landing readout"
            );
        }
        if let Some(reference) = &charged
            && matches!(action, "crew" | "leave-range")
        {
            let inside = handle.get_crew_x() == 1.5;
            assert_eq!(handle.get_map_contact(), inside);
            assert_eq!(handle.get_scene_contact(), inside);
            // Sample the stationary post in each view, away from the moving
            // courier and the scene's status text. Both should light up on
            // entry and return to the exact idle color on exit.
            for (x, y) in [(256, 179), (700, 225)] {
                let start = stride * y + channels * x;
                assert_eq!(
                    reference[start..start + 3] != pixels[start..start + 3],
                    inside,
                    "beacon at {x},{y} after step {t}"
                );
            }
        }
        if let Some(reference) = &charged
            && matches!(
                action,
                "recall"
                    | "deploy"
                    | "retire-beacon"
                    | "respawn"
                    | "rotate"
                    | "scale"
                    | "crew"
                    | "jump"
                    | "link-cell"
                    | "slide-arm"
            )
        {
            for region in [18..334, 346..794] {
                let changed = (110..258).any(|y| {
                    let row =
                        y * stride + region.start * channels..y * stride + region.end * channels;
                    reference[row.clone()] != pixels[row]
                });
                assert_eq!(
                    changed,
                    matches!(
                        action,
                        "deploy" | "respawn" | "rotate" | "scale" | "crew" | "jump" | "slide-arm"
                    ),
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
