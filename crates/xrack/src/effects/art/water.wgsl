// Sample the frozen backdrop at two independent coordinates. Only layers
// painted earlier in this stage participate in the reflection.
@group(0) @binding(9) var backdrop:texture_2d<f32>;
@group(0) @binding(10) var diffuse_backdrop:texture_2d<f32>;
fn water_sample(v:Pixel,src:vec4f,bg:texture_2d<f32>)->vec4f{
    let m=draws[v.index];
    let depth=max(0.,v.xy.y-m.water.x);
    let t=m.water.y;
    let f=6.283185/m.water.w;
    let xy=vec2f(v.xy.x*f+depth*.1,depth*f);
    let warp=vec2f(sin(xy.y+t*1.8)+.35*cos(xy.x-t),
                   .32*sin(xy.x*1.7+t*2.)+.15*cos(xy.y-t))*m.water.z;
    let dim=vec2i(textureDimensions(bg))-vec2i(1);
    let scale=cam.surface.y/max(.001,length(cam.v.xyz)*cam.surface.y);
    let edge=vec2f(0.,2.*depth/max(0.0001,scale));
    let a=textureLoad(bg,clamp(vec2i(v.pos.xy+warp),vec2i(0),dim),0);
    let b=textureLoad(bg,clamp(vec2i(v.pos.xy-edge+warp*1.5),vec2i(0),dim),0);
    let through=m.optical.x;
    let reflect=m.optical.y*exp(-depth/max(m.water.w*2.,.01));
    let out=src.rgb*(1.-through-reflect)+src.a*(a.rgb*through+b.rgb*reflect);
    return vec4f(out,src.a);
}
fn liquid(v:Pixel,s:vec4f)->vec4f{return water_sample(v,s,backdrop);}
fn liquid_albedo(v:Pixel,s:vec4f)->vec4f{return water_sample(v,s,diffuse_backdrop);}
