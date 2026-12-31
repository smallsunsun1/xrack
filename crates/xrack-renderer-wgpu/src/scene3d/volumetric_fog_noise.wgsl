// Periodic 3D value noise. A lattice cell maps to the user-specified world size.
fn fog_noise_corner(grid: vec3<u32>) -> f32 {
    let wrapped = grid & vec3<u32>(255u);
    var bits = wrapped.x | (wrapped.y << 8u) | (wrapped.z << 16u);
    bits += 0x9e3779b9u;
    bits = (bits ^ (bits >> 16u)) * 0x7feb352du;
    bits = (bits ^ (bits >> 15u)) * 0x846ca68bu;
    bits ^= bits >> 16u;
    return f32(bits & 65535u) / 65535.0;
}

fn fog_lattice_noise(phase: vec3<f32>) -> f32 {
    let point = 256.0 * fract(phase);
    let cell = vec3<u32>(floor(point));
    let f = fract(point);
    let blend = f * f * (vec3<f32>(3.0) - 2.0 * f);
    let x0 = mix(fog_noise_corner(cell), fog_noise_corner(cell + vec3<u32>(1, 0, 0)), blend.x);
    let x1 = mix(fog_noise_corner(cell + vec3<u32>(0, 1, 0)), fog_noise_corner(cell + vec3<u32>(1, 1, 0)), blend.x);
    let x2 = mix(fog_noise_corner(cell + vec3<u32>(0, 0, 1)), fog_noise_corner(cell + vec3<u32>(1, 0, 1)), blend.x);
    let x3 = mix(fog_noise_corner(cell + vec3<u32>(0, 1, 1)), fog_noise_corner(cell + vec3<u32>(1, 1, 1)), blend.x);
    return mix(mix(x0, x1, blend.y), mix(x2, x3, blend.y), blend.z);
}

fn fog_noise_multiplier(volume: FogVolume, world: vec3<f32>, step_length: f32) -> f32 {
    let phase = world * volume.noise.w - volume.noise.xyz;
    let footprint = step_length * volume.noise.w * 256.0;
    let coarse_weight = 1.0 - smoothstep(0.45, 1.4, footprint);
    let detail_weight = 1.0 - smoothstep(0.45, 1.4, 2.0 * footprint);
    var coarse = 0.5;
    var detail = 0.5;
    if coarse_weight > 0.0 {
        coarse = mix(0.5, fog_lattice_noise(phase), coarse_weight);
    }
    if detail_weight > 0.0 {
        detail = mix(0.5, fog_lattice_noise(phase * 2.0 + vec3<f32>(0.317, 0.073, 0.591)), detail_weight);
    }
    let noise = clamp((mix(coarse, detail, 0.32) - 0.24) / 0.52, 0.0, 1.0);
    return mix(1.0, noise, volume.color.w);
}

fn sample_fog_density(ray: FogRay, distance: f32, step_length: f32, mask: u32) -> vec4<f32> {
    let world = ray.origin + ray.direction * distance;
    var result = vec4<f32>(0.0);
    var left = mask;
    while left != 0u {
        let index = firstTrailingBit(left);
        left &= left - 1u;
        let volume = globals.volumes[index];
        var density = profile_density(volume, ray, distance);
        if density > 0.0 && volume.color.w > 0.0 {
            density *= fog_noise_multiplier(volume, world, step_length);
        }
        result += vec4<f32>(volume.color.rgb, 1.0) * density;
    }
    return result;
}

fn integrate_noisy_fog(ray: FogRay, clip: vec2<f32>, count: u32) -> FogMedium {
    var hits: mat4x4f;
    var low: mat4x4f;
    var high: mat4x4f;
    let cuts = gather_fog_cuts(ray, clip, count, false, &hits, &low, &high);
    if cuts.used == 0u {
        return FogMedium(vec3<f32>(0.0), 1.0);
    }
    if !cuts.noisy {
        return integrate_fog_profiles(ray, clip, count);
    }

    // Each active volume occupies one bit. Four masks fit in each word.
    var masks0 = vec4u(0u);
    var masks1 = vec4u(0u);
    var occupied = 0u;
    var total_length = 0.0;
    for (var span = 1u; span < cuts.used; span += 1u) {
        let left = fog_cut(&low, &high, span - 1u);
        let right = fog_cut(&low, &high, span);
        if right <= left { continue; }
        var mask = 0u;
        for (var index = 0u; index < count; index += 1u) {
            if fog_covers(&hits, index, left, right) { mask |= 1u << index; }
        }
        if mask != 0u {
            let word = (span / 4u) % 4u;
            let bits = mask << ((span % 4u) * 8u);
            if span < 16u { masks0[word] |= bits; } else { masks1[word] |= bits; }
            occupied += 1u;
            total_length += right - left;
        }
    }

    // Reserve one sample per occupied interval and distribute the rest by
    // length. Lit fog measures extinction in the first sweep and reuses
    // those exact density and color samples to distribute the light budget.
    let budget = max(occupied, u32(globals.volume_clip_count.w));
    let extra = budget - occupied;
    var light_index = 0u;
    var state = vec4f(0.0, 0.0, 0.0, 1.0);
    var optical_depth = 0.0;
    var samples: array<vec4f, 64>;
    let sweeps = select(1u, 2u, FOG_SCATTERING);
    for (var sweep = 0u; sweep < sweeps; sweep += 1u) {
        var sample_index = 0u;
        let mass = fog_sample_mass(optical_depth);
        var extra_assigned = 0u;
        var traversed = 0.0;
        for (var span = 1u; span < cuts.used; span += 1u) {
            let packed = select(masks0, masks1, span >= 16u)[(span / 4u) % 4u];
            let mask = (packed >> ((span % 4u) * 8u)) & 255u;
            if mask == 0u { continue; }
            let left = fog_cut(&low, &high, span - 1u);
            let span_length = fog_cut(&low, &high, span) - left;
            traversed += span_length;
            let new_assigned = min(extra, u32(f32(extra) * (traversed / total_length)));
            let steps = 1u + new_assigned - extra_assigned;
            extra_assigned = new_assigned;
            let step_length = span_length / f32(steps);
            for (var cell = 0u; cell < steps; cell += 1u) {
                let near = fma(f32(cell), step_length, left);
                var medium: vec4f;
                if sweep == 0u {
                    medium = sample_fog_density(ray, near + 0.5 * step_length, step_length, mask);
                } else {
                    medium = samples[sample_index];
                }
                if sweep + 1u < sweeps {
                    samples[sample_index] = medium;
                    optical_depth += medium.a * step_length;
                } else if medium.a > 0.0 {
                    state = integrate_fog_segment(ray, near, step_length, medium.a, medium.rgb / medium.a,
                                                  mass, state, &light_index);
                }
                sample_index += 1u;
            }
        }
    }
    return FogMedium(state.rgb, state.a);
}
