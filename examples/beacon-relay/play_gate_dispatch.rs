fn main() -> Result<(), String> {
    xrack_platform_winit::run(gate_dispatch_ui::GateDispatch::new())
}
