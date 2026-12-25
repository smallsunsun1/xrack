use ember_ui::Emberwatch;
use xrack_interpreter::Program;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};
use xrack_runtime::Value;
#[test]
fn third_person_and_vault_pixels_match() -> Result<(), Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("game.xr"),
        "examples/emberwatch/game.xr",
        Default::default(),
    )?;
    let live = Program::from_module(&preview.module)?.create("Emberwatch")?;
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
    for phase in 0..3 {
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
        let pixels = scene.render(&mut ra)?.to_vec();
        assert!(
            pixels == dynamic.render(&mut rb)?,
            "frame {phase} backend mismatch"
        );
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
