#[cfg(xrack_bazel)]
use ember_ui::Emberwatch;
use std::path::PathBuf;
#[cfg(not(xrack_bazel))]
xrack::include_modules!();

mod saves;
mod simulation;
fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        return simulation::run(&args).map_err(|e| e.to_string());
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .ok_or("Cannot locate user profile")?;
    let file = PathBuf::from(home)
        .join(".emberwatch")
        .join("checkpoint.json");
    let mut ui = Emberwatch::new();
    saves::connect(&mut ui, file);
    xrack::run(ui)
}
