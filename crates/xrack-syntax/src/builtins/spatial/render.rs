//! Texture imports, geometry, cameras, lights and render settings.

use crate::ast::Type;

pub const TEXTURE_URL_OPTIONS: &[(&str, &str)] = &[(
    "generate-mipmaps",
    "Build filtered mip levels for a cubemap with only a base level",
)];

pub const MESH_URL_OPTIONS: &[(&str, &str)] = &[
    ("auto-lod", "Generate mesh levels of detail"),
    (
        "lightmap-uv",
        "Generate independent nonoverlapping UV charts for lightmap baking",
    ),
];

pub const SCENE_BAKE_ROLES: &[(&str, &str)] = &[
    (
        "auto",
        "Contribute and receive an atlas region when eligible (default)",
    ),
    (
        "receiver",
        "Require an atlas region and contribute to baking",
    ),
    (
        "contributor",
        "Contribute shadows and bounced light without an atlas region",
    ),
    ("excluded", "Keep the model outside the offline bake"),
];

pub const LIGHTMAP_MODES: &[(&str, &str)] = &[
    (
        "indirect",
        "Replace ambient diffuse lighting and keep real-time direct lighting",
    ),
    (
        "diffuse",
        "Replace all diffuse lighting and keep view-dependent specular",
    ),
    (
        "mixed",
        "Combine a mixed bake with the lights still evaluated in real time",
    ),
];

pub const SCENE_RENDER_MODES: &[(&str, &str)] = &[
    (
        "offscreen",
        "Render into a texture and compose it in paint order.",
    ),
    (
        "inline",
        "Draw eligible viewports directly into the window in paint order.",
    ),
    (
        "underlay",
        "Draw a window's direct child viewport behind ordinary window content.",
    ),
    (
        "overlay",
        "Draw a window's direct child viewport above ordinary window content.",
    ),
];

pub const SCENE_OIT_METHODS: &[(&str, &str)] = &[
    ("sorted", "Sort transparent submeshes by camera depth."),
    (
        "weighted",
        "Approximate order-independent blending with weighted accumulation.",
    ),
    (
        "linked-list",
        "Sort visible fragments per pixel, with weighted fallback when the fragment budget is exceeded.",
    ),
];

pub const SCENE_BLOOM_BLEND_MODES: &[(&str, &str)] = &[
    ("additive", "Add bloom radiance before tone mapping"),
    (
        "screen",
        "Lift dark scene colors and preserve existing highlights",
    ),
    ("soft-light", "Brighten midtones with a soft-light curve"),
    (
        "replace",
        "Display only the bloom contribution and lens flare",
    ),
];

pub const SCENE_MATERIAL_DEBUG_MODES: &[(&str, &str)] = &[
    ("none", "Show regular material shading"),
    ("base-color", "Show resolved base color without lighting"),
    ("roughness", "Show sampled material roughness"),
    ("metalness", "Show sampled material metalness"),
    ("emission", "Show emitted material radiance"),
    (
        "ambient-occlusion",
        "Show combined material and screen-space visibility",
    ),
    ("normals", "Encode the resolved world-space normal as RGB"),
    ("tangents", "Encode the world-space material tangent as RGB"),
    (
        "binormals",
        "Encode the world-space material binormal as RGB",
    ),
    ("f0", "Show reflectance at perpendicular incidence"),
    ("diffuse", "Show only the diffuse lighting contribution"),
    ("specular", "Show only the specular lighting contribution"),
    ("shadow-occlusion", "Show direct shadow visibility"),
];

pub const SCENE_SHADOW_PRECISIONS: &[(&str, &str)] = &[
    ("depth32", "Use 32-bit floating-point shadow depth"),
    ("depth16", "Use 16-bit normalized shadow depth"),
];

pub const SCENE_RENDER_FORMATS: &[(&str, &str)] = &[
    (
        "rgba8",
        "8-bit sRGB viewport output for ordinary composition",
    ),
    (
        "rgba16f",
        "16-bit float linear viewport output for materials and effects",
    ),
    (
        "rgba32f",
        "32-bit float linear viewport output on GPUs with float32 filtering",
    ),
];

pub const SCENE_RENDER_OVERRIDES: &[(&str, &str)] = &[
    ("none", "Render the default 3D viewport passes."),
    (
        "disable-internal-passes",
        "Produce the viewport from explicit scene captures and WGSL effects.",
    ),
];

pub const TEMPORAL_AA_MODES: &[(&str, &str)] = &[
    ("blend", "Blend the current and previous raw frames"),
    (
        "motion-vectors",
        "Reproject visible surfaces with motion and depth",
    ),
];

pub const REFLECTION_TIME_SLICING: &[(&str, &str)] = &[
    (
        "none",
        "Capture and prefilter the whole cubemap in one frame",
    ),
    (
        "individual-faces",
        "Capture one face per frame, then prefilter one face per frame",
    ),
    (
        "all-faces-at-once",
        "Capture all faces, then progressively publish each complete roughness mip",
    ),
];

