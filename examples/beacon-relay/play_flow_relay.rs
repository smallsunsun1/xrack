fn main() -> Result<(), String> {
    xrack_platform_winit::run(flow_relay_ui::FlowRelay::new())
}
