//! Scene view queries, spatial poses, projection and delegate operations.

use super::*;

pub struct SceneViewMethod {
    pub signature: BuiltinSignature,
    pub inputs: &'static [Type],
    pub output: Type,
}

const fn scene_view_method(
    name: &'static str,
    parameters: &'static [&'static str],
    inputs: &'static [Type],
    result: &'static str,
    output: Type,
    documentation: &'static str,
) -> SceneViewMethod {
    SceneViewMethod {
        signature: BuiltinSignature {
            name,
            parameters,
            result: Some(result),
            documentation,
        },
        inputs,
        output,
    }
}

pub fn scene_view_reads_item_sources(method: &str) -> bool {
    matches!(
        method,
        "hit-item"
            | "ray-hit-item"
            | "hit-scene"
            | "ray-hit-scene"
            | "hit-scene-all"
            | "ray-hit-scene-all"
            | "pick-scene-nodes-in-rect"
            | "pick-visible-scene-nodes-in-rect"
    )
}

pub const SCENE_VIEW_METHODS: &[SceneViewMethod] = &[
    scene_view_method(
        "prepared-model",
        &[],
        &[],
        "scenemodel3d",
        Type::SceneModel3D,
        "Returns the scene published by the latest viewport layout, including mounted subtrees and collision shapes. Before layout or while hidden, returns an empty scene.",
    ),
    scene_view_method(
        "render-stats",
        &[],
        &[],
        "renderstats3d",
        Type::RenderStats3D,
        "Returns the latest render sample requested by this viewport's render-stats-revision.",
    ),
    scene_view_method(
        "has-active-camera",
        &[],
        &[],
        "bool",
        Type::Bool,
        "Returns true when this laid-out viewport has a resolved camera, including its orbit camera.",
    ),
    scene_view_method(
        "active-camera",
        &[],
        &[],
        "string",
        Type::String,
        "Returns the resolved camera selector. Unnamed, orbit and unavailable cameras return an empty string.",
    ),
    scene_view_method(
        "active-camera-row",
        &[],
        &[],
        "int",
        Type::Int,
        "Returns the resolved camera's row in the viewport's prepared scene, or -1 for orbit or unavailable cameras.",
    ),
    scene_view_method(
        "active-camera-node",
        &[],
        &[],
        "int",
        Type::Int,
        "Returns the glTF source-node index of the resolved camera, or -1 when there is no glTF source node.",
    ),
    scene_view_method(
        "project",
        &["world: point3d"],
        &[Type::Point3D],
        "projectedpoint3d",
        Type::ProjectedPoint3D,
        "Projects a world point into this view's local logical pixels.",
    ),
    scene_view_method(
        "project-bounds",
        &["bounds: bounds3d"],
        &[Type::Bounds3D],
        "bounds2d",
        Type::Bounds2D,
        "Returns the logical-pixel rectangle of a world box clipped by the camera, viewport scissor and section planes.",
    ),
    scene_view_method(
        "surface-anchor",
        &["point: point2d"],
        &[Type::Point2D],
        "surfaceanchor3d",
        Type::SurfaceAnchor3D,
        "Captures an attachment to a mesh triangle through this view's input camera. A miss or unsupported surface returns an invalid anchor.",
    ),
    scene_view_method(
        "resolve-surface-anchor",
        &["anchor: surfaceanchor3d"],
        &[Type::SurfaceAnchor3D],
        "surfaceanchor3d",
        Type::SurfaceAnchor3D,
        "Resolves the anchor in the current posed input scene. The attachment is retained when the point is temporarily unavailable.",
    ),
    scene_view_method(
        "screen-ray",
        &["point: point2d"],
        &[Type::Point2D],
        "viewray3d",
        Type::ViewRay3D,
        "Returns a world ray at a logical viewport pixel using the primary camera and its scissor.",
    ),
    scene_view_method(
        "input-ray",
        &["point: point2d"],
        &[Type::Point2D],
        "viewray3d",
        Type::ViewRay3D,
        "Returns a world ray using the camera and raster rectangle selected by input-capture.",
    ),
    scene_view_method(
        "world-units-per-pixel",
        &["world: point3d"],
        &[Type::Point3D],
        "float",
        Type::Float,
        "Measures one horizontal logical pixel in world units at this point's depth using the primary view camera. Returns zero outside the camera's depth range.",
    ),
    scene_view_method(
        "input-world-units-per-pixel",
        &["world: point3d"],
        &[Type::Point3D],
        "float",
        Type::Float,
        "Measures one horizontal logical pixel in world units using the camera and raster rectangle selected by input-capture.",
    ),
    scene_view_method(
        "point-visible",
        &["world: point3d", "bias: float"],
        &[Type::Point3D, Type::Float],
        "bool",
        Type::Bool,
        "Tests whether a world point is in view and unobstructed by opaque scene geometry. Bias is a nonnegative distance along the ray in world units.",
    ),
    scene_view_method(
        "unproject",
        &["point: point2d", "depth: float", "fallback: point3d"],
        &[Type::Point2D, Type::Float, Type::Point3D],
        "point3d",
        Type::Point3D,
        "Maps a local point at a positive camera-space depth back to the scene.",
    ),
    scene_view_method(
        "pick",
        &["point: point2d"],
        &[Type::Point2D],
        "string",
        Type::String,
        "Returns the closest visible pickable object's ID.",
    ),
    scene_view_method(
        "pick-node",
        &["point: point2d"],
        &[Type::Point2D],
        "string",
        Type::String,
        "Picks a node and returns its stable reference. Use the reference to target later hit queries or select models in a capture.",
    ),
    scene_view_method(
        "hit",
        &["point: point2d"],
        &[Type::Point2D],
        "hit3d",
        Type::Hit3D,
        "Returns the closest geometric hit using this view's camera. Points and lines use their rendered size.",
    ),
    scene_view_method(
        "hit-item",
        &["point: point2d"],
        &[Type::Point2D],
        "hit3d",
        Type::Hit3D,
        "Picks a live texture source or a controller-enabled Item2D and returns its local logical-pixel position.",
    ),
    scene_view_method(
        "hit-scene",
        &["point: point2d"],
        &[Type::Point2D],
        "hit3d",
        Type::Hit3D,
        "Picks the nearest eligible model or 2D surface through the input camera. Check item-input before sending a touch to an item hit.",
    ),
    scene_view_method(
        "hit-scene-all",
        &["point: point2d"],
        &[Type::Point2D],
        "[hit3d]",
        Type::Hit3DList,
        "Returns models and 2D surfaces along the input ray, nearest first, including those behind other hits.",
    ),
    scene_view_method(
        "hit-all",
        &["point: point2d"],
        &[Type::Point2D],
        "[hit3d]",
        Type::Hit3DList,
        "Returns intersections in nearest-first order.",
    ),
    scene_view_method(
        "hit-row",
        &["point: point2d", "row: int"],
        &[Type::Point2D, Type::Int],
        "hit3d",
        Type::Hit3D,
        "Returns the nearest intersection on the given scene record row.",
    ),
    scene_view_method(
        "hit-subset",
        &["point: point2d", "rows: [int]"],
        &[Type::Point2D, Type::IntList],
        "[hit3d]",
        Type::Hit3DList,
        "Returns intersections on the selected scene record rows.",
    ),
    scene_view_method(
        "hit-node",
        &["point: point2d", "node: string"],
        &[Type::Point2D, Type::String],
        "hit3d",
        Type::Hit3D,
        "Returns the nearest intersection on a node selected by its stable reference.",
    ),
    scene_view_method(
        "hit-node-subset",
        &["point: point2d", "nodes: [string]"],
        &[Type::Point2D, Type::StringList],
        "[hit3d]",
        Type::Hit3DList,
        "Returns nearest-first hits for the stable node references. Invalid and duplicate references are ignored.",
    ),
    scene_view_method(
        "hit-instance",
        &[
            "point: point2d",
            "row: int",
            "mesh-node: int",
            "instance: int",
        ],
        &[Type::Point2D, Type::Int, Type::Int, Type::Int],
        "hit3d",
        Type::Hit3D,
        "Tests an individual scene instance addressed by its hit indices.",
    ),
    scene_view_method(
        "pick-instance-reference",
        &["point: point2d"],
        &[Type::Point2D],
        "string",
        Type::String,
        "Picks a mesh placement or GPU instance and returns its opaque reference.",
    ),
    scene_view_method(
        "resolve-instance-reference",
        &["reference: string"],
        &[Type::String],
        "instance3d",
        Type::Instance3D,
        "Resolves a saved instance reference to its current placement and indices.",
    ),
    scene_view_method(
        "hit-instance-reference",
        &["point: point2d", "reference: string"],
        &[Type::Point2D, Type::String],
        "hit3d",
        Type::Hit3D,
        "Intersects the exact mesh placement or GPU instance selected by its reference.",
    ),
    scene_view_method(
        "ray-pick-instance-reference",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float],
        "string",
        Type::String,
        "Picks a mesh placement or GPU instance by world ray and returns its opaque reference.",
    ),
    scene_view_method(
        "ray-hit-instance-reference",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
            "reference: string",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float, Type::String],
        "hit3d",
        Type::Hit3D,
        "Intersects only the mesh placement or GPU instance selected by its reference along a world ray.",
    ),
    scene_view_method(
        "ray-hit",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float],
        "hit3d",
        Type::Hit3D,
        "Traces a world-space ray using the view's layers and selected mesh detail.",
    ),
    scene_view_method(
        "ray-hit-item",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float],
        "hit3d",
        Type::Hit3D,
        "Traces a world-space ray to a live texture source or a controller-enabled Item2D and returns its local logical-pixel position.",
    ),
    scene_view_method(
        "ray-hit-scene",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float],
        "hit3d",
        Type::Hit3D,
        "Picks the nearest model or 2D surface on a world-space ray using the input viewport's layers and filters.",
    ),
    scene_view_method(
        "ray-hit-scene-all",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float],
        "[hit3d]",
        Type::Hit3DList,
        "Returns models and 2D surfaces on a world-space ray, nearest first, using the input viewport's layers and filters.",
    ),
    scene_view_method(
        "ray-hit-all",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float],
        "[hit3d]",
        Type::Hit3DList,
        "Returns the view's world-ray intersections in nearest-first order.",
    ),
    scene_view_method(
        "ray-hit-row",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
            "row: int",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float, Type::Int],
        "hit3d",
        Type::Hit3D,
        "Tests a single authored row using the view's selected mesh detail.",
    ),
    scene_view_method(
        "ray-hit-subset",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
            "rows: [int]",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float, Type::IntList],
        "[hit3d]",
        Type::Hit3DList,
        "Traces a world-space ray against a list of authored rows.",
    ),
    scene_view_method(
        "ray-hit-node",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
            "node: string",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float, Type::String],
        "hit3d",
        Type::Hit3D,
        "Traces a world-space ray against the node selected by its stable reference.",
    ),
    scene_view_method(
        "ray-hit-node-subset",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
            "nodes: [string]",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float, Type::StringList],
        "[hit3d]",
        Type::Hit3DList,
        "Traces a world-space ray against stable node references and orders hits nearest first.",
    ),
    scene_view_method(
        "ray-hit-instance",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
            "row: int",
            "mesh-node: int",
            "instance: int",
        ],
        &[
            Type::Point3D,
            Type::Vector3D,
            Type::Float,
            Type::Int,
            Type::Int,
            Type::Int,
        ],
        "hit3d",
        Type::Hit3D,
        "Traces a world-space ray against an addressed instance in this view.",
    ),
    scene_view_method(
        "closest-point",
        &["origin: point3d", "radius: float"],
        &[Type::Point3D, Type::Float],
        "hit3d",
        Type::Hit3D,
        "Finds the nearest pickable triangle within a world-space radius, respecting the view's section plane and retaining the closest point on a cut edge.",
    ),
    scene_view_method(
        "closest-point-row",
        &["origin: point3d", "radius: float", "row: int"],
        &[Type::Point3D, Type::Float, Type::Int],
        "hit3d",
        Type::Hit3D,
        "Finds the nearest pickable triangle on the given scene row within a world-space radius, respecting the view's section plane.",
    ),
    scene_view_method(
        "closest-point-node",
        &["origin: point3d", "radius: float", "node: string"],
        &[Type::Point3D, Type::Float, Type::String],
        "hit3d",
        Type::Hit3D,
        "Finds the closest pickable point on a stable node within a world-space radius and the current section planes.",
    ),
    scene_view_method(
        "pick-in-rect",
        &["start: point2d", "end: point2d"],
        &[Type::Point2D, Type::Point2D],
        "[int]",
        Type::IntList,
        "Returns rows whose triangles, points or lines intersect a rectangle in local logical pixels.",
    ),
    scene_view_method(
        "pick-nodes-in-rect",
        &["start: point2d", "end: point2d"],
        &[Type::Point2D, Type::Point2D],
        "[string]",
        Type::StringList,
        "Returns stable node references for the same rectangle hits as pick-in-rect. Rows without stable references are omitted.",
    ),
    scene_view_method(
        "pick-visible-in-rect",
        &["start: point2d", "end: point2d"],
        &[Type::Point2D, Type::Point2D],
        "[int]",
        Type::IntList,
        "Samples the frontmost selectable surfaces inside a rectangle in local logical pixels. Uses the displayed input camera and respects opaque occluders. The sampling grid is bounded for large rectangles.",
    ),
    scene_view_method(
        "pick-visible-nodes-in-rect",
        &["start: point2d", "end: point2d"],
        &[Type::Point2D, Type::Point2D],
        "[string]",
        Type::StringList,
        "Returns stable node references for the visible rectangle hits from pick-visible-in-rect.",
    ),
    scene_view_method(
        "pick-scene-nodes-in-rect",
        &["start: point2d", "end: point2d"],
        &[Type::Point2D, Type::Point2D],
        "[string]",
        Type::StringList,
        "Returns stable references to models and mounted Item2D panels intersecting the displayed input rectangle, including obscured surfaces.",
    ),
    scene_view_method(
        "pick-visible-scene-nodes-in-rect",
        &["start: point2d", "end: point2d"],
        &[Type::Point2D, Type::Point2D],
        "[string]",
        Type::StringList,
        "Returns stable references to frontmost models and mounted Item2D panels sampled within the displayed input rectangle.",
    ),
];

