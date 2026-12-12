//! Global syntax forms. Element members are resolved by xrack_ir::builtin_schema.
#[cfg(test)]
pub(crate) use xrack_ir::builtin_properties::builtin_property_names as property_names;
pub(crate) use xrack_parser::builtins::{
    BuiltinSignature as BuiltinFunction, POSITION_CHILD_METHOD,
};
pub(crate) fn builtin_function(name: &str) -> Option<&'static BuiltinFunction> {
    FUNCTIONS.iter().find(|function| function.name == name)
}

pub(crate) const FUNCTIONS: &[BuiltinFunction] = &[
    BuiltinFunction {
        name: "@tr",
        parameters: &["id: string literal", "named arguments..."],
        result: Some("string"),
        documentation: "Looks up a Fluent message in the current locale. Supply arguments as `name: value`.",
    },
    BuiltinFunction {
        name: "@image-url",
        parameters: &["path: string literal", "nine-slice(...) (optional)"],
        result: Some("image"),
        documentation: "Loads an image relative to the source file. An optional `nine-slice(...)` argument defines the image's slice margins.",
    },
    BuiltinFunction {
        name: "@mesh-url",
        parameters: &[
            "path: string literal",
            "auto-lod (optional)",
            "lightmap-uv (optional)",
        ],
        result: Some("string"),
        documentation: "Loads glTF with materials and animations, imports a Wavefront OBJ with MTL materials, or builds terrain from an 8-bit or 16-bit grayscale PNG. Paths are relative to the source file. Returns a SceneView3D mesh key. The auto-lod option generates simpler variants within a mesh error budget, including sampled skinning and morph positions. The lightmap-uv option unwraps static geometry into an independent UV channel before optional LOD generation.",
    },
    BuiltinFunction {
        name: "@texture-url",
        parameters: &["path: string literal", "generate-mipmaps (optional)"],
        result: Some("string"),
        documentation: "Prepares a PNG, JPEG, still WebP, or 2D KTX2 with GPU blocks or Basis Universal for a 3D material or post-effect input. KTX/KTX2 cubemaps can be used in shader inputs, as a reflection probe texture, or in SceneView3D.skybox-texture. Use generate-mipmaps to build linear-light mip levels for a cubemap with only a base level. Existing authored mips are retained. The path is relative to the source file. A cubemap can also use a %p face pattern or six paths separated by semicolons in +X, -X, +Y, -Y, +Z, -Z order. Materials and effects can share the uploaded texture.",
    },
    BuiltinFunction {
        name: "@shader-url",
        parameters: &["path: string literal"],
        result: Some("string"),
        documentation: "Validates an XRack WGSL post-effect relative to the source file for SceneView3D.scene-effect or a pass in scene-effects. Define scene_effect(uv: vec2<f32>) -> vec4<f32> for a fullscreen pass, or define scene_effect_vertex(position: vec4<f32>, uv: vec2<f32>) -> XrEffectVertex and scene_effect(vertex: XrEffectVertex) for custom positions and interpolated fields. Built-in helpers expose color, named buffers, depth, texture sizes and parameters. scene_effect_frame(), scene_effect_time(), and scene_effect_delta_time() read the viewport effect clock. Set scene-effect-animate for continuous frames. Declare struct EffectUniforms and call effect_uniforms() to read the record bound to SceneView3D.scene-effect-uniforms or a pass's uniforms field. scene_buffer_color_lod(index, uv, lod) samples a 2D mip level. scene_buffer_cubemap_lod(index, direction, lod) samples a KTX cubemap in a 3D direction. scene_buffer_volume(index, uvw) samples a TextureData3D buffer in normalized coordinates. scene_buffer_color_grad(index, uv, dx, dy) selects the level from UV gradients and supports max-anisotropy from the buffer record. scene_uv_dx() and scene_uv_dy() provide the fullscreen gradients. A capture buffer can read a named scene-captures target with attachment color, depth, normal-roughness, base-color-metalness or emissive-occlusion. Use scene_surface(uv) for the viewport surface and scene_buffer_world_position(index, uv) for a named depth attachment and its capture camera. scene_has_camera(), scene_view_matrix(), scene_projection_matrix(), and scene_inverse_projection_matrix() expose the active viewport or capture camera to the shader.",
    },
    BuiltinFunction {
        name: "@material-shader-url",
        parameters: &["path: string literal"],
        result: Some("string"),
        documentation: "Validates a WGSL material shader relative to the source file. Use the returned key in a model material or a scene-captures override-material. For a scene capture or subpass in augment mode, define scene_capture_augment(input: XrMaterialInput, surface: XrMaterialSurface, index: u32) -> vec4<f32> in a separate WGSL file. capture_augment_parameters() reads the capture record's augment-parameters vector. Declare CaptureAugmentUniforms in WGSL and use capture_augment_uniforms() to read the capture or subpass augment-uniforms record by name. capture_augment_texture(index, uv), capture_augment_texture_lod(index, uv, lod) and capture_augment_texture_world_position(index, uv) read its augment-textures. Material inputs can use material_texture_lod(index, uv, lod) for 2D textures and material_cubemap_lod(index, direction, lod) for KTX cubemaps. Use material_volume(index, uvw) for TextureData3D. The material_texture_grad and capture_augment_texture_grad helpers accept explicit UV gradients and respect max-anisotropy. UV gradients are available as input.uv0_dx, input.uv0_dy, input.uv1_dx and input.uv1_dy. Optional hooks are scene_material(input: XrMaterialInput, surface: XrMaterialSurface) -> XrMaterialSurface, scene_vertex(input: XrVertexInput) -> vec3<f32>, scene_light(input: XrLightInput, response: XrLightResponse) -> XrLightResponse and scene_ambient(input: XrAmbientInput, diffuse: vec3<f32>) -> vec3<f32>. Lighting hooks apply to lit materials. A vertex program uses a positive shader-displacement bound. Both inputs expose instance_data, instance_index and instance_color. XrVertexInput.instance_transform is the instance world matrix. In a fragment hook, material_texture_world_position(index, uv) reconstructs position from a named depth attachment.",
    },
    BuiltinFunction {
        name: "@sky-shader-url",
        parameters: &["path: string literal"],
        result: Some("string"),
        documentation: "Validates a WGSL sky shader relative to the source. Set the sky record's shader field to this key, and implement scene_sky(direction: vec3<f32>, parameters: vec3<f32>) -> vec3<f32>. The direction is normalized and the result is scene-linear HDR radiance. shader-parameters supplies the second argument. Declare struct SkyUniforms and call sky_uniforms() to read the shader-uniforms record by name. shader-textures supplies image, cubemap and volume slots for sky_texture, sky_cubemap and sky_volume. Each helper has a _lod form for explicit mip level sampling.",
    },
    BuiltinFunction {
        name: "@instance-table-url",
        parameters: &["path: string literal"],
        result: Some("instancetable3d"),
        documentation: "Loads a Qt Quick 3D XML InstanceTable or QtIR .bin file relative to the source. Negative scale can mirror an instance. Bind the result to a model row's instance-table field. The value exposes loaded and count, and the row may limit rendering with instance-count-override. The same table can drive a read-only ListView or for loop.",
    },
    BuiltinFunction {
        name: "@text-file",
        parameters: &["path: string literal"],
        result: Some("string"),
        documentation: "Embeds a UTF-8 text asset relative to the declaring .xr file, including its line endings. Declare the file in xr_ui_library(assets = [...]). The compiled UI can use it after the original file is moved.",
    },
    BuiltinFunction {
        name: "@particle-shape-url",
        parameters: &["path: string literal"],
        result: Some("string"),
        documentation: "Loads a QQ3D_SHAPE version 1 CBOR point cloud relative to the source. Bind it to emitter-point-source or attractor-point-source with shape set to points.",
    },
    BuiltinFunction {
        name: "@environment-url",
        parameters: &["path: string literal"],
        result: Some("string"),
        documentation: "Loads a Radiance .hdr environment or a .ktx/.ktx2 color cubemap relative to the source. Bind the filtered resource to environment, skybox-source, or a reflection probe.",
    },
    BuiltinFunction {
        name: "@markdown",
        parameters: &["source: string literal"],
        result: Some("styled-text"),
        documentation: "Parses Markdown into styled text at compile time.",
    },
    BuiltinFunction {
        name: "@linear-gradient",
        parameters: &["angle: degrees", "color stops..."],
        result: Some("brush"),
        documentation: "Creates a linear gradient. Specify the angle with `deg` and optionally give each color stop a percentage position.",
    },
    BuiltinFunction {
        name: "@radial-gradient",
        parameters: &["shape: circle", "color stops..."],
        result: Some("brush"),
        documentation: "Creates a circular gradient. Each color stop can have a percentage position.",
    },
];

pub(crate) const CHILDREN_DOC: &str = "Places the caller's child elements at this point in a component. Their bindings still use the caller's scope.";
