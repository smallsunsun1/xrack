use stage_dispatch_ui::StageDispatch;

fn main() -> Result<(), String> {
    xrack_platform_winit::run(StageDispatch::new())
}
