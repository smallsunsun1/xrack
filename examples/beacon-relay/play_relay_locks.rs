use relay_locks_ui::RelayLocks;

fn main() -> Result<(), String> {
    xrack_platform_winit::run(RelayLocks::new())
}
