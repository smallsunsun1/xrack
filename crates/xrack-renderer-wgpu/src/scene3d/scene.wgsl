struct Material {
    base: vec4<f32>,
    // alpha cutoff, imported material, has base texture, alpha mode
    params: vec4<f32>,
    base_uv: TextureTransform,
    channels: vec4<u32>,
    shader_parameters: vec4<f32>,
    opacity_uv: TextureTransform,
    opacity_sampling: vec4<u32>,
    // Point diameter, line width, base texture UV slot, padding.
    primitive_sizes: vec4<f32>,
    // Metallic, roughness, occlusion strength, shading workflow (0 unlit, 1 MR, 2 SG).
    pbr: vec4<f32>,
    // Emissive RGB and normal strength.
    emissive: vec4<f32>,
    // UV slots for metallic-roughness, emissive, occlusion and normal. -1 means absent.
    map_slots: vec4<f32>,
    // RGB specular multiplier, A specular weight.
    specular: vec4<f32>,
    // IOR-based F0, strength/color UV slots, dielectric tint R.
    dielectric: vec4<f32>,
    // Transmission strength, texture UV slot, IOR roughness scale, dielectric tint G.
    transmission: vec4<f32>,
    // Mesh-space thickness, thickness UV slot, reciprocal IOR, dielectric tint B.
    volume: vec4<f32>,
    // Red and blue reciprocal IORs, followed by their roughness scales.
    spectral: vec4<f32>,
    // Linear attenuation color and world-space reference distance (0 = infinite).
    absorption: vec4<f32>,
    volume_inverse: array<vec4<f32>, 3>,
    transforms: array<TextureTransform, 8>,
    // Schlick power, scale and bias.
    fresnel: vec4<f32>,
    // Directional roughness strength, rotation cosine/sine, map UV slot.
    anisotropy: vec4<f32>,
    anisotropy_uv: TextureTransform,
    shader_texture_flags: vec4<u32>,
    metalness_uv: TextureTransform,
    roughness_uv: TextureTransform,
    metalness_sampling: vec4<u32>,
    roughness_sampling: vec4<u32>,
    reflection_uv: TextureTransform,
    reflection_options: vec4<f32>,
    height_uv: TextureTransform,
    height_sampling: vec4<u32>,
    height_parameters: vec4<f32>,
    film_parameters: vec4<f32>,
    film_factor_uv: TextureTransform,
    film_thickness_uv: TextureTransform,
    film_factor_sampling: vec4<u32>,
    film_thickness_sampling: vec4<u32>,
    sheen_factors: vec4<f32>,
    sheen_color_uv: TextureTransform,
    sheen_roughness_uv: TextureTransform,
    sheen_color_sampling: vec4<u32>,
    sheen_roughness_sampling: vec4<u32>,
    diffuse_transmission_factors: vec4<f32>,
    diffuse_transmission_color_uv: TextureTransform,
    diffuse_transmission_factor_uv: TextureTransform,
    diffuse_transmission_color_sampling: vec4<u32>,
    diffuse_transmission_factor_sampling: vec4<u32>,
}

struct VertexInput {
    @builtin(vertex_index) index: u32,
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
    @location(4) model0: vec4<f32>,
    @location(5) model1: vec4<f32>,
    @location(6) model2: vec4<f32>,
    @location(7) tint: vec4<f32>,
    @location(8) metadata: vec2<u32>,
    @location(9) uv1: vec2<f32>,
    @location(15) instance_data: vec4<f32>,
}

fn morphed_vertex(vertex: VertexInput, delta: MorphDisplacement) -> VertexInput {
    var deformed = vertex;
    deformed.position += delta.position;
    deformed.normal = morph_normal(vertex.normal, delta.normal);
    if morph_settings.geometry.y > 10u {
        deformed.uv += delta.uvs.xy;
        deformed.uv1 += delta.uvs.zw;
        deformed.color = clamp(vertex.color + delta.color, vec4(0.0), vec4(1.0));
    }
    return deformed;
}

override ANISOTROPIC_MATERIAL: bool = false;
override DEBUG_MATERIAL: bool = false;
override LOD_FADE: bool = false;
override ENCODE_SRGB: bool = false;
override ALPHA_COVERAGE: bool = true;
override DIRECT_LIGHTING: bool = false;
override GLOBAL_DIRECTIONAL_COUNT: u32 = 255u;
override LINEAR_INSTANCE_TINT: bool = false;
override MATERIAL_TEXTURE_MAPS: bool = true;
override CUSTOM_BASE_FRESNEL: bool = false;
override CUSTOM_COAT_FRESNEL: bool = false;
override CUSTOM_MATERIAL: bool = false;
override CAPTURE_EFFECT_SURFACE: bool = false;
override CAPTURE_LIT_SURFACE: bool = false;
override CAPTURE_MATERIAL_DATA: u32 = 0u;
override CAPTURE_FULL_PRECISION_DATA: u32 = 0u;
override CAPTURE_AUGMENT: bool = false;
override CAPTURE_AUGMENT_COLOR: bool = false;
override CAPTURE_MATERIAL_OCCLUSION: bool = false;
override USE_VERTEX_COLORS: bool = true;
override REPLACE_INSTANCE_RGB: bool = false;
override APPLY_VERTEX_MASKS: bool = false;
override REMAP_MATERIAL_CHANNELS: bool = false;
override SEPARATE_SURFACE_MAPS: bool = false;
override HEIGHT_MAPPED: bool = false;
override TINTED_DIELECTRIC: bool = false;
override IRIDESCENT_MATERIAL: bool = false;
override SHEEN_MATERIAL: bool = false;
override DIFFUSE_TRANSMISSION_MATERIAL: bool = false;
override NO_DEPTH_EFFECTS: bool = false;
override DEPTHLESS_VIEW: bool = false;
override LIGHT_AMBIENT: bool = false;
override LIMIT_BLEND_TINT: bool = false;
override TANGENT_VERTEX: bool = false;
// Point and line rendering has no surface parameterization to derive a tangent frame.
override NON_TRIANGLE_PRIMITIVE: bool = false;
override UNLIT_PRIMITIVE: bool = false;
override VOLUMETRIC_FOG: bool = false;
override FOG_SCATTERING: bool = false;
override FOG_HEIGHT_PROFILE: bool = false;
override FOG_DENSITY_NOISE: bool = false;
override VOLUME_MATERIAL: bool = false;
override DISPERSION_MATERIAL: bool = false;
override SCREEN_REFLECTIONS: bool = false;
override SCREEN_INDIRECT_LIGHT: bool = false;
override COMPACT_INDIRECT: bool = false;
override PACK_REFLECTION_ATTRIBUTES: bool = false;
override BAKED_LIGHTMAP: bool = false;
override MODEL_PARTICLES: bool = false;
override REVERSE_DEVICE_DEPTH: bool = false;

struct ClearcoatSettings {
    // Amount, roughness, normal strength.
    factors: vec4<f32>,
    // UV slots for amount, roughness and coat normal. -1 means absent.
    map_slots: vec4<f32>,
    transforms: array<TextureTransform, 3>,
    fresnel: vec4<f32>,
}

struct ShadowLight {
    layers: array<vec4<i32>, 2>,
    // Near, far, cascade count, cascade blend (or radial limit for punctual lights).
    parameters: vec4<f32>,
    cascade_ends: vec4<f32>,
    cascade_reference: vec4<f32>,
}

struct ShadowProjections {
    rows: array<mat4x4<f32>, 24>,
    // Native tiles use origin, size and layer. Packed tiles use word offset,
    // row stride, size and the reserved packed-layer sentinel.
    tiles: array<vec4<u32>, 24>,
    // XY projection scales in UV units per world unit before the homogeneous divide.
    uv_scales: array<vec4<f32>, 24>,
    maps: array<ShadowLight, 4>,
}

struct Environment {
    // Intensity and highest valid roughness mip.
    // A negative mip count selects the probe-free path.
    settings: vec4<f32>,
    diffuse: array<vec4<f32>, 9>,
    specular: vec4<f32>,
    // Probe capture position and box projection flag.
    capture: vec4<f32>,
    box_min: vec4<f32>,
    box_max: vec4<f32>,
    sky: XrSkyRadiance,
    // World-to-skybox rows, followed by intensity and blur mip in the first two W lanes.
    skybox: array<vec4<f32>, 3>,
    diffuse_basis: array<vec4<f32>, 3>,
    specular_basis: array<vec4<f32>, 3>,
    box_inverse: array<vec4<f32>, 3>,
}

@group(2) @binding(0) var<uniform> environment: Environment;
@group(2) @binding(1) var probe: texture_cube<f32>;
@group(2) @binding(2) var probe_sampler: sampler;

@group(0) @binding(2) var<uniform> shadows: ShadowProjections;
@group(0) @binding(3) var shadow_depth: texture_depth_2d_array;
@group(0) @binding(4) var shadow_sampler: sampler_comparison;
@group(0) @binding(14) var<storage, read> packed_shadow: array<u32>;
struct OcclusionSamples {
    size: vec2<u32>,
    padding: vec2<u32>,
    samples: array<vec2<f32>>,
}
@group(0) @binding(5) var<storage, read> ambient_occlusion: OcclusionSamples;

@group(0) @binding(6) var opaque_radiance: texture_2d<f32>;
@group(0) @binding(7) var transmission_sampler: sampler;
@group(0) @binding(8) var<storage, read> opaque_depth: array<f32>;

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var<uniform> lighting: Lighting;
@group(1) @binding(0) var<uniform> material: Material;
@group(1) @binding(1) var base_texture: texture_2d<f32>;
@group(1) @binding(2) var base_sampler: sampler;
@group(1) @binding(3) var mr_texture: texture_2d<f32>;
@group(1) @binding(4) var mr_sampler: sampler;
@group(1) @binding(5) var emissive_texture: texture_2d<f32>;
@group(1) @binding(6) var emissive_sampler: sampler;
@group(1) @binding(7) var occlusion_texture: texture_2d<f32>;
@group(1) @binding(8) var occlusion_sampler: sampler;
@group(1) @binding(9) var normal_texture: texture_2d<f32>;
@group(1) @binding(10) var normal_sampler: sampler;
@group(1) @binding(11) var specular_texture: texture_2d<f32>;
@group(1) @binding(12) var specular_sampler: sampler;
@group(1) @binding(13) var specular_color_texture: texture_2d<f32>;
@group(1) @binding(14) var specular_color_sampler: sampler;
@group(1) @binding(15) var transmission_texture: texture_2d<f32>;
@group(1) @binding(16) var transmission_map_sampler: sampler;
@group(1) @binding(17) var thickness_texture: texture_2d<f32>;
@group(1) @binding(18) var thickness_sampler: sampler;
@group(1) @binding(19) var anisotropy_texture: texture_2d<f32>;
@group(1) @binding(20) var anisotropy_sampler: sampler;
@group(1) @binding(21) var coat_amount_texture: texture_2d<f32>;
@group(1) @binding(22) var coat_amount_sampler: sampler;
@group(1) @binding(23) var coat_roughness_texture: texture_2d<f32>;
@group(1) @binding(24) var coat_roughness_sampler: sampler;
@group(1) @binding(25) var coat_normal_texture: texture_2d<f32>;
@group(1) @binding(26) var coat_normal_sampler: sampler;
@group(1) @binding(27) var<uniform> clearcoat: ClearcoatSettings;

// Pack values with the same interpolation to leave room for wireframe barycentrics.
struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) @interpolate(flat) tint: vec4<f32>,
    @location(2) @interpolate(flat) instance_metadata: vec3<u32>,
    @location(3) uvs: vec4<f32>,
    @location(4) color: vec4<f32>,
    @location(6) world_and_lightmap_v: vec4<f32>,
    @location(7) tangent_and_lightmap_u: vec4<f32>,
    @location(9) @interpolate(flat) model_x_and_lightmap_strength: vec4<f32>,
    @location(10) @interpolate(flat) model_y_and_lightmap_blend: vec4<f32>,
    @location(11) @interpolate(flat) model_z: vec3<f32>,
    @location(13) @interpolate(flat) lightmap_atlas: vec4<f32>,
    // Keep instance data inside the 15-varying limit. Vertex attributes
    // have a separate namespace and still read instance_data from slot 15.
    @location(5) @interpolate(flat) instance_data: vec4<f32>,
    // XRack vertex binormal varying
    // XRack wireframe varying
    // XRack linked sample varying
}

@vertex
fn vertex_main(vertex: VertexInput) -> VertexOut {
    return transform_vertex(vertex, vec4<f32>(0.0));
}

@vertex
fn vertex_tangent(vertex: VertexInput, @location(10) tangent: vec4<f32>) -> VertexOut {
    return transform_vertex(vertex, tangent);
}

@vertex
fn vertex_tangent_binormal(vertex: VertexInput, @location(10) tangent: vec4<f32>,
                           @location(12) binormal: vec4<f32>) -> VertexOut {
    return with_explicit_binormal(transform_vertex(vertex, tangent), vertex, binormal.xyz);
}

fn lightmapped(vertex: VertexOut, uv: vec2<f32>, instance: u32) -> VertexOut {
    // The transparent passes bind captured depth here. The baked opaque
    // variant binds the matching instance parameter stream instead.
    let i = instance * 8u;
    var result = vertex;
    result.tangent_and_lightmap_u.w = uv.x;
    result.world_and_lightmap_v.w = uv.y;
    result.lightmap_atlas = vec4<f32>(opaque_depth[i], opaque_depth[i + 1u], opaque_depth[i + 2u], opaque_depth[i + 3u]);
    result.model_x_and_lightmap_strength.w = opaque_depth[i + 4u];
    result.model_y_and_lightmap_blend.w = opaque_depth[i + 5u];
    return result;
}

@vertex
fn vertex_lightmapped(vertex: VertexInput, @location(11) uv: vec2<f32>,
    @builtin(instance_index) instance: u32) -> VertexOut {
    return lightmapped(transform_vertex(vertex, vec4<f32>(0.0)), uv, instance);
}

@vertex
fn vertex_lightmapped_tangent(vertex: VertexInput, @location(10) tangent: vec4<f32>,
    @location(11) uv: vec2<f32>, @builtin(instance_index) instance: u32) -> VertexOut {
    return lightmapped(transform_vertex(vertex, tangent), uv, instance);
}

@vertex
fn vertex_skin(vertex: VertexInput, weights: SkinWeights) -> VertexOut {
    return transform_skinned_vertex(vertex, weights, vec4<f32>(0.0));
}

@vertex
fn vertex_skin_tangent(vertex: VertexInput, weights: SkinWeights, @location(10) tangent: vec4<f32>) -> VertexOut {
    return transform_skinned_vertex(vertex, weights, tangent);
}

fn transform_skinned_vertex(vertex: VertexInput, weights: SkinWeights, tangent: vec4<f32>) -> VertexOut {
    return transform_skin_pose(vertex, skin_transform(weights), tangent);
}

fn transform_skin_pose(vertex: VertexInput, skin: SkinRows, tangent: vec4<f32>) -> VertexOut {
    let linear = skin_columns(skin);
    var deformed = vertex;
    deformed.position = skin_point(skin, vertex.position);
    deformed.normal = skin_normal(linear, vertex.normal);
    let sign = tangent.w * select(1.0, -1.0, determinant(linear) < 0.0);
    return transform_vertex(deformed, vec4<f32>(linear * tangent.xyz, sign));
}

@vertex
fn vertex_morph(vertex: VertexInput) -> VertexOut {
    let delta = morph_displacement(vertex.index, MORPH_FRAME | MORPH_SURFACE);
    return transform_vertex(morphed_vertex(vertex, delta), vec4<f32>(0.0));
}

@vertex
fn vertex_morph_tangent(vertex: VertexInput,
                        @location(10) tangent: vec4<f32>) -> VertexOut {
    let delta = morph_displacement(vertex.index, MORPH_FRAME | MORPH_SURFACE | select(0u, MORPH_BINORMAL, EXPLICIT_BINORMALS));
    let posed = transform_vertex(morphed_vertex(vertex, delta), vec4<f32>(tangent.xyz + delta.tangent, tangent.w));
    return with_explicit_binormal(posed, vertex, rest_binormal(vertex.normal, tangent) + delta.binormal);
}

@vertex
fn vertex_skin_morph(vertex: VertexInput, weights: SkinWeights) -> VertexOut {
    let delta = morph_displacement(vertex.index, MORPH_FRAME | MORPH_SURFACE);
    return transform_skinned_vertex(morphed_vertex(vertex, delta), weights, vec4<f32>(0.0));
}

@vertex
fn vertex_skin_morph_tangent(vertex: VertexInput, weights: SkinWeights,
                             @location(10) tangent: vec4<f32>) -> VertexOut {
    let delta = morph_displacement(vertex.index, MORPH_FRAME | MORPH_SURFACE | select(0u, MORPH_BINORMAL, EXPLICIT_BINORMALS));
    let skin = skin_transform(weights);
    let posed = transform_skin_pose(morphed_vertex(vertex, delta), skin, vec4<f32>(tangent.xyz + delta.tangent, tangent.w));
    let binormal = skin_columns(skin) * (rest_binormal(vertex.normal, tangent) + delta.binormal);
    return with_explicit_binormal(posed, vertex, binormal);
}

const EXPLICIT_BINORMALS: bool = false;

fn rest_binormal(normal: vec3<f32>, tangent: vec4<f32>) -> vec3<f32> {
    let b = cross(normal, tangent.xyz);
    if dot(b, b) <= 1e-16 { return vec3(0.0); }
    return normalize(b) * tangent.w;
}

fn with_explicit_binormal(vertex: VertexOut, original: VertexInput, binormal: vec3<f32>) -> VertexOut {
    var result = vertex;
    // XRack write morph binormal
    return result;
}

fn read_explicit_binormal(vertex: VertexOut) -> vec3<f32> {
    // XRack read morph binormal
    return vec3(0.0);
}

fn mesh_world(vertex: VertexInput, position: vec3<f32>) -> vec4<f32> {
    let local = vec4(xr_displaced_vertex(position, material.shader_parameters, vertex.instance_data,
        xr_instance_number(vertex.metadata.x), vertex.tint, mat3x4(vertex.model0, vertex.model1, vertex.model2)), 1.0);
    return vec4<f32>(
        dot(vertex.model0, local), dot(vertex.model1, local), dot(vertex.model2, local), 1.0,
    );
}

fn mesh_clip(vertex: VertexInput, position: vec3<f32>) -> vec4<f32> {
    return mesh_clip_from_world(mesh_world(vertex, position));
}