/// Read-only properties of nodes whose transforms are present in a prepared scene.
pub const SCENE_NODE_POSE_PROPERTIES: &[(&str, Type)] = &[
    ("node-reference", Type::String),
    ("world-pose-ready", Type::Bool),
    ("world-position", Type::Point3D),
    ("world-orientation", Type::Quaternion3D),
    ("world-transform", Type::Transform3D),
    ("world-scale", Type::Vector3D),
    ("world-basis-x", Type::Vector3D),
    ("world-basis-y", Type::Vector3D),
    ("world-basis-z", Type::Vector3D),
    ("bounds", Type::Bounds3D),
    ("world-bounds", Type::Bounds3D),
    ("forward", Type::Vector3D),
    ("right", Type::Vector3D),
    ("up", Type::Vector3D),
];

pub const CHARACTER_STATE_PROPERTIES: &[(&str, Type)] = &[
    ("body-handle", Type::Int),
    ("collisions", Type::Int),
    ("grounded", Type::Bool),
    ("support-body", Type::Int),
    ("carried-motion", Type::Vector3D),
    ("air-jumps-left", Type::Int),
    ("air-jump-count", Type::Int),
];

pub const TRIGGER_OCCUPANCY_PROPERTIES: &[(&str, Type)] = &[
    ("overlap-count", Type::Int),
    ("overlap-handles", Type::IntList),
];

