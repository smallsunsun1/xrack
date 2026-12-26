// Imported, untextured triangle materials with whole-scene directional lights.
// Specialize away the plane loop and its discard for ordinary views. This
// also lets the opaque pass use early depth testing on tiled GPUs.
override CLIP_SECTIONS: bool = true;
override GLOBAL_DIRECTIONAL_COUNT: u32 = 0u;
override ALPHA_COVERAGE: bool = true;
override USE_VERTEX_COLORS: bool = true;
override UNLIT_PRIMITIVE: bool = false;
override PBR_MATERIAL: bool = true;
override ENCODE_SRGB: bool = false;
override ORTHOGRAPHIC_PROJECTION: bool = false;
override PERSPECTIVE_PROJECTION: bool = false;
override NORMAL_USES_MODEL_BASIS: bool = false;
override VERTEX_ILLUMINATION: bool = false;
override SELECTION_HIGHLIGHT: bool = true;

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var<uniform> lighting: Lighting;
struct CompactMaterial {
    base: vec4<f32>,
    // Cutoff, scalar opacity, alpha mode.
    coverage: vec4<f32>,
    // Metallic, squared GGX alpha, dielectric and mixed Fresnel F90.
    optical: vec4<f32>,
    dielectric_f0: vec4<f32>,
    emissive: vec4<f32>,
}

@group(1) @binding(0) var<uniform> fixed_material: CompactMaterial;
// The per-vertex slot is constant over a triangle. The palette path is
// restricted to opaque surfaces without section planes.
@group(1) @binding(1) var<uniform> palette: array<CompactMaterial,64>;

struct CompactVertex {
    @builtin(vertex_index) index: u32,
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(3) color: vec4<f32>,
    @location(4) model0: vec4<f32>,
    @location(5) model1: vec4<f32>,
    @location(6) model2: vec4<f32>,
    @location(7) tint: vec4<f32>,
    @location(8) metadata: vec2<u32>,
}

struct CompactVertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) @interpolate(flat) tint: vec4<f32>,
    @location(2) @interpolate(flat) flags: u32,
    @location(4) color: vec4<f32>,
    @location(6) world: vec3<f32>,
    @location(7) @interpolate(flat) section_rank: u32,
}

fn transform(vertex: CompactVertex, material: CompactMaterial) -> CompactVertexOut {
    let local = vec4(vertex.position, 1.0);
    let world = vec4(dot(vertex.model0, local), dot(vertex.model1, local), dot(vertex.model2, local), 1.0);
    var normal = vec3<f32>(0.0);
    if PBR_MATERIAL {
        let x = vec3(vertex.model0.x, vertex.model1.x, vertex.model2.x);
        let y = vec3(vertex.model0.y, vertex.model1.y, vertex.model2.y);
        let z = vec3(vertex.model0.z, vertex.model1.z, vertex.model2.z);
        if NORMAL_USES_MODEL_BASIS {
            normal = vertex.normal.x * x + vertex.normal.y * y + vertex.normal.z * z;
        } else {
            let orientation = select(1.0, -1.0, (vertex.metadata.x & 4u) != 0u);
            normal = orientation * (vertex.normal.x * cross(y, z)
                + vertex.normal.y * cross(z, x)
                + vertex.normal.z * cross(x, y));
        }
    }
    var tint = vec4(srgb_to_linear(vertex.tint.rgb), vertex.tint.a);
    if !USE_VERTEX_COLORS {
        tint = vec4(tint.rgb * material.base.rgb, tint.a);
    }
    var output = CompactVertexOut(mesh_clip_from_world(world), normal, tint,
        vertex.metadata.x, vertex.color, select(world.xyz, vec3(0.0), ORTHOGRAPHIC_PROJECTION && !CLIP_SECTIONS), vertex.metadata.y >> 16u);
    // Equal vertex colors and normals per triangle make illumination uniform
    // over the face under directional lights and a parallel view.
    if VERTEX_ILLUMINATION {
        let alpha = surface_alpha(output, material);
        output.tint = select(vec4(0.0), shade(output, true, alpha, material), alpha > 0.0);
    }
    return output;
}

struct PackedVertex {
    @builtin(vertex_index) index: u32,
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(4) model0: vec4<f32>,
    @location(5) model1: vec4<f32>,
    @location(6) model2: vec4<f32>,
    @location(7) tint: vec4<f32>,
    @location(8) metadata: vec2<u32>,
}

@vertex
fn vertex_packed(vertex: PackedVertex) -> CompactVertexOut {
    return transform(CompactVertex(vertex.index, vertex.position, vertex.normal,
        vec4(1.0), vertex.model0, vertex.model1, vertex.model2, vertex.tint, vertex.metadata), fixed_material);
}

@vertex
fn vertex_main(vertex: CompactVertex) -> CompactVertexOut {
    return transform(vertex, fixed_material);
}

@vertex
fn vertex_morph(vertex: CompactVertex) -> CompactVertexOut {
    let delta = morph_displacement(vertex.index, MORPH_FRAME | MORPH_SURFACE);
    var deformed = vertex;
    deformed.position += delta.position;
    deformed.normal = morph_normal(vertex.normal, delta.normal);
    if morph_settings.geometry.y > 10u {
        deformed.color = clamp(vertex.color + delta.color, vec4(0.0), vec4(1.0));
    }
    return transform(deformed, fixed_material);
}

struct CompactLighting {
    n: vec3<f32>,
    v: vec3<f32>,
    nv: f32,
    alpha2: f32,
    smith_v: f32,
    f0: vec3<f32>,
    diffuse: vec3<f32>,
}