fn transform_vertex(vertex: VertexInput, tangent: vec4<f32>) -> VertexOut {
    let world = mesh_world(vertex, vertex.position);
    let center = mesh_clip_from_world(world);
    var clip = xr_point_corner(center, vertex.index, material.primitive_sizes.x, globals.ao.zw);
    // XRack widen color
    let x = vec3<f32>(vertex.model0.x, vertex.model1.x, vertex.model2.x);
    let y = vec3<f32>(vertex.model0.y, vertex.model1.y, vertex.model2.y);
    let z = vec3<f32>(vertex.model0.z, vertex.model1.z, vertex.model2.z);
    // Cofactors include the determinant sign. Remove it for inverse-transpose
    // normals, and apply it to the tangent frame's handedness.
    let orientation = select(1.0, -1.0, (vertex.metadata.x & 4u) != 0u);
    let normal = orientation * (vertex.normal.x * cross(y, z)
        + vertex.normal.y * cross(z, x)
        + vertex.normal.z * cross(x, y));
    let world_tangent = x * tangent.x + y * tangent.y + z * tangent.z;
    var tint = select(vertex.tint, vec4(vec3(1.0), vertex.tint.a), REPLACE_INSTANCE_RGB);
    // Instance tint is flat across a primitive. Convert it once per vertex.
    if LINEAR_INSTANCE_TINT {
        tint = vec4(srgb_to_linear(tint.rgb), tint.a);
    }
    return VertexOut(
        clip, normal, tint,
        vec3(vertex.metadata.x, bitcast<u32>(tangent.w * orientation), vertex.metadata.y),
        vec4(vertex.uv, vertex.uv1), vertex.color, vec4(world.xyz, -1.0), vec4(world_tangent, -1.0),
        vec4(select(vec3<f32>(0.0), x, VOLUME_MATERIAL || ANISOTROPIC_MATERIAL), 0.0),
        vec4(select(vec3<f32>(0.0), y, VOLUME_MATERIAL || ANISOTROPIC_MATERIAL), 0.0),
        select(vec3<f32>(0.0), z, VOLUME_MATERIAL || ANISOTROPIC_MATERIAL),
        vec4<f32>(0.0), vertex.instance_data,
        // XRack vertex binormal rest
        // XRack wireframe corner
        // XRack linked clip depth
    );
}

struct UvDerivatives {
    dx0: vec2<f32>,
    dy0: vec2<f32>,
    dx1: vec2<f32>,
    dy1: vec2<f32>,
}

fn sample_material_map(
    map: texture_2d<f32>, filtering: sampler, vertex: VertexOut, uv: UvDerivatives, slot: f32,
    transform: TextureTransform,
) -> vec4<f32> {
    let second = slot > 0.5;
    let at = texture_uv(transform, select(vertex.uvs.xy, vertex.uvs.zw, second));
    let dx = texture_gradient(transform, select(uv.dx0, uv.dx1, second));
    let dy = texture_gradient(transform, select(uv.dy0, uv.dy1, second));
    if transform.v.w < 2.0 {
        return textureSampleGrad(map, filtering, at, dx, dy);
    }
    return xr_sample_texture_footprint(map, filtering, at, dx, dy, texture_anisotropy(transform));
}

fn material_channel(role: u32) -> u32 {
    return (material.channels[role / 8u] >> (4u * (role % 8u))) & 15u;
}

fn scalar_texel(texel: vec4<f32>, role: u32, fallback: u32) -> f32 {
    if REMAP_MATERIAL_CHANNELS {
        return texel[material_channel(role)];
    }
    return texel[fallback];
}

fn color_texel(texel: vec4<f32>, role: u32) -> vec4<f32> {
    if REMAP_MATERIAL_CHANNELS {
        let channel = material_channel(role);
        if channel < 4u {
            return vec4<f32>(vec3<f32>(texel[channel]), 1.0);
        }
    }
    return texel;
}

const VERTEX_METALNESS: u32 = 0u;
const VERTEX_ROUGHNESS: u32 = 1u;
const VERTEX_OCCLUSION: u32 = 2u;
const VERTEX_SPECULAR: u32 = 3u;
const VERTEX_NORMAL: u32 = 4u;
const VERTEX_CLEARCOAT: u32 = 5u;
const VERTEX_CLEARCOAT_ROUGHNESS: u32 = 6u;
const VERTEX_CLEARCOAT_NORMAL: u32 = 7u;
const VERTEX_TRANSMISSION: u32 = 8u;
const VERTEX_THICKNESS: u32 = 9u;

fn vertex_mask(color: vec4<f32>, role: u32) -> f32 {
    if APPLY_VERTEX_MASKS {
        let channel = (material.channels.z >> (3u * role)) & 7u;
        if channel >= 2u {
            return clamp(color[channel - 2u], 0.0, 1.0);
        }
    }
    return 1.0;
}

struct TangentFrame {
    tangent: vec3<f32>,
    sign: f32,
    binormal: vec3<f32>,
}

fn tangent_frame(vertex: VertexOut) -> TangentFrame {
    return TangentFrame(vertex.tangent_and_lightmap_u.xyz,
        bitcast<f32>(vertex.instance_metadata.y), read_explicit_binormal(vertex));
}

fn frame_binormal(frame: TangentFrame, n: vec3<f32>, t: vec3<f32>) -> vec3<f32> {
    let binormal = frame.binormal - n * dot(frame.binormal, n);
    if EXPLICIT_BINORMALS && dot(binormal, binormal) > 1e-16 {
        return normalize(binormal);
    }
    return cross(n, t) * frame.sign;
}

fn mapped_normal(
    vertex: VertexOut, n: vec3<f32>, uv: UvDerivatives, frame: TangentFrame,
    map: texture_2d<f32>, filtering: sampler, slot: f32, scale: f32, transform: TextureTransform,
) -> vec3<f32> {
    if !MATERIAL_TEXTURE_MAPS || slot < 0.0 || abs(frame.sign) < 0.5 || scale == 0.0 {
        return n;
    }
    let tangent = frame.tangent - n * dot(frame.tangent, n);
    if dot(tangent, tangent) < 0.00000001 {
        return n;
    }
    let t = normalize(tangent);
    let b = frame_binormal(frame, n, t);
    let sample = sample_material_map(map, filtering, vertex, uv, slot, transform).rgb;
    let local = sample * 2.0 - vec3<f32>(1.0);
    let scaled = vec3<f32>(local.xy * scale, local.z);
    // Rescale before normalizing so a large but finite strength cannot overflow the dot product.
    let maximum = max(abs(scaled.x), max(abs(scaled.y), abs(scaled.z)));
    if maximum < 0.00001 {
        return n;
    }
    let direction = scaled / maximum;
    return normalize(t * direction.x + b * direction.y + n * direction.z);
}

fn alternate_tangent_frame(vertex: VertexOut, n: vec3<f32>, uv: UvDerivatives, slot: f32, transform: TextureTransform) -> TangentFrame {
    if NON_TRIANGLE_PRIMITIVE {
        return TangentFrame(vec3(0.0), 0.0, vec3(0.0));
    }
    let px = dpdx(vertex.world_and_lightmap_v.xyz);
    let py = dpdy(vertex.world_and_lightmap_v.xyz);
    let dx = texture_gradient(transform, select(uv.dx0, uv.dx1, slot > 0.5));
    let dy = texture_gradient(transform, select(uv.dy0, uv.dy1, slot > 0.5));
    let determinant = dx.x * dy.y - dx.y * dy.x;
    if abs(determinant) < 0.000000000001 {
        return TangentFrame(vec3<f32>(0.0), 0.0, vec3(0.0));
    }
    let tangent = (px * dy.y - py * dx.y) * sign(determinant);
    let bitangent = (py * dx.x - px * dy.x) * sign(determinant);
    if dot(tangent, tangent) < 0.000000000001 {
        return TangentFrame(vec3<f32>(0.0), 0.0, vec3(0.0));
    }
    let handedness = sign(dot(cross(n, tangent), bitangent));
    return TangentFrame(normalize(tangent), handedness, vec3(0.0));
}

struct AnisotropicLobe {
    axis: vec3<f32>,
    across: vec3<f32>,
    strength: f32,
}

fn brush_direction(vertex: VertexOut, n: vec3<f32>, uv: UvDerivatives, frame: TangentFrame) -> AnisotropicLobe {
    var tangent = frame.tangent - n * dot(frame.tangent, n);
    var handedness = frame.sign;
    if dot(tangent, tangent) <= 1e-8 || abs(handedness) < 0.5 {
        // A model-space direction keeps an unparameterized mesh stable as the camera moves.
        let model_x = vertex.model_x_and_lightmap_strength.xyz;
        let model_y = vertex.model_y_and_lightmap_blend.xyz;
        let axis_x = model_x - n * dot(model_x, n);
        let axis_y = model_y - n * dot(model_y, n);
        tangent = select(axis_y, axis_x, dot(axis_x, axis_x) > 1e-8);
        handedness = select(1.0, -1.0, dot(cross(model_x, model_y), vertex.model_z) < 0.0);
    }
    if dot(tangent, tangent) <= 1e-12 {
        let axis = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.x) < 0.75);
        tangent = axis - n * dot(axis, n);
    }
    let t = normalize(tangent);
    let b = frame_binormal(TangentFrame(t, handedness, frame.binormal), n, t);
    var direction = vec2<f32>(1.0, 0.0);
    var strength = material.anisotropy.x;
    if material.anisotropy.w >= 0.0 {
        let texel = sample_material_map(anisotropy_texture, anisotropy_sampler, vertex, uv,
            material.anisotropy.w, material.anisotropy_uv);
        let at = texel.rg * 2.0 - 1.0;
        if dot(at, at) > 1e-8 {
            direction = normalize(at);
        }
        strength *= texel.b;
    }
    let rotation = material.anisotropy.yz;
    direction = vec2<f32>(
        direction.x * rotation.x - direction.y * rotation.y,
        direction.x * rotation.y + direction.y * rotation.x,
    );
    let axis = normalize(t * direction.x + b * direction.y);
    return AnisotropicLobe(axis, cross(n, axis), strength);
}

fn anisotropic_scale(lobe: AnisotropicLobe, l: vec3<f32>, v: vec3<f32>, h: vec3<f32>,
    nl: f32, nv: f32, nh: f32, roughness_squared: f32, smith_v: f32) -> f32 {
    if lobe.strength <= 0.0 {
        return ggx_scale(nl, nv, nh, roughness_squared * roughness_squared, smith_v);
    }
    let ab = roughness_squared;
    let at = mix(ab, 1.0, lobe.strength * lobe.strength);
    // Anisotropic GGX distribution and height-correlated Smith masking.
    let half_vector = vec3<f32>(dot(lobe.axis, h) / at, dot(lobe.across, h) / ab, nh);
    let denominator = max(dot(half_vector, half_vector), 1e-6);
    let distribution = 1.0 / (3.14159265 * at * ab * denominator * denominator);
    let view_mask = length(vec3<f32>(at * dot(lobe.axis, v), ab * dot(lobe.across, v), nv));
    let light_mask = length(vec3<f32>(at * dot(lobe.axis, l), ab * dot(lobe.across, l), nl));
    return distribution * 0.5 / max(nl * view_mask + nv * light_mask, 0.00001);
}

fn anisotropic_probe_normal(n: vec3<f32>, v: vec3<f32>, lobe: AnisotropicLobe, roughness: f32) -> vec3<f32> {
    let projected = v - lobe.across * dot(v, lobe.across);
    if lobe.strength <= 0.0 || dot(projected, projected) <= 1e-8 {
        return n;
    }
    let amount = 1.0 - lobe.strength * (1.0 - roughness);
    let squared = amount * amount;
    return normalize(mix(normalize(projected), n, squared * squared));
}

fn specular_kernel(normal: vec3<f32>) -> f32 {
    // Approximate the normal distribution over a pixel in projected space.
    // Tokuyoshi and Kaplanyan (JCGT 2021), Eq. 14.
    let dx = dpdx(normal);
    let dy = dpdy(normal);
    return min((dot(dx, dx) + dot(dy, dy)) * 0.15915494, 0.18);
}

fn filtered_roughness(roughness: f32, kernel: f32) -> f32 {
    if kernel <= 0.0 {
        return roughness;
    }
    // Convert glTF perceptual roughness to the squared GGX parameter.
    let alpha = roughness * roughness;
    return sqrt(sqrt(min(alpha * alpha + kernel, 1.0)));
}

struct CoatSurface {
    normal: vec3<f32>,
    amount: f32,
    roughness: f32,
    fresnel: vec4<f32>,
}

fn coat_surface(vertex: VertexOut, uv: UvDerivatives, front_facing: bool) -> CoatSurface {
    var amount = clearcoat.factors.x * vertex_mask(vertex.color, VERTEX_CLEARCOAT);
    if MATERIAL_TEXTURE_MAPS && clearcoat.map_slots.x >= 0.0 {
        let texel = sample_material_map(coat_amount_texture, coat_amount_sampler, vertex, uv, clearcoat.map_slots.x, clearcoat.transforms[0]);
        amount *= scalar_texel(texel, 9u, 0u);
    }
    var roughness = clearcoat.factors.y * vertex_mask(vertex.color, VERTEX_CLEARCOAT_ROUGHNESS);
    if MATERIAL_TEXTURE_MAPS && clearcoat.map_slots.y >= 0.0 {
        let texel = sample_material_map(coat_roughness_texture, coat_roughness_sampler, vertex, uv, clearcoat.map_slots.y, clearcoat.transforms[1]);
        roughness *= scalar_texel(texel, 10u, 1u);
    }
    let normal = normalize(vertex.normal);
    let slot = clearcoat.map_slots.z;
    var frame = tangent_frame(vertex);
    let transform = clearcoat.transforms[2];
    let base_transform = material.transforms[3];
    // Offsets affect the lookup only. Different derivatives need their own frame.
    if MATERIAL_TEXTURE_MAPS && slot >= 0.0 && (!TANGENT_VERTEX || (material.map_slots.w >= 0.0 &&
        (slot != material.map_slots.w || any(transform.u.xy != base_transform.u.xy) ||
            any(transform.v.xy != base_transform.v.xy)))) {
        frame = alternate_tangent_frame(vertex, normal, uv, slot, transform);
    }
    let mapped = mapped_normal(vertex, normal, uv, frame, coat_normal_texture,
                               coat_normal_sampler, slot,
                               clearcoat.factors.z * vertex_mask(vertex.color, VERTEX_CLEARCOAT_NORMAL), transform);
    if !DIRECT_LIGHTING && !NON_TRIANGLE_PRIMITIVE && globals.specular_aa > 0.5 && clearcoat.factors.x > 0.0 {
        roughness = filtered_roughness(roughness, specular_kernel(mapped));
    }
    return CoatSurface(select(-mapped, mapped, front_facing), amount, roughness, clearcoat.fresnel);
}

fn scene_light_count() -> u32 {
    if GLOBAL_DIRECTIONAL_COUNT != 255u {
        return GLOBAL_DIRECTIONAL_COUNT;
    }
    return u32(lighting.settings.x);
}

fn scope_contains(scope: u32, node: u32) -> bool {
    return scope == 0u || (node >= (scope & 0xffffu) && node <= (scope >> 16u));
}

fn light_reaches(light: Light, node: u32) -> bool {
    return GLOBAL_DIRECTIONAL_COUNT != 255u || scope_contains(light.scope, node);
}

fn light_ambient_fill(node: u32) -> vec3<f32> {
    if !LIGHT_AMBIENT {
        return vec3(0.0);
    }
    var fill = lighting.ambient_fill.color;
    for (var index = 0u; index < lighting.ambient_fill.scoped_count; index += 1u) {
        let entry = lighting.scoped_fill[index];
        if scope_contains(entry.scope, node) {
            fill += entry.color;
        }
    }
    return fill;
}

// This is the same axis and sign order used by PointShadowProjection.
fn point_shadow_face(direction: vec3<f32>) -> u32 {
    let major = abs(direction);
    if major.x >= max(major.y, major.z) {
        return select(0u, 1u, direction.x < 0.0);
    }
    if major.y >= major.z {
        return select(2u, 3u, direction.y < 0.0);
    }
    return select(4u, 5u, direction.z < 0.0);
}

struct ShadowCoordinate {
    uv: vec2<f32>,
    reference: f32,
    layer: i32,
    clip_w: f32,
}

const NO_SHADOW = ShadowCoordinate(vec2(0.0), 0.0, -1, 0.0);
const SHADOW_OFFSETS = array<vec2<f32>, 16>(
    vec2(-0.5, -0.5), vec2(0.5, -0.5), vec2(0.5, 0.5), vec2(-0.5, 0.5),
    vec2(-1.0, 0.0), vec2(0.0, -1.0), vec2(1.0, 0.0), vec2(0.0, 1.0),
    vec2(-0.92, -0.38), vec2(-0.38, -0.92), vec2(0.38, -0.92), vec2(0.92, -0.38),
    vec2(0.92, 0.38), vec2(0.38, 0.92), vec2(-0.38, 0.92), vec2(-0.92, 0.38),
);

// Centered golden-angle disk. Each entry is used with its opposite.
// PCF32 takes alternate pairs to cover the same radial area as PCF64.
const SHADOW_DISK = array<vec2<f32>, 32>(
    vec2(0.125000, 0.000000),
    vec2(-0.159645, 0.146248),
    vec2(0.024436, -0.278438),
    vec2(0.201222, 0.262459),
    vec2(-0.369268, -0.065318),
    vec2(0.349802, -0.222516),
    vec2(-0.117002, 0.435242),
    vec2(-0.223136, -0.429634),
    vec2(0.484115, 0.176798),
    vec2(-0.503641, 0.207896),
    vec2(0.242788, -0.518824),
    vec2(0.179414, 0.572001),
    vec2(-0.540757, -0.313380),
    vec2(0.634370, -0.139464),
    vec2(-0.387146, 0.550675),
    vec2(-0.089440, -0.690200),
    vec2(0.549072, 0.462758),
    vec2(-0.738878, 0.030555),
    vec2(0.538955, -0.536332),
    vec2(-0.036058, 0.779792),
    vec2(-0.512818, -0.614527),
    vec2(0.812360, 0.109302),
    vec2(-0.688311, 0.478909),
    vec2(0.188086, -0.836061),
    vec2(0.435033, 0.759191),
    vec2(-0.850448, -0.271316),
    vec2(0.826102, -0.381680),
    vec2(-0.357888, 0.855156),
    vec2(-0.319407, -0.888034),
    vec2(0.849909, 0.446688),
    vec2(-0.944035, 0.248845),
    vec2(0.536596, -0.834530),
);

fn shadow_offset(index: u32, taps: u32) -> vec2<f32> {
    if taps <= 16u {
        return SHADOW_OFFSETS[index];
    }
    let stride = select(1u, 2u, taps == 32u);
    let sign = select(1.0, -1.0, (index & 1u) != 0u);
    return SHADOW_DISK[(index / 2u) * stride] * sign;
}

// Sixteen rotation phases packed from a toroidal 16x16 void-and-cluster rank
// tile. Neighbors use decorrelated disk rotations without frame-dependent noise.
const SHADOW_NOISE = array<u32, 32>(
    0x9d16c3e7u, 0x3628603eu, 0x2b4a085bu, 0x0fb4cf85u,
    0x7f8d6f1du, 0x791e2a1cu, 0x4052c492u, 0xa56a469du,
    0xb9da186du, 0x3e0d8e23u, 0xf16e3fb0u, 0x7b83b0c6u,
    0x8c27b195u, 0xf25e4795u, 0x049d56e3u, 0xac91af2eu,
    0xa7f081c8u, 0x047d583cu, 0x95b3ea4bu, 0x5eb31c61u,
    0xe31c672fu, 0x928fa7e4u, 0x7d84a0d6u, 0x1d504c2bu,
    0x40f9d3b3u, 0x9b6e9609u, 0x6b527f85u, 0xf2a73f8du,
    0xfa3c14c0u, 0x741d1b42u, 0x058e7a2au, 0xdc9e5ac7u,
);

