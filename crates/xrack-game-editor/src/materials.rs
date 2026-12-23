use super::play;
#[cfg(target_arch = "wasm32")]
use std::io;
#[cfg(not(target_arch = "wasm32"))]
use std::{
    io::{self, Read, Write},
    path::Path,
};
#[cfg(not(target_arch = "wasm32"))]
use xrack_ecs::{Fields, Inspection, Reflect};
use xrack_game::{
    graph::{MaterialGraph, MaterialInstance},
    map::WorldMap,
};
pub fn instance(map: &WorldMap, id: u32) -> Option<MaterialInstance> {
    play::read(map, id, "MaterialInstance")
}
pub fn effective(map: &WorldMap, id: u32) -> io::Result<Option<MaterialGraph>> {
    let graph = play::read::<MaterialGraph>(map, id, "MaterialGraph");
    let Some(value) = instance(map, id) else {
        return Ok(graph);
    };
    if graph.is_some() {
        return Err(super::invalid(
            "An object cannot have both a material graph and a material instance",
        ));
    }
    let source = value
        .source
        .id()
        .filter(|&k| k != id)
        .ok_or_else(|| super::invalid("Select an independent parent material"))?;
    let parent = play::read(map, source, "MaterialGraph")
        .ok_or_else(|| super::invalid("Parent has no material graph"))?;
    Ok(Some(value.resolve(parent).map_err(super::invalid)?))
}
pub fn validate(map: &WorldMap) -> io::Result<()> {
    let mut checked = std::collections::BTreeSet::new();
    for p in &map.objects {
        if !map
            .scene
            .components(p.id)
            .is_some_and(|c| c.contains_key("MaterialInstance") || c.contains_key("MaterialGraph"))
        {
            continue;
        }
        let Some(graph) = effective(map, p.id)? else {
            continue;
        };
        let program = graph.surface_program().map_err(super::invalid)?;
        if checked.insert(program.source.clone()) {
            #[cfg(not(target_arch = "wasm32"))]
            xrack_resources::prepare_material_shader(&program.source).map_err(|e| {
                let node = e
                    .lines()
                    .find_map(|line| {
                        let number = line
                            .split("wgsl:")
                            .nth(1)?
                            .split(':')
                            .next()?
                            .parse::<usize>()
                            .ok()?;
                        program
                            .node_lines
                            .iter()
                            .find_map(|(id, &at)| (at == number).then_some(*id))
                    })
                    .unwrap_or(graph.graph.entry);
                io::Error::other(format!("Object #{} · Material node #{node} · {e}", p.id))
            })?;
        }
    }
    Ok(())
}

/// An instance preset has no parent object identity. Resolve the sparse
/// overrides against the selected parent before replacing a preview draft.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg(not(target_arch = "wasm32"))]
struct InstancePreset {
    version: u32,
    parameters: Fields,
}
#[cfg(not(target_arch = "wasm32"))]
const PRESET_LIMIT: u64 = 1 << 20;
#[cfg(not(target_arch = "wasm32"))]
pub fn save_preset(path: &Path, instance: &MaterialInstance) -> io::Result<()> {
    if path.extension().is_none_or(|s| s != "xrmi") {
        return Err(super::invalid("Choose an .xrmi preset file"));
    }
    let mut parameters = Inspection::collect(instance).stored;
    parameters.remove("source");
    let bytes = serde_json::to_vec_pretty(&InstancePreset {
        version: 1,
        parameters,
    })?;
    if bytes.len() as u64 > PRESET_LIMIT {
        return Err(super::invalid("Material preset is too large"));
    }
    let parent = path
        .parent()
        .filter(|v| !v.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_preset(path: &Path, map: &WorldMap, parent: u32) -> io::Result<MaterialInstance> {
    let file = std::fs::File::open(path)?;
    if path.extension().is_none_or(|s| s != "xrmi") || !file.metadata()?.is_file() {
        return Err(super::invalid("Expected an .xrmi preset"));
    }
    let mut bytes = Vec::new();
    file.take(PRESET_LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > PRESET_LIMIT {
        return Err(super::invalid("Material preset is too large"));
    }
    let mut data: InstancePreset = serde_json::from_slice(&bytes)?;
    if data.version != 1 || data.parameters.contains_key("source") {
        return Err(super::invalid("Invalid material preset"));
    }
    data.parameters.insert("source".into(), parent.to_string());
    let instance = MaterialInstance::from_fields(&data.parameters).map_err(io::Error::other)?;
    if instance.source.id() != Some(parent)
        || instance.overrides.len() > xrack_ecs::MAX_LIST_ITEMS
        || Inspection::collect(&instance).stored != data.parameters
    {
        return Err(super::invalid("Unexpected material parameter layout"));
    }
    let graph = play::read::<MaterialGraph>(map, parent, "MaterialGraph")
        .ok_or_else(|| super::invalid("Select a parent material"))?;
    let program = instance
        .resolve(graph)
        .map_err(super::invalid)?
        .surface_program()
        .map_err(super::invalid)?;
    xrack_resources::prepare_material_shader(&program.source).map_err(io::Error::other)?;
    Ok(instance)
}
