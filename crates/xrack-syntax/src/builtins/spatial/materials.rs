//! Material channel selectors, PBR properties and texture sampling.

use crate::ast::Type;

/// Map properties that accept RGBA channel selectors. The boolean allows RGB.
pub const SCENE_MATERIAL_CHANNEL_FIELDS: &[(&str, bool)] = &[
    ("base-color-channel", true),
    ("emissive-channel", true),
    ("metalness-channel", false),
    ("roughness-channel", false),
    ("glossiness-channel", false),
    ("opacity-channel", false),
    ("height-channel", false),
    ("iridescence-channel", false),
    ("iridescence-thickness-channel", false),
    ("sheen-roughness-channel", false),
    ("diffuse-transmission-channel", false),
    ("occlusion-channel", false),
    ("specular-channel", false),
    ("specular-color-channel", true),
    ("transmission-channel", false),
    ("thickness-channel", false),
    ("clearcoat-channel", false),
    ("clearcoat-roughness-channel", false),
];

pub const SCALAR_TEXTURE_CHANNELS: &[(&str, &str)] = &[
    ("r", "Read the red channel"),
    ("g", "Read the green channel"),
    ("b", "Read the blue channel"),
    ("a", "Read the alpha channel"),
];

pub const COLOR_TEXTURE_CHANNELS: &[(&str, &str)] = &[
    ("rgb", "Use the texture color and alpha"),
    SCALAR_TEXTURE_CHANNELS[0],
    SCALAR_TEXTURE_CHANNELS[1],
    SCALAR_TEXTURE_CHANNELS[2],
    SCALAR_TEXTURE_CHANNELS[3],
];

pub const SCENE_VERTEX_MASK_FIELDS: &[&str] = &[
    "vertex-metalness-channel",
    "vertex-roughness-channel",
    "vertex-occlusion-channel",
    "vertex-specular-channel",
    "vertex-normal-channel",
    "vertex-clearcoat-channel",
    "vertex-clearcoat-roughness-channel",
    "vertex-clearcoat-normal-channel",
    "vertex-transmission-channel",
    "vertex-thickness-channel",
];

pub const SCENE_VERTEX_MASK_CHANNELS: &[(&str, &str)] = &[
    ("none", "Use the material factor without a vertex mask"),
    SCALAR_TEXTURE_CHANNELS[0],
    SCALAR_TEXTURE_CHANNELS[1],
    SCALAR_TEXTURE_CHANNELS[2],
    SCALAR_TEXTURE_CHANNELS[3],
];

pub const SCENE_MATERIAL_FIELDS: &[(&str, Type)] = &[
    ("source-material", Type::MeshMaterial3D),
    ("opacity", Type::Float),
    ("invert-opacity-map-value", Type::Bool),
    ("height-amount", Type::Float),
    ("sheen-color", Type::Color),
    ("sheen-roughness", Type::Float),
    ("subsurface", Type::Float),
    ("subsurface-radius", Type::Float),
    ("hair-strength", Type::Float),
    ("hair-tangent", Type::Vector3D),
    ("diffuse-transmission", Type::Float),
    ("diffuse-transmission-color", Type::Color),
    ("iridescence-factor", Type::Float),
    ("iridescence-index-of-refraction", Type::Float),
    ("iridescence-thickness-minimum", Type::Float),
    ("iridescence-thickness-maximum", Type::Float),
    ("min-height-map-samples", Type::Int),
    ("max-height-map-samples", Type::Int),
    ("material-shader", Type::String),
    ("light-probe", Type::String),
    ("shader-parameters", Type::Vector3D),
    ("shader-displacement", Type::Float),
    ("material-workflow", Type::String),
    ("glossiness", Type::Float),
    ("point-size", Type::Float),
    ("line-width", Type::Float),
    ("normal-strength", Type::Float),
    ("clearcoat-normal-strength", Type::Float),
    ("enabled", Type::Bool),
    ("vertex-colors", Type::Bool),
    ("base-color", Type::Color),
    ("metalness", Type::Float),
    ("anisotropy-strength", Type::Float),
    ("anisotropy-rotation", Type::Float),
    ("roughness", Type::Float),
    ("emissive-color", Type::Color),
    ("emissive-factor", Type::Vector3D),
    ("emissive-strength", Type::Float),
    ("alpha-mode", Type::String),
    ("blend-mode", Type::String),
    ("depth-draw-mode", Type::String),
    ("cull-mode", Type::String),
    ("alpha-cutoff", Type::Float),
    ("unlit", Type::Bool),
    ("clearcoat", Type::Float),
    ("clearcoat-roughness", Type::Float),
    ("transmission", Type::Float),
    ("index-of-refraction", Type::Float),
    ("occlusion-amount", Type::Float),
    ("specular-amount", Type::Float),
    ("specular-tint", Type::Float),
    ("specular-color", Type::Color),
    ("thickness", Type::Float),
    ("attenuation-color", Type::Color),
    ("attenuation-distance", Type::Float),
    ("dispersion", Type::Float),
    ("fresnel-power", Type::Float),
    ("fresnel-scale", Type::Float),
    ("fresnel-bias", Type::Float),
    ("fresnel-scale-bias-enabled", Type::Bool),
    ("clearcoat-fresnel-power", Type::Float),
    ("clearcoat-fresnel-scale", Type::Float),
    ("clearcoat-fresnel-bias", Type::Float),
    ("clearcoat-fresnel-scale-bias-enabled", Type::Bool),
];