pub const SCENE_MESH_VERTEX_FIELDS: &[(&str, Type)] = &[
    ("position", Type::Point3D),
    ("normal", Type::Vector3D),
    ("tangent", Type::Vector3D),
    ("tangent-sign", Type::Float),
    ("u", Type::Float),
    ("v", Type::Float),
    ("u1", Type::Float),
    ("v1", Type::Float),
    ("color", Type::Color),
];

pub const SCENE_SKIN_WEIGHT_FIELDS: &[(&str, Type)] = &[
    ("vertex", Type::Int),
    ("joint", Type::Int),
    ("weight", Type::Float),
];

pub const SCENE_MORPH_DELTA_FIELDS: &[(&str, Type)] =
    &[("target", Type::String), ("vertex", Type::Int)];

pub const SCENE_MORPH_DELTA_CHANNELS: &[(&str, Type)] = &[
    ("position", Type::Vector3D),
    ("normal", Type::Vector3D),
    ("tangent", Type::Vector3D),
    ("binormal", Type::Vector3D),
    ("u", Type::Float),
    ("v", Type::Float),
    ("u1", Type::Float),
    ("v1", Type::Float),
    ("color-r", Type::Float),
    ("color-g", Type::Float),
    ("color-b", Type::Float),
    ("color-a", Type::Float),
];

pub const SCENE_MESH_TOPOLOGIES: &[(&str, &str)] = &[
    (
        "triangles",
        "Independent groups of three vertices (default)",
    ),
    (
        "triangle-strip",
        "Connected triangles with alternating winding",
    ),
    ("triangle-fan", "Triangles sharing the first vertex"),
    ("points", "Draw each vertex as one point"),
    ("lines", "Independent pairs of vertices"),
    ("line-strip", "Connect neighboring vertices"),
    (
        "line-loop",
        "Connect neighboring vertices and close the contour",
    ),
];

pub const SCENE_MESH_SUBSET_FIELDS: &[(&str, Type)] = &[
    ("offset", Type::Int),
    ("count", Type::Int),
    ("name", Type::String),
];

pub const SCENE_PARAMETRIC_FIELDS: &[(&str, Type)] = &[
    ("shape", Type::String),
    ("width", Type::Float),
    ("height", Type::Float),
    ("depth", Type::Float),
    ("radius", Type::Float),
    ("top-radius", Type::Float),
    ("tube-radius", Type::Float),
    ("segments", Type::Int),
    ("rings", Type::Int),
    ("capped", Type::Bool),
    ("axis-lines", Type::Bool),
    ("grid-xy", Type::Bool),
    ("grid-xz", Type::Bool),
    ("grid-yz", Type::Bool),
    ("text", Type::String),
    ("font", Type::Font),
    ("text-scale", Type::Float),
    ("path", Type::String),
    ("path-scale", Type::Float),
    ("even-odd", Type::Bool),
    ("asynchronous", Type::Bool),
];

pub const SCENE_PARAMETRIC_SHAPES: &[(&str, &str)] = &[
    ("plane", "Subdivided XY plane"),
    (
        "axis-grid",
        "Local coordinate axes and optional XY, XZ, and YZ grid planes",
    ),
    ("box", "Box with six material slots"),
    (
        "sphere",
        "UV sphere with configurable radius and tessellation",
    ),
    ("cylinder", "Cylinder or frustum with optional end caps"),
    ("cone", "Cone with configurable top radius"),
    ("capsule", "Y-aligned capsule with hemispherical ends"),
    (
        "torus",
        "Ring in the XY plane with customizable tube radius",
    ),
    ("text", "Extruded text shaped with the selected font"),
    ("path", "Extruded SVG path with optional holes"),
];

pub const SCENE_PRIMITIVE_MESHES: &[(&str, &str)] = &[
    ("primitive:box", "Unit box centered at its origin"),
    ("primitive:sphere", "Unit-radius sphere"),
    (
        "primitive:rectangle",
        "Two-sided unit rectangle in the XY plane",
    ),
    ("primitive:cylinder", "Capped cylinder centered along Y"),
    ("primitive:cone", "Capped cone from Y = 0 to Y = 1"),
];

pub fn scene_primitive_slots(key: &str) -> Option<&'static [&'static str]> {
    match key {
        "primitive:box" | "primitive:sphere" => Some(&[""]),
        "primitive:rectangle" => Some(&["surface"]),
        "primitive:cylinder" => Some(&["side", "top", "bottom"]),
        "primitive:cone" => Some(&["side", "base"]),
        _ => None,
    }
}

pub const ITEM_2D_BILLBOARD_MODES: &[(&str, &str)] = &[
    ("none", "Use the authored 3D orientation"),
    (
        "screen-aligned",
        "Face the drawing or picking camera and follow its roll",
    ),
    (
        "screen-pixels",
        "Face the camera with a fixed size in logical viewport pixels",
    ),
    (
        "screen-pixels-clamped",
        "Keep a fixed-size panel inside the active view while its anchor is visible",
    ),
    (
        "upright",
        "Face the camera around world Y and remain vertical",
    ),
];