fn shadow_noise_rotation(uv: vec2<f32>, size: u32) -> vec2<f32> {
    let pixel = vec2<u32>(clamp(uv * f32(size), vec2(0.0), vec2(f32(size - 1u))));
    let index = (pixel.y & 15u) * 16u + (pixel.x & 15u);
    let phase = (SHADOW_NOISE[index / 8u] >> (4u * (index & 7u))) & 15u;
    // The tap patterns are symmetric, so a half turn covers the unique rotations.
    let angle = f32(phase) * (3.141592654 / 16.0);
    return vec2(cos(angle), sin(angle));
}

fn rotate_shadow_offset(offset: vec2<f32>, rotation: vec2<f32>) -> vec2<f32> {
    return offset.x * rotation + offset.y * vec2(-rotation.y, rotation.x);
}

fn point_shadow_noise_uv(direction: vec3<f32>) -> vec2<f32> {
    // Octahedral light-space coordinates keep the pattern independent of cube
    // face selection. The grid stays attached to the light as the camera moves.
    let unit = direction / dot(abs(direction), vec3(1.0));
    var encoded = unit.xy;
    if unit.z < 0.0 {
        encoded = (vec2(1.0) - abs(encoded.yx)) * select(vec2(-1.0), vec2(1.0), encoded >= vec2(0.0));
    }
    return encoded * 0.5 + vec2(0.5);
}

fn shadow_coordinate(map: ShadowLight, world: vec3<f32>, face: u32, point: bool, bias: f32) -> ShadowCoordinate {
    let layer = map.layers[face / 4u][face % 4u] - 1;
    if layer < 0 {
        return NO_SHADOW;
    }
    return project_shadow(world, layer, bias, point, map.parameters.xy);
}

// The single-projector Naga variant calls this helper with a literal layer.
// It can skip the indirect matrix index and the point-light bias calculation.
fn project_shadow(world: vec3f, layer: i32, bias: f32, point: bool, planes: vec2f) -> ShadowCoordinate {
    // The matrix is encoded as rows. A row vector times its columns takes
    // the dot products with these four rows in the original projection.
    let clip = vec4<f32>(world, 1.0) * shadows.rows[layer];
    if clip.w <= 0.0 {
        return NO_SHADOW;
    }
    let ndc = clip.xyz / clip.w;
    if any(abs(ndc.xy) > vec2<f32>(1.0)) || ndc.z < 0.0 || ndc.z > 1.0 {
        return NO_SHADOW;
    }
    let uv = ndc.xy * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5);
    var reference = ndc.z - bias;
    if point {
        // Bias the world-space receiver depth before the perspective divide.
        // A constant normalized depth subtraction would erase distant shadows.
        let near = planes.x;
        let far = planes.y;
        let biased_depth = clip.w - bias * far;
        if biased_depth <= near {
            return NO_SHADOW;
        }
        reference = (far / (far - near)) * (1.0 - near / biased_depth);
    }
    return ShadowCoordinate(uv, reference, layer, clip.w);
}

const PACKED_SHADOW_LAYER = 0xffffffffu;

fn compare_packed(pixel: vec2<i32>, reference: f32, tile: vec4<u32>) -> f32 {
    let position = vec2<u32>(clamp(pixel, vec2(0), vec2(i32(tile.z) - 1)));
    let word = packed_shadow[tile.x + tile.y * position.y + position.x / 2u];
    let value = (word >> (16u * (position.x & 1u))) & 65535u;
    return f32(reference <= f32(value) / 65535.0);
}

fn compare_filtered(uv: vec2<f32>, reference: f32, tile: vec4<u32>) -> f32 {
    if tile.w == PACKED_SHADOW_LAYER {
        // Same sample footprint and edge clamp as a comparison sampler.
        let texel = uv * f32(tile.z) - vec2(0.5);
        let p = vec2<i32>(floor(texel));
        let f = fract(texel);
        let above = mix(compare_packed(p, reference, tile),
            compare_packed(p + vec2(1, 0), reference, tile), f.x);
        let below = mix(compare_packed(p + vec2(0, 1), reference, tile),
            compare_packed(p + vec2(1), reference, tile), f.x);
        return mix(above, below, f.y);
    }
    let atlas_size = textureDimensions(shadow_depth);
    var sample_uv = uv;
    if tile.z != atlas_size.x {
        let size = f32(tile.z);
        // Keep bilinear taps inside the region when two lights share a layer.
        let pixel = clamp(uv * size, vec2(0.5), vec2(size - 0.5));
        sample_uv = (vec2<f32>(tile.xy) + pixel) / vec2<f32>(atlas_size);
    }
    return textureSampleCompareLevel(shadow_depth, shadow_sampler, sample_uv,
        i32(tile.w), reference);
}

fn shadow_compare(coordinate: ShadowCoordinate, hard: bool) -> f32 {
    if coordinate.layer < 0 {
        return 1.0;
    }
    let tile = shadows.tiles[coordinate.layer];
    if hard {
        if tile.w == PACKED_SHADOW_LAYER {
            return compare_packed(vec2<i32>(coordinate.uv * f32(tile.z)), coordinate.reference, tile);
        }
        let size = i32(tile.z);
        let pixel = clamp(vec2<i32>(coordinate.uv * f32(size)), vec2(0), vec2(size - 1))
            + vec2<i32>(tile.xy);
        return f32(coordinate.reference <= textureLoad(shadow_depth, pixel, i32(tile.w), 0));
    }
    return compare_filtered(coordinate.uv, coordinate.reference, tile);
}

// Resolve each filter tap independently. Out-of-page taps see the
// complete base map, never the neighboring physical tile.
fn planar_page(c:ShadowCoordinate, uv:vec2f) -> ShadowCoordinate {
    if c.layer < 0 {return c;}
    let route=shadows.uv_scales[c.layer].zw;
    if route.x>0. {
        let cell=u32(route.y);
        let local=uv*4.-vec2f(f32(cell%4u),f32(cell/4u));
        if all(local>=vec2f(0.)) && all(local<vec2f(1.)) {
            let layer=i32(route.x)-1;
            let side=f32(shadows.tiles[layer].z);
            return ShadowCoordinate((local*(side-2.)+1.)/side,c.reference,layer,c.clip_w);
        }
    }
    return ShadowCoordinate(uv,c.reference,c.layer,c.clip_w);
}
// Read an unfiltered blocker without crossing an atlas allocation.
// Packed tiles use two normalized depth16 values in one storage word.
fn blocker_depth(c: ShadowCoordinate) -> f32 {
    if c.layer < 0 { return 1.0; }
    let tile = shadows.tiles[c.layer];
    let pixel = clamp(vec2i(c.uv * f32(tile.z)), vec2i(0), vec2i(i32(tile.z) - 1));
    if tile.w == PACKED_SHADOW_LAYER {
        let p = vec2u(pixel);
        let word = packed_shadow[tile.x + tile.y * p.y + p.x / 2u];
        return f32((word >> (16u * (p.x & 1u))) & 65535u) / 65535.0;
    }
    return textureLoad(shadow_depth, pixel + vec2i(tile.xy), i32(tile.w), 0);
}

// Average the linear blocker/receiver distance ratio, not projected Z.
// For perspective depth z = A - B/w, B cancels in the ratio.
fn blocker_fraction(reference: f32, depth: f32, a: f32) -> f32 {
    return clamp((a - reference) / max(a - depth, 1e-7), 0.0, 1.0);
}

fn planar_penumbra(c: ShadowCoordinate, radius: vec2f, rotation: vec2f) -> f32 {
    let rows = shadows.rows[c.layer];
    let a = dot(rows[2].xyz, rows[3].xyz);
    var blockers = 0.0;
    var sum = 0.0;
    for (var i=0u; i<9u; i+=1u) {
        var uv = c.uv;
        if i>0u { uv += radius * rotate_shadow_offset(shadow_offset(i-1u,8u),rotation); }
        if any(uv<vec2f(0.0)) || any(uv>vec2f(1.0)) { continue; }
        let z = blocker_depth(planar_page(c,uv));
        if z < c.reference {
            blockers += 1.0;
            if a > 0.0 { sum += blocker_fraction(c.reference,z,a); }
            else { sum += c.reference - z; }
        }
    }
    if blockers == 0.0 { return 0.0; }
    let avg = sum / blockers;
    if a > 0.0 { return clamp((1.0-avg)/max(avg,1e-6),0.0,1.0); }
    // For an orthographic light, grow the penumbra in world units and
    // cap its width at the authored filter radius.
    let scale = shadows.uv_scales[c.layer].xy;
    let extent = max(radius.x/max(scale.x,1e-8),radius.y/max(scale.y,1e-8));
    return clamp(avg / max(length(rows[2].xyz)*4.0*extent,1e-8),0.0,1.0);
}

fn sample_planar_shadow(map: ShadowLight, sampling: vec4<f32>, world: vec3<f32>, face: u32) -> f32 {
    let coordinate = shadow_coordinate(map, world, face, false, sampling.w);
    let filter_flags = u32(sampling.z);
    let taps = filter_flags & 127u;
    if coordinate.layer < 0 || taps <= 1u || sampling.y == 0.0 {
        return shadow_compare(planar_page(coordinate,coordinate.uv), taps == 0u);
    }
    let tile = shadows.tiles[coordinate.layer];
    var radius = vec2(sampling.y / f32(tile.z));
    if sampling.y < 0.0 {
        // The fitted projection carries its scales. Only spotlight perspective
        // depends on the receiver depth.
        let uv_per_world = shadows.uv_scales[coordinate.layer].xy / coordinate.clip_w;
        radius = min(-sampling.y * uv_per_world, vec2(1.0));
    }
    if (filter_flags & 256u) != 0u {
        var angle = vec2f(1.0,0.0);
        if (filter_flags & 128u) != 0u { angle = shadow_noise_rotation(coordinate.uv,tile.z); }
        radius *= planar_penumbra(coordinate,radius,angle);
        if all(radius==vec2f(0.0)) { return shadow_compare(planar_page(coordinate,coordinate.uv),false); }
    }
    var sum = 0.0;
    if shadows.uv_scales[coordinate.layer].z>0. {
        let rotation=shadow_noise_rotation(coordinate.uv,tile.z);
        for(var i=0u; i<taps;i+=1u) {
            var offset=shadow_offset(i,taps);
            if (filter_flags & 128u)!=0u {offset=rotate_shadow_offset(offset,rotation);}
            sum+=shadow_compare(planar_page(coordinate,coordinate.uv+radius*offset),false);
        }
        return sum/f32(taps);
    }
    if (filter_flags & 128u) == 0u {
        // A full, uncompressed layer needs the hardware comparison only.
        // Constant indices keep the 16 offsets in the shader and avoid
        // dynamic table lookups. Preserve the authored accumulation order.
        // Rotated kernels, packed tiles, subrectangles and paged maps use
        // the general loops.
        if taps == 16u && tile.w != PACKED_SHADOW_LAYER && tile.z == textureDimensions(shadow_depth).x {
            sum += textureSampleCompareLevel(shadow_depth, shadow_sampler,
                coordinate.uv + radius * SHADOW_OFFSETS[0], i32(tile.w), coordinate.reference);
            sum += textureSampleCompareLevel(shadow_depth, shadow_sampler,
                coordinate.uv + radius * SHADOW_OFFSETS[1], i32(tile.w), coordinate.reference);
            sum += textureSampleCompareLevel(shadow_depth, shadow_sampler,
                coordinate.uv + radius * SHADOW_OFFSETS[2], i32(tile.w), coordinate.reference);
            sum += textureSampleCompareLevel(shadow_depth, shadow_sampler,
                coordinate.uv + radius * SHADOW_OFFSETS[3], i32(tile.w), coordinate.reference);
            sum += textureSampleCompareLevel(shadow_depth, shadow_sampler,
                coordinate.uv + radius * SHADOW_OFFSETS[4], i32(tile.w), coordinate.reference);
            sum += textureSampleCompareLevel(shadow_depth, shadow_sampler,
                coordinate.uv + radius * SHADOW_OFFSETS[5], i32(tile.w), coordinate.reference);
            sum += textureSampleCompareLevel(shadow_depth, shadow_sampler,
                coordinate.uv + radius * SHADOW_OFFSETS[6], i32(tile.w), coordinate.reference);
            sum += textureSampleCompareLevel(shadow_depth, shadow_sampler,
                coordinate.uv + radius * SHADOW_OFFSETS[7], i32(tile.w), coordinate.reference);
            sum += textureSampleCompareLevel(shadow_depth, shadow_sampler,
                coordinate.uv + radius * SHADOW_OFFSETS[8], i32(tile.w), coordinate.reference);
            sum += textureSampleCompareLevel(shadow_depth, shadow_sampler,
                coordinate.uv + radius * SHADOW_OFFSETS[9], i32(tile.w), coordinate.reference);
            sum += textureSampleCompareLevel(shadow_depth, shadow_sampler,
                coordinate.uv + radius * SHADOW_OFFSETS[10], i32(tile.w), coordinate.reference);
            sum += textureSampleCompareLevel(shadow_depth, shadow_sampler,
                coordinate.uv + radius * SHADOW_OFFSETS[11], i32(tile.w), coordinate.reference);
            sum += textureSampleCompareLevel(shadow_depth, shadow_sampler,
                coordinate.uv + radius * SHADOW_OFFSETS[12], i32(tile.w), coordinate.reference);
            sum += textureSampleCompareLevel(shadow_depth, shadow_sampler,
                coordinate.uv + radius * SHADOW_OFFSETS[13], i32(tile.w), coordinate.reference);
            sum += textureSampleCompareLevel(shadow_depth, shadow_sampler,
                coordinate.uv + radius * SHADOW_OFFSETS[14], i32(tile.w), coordinate.reference);
            sum += textureSampleCompareLevel(shadow_depth, shadow_sampler,
                coordinate.uv + radius * SHADOW_OFFSETS[15], i32(tile.w), coordinate.reference);
            return sum / 16.0;
        }
        for (var i = 0u; i < taps; i += 1u) {
            sum += compare_filtered(coordinate.uv + radius * shadow_offset(i, taps), coordinate.reference, tile);
        }
        return sum / f32(taps);
    }
    let rotation = shadow_noise_rotation(coordinate.uv, tile.z);
    for (var i = 0u; i < taps; i += 1u) {
        let offset = rotate_shadow_offset(shadow_offset(i, taps), rotation);
        sum += compare_filtered(coordinate.uv + radius * offset, coordinate.reference, tile);
    }
    return sum / f32(taps);
}

fn sample_point_shadow(map: ShadowLight, sampling: vec4<f32>, world: vec3<f32>, origin: vec3<f32>) -> f32 {
    let delta = world - origin;
    let filter_flags = u32(sampling.z);
    let taps = filter_flags & 127u;
    if taps <= 1u || sampling.y == 0.0 {
        return shadow_compare(shadow_coordinate(map, world, point_shadow_face(delta), true, sampling.w), taps == 0u);
    }
    let distance = length(delta);
    if distance <= map.parameters.x || distance > map.parameters.y * 1.732051 {
        return 1.0;
    }
    let axis = delta / distance;
    let seed = select(vec3(0.0, 0.0, 1.0), vec3(0.0, 1.0, 0.0), abs(axis.z) > 0.95);
    var tangent = normalize(cross(seed, axis));
    var bitangent = cross(axis, tangent);
    var depth = 1.0;
    var radius = 2.0 * sampling.y / f32(map.layers[1].z);
    if sampling.y < 0.0 {
        // Project the disk in the receiver's tangent plane onto the cube.
        // Rescale both terms together to keep even very large radii finite.
        let world_radius = -sampling.y;
        let scale = max(distance, world_radius);
        depth = distance / scale;
        radius = world_radius / scale;
    }
    let scaled_axis = axis * depth;
    if (filter_flags & 128u) != 0u {
        let rotation = shadow_noise_rotation(point_shadow_noise_uv(axis), u32(map.layers[1].z));
        let rotated_tangent = tangent * rotation.x + bitangent * rotation.y;
        bitangent = bitangent * rotation.x - tangent * rotation.y;
        tangent = rotated_tangent;
    }
    if (filter_flags & 256u) != 0u {
        let a = map.parameters.y / (map.parameters.y - map.parameters.x);
        var blockers = 0.0;
        var depths = 0.0;
        for (var i=0u; i<9u; i+=1u) {
            var ray = scaled_axis;
            if i>0u {
                let offset = shadow_offset(i-1u,8u)*radius;
                ray += tangent*offset.x + bitangent*offset.y;
            }
            let c = shadow_coordinate(map,origin+normalize(ray)*distance,point_shadow_face(ray),true,sampling.w);
            let z = blocker_depth(c);
            if c.layer>=0 && z<c.reference {
                blockers+=1.0;
                depths+=blocker_fraction(c.reference,z,a);
            }
        }
        if blockers==0.0 {
            return shadow_compare(shadow_coordinate(map,world,point_shadow_face(delta),true,sampling.w),false);
        }
        radius *= clamp((blockers-depths)/max(depths,1e-6),0.0,1.0);
    }
    // Select the face for each tap. A kernel can span a cube edge even if
    // the center face has no casters and was omitted from the atlas.
    var sum = 0.0;
    for (var i = 0u; i < taps; i += 1u) {
        let offset = shadow_offset(i, taps) * radius;
        let ray = scaled_axis + tangent * offset.x + bitangent * offset.y;
        let sample_world = origin + normalize(ray) * distance;
        sum += shadow_compare(shadow_coordinate(map, sample_world,
            point_shadow_face(ray), true, sampling.w), false);
    }
    return sum / f32(taps);
}

fn cascade_visibility(map: ShadowLight, sampling: vec4<f32>, world: vec3<f32>, count: u32) -> f32 {
    let depth = dot(map.cascade_reference, vec4<f32>(world, 1.0));
    if depth < map.parameters.x || depth > map.parameters.y {
        return 1.0;
    }
    var start = map.parameters.x;
    for (var cascade = 0u; cascade + 1u < count; cascade += 1u) {
        let end = map.cascade_ends[cascade];
        let width = 0.5 * map.parameters.w * min(end - start, map.cascade_ends[cascade + 1u] - end);
        if depth < end - width {
            return sample_planar_shadow(map, sampling, world, cascade);
        }
        if width > 0.0 && depth <= end + width {
            let a = sample_planar_shadow(map, sampling, world, cascade);
            let b = sample_planar_shadow(map, sampling, world, cascade + 1u);
            return mix(a, b, smoothstep(end - width, end + width, depth));
        }
        start = end;
    }
    return sample_planar_shadow(map, sampling, world, count - 1u);
}

