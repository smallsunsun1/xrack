fn main() -> Result<(), String> {
    let arguments: Vec<_> = std::env::args_os().collect();
    if arguments.iter().any(|arg| arg == "--constants") {
        xrack_platform_winit::run(capture_data_outputs_ui::CaptureShaderConstantsDemo::new())
    } else if arguments.iter().any(|arg| arg == "--primary") {
        xrack_platform_winit::run(capture_data_outputs_ui::CaptureNamedPrimaryDemo::new())
    } else if arguments.iter().any(|arg| arg == "--published") {
        xrack_platform_winit::run(capture_data_outputs_ui::CaptureNamedPublicationDemo::new())
    } else if arguments.iter().any(|arg| arg == "--named") {
        xrack_platform_winit::run(capture_data_outputs_ui::CaptureNamedOutputsDemo::new())
    } else {
        xrack_platform_winit::run(capture_data_outputs_ui::CaptureDataOutputsDemo::new())
    }
}
