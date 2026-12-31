// Density is affine between the world-Y ramp planes and constant outside them.
fn profile_density(volume: FogVolume, ray: FogRay, distance: f32) -> f32 {
    if volume.height.w == 0.0 {
        return volume.center_density.w;
    }
    let y = fma(ray.direction.y, distance, ray.origin.y);
    let factor = clamp((y - volume.height.x) * volume.height.z, 0.0, 1.0);
    return volume.center_density.w * factor;
}

fn profile_boundaries(volume: FogVolume, ray: FogRay, hit: vec2<f32>) -> vec4<f32> {
    if volume.height.w == 0.0 || ray.direction.y == 0.0 {
        return vec4<f32>(hit.x, hit.x, hit.y, hit.y);
    }
    let t = (volume.height.xy - vec2<f32>(ray.origin.y)) / ray.direction.y;
    let a = clamp(min(t.x, t.y), hit.x, hit.y);
    let b = clamp(max(t.x, t.y), hit.x, hit.y);
    return vec4<f32>(hit.x, a, b, hit.y);
}

fn profile_optical_depth(volume: FogVolume, ray: FogRay, cuts: vec4<f32>) -> f32 {
    var depth = 0.0;
    for (var index = 0u; index < 3u; index += 1u) {
        let a = cuts[index];
        let b = cuts[index + 1u];
        if b > a {
            depth += 0.5 * (profile_density(volume, ray, a) + profile_density(volume, ray, b)) * (b - a);
        }
    }
    return depth;
}

// Invert the quadratic integrated density, expressed as a fraction of a span.
fn profile_fraction(density: vec2<f32>, span: f32, transmission: f32) -> f32 {
    let depth = -log(max(transmission, 1e-24)) / span;
    let gradient = density.y - density.x;
    let root = sqrt(max(0.0, density.x * density.x + 2.0 * gradient * depth));
    let denominator = density.x + root;
    return clamp(2.0 * depth / max(denominator, 1e-20), 0.0, 1.0);
}

fn profile_tint(start: vec4<f32>, end: vec4<f32>, fraction: f32) -> vec3<f32> {
    let mixed = mix(start, end, fraction);
    return mixed.rgb / max(mixed.a, 1e-20);
}

fn integrate_profile_span(
    ray: FogRay,
    interval: vec2<f32>,
    before: vec4<f32>,
    after: vec4<f32>,
    colors: u32,
    sample_mass: f32,
    state: vec4f,
    light_index: ptr<function, u32>,
) -> vec4f {
    var radiance = state.rgb;
    let span = interval.y - interval.x;
    let density = vec2<f32>(before.a, after.a);
    let transmission = exp(-0.5 * (density.x + density.y) * span);
    let incoming = state.a;
    let outgoing = incoming * transmission;
    let weight = incoming * (1.0 - transmission);
    if weight > 0.0 {
        if colors == 1u || all(before == after) {
            let combined = before + after;
            radiance += weight * combined.rgb / combined.a;
        } else {
            // Two-point quadrature in opacity space handles differently colored
            // profiles while keeping their total extinction exact.
            let first = profile_fraction(density, span, mix(1.0, transmission, 0.211325));
            let second = profile_fraction(density, span, mix(1.0, transmission, 0.788675));
            radiance += weight * 0.5
                * (profile_tint(before, after, first) + profile_tint(before, after, second));
        }
    }
    if FOG_SCATTERING && sample_mass > 0.0 {
        let max_samples = u32(globals.volume_lighting.z);
        let energy = sample_mass * globals.volume_lighting.x;
        let removed = 1.0 - outgoing;
        while (*light_index) < max_samples {
            let sample_loss = (f32((*light_index)) + 0.5) * sample_mass;
            if sample_loss >= removed {
                break;
            }
            let relative = profile_fraction(density, span, (1.0 - sample_loss) / incoming);
            let distance = interval.x + relative * span;
            radiance += fog_incident_light(ray, distance)
                * profile_tint(before, after, relative) * energy;
            (*light_index) += 1u;
        }
    }
    return vec4f(radiance, outgoing);
}

// Four sorted cuts for each of at most eight volumes. Store the two
// endpoints separately so overlap checks never repeat ray intersections.
fn fog_cut(low: ptr<function, mat4x4f>, high: ptr<function, mat4x4f>, i: u32) -> f32 {
    if i < 16u { return (*low)[i / 4u][i % 4u]; }
    return (*high)[(i - 16u) / 4u][i % 4u];
}

// Merge two sorted groups of four cuts. Each half of the bitonic
// sequence needs a distance-two compare followed by adjacent pairs.
fn fog_sort_half(v: vec4f) -> vec4f {
    let t = vec4f(min(v.xy, v.zw), max(v.xy, v.zw));
    let a = min(t.xz, t.yw);
    let b = max(t.xz, t.yw);
    return vec4f(a.x, b.x, a.y, b.y);
}

fn fog_pair(a: vec4f, b: vec4f) -> mat2x4f {
    return mat2x4f(fog_sort_half(min(a, b.wzyx)), fog_sort_half(max(a, b.wzyx)));
}

