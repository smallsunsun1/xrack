//! Bounded, project-relative script resolution for every native host.
use super::{ActorSource, NAME, source, source::Projection};
use crate::{invalid, play};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};
use xrack_game::map::WorldMap;
fn valid(name: &str) -> io::Result<()> {
    if !name
        .strip_prefix("scripts/")
        .and_then(|s| s.strip_suffix(".xr"))
        .is_some_and(|stem| {
            (1..=64).contains(&stem.len())
                && stem
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
    {
        return Err(invalid("Use scripts/Name.xr inside this project"));
    }
    Ok(())
}
pub(crate) fn path(root: &Path, name: &str, create: bool) -> io::Result<PathBuf> {
    valid(name)?;
    let dir = root.join("scripts");
    if create && !dir.try_exists()? {
        fs::create_dir(&dir)?;
    }
    if !dir.symlink_metadata()?.is_dir() || dir.canonicalize()? != dir {
        return Err(invalid("Expected a local scripts folder"));
    }
    Ok(root.join(name))
}
pub(crate) fn read(file: &Path) -> io::Result<String> {
    let meta = file.symlink_metadata()?;
    if !meta.is_file() || meta.len() > source::LIMIT as u64 {
        return Err(invalid("Expected a regular .xr file up to 32 KiB"));
    }
    let mut data = String::new();
    fs::File::open(file)?
        .take(source::LIMIT as u64 + 1)
        .read_to_string(&mut data)?;
    if data.len() > source::LIMIT {
        return Err(invalid("Script exceeds 32 KiB"));
    }
    Ok(data)
}
pub(crate) fn linked(map: &WorldMap) -> impl Iterator<Item = (u32, ActorSource)> + '_ {
    map.objects.iter().filter_map(|p| {
        let raw = map.scene.components(p.id)?.get(NAME)?.get("shared")?;
        raw.starts_with("scripts/")
            .then(|| play::read::<ActorSource>(map, p.id, NAME).map(|a| (p.id, a)))?
    })
}
pub(crate) fn groups(map: &WorldMap) -> io::Result<BTreeMap<String, String>> {
    let mut all = BTreeMap::new();
    for (_, actor) in linked(map) {
        valid(&actor.shared)?;
        if !actor.blueprint.is_empty()
            || all
                .entry(actor.shared)
                .or_insert_with(|| actor.source.clone())
                != &actor.source
        {
            return Err(invalid("Inconsistent file-backed blueprint instances"));
        }
    }
    Ok(all)
}
/// A workspace can supply source files on the initial, explicitly selected
/// project open. Older readers must never reserialize an unknown schema.
pub(crate) fn materialize(root: &Path, bytes: Vec<u8>) -> io::Result<Vec<u8>> {
    let Ok(mut map) = WorldMap::from_tiled(&bytes) else {
        return Ok(bytes);
    };
    if !groups(&map)?.is_empty()
        && serde_json::from_slice::<serde_json::Value>(&bytes)?
            != serde_json::from_slice::<serde_json::Value>(&map.to_tiled()?)?
    {
        return Err(invalid("Cannot link scripts to a newer scene schema"));
    }
    update_sources(root, bytes, &mut map, WorldMap::to_tiled)
}

pub(crate) fn materialize_scene(root: &Path, bytes: Vec<u8>) -> io::Result<Vec<u8>> {
    let mut map = WorldMap::from_scene(&bytes)?;
    update_sources(root, bytes, &mut map, WorldMap::to_scene)
}

fn update_sources(
    root: &Path,
    bytes: Vec<u8>,
    map: &mut WorldMap,
    encode: fn(&WorldMap) -> io::Result<Vec<u8>>,
) -> io::Result<Vec<u8>> {
    let groups = groups(map)?;
    if groups.is_empty() {
        return Ok(bytes);
    }
    for (name, local) in groups {
        let source_error =
            |error: io::Error| io::Error::new(error.kind(), format!("{name}: {error}"));
        let text = path(root, &name, false)
            .and_then(|file| read(&file))
            .map_err(source_error)?;
        if text == local {
            continue;
        }
        Projection::parse(&text).map_err(source_error)?;
        for id in members(map, &name) {
            let mut data = map
                .scene
                .components(id)
                .cloned()
                .ok_or_else(|| invalid("Missing script"))?;
            data.get_mut(NAME)
                .ok_or_else(|| invalid("Missing script"))?
                .insert("source".into(), text.clone());
            map.set_components(id, data)?;
        }
    }
    encode(map)
}

pub(crate) fn members(map: &WorldMap, name: &str) -> Vec<u32> {
    linked(map)
        .filter_map(|(id, s)| (s.shared == name).then_some(id))
        .collect()
}
