//! Scene objects, physics, placement and asset sources.
use super::*;

mod captures;
mod materials;
mod particles;
mod render;

pub use captures::*;
pub use materials::*;
pub use particles::*;
pub use render::*;

pub const SCENE_OBJECT_FIELDS: &[(&str, Type)] = &[
    ("id", Type::String),
    ("x", Type::Float),
    ("y", Type::Float),
    ("z", Type::Float),
    ("scale-x", Type::Float),
    ("scale-y", Type::Float),
    ("scale-z", Type::Float),
    ("yaw", Type::Float),
    ("pitch", Type::Float),
    ("roll", Type::Float),
    ("color", Type::Color),
];

pub const SCENE_PHYSICS_BODY_KINDS: &[(&str, &str)] = &[
    ("fixed", "Stationary rigid body"),
    ("dynamic", "Rigid body moved by the solver"),
    ("kinematic", "Rigid body moved by authored targets"),
    ("trigger", "Nonblocking overlap sensor"),
];

pub const SCENE_PHYSICS_MASS_MODES: &[(&str, &str)] = &[
    (
        "mass",
        "Derive inertia from the shapes at the specified total mass.",
    ),
    (
        "default-density",
        "Derive mass and inertia from the world's default density.",
    ),
    (
        "density",
        "Derive mass and inertia from the body's own density.",
    ),
    (
        "inertia-tensor",
        "Use the specified mass, center of mass and principal inertia.",
    ),
    (
        "inertia-matrix",
        "Diagonalize the specified body-local inertia matrix.",
    ),
];

pub const PHYSICS_INERTIA_MATRIX_FIELDS: &[(&str, Type)] = &[
    ("column-x", Type::Vector3D),
    ("column-y", Type::Vector3D),
    ("column-z", Type::Vector3D),
];

pub const PHYSICS_MATERIAL_FIELDS: &[(&str, Type)] = &[
    ("static-friction", Type::Float),
    ("dynamic-friction", Type::Float),
    ("restitution", Type::Float),
];

pub const SCENE_PHYSICS_BODY_FIELDS: &[(&str, Type)] = &[
    ("id", Type::String),
    ("body-kind", Type::String),
    ("position", Type::Point3D),
];

pub const SCENE_PHYSICS_BODY_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("rotation", Type::Vector3D),
    ("orientation", Type::Quaternion3D),
    ("collision-layer", Type::Int),
    ("collision-mask", Type::Int),
    ("linear-axis-lock", Type::Int),
    ("angular-axis-lock", Type::Int),
    ("mass", Type::Float),
    ("friction", Type::Float),
    ("restitution", Type::Float),
];

pub const SCENE_PHYSICS_JOINT_KINDS: &[(&str, &str)] = &[
    ("fixed", "Lock both local joint frames together"),
    ("spherical", "Join anchors and allow free rotation"),
    ("revolute", "Rotate around the local X axis"),
    ("prismatic", "Slide along the local X axis"),
    ("distance", "Constrain the distance between local anchors"),
];

pub const SCENE_PHYSICS_JOINT_FIELDS: &[(&str, Type)] = &[
    ("id", Type::String),
    ("joint-kind", Type::String),
    ("first", Type::String),
    ("second", Type::String),
    ("first-anchor", Type::Point3D),
    ("second-anchor", Type::Point3D),
];

pub const SCENE_PHYSICS_JOINT_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("first-rotation", Type::Vector3D),
    ("second-rotation", Type::Vector3D),
    ("min", Type::Float),
    ("max", Type::Float),
];

pub const SCENE_ANIMATION_LAYER_FIELDS: &[(&str, Type)] = &[
    ("clip", Type::String),
    ("time", Type::Float),
    ("looping", Type::Bool),
    ("weight", Type::Float),
    ("root-node", Type::String),
    ("mode", Type::String),
];
pub const SCENE_ANIMATION_LAYER_MODES: &[&str] = &["override", "additive", "blend"];