pub const SCENE_CAMERA_LENS_BOUNDS: [&str; 4] =
    ["camera-left", "camera-right", "camera-bottom", "camera-top"];

pub const SCENE_CAMERA_LENS_FLOATS: &[&str] = &[
    "field-of-view",
    "near-clip",
    "far-clip",
    "orthographic-height",
    "orthographic-width",
    SCENE_CAMERA_LENS_BOUNDS[0],
    SCENE_CAMERA_LENS_BOUNDS[1],
    SCENE_CAMERA_LENS_BOUNDS[2],
    SCENE_CAMERA_LENS_BOUNDS[3],
];

pub const SCENE_CAMERA_KINDS: &[(&str, &str)] = &[
    ("custom", "Use the camera-projection matrix"),
    (
        "perspective",
        "Perspective camera with an angular field of view",
    ),
    (
        "orthographic",
        "Orthographic camera with a fixed world-space height",
    ),
    (
        "frustum",
        "Perspective camera with explicit near-plane bounds",
    ),
];

pub const SCENE_CAMERA_CLIP_SPACES: &[(&str, &str)] = &[
    ("webgpu", "Clip depth from zero to one"),
    ("opengl", "Clip depth from minus one to one"),
];

pub const SCENE_CAMERA_FOV_AXES: &[(&str, &str)] = &[
    (
        "vertical",
        "Hold the vertical field of view fixed as the viewport resizes",
    ),
    (
        "horizontal",
        "Hold the horizontal field of view fixed as the viewport resizes",
    ),
];

pub const SCENE_LIGHT_KINDS: &[(&str, &str)] = &[
    ("directional", "Illuminate uniformly with a parallel light"),
    (
        "point",
        "Illuminate from a position with distance attenuation",
    ),
    (
        "spot",
        "Illuminate through a cone with distance attenuation",
    ),
];

pub const SCENE_LIGHT_FALLOFF_FIELDS: [&str; 3] =
    ["constant-fade", "linear-fade", "quadratic-fade"];

pub const SCENE_LIGHT_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("constant-fade", Type::Float),
    ("linear-fade", Type::Float),
    ("quadratic-fade", Type::Float),
    ("ambient-color", Type::Color),
    ("layers", Type::Int),
    ("casts-shadow", Type::Bool),
    ("shadow-filter", Type::String),
    ("shadow-sampling", Type::String),
    ("shadow-strength", Type::Float),
    ("shadow-radius", Type::Float),
    ("shadow-world-radius", Type::Float),
    ("shadow-bias", Type::Float),
    ("shadow-map-far", Type::Float),
    ("shadow-map-size", Type::Int),
    ("shadow-map-precision", Type::String),
    ("shadow-cascades", Type::Int),
    ("shadow-split-1", Type::Float),
    ("shadow-split-2", Type::Float),
    ("shadow-split-3", Type::Float),
    ("shadow-split-balance", Type::Float),
    ("shadow-cascade-blend", Type::Float),
    ("shadow-lock-texels", Type::Bool),
    ("bake-mode", Type::String),
    ("scope", Type::String),
    ("parent", Type::String),
    ("visible", Type::Bool),
];

pub const SCENE_LIGHT_BAKE_MODES: &[(&str, &str)] = &[
    (
        "disabled",
        "Keep the light entirely real-time in a mixed bake (default)",
    ),
    (
        "indirect",
        "Bake bounced light and keep the direct light real-time",
    ),
    ("all", "Bake direct diffuse light and bounces"),
];

pub const SCENE_SHADOW_FILTERS: &[(&str, &str)] = &[
    ("hard", "Compare one shadow texel"),
    (
        "bilinear",
        "Blend the four neighboring depth comparisons (default)",
    ),
    ("pcf4", "Soften the shadow with four filtered taps"),
    ("pcf8", "Soften the shadow with eight filtered taps"),
    ("pcf16", "Soften the shadow with sixteen filtered taps"),
    ("pcf32", "Soften the shadow with thirty-two disk samples"),
    ("pcf64", "Soften the shadow with sixty-four disk samples"),
    (
        "pcss",
        "Search for blockers and vary the penumbra with receiver distance",
    ),
];

pub const SCENE_SHADOW_SAMPLING: &[(&str, &str)] = &[
    (
        "fixed",
        "Use the same PCF kernel orientation at every texel (default)",
    ),
    (
        "blue-noise",
        "Rotate the PCF kernel with stable blue noise in light space",
    ),
];

pub const SCENE_LIGHT_FIELDS: &[(&str, Type)] = &[
    ("kind", Type::String),
    ("x", Type::Float),
    ("y", Type::Float),
    ("z", Type::Float),
    ("yaw", Type::Float),
    ("elevation", Type::Float),
    ("intensity", Type::Float),
    ("color", Type::Color),
    ("range", Type::Float),
    ("inner-angle", Type::Float),
    ("outer-angle", Type::Float),
];
