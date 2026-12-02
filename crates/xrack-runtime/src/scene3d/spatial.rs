//! Project declarative spatial items into the shared scene model.

mod physics;
pub(crate) use physics::SpatialPhysicsPlan;
pub use physics::SpatialPhysicsFrame;

use std::sync::Arc;

use crate::{Color, ItemKind, MountedItemId, Node, Point3D, Value, Vector3D};

use super::{
    EnvironmentProbe, MeshAnimationBlend, MeshAsset, MeshPlayback, ReflectionProbe, ReflectionSource, SceneCameraSettings,
    SceneModel, TextureAsset3D,
    hierarchy::{MAX_NODES, SceneNode, SceneNodeDefinition, prepare_spatial_nodes},
    lighting::{SceneLight, SceneLightDefinition, SceneLightModel},
};

impl Node {
    /// Expand reusable environment values after evaluating local bindings.
    #[doc(hidden)]
    pub fn apply_scene_environment_settings(
        &mut self,
        environment: impl Fn(&str) -> Option<Arc<EnvironmentProbe>>,
        texture: impl Fn(&str) -> Option<TextureAsset3D>,
    ) {
        let Some(Value::Record(record)) = self.properties.get("environment-settings").cloned()
        else {
            return;
        };
        for &(name, _) in xrack_syntax::builtins::SCENE_ENVIRONMENT_FIELDS {
            if self.properties.contains_key(name) {
                continue;
            }
            let Some(value) = record.field(name) else {
                continue;
            };
            let value = match (name, value) {
                ("environment" | "skybox-source", Value::String(key)) => {
                    Value::SceneEnvironment(environment(key))
                }
                ("skybox-texture", Value::String(key)) => {
                    Value::SceneCubemap(texture(key).and_then(TextureAsset3D::into_cubemap))
                }
                _ => value.clone(),
            };
            self.properties.insert(name, value);
        }
    }

    /// The path used for a spatial child in its viewport's prepared model.
    #[doc(hidden)]
    pub fn spatial_child_name(&self, parent: &str, index: usize) -> String {
        let local = match (self.element_id(), self.routing_row_key()) {
            (Some(id), Some(row)) => format!("{id}[{row:?}]"),
            (Some(id), None) => id.to_owned(),
            (None, _) => format!("@{index}"),
        };
        if parent.is_empty() {
            local
        } else {
            format!("{parent}/{local}")
        }
    }

    #[doc(hidden)]
    pub fn prepare_spatial_children(
        &mut self,
        imported: impl Fn(&str) -> Option<MeshAsset>,
        (environment, texture): (
            impl Fn(&str) -> Option<Arc<EnvironmentProbe>>,
            impl Fn(&str) -> Option<TextureAsset3D>,
        ),
    ) {
        if !self.children.iter().any(|child| child.kind.is_spatial()) {
            return;
        }
        let mut nodes = Vec::new();
        let owner = self.mounted_item().map(crate::MountedItem::id);
        let has_items = collect(&mut self.children, "", owner, &imported, &mut nodes);
        if has_items {
            self.properties.insert("__xr-spatial-ui", Value::Bool(true));
        }
        let spatial = prepare_spatial_nodes(nodes);
        let model = match self.properties.get("model") {
            Some(Value::SceneObjects(authored)) => SceneModel::combine(authored, &spatial),
            _ => spatial,
        };
        let plan = match (owner, self.properties.get("physics-world")) {
            (Some(owner), Some(Value::PhysicsWorld3D(world))) => {
                SpatialPhysicsPlan::collect(self, owner, world.clone(), model.clone(), &imported)
            }
            _ => None,
        };
        if plan.is_some() {
            self.data_mut().spatial_physics = plan;
        }
        self.properties.insert("model", Value::SceneObjects(model));
        let mut lights = Vec::new();
        let mut probes = Vec::new();
        visit_lighting(
            &self.children,
            &environment,
            &texture,
            &mut lights,
            &mut probes,
        );
        if !lights.is_empty() {
            let previous = match self.properties.get("lights") {
                Some(Value::SceneLights(model)) => Some(model.as_ref()),
                _ => None,
            };
            let lights = SceneLightModel::with_spatial(previous, lights);
            self.properties.insert("lights", Value::SceneLights(lights));
        }
        if !probes.is_empty() {
            let mut combined = match self.properties.get("reflection-probes") {
                Some(Value::SceneReflections(probes)) => probes.to_vec(),
                _ => Vec::new(),
            };
            let start = combined
                .iter()
                .map(ReflectionProbe::index)
                .max()
                .map_or(0, |last| last + 1);
            combined.extend(
                probes
                    .into_iter()
                    .enumerate()
                    .map(|(index, probe)| probe.with_spatial_index(start + index)),
            );
            self.properties.insert(
                "reflection-probes",
                Value::SceneReflections(combined.into()),
            );
        }
    }
}

