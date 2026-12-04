use dynamic_scene_attachment_ui::{ComposedPlacementDemo, DynamicSceneAttachmentDemo};

fn main() -> Result<(), String> {
    if std::env::args_os().skip(1).any(|arg| arg == "--composed") {
        return xrack_platform_winit::run(ComposedPlacementDemo::new());
    }
    xrack_platform_winit::run(DynamicSceneAttachmentDemo::new())
}
