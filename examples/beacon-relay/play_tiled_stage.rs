use stage_campaign_ui::{BranchingStageCampaignDemo, StageCampaignDemo};
use tiled_player_ui::{
    DoorTrial, ImportedMultiStage, ImportedStage, ImportedWeightedStage, PortalCrossing,
    PortalRelay,
};

fn main() -> Result<(), String> {
    match std::env::args_os().nth(1) {
        Some(mode) if mode == "--multi" => xrack_platform_winit::run(ImportedMultiStage::new()),
        Some(mode) if mode == "--portals" => xrack_platform_winit::run(PortalRelay::new()),
        Some(mode) if mode == "--campaign" => xrack_platform_winit::run(StageCampaignDemo::new()),
        Some(mode) if mode == "--branching-campaign" => {
            xrack_platform_winit::run(BranchingStageCampaignDemo::new())
        }
        Some(mode) if mode == "--portal-crossing" => {
            xrack_platform_winit::run(PortalCrossing::new())
        }
        Some(mode) if mode == "--save-file" => play_checkpoint_file(),
        Some(mode) if mode == "--doors" => xrack_platform_winit::run(DoorTrial::new()),
        Some(mode) if mode == "--weighted" => {
            xrack_platform_winit::run(ImportedWeightedStage::new())
        }
        _ => xrack_platform_winit::run(ImportedStage::new()),
    }
}

fn play_checkpoint_file() -> Result<(), String> {
    let path = checkpoint_storage::command_line_path("play_tiled_stage", "--save-file")?
        .ok_or_else(|| "Choose a checkpoint save path".to_owned())?;
    let mut ui = PortalCrossing::new();
    let destination = path.clone();
    ui.on_store_save(
        move |tokens| match checkpoint_storage::write(&destination, &tokens) {
            Ok(()) => true,
            Err(error) => {
                eprintln!("{}: {error}", destination.display());
                false
            }
        },
    );
    let existing = path.is_file();
    ui.on_read_save(move || match checkpoint_storage::read(&path) {
        Ok(tokens) => tokens,
        Err(error) => {
            eprintln!("{}: {error}", path.display());
            vec![String::new()]
        }
    });
    if existing {
        ui.invoke_continue_game();
    }
    xrack_platform_winit::run(ui)
}
