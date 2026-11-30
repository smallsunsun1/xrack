fn scene_effect(uv: vec2<f32>) -> vec4<f32> {
    let color = scene_color(uv);
    return color.gbra;
}