pub const SCENE_IMPORTED_CAMERA_OVERRIDE_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("enabled", Type::Bool),
    ("camera-fov", Type::Float),
    ("camera-fov-axis", Type::String),
    ("camera-width", Type::Float),
    ("camera-height", Type::Float),
    ("camera-aspect-ratio", Type::Float),
    ("camera-near", Type::Float),
    ("camera-far", Type::Float),
    ("camera-reverse-depth", Type::Bool),
    ("camera-frustum-culling", Type::Bool),
];

pub const SCENE_IMPORTED_LIGHT_OVERRIDE_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("constant-fade", Type::Float),
    ("linear-fade", Type::Float),
    ("quadratic-fade", Type::Float),
    ("enabled", Type::Bool),
    ("intensity-multiplier", Type::Float),
    ("tint", Type::Color),
    ("casts-shadow", Type::Bool),
];

pub const SCENE_ANIMATION_NODE_OVERRIDE_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("translation", Type::Vector3D),
    ("rotation", Type::Quaternion3D),
    ("scale", Type::Vector3D),
    ("weight", Type::Float),
];

pub const SCENE_COLLISION_SHAPE_FIELDS: &[(&str, Type)] = &[
    ("shape", Type::String),
    ("mesh", Type::String),
    ("position", Type::Point3D),
    ("size", Type::Vector3D),
    ("yaw", Type::Float),
    ("pitch", Type::Float),
    ("roll", Type::Float),
];

pub const SCENE_COLLISION_SHAPES: &[(&str, &str)] = &[
    ("box", "Centered box collider"),
    ("sphere", "Centered sphere collider"),
    ("cylinder", "Capped cylinder collider centered along Y"),
    (
        "cone",
        "Capped cone collider with its base at the local origin",
    ),
    ("capsule", "Centered capsule along the local Y axis"),
    ("mesh", "Use the triangle surfaces of a mesh resource"),
];

pub const SCENE_INSTANCE_DATA_FIELDS: [&str; 4] = ["x", "y", "z", "w"];

pub const INSTANCE_TABLE_ROW_FIELDS: &[(&str, Type)] = &[
    ("position", Type::Point3D),
    ("scale", Type::Vector3D),
    ("rotation", Type::Vector3D),
    ("orientation", Type::Quaternion3D),
    ("color", Type::Color),
    ("data-x", Type::Float),
    ("data-y", Type::Float),
    ("data-z", Type::Float),
    ("data-w", Type::Float),
];

pub const SCENE_REPEAT_POSITION_FIELDS: &[(&str, Type)] = &[("position", Type::Point3D)];
pub const SCENE_REPEAT_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("scale", Type::Vector3D),
    ("rotation", Type::Vector3D),
    ("orientation", Type::Quaternion3D),
    ("key", Type::String),
    ("active", Type::Bool),
];

pub const SCENE_RANDOM_INSTANCE_FIELDS: &[(&str, Type)] = &[
    ("count", Type::Int),
    ("enabled", Type::Bool),
    ("seed", Type::Int),
    ("position-min", Type::Vector3D),
    ("position-max", Type::Vector3D),
    ("rotation-min", Type::Vector3D),
    ("rotation-max", Type::Vector3D),
    ("scale-min", Type::Vector3D),
    ("scale-max", Type::Vector3D),
    ("proportional-scale", Type::Bool),
    ("color-min", Type::Color),
    ("color-max", Type::Color),
    ("color-model", Type::String),
    ("proportional-color", Type::Bool),
    ("hue-min", Type::Float),
    ("hue-max", Type::Float),
    ("grid-spacing", Type::Vector3D),
];

pub const SCENE_RANDOM_COLOR_MODELS: &[(&str, &str)] = &[
    ("rgb", "Sample sRGB channels (default)"),
    ("hsv", "Sample hue, saturation and value"),
    ("hsl", "Sample hue, saturation and lightness"),
];

pub const ROTATION_KEY_FIELDS: &[(&str, Type)] =
    &[("time", Type::Float), ("orientation", Type::Quaternion3D)];

