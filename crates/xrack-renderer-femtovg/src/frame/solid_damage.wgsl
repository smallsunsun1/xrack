struct SolidRect {
    bounds: vec4u,
    rgba: u32,
}

@group(0) @binding(0) var output: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(1) var<storage, read> rects: array<SolidRect>;

@compute @workgroup_size(8, 8)
fn fill_damage(@builtin(global_invocation_id) id: vec3u) {
    let rect = rects[id.z];
    if (any(id.xy >= rect.bounds.zw)) {
        return;
    }
    textureStore(output, rect.bounds.xy + id.xy, unpack4x8unorm(rect.rgba));
}
