use entity_hangar_ui::EntityHangar;

fn main() -> Result<(), String> {
    xrack_platform_winit::run(EntityHangar::new())
}
