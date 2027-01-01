//! Local mesh observations are carried with a scene, including when its models are hidden.

use std::{cell::OnceCell, collections::BTreeMap};

use crate::{
    Bounds3D, GeometryHandle, GeometryTarget, ItemKind, Node, SceneFeature,
    scene::geometry::ModelBoundsTarget,
};

use super::super::{
    MeshAsset,
    hierarchy::{resolve_scene_mesh, rest_mesh_bounds},
};

pub(super) fn collect(
    children: &[Node],
    imported: &impl Fn(&str) -> Option<MeshAsset>,
) -> BTreeMap<ModelBoundsTarget, Bounds3D> {
    fn sources<'a>(
        children: &'a [Node],
        parent: &str,
        models: &mut BTreeMap<String, Option<&'a Node>>,
    ) {
        for child in super::spatial_children(children) {
            let node = child.node;
            if node.kind == ItemKind::Item2D {
                continue;
            }
            let name = child.name(parent);
            if node.kind == ItemKind::Model3D {
                models
                    .entry(name.clone())
                    .and_modify(|model| *model = None)
                    .or_insert(Some(node));
            }
            sources(&node.children, &name, models);
        }
    }

    fn collect_subtree<'a>(
        children: &'a [Node],
        root: &'a [Node],
        prototypes: &OnceCell<BTreeMap<String, Option<&'a Node>>>,
        imported: &impl Fn(&str) -> Option<MeshAsset>,
        results: &mut BTreeMap<ModelBoundsTarget, Bounds3D>,
    ) {
        for child in super::spatial_children(children) {
            let node = child.node;
            if node.kind == ItemKind::Item2D
                || !node.contains_scene_feature(SceneFeature::ModelBoundsObservation)
            {
                continue;
            }
            if let Some(crate::PropertyRef::SceneObjects(scene)) =
                node.properties.get("scene-model")
            {
                results.extend(scene.model_bounds_targets().iter().copied());
            }
            if node.kind == ItemKind::Model3D {
                let mut targets = node
                    .geometry_targets()
                    .filter_map(|target| target.resolve()?.model_bounds_target())
                    .peekable();
                if targets.peek().is_some() {
                    let instance_of = node.text("instance-of").unwrap_or_default();
                    let source = if instance_of.is_empty() {
                        Some(node)
                    } else {
                        prototypes
                            .get_or_init(|| {
                                let mut models = BTreeMap::new();
                                sources(root, "", &mut models);
                                models
                            })
                            .get(instance_of)
                            .copied()
                            .flatten()
                            .filter(|prototype| {
                                prototype.text("instance-of").unwrap_or_default().is_empty()
                            })
                    };
                    let bounds = source
                        .and_then(|model| model_geometry(model, imported))
                        .as_ref()
                        .map_or_else(Bounds3D::default, rest_mesh_bounds);
                    results.extend(targets.map(|target| (target, bounds)));
                }
            }
            collect_subtree(&node.children, root, prototypes, imported, results);
        }
    }

    let mut bounds = BTreeMap::new();
    collect_subtree(children, children, &OnceCell::new(), imported, &mut bounds);
    bounds
}

fn model_geometry(node: &Node, imported: &impl Fn(&str) -> Option<MeshAsset>) -> Option<MeshAsset> {
    let geometry = match node.properties.get("geometry") {
        Some(crate::PropertyRef::SpatialGeometry(Some(geometry))) => Some(geometry.input()),
        _ => None,
    };
    let asset = match node.properties.get("mesh-asset") {
        Some(crate::PropertyRef::MeshAsset3D(asset)) => Some(asset),
        _ => None,
    };
    resolve_scene_mesh(
        geometry,
        asset,
        node.text("mesh").unwrap_or_default(),
        true,
        imported,
    )?
    .0
}

impl Node {
    /// Publish local mesh bounds from an attached scene, including hidden viewports.
    #[doc(hidden)]
    pub fn publish_model_bounds(&self, mut visit: impl FnMut(GeometryTarget, &GeometryHandle)) {
        fn walk(node: &Node, visit: &mut impl FnMut(GeometryTarget, &GeometryHandle)) {
            if !node.contains_scene_feature(SceneFeature::ModelBoundsObservation)
                || node.mounted_item().is_some_and(|item| !item.is_live())
            {
                return;
            }
            if node.kind == ItemKind::SceneView3D
                && let Some(crate::PropertyRef::SceneObjects(model)) = node.properties.get("model")
            {
                for &(target, bounds) in model.model_bounds_targets() {
                    if let Some(handle) = target.resolve() {
                        handle.publish_model_bounds(bounds);
                        visit(handle.target(), &handle);
                    }
                }
            }
            for (_, child) in node.materialized_children() {
                walk(child, visit);
            }
        }
        walk(self, &mut visit);
    }
}
