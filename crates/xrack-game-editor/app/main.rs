//! Standalone Studio has no sample or game-specific dependencies.
fn main() -> Result<(), String> {
    let profile = xrack_game_editor::GameProfile::new().map_err(|e| e.to_string())?;
    studio_app::run(profile, "empty")
}
