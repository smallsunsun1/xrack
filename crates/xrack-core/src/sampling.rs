pub const TEXTURE_FOOTPRINT: &str = include_str!("texture_footprint.wgsl");

pub const CUBEMAP_SAMPLING: &str = r#"
fn xr_sample_cubemap(image: texture_cube<f32>, filtering: sampler,
                     direction: vec3<f32>, lod: f32) -> vec4<f32> {
    let axis = abs(direction);
    let scale = max(axis.x, max(axis.y, axis.z));
    if !all(axis <= vec3(1e20)) || scale == 0.0 {
        return vec4(0.0);
    }
    let finite_lod = select(0.0, lod, abs(lod) <= 1e20);
    return textureSampleLevel(image, filtering, direction / scale, max(finite_lod, 0.0));
}
"#;
