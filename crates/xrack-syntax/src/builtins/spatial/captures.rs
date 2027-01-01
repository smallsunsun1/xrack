//! Pass inputs, captures, depth and blend state.

use crate::ast::Type;

pub const SCENE_CAPTURE_FIELDS: &[(&str, Type)] = &[("name", Type::String)];
pub const SCENE_CAPTURE_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("camera", Type::String),
    ("reflection-plane", Type::String),
    ("color-source", Type::String),
    ("color-format", Type::String),
    ("mipmaps", Type::Bool),
    ("material-data-format", Type::String),
    ("material-data-1-format", Type::String),
    ("material-data-2-format", Type::String),
    ("augment-shader", Type::String),
    ("augment-parameters", Type::Vector3D),
    ("render-extensions", Type::StringList),
    ("render-extension-revision", Type::Int),
    ("combine-attachments", Type::Bool),
    ("skybox", Type::Bool),
    ("preserve-color", Type::Bool),
    ("preserve-depth-stencil", Type::Bool),
    ("discard-depth-stencil", Type::Bool),
    ("multisample-count", Type::Int),
    ("attachment-reset-revision", Type::Int),
    ("depth-source", Type::String),
    ("depth-clear", Type::Float),
    ("stencil-clear", Type::Int),
    ("stencil-source", Type::String),
    ("renderables", Type::String),
    ("layers", Type::Int),
    ("scale", Type::Float),
    ("background", Type::Color),
    ("enabled", Type::Bool),
];

pub const SCENE_SCISSOR_FIELDS: &[(&str, Type)] = &[
    ("x", Type::Length),
    ("y", Type::Length),
    ("width", Type::Length),
    ("height", Type::Length),
    ("enabled", Type::Bool),
];

pub const SCENE_CAPTURE_SUBPASS_FIELDS: &[(&str, Type)] = &[
    ("layers", Type::Int),
    ("renderables", Type::String),
    ("material-mode", Type::String),
    ("augment-shader", Type::String),
    ("augment-parameters", Type::Vector3D),
    ("enabled", Type::Bool),
];

pub const SCENE_CAPTURE_MATERIAL_MODES: &[(&str, &str)] = &[
    (
        "inherit",
        "Use the local override or inherit the capture material and augmentation",
    ),
    (
        "original",
        "Use the model's original material without capture augmentation",
    ),
    (
        "override",
        "Use the local override without inheriting the capture material or augmentation",
    ),
    (
        "augment",
        "Use the model's material with the subpass's own augment shader and inputs",
    ),
];

pub const SCENE_MODEL_SELECTION_FIELDS: &[(&str, Type)] = &[
    ("include", Type::StringList),
    ("exclude", Type::StringList),
    ("recursive", Type::Bool),
];

pub const SCENE_CAPTURE_RECT_FIELDS: &[&str] = &["x", "y", "width", "height"];

pub const SCENE_CAPTURE_PIPELINE_FIELDS: &[(&str, Type)] = &[
    ("enabled", Type::Bool),
    ("depth-test", Type::Bool),
    ("depth-write", Type::Bool),
    ("depth-compare", Type::String),
    ("color-write", Type::Bool),
    ("polygon-mode", Type::String),
    ("cull-mode", Type::String),
    ("blend-mode", Type::String),
    ("blend-constant", Type::Color),
];

pub const SCENE_CAPTURE_POLYGON_MODES: &[(&str, &str)] = &[
    ("fill", "Rasterize the complete triangle surface"),
    ("line", "Rasterize triangle edges as a wireframe"),
];

pub const SCENE_CAPTURE_STENCIL_FIELDS: &[(&str, Type)] = &[
    ("enabled", Type::Bool),
    ("reference", Type::Int),
    ("read-mask", Type::Int),
    ("write-mask", Type::Int),
    ("compare", Type::String),
    ("fail", Type::String),
    ("depth-fail", Type::String),
    ("pass", Type::String),
];

pub const SCENE_CAPTURE_STENCIL_OPS: &[(&str, &str)] = &[
    ("keep", "Preserve the existing stencil value"),
    ("zero", "Write zero"),
    ("replace", "Write the stencil reference"),
    ("invert", "Invert each selected bit"),
    ("increment-clamp", "Increment up to 255"),
    ("decrement-clamp", "Decrement down to zero"),
    ("increment-wrap", "Increment, wrapping from 255 to zero"),
    ("decrement-wrap", "Decrement, wrapping from zero to 255"),
];

pub const SCENE_CAPTURE_DEPTH_COMPARES: &[(&str, &str)] = &[
    ("material", "Use the material's depth comparison"),
    ("never", "Reject every fragment"),
    ("less", "Accept fragments nearer than the stored depth"),
    ("less-equal", "Accept nearer fragments and equal depth"),
    ("equal", "Accept fragments at the stored depth"),
    ("not-equal", "Reject fragments at the stored depth"),
    ("greater-equal", "Accept farther fragments and equal depth"),
    ("greater", "Accept fragments farther than the stored depth"),
    ("always", "Accept every fragment"),
];

pub const SCENE_CAPTURE_BLENDS: &[(&str, &str)] = &[
    ("material", "Use the material's blend mode"),
    ("replace", "Write incoming color directly"),
    (
        "source-over",
        "Composite premultiplied color over the existing color",
    ),
    ("additive", "Add incoming color to the existing color"),
    ("multiply", "Multiply existing color"),
    ("screen", "Screen blend with existing color"),
];

