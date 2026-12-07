fn main() -> Result<(), String> {
    xrack_platform_winit::run(reactor_circuit_ui::ReactorCircuit::new())
}
