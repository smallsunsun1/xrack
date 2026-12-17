fn scene_effect(uv: vec2f) -> vec4f {
    let c = scene_color(uv);
    if c.a <= 0.0 {
        return vec4f(0.0);
    }
    return vec4f(c.rgb / (vec3f(1.0) + c.rgb), c.a);
}
