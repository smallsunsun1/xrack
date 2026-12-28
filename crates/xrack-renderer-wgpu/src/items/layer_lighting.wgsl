// Local positions use logical pixels with +Y down. Texture data in the
// normal and ORM slots is numeric, while painted colors are display RGB.
struct EffectUniforms {
    origin: vec2<f32>,
    ambient: vec4<f32>,
    surface: vec3<f32>,
    emission_gain: f32,
    exposure: f32,
    lamp_count: i32,
    use_normal: bool,
    use_orm: bool,
    use_emission: bool,
    green_up: bool,
    pose0: vec3<f32>, limits0: vec3<f32>, cone0: vec3<f32>, tint0: vec4<f32>, mask0: f32, region0: vec3<f32>,
    pose1: vec3<f32>, limits1: vec3<f32>, cone1: vec3<f32>, tint1: vec4<f32>, mask1: f32, region1: vec3<f32>,
    pose2: vec3<f32>, limits2: vec3<f32>, cone2: vec3<f32>, tint2: vec4<f32>, mask2: f32, region2: vec3<f32>,
    pose3: vec3<f32>, limits3: vec3<f32>, cone3: vec3<f32>, tint3: vec4<f32>, mask3: f32, region3: vec3<f32>,
    pose4: vec3<f32>, limits4: vec3<f32>, cone4: vec3<f32>, tint4: vec4<f32>, mask4: f32, region4: vec3<f32>,
    pose5: vec3<f32>, limits5: vec3<f32>, cone5: vec3<f32>, tint5: vec4<f32>, mask5: f32, region5: vec3<f32>,
    pose6: vec3<f32>, limits6: vec3<f32>, cone6: vec3<f32>, tint6: vec4<f32>, mask6: f32, region6: vec3<f32>,
    pose7: vec3<f32>, limits7: vec3<f32>, cone7: vec3<f32>, tint7: vec4<f32>, mask7: f32, region7: vec3<f32>,
}

fn linear_rgb(c: vec3f) -> vec3f {
    return select(c / 12.92, pow((c + 0.055) / 1.055, vec3f(2.4)), c > vec3f(0.04045));
}

fn display_rgb(c: vec3f) -> vec3f {
    let x = clamp(c, vec3f(0.0), vec3f(1.0));
    return select(x * 12.92, 1.055 * pow(x, vec3f(1.0 / 2.4)) - 0.055, x > vec3f(0.0031308));
}

struct Surface {
    xy: vec2f,
    normal: vec3f,
    diffuse: vec3f,
    f0: vec3f,
    alpha2: f32,
}

// Isotropic GGX for an orthographic view. The bounded attenuation equals
// one at the projected center and joins the unlit region smoothly.
fn evaluate(s: Surface, light: vec3f, limits: vec3f, cone: vec3f,
            tint: vec4f, visibility: f32, region: vec3f, slot: u32, uv: vec2f) -> vec3f {
    let d = light.xy - s.xy;
    let r2 = dot(d,d);
    let radius = limits.x;
    if r2 >= radius * radius || radius <= 0.0 || limits.y <= 0.0 || tint.a <= 0.0 {
        return vec3f(0.0);
    }
    let edge = 1.0 - r2 / (radius * radius);
    var intensity = tint.a * limits.y * edge * edge;
    if limits.z > -1.0 && r2 > 0.0 {
        let cosine = dot(-d * inverseSqrt(r2), cone.xy);
        if cosine < limits.z { return vec3f(0.0); }
        if cone.z > limits.z {
            intensity *= smoothstep(limits.z, cone.z, cosine);
        }
    }
    if visibility > 0.0 {
        var mask_uv = uv;
        if region.z > 0.0 { mask_uv = (s.xy - region.xy) / region.z; }
        let inside = all(mask_uv >= vec2f(0.0)) && all(mask_uv < vec2f(1.0));
        let alpha = select(0.0, sample_texture(slot,mask_uv).a, inside);
        intensity *= mix(1.0, alpha, visibility);
    }
    let l = normalize(vec3f(d, max(light.z, 0.001)));
    let nl = dot(s.normal,l);
    if nl <= 0.0 || intensity <= 0.0 { return vec3f(0.0); }
    let h = normalize(l + vec3f(0.0, 0.0, 1.0));
    let nv = max(0.0001, s.normal.z);
    let nh = clamp(dot(s.normal,h), 0.0, 1.0);
    let f = s.f0 + (vec3f(1.0) - s.f0) * pow(1.0 - min(1.0,h.z),5.0);
    let den = 1.0 + (s.alpha2 - 1.0) * nh * nh;
    let dggx = s.alpha2 / max(den * den, 1e-8);
    let v = 0.5 / max(0.0001,
        nl * sqrt(nv * nv * (1.0 - s.alpha2) + s.alpha2)
        + nv * sqrt(nl * nl * (1.0 - s.alpha2) + s.alpha2));
    // Light intensity is calibrated to a white Lambertian receiver.
    let reflected = s.diffuse * (vec3f(1.0) - f) + f * (dggx * v);
    return reflected * linear_rgb(tint.rgb) * (nl * intensity);
}

