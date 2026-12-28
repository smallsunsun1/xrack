//! Exact backend parity plus independent pixels for light transport, masks and particles.
use effects_probe_ui::EffectsProbe;
use xrack_interpreter::Program;
use xrack_renderer_wgpu::{RenderDevice, Renderer, preview::PreviewScene};
use xrack_runtime::Value;
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn at(image: &[u8], x: usize, y: usize) -> [u8; 3] {
    let i = (y * 192 + x) * 4;
    [image[i], image[i + 1], image[i + 2]]
}

#[test]
fn sprite_lighting_uses_linear_color_independent_masks_and_straight_alpha() -> TestResult {
    const FILE: &str = "examples/beacon-relay/effects-probe.xr";
    let fixture = xrack_compiler::prepare_preview(
        include_str!("effects-probe.xr"),
        FILE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&fixture.module, FILE, None)?;
    let live = program.create("EffectsProbe")?;
    let native = EffectsProbe::new();
    let weak = native.as_weak();
    let mut a = PreviewScene::new(Box::new(native));
    let mut b = PreviewScene::new(Box::new(live.clone()));
    let mut native = weak.upgrade().ok_or("detached probe")?;
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut left = Renderer::with_device(gpu.clone())?;
    let mut right = Renderer::with_device(gpu)?;
    let mut frame = |mode: i64, step: f64| -> TestResult<Vec<u8>> {
        native.set_mode(mode);
        live.set("mode", Value::Int(mode))?;
        if step == 0. {
            native.invoke_spray();
            live.invoke("spray", &[])?;
        }
        if step > 0. {
            native.invoke_step(step);
            live.invoke("step", &[step.into()])?;
        }
        let bytes = a.render(&mut left)?;
        assert!(
            bytes == b.render(&mut right)?,
            "different renderer output for mode {mode}, step {step}"
        );
        assert_eq!(live.take_error(), None);
        if let Some(dir) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
            let name = format!("lit-{mode}-{}.png", (step * 1000.) as i32);
            std::fs::write(std::path::PathBuf::from(dir).join(name), bytes)?;
        }
        let image = xrack_assets::decode_png(bytes)?;
        assert_eq!(image.rgba.len(), 192 * 144 * 4);
        Ok(image.rgba.to_vec())
    };
    let base = frame(0, -1.)?;
    let shadow = frame(1, -1.)?;
    let beam = frame(2, -1.)?;
    let normal = frame(3, -1.)?;
    let metal = frame(4, -1.)?;
    let luminous = frame(5, -1.)?;
    let two = frame(6, -1.)?;
    let invalid = frame(9, -1.)?;
    let west = frame(10, -1.)?;
    let east = frame(11, -1.)?;
    assert!(at(&west, 48, 48)[0] > 80 && at(&west, 80, 48)[0] < 5);
    assert!(at(&east, 112, 48)[0] > 80 && at(&east, 144, 48)[0] < 5);
    assert_eq!(at(&west, 48, 48), at(&east, 112, 48));
    for img in [
        &base, &shadow, &beam, &normal, &metal, &luminous, &two, &invalid,
    ] {
        assert_eq!(at(img, 2, 2), [7, 15, 25], "transparent border");
    }
    assert!(at(&base, 64, 48)[0] > 80);
    assert_eq!(at(&shadow, 64, 48), at(&base, 64, 48));
    assert!(at(&shadow, 128, 48)[0] < 5);
    assert!(at(&beam, 64, 48)[0] < 5);
    assert_eq!(at(&beam, 128, 48), at(&base, 128, 48));
    assert!(at(&normal, 64, 48)[0] > at(&normal, 128, 48)[0].saturating_add(30));
    assert!(at(&metal, 64, 48)[0] < at(&base, 64, 48)[0]);
    assert!(at(&luminous, 96, 48)[1] > 220 && at(&luminous, 64, 48) == [0; 3]);
    assert!(at(&two, 128, 48)[2] > at(&base, 128, 48)[2].saturating_add(15));
    assert_eq!(at(&invalid, 96, 48), [0; 3]);
    let start = frame(0, 0.)?;
    let mid = frame(0, 0.5)?;
    let end = frame(0, 0.5)?;
    let energy = |data: &[u8], channel: usize| -> usize {
        (98..139)
            .map(|y| (52..123).filter(|&x| at(data, x, y)[channel] > 60).count())
            .sum()
    };
    assert!(energy(&start, 0) > 4);
    assert!(energy(&mid, 1) > 12);
    assert_eq!(energy(&end, 1), 0);
    Ok(())
}