pub const SCENE_OBJECT_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("model-blend-mode", Type::String),
    ("model-blend-order", Type::String),
    ("model-blend-end-node", Type::String),
    ("model-blend-activation-node", Type::String),
    ("model-blend-activation-speed", Type::Float),
    ("model-blend-time", Type::Float),
    ("model-blend-duration", Type::Float),
    ("model-blend-stagger", Type::Float),
    ("model-blend-arrival", Type::Float),
    ("model-blend-origin", Type::Point3D),
    ("model-blend-offset", Type::Vector3D),
    ("model-blend-orientation", Type::Quaternion3D),
    ("model-blend-scale", Type::Vector3D),
    ("model-blend-velocity", Type::Vector3D),
    ("model-blend-spread", Type::Vector3D),
    ("model-blend-gravity", Type::Vector3D),
    ("model-blend-spin", Type::Vector3D),
    ("model-blend-axis", Type::Vector3D),
    ("model-blend-seed", Type::Int),
    ("orientation", Type::Quaternion3D),
    ("depth-bias", Type::Float),
    ("motion-vector-enabled", Type::Bool),
    ("motion-vector-scale", Type::Float),
    ("instancing-lod-min", Type::Float),
    ("instancing-lod-max", Type::Float),
    ("instancing-lod-factor", Type::Float),
    ("physics-body", Type::String),
    ("mesh", Type::String),
    ("mesh-asset", Type::MeshAsset3D),
    ("material-variant", Type::String),
    ("instance-of", Type::String),
    ("instance-root", Type::String),
    ("instance-table", Type::InstanceTable3D),
    ("instance-start-index", Type::Int),
    ("instance-count-override", Type::Int),
    ("instance-has-transparency", Type::Bool),
    ("instance-depth-sorting", Type::Bool),
    ("instance-shadow-bounds-min", Type::Vector3D),
    ("instance-shadow-bounds-max", Type::Vector3D),
    ("instance-template", Type::Bool),
    ("animation", Type::String),
    ("animation-time", Type::Float),
    ("animation-loop", Type::Bool),
    ("animation-to", Type::String),
    ("animation-to-time", Type::Float),
    ("animation-to-loop", Type::Bool),
    ("animation-blend", Type::Float),
    ("parent", Type::String),
    ("parent-node", Type::String),
    ("visible", Type::Bool),
    ("opacity", Type::Float),
    ("lod-switch", Type::Bool),
    ("lod-camera", Type::String),
    ("lod-fade-distance", Type::Float),
    ("lod-of", Type::String),
    ("lod-max-size", Type::Length),
    ("lod-min-distance", Type::Float),
    ("lod-bias", Type::Float),
    ("camera-lod-bias", Type::Float),
    ("pickable", Type::Bool),
    ("collidable", Type::Bool),
    ("trigger", Type::Bool),
    ("pivot-x", Type::Float),
    ("pivot-y", Type::Float),
    ("pivot-z", Type::Float),
    ("camera-kind", Type::String),
    ("camera-fov", Type::Float),
    ("camera-fov-axis", Type::String),
    ("camera-height", Type::Float),
    ("camera-width", Type::Float),
    ("camera-look-at", Type::String),
    ("look-at", Type::String),
    ("look-at-point", Type::Point3D),
    ("look-at-up", Type::Vector3D),
    ("camera-look-at-point", Type::Point3D),
    ("camera-up", Type::Vector3D),
    ("camera-clip-normal", Type::Vector3D),
    ("camera-clip-space", Type::String),
    ("camera-reverse-depth", Type::Bool),
    ("camera-frustum-culling", Type::Bool),
    ("camera-near", Type::Float),
    ("camera-far", Type::Float),
    ("camera-left", Type::Float),
    ("camera-right", Type::Float),
    ("camera-bottom", Type::Float),
    ("camera-top", Type::Float),
    ("casts-shadow", Type::Bool),
    ("receives-shadow", Type::Bool),
    ("receives-reflections", Type::Bool),
    ("casts-reflections", Type::Bool),
    ("layers", Type::Int),
    ("lightmap", Type::Image),
    ("lightmap-mode", Type::String),
    ("bake-role", Type::String),
    ("lightmap-size", Type::Int),
    ("lightmap-texels-per-unit", Type::Float),
    ("lightmap-intensity", Type::Float),
    ("lightmap-u", Type::Float),
    ("lightmap-v", Type::Float),
    ("lightmap-width", Type::Float),
    ("lightmap-height", Type::Float),
];