fn world_shadow_visibility(light: Light, world: vec3<f32>) -> f32 {
    if DIRECT_LIGHTING || light.radiance.w < 0.5 {
        return 1.0;
    }
    let slot = i32(light.radiance.w) - 1;
    let sampling = lighting.shadow_sampling[slot];
    if sampling.x <= 0.0 {
        return 1.0;
    }
    let map = shadows.maps[slot];
    var visibility: f32;
    if map.parameters.z >= 1.0 {
        visibility = cascade_visibility(map, sampling, world, u32(map.parameters.z));
    } else if map.parameters.w > 0.0 && distance(world, light.position_kind.xyz) > map.parameters.w {
        return 1.0;
    } else if light.position_kind.w == 1.0 {
        visibility = sample_point_shadow(map, sampling, world, light.position_kind.xyz);
    } else {
        visibility = sample_planar_shadow(map, sampling, world, 0u);
    }
    return mix(1.0, visibility, sampling.x);
}

fn shadow_visibility(light: Light, vertex: VertexOut) -> f32 {
    if (vertex.instance_metadata.x & 2u) == 0u {
        return 1.0;
    }
    return world_shadow_visibility(light, vertex.world_and_lightmap_v.xyz);
}

fn probe_dir(direction: vec3<f32>, basis: array<vec4<f32>, 3>) -> vec3<f32> {
    return vec3<f32>(dot(basis[0].xyz, direction), dot(basis[1].xyz, direction), dot(basis[2].xyz, direction));
}

fn environment_diffuse(normal: vec3<f32>) -> vec3<f32> {
    if DIRECT_LIGHTING || environment.settings.y < 0.0 {
        return vec3<f32>(0.0);
    }
    let n = probe_dir(normal, environment.diffuse_basis);
    let c = environment.diffuse;
    let irradiance = 0.282095 * c[0].rgb
        + 0.488603 * (n.y * c[1].rgb + n.z * c[2].rgb + n.x * c[3].rgb)
        + 1.092548 * (n.x * n.y * c[4].rgb + n.y * n.z * c[5].rgb + n.x * n.z * c[7].rgb)
        + 0.315392 * (3.0 * n.z * n.z - 1.0) * c[6].rgb
        + 0.546274 * (n.x * n.x - n.y * n.y) * c[8].rgb;
    return max(vec3<f32>(0.0), irradiance) * environment.settings.x;
}

fn box_reflection(world: vec3<f32>, direction: vec3<f32>) -> vec3<f32> {
    if environment.capture.w < 0.5 {
        return direction;
    }
    var local = world;
    var ray = direction;
    if environment.box_min.w > 0.5 {
        let x = environment.box_inverse[0];
        let y = environment.box_inverse[1];
        let z = environment.box_inverse[2];
        let relative = world - vec3(x.w, y.w, z.w);
        local = vec3(dot(x.xyz, relative), dot(y.xyz, relative), dot(z.xyz, relative));
        ray = vec3(dot(x.xyz, direction), dot(y.xyz, direction), dot(z.xyz, direction));
    }
    if any(local < environment.box_min.xyz) || any(local > environment.box_max.xyz) {
        return direction;
    }
    let face = select(environment.box_min.xyz, environment.box_max.xyz, ray >= vec3<f32>(0.0));
    let scale = select(1.0, max(abs(ray.x), max(abs(ray.y), abs(ray.z))), environment.box_min.w > 0.5);
    let nonparallel = abs(ray) > vec3<f32>(1e-6 * scale);
    let axes = select(vec3<f32>(1.0), ray, nonparallel);
    let distance = select(vec3<f32>(1e30), (face - local) / axes, nonparallel);
    let endpoint = world + direction * min(distance.x, min(distance.y, distance.z));
    let adjusted = endpoint - environment.capture.xyz;
    return select(direction, adjusted, dot(adjusted, adjusted) > 1e-12);
}

const MATERIAL_REFLECTION_MAP: bool = false;

fn reflection_panorama_uv(lookup: vec3<f32>) -> vec2<f32> {
    let axis = normalize(lookup);
    return texture_uv(material.reflection_uv, vec2(
        atan2(axis.x, axis.z) * (0.5 / 3.14159265359) + 0.5,
        acos(clamp(axis.y, -1.0, 1.0)) / 3.14159265359));
}

fn sample_probe(lookup: vec3<f32>, lod: f32) -> vec3<f32> {
    return textureSampleLevel(probe, probe_sampler, lookup, lod).rgb;
}

fn environment_specular(world: vec3<f32>, direction: vec3<f32>, f0: vec3<f32>, f90: vec3<f32>,
    nv: f32, roughness: f32, curve: vec4<f32>, custom: bool) -> vec3<f32> {
    if !MATERIAL_REFLECTION_MAP && (DIRECT_LIGHTING || environment.specular.y < 0.0) {
        return vec3<f32>(0.0);
    }
    if MATERIAL_REFLECTION_MAP {
        let radiance = sample_probe(direction, roughness * f32(textureNumLevels(probe) - 1u));
        return radiance * reflection_response(f0, f90, nv, roughness, curve, custom);
    }
    let lookup = probe_dir(box_reflection(world, direction), environment.specular_basis);
    let radiance = sample_probe(lookup, roughness * environment.specular.y);
    return radiance * reflection_response(f0, f90, nv, roughness, curve, custom) * environment.specular.x;
}

fn reflection_response(f0: vec3<f32>, f90: vec3<f32>, nv: f32, roughness: f32,
    curve: vec4<f32>, custom: bool) -> vec3<f32> {
    // Analytic fit of the integrated GGX environment BRDF (Lazarov).
    let fit = roughness * vec4<f32>(-1.0, -0.0275, -0.572, 0.022)
        + vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    var cosine = nv;
    if custom && curve.x != 5.0 {
        // The integrated fit assumes the fifth-power curve. Reparameterize
        // its angle so the Schlick edge term follows the authored exponent.
        cosine = 1.0 - pow(1.0 - nv, curve.x * 0.2);
    }
    let p = min(fit.x * fit.x, exp2(-9.28 * cosine)) * fit.x + fit.y;
    let ab = vec2<f32>(-1.04, 1.04) * p + fit.zw;
    let response = f0 * ab.x + f90 * ab.y;
    if custom {
        return clamp(response * curve.y + vec3<f32>(curve.z * (ab.x + ab.y)), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return max(vec3<f32>(0.0), response);
}

struct ReflectionData {
    normal_roughness: vec4<f32>,
    response: vec3<f32>,
    probe: vec3<f32>,
}

var<private> screen_reflection: ReflectionData;

struct DiffuseScreenData {
    normal: vec3<f32>,
    response: vec3<f32>,
    ambient: vec3<f32>,
}

var<private> screen_diffuse: DiffuseScreenData;

fn view_normal(normal: vec3<f32>) -> vec3<f32> {
    let forward = globals.view_depth.xyz;
    let right = globals.camera_right.xyz;
    let up = globals.camera_up.xyz;
    return normalize(vec3<f32>(dot(normal, right), dot(normal, up), dot(normal, forward)));
}

fn record_reflection(normal: vec3<f32>, roughness: f32, response: vec3<f32>, probe_color: vec3<f32>) {
    screen_reflection = ReflectionData(vec4<f32>(view_normal(normal), roughness), response, probe_color);
}

fn record_diffuse(normal: vec3<f32>, response: vec3<f32>, ambient: vec3<f32>) {
    screen_diffuse = DiffuseScreenData(view_normal(normal), response, ambient);
}

struct SkyVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) ndc: vec2<f32>,
}

@vertex
fn sky_vertex(@builtin(vertex_index) index: u32) -> SkyVertex {
    let ndc = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u)) * 2.0 - 1.0;
    return SkyVertex(vec4<f32>(ndc, select(1.0, 0.0, REVERSE_DEVICE_DEPTH), 1.0), ndc);
}

fn custom_forward(world: vec3<f32>) -> vec3<f32> {
    return xr_sky_custom_forward(globals.custom_viewer, world);
}

override SCREEN_SPACE_SKY: bool = false;

fn sky_color(vertex: SkyVertex) -> vec4<f32> {
    let camera = XrSkyCamera(globals.clip0, globals.clip1, globals.view_depth,
        globals.lens, globals.eye, globals.custom_viewer, globals.custom_inverse_clip);
    let ray = xr_sky_ray(camera, vertex.ndc, globals.oblique_depth > 1.5);
    var alpha = globals.background_alpha;
    var color = globals.volume_background.rgb * alpha;
    if !VOLUMETRIC_FOG || globals.volume_background.w > 0.5 {
        if SCREEN_SPACE_SKY {
            let uv = vec2(0.5 + 0.5 * vertex.ndc.x, 0.5 - 0.5 * vertex.ndc.y);
            color = textureSampleLevel(opaque_radiance, transmission_sampler, uv, 0.0).rgb;
        } else {
            let lookup = probe_dir(ray.direction, environment.skybox);
            let lod = environment.skybox[1].w;
            if environment.sky.sun_curve.y > 0.5 && lod < 1.0 {
                color = xr_sky_radiance(environment.sky, lookup);
                if lod > 0.0 {
                    color = mix(color, sample_probe(lookup, 1.0), lod);
                }
            } else {
                color = sample_probe(lookup, lod);
            }
        }
        color *= environment.skybox[0].w;
        alpha = 1.0;
    }
    if VOLUMETRIC_FOG {
        let fog = fog_to_distance(FogRay(ray.origin, ray.direction), 3.402823e38);
        color = color * fog.transmission + fog.radiance;
        alpha = 1.0 - (1.0 - alpha) * fog.transmission;
    }
    return vec4<f32>(min(color, vec3<f32>(65000.0)), alpha);
}

@fragment
fn sky_fragment(vertex: SkyVertex) -> @location(0) vec4<f32> {
    return sky_color(vertex);
}

struct ReflectedColor {
    @location(0) color: vec4<f32>,
    @location(1) normal_roughness: vec4<f32>,
    @location(2) response: vec4<f32>,
    @location(3) probe: vec4<f32>,
}

@fragment
fn sky_with_surfaces(vertex: SkyVertex) -> ReflectedColor {
    let zero = vec4<f32>(0.0);
    return ReflectedColor(sky_color(vertex), zero, zero, zero);
}

struct IndirectColor {
    @location(0) color: vec4<f32>,
    @location(1) surfaces: vec4<u32>,
    @location(2) factors: vec4<u32>,
    @location(3) probe: vec4<f32>,
}

@fragment
fn sky_with_indirect(vertex: SkyVertex) -> IndirectColor {
    let zero = vec4<u32>(0u);
    return IndirectColor(sky_color(vertex), zero, zero, vec4<f32>(0.0));
}

fn curve_edge(cosine: f32, standard: f32, curve: vec4<f32>, custom: bool) -> f32 {
    if custom && curve.x != 5.0 {
        return pow(1.0 - cosine, curve.x);
    }
    return standard;
}

