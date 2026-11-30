fn scene_sky(direction: vec3<f32>, parameters: vec3<f32>) -> vec3<f32> {
    var coordinates = parameters;
    let lod = max(-coordinates.x, 0.0);
    if lod > 0.0 { coordinates.x = 0.75; }
    let sampled = sky_volume_lod(0u, coordinates, lod);
    return sampled.rgb * sampled.a;
}
