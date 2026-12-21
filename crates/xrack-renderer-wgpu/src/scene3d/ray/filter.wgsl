struct Params {inv:mat4x4f,previous:mat4x4f,clip:mat4x4f,viewport:vec4f,sun:vec4f,control:vec4f,options:vec4f}
@group(0) @binding(0) var<uniform> u:Params;
@group(0) @binding(1) var signal:texture_2d<f32>;
@group(0) @binding(2) var depth:DEPTH_TYPE;
@group(0) @binding(3) var guide:texture_2d<f32>;
@vertex fn vertex(@builtin(vertex_index) i:u32)->@builtin(position) vec4f{
    return vec4f(f32((i<<1u)&2u)*2.-1.,f32(i&2u)*2.-1.,0.,1.);
}
@fragment fn filter_delta(@builtin(position) pos:vec4f)->@location(0) vec4f{
    let pixel=vec2i(pos.xy);
    let z=textureLoad(depth,pixel,0);
    if z==1.-u.options.y {return vec4f(0.);}
    let k=pos.xy/u.viewport.z-0.5;
    let start=vec2i(floor(k));let f=fract(k);
    let center=textureLoad(guide,vec2i(pos.xy/u.viewport.z),0);
    var sum=vec3f(0.);var weights=0.;
    for(var j=0;j<4;j++){
        let offset=vec2i(j&1,j>>1);
        let h=textureLoad(signal,start+offset,0);
        let w=select(1.-f,f,offset==vec2i(1));
        let neighbor=textureLoad(guide,start+offset,0);
        let agreement=max(0.,dot(neighbor.xyz,center.xyz));
        let edge=agreement*agreement/(1.+8.*abs(neighbor.w-center.w));
        let weight=select(0.,edge*w.x*w.y*(1.-smoothstep(0.0005,0.002,abs(z+0.01-h.w))),h.w>0.);
        sum+=h.xyz*weight; weights+=weight;
    }
    return vec4f(sum/max(weights,0.15),0.);
}
