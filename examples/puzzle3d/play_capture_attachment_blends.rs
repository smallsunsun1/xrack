fn main() -> Result<(), String> {
    if std::env::args_os().any(|arg| arg == "--named") {
        xrack_platform_winit::run(capture_attachment_blends_ui::CaptureNamedBlendDemo::new())
    } else {
        xrack_platform_winit::run(capture_attachment_blends_ui::CaptureAttachmentBlendDemo::new())
    }
}