fn base_fresnel(value: vec3<f32>) -> vec3<f32> {
    if CUSTOM_BASE_FRESNEL {
        return clamp(value * material.fresnel.y + vec3<f32>(material.fresnel.z), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return value;
}

fn coat_fresnel(cosine: f32, standard: f32, curve: vec4<f32>) -> f32 {
    let edge = curve_edge(cosine, standard, curve, CUSTOM_COAT_FRESNEL);
    let value = 0.04 + 0.96 * edge;
    if CUSTOM_COAT_FRESNEL {
        return clamp(value * curve.y + curve.z, 0.0, 1.0);
    }
    return value;
}

fn screen_ambient_visibility(vertex: VertexOut) -> f32 {
    if DIRECT_LIGHTING || NO_DEPTH_EFFECTS || globals.ao.x <= 0.0 || material.params.w > 0.5 {
        return 1.0;
    }
    let size = vec2<i32>(ambient_occlusion.size);
    let location = vertex.position.xy * vec2<f32>(size) / globals.ao.zw - 0.5;
    let tile = vec2<i32>(floor(location));
    let fraction = fract(location);
    let depth = dot(globals.view_depth, vec4<f32>(vertex.world_and_lightmap_v.xyz, 1.0));
    let tolerance = max(globals.ao.y * 0.22, depth * 0.001);
    var weight_sum = 0.0;
    var occlusion = 0.0;
    for (var i = 0u; i < 4u; i += 1u) {
        let delta = vec2<i32>(i32(i & 1u), i32(i >> 1u));
        let pixel = clamp(tile + delta, vec2<i32>(0), size - 1);
        let sample = ambient_occlusion.samples[u32(pixel.y * size.x + pixel.x)];
        if sample.y <= 0.0 {
            continue;
        }
        let kernel = select(1.0 - fraction, fraction, delta != vec2<i32>(0));
        let weight = kernel.x * kernel.y * max(1.0 - abs(sample.y - depth) / tolerance, 0.0);
        occlusion += sample.x * weight;
        weight_sum += weight;
    }
    // Fade out where the low-resolution depth belongs to another surface.
    return 1.0 - globals.ao.x * occlusion / max(weight_sum, 0.35);
}

struct Dielectric {
    f0: vec3<f32>,
    f90: vec3<f32>,
}

fn sample_dielectric(vertex: VertexOut, uv: UvDerivatives, metallic: f32) -> Dielectric {
    if metallic >= 1.0 {
        return Dielectric(vec3<f32>(0.0), vec3<f32>(1.0));
    }
    var weight = material.specular.a * vertex_mask(vertex.color, VERTEX_SPECULAR);
    var tint = material.specular.rgb;
    if MATERIAL_TEXTURE_MAPS && weight > 0.0 {
        if material.dielectric.y >= 0.0 {
            let texel = sample_material_map(specular_texture, specular_sampler, vertex, uv,
                material.dielectric.y, material.transforms[4]);
            weight *= scalar_texel(texel, 5u, 3u);
        }
        if material.dielectric.z >= 0.0 {
            let texel = sample_material_map(specular_color_texture, specular_color_sampler, vertex, uv,
                material.dielectric.z, material.transforms[5]);
            tint *= color_texel(texel, 6u).rgb;
        }
    }
    let f0 = min(tint * material.dielectric.x, vec3<f32>(1.0)) * weight;
    if TINTED_DIELECTRIC {
        let base_tint = vec3(material.dielectric.w, material.transmission.w, material.volume.w);
        return Dielectric(f0 * base_tint, weight * base_tint);
    }
    return Dielectric(f0, vec3<f32>(weight));
}

fn diffuse_energy(dielectric: Dielectric, edge: f32) -> f32 {
    let fresnel = base_fresnel(mix(dielectric.f0, dielectric.f90, edge));
    return 1.0 - max(fresnel.r, max(fresnel.g, fresnel.b));
}

struct ThinFilm {
    strength: f32,
    ior: f32,
    thickness: f32,
}

fn sample_thin_film(vertex: VertexOut, uv: UvDerivatives) -> ThinFilm {
    var strength = material.film_parameters.x;
    if material.film_factor_sampling.w != 0u {
        strength *= xr_sample_scalar_map(IRIDESCENCE_MAP, material.film_factor_uv,
            material.film_factor_sampling, vertex.uvs, vec4(uv.dx0, uv.dx1), vec4(uv.dy0, uv.dy1));
    }
    var thickness = material.film_parameters.w;
    if strength > 0.0 && material.film_thickness_sampling.w != 0u {
        let factor = xr_sample_scalar_map(IRIDESCENCE_THICKNESS_MAP, material.film_thickness_uv,
            material.film_thickness_sampling, vertex.uvs, vec4(uv.dx0, uv.dx1), vec4(uv.dy0, uv.dy1));
        thickness = mix(material.film_parameters.z, thickness, factor);
    }
    return ThinFilm(select(0.0, strength, thickness > 0.0), material.film_parameters.y, thickness);
}

// Belcour and Barla's two-interface thin-film model, with the CIE fits in
// the KHR_materials_iridescence appendix. The fitted bands below use nm.
fn film_harmonics(path_nm: f32, phase_sign: vec3<f32>) -> mat2x3<f32> {
    let strength = vec4(0.8465900, 1.0002219, 1.0011225, 0.1538683);
    let decay = exp(-(path_nm * path_nm) * vec4(1.708547e-7, 3.673309e-7, 2.610352e-7, 1.787662e-7));
    let wave = cos(path_nm * vec4(0.0105620345, 0.0112802026, 0.0138757864, 0.0140737068));
    let first = strength * decay * wave;
    // Double-angle cosine and the fourth power of Gaussian attenuation
    // reuse the evaluations from the first harmonic.
    let decay_squared = decay * decay;
    let second = strength * (decay_squared * decay_squared) * (2.0 * wave * wave - vec4(1.0));
    let xyz_to_rgb = mat3x3<f32>(
        vec3(3.2404542, -0.9692660, 0.0556434),
        vec3(-1.5371385, 1.8760108, -0.2040259),
        vec3(-0.4985314, 0.0415560, 1.0572252),
    );
    return mat2x3(
        xyz_to_rgb * (phase_sign * (first.xyz + vec3(first.w, 0.0, 0.0))),
        xyz_to_rgb * (second.xyz + vec3(second.w, 0.0, 0.0)),
    );
}

fn film_reflectance(film: ThinFilm, cosine: f32, base_f0: vec3<f32>) -> vec3<f32> {
    let eta = mix(1.0, film.ior, smoothstep(0.0, 0.03, film.thickness));
    let inverse_eta = 1.0 / eta;
    let inside_cosine = sqrt(max(0.0, 1.0 - (1.0 - cosine * cosine) * inverse_eta * inverse_eta));
    let outer_ratio = 1.0 - 2.0 / (eta + 1.0);
    let front = mix(outer_ratio * outer_ratio, 1.0, fresnel_edge(cosine));
    let root_f0 = sqrt(clamp(base_f0, vec3(0.0), vec3(0.9999)));
    let substrate = (vec3(1.0) + root_f0) / (vec3(1.0) - root_f0);
    let inner_ratio = (substrate - vec3(eta)) / (substrate + vec3(eta));
    let back = mix(inner_ratio * inner_ratio, vec3(1.0), fresnel_edge(inside_cosine));

    let product = clamp(front * back, vec3(1e-5), vec3(0.9999));
    let repeated = sqrt(product);
    let transmittance = 1.0 - front;
    let internal = transmittance * transmittance * back / (vec3(1.0) - product);
    let average = vec3(front) + internal;

    // At long paths the interference terms vanish. Limiting the product
    // before multiplying also keeps large finite material inputs safe.
    let optical_index = eta * inside_cosine;
    let half_path = min(film.thickness, 20000.0 / max(optical_index, 1e-20)) * optical_index;
    let path = 2.0 * half_path;
    if path >= 20000.0 {
        return clamp(average, vec3(0.0), vec3(1.0));
    }
    // A phase shift of pi negates the first harmonic and leaves the second unchanged.
    let phase_sign = select(vec3(-1.0), vec3(1.0), substrate < vec3(eta));
    let harmonics = film_harmonics(path, phase_sign);
    let first = (internal - vec3(transmittance)) * repeated;
    let spectrum = average + 2.0 * first * (harmonics[0] + repeated * harmonics[1]);
    return clamp(spectrum, vec3(0.0), vec3(1.0));
}

struct FilmReflection {
    specular: vec3<f32>,
    diffuse: f32,
}

fn thin_film_response(film: ThinFilm, dielectric: Dielectric, metal_f0: vec3<f32>,
                      metallic: f32, cosine: f32, edge: f32) -> FilmReflection {
    var dielectric_reflection = vec3(0.0);
    var conductor_reflection = vec3(0.0);
    var diffuse = 1.0;
    if metallic < 1.0 {
        let bare = base_fresnel(mix(dielectric.f0, dielectric.f90, edge));
        dielectric_reflection = mix(bare, film_reflectance(film, cosine, dielectric.f0), film.strength);
        let peak = max(dielectric_reflection.x, max(dielectric_reflection.y, dielectric_reflection.z));
        diffuse = 1.0 - peak;
    }
    if metallic > 0.0 {
        let bare = base_fresnel(mix(metal_f0, vec3(1.0), edge));
        conductor_reflection = mix(bare, film_reflectance(film, cosine, metal_f0), film.strength);
    }
    return FilmReflection(mix(dielectric_reflection, conductor_reflection, metallic), diffuse);
}

struct SheenSurface {
    color: vec3<f32>,
    alpha: f32,
}

fn sample_sheen(vertex: VertexOut, uv: UvDerivatives) -> SheenSurface {
    var color = material.sheen_factors.rgb;
    var roughness = material.sheen_factors.w;
    let dx = vec4(uv.dx0, uv.dx1);
    let dy = vec4(uv.dy0, uv.dy1);
    if material.sheen_color_sampling.w != 0u {
        color *= xr_sample_packed_map(SHEEN_COLOR_MAP, material.sheen_color_uv,
            material.sheen_color_sampling, vertex.uvs, dx, dy);
    }
    if any(color > vec3(0.0)) && material.sheen_roughness_sampling.w != 0u {
        roughness *= xr_sample_scalar_map(SHEEN_ROUGHNESS_MAP, material.sheen_roughness_uv,
            material.sheen_roughness_sampling, vertex.uvs, dx, dy);
    }
    return SheenSurface(color, max(0.005, roughness * roughness));
}

// Imageworks directional-albedo fit for Charlie with Ashikhmin visibility,
// from MaterialX 1.38's mx_microfacet_sheen.glsl. Horner form avoids a texture.
fn sheen_albedo(cosine: f32, alpha: f32) -> f32 {
    let numerator = 13.673 + cosine * (60.28956 * cosine - 68.78018)
        + alpha * (799.08825 - 905.00061 * cosine + 1086.96473 * alpha);
    let denominator = 1.0 + cosine * (61.57746 + 121.81241 * cosine)
        + alpha * (442.78211 + 2597.49308 * cosine + 3045.55075 * alpha);
    return clamp(numerator / denominator, 0.0, 1.0);
}

fn sheen_scattering(alpha: f32, nv: f32, nl: f32, nh: f32) -> f32 {
    let inverse = 1.0 / alpha;
    let distribution = (2.0 + inverse) * pow(max(0.0, 1.0 - nh * nh), 0.5 * inverse)
        * 0.15915494309;
    return distribution / max(4.0 * (nv + nl - nv * nl), 1e-5);
}

fn sheen_probe(world: vec3<f32>, direction: vec3<f32>, alpha: f32) -> vec3<f32> {
    // Use the existing roughness-prefiltered radiance for the broad fabric lobe.
    let roughness = sqrt(alpha);
    if MATERIAL_REFLECTION_MAP {
        return sample_probe(direction, roughness * f32(textureNumLevels(probe) - 1u));
    }
    if DIRECT_LIGHTING || environment.specular.y < 0.0 {
        return vec3(0.0);
    }
    let lookup = probe_dir(box_reflection(world, direction), environment.specular_basis);
    return sample_probe(lookup, roughness * environment.specular.y) * environment.specular.x;
}

fn transmission_strength(vertex: VertexOut, uv: UvDerivatives, metallic: f32) -> f32 {
    if DEPTHLESS_VIEW { return 0.0; }
    var strength = material.transmission.x * vertex_mask(vertex.color, VERTEX_TRANSMISSION);
    if metallic >= 1.0 || strength <= 0.0 {
        return 0.0;
    }
    if MATERIAL_TEXTURE_MAPS && material.transmission.y >= 0.0 {
        let texel = sample_material_map(transmission_texture, transmission_map_sampler,
            vertex, uv, material.transmission.y, material.transforms[6]);
        strength *= scalar_texel(texel, 7u, 0u);
    }
    return strength;
}

fn volume_thickness(vertex: VertexOut, uv: UvDerivatives) -> f32 {
    var thickness = material.volume.x * vertex_mask(vertex.color, VERTEX_THICKNESS);
    if MATERIAL_TEXTURE_MAPS && material.volume.y >= 0.0 {
        let texel = sample_material_map(thickness_texture, thickness_sampler, vertex, uv,
            material.volume.y, material.transforms[7]);
        thickness *= scalar_texel(texel, 8u, 1u);
    }
    return thickness;
}

struct VolumeFrame {
    cofactors: mat3x3<f32>,
    determinant: f32,
}

fn volume_frame(vertex: VertexOut) -> VolumeFrame {
    let x = vertex.model_x_and_lightmap_strength.xyz;
    let y = vertex.model_y_and_lightmap_blend.xyz;
    let z = vertex.model_z;
    let c0 = cross(y, z);
    return VolumeFrame(mat3x3<f32>(c0, cross(z, x), cross(x, y)), abs(dot(x, c0)));
}

fn volume_ray(frame: VolumeFrame, incident: vec3<f32>, normal: vec3<f32>, inverse_ior: f32,
    thickness: f32) -> vec3<f32> {
    let direction = refract(incident, normal, inverse_ior);
    let to_prepared = direction * frame.cofactors;
    // Compose the inverse glTF node and instance transforms to measure
    // the distance in the mesh space that the thickness map uses.
    let local = vec3<f32>(dot(material.volume_inverse[0].xyz, to_prepared),
        dot(material.volume_inverse[1].xyz, to_prepared),
        dot(material.volume_inverse[2].xyz, to_prepared));
    let length_local = length(local);
    if !(length_local > 0.0 && frame.determinant > 0.0) {
        return vec3<f32>(0.0);
    }
    return direction * (thickness * (frame.determinant / length_local));
}

fn refraction_has_opaque_background(uv: vec2<f32>, clip_depth: f32) -> bool {
    let size = textureDimensions(opaque_radiance);
    if arrayLength(&opaque_depth) != size.x * size.y {
        return false;
    }
    let pixel = min(vec2<u32>(uv * vec2<f32>(size)), size - 1u);
    let nearest = opaque_depth[pixel.y * size.x + pixel.x];
    if globals.camera_right.w > 0.5 {
        let epsilon = max(max(nearest, clip_depth) * 0.000002, 1e-12);
        return nearest <= clip_depth + epsilon;
    }
    return nearest + 0.000002 >= clip_depth;
}

struct RefractedSample {
    uv: vec2<f32>,
    distance: f32,
}

fn refracted_sample(entry: vec2<f32>, position: vec3<f32>, ray: vec3<f32>) -> RefractedSample {
    let distance = length(ray);
    if distance > 0.0 {
        let world = vec4<f32>(position + ray, 1.0);
        let w = dot(globals.clip3, world);
        if w > 0.0 {
            let ndc = vec2<f32>(dot(globals.clip0, world), dot(globals.clip1, world)) / w;
            if all(abs(ndc) <= vec2<f32>(1.0)) {
                let projected = ndc * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5);
                let exit_depth = dot(globals.clip2, world) / w;
                if refraction_has_opaque_background(projected, exit_depth) {
                    return RefractedSample(projected, distance);
                }
            }
        }
    }
    return RefractedSample(entry, distance);
}

fn volume_attenuation(distance: vec3<f32>) -> vec3<f32> {
    let white = vec3<f32>(1.0);
    if material.absorption.a <= 0.0 || all(material.absorption.rgb == white) {
        return white;
    }
    let exponent = min(distance / material.absorption.a, vec3<f32>(10000.0));
    // Avoid pow(0, 0) for channels whose ray has zero distance.
    let color = pow(material.absorption.rgb, max(exponent, vec3<f32>(1e-30)));
    return select(white, color, distance > vec3<f32>(0.0));
}

struct TransmissionSample {
    radiance: vec3<f32>,
    uncovered: vec3<f32>,
}

fn opaque_light(uv: vec2<f32>, level: f32) -> vec4<f32> {
    return textureSampleLevel(opaque_radiance, transmission_sampler, uv, level);
}

fn sample_transmitted_light(vertex: VertexOut, uv: UvDerivatives, normal: vec3<f32>, view: vec3<f32>,
    roughness: f32) -> TransmissionSample {
    let size = vec2<f32>(textureDimensions(opaque_radiance));
    let entry = vertex.position.xy / size;
    let lod = roughness * floor(log2(max(size.x, size.y)));
    let green_lod = lod * material.transmission.z;
    if VOLUME_MATERIAL {
        let thickness = volume_thickness(vertex, uv);
        if thickness > 0.0 {
            let frame = volume_frame(vertex);
            let green = refracted_sample(entry, vertex.world_and_lightmap_v.xyz,
                volume_ray(frame, -view, normal, material.volume.z, thickness));
            let green_light = opaque_light(green.uv, green_lod);
            if DISPERSION_MATERIAL {
                let red = refracted_sample(entry, vertex.world_and_lightmap_v.xyz,
                    volume_ray(frame, -view, normal, material.spectral.x, thickness));
                let blue = refracted_sample(entry, vertex.world_and_lightmap_v.xyz,
                    volume_ray(frame, -view, normal, material.spectral.y, thickness));
                let r = opaque_light(red.uv, lod * material.spectral.z);
                let b = opaque_light(blue.uv, lod * material.spectral.w);
                let attenuation = volume_attenuation(vec3<f32>(red.distance, green.distance, blue.distance));
                return TransmissionSample(vec3<f32>(r.r, green_light.g, b.b) * attenuation,
                    (vec3<f32>(1.0) - vec3<f32>(r.a, green_light.a, b.a)) * attenuation);
            }
            let attenuation = volume_attenuation(vec3<f32>(green.distance));
            return TransmissionSample(green_light.rgb * attenuation,
                vec3<f32>(1.0 - green_light.a) * attenuation);
        }
    }
    let captured = opaque_light(entry, green_lod);
    return TransmissionSample(captured.rgb, vec3<f32>(1.0 - captured.a));
}

fn baked_irradiance(vertex: VertexOut) -> vec4<f32> {
    let uv = vec2(vertex.tangent_and_lightmap_u.w, vertex.world_and_lightmap_v.w);
    if !BAKED_LIGHTMAP || any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) {
        return vec4<f32>(0.0);
    }
    let origin = vertex.lightmap_atlas.xy;
    let extent = vertex.lightmap_atlas.zw;
    let half_texel = min(0.5 / vec2<f32>(textureDimensions(opaque_radiance)), extent * 0.5);
    let at = clamp(origin + uv * extent, origin + half_texel, origin + extent - half_texel);
    let irradiance = textureSampleLevel(opaque_radiance, transmission_sampler, at, 0.0).rgb;
    return vec4<f32>(irradiance * vertex.model_x_and_lightmap_strength.w, 1.0 + vertex.model_y_and_lightmap_blend.w);
}

struct SurfaceLight {
    color: vec3<f32>,
    transmitted: vec3<f32>,
    background_weight: vec3<f32>,
    uncovered: f32,
}

fn material_view_direction(world: vec3<f32>) -> vec3<f32> {
    if globals.oblique_depth > 1.5 {
        return -custom_forward(world);
    }
    if globals.eye.w < 0.5 {
        return normalize(globals.eye.xyz - world);
    }
    return -globals.view_depth.xyz;
}

fn material_input(vertex: VertexOut, uv: UvDerivatives, front_facing: bool, view: vec3<f32>) -> XrMaterialInput {
    return XrMaterialInput(vertex.uvs.xy, vertex.uvs.zw, uv.dx0, uv.dy0, uv.dx1, uv.dy1, vertex.world_and_lightmap_v.xyz, view,
        vertex.color, material.shader_parameters.xyz, front_facing, vertex.instance_data,
        xr_instance_number(vertex.instance_metadata.x), vertex.tint);
}

fn apply_surface_program(vertex: VertexOut, uv: UvDerivatives, front_facing: bool, surface: XrMaterialSurface) -> XrMaterialSurface {
    let input = material_input(vertex, uv, front_facing, material_view_direction(vertex.world_and_lightmap_v.xyz));
    xr_graph_occlusion = 1.0;
    var result = scene_material(input, surface);
    let length_squared = dot(result.normal, result.normal);
    if length_squared > 1e-12 && length_squared <= 1e20 {
        result.normal *= inverseSqrt(length_squared);
    } else {
        result.normal = surface.normal;
    }
    if all(abs(result.base_color) <= vec3(1e20)) {
        result.base_color = clamp(result.base_color, vec3(0.0), vec3(65000.0));
    } else {
        result.base_color = surface.base_color;
    }
    if all(abs(result.emissive) <= vec3(1e20)) {
        result.emissive = clamp(result.emissive, vec3(0.0), vec3(65000.0));
    } else {
        result.emissive = surface.emissive;
    }
    result.roughness = select(surface.roughness, clamp(result.roughness, 0.0, 1.0), abs(result.roughness) <= 1e20);
    result.metallic = select(surface.metallic, clamp(result.metallic, 0.0, 1.0), abs(result.metallic) <= 1e20);
    return result;
}

fn valid_program_light(authored: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    return select(fallback, clamp(authored, vec3(0.0), vec3(65000.0)), all(abs(authored) <= vec3(1e20)));
}

var<private> captured_effect_surface: vec4<f32>;
var<private> captured_base_color_metalness: vec4<f32>;
var<private> captured_emissive_occlusion: vec4<f32>;
var<private> captured_material_data: array<vec4<f32>, 3>;
var<private> captured_primary_color: vec4<f32>;

fn effect_surface_sample(normal: vec3<f32>, roughness: f32) -> vec4<f32> {
    let squared = dot(normal, normal);
    var n = vec3(0.0, 0.0, 1.0);
    if squared > 1e-12 && squared <= 1e20 {
        n = normal * inverseSqrt(squared);
    }
    return vec4(n, clamp(roughness, 0.0, 1.0));
}

fn capture_augment_parameters() -> vec3<f32> {
    return globals.augment_parameters;
}

fn capture_data_value(input: XrMaterialInput, surface: XrMaterialSurface, index: u32) -> vec4<f32> {
    var data: vec4<f32>;
    if CAPTURE_AUGMENT {
        data = xrack_augment_scene_capture_augment(input, surface, index);
    } else {
        data = scene_material_data_at(input, surface, index);
    }
    let largest_finite = bitcast<f32>(0x7f7fffffu);
    let limit = select(65000.0, largest_finite, (CAPTURE_FULL_PRECISION_DATA & (1u << index)) != 0u);
    return select(vec4(0.0), clamp(data, vec4(-limit), vec4(limit)),
        abs(data) <= vec4(largest_finite));
}

fn capture_surface(vertex: VertexOut, uv: UvDerivatives, front_facing: bool, surface: XrMaterialSurface, occlusion: f32) -> vec4<f32> {
    captured_base_color_metalness = vec4(surface.base_color, surface.metallic);
    captured_emissive_occlusion = vec4(surface.emissive, occlusion);
    captured_effect_surface = effect_surface_sample(surface.normal, surface.roughness);
    if CAPTURE_MATERIAL_DATA != 0u || CAPTURE_AUGMENT_COLOR {
        let input = material_input(vertex, uv, front_facing, material_view_direction(vertex.world_and_lightmap_v.xyz));
        if CAPTURE_AUGMENT_COLOR {
            captured_primary_color = capture_data_value(input, surface, 3u);
        }
        if (CAPTURE_MATERIAL_DATA & 1u) != 0u {
            captured_material_data[0] = capture_data_value(input, surface, 0u);
        }
        if (CAPTURE_MATERIAL_DATA & 2u) != 0u {
            captured_material_data[1] = capture_data_value(input, surface, 1u);
        }
        if (CAPTURE_MATERIAL_DATA & 4u) != 0u {
            captured_material_data[2] = capture_data_value(input, surface, 2u);
        }
    }
    return captured_effect_surface;
}

fn surface_occlusion(vertex: VertexOut, uv: UvDerivatives) -> f32 {
    if !MATERIAL_TEXTURE_MAPS || material.map_slots.z < 0.0 {
        return 1.0;
    }
    let texel = sample_material_map(occlusion_texture, occlusion_sampler, vertex, uv, material.map_slots.z, material.transforms[2]);
    return mix(1.0, scalar_texel(texel, 4u, 0u),
        material.pbr.z * vertex_mask(vertex.color, VERTEX_OCCLUSION));
}

// Values match the viewport's MaterialDebug enum. The normal pipeline
// specializes DEBUG_MATERIAL to false, removing all diagnostic shading.
const DEBUG_BASE_COLOR = 1u;
const DEBUG_ROUGHNESS = 2u;
const DEBUG_METALNESS = 3u;
const DEBUG_EMISSION = 4u;
const DEBUG_AMBIENT_OCCLUSION = 5u;
const DEBUG_NORMALS = 6u;
const DEBUG_TANGENTS = 7u;
const DEBUG_BINORMALS = 8u;
const DEBUG_F0 = 9u;
const DEBUG_DIFFUSE = 10u;
const DEBUG_SPECULAR = 11u;
const DEBUG_SHADOW_OCCLUSION = 12u;

fn debug_scalar(value: f32) -> vec3<f32> {
    // Display the numeric value in the final sRGB image.
    return srgb_to_linear(vec3(clamp(value, 0.0, 1.0)));
}

fn debug_direction(axis: vec3<f32>) -> vec3<f32> {
    return srgb_to_linear(clamp(axis * 0.5 + vec3(0.5), vec3(0.0), vec3(1.0)));
}

fn debug_tangent_mode() -> bool {
    return globals.material_debug == DEBUG_TANGENTS || globals.material_debug == DEBUG_BINORMALS;
}

fn debug_basis(frame: TangentFrame, normal: vec3<f32>) -> vec3<f32> {
    let tangent = frame.tangent - normal * dot(frame.tangent, normal);
    if abs(frame.sign) < 0.5 || dot(tangent, tangent) < 1e-8 {
        return vec3(0.0);
    }
    let axis = normalize(tangent);
    return debug_direction(select(axis, frame_binormal(frame, normal, axis),
        globals.material_debug == DEBUG_BINORMALS));
}

fn debug_property(surface: XrMaterialSurface, occlusion: f32) -> vec3<f32> {
    switch globals.material_debug {
        case DEBUG_BASE_COLOR: { return surface.base_color; }
        case DEBUG_ROUGHNESS: { return debug_scalar(surface.roughness); }
        case DEBUG_METALNESS: { return debug_scalar(surface.metallic); }
        case DEBUG_EMISSION: { return surface.emissive; }
        case DEBUG_AMBIENT_OCCLUSION: { return debug_scalar(occlusion); }
        case DEBUG_NORMALS: { return debug_direction(surface.normal); }
        case DEBUG_SHADOW_OCCLUSION: { return vec3(1.0); }
        default: { return vec3(0.0); }
    }
}