pub const SCENE_MATERIAL_MAP_FIELDS: &[&str] = &[
    "base-color-map",
    "opacity-map",
    "height-map",
    "iridescence-map",
    "iridescence-thickness-map",
    "sheen-color-map",
    "sheen-roughness-map",
    "diffuse-transmission-map",
    "diffuse-transmission-color-map",
    "metallic-roughness-map",
    "metalness-map",
    "roughness-map",
    "glossiness-map",
    "emissive-map",
    "occlusion-map",
    "normal-map",
    "clearcoat-map",
    "clearcoat-roughness-map",
    "clearcoat-normal-map",
    "transmission-map",
    "specular-map",
    "specular-color-map",
    "specular-reflection-map",
    "thickness-map",
    "anisotropy-map",
];

pub const SCENE_TEXTURE_UV_TRANSFORM_FIELDS: &[&str] = &[
    "uv-scale-u",
    "uv-scale-v",
    "uv-pivot-u",
    "uv-pivot-v",
    "uv-offset-u",
    "uv-offset-v",
    "uv-rotation",
    "uv-flip-u",
    "uv-flip-v",
];

pub const SCENE_TEXTURE_FIELDS: &[(&str, Type)] = &[
    ("source", Type::String),
    ("data", Type::TextureData2D),
    ("wrap-u", Type::String),
    ("wrap-v", Type::String),
    ("min-filter", Type::String),
    ("mag-filter", Type::String),
    ("mip-filter", Type::String),
    ("max-anisotropy", Type::Int),
    ("uv-set", Type::Int),
    ("uv-scale-u", Type::Float),
    ("uv-scale-v", Type::Float),
    ("uv-pivot-u", Type::Float),
    ("uv-pivot-v", Type::Float),
    ("uv-offset-u", Type::Float),
    ("uv-offset-v", Type::Float),
    ("uv-rotation", Type::Float),
    ("uv-flip-u", Type::Bool),
    ("uv-flip-v", Type::Bool),
];

pub const SCENE_SKY_FIELDS: &[(&str, Type)] = &[
    ("enabled", Type::Bool),
    ("shader", Type::String),
    ("shader-parameters", Type::Vector3D),
    ("ibl-samples", Type::Int),
    ("ibl-render-frames", Type::Int),
    ("skybox-mode", Type::String),
    ("sky-horizon-color", Type::Color),
    ("sky-top-color", Type::Color),
    ("sky-curve", Type::Float),
    ("sky-energy", Type::Float),
    ("ground-horizon-color", Type::Color),
    ("ground-bottom-color", Type::Color),
    ("ground-curve", Type::Float),
    ("ground-energy", Type::Float),
    ("sun-color", Type::Color),
    ("sun-curve", Type::Float),
    ("sun-energy", Type::Float),
    ("sun-latitude", Type::Float),
    ("sun-longitude", Type::Float),
    ("sun-angle-min", Type::Float),
    ("sun-angle-max", Type::Float),
    ("resolution", Type::Int),
];

pub const SHADER_EFFECT_TEXTURE_LIMIT: usize = 16;

pub const SHADER_UNIFORM_TYPES: &[Type] = &[
    Type::Bool,
    Type::Int,
    Type::Float,
    Type::Length,
    Type::Percent,
    Type::Point2D,
    Type::Vector2D,
    Type::Point3D,
    Type::Vector3D,
    Type::Color,
    Type::Quaternion3D,
    Type::Transform2D,
];

pub const SCENE_SKYBOX_MODES: &[(&str, &str)] = &[
    ("cubemap", "Sample the sky cubemap"),
    (
        "screen-space-full",
        "Evaluate the sky shader at the viewport raster resolution",
    ),
    (
        "screen-space-half",
        "Evaluate the sky shader at half resolution per axis",
    ),
    (
        "screen-space-quarter",
        "Evaluate the sky shader at quarter resolution per axis",
    ),
];

pub const SCENE_TEXTURE_WRAP: &[(&str, &str)] = &[
    ("repeat", "Tile at the UV boundary"),
    ("clamp", "Extend the edge texels"),
    ("mirror", "Mirror every other tile"),
];

pub const SCENE_TEXTURE_FILTER: &[(&str, &str)] = &[
    ("nearest", "Select the nearest texel"),
    ("linear", "Interpolate between neighboring texels"),
];

pub const SCENE_TEXTURE_MIPS: &[(&str, &str)] = &[
    ("none", "Use only the source level"),
    ("nearest", "Select the nearest mip level"),
    ("linear", "Interpolate between mip levels"),
];

pub const SCENE_MATERIAL_BLEND_MODES: &[(&str, &str)] = &[
    ("source-over", "Composite with source alpha"),
    ("screen", "Lighten using inverted multiplication"),
    ("multiply", "Darken by multiplying colors"),
];

pub const SCENE_DEPTH_DRAW_MODES: &[(&str, &str)] = &[
    (
        "opaque-only",
        "Write depth for opaque and alpha-cutout meshes",
    ),
    ("always", "Write depth for every surviving color fragment"),
    ("never", "Keep depth testing and disable depth writes"),
    (
        "opaque-prepass",
        "Write depth for opaque texels in a dedicated pass",
    ),
];

pub const SCENE_CULL_MODES: &[(&str, &str)] = &[
    ("back", "Discard back-facing triangles"),
    ("front", "Discard front-facing triangles"),
    ("none", "Render and pick both sides"),
];

pub const SCENE_MATERIAL_WORKFLOWS: &[(&str, &str)] = &[
    (
        "metallic-roughness",
        "Principled metallic and roughness factors",
    ),
    (
        "specular-glossiness",
        "Independent diffuse albedo, specular color, and glossiness",
    ),
];

pub const SCENE_ALPHA_MODES: &[(&str, &str)] = &[
    (
        "default",
        "Keep source alpha when other settings enable blending",
    ),
    ("opaque", "Opaque surface with depth writes"),
    ("mask", "Cut out surfaces below alpha-cutoff"),
    ("blend", "Composite partially transparent surfaces"),
];
