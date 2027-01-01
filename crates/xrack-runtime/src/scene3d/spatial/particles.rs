//! Resolve authored particle systems against each scene part's own hierarchy.

use std::sync::Arc;

use crate::{ItemKind, Node};

use super::super::{ParticleAffector, ParticleEmitter};

#[derive(Debug, PartialEq)]
pub(in crate::scene3d) struct SpatialParticleSystem {
    path: String,
    time: f64,
    seed: u32,
    layers: u64,
    emitters: Vec<(String, Arc<[ParticleEmitter]>)>,
    affectors: Vec<(String, Arc<[ParticleAffector]>)>,
}

fn append_members(node: &Node, path: &str, system: &mut SpatialParticleSystem) {
    if let Some(crate::PropertyRef::SceneParticleEmitters(emitters)) =
        node.properties.get("particle-emitters")
    {
        system.emitters.push((path.to_owned(), emitters.clone()));
    }
    if let Some(crate::PropertyRef::SceneParticleAffectors(affectors)) =
        node.properties.get("particle-affectors")
    {
        system.affectors.push((path.to_owned(), affectors.clone()));
    }
}

impl SpatialParticleSystem {
    pub(super) fn collect(children: &[Node], systems: &mut Vec<Self>) {
        for child in super::spatial_children(children).map(|child| child.node) {
            let Some(path) = child.text("__xr-spatial-name") else {
                continue;
            };
            match child.kind {
                ItemKind::ParticleSystem3D => {
                    let time = child.number("time").unwrap_or_default();
                    let layers = child.int("layers").unwrap_or(-1) as u64;
                    if !child.boolean("enabled", true) || !time.is_finite() || layers == 0 {
                        continue;
                    }
                    let mut system = Self {
                        path: path.to_owned(),
                        time,
                        seed: child.int("seed").unwrap_or_default() as u32,
                        layers,
                        emitters: Vec::new(),
                        affectors: Vec::new(),
                    };
                    append_members(child, path, &mut system);
                    for member in child.spatial_children().map(|member| member.node) {
                        if let Some(path) = member.text("__xr-spatial-name") {
                            append_members(member, path, &mut system);
                        }
                    }
                    if !system.emitters.is_empty() {
                        systems.push(system);
                    }
                }
                ItemKind::Item2D => {}
                _ => Self::collect(&child.children, systems),
            }
        }
    }
}

impl Node {
    pub(in crate::scene3d) fn prepare_particle_systems(&mut self) {
        let Some(crate::PropertyRef::SceneObjects(model)) = self.properties.get("model") else {
            return;
        };
        if !model.has_spatial_particles() {
            return;
        }
        let mut emitters = match self.properties.get("particle-emitters") {
            Some(crate::PropertyRef::SceneParticleEmitters(emitters)) => emitters
                .iter()
                .filter(|emitter| emitter.system.is_none())
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        let mut affectors = match self.properties.get("particle-affectors") {
            Some(crate::PropertyRef::SceneParticleAffectors(affectors)) => affectors
                .iter()
                .filter(|affector| affector.system.is_none())
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        model.visit_particle_systems(0, &mut |part, offset, system| {
            // Each composed part owns its own names and local transforms.
            let scope: Arc<str> = if offset == 0 {
                system.path.clone().into()
            } else {
                format!("{offset}/{}", system.path).into()
            };
            let available = super::super::hierarchy::MAX_NODES.saturating_sub(emitters.len());
            emitters.extend(
                system
                    .emitters
                    .iter()
                    .flat_map(|(path, values)| {
                        let rank = if model.has_parent_section() {
                            part.source_rank_for_node(path)
                                .map_or(0, |rank| model.section_rank_for_source_rank(offset + rank))
                        } else {
                            0
                        };
                        let scope = &scope;
                        values.iter().filter_map(move |emitter| {
                            emitter
                                .clone()
                                .in_system(
                                    part,
                                    path,
                                    scope,
                                    system.time,
                                    system.seed,
                                    (system.layers, offset),
                                )
                                .map(|emitter| emitter.with_section_rank(rank))
                        })
                    })
                    .take(available),
            );
            let available = super::super::hierarchy::MAX_NODES.saturating_sub(affectors.len());
            affectors.extend(
                system
                    .affectors
                    .iter()
                    .flat_map(|(path, values)| {
                        values.iter().filter_map(|affector| {
                            affector
                                .clone()
                                .in_system(part, path, &scope, system.layers, offset)
                        })
                    })
                    .take(available),
            );
        });
        self.write_input(
            "particle-emitters",
            crate::PropertyValue::SceneParticleEmitters(emitters.into()),
        );
        self.write_input(
            "particle-affectors",
            crate::PropertyValue::SceneParticleAffectors(affectors.into()),
        );
    }
}