pub fn trigger_occupancy_property(name: &str) -> Option<Type> {
    TRIGGER_OCCUPANCY_PROPERTIES
        .iter()
        .find_map(|(field, ty)| (*field == name).then(|| ty.clone()))
}

pub fn character_state_property(name: &str) -> Option<Type> {
    CHARACTER_STATE_PROPERTIES
        .iter()
        .find_map(|(field, ty)| (*field == name).then(|| ty.clone()))
}

pub const fn scene_node_pose_owner(kind: ItemKind) -> bool {
    kind.is_spatial() && !matches!(kind, ItemKind::CollisionShape3D | ItemKind::PhysicsJoint3D)
}

pub fn scene_node_pose_property(name: &str) -> Option<Type> {
    SCENE_NODE_POSE_PROPERTIES
        .iter()
        .find_map(|(field, ty)| (*field == name).then(|| ty.clone()))
}

pub fn scene_node_pose_property_for(kind: ItemKind, name: &str) -> Option<Type> {
    if scene_node_pose_owner(kind) && (name != "bounds" || kind == ItemKind::Model3D) {
        scene_node_pose_property(name).or_else(|| match kind {
            ItemKind::CharacterController3D => character_state_property(name),
            ItemKind::Trigger3D => trigger_occupancy_property(name),
            _ => None,
        })
    } else {
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SpatialBoundsProperty {
    Local,
    World,
}

impl SpatialBoundsProperty {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "bounds" => Some(Self::Local),
            "world-bounds" => Some(Self::World),
            _ => None,
        }
    }
}

