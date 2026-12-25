//! Compact, atomic checkpoints shared by desktop and native mobile hosts.
use super::Emberwatch;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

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

pub fn connect(ui: &mut Emberwatch, file: PathBuf) {
    if file.metadata().is_ok_and(|m| m.len() <= 1024)
        && let Ok(bytes) = fs::read(&file)
        && let Ok(values) = serde_json::from_slice::<Vec<i64>>(&bytes)
    {
        ui.set_checkpoint(values);
    }
    ui.on_store(move |data| write(&file, &data).is_ok());
}
