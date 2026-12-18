// Shared surface and particle light layout and punctual attenuation.
struct Light {
    position_kind: vec4<f32>,
    axis_inverse_range: vec4<f32>,
    // RGB radiance and the one-based index of the shadow light.
    radiance: vec4<f32>,
    // Cone scale, cone offset, and fully baked light flag.
    cone: vec3<f32>,
    scope: u32,
    // Constant, linear and quadratic coefficients in scene units.
    falloff: vec4<f32>,
}

struct ScopedAmbient {
    color: vec3<f32>,
    scope: u32,
}

struct AmbientFill {
    color: vec3<f32>,
    scoped_count: u32,
}

struct Lighting {
    ambient: vec4<f32>,
    // Active count, explicit list, inverse-square-only punctual lights, reserved.
    settings: vec4<f32>,
    lights: array<Light, 128>,
    // Strength, signed radius (negative for world units), taps and bias.
    shadow_sampling: array<vec4<f32>, 4>,
    ambient_fill: AmbientFill,
    scoped_fill: array<ScopedAmbient, 128>,
    cluster_origin: vec4<f32>,
    cluster_scale: vec4<f32>,
    cells: array<vec4<u32>, 240>,
}

fn cluster_mask(world: vec3<f32>, count: u32) -> vec4<u32> {
    if count <= 16u { return vec4<u32>(0u); }
    let p = (world - lighting.cluster_origin.xyz) * lighting.cluster_scale.xyz;
    // Forward+ packs four one-word cells into a vec4 when all light IDs
    // fit in 32 bits. The shared fog and surface readers use the same ABI.
    if count <= 32u || lighting.cluster_scale.w < 0. {
        let cell = vec3<u32>(clamp(p, vec3<f32>(0.0), vec3<f32>(19.0, 2.0, 15.0)));
        let index = cell.x + 20u * (cell.y + 3u * cell.z);
        let word = lighting.cells[index >> 2u][index & 3u];
        let implicit = u32(max(-lighting.cluster_scale.w, 0.0));
        return vec4u(word | implicit, select(0u, 1u, (word & implicit) != 0u), 0u, 0u);
    }
    // The first 32 lights use one word per cell. Consecutive cells
    // share the overflow words; restore the original indices before
    // iterating so even floating-point accumulation order stays unchanged.
    if lighting.cluster_scale.w > 0.0 {
        let dims = u32(lighting.cluster_origin.w);
        let nx = dims & 31u;
        let nz = dims >> 5u;
        let c = vec3u(clamp(p,vec3f(0.),vec3f(f32(nx-1u),2.,f32(nz-1u))));
        let index = c.x + nx * (c.y + 3u*c.z);
        let bits = u32(lighting.cluster_scale.w);
        let high = nx*3u*nz + ((index*bits)>>5u);
        let lo = lighting.cells[index>>2u][index&3u];
        let word = lighting.cells[high>>2u][high&3u];
        return vec4u(lo,(word >> ((index*bits)&31u)) & ((1u<<bits)-1u),0u,0u);
    }
    if lighting.cluster_origin.w == 2.0 {
        let cell = vec3<u32>(clamp(p, vec3<f32>(0.0), vec3<f32>(15.0, 2.0, 9.0)));
        let index = cell.x + 16u * (cell.y + 3u * cell.z);
        let pair = lighting.cells[index >> 1u];
        return vec4<u32>(select(pair.xy, pair.zw, (index & 1u) != 0u), 0u, 0u);
    }
    let cell = vec3<u32>(clamp(p, vec3<f32>(0.0), vec3<f32>(9.0, 2.0, 7.0)));
    return lighting.cells[cell.x + 10u * (cell.y + 3u * cell.z)];
}

fn next_light(bits: vec4<u32>, start: u32, count: u32) -> u32 {
    if count <= 16u || start >= count { return start; }
    if count <= 64u {
        if start < 32u {
            let lo = bits.x & (0xffffffffu << start);
            if lo != 0u { return firstTrailingBit(lo); }
        }
        let hi = bits.y & (0xffffffffu << (max(start,32u) - 32u));
        return select(count, 32u + firstTrailingBit(hi), hi != 0u);
    }
    var word = start >> 5u;
    var remaining = bits[word] & (0xffffffffu << (start & 31u));
    while remaining == 0u {
        word += 1u;
        if word >= 4u { return count; }
        remaining = bits[word];
    }
    return 32u * word + firstTrailingBit(remaining);
}

struct IncidentLight {
    axis: vec3<f32>,
    radiance: vec3<f32>,
    attenuation: f32,
}

fn incident_light(light: Light, world: vec3<f32>) -> IncidentLight {
    let kind = light.position_kind.w;
    if kind == 0.0 {
        return IncidentLight(light.axis_inverse_range.xyz, light.radiance.xyz, 1.0);
    }
    let delta = light.position_kind.xyz - world;
    let distance_squared = dot(delta, delta);
    let none = IncidentLight(vec3<f32>(0.0), vec3<f32>(0.0), 0.0);
    if distance_squared <= 0.000001 {
        return none;
    }
    var fade = 1.0;
    if light.axis_inverse_range.w > 0.0 {
        let fraction = distance_squared * light.axis_inverse_range.w;
        if fraction >= 1.0 {
            return none;
        }
        fade = 1.0 - fraction * fraction;
    }
    let axis = delta * inverseSqrt(distance_squared);
    if kind == 2.0 {
        let cosine = dot(axis, light.axis_inverse_range.xyz);
        let cone = clamp(cosine * light.cone.x + light.cone.y, 0.0, 1.0);
        if cone == 0.0 {
            return none;
        }
        fade *= cone * cone;
    }
    // Uniform across the view. Keep the general expression for custom
    // falloff and non-finite distances. Do not change the final division.
    var denominator = distance_squared;
    if lighting.settings.z == 0.0 || !(distance_squared <= 3.4028234663852886e38f) {
        denominator = light.falloff.x + light.falloff.y * sqrt(distance_squared)
            + light.falloff.z * distance_squared;
    }
    let attenuation = fade / max(denominator, 0.0001);
    return IncidentLight(axis, min(light.radiance.xyz * attenuation, vec3<f32>(1000000.0)), attenuation);
}
