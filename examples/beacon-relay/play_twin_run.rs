use twin_run_ui::TwinRun;

fn main() -> Result<(), String> {
    xrack_platform_winit::run(TwinRun::new())
}
