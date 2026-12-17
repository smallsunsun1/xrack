fn scene_effect(uv: vec2f) -> vec4f {
    let c = scene_color(uv);
    let p = scene_effect_parameters();
    return vec4f(c.rgb * p.x, c.a);
}
