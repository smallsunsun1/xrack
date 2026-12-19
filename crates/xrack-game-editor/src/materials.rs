use super::play;
use std::io;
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
