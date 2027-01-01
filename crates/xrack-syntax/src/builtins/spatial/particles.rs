//! Particle emitters, bursts, affectors and sprite playback.

use crate::ast::Type;

pub const SCENE_PARTICLE_FIELDS: &[(&str, Type)] = &[
    ("position", Type::Point3D),
    ("color", Type::Color),
    ("size", Type::Float),
    ("lifetime", Type::Float),
];

pub const SCENE_PARTICLE_EMISSION_ANIMATION_FIELDS: &[(&str, Type)] = &[
    ("mesh", Type::String),
    ("mesh-asset", Type::MeshAsset3D),
    ("node", Type::String),
    ("clip", Type::String),
    ("sample-rate", Type::Float),
    ("position", Type::Point3D),
    ("orientation", Type::Quaternion3D),
    ("scale", Type::Vector3D),
];

pub const SCENE_PARTICLE_EMISSION_KEY_FIELDS: &[(&str, Type)] = &[
    ("time", Type::Float),
    ("position", Type::Point3D),
    ("orientation", Type::Quaternion3D),
];

pub const SCENE_PARTICLE_BURST_FIELDS: &[(&str, Type)] =
    &[("time", Type::Float), ("count", Type::Int)];

pub const SCENE_PARTICLE_BURST_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("duration", Type::Float),
    ("count-variation", Type::Int),
    ("enabled", Type::Bool),
    ("position", Type::Point3D),
    ("orientation", Type::Quaternion3D),
    ("seed", Type::Int),
];

pub const SCENE_PARTICLE_COLOR_VARIATION_FIELDS: &[(&str, Type)] = &[
    ("red", Type::Float),
    ("green", Type::Float),
    ("blue", Type::Float),
    ("alpha", Type::Float),
];

pub const SCENE_PARTICLE_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("emitter-id", Type::String),
    ("follow-emitter", Type::String),
    ("follow-burst-at", Type::String),
    ("emission-loop", Type::Bool),
    ("distance-step", Type::Float),
    ("inherit-velocity", Type::Float),
    ("teleport-limit", Type::Float),
    ("particle-group", Type::String),
    ("parent", Type::String),
    ("parent-node", Type::String),
    ("lifetime-variation", Type::Float),
    ("reversed", Type::Bool),
    ("size-variation", Type::Float),
    ("end-size-variation", Type::Float),
    ("end-size", Type::Float),
    ("start-time", Type::Float),
    ("rate", Type::Float),
    ("max-particles", Type::Int),
    ("velocity", Type::Vector3D),
    ("velocity-spread", Type::Vector3D),
    ("gravity", Type::Vector3D),
    ("fade-in", Type::Float),
    ("fade-out", Type::Float),
    ("fade-in-effect", Type::String),
    ("fade-out-effect", Type::String),
    ("unified-color-variation", Type::Bool),
    ("intensity", Type::Float),
    ("seed", Type::Int),
    ("layers", Type::Int),
    ("enabled", Type::Bool),
    ("sprite", Type::Image),
    ("sprite-frames", Type::Int),
    ("sprite-columns", Type::Int),
    ("sprite-rows", Type::Int),
    ("sprite-first-frame", Type::Int),
    ("sprite-frame", Type::Int),
    ("sprite-duration", Type::Float),
    ("sprite-duration-variation", Type::Float),
    ("sprite-playback", Type::String),
    ("sprite-interpolate", Type::Bool),
    ("sprite-random-start", Type::Bool),
    ("sprite-billboard", Type::Bool),
    ("sprite-offset-x", Type::Float),
    ("sprite-offset-y", Type::Float),
    ("color-table", Type::Image),
    ("particle-blend-mode", Type::String),
    ("particle-sort-mode", Type::String),
    ("depth-bias", Type::Float),
    ("depth-fade-distance", Type::Float),
    ("depth-collision-radius", Type::Float),
    ("depth-restitution", Type::Float),
    ("depth-friction", Type::Float),
    ("depth-bounces", Type::Int),
    ("smoke-density", Type::Float),
    ("light-anisotropy", Type::Float),
    ("emitter-shape", Type::String),
    ("emitter-mesh", Type::String),
    ("emitter-point-source", Type::String),
    ("emitter-point-randomize", Type::Bool),
    ("emitter-point-scale", Type::Vector3D),
    ("emitter-scene-root", Type::String),
    ("emitter-scene-exclude", Type::StringList),
    ("emitter-scene-center", Type::Point3D),
    ("emitter-scene-extents", Type::Vector3D),
    ("emitter-mesh-scale", Type::Vector3D),
    ("emitter-extents", Type::Vector3D),
    ("emitter-fill", Type::Bool),
    ("emitter-yaw", Type::Float),
    ("emitter-pitch", Type::Float),
    ("emitter-roll", Type::Float),
    ("velocity-mode", Type::String),
    ("velocity-cone-angle", Type::Float),
    ("velocity-target", Type::Point3D),
    ("velocity-target-spread", Type::Vector3D),
    ("velocity-target-normalized", Type::Bool),
    ("velocity-target-magnitude", Type::Float),
    ("velocity-speed-variation", Type::Float),
    ("trail-segments", Type::Int),
    ("trail-duration", Type::Float),
    ("trail-end-scale", Type::Float),
    ("trail-fade", Type::Float),
    ("trail-eol-fade", Type::Float),
    ("trail-length", Type::Float),
    ("trail-length-variation", Type::Float),
    ("trail-length-delta-min", Type::Float),
    ("trail-scale-multiplier", Type::Float),
    ("trail-alpha-fade", Type::Float),
    ("trail-texcoord-mode", Type::String),
    ("trail-texcoord-multiplier", Type::Float),
    ("particle-instances-only", Type::Bool),
    ("particle-model", Type::String),
    ("particle-model-scene", Type::SceneModel3D),
    ("particle-align-mode", Type::String),
    ("particle-align-target", Type::Point3D),
    ("particle-rotation", Type::Vector3D),
    ("particle-rotation-variation", Type::Vector3D),
    ("particle-angular-velocity", Type::Vector3D),
    ("particle-angular-velocity-variation", Type::Vector3D),
    ("particle-casts-shadow", Type::Bool),
    ("particle-receives-shadow", Type::Bool),
    ("particle-casts-reflections", Type::Bool),
];

