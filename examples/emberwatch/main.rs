#[cfg(xrack_bazel)]
use ember_ui::Emberwatch;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
#[cfg(not(xrack_bazel))]
xrack::include_modules!();

fn write(path: &Path, values: &[i64]) -> io::Result<()> {
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::other("Missing save folder"))?;
    fs::create_dir_all(folder)?;
    let mut tmp = tempfile::NamedTempFile::new_in(folder)?;
    tmp.write_all(&serde_json::to_vec(values)?)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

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
    if file.metadata().is_ok_and(|m| m.len() <= 1024)
        && let Ok(bytes) = fs::read(&file)
        && let Ok(values) = serde_json::from_slice::<Vec<i64>>(&bytes)
    {
        ui.set_checkpoint(values);
    }
    ui.on_store(move |data| write(&file, &data).is_ok());
    xrack::run(ui)
}