pub const MODEL_BLEND_MODES: &[(&str, &str)] = &[
    (
        "explode",
        "Release the model's triangles along particle trajectories",
    ),
    (
        "construct",
        "Assemble the model from triangles emitted at a local point",
    ),
    (
        "transfer",
        "Release and reassemble the model at a destination transform",
    ),
];

pub const MODEL_BLEND_ORDERS: &[(&str, &str)] = &[
    ("sequential", "Release triangles in mesh order"),
    ("random", "Use a reproducible per-triangle release time"),
    (
        "activation",
        "Sweep the release plane along the activation axis",
    ),
];

pub const SECTION_PLANE_SCOPES: &[(&str, &str)] = &[
    ("scene", "Clip the entire scene."),
    ("parent", "Clip the parent branch and its attached scenes."),
];

pub const PATH3D_WAYPOINT_FIELDS: &[(&str, Type)] = &[("position", Type::Point3D)];
pub const SIGHT_SAMPLE3D_FIELDS: &[(&str, Type)] =
    &[("position", Type::Point3D), ("weight", Type::Float)];
pub const BUOYANCY_SAMPLE3D_FIELDS: &[(&str, Type)] = &[
    ("position", Type::Point3D),
    ("height", Type::Float),
    ("volume", Type::Float),
];
pub const PHYSICS_BODY_DRIVE3D_FIELDS: &[(&str, Type)] = &[
    ("body", Type::Int),
    ("kinematic", Type::Bool),
    ("position", Type::Point3D),
    ("orientation", Type::Quaternion3D),
];
pub const PHYSICS_BODY_MOTION3D_FIELDS: &[(&str, Type)] = &[
    ("body", Type::Int),
    ("position", Type::Point3D),
    ("orientation", Type::Quaternion3D),
    ("velocity", Type::Vector3D),
    ("angular-velocity", Type::Vector3D),
];
pub const PHYSICS_FORCE_FIELD3D_FIELDS: &[(&str, Type)] = &[
    ("center", Type::Point3D),
    ("size", Type::Vector3D),
    ("rotation", Type::Vector3D),
    ("radius", Type::Float),
    ("acceleration", Type::Vector3D),
    ("attraction", Type::Float),
    ("drag", Type::Float),
    ("group-mask", Type::Int),
    ("priority", Type::Int),
    ("replace-gravity", Type::Bool),
];
pub const NAVIGATION_LINK3D_FIELDS: &[(&str, Type)] =
    &[("from-node", Type::Int), ("to-node", Type::Int)];
pub const NAVIGATION_LINK3D_OPTIONS: &[(&str, Type)] = &[
    ("enabled", Type::Bool),
    ("two-way", Type::Bool),
    ("penalty", Type::Float),
];

pub const PATH3D_INTERPOLATION: &[(&str, &str)] = &[
    ("linear", "Straight segments between waypoints"),
    ("catmull-rom", "Smooth curve through each waypoint"),
];

pub const PATH3D_SWEEP_PROFILES: &[(&str, &str)] = &[
    ("none", "Keep the path as a centerline"),
    ("ribbon", "Sweep a flat, two-sided strip"),
    ("tube", "Sweep a circular section along the path"),
];

pub const SCENE_SECTION_PLANE_FIELDS: &[(&str, Type)] =
    &[("point", Type::Point3D), ("normal", Type::Vector3D)];
pub const SCENE_SECTION_PLANE_OPTIONAL_FIELDS: &[(&str, Type)] = &[("cap-color", Type::Color)];

pub const SCENE_FOG_VOLUME_FIELDS: &[(&str, Type)] = &[
    ("position", Type::Point3D),
    ("size", Type::Vector3D),
    ("density", Type::Float),
    ("color", Type::Color),
];

