//! Standalone Studio uses the embedded catalog without linking a game executable.
#[cfg(feature = "aot_runfiles")]
mod quick;

fn main() -> Result<(), String> {
    #[cfg(feature = "aot_runfiles")]
    quick::install()?;
    #[cfg(feature = "aot_values")]
    xrack_game_editor::studio_ui::install_aot_values(studio_ui_values::VALUES)?;
    let profile = xrack_game_editor::GameProfile::new().map_err(|e| e.to_string())?;
    studio_app::run(profile, "empty")
}