fn scene_incident_light(light: Light, world: vec3<f32>) -> IncidentLight {
    if DIRECT_LIGHTING || GLOBAL_DIRECTIONAL_COUNT != 255u {
        return IncidentLight(light.axis_inverse_range.xyz, light.radiance.xyz, 1.0);
    }
    return incident_light(light, world);
}

fn debug_shadow(vertex: VertexOut, normal: vec3<f32>) -> vec3<f32> {
    var visibility = 1.0;
    let cluster_bits = cluster_mask(vertex.world_and_lightmap_v.xyz, scene_light_count());
    for (var index = next_light(cluster_bits, 0u, scene_light_count()); index < scene_light_count(); index = next_light(cluster_bits, index + 1u, scene_light_count())) {
        let light = lighting.lights[index];
        if light.radiance.w <= 0.0 || !light_reaches(light, vertex.instance_metadata.z & 65535u) {
            continue;
        }
        let incident = scene_incident_light(light, vertex.world_and_lightmap_v.xyz);
        if incident.attenuation > 0.0 && dot(incident.axis, normal) > 0.0 {
            visibility = min(visibility, shadow_visibility(light, vertex));
        }
    }
    return debug_scalar(visibility);
}

fn debug_lighting(color: vec3<f32>) -> SurfaceLight {
    return SurfaceLight(color, vec3(0.0), vec3(0.0), 0.0);
}

fn sample_diffuse_transmission(vertex: VertexOut, uv: UvDerivatives) -> vec4<f32> {
    var color = material.diffuse_transmission_factors.rgb;
    var amount = material.diffuse_transmission_factors.w;
    let dx = vec4(uv.dx0, uv.dx1);
    let dy = vec4(uv.dy0, uv.dy1);
    if material.diffuse_transmission_factor_sampling.w != 0u {
        amount *= xr_sample_scalar_map(DIFFUSE_TRANSMISSION_MAP, material.diffuse_transmission_factor_uv,
            material.diffuse_transmission_factor_sampling, vertex.uvs, dx, dy);
    }
    if amount > 0.0 && material.diffuse_transmission_color_sampling.w != 0u {
        color *= xr_sample_packed_map(DIFFUSE_TRANSMISSION_COLOR_MAP, material.diffuse_transmission_color_uv,
            material.diffuse_transmission_color_sampling, vertex.uvs, dx, dy);
    }
    return vec4(color, clamp(amount, 0.0, 1.0));
}

fn material_emission(vertex: VertexOut, uv: UvDerivatives) -> vec3<f32> {
    var emissive = material.emissive.rgb;
    if MATERIAL_TEXTURE_MAPS && material.map_slots.y >= 0.0 {
        let texel = sample_material_map(emissive_texture, emissive_sampler, vertex, uv, material.map_slots.y, material.transforms[1]);
        emissive *= color_texel(texel, 1u).rgb;
    }
    return emissive;
}

fn shade_pbr(
    vertex: VertexOut, initial_normal: vec3<f32>, initial_albedo: vec3<f32>, uv: UvDerivatives, coat: CoatSurface,
    specular_filter: f32, brush: TangentFrame, front_facing: bool,
) -> SurfaceLight {
    let pi = 3.14159265;
    let glossy = material.pbr.w > 1.5;
    let roughness_mask = vertex_mask(vertex.color, VERTEX_ROUGHNESS);
    var metallic = material.pbr.x * vertex_mask(vertex.color, VERTEX_METALNESS);
    var roughness = material.pbr.y * roughness_mask;
    let independent_metalness = MATERIAL_TEXTURE_MAPS && SEPARATE_SURFACE_MAPS && material.metalness_sampling.w != 0u;
    let independent_roughness = MATERIAL_TEXTURE_MAPS && SEPARATE_SURFACE_MAPS && material.roughness_sampling.w != 0u;
    if MATERIAL_TEXTURE_MAPS && material.map_slots.x >= 0.0 {
        let texel = sample_material_map(mr_texture, mr_sampler, vertex, uv, material.map_slots.x, material.transforms[0]);
        if glossy {
            roughness = (1.0 - (1.0 - material.pbr.y) * scalar_texel(texel, 11u, 3u))
                * roughness_mask;
        } else {
            // glTF stores roughness in G and metallic in B, both linear.
            if !independent_roughness {
                roughness *= scalar_texel(texel, 3u, 1u);
            }
            if !independent_metalness {
                metallic *= scalar_texel(texel, 2u, 2u);
            }
        }
    }
    if independent_metalness {
        metallic *= xr_sample_scalar_map(METALNESS_MAP, material.metalness_uv,
            material.metalness_sampling, vertex.uvs, vec4(uv.dx0, uv.dx1), vec4(uv.dy0, uv.dy1));
    }
    if independent_roughness {
        roughness *= xr_sample_scalar_map(ROUGHNESS_MAP, material.roughness_uv,
            material.roughness_sampling, vertex.uvs, vec4(uv.dx0, uv.dx1), vec4(uv.dy0, uv.dy1));
    }
    var emissive = material_emission(vertex, uv);
    var n = initial_normal;
    var albedo = initial_albedo;
    if CUSTOM_MATERIAL {
        let surface = apply_surface_program(vertex, uv, front_facing,
            XrMaterialSurface(albedo, emissive, n, roughness, metallic));
        albedo = surface.base_color;
        emissive = surface.emissive;
        n = surface.normal;
        roughness = surface.roughness;
        metallic = surface.metallic;
    }
    var occlusion = 1.0;
    if (!CAPTURE_EFFECT_SURFACE || CAPTURE_MATERIAL_OCCLUSION)
        && (!DEBUG_MATERIAL || globals.material_debug == DEBUG_AMBIENT_OCCLUSION
            || globals.material_debug == DEBUG_DIFFUSE || globals.material_debug == DEBUG_SPECULAR) {
        occlusion = surface_occlusion(vertex, uv) * xr_graph_occlusion;
    }
    if CAPTURE_EFFECT_SURFACE || CAPTURE_LIT_SURFACE || CAPTURE_AUGMENT_COLOR {
        _ = capture_surface(vertex, uv, front_facing, XrMaterialSurface(albedo, emissive, n, roughness, metallic), occlusion);
    }
    if CAPTURE_EFFECT_SURFACE {
        return SurfaceLight(vec3(0.0), vec3(0.0), vec3(0.0), 0.0);
    }
    if DEBUG_MATERIAL {
        if globals.material_debug <= DEBUG_NORMALS {
            var visibility = 1.0;
            if globals.material_debug == DEBUG_AMBIENT_OCCLUSION {
                visibility = screen_ambient_visibility(vertex);
            }
            return debug_lighting(debug_property(XrMaterialSurface(albedo, emissive, n, roughness, metallic),
                occlusion * visibility));
        }
        if globals.material_debug == DEBUG_SHADOW_OCCLUSION {
            return debug_lighting(debug_shadow(vertex, n));
        }
    }
    let transmission_roughness = roughness;
    roughness = filtered_roughness(roughness, specular_filter);
    let dielectric = sample_dielectric(vertex, uv, metallic);
    let f0 = mix(dielectric.f0, albedo, metallic);
    var film = ThinFilm(0.0, 1.0, 0.0);
    if IRIDESCENT_MATERIAL {
        film = sample_thin_film(vertex, uv);
    }
    if DEBUG_MATERIAL && globals.material_debug == DEBUG_F0 {
        if IRIDESCENT_MATERIAL && film.strength > 0.0 {
            return debug_lighting(thin_film_response(film, dielectric, albedo, metallic, 1.0, 0.0).specular);
        }
        return debug_lighting(f0);
    }
    let f90 = mix(dielectric.f90, vec3<f32>(1.0), metallic);
    let v = material_view_direction(vertex.world_and_lightmap_v.xyz);
    let nv = clamp(dot(n, v), 0.0, 1.0);
    let transmission = transmission_strength(vertex, uv, metallic);
    let base_albedo = albedo * (1.0 - metallic);
    var diffuse_transmission = vec4<f32>(0.0);
    if DIFFUSE_TRANSMISSION_MATERIAL {
        diffuse_transmission = sample_diffuse_transmission(vertex, uv);
    }
    let diffuse_albedo = base_albedo * (1.0 - transmission) * (1.0 - diffuse_transmission.w);
    let back_albedo = diffuse_transmission.rgb * (diffuse_transmission.w * (1.0 - metallic) * (1.0 - transmission));
    let view_edge = curve_edge(nv, fresnel_edge(nv), material.fresnel, CUSTOM_BASE_FRESNEL);
    var energy = diffuse_energy(dielectric, view_edge);
    var probe_f0 = f0;
    var probe_f90 = f90;
    let film_active = IRIDESCENT_MATERIAL && film.strength > 0.0;
    if film_active {
        let view_reflection = thin_film_response(film, dielectric, albedo, metallic, nv, view_edge);
        energy = view_reflection.diffuse;
        // The split-sum fit consumes endpoints of a Schlick curve. Match
        // the colored film at this view angle before using that fit.
        let edge = fresnel_edge(nv);
        let facing = 1.0 - edge;
        probe_f0 = clamp((view_reflection.specular - f90 * edge) / max(facing, 1e-5), vec3(0.0), vec3(1.0));
        if edge > 1e-5 {
            probe_f90 = clamp((view_reflection.specular - probe_f0 * facing) / edge, vec3(0.0), vec3(1.0));
        }
    }
    var sheen = SheenSurface(vec3(0.0), 1.0);
    var sheen_strength = 0.0;
    var sheen_view_albedo = 0.0;
    var sheen_base_scale = 1.0;
    var sheen_indirect = vec3(0.0);
    if SHEEN_MATERIAL {
        sheen = sample_sheen(vertex, uv);
        sheen_strength = max(sheen.color.r, max(sheen.color.g, sheen.color.b));
        if sheen_strength > 0.0 {
            sheen_view_albedo = sheen_albedo(nv, sheen.alpha);
            sheen_base_scale -= sheen_strength * sheen_view_albedo;
            energy *= sheen_base_scale;
            let world = vertex.world_and_lightmap_v.xyz;
            let radiance = sheen_probe(world, reflect(-v, n), sheen.alpha) + lighting.ambient.rgb * 0.22;
            sheen_indirect = radiance * sheen.color * sheen_view_albedo;
        }
    }
    let ambient_diffuse = diffuse_albedo * energy;
    let shading = XrLightingInput(material_input(vertex, uv, front_facing, v),
        XrMaterialSurface(albedo, emissive, n, roughness, metallic), probe_f0);
    var transmitted = vec3<f32>(0.0);
    var uncovered = 0.0;
    let background_weight = (transmission * energy) * base_albedo;
    if !DEBUG_MATERIAL && transmission > 0.0 {
        let sample = sample_transmitted_light(vertex, uv, n, v, transmission_roughness);
        transmitted = sample.radiance * (transmission * energy) * base_albedo;
        if globals.background_alpha < 1.0 && globals.volume_background.w < 0.5 {
            // A 2D underlay can contribute behind the uncovered part of the
            // captured scene. One alpha represents the transmitted luminance.
            uncovered = dot(sample.uncovered * background_weight, vec3<f32>(0.2126, 0.7152, 0.0722));
        }
    }
    let constant = (ambient_diffuse * 0.22 + albedo * metallic * 0.065 * sheen_base_scale) * lighting.ambient.rgb;
    let environment_irradiance = environment_diffuse(n);
    let fill = light_ambient_fill(vertex.instance_metadata.z & 65535u);
    var back_ambient = vec3<f32>(0.0);
    if DIFFUSE_TRANSMISSION_MATERIAL && any(back_albedo > vec3(0.0)) {
        back_ambient = back_albedo * energy * (environment_diffuse(-n) + lighting.ambient.rgb * 0.22 + fill);
    }
    let diffuse_env = (environment_irradiance + fill) * ambient_diffuse + back_ambient;
    var indirect_diffuse = ambient_diffuse * (lighting.ambient.rgb * 0.22) + diffuse_env;
    var lobe = AnisotropicLobe(vec3<f32>(0.0), vec3<f32>(0.0), 0.0);
    var reflection_normal = n;
    if ANISOTROPIC_MATERIAL {
        lobe = brush_direction(vertex, n, uv, brush);
        reflection_normal = anisotropic_probe_normal(n, v, lobe, roughness);
    }
    let reflection = environment_specular(vertex.world_and_lightmap_v.xyz, reflect(-v, reflection_normal), probe_f0, probe_f90, nv, roughness,
        material.fresnel, CUSTOM_BASE_FRESNEL && !film_active) * sheen_base_scale;
    var ambient = (constant + diffuse_env + reflection + sheen_indirect) * occlusion;
    // The clear layer is a dielectric with IOR 1.5 (F0 = 0.04).
    let coat_nv = clamp(dot(coat.normal, v), 0.0, 1.0);
    let ao = screen_ambient_visibility(vertex);
    if XRACK_AMBIENT_PROGRAM {
        let input = XrAmbientInput(shading, lighting.ambient.rgb * 0.22 + environment_irradiance + fill, occlusion * ao);
        indirect_diffuse = valid_program_light(scene_ambient(input, indirect_diffuse), indirect_diffuse);
        let ambient_specular = (albedo * metallic * 0.065 * sheen_base_scale) * lighting.ambient.rgb
            + reflection + sheen_indirect;
        ambient = (indirect_diffuse + ambient_specular) * occlusion;
    }
    var base_attenuation = 1.0;
    var coat_reflection = vec3<f32>(0.0);
    if coat.amount > 0.0 {
        let weight = coat.amount * coat_fresnel(coat_nv, fresnel_edge(coat_nv), coat.fresnel);
        base_attenuation = 1.0 - weight;
        coat_reflection = environment_specular(vertex.world_and_lightmap_v.xyz, reflect(-v, coat.normal),
            vec3<f32>(0.04), vec3<f32>(1.0), coat_nv, coat.roughness, coat.fresnel, CUSTOM_COAT_FRESNEL);
        ambient = ambient * base_attenuation + coat_reflection * (coat.amount * occlusion);
        emissive *= base_attenuation;
        transmitted *= base_attenuation;
    }
    let baked = baked_irradiance(vertex);
    let existing_diffuse = indirect_diffuse * (occlusion * base_attenuation * ao);
    let replace_diffuse = select(vec3<f32>(0.0),
        baked.rgb * ambient_diffuse * base_attenuation - existing_diffuse, baked.a > 0.0);
    if SCREEN_INDIRECT_LIGHT {
        let baked_surface = baked.a > 0.0;
        let attenuation = ao * occlusion * base_attenuation;
        record_diffuse(n, select(ambient_diffuse * attenuation, vec3<f32>(0.0), baked_surface),
            select(existing_diffuse, vec3<f32>(0.0), baked_surface));
    }
    if SCREEN_REFLECTIONS && nv > 0.0 {
        let base_weight = reflection_response(probe_f0, probe_f90, nv, roughness, material.fresnel, CUSTOM_BASE_FRESNEL && !film_active) * base_attenuation * sheen_base_scale;
        let coat_weight = reflection_response(vec3<f32>(0.04), vec3<f32>(1.0), coat_nv, coat.roughness, coat.fresnel, CUSTOM_COAT_FRESNEL) * coat.amount;
        let visibility = ao * occlusion;
        // A single ray follows the lobe most likely to resolve visible detail.
        // The other lobe remains in the probe-lit color.
        if coat.amount > 0.0 && coat_nv > 0.0
            && dot(coat_weight, vec3<f32>(1.0)) * (1.0 - coat.roughness)
                > dot(base_weight, vec3<f32>(1.0)) * (1.0 - roughness) {
            record_reflection(coat.normal, coat.roughness, coat_weight * visibility,
                coat_reflection * (coat.amount * visibility));
        } else {
            record_reflection(reflection_normal, roughness, base_weight * visibility,
                reflection * (base_attenuation * visibility));
        }
    }
    var debug_indirect = vec3(0.0);
    if DEBUG_MATERIAL {
        // The diffuse term already includes material occlusion, ambient
        // visibility and the clearcoat attenuation of the base layer.
        debug_indirect = select(max(ambient * ao - existing_diffuse, vec3(0.0)),
            existing_diffuse + replace_diffuse, globals.material_debug == DEBUG_DIFFUSE);
    }
    if nv <= 0.0 && (coat.amount == 0.0 || coat_nv <= 0.0) {
        if DEBUG_MATERIAL { return debug_lighting(debug_indirect); }
        return SurfaceLight(ambient * ao + replace_diffuse + emissive + transmitted,
            transmitted, background_weight * base_attenuation, uncovered * base_attenuation);
    }
    let r = max(roughness, 0.08);
    let r2 = r * r;
    let alpha2 = r2 * r2;
    let smith_v = sqrt(nv * nv * (1.0 - alpha2) + alpha2);
    let coat_r = max(coat.roughness, 0.08);
    let coat_r2 = coat_r * coat_r;
    let coat_alpha2 = coat_r2 * coat_r2;
    let coat_smith_v = sqrt(coat_nv * coat_nv * (1.0 - coat_alpha2) + coat_alpha2);
    let full_diffuse_bake = baked.a == 2.0;
    let mixed_bake = baked.a == 3.0;
    let diffuse_factor = select(diffuse_albedo / pi, vec3<f32>(0.0), full_diffuse_bake);
    var direct = vec3<f32>(0.0);
    let cluster_bits = cluster_mask(vertex.world_and_lightmap_v.xyz, scene_light_count());
    for (var index = next_light(cluster_bits, 0u, scene_light_count()); index < scene_light_count(); index = next_light(cluster_bits, index + 1u, scene_light_count())) {
        let light = lighting.lights[index];
        if !light_reaches(light, vertex.instance_metadata.z & 65535u)
            || (BAKED_LIGHTMAP && mixed_bake && light.cone.z > 0.5) {
            continue;
        }
        let incident = scene_incident_light(light, vertex.world_and_lightmap_v.xyz);
        let l = incident.axis;
        let signed_nl = dot(n, l);
        let nl = clamp(signed_nl, 0.0, 1.0);
        let back_nl = clamp(-signed_nl, 0.0, 1.0);
        let back_lit = DIFFUSE_TRANSMISSION_MATERIAL && back_nl > 0.0
            && nv > 0.0 && !full_diffuse_bake && any(back_albedo > vec3(0.0));
        let coat_nl = clamp(dot(coat.normal, l), 0.0, 1.0);
        let base_lit = nl > 0.0 && nv > 0.0;
        let coat_lit = coat.amount > 0.0 && coat_nl > 0.0 && coat_nv > 0.0;
        let programmable = XRACK_DIRECT_LIGHT_PROGRAM && nv > 0.0 && incident.attenuation > 0.0;
        if !base_lit && !coat_lit && !programmable && !back_lit {
            continue;
        }
        // The custom lobe may accept light from behind the normal. Use a
        // finite half vector when the light and eye directions cancel.
        var h = normalize(v + l);
        if (XRACK_DIRECT_LIGHT_PROGRAM || DIFFUSE_TRANSMISSION_MATERIAL) && dot(v + l, v + l) <= 1e-12 {
            h = n;
        }
        let vh = clamp(dot(v, h), 0.0, 1.0);
        let edge = fresnel_edge(vh);
        var base_edge = 0.0;
        var fresnel = vec3<f32>(0.0);
        var response = vec3<f32>(0.0);
        var standard = XrLightResponse(vec3(0.0), vec3(0.0));
        var light_energy = 1.0;
        if base_lit || programmable {
            base_edge = curve_edge(vh, edge, material.fresnel, CUSTOM_BASE_FRESNEL);
            if film_active {
                let colored = thin_film_response(film, dielectric, albedo, metallic, vh, base_edge);
                fresnel = colored.specular;
                light_energy = colored.diffuse;
            } else {
                fresnel = base_fresnel(mix(f0, f90, base_edge));
                light_energy = diffuse_energy(dielectric, base_edge);
            }
        }
        if base_lit {
            let nh = clamp(dot(n, h), 0.0, 1.0);
            var diffuse = light_energy * diffuse_factor;
            var microfacet: f32;
            if ANISOTROPIC_MATERIAL {
                microfacet = anisotropic_scale(lobe, l, v, h, nl, nv, nh, r2, smith_v);
            } else {
                microfacet = ggx_scale(nl, nv, nh, alpha2, smith_v);
            }
            var specular = fresnel * microfacet;
            if SHEEN_MATERIAL && sheen_strength > 0.0 {
                let albedo = max(sheen_albedo(nl, sheen.alpha), sheen_view_albedo);
                let base_scale = 1.0 - sheen_strength * albedo;
                diffuse *= base_scale;
                specular = specular * base_scale + sheen.color * sheen_scattering(sheen.alpha, nv, nl, nh);
            }
            response = (diffuse + specular) * nl;
            if programmable || DEBUG_MATERIAL {
                standard = XrLightResponse(diffuse * nl, specular * nl);
            }
        }
        let shadow = shadow_visibility(light, vertex);
        if programmable {
            let input = XrLightInput(shading, u32(light.position_kind.w), index, l,
                light.radiance.xyz, incident.attenuation, shadow, fresnel);
            let authored = scene_light(input, standard);
            let diffuse_response = valid_program_light(authored.diffuse, standard.diffuse);
            let specular_response = valid_program_light(authored.specular, standard.specular);
            let diffuse = select(diffuse_response, vec3(0.0), full_diffuse_bake);
            response = diffuse + specular_response;
            if DEBUG_MATERIAL {
                standard = XrLightResponse(diffuse, specular_response);
            }
        }
        if back_lit {
            let back_response = back_albedo * energy * (back_nl / pi);
            response += back_response;
            if DEBUG_MATERIAL {
                standard.diffuse += back_response;
            }
        }
        if coat_lit {
            let nh = clamp(dot(coat.normal, h), 0.0, 1.0);
            let weight = coat.amount * coat_fresnel(vh, edge, coat.fresnel);
            let coat_specular = ggx_scale(coat_nl, coat_nv, nh, coat_alpha2, coat_smith_v);
            let coat_response = vec3<f32>(coat_specular * weight * coat_nl);
            response = response * (1.0 - weight) + coat_response;
            if DEBUG_MATERIAL {
                standard.diffuse *= 1.0 - weight;
                standard.specular = standard.specular * (1.0 - weight) + coat_response;
            }
        }
        if DEBUG_MATERIAL {
            response = select(standard.specular, standard.diffuse, globals.material_debug == DEBUG_DIFFUSE);
        }
        direct += response * (shadow * incident.radiance);
    }
    if DEBUG_MATERIAL { return debug_lighting(debug_indirect + direct); }
    return SurfaceLight(ambient * ao + replace_diffuse + emissive + direct + transmitted,
            transmitted, background_weight * base_attenuation, uncovered * base_attenuation);
}