pub struct SpatialPoseMethod {
    pub signature: BuiltinSignature,
    pub ty: Type,
}

const fn spatial_pose_method(
    name: &'static str,
    ty: Type,
    documentation: &'static str,
) -> SpatialPoseMethod {
    let (parameters, result): (&[&str], &str) = match ty {
        Type::Point3D => (&["point: point3d", "fallback?: point3d"], "point3d"),
        _ => (&["vector: vector3d", "fallback?: vector3d"], "vector3d"),
    };
    SpatialPoseMethod {
        signature: BuiltinSignature {
            name,
            parameters,
            result: Some(result),
            documentation,
        },
        ty,
    }
}

pub const SCENE_NODE_POSE_METHODS: &[SpatialPoseMethod] = &[
    spatial_pose_method(
        "map-position-to-world",
        Type::Point3D,
        "Maps a local point into the prepared scene using the node's full affine transform. When unavailable, returns fallback or the original point.",
    ),
    spatial_pose_method(
        "map-position-from-world",
        Type::Point3D,
        "Maps a world point into this node using its inverse affine transform. When unavailable, returns fallback or the original point.",
    ),
    spatial_pose_method(
        "map-vector-to-world",
        Type::Vector3D,
        "Maps a local displacement using the full world basis, including scale, reflection and shear. When unavailable, returns fallback or the original vector.",
    ),
    spatial_pose_method(
        "map-vector-from-world",
        Type::Vector3D,
        "Maps a world displacement using the inverse basis. When unavailable, returns fallback or the original vector.",
    ),
    spatial_pose_method(
        "map-direction-to-world",
        Type::Vector3D,
        "Rotates a local direction by the world orientation and preserves its length. When unavailable, returns fallback or the original direction.",
    ),
    spatial_pose_method(
        "map-direction-from-world",
        Type::Vector3D,
        "Rotates a world direction by the inverse world orientation and preserves its length. When unavailable, returns fallback or the original direction.",
    ),
];

