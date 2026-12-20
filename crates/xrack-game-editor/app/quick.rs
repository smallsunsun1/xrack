//! Load only the literal pool emitted for this executable. There is no
//! code loader or interpreter involved in constructing the AOT window.
use runfiles::{Runfiles, rlocation};

pub(super) fn install() -> Result<(), String> {
    let files = Runfiles::create().map_err(|e| e.to_string())?;
    let path = rlocation!(files, env!("STUDIO_AOT_TABLE"))
        .ok_or("Missing Studio values in Bazel runfiles")?;
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let values =
        serde_json::from_slice(&bytes).map_err(|e| format!("Invalid Studio value table: {e}"))?;
    xrack_game_editor::studio_ui::install_aot_data(values).map_err(str::to_owned)
}