pub const SCENE_FOG_VOLUME_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("parent", Type::String),
    ("parent-node", Type::String),
    ("fog-shape", Type::String),
    ("visible", Type::Bool),
    ("layers", Type::Int),
    ("yaw", Type::Float),
    ("pitch", Type::Float),
    ("roll", Type::Float),
    ("fog-height-enabled", Type::Bool),
    ("fog-height-start", Type::Float),
    ("fog-height-end", Type::Float),
    ("fog-noise-amount", Type::Float),
    ("fog-noise-scale", Type::Float),
    ("fog-noise-offset", Type::Vector3D),
];

pub const FOG_VOLUME_SHAPES: &[(&str, &str)] = &[
    ("box", "Box, optionally rotated by yaw, pitch and roll"),
    ("sphere", "Sphere or ellipsoid with the specified size"),
];

pub const SCENE_REFLECTION_FIELDS: &[(&str, Type)] =
    &[("position", Type::Point3D), ("box-size", Type::Vector3D)];

pub const SCENE_REFLECTION_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("clear-color", Type::Color),
    ("capture-skybox", Type::Bool),
    ("capture-sections", Type::Bool),
    ("parent", Type::String),
    ("parent-node", Type::String),
    ("source", Type::String),
    ("texture", Type::String),
    ("capture-size", Type::Int),
    ("capture-revision", Type::Int),
    ("refresh-mode", Type::String),
    ("time-slicing", Type::String),
    ("layers", Type::Int),
    ("box-offset", Type::Vector3D),
    ("visible", Type::Bool),
    ("yaw", Type::Float),
    ("pitch", Type::Float),
    ("roll", Type::Float),
    ("intensity", Type::Float),
    ("parallax-correction", Type::Bool),
    ("debug-view", Type::Bool),
];

pub const REFLECTION_REFRESH_MODES: &[(&str, &str)] = &[
    (
        "first-frame",
        "Capture once, then refresh when capture-revision changes",
    ),
    ("on-change", "Refresh after a change to the captured scene"),
    ("every-frame", "Capture each time the viewport renders"),
];

pub const HEIGHTFIELD_EXTENSION: &str = "png";
pub const MESH_LOADER_INPUTS: &[(&str, Type)] = &[
    ("source", Type::String),
    ("active", Type::Bool),
    ("revision", Type::Int),
    ("auto-lod", Type::Bool),
    ("lightmap-uv", Type::Bool),
    ("instance-table", Type::InstanceTable3D),
];

pub const MESH_LOADER_OUTPUTS: &[(&str, Type)] = &[
    ("asset", Type::MeshAsset3D),
    ("scene-model", Type::SceneModel3D),
    ("bounds", Type::Bounds3D),
    ("world-bounds", Type::Bounds3D),
    ("status", Type::String),
    ("error", Type::String),
    ("request-revision", Type::Int),
];

pub const LOADER_OUTPUTS: &[(&str, Type)] = &[
    ("status", Type::String),
    ("scene-model", Type::SceneModel3D),
];

const REPEATER_3D_OUTPUTS: &[(&str, Type)] =
    &[("scene-model", Type::SceneModel3D), ("count", Type::Int)];

/// Parent of each declarative physics item.
pub fn spatial_physics_parents(kind: &str) -> &'static [&'static str] {
    match kind {
        "RigidBody3D" | "PhysicsJoint3D" | "CharacterController3D" | "Trigger3D" => {
            &["SceneView3D"]
        }
        "CollisionShape3D" => &["Node3D", "Model3D", "RigidBody3D", "Trigger3D"],
        _ => &[],
    }
}

pub const AREA_2D_OCCUPANCY_FIELDS: &[(&str, Type)] = &[
    ("overlap-count", Type::Int),
    ("overlap-handles", Type::IntList),
    ("overlap-tags", Type::StringList),
];

