fn address(side:u32,uv:vec2f)->u32{
    let xy=min(vec2u(uv*f32(side)),vec2u(side-1u));
    return (side*side-1u)/3u+xy.y*side+xy.x;
}
struct Tap { rgb:vec3f, page:u32 }
fn texel(at:vec2i,side:u32,source_atlas:texture_2d_array<f32>)->Tap{
    let width=frame.atlas.x*side;
    let uv=(vec2f(clamp(at,vec2i(0),vec2i(i32(width)-1)))+0.5)/f32(width);
    var s=side;
    var page=address(s,uv);
    let wanted=page;
    while s>1u && (table[page]==0u || table[page]==0xffffffffu){
        s>>=1u;
        page=address(s,uv);
    }
    let xy=vec2i(fract(uv*f32(s))*f32(frame.atlas.x));
    return Tap(textureLoad(source_atlas,xy,i32(table[page]),0).rgb,wanted);
}
fn diffuse(local_uv:vec2f,screen:vec2u,rect:vec4f)->vec3f{
    let uv=rect.xy+local_uv*(rect.zw-rect.xy);
    return atlas_sample(uv,screen,rect,max(length(dpdx(uv)),length(dpdy(uv))),atlas);
}
fn atlas_sample(uv:vec2f,screen:vec2u,rect:vec4f,footprint:f32,source_atlas:texture_2d_array<f32>)->vec3f{
    let resolution=f32(frame.atlas.y*frame.atlas.x);
    let pixel=footprint*resolution;
    let mip=u32(clamp(floor(log2(max(pixel,1.))),0.,log2(f32(frame.atlas.y))));
    let side=frame.atlas.y>>mip;
    let width=f32(side*frame.atlas.x);
    let middle=(rect.xy+rect.zw)*0.5;
    let inset=0.5/width;
    let p=clamp(uv,min(middle,rect.xy+inset),max(middle,rect.zw-inset))*width-0.5;
    let a=vec2i(floor(p));
    let f=fract(p);
    let tl=texel(a,side,source_atlas);
    let tr=texel(a+vec2i(1,0),side,source_atlas);
    let bl=texel(a+vec2i(0,1),side,source_atlas);
    let br=texel(a+vec2i(1,1),side,source_atlas);
    // Charge the requested mip even if only its parent is resident. Keep
    // all four votes at tile seams, including clamped edge samples.
    if side>1u {
        let stripes=frame.work.y;
        let lane=(screen.x+37u*screen.y)&(stripes-1u);
        if tl.page==br.page {
            atomicAdd(&demand[tl.page*stripes+lane],4u);
        }else{
            atomicAdd(&demand[tl.page*stripes+lane],1u);
            atomicAdd(&demand[tr.page*stripes+lane],1u);
            atomicAdd(&demand[bl.page*stripes+lane],1u);
            atomicAdd(&demand[br.page*stripes+lane],1u);
        }
    }
    return mix(mix(tl.rgb,tr.rgb,f.x),mix(bl.rgb,br.rgb,f.x),f.y);
}