fn shade(uv: vec2f, frame: vec4f) -> vec4f {
    let albedo = sample_source(uv);
    if albedo.a == 0.0 { return vec4f(0.0); }
    let cfg = effect_uniforms();
    let base = linear_rgb(albedo.rgb);
    var normal = vec3f(0.0,0.0,1.0);
    if cfg.use_normal {
        let n = sample_texture(1u,uv);
        let detail = n.rgb * 2.0 - vec3f(1.0);
        let axis = vec2f(1.0,select(1.0,-1.0,cfg.green_up));
        let mapped = vec3f(detail.xy * cfg.surface.z * axis, max(detail.z,0.001));
        normal = normalize(mix(normal, mapped, n.a));
    }
    var params = vec3f(1.0,cfg.surface.x,cfg.surface.y);
    if cfg.use_orm {
        let orm = sample_texture(2u,uv);
        params = mix(params,orm.rgb,orm.a);
    }
    let rough = clamp(params.y,0.1,1.0);
    let metal = saturate(params.z);
    let surface = Surface(cfg.origin + uv * frame.xy / frame.z, normal,
        base * (1.0 - metal), mix(vec3f(0.04),base,metal), rough*rough*rough*rough);
    var result = base * linear_rgb(cfg.ambient.rgb) * (cfg.ambient.a * params.x);
    if cfg.use_emission {
        let glow = sample_texture(3u,uv);
        result += linear_rgb(glow.rgb) * (glow.a * cfg.emission_gain);
    }
    if cfg.lamp_count > 0 {
        result += evaluate(surface, cfg.pose0, cfg.limits0, cfg.cone0, cfg.tint0, cfg.mask0, cfg.region0, 4u, uv);
    }
    if cfg.lamp_count > 1 {
        result += evaluate(surface, cfg.pose1, cfg.limits1, cfg.cone1, cfg.tint1, cfg.mask1, cfg.region1, 5u, uv);
    }
    if cfg.lamp_count > 2 {
        result += evaluate(surface, cfg.pose2, cfg.limits2, cfg.cone2, cfg.tint2, cfg.mask2, cfg.region2, 6u, uv);
    }
    if cfg.lamp_count > 3 {
        result += evaluate(surface, cfg.pose3, cfg.limits3, cfg.cone3, cfg.tint3, cfg.mask3, cfg.region3, 7u, uv);
    }
    if cfg.lamp_count > 4 {
        result += evaluate(surface, cfg.pose4, cfg.limits4, cfg.cone4, cfg.tint4, cfg.mask4, cfg.region4, 8u, uv);
    }
    if cfg.lamp_count > 5 {
        result += evaluate(surface, cfg.pose5, cfg.limits5, cfg.cone5, cfg.tint5, cfg.mask5, cfg.region5, 9u, uv);
    }
    if cfg.lamp_count > 6 {
        result += evaluate(surface, cfg.pose6, cfg.limits6, cfg.cone6, cfg.tint6, cfg.mask6, cfg.region6, 10u, uv);
    }
    if cfg.lamp_count > 7 {
        result += evaluate(surface, cfg.pose7, cfg.limits7, cfg.cone7, cfg.tint7, cfg.mask7, cfg.region7, 11u, uv);
    }
    return vec4f(display_rgb(result * cfg.exposure),albedo.a);
}