fn fog_sort_bank(m: mat4x4f) -> mat4x4f {
    let even = fog_pair(m[0], m[2]);
    let odd = fog_pair(m[1], m[3]);
    let low = fog_pair(even[0], odd[0]);
    let high = fog_pair(even[1], odd[1]);
    let mid = fog_pair(low[1], high[0]);
    return mat4x4f(low[0], mid[0], mid[1], high[1]);
}

struct FogCuts {
    used: u32,
    optical_depth: f32,
    noisy: bool,
}

fn gather_fog_cuts(
    ray: FogRay, clip: vec2f, count: u32, measure: bool,
    hits: ptr<function, mat4x4f>, low: ptr<function, mat4x4f>, high: ptr<function, mat4x4f>,
) -> FogCuts {
    var used = 0u;
    var optical_depth = 0.0;
    var noisy = false;
    for (var index = 0u; index < count; index += 1u) {
        let volume = globals.volumes[index];
        let hit = fog_interval(volume, ray, clip);
        let row = index % 4u;
        let column = 2u * (index / 4u);
        (*hits)[column][row] = hit.x;
        (*hits)[column + 1u][row] = hit.y;
        if hit.y <= hit.x { continue; }
        noisy = noisy || volume.color.w > 0.0;
        let cuts = profile_boundaries(volume, ray, hit);
        if used < 4u { (*low)[used] = cuts; } else { (*high)[used - 4u] = cuts; }
        used += 1u;
        if measure {
            optical_depth += profile_optical_depth(volume, ray, cuts);
        }
    }
    // Each column is sorted already. Merge the groups of four columns
    // with an odd-even merge network. Duplicate cuts make zero-length
    // spans, which the integrators skip before allocating any samples.
    if used > 1u {
        let tail = vec4f(3.402823e38);
        if used < 4u {
            (*low)[3] = tail;
            if used < 3u { (*low)[2] = tail; }
        }
        *low = fog_sort_bank(*low);
        if used > 4u {
            if used < 8u { (*high)[3] = tail; }
            if used < 7u { (*high)[2] = tail; }
            if used < 6u { (*high)[1] = tail; }
            *high = fog_sort_bank(*high);
            let a = fog_pair((*low)[0], (*high)[0]);
            let b = fog_pair((*low)[1], (*high)[1]);
            let c = fog_pair((*low)[2], (*high)[2]);
            let d = fog_pair((*low)[3], (*high)[3]);
            let x = fog_pair(c[0], a[1]);
            let y = fog_pair(d[0], b[1]);
            let p = fog_pair(b[0], x[0]);
            let q = fog_pair(y[0], x[1]);
            let r = fog_pair(y[1], c[1]);
            *low = mat4x4f(a[0], p[0], p[1], q[0]);
            *high = mat4x4f(q[1], r[0], r[1], d[1]);
        }
    }
    return FogCuts(used * 4u, optical_depth, noisy);
}

fn fog_covers(hits: ptr<function, mat4x4f>, index: u32, a: f32, b: f32) -> bool {
    let row = index % 4u;
    let column = 2u * (index / 4u);
    return (*hits)[column][row] <= a && (*hits)[column + 1u][row] >= b;
}

fn integrate_fog_profiles(ray: FogRay, clip: vec2<f32>, count: u32) -> FogMedium {
    if !FOG_SCATTERING && count == 1u {
        let volume = globals.volumes[0];
        let hit = fog_interval(volume, ray, clip);
        if hit.y <= hit.x {
            return FogMedium(vec3<f32>(0.0), 1.0);
        }
        let optical_depth = profile_optical_depth(volume, ray, profile_boundaries(volume, ray, hit));
        let transmission = exp(-optical_depth);
        return FogMedium(volume.color.rgb * (1.0 - transmission), transmission);
    }

    var hits: mat4x4f;
    var low: mat4x4f;
    var high: mat4x4f;
    let cuts = gather_fog_cuts(ray, clip, count, FOG_SCATTERING, &hits, &low, &high);
    var light_index = 0u;
    var state = vec4f(0.0, 0.0, 0.0, 1.0);
    let sample_mass = fog_sample_mass(cuts.optical_depth);
    for (var index = 1u; index < cuts.used; index += 1u) {
        let a = fog_cut(&low, &high, index - 1u);
        let b = fog_cut(&low, &high, index);
        if b <= a {
            continue;
        }
        var before = vec4<f32>(0.0);
        var after = vec4<f32>(0.0);
        var colors = 0u;
        for (var volume_index = 0u; volume_index < count; volume_index += 1u) {
            if fog_covers(&hits, volume_index, a, b) {
                let volume = globals.volumes[volume_index];
                let d0 = profile_density(volume, ray, a);
                let d1 = profile_density(volume, ray, b);
                before += vec4<f32>(volume.color.rgb, 1.0) * d0;
                after += vec4<f32>(volume.color.rgb, 1.0) * d1;
                colors += select(0u, 1u, d0 + d1 > 0.0);
            }
        }
        if before.a + after.a > 0.0 {
            state = integrate_profile_span(ray, vec2<f32>(a, b), before, after, colors, sample_mass, state, &light_index);
        }
    }
    return FogMedium(state.rgb, state.a);
}