pub const SCENE_PARTICLE_AFFECTOR_FIELDS: &[(&str, Type)] = &[("affector-kind", Type::String)];
pub const SCENE_PARTICLE_INSTANCE_MODEL_FIELDS: &[(&str, Type)] =
    &[("emitter", Type::String), ("model", Type::SceneModel3D)];

pub const SCENE_PARTICLE_AFFECTOR_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("parent", Type::String),
    ("parent-node", Type::String),
    ("particle-group", Type::String),
    ("position", Type::Point3D),
    ("position-variation", Type::Vector3D),
    ("attractor-shape", Type::String),
    ("attractor-extents", Type::Vector3D),
    ("attractor-fill", Type::Bool),
    ("attractor-yaw", Type::Float),
    ("attractor-pitch", Type::Float),
    ("attractor-roll", Type::Float),
    ("attractor-mesh", Type::String),
    ("attractor-point-source", Type::String),
    ("attractor-point-randomize", Type::Bool),
    ("attractor-point-scale", Type::Vector3D),
    ("attractor-scene-root", Type::String),
    ("attractor-scene-exclude", Type::StringList),
    ("attractor-scene-center", Type::Point3D),
    ("attractor-scene-extents", Type::Vector3D),
    ("attractor-mesh-scale", Type::Vector3D),
    ("attractor-samples", Type::Int),
    ("direction", Type::Vector3D),
    ("duration", Type::Float),
    ("duration-variation", Type::Float),
    ("start-age", Type::Float),
    ("hide-at-end", Type::Bool),
    ("radius", Type::Float),
    ("outer-radius", Type::Float),
    ("strength", Type::Float),
    ("angular-speed", Type::Float),
    ("global-amount", Type::Vector3D),
    ("global-pace", Type::Vector3D),
    ("global-pace-start", Type::Vector3D),
    ("unique-amount", Type::Vector3D),
    ("unique-pace", Type::Vector3D),
    ("unique-amount-variation", Type::Float),
    ("unique-pace-variation", Type::Float),
    ("fade-in-duration", Type::Float),
    ("fade-out-duration", Type::Float),
    ("min-size", Type::Float),
    ("max-size", Type::Float),
    ("scale-mode", Type::String),
    ("scale-easing", Type::String),
    ("seed", Type::Int),
    ("layers", Type::Int),
    ("enabled", Type::Bool),
];
pub const PARTICLE_AFFECTOR_KINDS: &[(&str, &str)] = &[
    (
        "attractor",
        "Pull particles toward a destination over a fixed duration",
    ),
    (
        "repeller",
        "Displace particles outward within a falloff region",
    ),
    ("gravity", "Add constant world-space acceleration"),
    (
        "point-rotator",
        "Rotate particles around a shared world-space pivot",
    ),
    (
        "wander",
        "Offset each particle with shared and seeded local waves",
    ),
    (
        "scale",
        "Multiply particle size by a repeating age-based curve",
    ),
];

pub const PARTICLE_SCALE_MODES: &[(&str, &str)] = &[
    ("linear", "Ramp from minimum to maximum each cycle"),
    ("triangle", "Ramp up and down each cycle"),
    ("sine", "Smooth sine wave across the size range"),
    ("abs-sine", "Two smooth positive pulses per cycle"),
    (
        "step",
        "Switch from minimum to maximum halfway through the cycle",
    ),
    (
        "smooth-step",
        "Smoothly interpolate between minimum and maximum",
    ),
];

