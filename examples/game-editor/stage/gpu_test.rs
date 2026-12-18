use xrack::{layout::Interaction, renderer::Renderer};
use xrack_testing::{Size, UiDriver};

#[test]
fn actual_shader_playback_and_district() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let (mut panel, _scope) = stage_tools::open(dir.path())?;
    panel.set_status("Preview project".into());
    let mut ui = UiDriver::headless(panel, Size::new(1120., 740.));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut shot =
        |root: &xrack::Node| renderer.snapshot(root, 1120, 740, 1., &Interaction::default());
    let a = shot(ui.scene())?;
    ui.click("pattern");
    let b = shot(ui.scene())?;
    ui.click("toggle");
    ui.advance_frame(std::time::Duration::from_millis(250));
    ui.advance_frame(std::time::Duration::from_millis(500));
    let c = shot(ui.scene())?;
    ui.click("city-mode");
    let city = shot(ui.scene())?;
    ui.click("toggle");
    ui.click("publish");
    ui.click("loaded-mode");
    for _ in 0..150 {
        ui.advance_frame(std::time::Duration::from_millis(20));
        if !ui.component().get_loading() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(
        ui.component().get_compiled(),
        "{}",
        ui.component().get_status()
    );
    assert_eq!(ui.component().get_cell_extensions().len(), 2);
    let baked = shot(ui.scene())?;
    ui.click("city-mode");
    assert!(ui.component().get_cell_extensions().is_empty());
    let diff = |x: &[u8], y: &[u8]| {
        (130..450)
            .map(|row| {
                let start = (row * 1120 + 120) * 4;
                x[start..start + 2250]
                    .iter()
                    .zip(&y[start..start + 2250])
                    .filter(|(x, y)| x != y)
                    .count()
            })
            .sum::<usize>()
    };
    if let Some(dir) = std::env::var_os("XRACK_STAGE_SHOTS") {
        let out = std::path::PathBuf::from(dir);
        for (image, name) in [
            (&a, "surface"),
            (&b, "stripes"),
            (&c, "playing"),
            (&city, "district"),
            (&baked, "loaded"),
        ] {
            image.save_png(out.join(format!("{name}.png")))?;
        }
    }
    assert!(diff(&a.rgba, &b.rgba) > 500);
    assert!(diff(&b.rgba, &c.rgba) > 500);
    assert!(diff(&c.rgba, &city.rgba) > 10000);
    assert!(diff(&city.rgba, &baked.rgba) > 1000);
    Ok(())
}
