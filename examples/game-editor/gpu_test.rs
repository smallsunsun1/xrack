use xrack_renderer_wgpu::{Renderer, preview::PreviewScene};
#[test]
fn scene_editor_renders_both_views() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!("studio-{}.tmj", std::process::id()));
    let (app, _scope) = studio::open(&path, &[])?;
    let weak = app.as_weak();
    let mut scene = PreviewScene::new(Box::new(app));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let a = scene.render(&mut renderer)?.to_vec();
    weak.upgrade().ok_or("released")?.set_preview(true);
    let b = scene.render(&mut renderer)?.to_vec();
    assert_ne!(a, b);
    if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::write(format!("{dir}/studio-2d.png"), a)?;
        std::fs::write(format!("{dir}/studio-3d.png"), b)?;
    }
    Ok(())
}