fn directional_light(light: Light, surface: CompactLighting, material: CompactMaterial) -> vec3<f32> {
    let l = light.axis_inverse_range.xyz;
    let nl = clamp(dot(surface.n, l), 0.0, 1.0);
    if nl <= 0.0 {
        return vec3(0.0);
    }
    let h = normalize(surface.v + l);
    let vh = clamp(dot(surface.v, h), 0.0, 1.0);
    let edge = fresnel_edge(vh);
    let fresnel = mix(surface.f0, vec3(material.optical.w), edge);
    // The same F90 applies to all dielectric channels, so the maximum
    // commutes with interpolation for the clamped Fresnel weight.
    let energy = 1.0 - mix(material.dielectric_f0.w, material.optical.z, edge);
    let diffuse = energy * surface.diffuse;
    let nh = clamp(dot(surface.n, h), 0.0, 1.0);
    let specular = fresnel * ggx_scale(nl, surface.nv, nh, surface.alpha2, surface.smith_v);
    return ((diffuse + specular) * nl) * light.radiance.xyz;
}

fn directional_color(world: vec3<f32>, n: vec3<f32>, albedo: vec3<f32>, material: CompactMaterial) -> vec3<f32> {
    var v = -globals.view_depth.xyz;
    if PERSPECTIVE_PROJECTION {
        v = normalize(globals.eye.xyz - world);
    } else if !ORTHOGRAPHIC_PROJECTION {
        v = select(v, normalize(globals.eye.xyz - world), globals.eye.w < 0.5);
    }
    let nv = clamp(dot(n, v), 0.0, 1.0);
    if nv <= 0.0 {
        return material.emissive.rgb;
    }
    let metallic = material.optical.x;
    let alpha2 = material.optical.y;
    let surface = CompactLighting(n, v, nv, alpha2,
        sqrt(nv * nv * (1.0 - alpha2) + alpha2),
        mix(material.dielectric_f0.xyz, albedo, metallic),
        (albedo * (1.0 - metallic)) / 3.14159265);
    var direct = vec3(0.0);
    if GLOBAL_DIRECTIONAL_COUNT >= 1u {
        direct += directional_light(lighting.lights[0], surface, material);
    }
    if GLOBAL_DIRECTIONAL_COUNT == 2u {
        direct += directional_light(lighting.lights[1], surface, material);
    }
    return material.emissive.rgb + direct;
}

fn shade(vertex: CompactVertexOut, front: bool, alpha: f32, material: CompactMaterial) -> vec4<f32> {
    var albedo = vertex.tint.rgb;
    if USE_VERTEX_COLORS {
        albedo *= material.base.rgb * vertex.color.rgb;
    }
    var base = albedo;
    if PBR_MATERIAL {
        let normal = normalize(vertex.normal);
        base = directional_color(vertex.world, select(-normal, normal, front), albedo, material);
    } else if UNLIT_PRIMITIVE {
        base += material.emissive.rgb;
    }
    if SELECTION_HIGHLIGHT && (vertex.flags & 1u) != 0u {
        let highlighted = min(linear_to_srgb(base) * 0.75 + vec3<f32>(0.24), vec3<f32>(1.0));
        base = srgb_to_linear(highlighted);
    }
    return target_color(vec4(min(base, vec3<f32>(65000.0)) * alpha, alpha));
}

@fragment
fn fragment_opaque(vertex: CompactVertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    if CLIP_SECTIONS && mesh_section_distance(vertex.world, vertex.section_rank) < 0.0 {
        discard;
    }
    if VERTEX_ILLUMINATION {
        return vertex.tint;
    }
    return shade(vertex, front, 1.0, fixed_material);
}

fn surface_alpha(vertex: CompactVertexOut, material: CompactMaterial) -> f32 {
    let vertex_color = select(vec4<f32>(1.0), vertex.color, USE_VERTEX_COLORS);
    let surface = material.base * vertex_color;
    var alpha = 1.0;
    if ALPHA_COVERAGE {
        let opacity = material.coverage.y;
        let fades = opacity < 1.0;
        let coverage = material_coverage(material.coverage.z, surface.a, vertex.tint.a, opacity, fades);
        if material.coverage.x >= 0.0 && coverage.y < material.coverage.x {
            return 0.0;
        }
        if material.coverage.z > 0.5 || fades {
            alpha = coverage.x;
        }
    }
    return alpha;
}

@fragment
fn fragment_main(vertex: CompactVertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    if CLIP_SECTIONS && mesh_section_distance(vertex.world, vertex.section_rank) < 0.0 {
        discard;
    }
    if VERTEX_ILLUMINATION {
        if vertex.tint.a <= 0.0 {
            discard;
        }
        return vertex.tint;
    }
    let alpha = surface_alpha(vertex, fixed_material);
    if alpha <= 0.0 {
        discard;
    }
    return shade(vertex, front, alpha, fixed_material);
}

@vertex
fn vertex_palette(vertex: CompactVertex, @location(2) slot:u32) -> CompactVertexOut {
    var out=transform(vertex,palette[slot]);
    out.section_rank=slot;
    return out;
}

@vertex
fn vertex_palette_packed(vertex: PackedVertex, @location(2) slot:u32) -> CompactVertexOut {
    var out=transform(CompactVertex(vertex.index,vertex.position,vertex.normal,
        vec4(1.0),vertex.model0,vertex.model1,vertex.model2,vertex.tint,vertex.metadata),palette[slot]);
    out.section_rank=slot;
    return out;
}

@fragment
fn fragment_palette(vertex:CompactVertexOut, @builtin(front_facing) front:bool) -> @location(0) vec4f {
    if VERTEX_ILLUMINATION { return vertex.tint; }
    return shade(vertex,front,1.0,palette[vertex.section_rank]);
}