fn visit_lighting(
    children: &[Node],
    environment: &impl Fn(&str) -> Option<Arc<EnvironmentProbe>>,
    texture: &impl Fn(&str) -> Option<TextureAsset3D>,
    lights: &mut Vec<(SceneLight, String)>,
    probes: &mut Vec<ReflectionProbe>,
) {
    for child in children {
        let Some(name) = child.text("__xr-spatial-name") else {
            continue;
        };
        let number = |name, default| child.number(name).unwrap_or(default);
        if child.kind == ItemKind::Light3D {
            let light = SceneLightDefinition {
                kind: child.text("kind").unwrap_or("point"),
                position: [0.0; 3],
                yaw: 0.0,
                elevation: 0.0,
                intensity: number("intensity", 1.0),
                color: child.color("color").unwrap_or(Color(0xffffffff)),
                range: number("range", 0.0),
                inner_angle: number("inner-angle", 20.0),
                outer_angle: number("outer-angle", 35.0),
                casts_shadow: child.boolean("casts-shadow", false),
                shadow_filter: "",
                shadow_strength: 1.0,
                shadow_radius: 1.0,
                shadow_world_radius: None,
                shadow_bias: None,
                shadow_projection: Default::default(),
                bake_mode: "",
                layers: child.int("layers").unwrap_or(-1) as u64,
            }
            .prepare();
            lights.extend(light.map(|light| (light, name.to_owned())));
        } else if child.kind == ItemKind::ReflectionProbe3D {
            let text = |name| child.text(name).unwrap_or("");
            let vector = |name, default| match child.properties.get(name) {
                Some(Value::Vector3D(value)) => *value,
                _ => default,
            };
            if let Some(source) = ReflectionSource::resolve(
                (text("texture"), text("source")),
                (
                    child.int("capture-size").unwrap_or(128),
                    text("refresh-mode"),
                    child.int("capture-revision").unwrap_or(0),
                    text("time-slicing"),
                ),
                environment,
                texture,
            ) && let Some(probe) = ReflectionProbe::prepare(
                source,
                Point3D::default(),
                vector("box-size", Vector3D::new(6.0, 6.0, 6.0)),
                vector("box-offset", Vector3D::default()),
                [0.0; 3],
                number("intensity", 1.0),
                child.boolean("parallax-correction", false),
            ) {
                probes.push(
                    probe
                        .with_parent(name.to_owned(), String::new())
                        .with_layers(child.int("layers").unwrap_or(-1) as u64)
                        .with_debug_view(child.boolean("debug-view", false))
                        .with_capture_background(
                            child.color("clear-color"),
                            child.boolean("capture-skybox", true),
                        ),
                );
            }
        }
        if child.kind != ItemKind::Item2D {
            visit_lighting(&child.children, environment, texture, lights, probes);
        }
    }
}

fn collect(
    children: &mut [Node],
    parent: &str,
    owner: Option<MountedItemId>,
    imported: &impl Fn(&str) -> Option<MeshAsset>,
    nodes: &mut Vec<SceneNode>,
) -> bool {
    let mut has_items = false;
    for (index, child) in children.iter_mut().enumerate() {
        if !child.kind.is_spatial() || !child.is_visible() || nodes.len() == MAX_NODES {
            continue;
        }
        let name = child.spatial_child_name(parent, index);
        if matches!(
            child.kind,
            ItemKind::CollisionShape3D | ItemKind::PhysicsJoint3D
        ) {
            child.properties.insert("__xr-spatial-name", name.into());
            continue;
        }
        let physics_id = owner
            .filter(|_| child.kind == ItemKind::RigidBody3D)
            .map(|owner| physics::scoped_id(owner, &name));
        if let Some(node) = spatial_node(child, &name, parent, physics_id.as_deref(), imported) {
            nodes.push(node);
            child
                .properties
                .insert("__xr-spatial-name", Value::from(name.clone()));
            if child.kind == ItemKind::Item2D {
                has_items = true;
            } else {
                has_items |= collect(&mut child.children, &name, owner, imported, nodes);
            }
        }
    }
    has_items
}

