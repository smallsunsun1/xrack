use clap::Parser;
use std::path::PathBuf;

#[derive(Parser)]
struct Options {
    /// A Tiled point map. A new file is created only on Save.
    #[arg(long)]
    map: Option<PathBuf>,
    /// Local model to import under its filename. Repeat for multiple models.
    #[arg(long = "asset")]
    assets: Vec<PathBuf>,
}
fn main() -> Result<(), String> {
    let options = Options::parse();
    let path = options.map.unwrap_or_else(|| {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_default()
            .join("xrack-level.tmj")
    });
    let (ui, _scope) = studio::open(&path, &options.assets).map_err(|e| e.to_string())?;
    xrack_platform_winit::run(ui)
}
