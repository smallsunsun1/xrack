fn main() -> Result<(), String> {
    xrack_platform_winit::run(relay_circuit_ui::RelayCircuit::new())
}