pub const SCENE_CAPTURE_TARGET_BLEND_ATTACHMENTS: &[(&str, &str)] = &[
    ("color", "Main scene color attachment"),
    ("normal-roughness", "World normal and surface roughness"),
    ("base-color-metalness", "Linear base color and metalness"),
    ("emissive-occlusion", "Linear emissive color and occlusion"),
    ("material-data", "First custom material output"),
    ("material-data-1", "Second custom material output"),
    ("material-data-2", "Third custom material output"),
];

pub const SCENE_CAPTURE_TARGET_BLEND_FIELDS: &[(&str, Type)] = &[
    ("enabled", Type::Bool),
    ("blend-enabled", Type::Bool),
    ("write-mask", Type::Int),
    ("constant", Type::Color),
    ("source-color", Type::String),
    ("destination-color", Type::String),
    ("color-operation", Type::String),
    ("source-alpha", Type::String),
    ("destination-alpha", Type::String),
    ("alpha-operation", Type::String),
];

pub const SCENE_CAPTURE_BLEND_FACTORS: &[(&str, &str)] = &[
    ("zero", "Multiply by zero"),
    ("one", "Multiply by one"),
    ("src", "Multiply by the fragment channels"),
    (
        "one-minus-src",
        "Multiply by one minus the fragment channels",
    ),
    ("src-alpha", "Multiply by the fragment alpha"),
    (
        "one-minus-src-alpha",
        "Multiply by one minus the fragment alpha",
    ),
    ("dst", "Multiply by the attachment channels"),
    (
        "one-minus-dst",
        "Multiply by one minus the attachment channels",
    ),
    ("dst-alpha", "Multiply by the attachment alpha"),
    (
        "one-minus-dst-alpha",
        "Multiply by one minus the attachment alpha",
    ),
    (
        "src-alpha-saturated",
        "Multiply RGB by min(source alpha, 1 - destination alpha)",
    ),
    ("constant", "Multiply by the blend constant"),
    (
        "one-minus-constant",
        "Multiply by one minus the blend constant",
    ),
];

pub const SCENE_CAPTURE_BLEND_OPERATIONS: &[(&str, &str)] = &[
    ("add", "Add the scaled fragment and attachment values"),
    (
        "subtract",
        "Subtract the scaled attachment from the scaled fragment",
    ),
    (
        "reverse-subtract",
        "Subtract the scaled fragment from the scaled attachment",
    ),
    ("min", "Keep the lower unscaled channel value"),
    ("max", "Keep the higher unscaled channel value"),
];

pub const SCENE_CAPTURE_DEPTH_FORMATS: &[(&str, &str)] = &[
    (
        "auto",
        "Choose depth32 or depth24-stencil8 based on stencil use",
    ),
    ("depth16", "16-bit normalized hardware depth"),
    (
        "depth24",
        "Hardware depth with at least 24 bits of precision",
    ),
    ("depth32", "32-bit floating-point hardware depth"),
    (
        "depth24-stencil8",
        "Combined hardware depth with an 8-bit stencil",
    ),
];

pub const SCENE_CAPTURE_RENDERABLES: &[(&str, &str)] = &[
    (
        "all",
        "Render opaque and transparent geometry and Item2D panels",
    ),
    (
        "all-3d",
        "Render opaque and transparent 3D geometry and particles",
    ),
    ("opaque", "Render opaque and alpha-masked geometry"),
    (
        "transparent",
        "Render blended geometry, translucent particles and Item2D panels",
    ),
    (
        "transparent-3d",
        "Render blended 3D geometry and translucent particles",
    ),
    (
        "item2d",
        "Render only Item2D panels using the capture depth and stencil",
    ),
    (
        "skybox",
        "Draw only the skybox against the capture depth and stencil",
    ),
    (
        "none",
        "Compose capture inputs over the background without geometry",
    ),
];

pub const SCENE_EFFECT_FIELDS: &[(&str, Type)] = &[("shader", Type::String)];

pub const SCENE_EFFECT_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("strength", Type::Float),
    ("depth", Type::Bool),
    ("scale", Type::Float),
    ("parameters", Type::Vector3D),
    ("output", Type::String),
    ("input", Type::String),
    ("history", Type::Bool),
    ("output-format", Type::String),
];

pub const SCENE_EFFECT_FORMATS: &[(&str, &str)] = &[
    (
        "rgba32f",
        "Four 32-bit float channels for high-precision linear color and alpha",
    ),
    (
        "rgba16f",
        "Four 16-bit float channels for HDR color and alpha",
    ),
    (
        "rgba8",
        "Four normalized 8-bit channels for linear color and alpha",
    ),
    ("rg32f", "Two 32-bit float data channels"),
    ("rg16f", "Two 16-bit float data channels"),
    ("rg8", "Two normalized 8-bit data channels"),
    ("r32f", "One 32-bit float data channel"),
    ("r16f", "One 16-bit float data channel"),
    ("r16", "One normalized 16-bit data channel"),
    ("r8", "One normalized 8-bit data channel"),
];

pub const SCENE_CAPTURE_ATTACHMENTS: &[(&str, &str)] = &[
    ("color", "Scene-linear HDR color"),
    ("depth", "Raw camera depth, sampled at the nearest pixel"),
    (
        "normal-roughness",
        "World-space normal and material roughness",
    ),
    (
        "base-color-metalness",
        "Linear base color and material metalness",
    ),
    (
        "emissive-occlusion",
        "Linear HDR emission and material occlusion",
    ),
    (
        "material-data",
        "First programmable material data attachment",
    ),
    (
        "material-data-1",
        "Second programmable material data attachment",
    ),
    (
        "material-data-2",
        "Third programmable material data attachment",
    ),
];

pub const SCENE_EFFECT_COLOR_SPACES: &[(&str, &str)] = &[
    ("srgb", "Decode a color texture from sRGB to linear RGB"),
    ("linear", "Read texture channels as linear data"),
];
