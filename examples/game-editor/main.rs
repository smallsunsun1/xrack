//! Sample distribution with the Arena and Patrol starters and a trusted native module.
mod projects;

fn main() -> Result<(), String> {
    let profile = xrack_game_editor::GameProfile::new()
        .and_then(|game| game.with_project_templates(projects::SAMPLES))
        .and_then(|game| {
            game.allow_mobile::<rotor::RotorModule>(
                "//examples/game-editor:rotor",
                "rotor::RotorModule",
            )
        })
        .map_err(|e| e.to_string())?;
    studio_app::run(profile, "arena")
}