fn shade_builtin(vertex: VertexOut, normal: vec3<f32>) -> vec3<f32> {
    let ambient = screen_ambient_visibility(vertex);
    let tint = srgb_to_linear(vertex.tint.rgb);
    if lighting.settings.y < 0.5 {
        let cosine = max(dot(normal, lighting.lights[0].axis_inverse_range.xyz), 0.0);
        let shadow = shadow_visibility(lighting.lights[0], vertex);
        let direct = vec3<f32>(0.64 * cosine * shadow);
        let brightness = lighting.ambient.rgb * (0.36 * ambient) + direct;
        let environment = tint * environment_diffuse(normal) * ambient;
        let lit = srgb_to_linear(vertex.tint.rgb * brightness) + environment;
        if SCREEN_INDIRECT_LIGHT {
            let diffuse_ambient = max(lit - srgb_to_linear(vertex.tint.rgb * direct), vec3<f32>(0.0));
            record_diffuse(normal, tint * ambient, diffuse_ambient);
        }
        return lit;
    }
    let fill = light_ambient_fill(vertex.instance_metadata.z & 65535u);
    let indirect = (lighting.ambient.rgb * 0.22 + environment_diffuse(normal) + fill) * ambient;
    var irradiance = indirect;
    if SCREEN_INDIRECT_LIGHT {
        record_diffuse(normal, tint * ambient, tint * indirect);
    }
    let cluster_bits = cluster_mask(vertex.world_and_lightmap_v.xyz, scene_light_count());
    for (var index = next_light(cluster_bits, 0u, scene_light_count()); index < scene_light_count(); index = next_light(cluster_bits, index + 1u, scene_light_count())) {
        let light = lighting.lights[index];
        if !light_reaches(light, vertex.instance_metadata.z & 65535u) {
            continue;
        }
        let incident = scene_incident_light(light, vertex.world_and_lightmap_v.xyz);
        let cosine = max(dot(normal, incident.axis), 0.0);
        if cosine > 0.0 {
            let shadow = shadow_visibility(light, vertex);
            irradiance += incident.radiance * (cosine * shadow / 3.14159265);
        }
    }
    return tint * irradiance;
}

// Surface helpers return a defined color for rejected coverage. The entry
// points discard the fragment before any attachment or transparency writes.
const REJECTED_SURFACE: vec4<f32> = vec4<f32>(0.0, 0.0, 0.0, -1.0);

// No cutouts, transitions, clip planes, or programmable coverage. This
// entry keeps opaque HSR available even when the general shader discards.
@fragment
fn fragment_solid(vertex: VertexOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    return plain_surface(vertex, front_facing);
}

@fragment
fn fragment_main(vertex: VertexOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    if mesh_section_distance(vertex.world_and_lightmap_v.xyz, vertex.instance_metadata.z >> 16u) < 0.0 {
        discard;
    }
    let color = plain_surface(vertex, front_facing);
    if color.a < 0.0 {
        discard;
    }
    return color;
}

@fragment
fn fragment_coated(vertex: VertexOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    if mesh_section_distance(vertex.world_and_lightmap_v.xyz, vertex.instance_metadata.z >> 16u) < 0.0 {
        discard;
    }
    let color = coated_surface(vertex, front_facing);
    if color.a < 0.0 {
        discard;
    }
    return color;
}

@fragment
fn fragment_weighted(vertex: VertexOut, @builtin(front_facing) front_facing: bool /* XRack linked sample */) -> WeightedColor {
    if mesh_section_distance(vertex.world_and_lightmap_v.xyz, vertex.instance_metadata.z >> 16u) < 0.0 {
        discard;
    }
    let color = plain_surface(vertex, front_facing);
    if color.a < 0.0 {
        discard;
    }
    // XRack linked fragment vertex.position
    return weighted_color(color, vertex.world_and_lightmap_v.xyz);
}

@fragment
fn fragment_weighted_coated(vertex: VertexOut, @builtin(front_facing) front_facing: bool /* XRack linked sample */) -> WeightedColor {
    if mesh_section_distance(vertex.world_and_lightmap_v.xyz, vertex.instance_metadata.z >> 16u) < 0.0 {
        discard;
    }
    let color = coated_surface(vertex, front_facing);
    if color.a < 0.0 {
        discard;
    }
    // XRack linked fragment vertex.position
    return weighted_color(color, vertex.world_and_lightmap_v.xyz);
}

fn with_surfaces(color: vec4<f32>) -> ReflectedColor {
    var normal = screen_reflection.normal_roughness;
    var response = screen_reflection.response;
    if PACK_REFLECTION_ATTRIBUTES && dot(normal.xyz, normal.xyz) >= 0.5 {
        normal = vec4<f32>(normal.xyz * 0.5 + 0.5, normal.w);
        // Preserve precision around the Fresnel response of dielectrics.
        response = sqrt(response);
    }
    return ReflectedColor(color, normal, vec4<f32>(response, 0.0),
        vec4<f32>(screen_reflection.probe, 0.0));
}

@fragment
fn fragment_screen(vertex: VertexOut, @builtin(front_facing) front_facing: bool) -> ReflectedColor {
    if mesh_section_distance(vertex.world_and_lightmap_v.xyz, vertex.instance_metadata.z >> 16u) < 0.0 {
        discard;
    }
    let color = plain_surface(vertex, front_facing);
    if color.a < 0.0 {
        discard;
    }
    return with_surfaces(color);
}

@fragment
fn fragment_screen_coat(vertex: VertexOut, @builtin(front_facing) front_facing: bool) -> ReflectedColor {
    if mesh_section_distance(vertex.world_and_lightmap_v.xyz, vertex.instance_metadata.z >> 16u) < 0.0 {
        discard;
    }
    let color = coated_surface(vertex, front_facing);
    if color.a < 0.0 {
        discard;
    }
    return with_surfaces(color);
}

fn pack_response(response: vec3<f32>) -> vec3<u32> {
    return vec3<u32>(round(255.0 * sqrt(clamp(response, vec3<f32>(0.0), vec3<f32>(1.0)))));
}

fn with_indirect(color: vec4<f32>) -> IndirectColor {
    let specular = screen_reflection.normal_roughness;
    var spec_code = 0u;
    var diff_code = 0u;
    var flags = 0u;
    if dot(specular.xyz, specular.xyz) > 0.5 {
        spec_code = pack_screen_normal(specular.xyz);
        flags = 16384u | u32(round(clamp(specular.w, 0.0, 1.0) * 16383.0));
    }
    if dot(screen_diffuse.normal, screen_diffuse.normal) > 0.5 {
        diff_code = pack_screen_normal(screen_diffuse.normal);
        flags |= 32768u;
    }
    let ambient = pack_ambient(screen_diffuse.ambient);
    if COMPACT_INDIRECT {
        // Preserve the diffuse validity bit and normal in their usual lanes.
        let rgb = pack_response(screen_diffuse.response);
        return IndirectColor(
            color,
            vec4<u32>(rgb.r | (rgb.g << 8u), diff_code, (flags & 32768u) | rgb.b, ambient & 65535u),
            vec4<u32>(ambient >> 16u, 0u, 0u, 0u),
            vec4<f32>(max(color.r, max(color.g, color.b)), 0.0, 0.0, 0.0),
        );
    }
    let factors = pack_response(screen_reflection.response) | (pack_response(screen_diffuse.response) << vec3<u32>(8u));
    return IndirectColor(
        color,
        vec4<u32>(spec_code, diff_code, flags, ambient & 65535u),
        vec4<u32>(factors, ambient >> 16u),
        vec4<f32>(screen_reflection.probe, max(color.r, max(color.g, color.b))),
    );
}

@fragment
fn fragment_indirect(vertex: VertexOut, @builtin(front_facing) front_facing: bool) -> IndirectColor {
    if mesh_section_distance(vertex.world_and_lightmap_v.xyz, vertex.instance_metadata.z >> 16u) < 0.0 {
        discard;
    }
    let color = plain_surface(vertex, front_facing);
    if color.a < 0.0 {
        discard;
    }
    return with_indirect(color);
}

@fragment
fn fragment_indirect_coat(vertex: VertexOut, @builtin(front_facing) front_facing: bool) -> IndirectColor {
    if mesh_section_distance(vertex.world_and_lightmap_v.xyz, vertex.instance_metadata.z >> 16u) < 0.0 {
        discard;
    }
    let color = coated_surface(vertex, front_facing);
    if color.a < 0.0 {
        discard;
    }
    return with_indirect(color);
}

struct WeightedColor {
    @location(0) accumulation: vec4<f32>,
    @location(1) opacity: f32,
}

fn weighted_color(premultiplied: vec4<f32>, world: vec3<f32>) -> WeightedColor {
    // Positive linear camera depth makes weighting independent of projection
    // type. Scale by the camera's near/far geometric mean.
    let depth = clamp(dot(globals.view_depth, vec4<f32>(world, 1.0)) * globals.oit_depth_scale, 0.0, 128.0);
    let importance = (0.25 + 0.75 * premultiplied.a) / (1.0 + depth * depth);
    // Leave headroom for many overlapping HDR fragments in the FP16 target.
    let weight = max(importance, 0.0078125) * 0.03125;
    return WeightedColor(premultiplied * weight, premultiplied.a);
}

// Intersect the view ray with the sampled height field in tangent space.
// Keep the original derivatives for stable filtering as the ray crosses texels.
fn parallax_vertex(vertex: VertexOut, front_facing: bool, uv: UvDerivatives) -> VertexOut {
    if !HEIGHT_MAPPED {
        return vertex;
    }
    let use_uv1 = material.height_sampling.x == 1u;
    let slot = f32(material.height_sampling.x);
    let normal = normalize(select(-vertex.normal, vertex.normal, front_facing));
    let frame = alternate_tangent_frame(vertex, normal, uv, slot, TextureTransform(vec4(0.0), vec4(0.0)));
    if abs(frame.sign) < 0.5 {
        return vertex;
    }
    let tangent = normalize(frame.tangent - normal * dot(frame.tangent, normal));
    let bitangent = cross(normal, tangent) * frame.sign;
    let view = material_view_direction(vertex.world_and_lightmap_v.xyz);
    let nv = clamp(dot(view, normal), 0.0, 1.0);
    let travel = -vec2(dot(view, tangent), dot(view, bitangent))
        * (material.height_parameters.x / max(nv, 0.08));
    if dot(travel, travel) < 1e-12 {
        return vertex;
    }
    let header = xr_height_header();
    let minimum = f32(header.w & 255u) / 255.0;
    let maximum = f32((header.w >> 8u) & 255u) / 255.0;
    var hit = minimum;
    if minimum != maximum {
        let steps = u32(round(mix(material.height_parameters.z, material.height_parameters.y, nv)));
        let step = 1.0 / f32(steps);
        let mapping = material.height_uv;
        let start = texture_uv(mapping, select(vertex.uvs.xy, vertex.uvs.zw, use_uv1));
        let delta = texture_gradient(mapping, travel);
        let du = texture_gradient(mapping, select(uv.dx0, uv.dx1, use_uv1));
        let dv = texture_gradient(mapping, select(uv.dy0, uv.dy1, use_uv1));
        let footprint = max(length(du * vec2<f32>(header.xy)), length(dv * vec2<f32>(header.xy)));
        let filtering = xr_height_filter(header, footprint, material.height_sampling.y, material.height_sampling.z);
        // Layers below the minimum cannot cross the height field. Keep the
        // original layer grid and bracket the first crossing as before.
        let first = max(1u, u32(floor(minimum * f32(steps))));
        let preceding = f32(first - 1u) * step;
        var previous = xr_height_sample(filtering, start + preceding * delta) - preceding;
        if previous <= 0.0 {
            return vertex;
        }
        hit = 1.0;
        for (var i = first; i <= steps; i += 1u) {
            let layer = f32(i) * step;
            let gap = xr_height_sample(filtering, start + layer * delta) - layer;
            if gap <= 0.0 {
                let between = clamp(previous / max(previous - gap, 1e-6), 0.0, 1.0);
                hit = layer - (1.0 - between) * step;
                break;
            }
            previous = gap;
        }
    }
    let offset = travel * hit;
    var shifted = vertex;
    shifted.uvs += select(vec4(offset, vec2(0.0)), vec4(vec2(0.0), offset), use_uv1);
    return shifted;
}

fn plain_surface(vertex: VertexOut, front_facing: bool) -> vec4<f32> {
    // XRack wireframe distance
    var uv: UvDerivatives;
    let mapped_sheen = SHEEN_MATERIAL && (material.sheen_color_sampling.w | material.sheen_roughness_sampling.w) != 0u;
    let mapped_diffuse_transmission = DIFFUSE_TRANSMISSION_MATERIAL &&
        (material.diffuse_transmission_color_sampling.w | material.diffuse_transmission_factor_sampling.w) != 0u;
    if HEIGHT_MAPPED || IRIDESCENT_MATERIAL || mapped_sheen || mapped_diffuse_transmission
        || SEPARATE_SURFACE_MAPS || xr_has_opacity_map(material.channels.w)
        || (DEBUG_MATERIAL && debug_tangent_mode()) || XRACK_MATERIAL_UV_GRADIENTS
        || (CAPTURE_AUGMENT && XRACK_AUGMENT_UV_GRADIENTS)
        || (MATERIAL_TEXTURE_MAPS && material.pbr.w > 0.5 && (any(material.map_slots >= vec4<f32>(0.0)) ||
            any(material.dielectric.yz >= vec2<f32>(0.0)) || material.transmission.y >= 0.0 ||
            (VOLUME_MATERIAL && material.volume.y >= 0.0))) {
        uv = uv_derivatives(vertex);
    }
    let shifted = parallax_vertex(vertex, front_facing, uv);
    let color = fragment_surface(shifted, vertex.uvs, front_facing, uv, CoatSurface(vec3<f32>(0.0), 0.0, 0.0, vec4<f32>(5.0, 1.0, 0.0, 0.0)));
    if LOD_FADE && !xr_lod_covered(vertex.instance_metadata.x, vertex.position.xy) {
        return REJECTED_SURFACE;
    }
    // XRack wireframe reject surface
    return target_color(color);
}

fn coated_surface(vertex: VertexOut, front_facing: bool) -> vec4<f32> {
    // XRack wireframe distance
    let uv = uv_derivatives(vertex);
    let shifted = parallax_vertex(vertex, front_facing, uv);
    let coat = coat_surface(shifted, uv, front_facing);
    let color = fragment_surface(shifted, vertex.uvs, front_facing, uv, coat);
    if LOD_FADE && !xr_lod_covered(vertex.instance_metadata.x, vertex.position.xy) {
        return REJECTED_SURFACE;
    }
    // XRack wireframe reject surface
    return target_color(color);
}

struct CaptureGeometry {
    @location(0) normal_roughness: vec4<f32>,
    @location(1) base_color_metalness: vec4<f32>,
    @location(2) emissive_occlusion: vec4<f32>,
    @location(3) depth: f32,
}

@fragment
fn fragment_capture_geometry(vertex: VertexOut, @builtin(front_facing) front_facing: bool) -> CaptureGeometry {
    if mesh_section_distance(vertex.world_and_lightmap_v.xyz, vertex.instance_metadata.z >> 16u) < 0.0 {
        discard;
    }
    let color = plain_surface(vertex, front_facing);
    if color.a < 0.0 {
        discard;
    }
    return CaptureGeometry(color, captured_base_color_metalness, captured_emissive_occlusion, vertex.position.z);
}

struct LitCapture {
    @location(0) normal_roughness: vec4<f32>,
    @location(1) base_color_metalness: vec4<f32>,
    @location(2) emissive_occlusion: vec4<f32>,
    @location(3) depth: f32,
    @location(4) color: vec4<f32>,
}