pub fn area_2d_occupancy_property(kind: &str, name: &str) -> Option<Type> {
    if kind != "Area2D" {
        return None;
    }
    AREA_2D_OCCUPANCY_FIELDS
        .iter()
        .find_map(|(field, ty)| (*field == name).then(|| ty.clone()))
}
pub const AREA_2D_SHAPES: &[(&str, &str)] = &[
    ("rectangle", "Rectangle filling the area bounds"),
    (
        "ellipse",
        "Ellipse filling the bounds, or a circle for square bounds",
    ),
    ("capsule", "Capsule along the longer side of the bounds"),
];

pub fn area_2d_event(kind: ItemKind, name: &str) -> bool {
    kind.declaration()
        .event(name)
        .is_some_and(|decl| decl.route == crate::item_schema::EventRoute::Area)
}
pub fn spatial_physics_event(kind: ItemKind, name: &str) -> bool {
    kind.declaration()
        .event(name)
        .is_some_and(|decl| decl.route == crate::item_schema::EventRoute::Spatial)
}

pub const SCENE_ENVIRONMENT_FIELDS: &[(&str, Type)] = &[
    ("scene-background", Type::Color),
    ("depth-test", Type::Bool),
    ("ambient-color", Type::Color),
    ("ambient-intensity", Type::Float),
    ("environment", Type::String),
    ("environment-intensity", Type::Float),
    ("environment-yaw", Type::Float),
    ("environment-pitch", Type::Float),
    ("environment-roll", Type::Float),
    ("environment-skybox", Type::Bool),
    ("skybox-source", Type::String),
    ("skybox-texture", Type::String),
    ("skybox-yaw", Type::Float),
    ("skybox-intensity", Type::Float),
    ("skybox-blur", Type::Float),
    ("fog-color", Type::Color),
    ("fog-near", Type::Float),
    ("fog-far", Type::Float),
    ("fog-density", Type::Float),
    ("shadows", Type::Bool),
    ("shadow-map-size", Type::Int),
    ("shadow-cascades", Type::Int),
    ("shadow-distance", Type::Float),
    ("scene-hdr", Type::Bool),
    ("scene-exposure", Type::Float),
    ("scene-tone-map", Type::SceneToneMap),
];

pub const SCENE_MOUNT_PROPERTIES: &[(&str, Type)] = &[
    ("position", Type::Point3D),
    ("orientation", Type::Quaternion3D),
    ("scale", Type::Vector3D),
    ("pivot", Type::Point3D),
    ("opacity", Type::Float),
    ("visible", Type::Bool),
];

pub fn scene_mount_property(name: &str) -> Option<Type> {
    SCENE_MOUNT_PROPERTIES
        .iter()
        .find_map(|(field, ty)| (*field == name).then(|| ty.clone()))
}

const LOADER3D_OUTPUTS: &[(&str, Type)] = &[
    ("status", Type::String),
    ("scene-model", Type::SceneModel3D),
    ("progress", Type::Float),
];

pub fn loader_outputs(kind: &str) -> &'static [(&'static str, Type)] {
    match kind {
        "Loader" => LOADER_OUTPUTS,
        "Loader3D" => LOADER3D_OUTPUTS,
        "Repeater3D" => REPEATER_3D_OUTPUTS,
        _ => &[],
    }
}

pub fn loader_output_type(kind: &str, property: &str) -> Option<Type> {
    loader_outputs(kind)
        .iter()
        .find(|(name, _)| *name == property)
        .map(|(_, ty)| ty.clone())
}

pub fn mesh_loader_output_type(kind: &str, property: &str) -> Option<Type> {
    if kind != "MeshLoader3D" {
        return None;
    }
    MESH_LOADER_OUTPUTS
        .iter()
        .find(|(name, _)| *name == property)
        .map(|(_, ty)| ty.clone())
}

pub fn animation_value_type(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Int
            | Type::Float
            | Type::Length
            | Type::Color
            | Type::Brush
            | Type::Point3D
            | Type::Vector3D
            | Type::Quaternion3D
    )
}

pub const OBJ_EXTENSION: &str = "obj";
pub const MESH_SOURCE_EXTENSIONS: &[&str] = &["glb", "gltf", OBJ_EXTENSION, HEIGHTFIELD_EXTENSION];
