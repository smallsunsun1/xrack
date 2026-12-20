//! Embedded samples owned by this executable. The engine supplies the
//! empty project and validates each populated project before publishing it.
use std::{fs, io, path::Path};
use xrack_assets::AssetDatabase;
use xrack_game::scenes::SceneCatalog;
use xrack_game_editor::ProjectTemplate;

pub const SAMPLES: &[ProjectTemplate] = &[
    ProjectTemplate {
        id: "patrol",
        populate: |dir, scenes, assets| populate(dir, scenes, assets, false),
    },
    ProjectTemplate {
        id: "arena",
        populate: |dir, scenes, assets| populate(dir, scenes, assets, true),
    },
];

#[cfg(test)]
pub fn create(output: &Path, name: &str) -> io::Result<()> {
    xrack_game_editor::GameProfile::new()?
        .with_project_templates(SAMPLES)?
        .create_project(output, name)
}

fn populate(
    output: &Path,
    catalog: &mut SceneCatalog,
    db: &mut AssetDatabase,
    arena: bool,
) -> io::Result<()> {
    fs::create_dir(output.join("assets"))?;
    fs::write(
        output.join("assets/beacon.obj"),
        include_bytes!("samples/beacon.obj"),
    )?;
    fs::write(
        output.join("assets/beacon.mtl"),
        include_bytes!("samples/beacon.mtl"),
    )?;
    db.register(
        "beacon.obj",
        "assets/beacon.obj".into(),
        ["assets/beacon.mtl".into()].into(),
    )?;
    fs::write(
        output.join("scene.xrscene"),
        include_bytes!("samples/patrol.xrscene"),
    )?;
    if arena {
        fs::write(
            output.join("assets/prism.gltf"),
            include_bytes!("samples/prism.gltf"),
        )?;
        db.register("prism.gltf", "assets/prism.gltf".into(), Default::default())?;
        fs::write(
            output.join("arena.xrscene"),
            include_bytes!("samples/arena.xrscene"),
        )?;
        let index = catalog.add("arena")?;
        catalog.set_entry(index)?;
    }
    Ok(())
}
