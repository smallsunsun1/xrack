use tiled_player_ui::{ImportedMultiStage, ImportedStage, ImportedWeightedStage};

fn main() -> Result<(), String> {
    match std::env::args_os().nth(1) {
        Some(mode) if mode == "--multi" => xrack_platform_winit::run(ImportedMultiStage::new()),
        Some(mode) if mode == "--weighted" => {
            xrack_platform_winit::run(ImportedWeightedStage::new())
        }
        _ => xrack_platform_winit::run(ImportedStage::new()),
    }
}
