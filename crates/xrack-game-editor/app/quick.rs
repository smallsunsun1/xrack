//! Load only the literal pool emitted for this executable. There is no
//! code loader or interpreter involved in constructing the AOT window.
use runfiles::{Runfiles, rlocation};

// Export the exact UI types linked into this host for the cross-library test.
pub use xrack_game_editor::studio_ui;

pub fn run(
    table: &str,
    libraries: &'static [&'static str],
    metadata: &[(&'static str, &[u8])],
) -> Result<(), String> {
    const VALUES: &str = "studio-values.json";
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let path = if exe.file_stem().is_some_and(|s| s == "xrack-player") {
        exe.with_file_name(VALUES)
    } else {
        let files = Runfiles::create().map_err(|e| e.to_string())?;
        rlocation!(files, table).ok_or("Missing Studio values in Bazel runfiles")?
    };
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let values =
        serde_json::from_slice(&bytes).map_err(|e| format!("Invalid Studio value table: {e}"))?;
    studio_ui::install_aot_data(values)?;
    let mut files = metadata.to_vec();
    files.push((VALUES, bytes.as_slice()));
    xrack_game_editor::register_player_runtime(libraries, &files)?;
    let profile = xrack_game_editor::GameProfile::new().map_err(|e| e.to_string())?;
    studio_app::run(profile, "empty")
}
