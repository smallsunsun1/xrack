// Stable world-space soil detail follows the sculpted surface at any zoom.
fn iw_hash(cell: vec2<f32>) -> f32 {
    let q = fract(vec3(cell.xyx) * vec3(0.1031, 0.1030, 0.0973));
    let p = q + dot(q, q.yzx + vec3(33.33));
    return fract((p.x + p.y) * p.z);
}

// Value noise and its analytic gradient in the XZ plane.
fn iw_grain(point: vec2<f32>) -> vec3<f32> {
    let c = floor(point);
    let f = fract(point);
    let u = f * f * (3.0 - 2.0 * f);
    let d = 6.0 * f * (1.0 - f);
    let a = iw_hash(c);
    let b = iw_hash(c + vec2(1.0, 0.0));
    let e = iw_hash(c + vec2(0.0, 1.0));
    let g = iw_hash(c + vec2(1.0)) + a - b - e;
    return vec3(a + (b-a)*u.x + (e-a)*u.y + g*u.x*u.y,
                d.x * (b-a+g*u.y), d.y * (e-a+g*u.x));
}

fn scene_material(input: XrMaterialInput, surface: XrMaterialSurface) -> XrMaterialSurface {
    let p = input.world_position.xz;
    let broad = iw_grain(p*0.64);
    let stones = iw_grain(p*5.5 + broad.yz*0.085);
    let grit = iw_grain(p*19.0);
    let base = surface.base_color;
    let grass = smoothstep(-0.02, 0.035, base.g-base.r*0.85);
    let wet = smoothstep(0.52, 0.97, broad.x) * (1.0-grass);
    let slopes = stones.yz * 0.145 + grit.yz * 0.072;
    var result = surface;
    result.normal = normalize(surface.normal + vec3(-slopes.x, 0.0, -slopes.y));
    result.roughness = clamp(0.85-0.38*wet + (grit.x-0.5)*0.16, 0.32, 0.96);
    result.metallic = 0.0;
    let mottling = (0.82 + 0.35*broad.x) * (0.79 + 0.31*stones.x + 0.11*grit.x);
    result.base_color = base * mix(vec3(1.03,1.01,0.96),vec3(0.76,1.12,1.14),grass) * mottling * (1.0 - wet * 0.26);
    return result;
}
