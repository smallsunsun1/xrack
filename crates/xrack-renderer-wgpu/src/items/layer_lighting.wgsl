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
    sun: vec3<f32>, sun_color: vec4<f32>, sun_intensity: f32, shadow_radius: f32,
    grid_origin: vec2<f32>, grid_pitch: vec2<f32>, grid_size: vec2<f32>, grid_lamps: i32,
    edge_count: i32,
    edge0_a: vec2<f32>, edge0_b: vec2<f32>,
    edge1_a: vec2<f32>, edge1_b: vec2<f32>,
    edge2_a: vec2<f32>, edge2_b: vec2<f32>,
    edge3_a: vec2<f32>, edge3_b: vec2<f32>,
    edge4_a: vec2<f32>, edge4_b: vec2<f32>,
    edge5_a: vec2<f32>, edge5_b: vec2<f32>,
    edge6_a: vec2<f32>, edge6_b: vec2<f32>,
    edge7_a: vec2<f32>, edge7_b: vec2<f32>,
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

// The same normal, roughness and metal response for sun, point and spot.
// The CPU already converted all uniform colors to linear RGB.
fn incident(s: Surface, l: vec3f, tint: vec4f, intensity: f32) -> vec3f {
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
    return reflected * tint.rgb * (nl * intensity);
}

fn mask_at(slot: u32, uv: vec2f) -> f32 {
    if any(uv < vec2f(0.0)) || any(uv >= vec2f(1.0)) { return 0.0; }
    return sample_texture(slot,uv).a;
}

// A fixed, centrally symmetric disc avoids shimmer when the camera moves.
// Off-mask taps contribute zero even with clamp-to-edge samplers.
fn mask_visibility(slot: u32, uv: vec2f, spread: vec2f) -> f32 {
    if any(uv < vec2f(0.0)) || any(uv >= vec2f(1.0)) { return 0.0; }
    let center = sample_texture(slot,uv).a;
    if spread.x <= 0.0 { return center; }
    let a = vec2f(0.125,0.875) * spread;
    let b = vec2f(0.875,-0.125) * spread;
    let c = vec2f(0.375,0.5) * spread;
    let d = vec2f(0.5,-0.375) * spread;
    return (center + mask_at(slot,uv+a) + mask_at(slot,uv-a)
        + mask_at(slot,uv+b) + mask_at(slot,uv-b)
        + mask_at(slot,uv+c) + mask_at(slot,uv-c)
        + mask_at(slot,uv+d) + mask_at(slot,uv-d)) / 9.0;
}

struct ShadowGrid {
    origin: vec2f,
    pitch: vec2f,
    size: vec2f,
    lamps: u32,
    pixel: f32,
    count: u32,
    edges: array<vec4f,8>,
}

// Occupancy, not a screen-space mask. Sampling a cell center also
// handles fractional device scales and independent X/Y cell pitches.
fn grid_open(cell: vec2f, size: vec2f) -> bool {
    return sample_texture(12u,(cell + 0.5) / size).a >= 0.5;
}

fn trace_grid(start: vec2f, finish: vec2f, size: vec2f) -> f32 {
    if any(finish < vec2f(0.0)) || any(finish >= size) { return 0.0; }
    let goal = floor(finish);
    var cell = floor(start);
    let delta = finish - start;
    let step = sign(delta);
    let period = 1.0 / max(abs(delta),vec2f(1e-12));
    var next = select(fract(start),1.0 - fract(start),delta > vec2f(0.0)) * period;
    // Each step crosses at least one boundary. The public grid is
    // limited to 128 by 128, including the first and final cells.
    for (var i = 0u; i < 256u; i++) {
        if all(cell == goal) { return 1.0; }
        next = select(next,vec2f(2.0),cell == goal);
        let both = abs(next.x - next.y) <= 1e-6;
        if both {
            // A diagonal must not leak between two touching blockers.
            if !grid_open(cell + vec2f(step.x,0.0),size)
                || !grid_open(cell + vec2f(0.0,step.y),size) { return 0.0; }
        }
        let cross_axis = vec2<bool>(both || next.x < next.y, both || next.x > next.y);
        cell += select(vec2f(0.0),step,cross_axis);
        next += select(vec2f(0.0),period,cross_axis);
        if !grid_open(cell,size) { return 0.0; }
    }
    return 0.0;
}

