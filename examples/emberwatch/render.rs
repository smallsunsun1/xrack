use ember_ui::Emberwatch;
use xrack_interpreter::Program;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};
use xrack_runtime::Value;
#[test]
fn third_person_and_vault_pixels_match() -> Result<(), Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview_with_ui_modules(
        include_str!("game.xr"),
        "examples/emberwatch/game.xr",
        Default::default(),
        Some(std::path::Path::new("crates/xrack/ui")),
    )?;
    let live = Program::from_module_with_file_resources(
        &preview.module,
        "examples/emberwatch/game.xr",
        None,
    )?
    .0
    .create("Emberwatch")?;
    let mut native = Emberwatch::new();
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    let weak = native.as_weak();
    let mut scene = PreviewScene::new(Box::new(native));
    let mut dynamic = PreviewScene::new(Box::new(live.clone()));
    let mut ui = weak.upgrade().ok_or("Detached")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut ra = Renderer::with_device(device.clone())?;
    let mut rb = Renderer::with_device(device)?;
    let mut previous = vec![];
    let hand =
        |preview: &PreviewScene| -> Result<xrack_runtime::Point3D, Box<dyn std::error::Error>> {
            let (frame, _, _) = preview.inspect_frame().ok_or("missing frame")?;
            let view = frame
                .children
                .iter()
                .find(|v| v.element_id() == Some("world"))
                .ok_or("missing world")?;
            let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                view.properties.get("model")
            else {
                return Err("missing scene".into());
            };
            model
                .map_position("hero/blade", "", xrack_runtime::Point3D::default())
                .ok_or_else(|| "missing BladeGrip attachment".into())
        };
    let mut previous_hand = xrack_runtime::Point3D::default();
    for phase in 0..9 {
        if phase == 1 {
            ui.invoke_enter();
            live.invoke("enter", &[])?;
            for _ in 0..10 {
                ui.invoke_advance(1, -1, 0);
                live.invoke("advance", &[Value::Int(1), Value::Int(-1), Value::Int(0)])?;
            }
        }
        if phase == 2 {
            let saved = vec![1, 2, 8, 75, 1, 1, 2];
            ui.set_checkpoint(saved.clone());
            live.set("checkpoint", Value::IntList(saved))?;
            assert!(ui.invoke_resume());
            live.invoke("resume", &[])?;
            ui.invoke_enter();
            live.invoke("enter", &[])?;
        }
        if phase >= 3 {
            let (ticks, action) = match phase {
                3 => (1, 1),
                4 => (3, 0),
                5 => (2, 2),
                6 => (60, 0),
                7 => (1, 3),
                _ => (1, 1),
            };
            for _ in 0..ticks {
                if phase == 6 && ui.get_windup() > 0 {
                    break;
                }
                ui.invoke_advance(0, 0, action);
                live.invoke(
                    "advance",
                    &[Value::Int(0), Value::Int(0), Value::Int(action)],
                )?;
            }
        }
        match phase {
            6 => assert_eq!(ui.get_enemy_clip(), "Threat"),
            7 => assert_eq!(ui.get_hero_clip(), "Channel"),
            8 => {
                assert_eq!(ui.get_enemy_clip(), "Flinch");
                assert_eq!(ui.get_dealt(), 13);
            }
            _ => {}
        }
        let pixels = scene.render(&mut ra)?.to_vec();
        assert!(
            pixels == dynamic.render(&mut rb)?,
            "frame {phase} backend mismatch"
        );
        let current = hand(&scene)?;
        assert_eq!(current, hand(&dynamic)?);
        if phase == 3 || phase == 4 {
            let delta = (current.x - previous_hand.x)
                .hypot(current.y - previous_hand.y)
                .hypot(current.z - previous_hand.z);
            assert!(
                delta > 0.05,
                "Blade grip stayed at {current:?} in phase {phase}"
            );
        }
        previous_hand = current;
        assert!(pixels != previous);
        if let Some(dir) = std::env::var_os("EMBERWATCH_CAPTURE") {
            std::fs::write(
                std::path::Path::new(&dir).join(format!("ember-{phase}.png")),
                &pixels,
            )?;
        }
        previous = pixels;
    }
    Ok(())
}