fn spatial_node(
    child: &Node,
    name: &str,
    parent: &str,
    physics_id: Option<&str>,
    imported: impl Fn(&str) -> Option<MeshAsset>,
) -> Option<SceneNode> {
    let point = |name| match child.properties.get(name) {
        Some(Value::Point3D(Point3D { x, y, z })) => [*x, *y, *z],
        _ => [0.0; 3],
    };
    let scale = match child.properties.get("scale") {
        Some(Value::Vector3D(Vector3D { x, y, z })) => [*x, *y, *z],
        _ => [1.0; 3],
    };
    let camera = (child.kind == ItemKind::Camera3D)
        .then(|| {
            let number = |name, default| child.number(name).unwrap_or(default);
            let height = number("orthographic-height", 0.0);
            SceneCameraSettings::from_record(
                if height > 0.0 {
                    "orthographic"
                } else {
                    "perspective"
                },
                number("field-of-view", 45.0),
                height,
                number("near-clip", 0.01),
                number("far-clip", 1000.0),
                [None; 4],
                None,
            )
        })
        .flatten();
    let mesh = child.text("mesh").unwrap_or("");
    let mesh_asset = match child.properties.get("mesh-asset") {
        Some(Value::MeshAsset3D(asset)) => Some(asset),
        _ => None,
    };
    let playback = |clip, time, looping| MeshPlayback {
        clip: child.text(clip).unwrap_or("").to_owned(),
        time: child.number(time).unwrap_or(0.0),
        looping: child.boolean(looping, false),
    };
    let morph_weights = match child.properties.get("morph-weights") {
        Some(Value::Record(record)) => record.fields().filter_map(|(name, value)| match value {
            Value::Float(weight) => Some((name, *weight)),
            _ => None,
        }).collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    let definition = SceneNodeDefinition {
        id: name.to_owned(),
        physics_body: physics_id.unwrap_or_default(),
        geometry: match child.properties.get("geometry") {
            Some(Value::SpatialGeometry(Some(geometry))) => Some(geometry.input()),
            _ => None,
        },
        animation: MeshAnimationBlend {
            from: playback("animation", "animation-time", "animation-loop"),
            to: playback("animation-to", "animation-to-time", "animation-to-loop"),
            weight: child.number("animation-blend").unwrap_or(0.0),
            ..Default::default()
        },
        morph_weights: &morph_weights,
        instance_table: match child.properties.get("instance-table") {
            Some(Value::InstanceTable3D(table)) => table.clone(),
            _ => Default::default(),
        },
        instance_start_index: child.int("instance-start-index").unwrap_or(0),
        instance_has_transparency: child.boolean("instance-has-transparency", false),
        instance_depth_sorting: child.boolean("instance-depth-sorting", false),
        parent: parent.to_owned(),
        mesh,
        mesh_asset,
        position: point("position"),
        pivot: point("pivot"),
        scale,
        orientation: match child.properties.get("orientation") {
            Some(Value::Quaternion3D(rotation)) => Some(*rotation),
            _ => None,
        },
        camera,
        visible: true,
        opacity: child.number("opacity").unwrap_or(1.0),
        color: child.color("color").unwrap_or(Color(0xffffffff)),
        layers: child.int("layers").unwrap_or(-1) as u64,
        pickable: child.boolean("pickable", true),
        casts_shadow: child.boolean("casts-shadow", true),
        receives_shadow: child.boolean("receives-shadow", true),
        receives_reflections: child.boolean("receives-reflections", true),
        casts_reflections: child.boolean("casts-reflections", true),
        material: match child.properties.get("material") {
            Some(Value::SpatialMaterial(Some(style))) => Some(style.as_ref().clone()),
            _ => None,
        },
        material_slots: match child.properties.get("material-slots") {
            Some(Value::SpatialMaterialSlots(slots)) => slots.to_vec(),
            _ => Vec::new(),
        },
        instance_count_override: child.int("instance-count-override").unwrap_or(-1),
        motion_vector_enabled: true,
        motion_vector_scale: 1.0,
        instancing_lod_range: [0.0, -1.0],
        instancing_lod_factor: -1.0,
        ..Default::default()
    };
    definition.prepare(imported, true)
}
