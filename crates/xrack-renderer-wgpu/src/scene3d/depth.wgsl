override DEPTH_ALPHA: u32 = 0u;
override DEPTH_TEST_MATERIAL: bool = true;
override DEPTH_LOD_FADE: bool = false;

struct Projection {
    x: vec4<f32>,
    y: vec4<f32>,
    z: vec4<f32>,
    w: vec4<f32>,
    sections: array<vec4<f32>, 6>,
    section_meta: vec4<u32>,
    section_ranges: array<vec4<u32>, 2>,
}

struct Material {
    base: vec4<f32>,
    params: vec4<f32>,
    base_uv: TextureTransform,
    channels: vec4<u32>,
    shader_parameters: vec4<f32>,
    opacity_uv: TextureTransform,
    opacity_sampling: vec4<u32>,
    primitive_sizes: vec4<f32>,
}

@group(0) @binding(0) var<uniform> clip: Projection;
@group(0) @binding(1) var<uniform> point_extent: vec4<f32>;
@group(1) @binding(0) var<uniform> material: Material;
@group(1) @binding(1) var base_texture: texture_2d<f32>;
@group(1) @binding(2) var base_sampler: sampler;

struct Geometry {
    @builtin(vertex_index) index: u32,
    @location(0) position: vec3<f32>,
    @location(4) x: vec4<f32>,
    @location(5) y: vec4<f32>,
    @location(6) z: vec4<f32>,
    @location(7) tint: vec4<f32>,
    @location(8) metadata: vec2<u32>,
    @location(15) instance_data: vec4<f32>,
}

fn geometry_world(vertex: Geometry, position: vec3<f32>) -> vec4<f32> {
    let local = vec4(xr_displaced_vertex(position, material.shader_parameters, vertex.instance_data,
        xr_instance_number(vertex.metadata.x), vertex.tint, mat3x4(vertex.x, vertex.y, vertex.z)), 1.0);
    return vec4<f32>(dot(vertex.x, local), dot(vertex.y, local), dot(vertex.z, local), 1.0);
}

fn depth_clip(world: vec4<f32>) -> vec4<f32> {
    return vec4(dot(clip.x, world), dot(clip.y, world), dot(clip.z, world), dot(clip.w, world));
}

fn geometry_clip(vertex: Geometry, position: vec3<f32>) -> vec4<f32> {
    return depth_clip(geometry_world(vertex, position));
}

fn project_world(vertex: Geometry, world: vec4<f32>) -> vec4<f32> {
    let center = depth_clip(world);
    var position = xr_point_corner(center, vertex.index, material.primitive_sizes.x, point_extent.xy);
    // XRack widen depth
    return position;
}

fn project(vertex: Geometry) -> vec4<f32> {
    return project_world(vertex, geometry_world(vertex, vertex.position));
}

@vertex
fn vertex_opaque(vertex: Geometry) -> @builtin(position) vec4<f32> {
    return project(vertex);
}

struct MaskVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec4<f32>,
    @location(1) alpha: vec2<f32>,
    @location(2) @interpolate(flat) metadata: vec2<u32>,
    @location(3) world: vec3<f32>,
}

fn mask_vertex(vertex: Geometry, uv: vec4<f32>, alpha: f32) -> MaskVertex {
    let world = geometry_world(vertex, vertex.position);
    return MaskVertex(project_world(vertex, world), uv, vec2<f32>(alpha, vertex.tint.a),
        vertex.metadata, world.xyz);
}

@vertex
fn vertex_mask(vertex: Geometry, @location(2) uv: vec2<f32>, @location(3) color: vec4<f32>,
    @location(9) uv1: vec2<f32>) -> MaskVertex {
    return mask_vertex(vertex, vec4(uv, uv1), color.a);
}

// Instance alpha also covers particles hidden by an affector or lifetime fade.
fn particle_shadow_position(vertex: Geometry, world: vec4<f32>) -> vec4<f32> {
    if vertex.tint.a < 0.5 {
        return vec4<f32>(0.0, 0.0, 2.0, 1.0);
    }
    return project_world(vertex, world);
}

@vertex
fn vertex_particle_opaque(vertex: Geometry) -> @builtin(position) vec4<f32> {
    return particle_shadow_position(vertex, geometry_world(vertex, vertex.position));
}