fn grid_visibility(grid: ShadowGrid, light: vec2f, point: vec2f, radius: f32) -> f32 {
    let start = (light - grid.origin) / grid.pitch;
    let finish = (point - grid.origin) / grid.pitch;
    if any(start < vec2f(0.0)) || any(start >= grid.size)
        || any(finish < vec2f(0.0)) || any(finish >= grid.size)
        || any(vec2f(texture_size(12u)) < grid.size) { return 0.0; }
    if !grid_open(floor(start),grid.size) { return 0.0; }
    let offsets = array<vec2f,9>(
        vec2f(0.0), vec2f(0.125,0.875), vec2f(-0.125,-0.875),
        vec2f(0.875,-0.125), vec2f(-0.875,0.125),
        vec2f(0.375,0.5), vec2f(-0.375,-0.5), vec2f(0.5,-0.375), vec2f(-0.5,0.375));
    // A rotated pixel footprint keeps hard edges stable under subpixel
    // movement. For a wider penumbra use the same disc as mask_visibility.
    let hard = array<vec2f,4>(
        vec2f(-0.375,-0.125), vec2f(0.125,-0.375), vec2f(0.375,0.125), vec2f(-0.125,0.375));
    var sum = 0.0;
    let taps = select(4u,9u,radius > 0.0);
    for (var i = 0u; i < taps; i++) {
        var offset = offsets[i] * radius;
        if radius <= 0.0 { offset = hard[i] * grid.pixel; }
        sum += trace_grid(start,finish + offset / grid.pitch,grid.size);
    }
    return sum / f32(taps);
}

fn cross2(a:vec2f,b:vec2f)->f32 {
    return a.x*b.y-a.y*b.x;
}

// Test a finite light-to-receiver segment. Both endpoints of an edge are
// included so adjacent sides of a polygon cannot leak at the shared vertex.
fn trace_edges(light:vec2f,point:vec2f,grid:ShadowGrid)->f32 {
    let ray=point-light;
    for(var i=0u;i<grid.count;i++) {
        let edge=grid.edges[i];
        let side=edge.zw-edge.xy;
        let start=edge.xy-light;
        let determinant=cross2(ray,side);
        if abs(determinant)<1e-7 {continue;}
        let orientation=sign(determinant);
        let distance=cross2(start,side)*orientation;
        let along=cross2(start,ray)*orientation;
        let area=abs(determinant);
        if distance>0. && distance<area && along>=0. && along<=area {return 0.;}
    }
    return 1.;
}

fn edge_visibility(light:vec2f,point:vec2f,radius:f32,grid:ShadowGrid)->f32 {
    let offsets=array<vec2f,4>(
        vec2f(-.375,-.125),vec2f(.125,-.375),vec2f(.375,.125),vec2f(-.125,.375));
    let spread=max(grid.pixel,2.*radius);
    var visibility=0.;
    for(var i=0u;i<4u;i++){
        visibility+=trace_edges(light,point+offsets[i]*spread,grid);
    }
    return .25*visibility;
}

