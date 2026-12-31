//! Standalone Studio uses the embedded catalog without linking a game executable.

fn main() -> Result<(), String> {
    #[cfg(xrack_windows_allocator)]
    xrack_game_editor::register_player_runtime(
        xrack_windows_allocator::PLAYER_LIBRARIES,
        &[xrack_windows_allocator::PLAYER_NOTICE],
    )?;
    #[cfg(feature = "aot_values")]
    studio_ui_mounts::install()?;
    #[cfg(feature = "aot_values")]
    xrack_game_editor::studio_ui::install_aot_values(studio_ui_values::VALUES)?;
    let profile = xrack_game_editor::GameProfile::new().map_err(|e| e.to_string())?;
    studio_app::run(profile, "empty")
}
