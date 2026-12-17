//! Keep compiled GPU snapshots across ticks. Never read shader text from the
//! project. Only validated, reflected graph nodes are used to build hooks.
use super::{Studio, WorldMap, play};
use std::collections::BTreeMap;
use std::io;
use xrack_game::graph::{MaterialGraph, MaterialInstance, SurfaceProgram};
pub(super) fn instance(map: &WorldMap, id: u32) -> Option<MaterialInstance> {
    play::read(map, id, "MaterialInstance")
}
pub(super) fn effective(map: &WorldMap, id: u32) -> io::Result<Option<MaterialGraph>> {
    let graph = play::read::<MaterialGraph>(map, id, "MaterialGraph");
    let Some(value) = instance(map, id) else {
        return Ok(graph);
    };
    if graph.is_some() {
        return Err(super::invalid("同一对象不能同时拥有材质图和材质实例"));
    }
    let source = value
        .source
        .id()
        .filter(|&k| k != id)
        .ok_or_else(|| super::invalid("请选择独立的父材质对象"))?;
    let parent = play::read(map, source, "MaterialGraph")
        .ok_or_else(|| super::invalid("父对象没有材质图"))?;
    Ok(Some(value.resolve(parent).map_err(super::invalid)?))
}
pub(super) fn validate(map: &WorldMap) -> io::Result<()> {
    for p in &map.objects {
        if map
            .scene
            .components(p.id)
            .is_some_and(|c| c.contains_key("MaterialInstance"))
        {
            effective(map, p.id)?;
        }
    }
    Ok(())
}
use xrack_runtime::MeshMaterial3D;

pub(super) struct Surface {
    fields: xrack_ecs::Fields,
    instance: Option<MaterialInstance>,
    tint: [u8; 3],
    pub swatch: [u8; 3],
    pub material: MeshMaterial3D,
    program: SurfaceProgram,
}

#[derive(Default)]
pub(super) struct Surfaces(BTreeMap<u32, Surface>);
impl Surfaces {
    pub fn get(&self, id: u32) -> Option<&Surface> {
        self.0.get(&id)
    }
    pub fn refresh(
        &mut self,
        ui: &mut Studio,
        map: &WorldMap,
        selected: Option<u32>,
        images: &super::project::Images,
    ) {
        self.0.retain(|id, _| {
            map.scene.components(*id).is_some_and(|c| {
                c.contains_key("MaterialGraph") || c.contains_key("MaterialInstance")
            })
        });
        for p in &map.objects {
            let linked = instance(map, p.id);
            let parent = linked.as_ref().and_then(|v| v.source.id()).unwrap_or(p.id);
            let Some(fields) = map
                .scene
                .components(parent)
                .and_then(|c| c.get("MaterialGraph"))
            else {
                if linked.is_some() {
                    self.0.remove(&p.id);
                }
                continue;
            };
            let tint = play::visual(map, p.id).unwrap_or_default().tint;
            if self
                .get(p.id)
                .is_some_and(|s| s.fields == *fields && s.tint == tint && s.instance == linked)
            {
                continue;
            }
            self.0.remove(&p.id);
            let Ok(Some(graph)) = effective(map, p.id) else {
                continue;
            };
            let Ok(program) = graph.surface_program() else {
                continue;
            };
            let swatch = graph.tint(tint).unwrap_or(tint);
            self.0.insert(
                p.id,
                Surface {
                    fields: fields.clone(),
                    instance: linked,
                    tint,
                    swatch,
                    material: program.bind(tint, |name| images.get(name).cloned()),
                    program,
                },
            );
        }
        if let Some(surface) = selected.and_then(|id| self.get(id)) {
            let program = &surface.program;
            ui.set_finish(surface.material.clone());
            if ui.get_program_text() != program.source.as_ref() {
                ui.set_program_text(program.source.to_string());
            }
            ui.set_finish_info(format!(
                "粗糙度  {:.2}     金属度  {:.2}\n自发光  {:.2}     节点  {}",
                f32::from(program.roughness) / 255.,
                f32::from(program.metal) / 255.,
                f32::from(program.glow) / 255.,
                program.active_nodes
            ));
        } else {
            ui.set_finish(Default::default());
            ui.set_program_text(String::new());
            ui.set_finish_info("选择已启用材质图的对象".to_owned());
        }
    }
}
