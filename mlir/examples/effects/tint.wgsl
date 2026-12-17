fn scene_effect(uv: vec2f) -> vec4f {
    let c = scene_color(uv);
    return vec4f(c.rgb * scene_effect_parameters(), c.a);
}
