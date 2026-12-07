fn main() -> Result<(), String> {
    xrack_platform_winit::run(servo_lock_ui::ServoLock::new())
}
