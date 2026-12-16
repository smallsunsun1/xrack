// The single-page case cannot miss a tile. Omitting feedback storage writes
// allows the hardware to reject hidden fragments before expensive lighting.
fn atlas_sample(uv:vec2f,screen:vec2u,rect:vec4f,footprint:f32,source_atlas:texture_2d_array<f32>)->vec3f{
    if frame.atlas.x==1u{return textureLoad(source_atlas,vec2i(0),0,0).rgb;}
    let width=f32(frame.atlas.x);
    let middle=(rect.xy+rect.zw)*0.5;
    let inset=0.5/width;
    let p=clamp(uv,min(middle,rect.xy+inset),max(middle,rect.zw-inset))*width-0.5;
    let top=vec2i(i32(frame.atlas.x)-1);
    let a=clamp(vec2i(floor(p)),vec2i(0),top);
    let b=min(a+vec2i(1),top);
    let f=fract(p);
    return mix(mix(textureLoad(source_atlas,a,0,0).rgb,textureLoad(source_atlas,vec2i(b.x,a.y),0,0).rgb,f.x),
               mix(textureLoad(source_atlas,vec2i(a.x,b.y),0,0).rgb,textureLoad(source_atlas,b,0,0).rgb,f.x),f.y);
}
fn diffuse(local_uv:vec2f,screen:vec2u,rect:vec4f)->vec3f{
    return atlas_sample(rect.xy+local_uv*(rect.zw-rect.xy),screen,rect,0.,atlas);
}
