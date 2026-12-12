use rig_hangar_ui::RigHangar;

fn main() -> Result<(), String> {
    xrack_platform_winit::run(RigHangar::new())
}
