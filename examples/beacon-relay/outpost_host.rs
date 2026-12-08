use outpost_traverse_ui::OutpostTraverse;
use runfiles::{Runfiles, rlocation};
use std::path::{Path, PathBuf};

pub fn asset_paths(executable: &Path) -> Result<[PathBuf; 2], String> {
    if let Some(directory) = executable
        .parent()
        .map(|parent| parent.join("sector-assets"))
        && directory.is_dir()
    {
        let directory = directory
            .canonicalize()
            .map_err(|error| error.to_string())?;
        return Ok([directory.join("ridge.gltf"), directory.join("basin.gltf")]);
    }

    let runfiles =
        Runfiles::create().map_err(|error| format!("Could not find Outpost assets: {error}"))?;
    let ridge = rlocation!(runfiles, env!("XRACK_OUTPOST_RIDGE"))
        .ok_or("Ridge sector asset is missing from Bazel runfiles")?;
    let basin = rlocation!(runfiles, env!("XRACK_OUTPOST_BASIN"))
        .ok_or("Basin sector asset is missing from Bazel runfiles")?;
    Ok([ridge, basin])
}

fn asset_source(path: PathBuf) -> Result<String, String> {
    path.into_os_string().into_string().map_err(|path| {
        format!(
            "Outpost asset paths must be UTF-8: {}",
            Path::new(&path).display()
        )
    })
}

pub fn prepare(executable: &Path, save_file: Option<PathBuf>) -> Result<OutpostTraverse, String> {
    let [ridge, basin] = asset_paths(executable)?;
    let mut ui = OutpostTraverse::new();
    ui.set_ridge_file(asset_source(ridge)?);
    ui.set_basin_file(asset_source(basin)?);
    if let Some(path) = save_file {
        let destination = path.clone();
        ui.on_store_save(
            move |tokens| match checkpoint_storage::write(&destination, &tokens) {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("{}: {error}", destination.display());
                    false
                }
            },
        );
        let load_at_start = path.is_file();
        ui.on_read_save(move || match checkpoint_storage::read(&path) {
            Ok(tokens) => tokens,
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                vec![String::new()]
            }
        });
        if load_at_start {
            ui.invoke_continue_world();
        }
    }
    Ok(ui)
}