pub const PARTICLE_SCALE_EASINGS: &[(&str, &str)] = &[
    ("linear", "Constant speed"),
    ("ease-in", "Cubic acceleration"),
    ("ease-out", "Cubic deceleration"),
    ("ease-in-out", "Cubic acceleration and deceleration"),
];

pub const PARTICLE_EMITTER_SHAPES: &[(&str, &str)] = &[
    (
        "points",
        "Emit from positions authored in a CBOR point cloud",
    ),
    ("point", "Emit from the origin"),
    ("mesh", "Emit from the surface of a glTF mesh"),
    (
        "scene",
        "Emit from the visible mesh surfaces in a scene subtree",
    ),
    ("box", "Emit from a box volume or its faces"),
    ("sphere", "Emit from an ellipsoid volume or its surface"),
    (
        "cylinder",
        "Emit from a Y-axis cylinder with an elliptical cross section",
    ),
];

pub const PARTICLE_ATTRACTOR_SHAPES: &[(&str, &str)] = &[
    (
        "points",
        "Attract to positions authored in a CBOR point cloud",
    ),
    (
        "scene",
        "Attract to visible mesh surfaces in a scene subtree",
    ),
    ("point", "Attract to a single point"),
    ("mesh", "Attract to points on a glTF mesh surface"),
    ("box", "Attract to points within a box or on its faces"),
    (
        "sphere",
        "Attract to points within an ellipsoid or on its surface",
    ),
    (
        "cylinder",
        "Attract to points within a cylinder or on its surface",
    ),
];

pub const PARTICLE_SORT_MODES: &[(&str, &str)] = &[
    ("none", "Use the regular particle draw order"),
    ("newest", "Draw the newest particles first"),
    ("oldest", "Draw the oldest particles first"),
    (
        "distance",
        "Draw particles from farthest to nearest in camera depth",
    ),
];

pub const FOLLOW_BURST_EVENTS: &[(&str, &str)] = &[
    (
        "birth",
        "Schedule bursts at the source particle's birth position",
    ),
    (
        "death",
        "Schedule bursts at the source particle's final position",
    ),
];

pub const TRAIL_TEXCOORD_MODES: &[(&str, &str)] = &[
    ("stretch", "Stretch once over the sampled time interval"),
    (
        "fill",
        "Map one texture over the visible world-space trail length",
    ),
    ("relative", "Repeat by world distance from the trail head"),
    ("absolute", "Repeat by world distance traveled since birth"),
];

pub const PARTICLE_FADE_EFFECTS: &[(&str, &str)] = &[
    (
        "opacity",
        "Ramp the particle's opacity across the fade duration",
    ),
    ("scale", "Ramp the particle's size across the fade duration"),
    (
        "none",
        "Keep the particle's opacity and size during the fade interval",
    ),
];

pub const PARTICLE_ALIGNMENT_MODES: &[(&str, &str)] = &[
    (
        "none",
        "Use the particle's authored rotation in world space",
    ),
    (
        "start-velocity",
        "Align local +Z with the particle's initial velocity",
    ),
    (
        "velocity",
        "Align local +Z with the particle's current trajectory, including affectors",
    ),
    (
        "target",
        "Align local +Z with the world-space particle-align-target",
    ),
];

pub const PARTICLE_VELOCITY_MODES: &[(&str, &str)] = &[
    (
        "surface-normal",
        "Emit along the sampled normal. A follower without its own surface uses the source particle's normal.",
    ),
    (
        "surface-reflected",
        "Reflect around the sampled world-space normal. A follower can use the source birth direction at its own speed.",
    ),
    (
        "vector",
        "Apply component-wise variation to the velocity vector",
    ),
    (
        "normalized-vector",
        "Apply direction variation while preserving the nominal speed",
    ),
    (
        "cone",
        "Sample directions within a solid angle around the velocity",
    ),
    (
        "target",
        "Aim at a world-space target with optional distance scaling and signed magnitude",
    ),
];

pub const PARTICLE_BLEND_MODES: &[(&str, &str)] = &[
    (
        "source-over",
        "Composite premultiplied color over the destination",
    ),
    ("additive", "Add emitted light to the destination"),
    ("screen", "Lighten the destination using screen blending"),
    ("multiply", "Darken the destination with a color filter"),
];

pub const PARTICLE_SPRITE_PLAYBACK: &[(&str, &str)] = &[
    ("loop", "Play frames from left to right and loop"),
    ("reverse", "Play frames from right to left and loop"),
    ("ping-pong", "Reverse each time the sequence reaches an end"),
    (
        "ping-pong-reverse",
        "Play a ping-pong sequence starting from the last frame",
    ),
    ("once", "Play once and hold the last frame"),
    (
        "single-frame",
        "Hold the initial frame for the particle lifetime",
    ),
];