// Bounded attenuation equals one at the projected center and joins
// the unlit region smoothly.
fn evaluate(s: Surface, light: vec3f, limits: vec3f, cone: vec3f,
            tint: vec4f, visibility: f32, region: vec3f, slot: u32, uv: vec2f, penumbra: vec3f, grid: ShadowGrid) -> vec3f {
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
    var alpha=1.;
    if (grid.lamps & (1u << (slot - 4u))) != 0u {
        alpha=grid_visibility(grid,light.xy,s.xy,penumbra.z);
    } else if visibility > 0.0 {
        var mask_uv = uv;
        var spread = penumbra.xy;
        if region.z > 0.0 {
            mask_uv = (s.xy - region.xy) / region.z;
            spread = vec2f(penumbra.z / region.z);
        }
        alpha = mask_visibility(slot,mask_uv,spread);
    }
    if grid.count!=0u && visibility!=0. && alpha>0. {
        alpha*=edge_visibility(light.xy,s.xy,penumbra.z,grid);
    }
    intensity*=mix(1.,alpha,abs(visibility));
    let l = normalize(vec3f(d, max(light.z, 0.001)));
    return incident(s,l,tint,intensity);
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
    var result = base * cfg.ambient.rgb * (cfg.ambient.a * params.x);
    if cfg.use_emission {
        let glow = sample_texture(3u,uv);
        result += linear_rgb(glow.rgb) * (glow.a * cfg.emission_gain);
    }
    if cfg.sun_intensity > 0.0 {
        result += incident(surface,cfg.sun,cfg.sun_color,cfg.sun_color.a * cfg.sun_intensity);
    }
    let grid = ShadowGrid(cfg.grid_origin,cfg.grid_pitch,cfg.grid_size,u32(cfg.grid_lamps),1.0 / frame.z,
        u32(clamp(cfg.edge_count,0,8)),array<vec4f,8>(
        vec4f(cfg.edge0_a,cfg.edge0_b),
        vec4f(cfg.edge1_a,cfg.edge1_b),
        vec4f(cfg.edge2_a,cfg.edge2_b),
        vec4f(cfg.edge3_a,cfg.edge3_b),
        vec4f(cfg.edge4_a,cfg.edge4_b),
        vec4f(cfg.edge5_a,cfg.edge5_b),
        vec4f(cfg.edge6_a,cfg.edge6_b),
        vec4f(cfg.edge7_a,cfg.edge7_b)));
    let penumbra = vec3f(cfg.shadow_radius * frame.z / frame.xy, cfg.shadow_radius);
    if cfg.lamp_count > 0 {
        result += evaluate(surface, cfg.pose0, cfg.limits0, cfg.cone0, cfg.tint0, cfg.mask0, cfg.region0, 4u, uv, penumbra, grid);
    }
    if cfg.lamp_count > 1 {
        result += evaluate(surface, cfg.pose1, cfg.limits1, cfg.cone1, cfg.tint1, cfg.mask1, cfg.region1, 5u, uv, penumbra, grid);
    }
    if cfg.lamp_count > 2 {
        result += evaluate(surface, cfg.pose2, cfg.limits2, cfg.cone2, cfg.tint2, cfg.mask2, cfg.region2, 6u, uv, penumbra, grid);
    }
    if cfg.lamp_count > 3 {
        result += evaluate(surface, cfg.pose3, cfg.limits3, cfg.cone3, cfg.tint3, cfg.mask3, cfg.region3, 7u, uv, penumbra, grid);
    }
    if cfg.lamp_count > 4 {
        result += evaluate(surface, cfg.pose4, cfg.limits4, cfg.cone4, cfg.tint4, cfg.mask4, cfg.region4, 8u, uv, penumbra, grid);
    }
    if cfg.lamp_count > 5 {
        result += evaluate(surface, cfg.pose5, cfg.limits5, cfg.cone5, cfg.tint5, cfg.mask5, cfg.region5, 9u, uv, penumbra, grid);
    }
    if cfg.lamp_count > 6 {
        result += evaluate(surface, cfg.pose6, cfg.limits6, cfg.cone6, cfg.tint6, cfg.mask6, cfg.region6, 10u, uv, penumbra, grid);
    }
    if cfg.lamp_count > 7 {
        result += evaluate(surface, cfg.pose7, cfg.limits7, cfg.cone7, cfg.tint7, cfg.mask7, cfg.region7, 11u, uv, penumbra, grid);
    }
    return vec4f(display_rgb(result * cfg.exposure),albedo.a);
}