fn lit_capture(vertex: VertexOut, color: vec4<f32>) -> LitCapture {
    return LitCapture(captured_effect_surface, captured_base_color_metalness,
        captured_emissive_occlusion, vertex.position.z, color);
}

@fragment
fn fragment_capture_lit(vertex: VertexOut, @builtin(front_facing) front_facing: bool) -> LitCapture {
    if mesh_section_distance(vertex.world_and_lightmap_v.xyz, vertex.instance_metadata.z >> 16u) < 0.0 {
        discard;
    }
    let color = plain_surface(vertex, front_facing);
    if color.a < 0.0 {
        discard;
    }
    return lit_capture(vertex, color);
}

@fragment
fn fragment_capture_lit_coat(vertex: VertexOut, @builtin(front_facing) front_facing: bool) -> LitCapture {
    if mesh_section_distance(vertex.world_and_lightmap_v.xyz, vertex.instance_metadata.z >> 16u) < 0.0 {
        discard;
    }
    let color = coated_surface(vertex, front_facing);
    if color.a < 0.0 {
        discard;
    }
    return lit_capture(vertex, color);
}

struct LitSampleCapture {
    @location(0) normal_roughness: vec4<f32>,
    @location(1) base_color_metalness: vec4<f32>,
    @location(2) emissive_occlusion: vec4<f32>,
    @location(3) depth: f32,
    @location(4) color: vec4<f32>,
    @location(5) data0: vec4<f32>,
    @location(6) data1: vec4<f32>,
    @location(7) data2: vec4<f32>,
    @builtin(sample_mask) coverage: u32,
}

fn lit_sample_capture(vertex: VertexOut, color: vec4<f32>, sample: u32) -> LitSampleCapture {
    let lit = lit_capture(vertex, color);
    return LitSampleCapture(lit.normal_roughness, lit.base_color_metalness, lit.emissive_occlusion,
        lit.depth, lit.color, captured_material_data[0], captured_material_data[1],
        captured_material_data[2], 1u << sample);
}

@fragment
fn fragment_capture_lit_msaa(
    vertex: VertexOut, @builtin(front_facing) front_facing: bool, @builtin(sample_index) sample: u32,
) -> LitSampleCapture {
    if mesh_section_distance(vertex.world_and_lightmap_v.xyz, vertex.instance_metadata.z >> 16u) < 0.0 {
        discard;
    }
    let color = plain_surface(vertex, front_facing);
    if color.a < 0.0 {
        discard;
    }
    return lit_sample_capture(vertex, color, sample);
}

@fragment
fn fragment_capture_lit_msaa_coat(
    vertex: VertexOut, @builtin(front_facing) front_facing: bool, @builtin(sample_index) sample: u32,
) -> LitSampleCapture {
    if mesh_section_distance(vertex.world_and_lightmap_v.xyz, vertex.instance_metadata.z >> 16u) < 0.0 {
        discard;
    }
    let color = coated_surface(vertex, front_facing);
    if color.a < 0.0 {
        discard;
    }
    return lit_sample_capture(vertex, color, sample);
}

struct LitDataCapture {
    @location(0) normal_roughness: vec4<f32>,
    @location(1) base_color_metalness: vec4<f32>,
    @location(2) emissive_occlusion: vec4<f32>,
    @location(3) depth: f32,
    @location(4) color: vec4<f32>,
    @location(5) data0: vec4<f32>,
    @location(6) data1: vec4<f32>,
    @location(7) data2: vec4<f32>,
}

fn lit_data_capture(vertex: VertexOut, color: vec4<f32>) -> LitDataCapture {
    let lit = lit_capture(vertex, color);
    return LitDataCapture(lit.normal_roughness, lit.base_color_metalness, lit.emissive_occlusion,
        lit.depth, lit.color, captured_material_data[0], captured_material_data[1], captured_material_data[2]);
}

@fragment
fn fragment_capture_lit_data(vertex: VertexOut, @builtin(front_facing) front_facing: bool) -> LitDataCapture {
    if mesh_section_distance(vertex.world_and_lightmap_v.xyz, vertex.instance_metadata.z >> 16u) < 0.0 {
        discard;
    }
    let color = plain_surface(vertex, front_facing);
    if color.a < 0.0 {
        discard;
    }
    return lit_data_capture(vertex, color);
}

@fragment
fn fragment_capture_lit_data_coat(vertex: VertexOut, @builtin(front_facing) front_facing: bool) -> LitDataCapture {
    if mesh_section_distance(vertex.world_and_lightmap_v.xyz, vertex.instance_metadata.z >> 16u) < 0.0 {
        discard;
    }
    let color = coated_surface(vertex, front_facing);
    if color.a < 0.0 {
        discard;
    }
    return lit_data_capture(vertex, color);
}

struct DataCapture {
    @location(0) data0: vec4<f32>,
    @location(1) data1: vec4<f32>,
    @location(2) data2: vec4<f32>,
}

@fragment
fn fragment_capture_data(vertex: VertexOut, @builtin(front_facing) front_facing: bool) -> DataCapture {
    if mesh_section_distance(vertex.world_and_lightmap_v.xyz, vertex.instance_metadata.z >> 16u) < 0.0 {
        discard;
    }
    let color = plain_surface(vertex, front_facing);
    if color.a < 0.0 {
        discard;
    }
    return DataCapture(captured_material_data[0], captured_material_data[1], captured_material_data[2]);
}

fn captured_surface_depth(vertex: VertexOut, front_facing: bool) -> f32 {
    if mesh_section_distance(vertex.world_and_lightmap_v.xyz, vertex.instance_metadata.z >> 16u) < 0.0 {
        discard;
    }
    // Run the same fragment coverage test as a normal MRT capture. The
    // unused surface shading result can be stripped from this entry point.
    let color = plain_surface(vertex, front_facing);
    if color.a < 0.0 {
        discard;
    }
    return vertex.position.z;
}

@fragment
fn fragment_capture_depth(vertex: VertexOut, @builtin(front_facing) front_facing: bool) -> @location(3) f32 {
    return captured_surface_depth(vertex, front_facing);
}

struct CaptureSampleDepth {
    @location(3) depth: f32,
    @builtin(sample_mask) coverage: u32,
}

@fragment
fn fragment_capture_depth_msaa(
    vertex: VertexOut,
    @builtin(front_facing) front_facing: bool,
    @builtin(sample_index) sample: u32,
) -> CaptureSampleDepth {
    return CaptureSampleDepth(captured_surface_depth(vertex, front_facing), 1u << sample);
}

fn uv_derivatives(vertex: VertexOut) -> UvDerivatives {
    let dx = dpdx(vertex.uvs);
    let dy = dpdy(vertex.uvs);
    return UvDerivatives(dx.xy, dy.xy, dx.zw, dy.zw);
}

fn fog_curve(amount: f32, curve: f32) -> f32 {
    if curve == 1.0 {
        return amount;
    }
    return pow(amount, curve);
}

fn fragment_surface(vertex: VertexOut, coverage_uvs: vec4<f32>, front_facing: bool,
                    uv: UvDerivatives, coat: CoatSurface) -> vec4<f32> {
    let normal = normalize(vertex.normal);
    let filter_specular = !DIRECT_LIGHTING && !NON_TRIANGLE_PRIMITIVE && material.pbr.w > 0.5 && globals.specular_aa > 0.5;
    let geometric_normal = select(-normal, normal, front_facing);
    var tangent = tangent_frame(vertex);
    var brush = tangent;
    if ANISOTROPIC_MATERIAL {
        // Take derivatives before alpha-cut fragments diverge.
        let slot = max(0.0, material.anisotropy.w);
        let derived = alternate_tangent_frame(vertex, normal, uv, slot, material.anisotropy_uv);
        if abs(derived.sign) > 0.5 && (material.anisotropy.w >= 0.0 || abs(brush.sign) < 0.5) {
            brush = derived;
        }
    }
    let normal_strength = material.emissive.w * vertex_mask(vertex.color, VERTEX_NORMAL);
    if MATERIAL_TEXTURE_MAPS && !TANGENT_VERTEX && material.map_slots.w >= 0.0 && material.emissive.w != 0.0 {
        tangent = alternate_tangent_frame(vertex, normal, uv, material.map_slots.w, material.transforms[3]);
    }
    var debug_frame = vec3(0.0);
    if DEBUG_MATERIAL && debug_tangent_mode() {
        let derived = alternate_tangent_frame(vertex, normal, uv, 0.0,
            TextureTransform(vec4(0.0), vec4(0.0)));
        if abs(tangent.sign) < 0.5 {
            tangent = derived;
        }
        debug_frame = debug_basis(tangent, geometric_normal);
    }
    var mapped = normal;
    var specular_filter = 0.0;
    if filter_specular {
        // Derivatives require the whole fragment quad, including alpha-cut fragments.
        mapped = mapped_normal(vertex, normal, uv, tangent,
            normal_texture, normal_sampler, material.map_slots.w, normal_strength, material.transforms[3]);
        specular_filter = specular_kernel(mapped);
    }
    var base: vec3<f32>;
    var alpha = 1.0;
    var fades = false;
    var opacity = 1.0;
    if ALPHA_COVERAGE {
        fades = xr_has_opacity_map(material.channels.w) || xr_scalar_opacity(material.channels.w) < 1.0;
        opacity = xr_material_opacity(material.channels.w, material.opacity_uv, material.opacity_sampling,
            coverage_uvs, vec4(uv.dx0, uv.dx1), vec4(uv.dy0, uv.dy1));
    }
    var transmitted = vec3<f32>(0.0);
    var background_weight = vec3<f32>(0.0);
    var uncovered = 0.0;
    if LINEAR_INSTANCE_TINT || material.params.y > 0.5 {
        var texel = vec4<f32>(1.0);
        if MATERIAL_TEXTURE_MAPS && material.params.z > 0.5 {
            let base_slot = material.primitive_sizes.z;
            var base_sample: vec4<f32>;
            if HEIGHT_MAPPED {
                base_sample = sample_material_map(base_texture, base_sampler, vertex, uv, base_slot, material.base_uv);
            } else {
                base_sample = sample_base_texture(base_texture, base_sampler, material.base_uv,
                    base_texture_coordinates(vertex.uvs, base_slot));
            }
            if material.params.z > 1.5 {
                // Live layers use premultiplied alpha. A mip view decodes
                // premultiplied linear RGB in hardware.
                var straight = clamp(base_sample.rgb / max(base_sample.a, 1e-6), vec3<f32>(0.0), vec3<f32>(1.0));
                if material.params.z < 2.5 {
                    straight = srgb_to_linear(straight);
                }
                base_sample = vec4<f32>(straight, base_sample.a);
            }
            texel = color_texel(base_sample, 0u);
            if ALPHA_COVERAGE && HEIGHT_MAPPED && material.height_sampling.x == u32(base_slot) && base_texture_uses_alpha(material.channels)
                && (material.params.x >= 0.0 || (material.params.w > 0.5 && material.params.w < 1.5)) {
                // Cutout and picking keep their geometric coverage, independent of the view ray.
                texel.a = sample_base_texture(base_texture, base_sampler, material.base_uv,
                    base_texture_coordinates(coverage_uvs, base_slot)).a;
            }
        }
        let vertex_color = select(vec4<f32>(1.0), vertex.color, USE_VERTEX_COLORS);
        let surface = material.base * vertex_color * texel;
        if ALPHA_COVERAGE {
            let coverage = material_coverage(material.params.w, surface.a, vertex.tint.a, opacity, fades);
            let cutout = select(coverage.y, surface.a, MODEL_PARTICLES);
            if material.params.x >= 0.0 && cutout < material.params.x {
                return REJECTED_SURFACE;
            }
            if MODEL_PARTICLES && material.params.w < 0.5 {
                alpha = vertex.tint.a * opacity;
            } else if material.params.w > 0.5 || fades {
                alpha = coverage.x;
            }
            if alpha <= 0.0 {
                return REJECTED_SURFACE;
            }
        }
        var tint = vertex.tint.rgb;
        if !LINEAR_INSTANCE_TINT {
            tint = srgb_to_linear(tint);
        }
        let albedo = tint * surface.rgb;
        if DEBUG_MATERIAL && debug_tangent_mode() {
            return vec4(debug_frame * alpha, alpha);
        }
        if !UNLIT_PRIMITIVE && material.pbr.w > 0.5 {
            if !filter_specular {
                mapped = mapped_normal(vertex, normal, uv, tangent,
                    normal_texture, normal_sampler, material.map_slots.w, normal_strength, material.transforms[3]);
            }
            let lighting = shade_pbr(vertex, select(-mapped, mapped, front_facing), albedo, uv, coat, specular_filter, brush, front_facing);
            if CAPTURE_EFFECT_SURFACE {
                return captured_effect_surface;
            }
            base = lighting.color;
            transmitted = lighting.transmitted;
            background_weight = lighting.background_weight;
            uncovered = lighting.uncovered;
        } else {
            let oriented = select(-normal, normal, front_facing);
            var emission = vec3<f32>(0.0);
            if UNLIT_PRIMITIVE {
                emission = material_emission(vertex, uv);
            }
            var surface = XrMaterialSurface(albedo, emission, oriented, 1.0, 0.0);
            if CUSTOM_MATERIAL {
                surface = apply_surface_program(vertex, uv, front_facing, surface);
            }
            if CAPTURE_EFFECT_SURFACE || CAPTURE_LIT_SURFACE || CAPTURE_AUGMENT_COLOR {
                let captured = capture_surface(vertex, uv, front_facing, surface, xr_graph_occlusion);
                if CAPTURE_EFFECT_SURFACE {
                    return captured;
                }
            }
            if DEBUG_MATERIAL {
                let color = debug_property(surface, xr_graph_occlusion);
                return vec4(color * alpha, alpha);
            }
            base = surface.base_color + surface.emissive;
            if SCREEN_INDIRECT_LIGHT {
                record_diffuse(select(-normal, normal, front_facing), vec3<f32>(0.0), vec3<f32>(0.0));
            }
        }
    } else {
        if CAPTURE_EFFECT_SURFACE || CAPTURE_LIT_SURFACE || CAPTURE_AUGMENT_COLOR {
            let oriented = select(-normal, normal, front_facing);
            let captured = capture_surface(vertex, uv, front_facing,
                XrMaterialSurface(srgb_to_linear(vertex.tint.rgb), vec3(0.0), oriented, 1.0, 0.0), 1.0);
            if CAPTURE_EFFECT_SURFACE {
                return captured;
            }
        }
        if MODEL_PARTICLES || material.params.w > 0.5 {
            alpha = vertex.tint.a * opacity;
        } else {
            alpha = opacity;
        }
        if DEBUG_MATERIAL {
            let surface = XrMaterialSurface(srgb_to_linear(vertex.tint.rgb), vec3(0.0),
                geometric_normal, 1.0, 0.0);
            var color = debug_property(surface, screen_ambient_visibility(vertex));
            if debug_tangent_mode() {
                color = debug_frame;
            } else if globals.material_debug == DEBUG_SHADOW_OCCLUSION {
                color = debug_shadow(vertex, normal);
            } else if globals.material_debug == DEBUG_DIFFUSE {
                color = shade_builtin(vertex, normal);
            }
            return vec4(color * alpha, alpha);
        }
        base = shade_builtin(vertex, normal);
    }
    if DEBUG_MATERIAL {
        return vec4(min(base, vec3(65000.0)) * alpha, alpha);
    }
    if CAPTURE_AUGMENT_COLOR {
        let output_alpha = clamp(captured_primary_color.a, 0.0, 1.0) * alpha;
        return vec4(max(captured_primary_color.rgb, vec3(0.0)) * output_alpha, output_alpha);
    }
    if (vertex.instance_metadata.x & 1u) != 0u {
        if SCREEN_REFLECTIONS {
            screen_reflection.normal_roughness = vec4<f32>(0.0);
        }
        if SCREEN_INDIRECT_LIGHT {
            screen_diffuse.response = vec3<f32>(0.0);
            screen_diffuse.ambient = vec3<f32>(0.0);
        }
        let highlighted = min(linear_to_srgb(base) * 0.75 + vec3<f32>(0.24), vec3<f32>(1.0));
        base = srgb_to_linear(highlighted);
    }
    if !DIRECT_LIGHTING && globals.fog.a > 0.0 {
        var depth_mix = 0.0;
        var depth_amount = 0.0;
        if globals.fog_depth.y > 0.0 {
            let depth = dot(globals.view_depth, vec4<f32>(vertex.world_and_lightmap_v.xyz, 1.0));
            depth_mix = clamp((depth - globals.fog_depth.x) * globals.fog_depth.y, 0.0, 1.0);
            depth_amount = fog_curve(depth_mix, globals.fog_depth.z);
        }
        var height_amount = 0.0;
        if globals.fog_height.y != 0.0 {
            let height = (vertex.world_and_lightmap_v.y - globals.fog_height.x) * globals.fog_height.y;
            height_amount = fog_curve(smoothstep(0.0, 1.0, height), globals.fog_height.z);
        }
        let fog = max(depth_amount, height_amount) * globals.fog.a;
        var fog_color = globals.fog.rgb;
        var surface_weight = vec3<f32>(1.0 - fog);
        if globals.fog_depth.w > 0.0 {
            let transmission = 1.0 - fog_curve(depth_mix, globals.fog_depth.w);
            let bright = base > fog_color;
            fog_color += max(base - fog_color, vec3<f32>(0.0)) * transmission;
            // Preserve the local slope of the color transfer for screen-space lighting.
            surface_weight += select(vec3<f32>(0.0), vec3<f32>(fog * transmission), bright);
        }
        base = mix(base, fog_color, fog);
        transmitted *= surface_weight;
        background_weight *= surface_weight;
        uncovered *= 1.0 - fog;
        if SCREEN_REFLECTIONS {
            screen_reflection.response *= surface_weight;
            screen_reflection.probe *= surface_weight;
        }
        if SCREEN_INDIRECT_LIGHT {
            screen_diffuse.response *= surface_weight;
            screen_diffuse.ambient *= surface_weight;
        }
    }
    if VOLUMETRIC_FOG {
        let fog = fog_to_surface(vertex.world_and_lightmap_v.xyz);
        // The screen-space transmission sample has already traversed foreground fog.
        base = base * fog.transmission
            + transmitted * (1.0 - fog.transmission)
            + fog.radiance * (vec3<f32>(1.0) - background_weight);
        if SCREEN_REFLECTIONS {
            screen_reflection.response *= fog.transmission;
            screen_reflection.probe *= fog.transmission;
        }
        if SCREEN_INDIRECT_LIGHT {
            screen_diffuse.response *= fog.transmission;
            screen_diffuse.ambient *= fog.transmission;
        }
    }
    if NO_DEPTH_EFFECTS {
        if SCREEN_REFLECTIONS {
            screen_reflection = ReflectionData(vec4<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0));
        }
        if SCREEN_INDIRECT_LIGHT {
            screen_diffuse = DiffuseScreenData(vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0));
        }
    }
    if LIMIT_BLEND_TINT {
        base = clamp(base, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return vec4<f32>(min(base, vec3<f32>(65000.0)) * alpha, alpha * (1.0 - clamp(uncovered, 0.0, 1.0)));
}