pub const CAMERA_VIEWPORT_METHODS: &[SpatialPoseMethod] = &[
    spatial_pose_method(
        "map-to-viewport",
        Type::Point3D,
        "Projects a world point through this camera into normalized viewport coordinates. X and Y are measured from the top-left. Z is signed distance from the near plane along the ray.",
    ),
    spatial_pose_method(
        "map-from-viewport",
        Type::Point3D,
        "Maps normalized viewport X and Y and signed near-plane ray distance Z back to a world point using this camera.",
    ),
];

pub fn camera_viewport_method(name: &str) -> Option<&'static SpatialPoseMethod> {
    CAMERA_VIEWPORT_METHODS
        .iter()
        .find(|method| method.signature.name == name)
}

pub const SCENE_TEXTURE_SIZE_PROPERTIES: [&str; 2] =
    ["effective-texture-width", "effective-texture-height"];

pub fn scene_texture_size_axis(name: &str) -> Option<usize> {
    SCENE_TEXTURE_SIZE_PROPERTIES
        .iter()
        .position(|&axis| axis == name)
}

pub const SCENE_TOUCH_METHOD: BuiltinSignature = BuiltinSignature {
    name: "set-touchpoint",
    parameters: &[
        "source: string",
        "position: point2d",
        "id: int",
        "pressed: bool",
    ],
    result: None,
    documentation: "Sends a programmatic touch in source-panel logical pixels to a TouchArea, push button, CheckBox, RadioButton, Switch, Slider, RangeSlider, or Dial in an attached texture source or controller-enabled Item2D.",
};

pub const SCENE_HIT_TOUCH_METHOD: BuiltinSignature = BuiltinSignature {
    name: "set-hit-touchpoint",
    parameters: &["hit: hit3d", "id: int", "pressed: bool"],
    result: None,
    documentation: "Sends a programmatic touch to the 2D surface of a hit with item-input enabled. A hit without an input target cancels the contact. Release on another surface does not activate either control.",
};

pub const SCENE_REPEATER_MODEL_ACCESS: &str = "delegate-model-access";
pub const SCENE_REPEATER_READ_WRITE: &str = "read-write";
pub const SCENE_REPEATER_ACCESS_MODES: &[(&str, &str)] = &[
    ("read-only", "Delegates can read linked model fields"),
    (
        SCENE_REPEATER_READ_WRITE,
        "Delegates can write through explicit two-way model links",
    ),
];

pub fn scene_repeater_event_types(delegate: &str) -> [Type; 2] {
    [Type::Int, Type::Record(format!("{delegate}Handle").into())]
}

pub const SCENE_REPEATER_METHODS: &[BuiltinSignature] = &[
    BuiltinSignature {
        name: "object-at",
        parameters: &["index: int"],
        result: Some("delegate handle"),
        documentation: "Returns a handle to the published delegate at this zero-based index. The handle follows its row until removal.",
    },
    COMPONENT_IS_MOUNTED,
    COMPONENT_GET,
    COMPONENT_SET,
    COMPONENT_CALL,
];

pub const SCENE_LOADER_METHODS: &[BuiltinSignature] = &[
    BuiltinSignature {
        name: "item",
        parameters: &["component?: string"],
        result: Some("component handle"),
        documentation: "Returns a handle to the currently mounted declared component of the requested type. A type is required if the declared candidates differ.",
    },
    COMPONENT_IS_MOUNTED,
    COMPONENT_GET,
    COMPONENT_SET,
    COMPONENT_CALL,
];
