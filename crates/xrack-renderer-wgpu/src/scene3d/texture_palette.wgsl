// Only appended when the adapter supports non-uniform sampled texture
// indexing. Samplers and textures use the same slot. UV0 travels in the unused
// vertex-color varying on this opaque, white-vertex pipeline.
@group(3) @binding(0) var base_images: binding_array<texture_2d<f32>, SLOT_COUNT>;
@group(3) @binding(1) var base_filters: binding_array<sampler, SLOT_COUNT>;

@vertex
fn vertex_textured_palette(vertex:CompactVertex, @location(2) slot:u32,
                           @location(9) uv:vec2f) -> CompactVertexOut {
    var surface=palette[slot];
    surface.base=vec4f(1.);
    var out=transform(vertex,surface);
    out.section_rank=slot;
    out.color=vec4f(uv,0.,1.);
    return out;
}

@fragment
fn fragment_textured_palette(vertex:CompactVertexOut,
                             @builtin(front_facing) front:bool) -> @location(0) vec4f {
    let slot=vertex.section_rank;
    let texel=textureSample(base_images[slot], base_filters[slot], vertex.color.xy);
    let surface=palette[slot];
    var sample=vertex;
    sample.tint=vec4f((surface.base.rgb*texel.rgb)*vertex.tint.rgb,vertex.tint.a);
    return shade(sample,front,1.,surface);
}
