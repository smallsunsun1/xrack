//! Frame-time transforms and lenses retained by mounted scene models.
use super::{
    SceneMeshCache, SceneModel, SceneNode, ScenePlacement, SceneTransform, local_scene_opacity,
};
use crate::{Animation, Node, Point3D, Quaternion3D, StateTiming, Value, Vector3D};
use nalgebra::Vector3;
use std::{collections::BTreeMap, sync::Arc};
use xrack_syntax::builtins::SCENE_CAMERA_LENS_FLOATS;

use crate::scene3d::camera::SpatialCameraLens;

fn lens_properties() -> impl Iterator<Item = &'static str> {
    SCENE_CAMERA_LENS_FLOATS
        .iter()
        .copied()
        .chain(["camera-clip-normal"])
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum MotionValue {
    Point(Point3D),
    Vector(Vector3D),
    Orientation(Quaternion3D),
    Float(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MotionProperty {
    pub name: &'static str,
    target: MotionValue,
    pub animation: Option<Animation>,
    pub state: Option<StateTiming>,
}

impl MotionProperty {
    pub fn target(self) -> Value {
        match self.target {
            MotionValue::Point(point) => Value::Point3D(point),
            MotionValue::Vector(vector) => Value::Vector3D(vector),
            MotionValue::Orientation(rotation) => Value::Quaternion3D(rotation),
            MotionValue::Float(value) => Value::Float(value),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct SpatialMotion {
    scale: Vector3D,
    properties: Box<[MotionProperty]>,
    camera_lens: Option<Box<SpatialCameraLens>>,
}

impl SceneNode {
    pub(in crate::scene3d) fn record_spatial_motion(
        &mut self,
        node: &Node,
        camera_lens: Option<SpatialCameraLens>,
    ) {
        let state_timings = node.common.state_timings();
        if node.common.animations().is_empty() && state_timings.is_empty() {
            return;
        }
        let properties: Box<_> = ["position", "orientation", "scale", "pivot", "opacity"]
            .into_iter()
            .chain(lens_properties().filter(|_| camera_lens.is_some()))
            .filter_map(|name| {
                let animation = node.common.animation(name).copied();
                let state = state_timings.get(name).copied();
                if animation.is_none() && state.is_none() {
                    return None;
                }
                let target = match node.properties.get(name)? {
                    crate::PropertyRef::Point3D(point) => MotionValue::Point(*point),
                    crate::PropertyRef::Vector3D(vector) => MotionValue::Vector(*vector),
                    crate::PropertyRef::Quaternion3D(rotation) => {
                        MotionValue::Orientation(*rotation)
                    }
                    crate::PropertyRef::Float(value) => MotionValue::Float(value),
                    _ => return None,
                };
                Some(MotionProperty {
                    name,
                    target,
                    animation,
                    state,
                })
            })
            .collect();
        if !properties.is_empty() {
            let scale = match node.properties.get("scale") {
                Some(crate::PropertyRef::Vector3D(scale)) => *scale,
                _ => Vector3D::new(1.0, 1.0, 1.0),
            };
            let camera_lens = camera_lens
                .filter(|_| lens_properties().any(|name| properties.iter().any(|p| p.name == name)))
                .map(Box::new);
            self.spatial_motion = Some(Box::new(SpatialMotion {
                scale,
                properties,
                camera_lens,
            }));
        }
    }

    fn sample_spatial_motion(&mut self, sample: impl Fn(&str) -> Option<Value>) -> bool {
        let Some(motion) = self.spatial_motion.as_deref() else {
            return false;
        };
        let mut changed = false;
        let mut scale = [
            motion.scale.x as f32,
            motion.scale.y as f32,
            motion.scale.z as f32,
        ];
        for property in motion.properties.iter().filter(|property| {
            matches!(
                property.name,
                "position" | "pivot" | "scale" | "orientation"
            )
        }) {
            match (property.name, sample(property.name)) {
                ("position", Some(Value::Point3D(value))) => {
                    self.position = Vector3::new(value.x as f32, value.y as f32, value.z as f32);
                }
                ("pivot", Some(Value::Point3D(value))) => {
                    self.pivot = Vector3::new(value.x as f32, value.y as f32, value.z as f32);
                }
                ("scale", Some(Value::Vector3D(value))) => {
                    scale = [value.x as f32, value.y as f32, value.z as f32];
                }
                ("orientation", Some(Value::Quaternion3D(value))) => {
                    self.rotation = value.rotation_f32();
                    self.quaternion_rotation = true;
                }
                _ => continue,
            }
            changed = true;
        }
        if changed {
            if let Some((local, _)) = SceneTransform::local_with_rotation(
                self.position.into(),
                scale,
                self.pivot.into(),
                self.rotation,
            ) {
                self.local = local;
            } else {
                self.visible = false;
            }
        }
        if let Some(Value::Float(opacity)) = sample("opacity") {
            self.opacity = local_scene_opacity(opacity);
            changed = true;
        }
        if let Some(lens) = &motion.camera_lens {
            let mut sampled = false;
            let camera = lens.settings(|name| {
                let value = sample(name);
                sampled |= value.is_some();
                value
            });
            if sampled {
                self.camera = camera;
                changed = true;
            }
        }
        changed
    }
}

impl SceneModel {
    pub(in crate::scene3d) fn has_unplaced_motion(&self) -> bool {
        if let Some(parts) = self.composition() {
            return parts.has_unplaced_motion();
        }
        self.node_namespace.is_empty()
            && self.placement_source.as_deref().is_some_and(|source| {
                source
                    .nodes
                    .iter()
                    .any(|node| node.spatial_motion.is_some())
            })
    }

    pub(in crate::scene3d) fn has_mounted_motion(&self) -> bool {
        if let Some(parts) = self.composition() {
            return parts.has_mounted_motion();
        }
        !self.node_namespace.is_empty()
            && self.placement_source.as_deref().is_some_and(|source| {
                source
                    .nodes
                    .iter()
                    .any(|node| node.spatial_motion.is_some())
            })
    }

    pub(crate) fn mounted_motion_targets(&self) -> BTreeMap<String, &[MotionProperty]> {
        let mut targets = BTreeMap::new();
        self.collect_mounted_motion(&mut targets);
        targets
    }

    pub(super) fn collect_mounted_motion<'a>(
        &'a self,
        targets: &mut BTreeMap<String, &'a [MotionProperty]>,
    ) {
        if let Some(parts) = self.composition() {
            parts.collect_mounted_motion(targets);
        } else if !self.node_namespace.is_empty()
            && let Some(source) = self.placement_source.as_deref()
        {
            for node in source
                .nodes
                .iter()
                .filter(|node| node.spatial_motion.is_some())
            {
                let reference = self.node_reference(i64::from(node.row));
                if !reference.is_empty()
                    && let Some(motion) = &node.spatial_motion
                {
                    targets.insert(reference, &motion.properties);
                }
            }
        }
    }

    pub(crate) fn sample_mounted_motion(
        &self,
        sample: impl Fn(&str, &str) -> Option<Value>,
    ) -> Option<Arc<Self>> {
        self.project_mounted_motion(&sample, &mut SceneMeshCache::default())
    }

    pub(super) fn project_mounted_motion(
        &self,
        sample: &impl Fn(&str, &str) -> Option<Value>,
        cache: &mut SceneMeshCache,
    ) -> Option<Arc<Self>> {
        if let Some(parts) = self.composition() {
            return parts.sample_mounted_motion(sample, cache);
        }
        if self.node_namespace.is_empty() || !self.has_mounted_motion() {
            return None;
        }
        let mut source = self.placement_source.as_deref()?.clone();
        let mut changed = false;
        for node in Arc::make_mut(&mut source.nodes)
            .iter_mut()
            .filter(|node| node.spatial_motion.is_some())
        {
            let reference = self.node_reference(i64::from(node.row));
            changed |= node.sample_spatial_motion(|name| sample(&reference, name));
        }
        if !changed {
            return None;
        }
        let mut result = self.place_authored(
            source,
            (&self.node_namespace, None),
            ScenePlacement::identity(),
            cache,
            self.loaded_physics.as_ref().map(|physics| physics.owner),
        )?;
        Arc::get_mut(&mut result)?
            .spatial_reflections
            .clone_from(&self.spatial_reflections);
        Some(result)
    }
}