@vertex
fn vertex_particle_mask(vertex: Geometry, @location(2) uv: vec2<f32>, @location(3) color: vec4<f32>,
    @location(9) uv1: vec2<f32>) -> MaskVertex {
    let world = geometry_world(vertex, vertex.position);
    return MaskVertex(particle_shadow_position(vertex, world), vec4(uv, uv1),
        vec2<f32>(color.a, 1.0), vertex.metadata, world.xyz);
}

@vertex
fn vertex_skin_opaque(vertex: Geometry, weights: SkinWeights) -> @builtin(position) vec4<f32> {
    var deformed = vertex;
    deformed.position = skin_point(skin_transform(weights), vertex.position);
    return project(deformed);
}

@vertex
fn vertex_skin_mask(vertex: Geometry, weights: SkinWeights, @location(2) uv: vec2<f32>,
                    @location(3) color: vec4<f32>,
    @location(9) uv1: vec2<f32>) -> MaskVertex {
    var deformed = vertex;
    deformed.position = skin_point(skin_transform(weights), vertex.position);
    return mask_vertex(deformed, vec4(uv, uv1), color.a);
}

@vertex
fn vertex_morph_opaque(vertex: Geometry) -> @builtin(position) vec4<f32> {
    var deformed = vertex;
    deformed.position += morph_displacement(vertex.index, 0u).position;
    return project(deformed);
}

@vertex
fn vertex_morph_mask(vertex: Geometry, @location(2) uv: vec2<f32>,
                     @location(3) color: vec4<f32>,
    @location(9) uv1: vec2<f32>) -> MaskVertex {
    let delta = morph_displacement(vertex.index, MORPH_COVERAGE);
    var deformed = vertex;
    deformed.position = vertex.position + delta.position;
    return mask_vertex(deformed, vec4(uv, uv1) + delta.uvs, clamp(color.a + delta.color.a, 0.0, 1.0));
}

@vertex
fn vertex_skin_morph_opaque(vertex: Geometry, weights: SkinWeights) -> @builtin(position) vec4<f32> {
    var deformed = vertex;
    deformed.position = skin_point(skin_transform(weights), vertex.position + morph_displacement(vertex.index, 0u).position);
    return project(deformed);
}

@vertex
fn vertex_skin_morph_mask(vertex: Geometry, weights: SkinWeights,
                          @location(2) uv: vec2<f32>, @location(3) color: vec4<f32>,
    @location(9) uv1: vec2<f32>) -> MaskVertex {
    let delta = morph_displacement(vertex.index, MORPH_COVERAGE);
    var deformed = vertex;
    deformed.position = skin_point(skin_transform(weights), vertex.position + delta.position);
    return mask_vertex(deformed, vec4(uv, uv1) + delta.uvs, clamp(color.a + delta.color.a, 0.0, 1.0));
}

fn rejects_material_depth(vertex: MaskVertex) -> bool {
    var surface = material.base.a * coverage_vertex_alpha(material.channels, vertex.alpha.x);
    if material.params.z > 0.5 && base_texture_uses_alpha(material.channels)
        && (material.params.w < 1.5 || material.params.x >= 0.0) {
        surface *= sample_base_texture(base_texture, base_sampler, material.base_uv,
            base_texture_coordinates(vertex.uv, material.primitive_sizes.z)).a;
    }
    let has_map = xr_has_opacity_map(material.channels.w);
    var opacity = xr_scalar_opacity(material.channels.w);
    let fades = has_map || opacity < 1.0;
    if has_map {
        opacity = xr_material_opacity(material.channels.w, material.opacity_uv, material.opacity_sampling,
            vertex.uv, dpdx(vertex.uv), dpdy(vertex.uv));
    }
    let coverage = material_coverage(material.params.w, surface, vertex.alpha.y, opacity, fades);
    return coverage.y < material.params.x
        || (DEPTH_ALPHA == 1u && coverage.x <= 0.0)
        || (DEPTH_ALPHA == 2u && coverage.x < 1.0);
}

@fragment
fn fragment_mask(vertex: MaskVertex) {
    let rank = vertex.metadata.y >> 16u;
    for (var index = 0u; index < clip.section_meta.x; index++) {
        let range = clip.section_ranges[index / 4u][index % 4u];
        if (range == 0u || (rank >= (range & 65535u) && rank <= range >> 16u))
            && dot(clip.sections[index], vec4<f32>(vertex.world, 1.0)) < 0.0 {
            discard;
        }
    }
    if DEPTH_TEST_MATERIAL && rejects_material_depth(vertex) {
        discard;
    }
    if DEPTH_LOD_FADE && !xr_lod_covered(vertex.metadata.x, vertex.position.xy) {
        discard;
    }
}
