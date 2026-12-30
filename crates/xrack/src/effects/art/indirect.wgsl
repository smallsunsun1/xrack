// Directional links transport diffuse energy in the artwork plane. They
// include layer membership and partial transmission through moving edges.
struct Settings {
    dims:vec4u, origin_step:vec4f, optical:vec4f,
}
struct Barrier { ends:vec4f, mask:u32, opacity:f32 }
struct Neighbors { attenuation:array<f32,8>, diffuse:vec4f }
@group(0) @binding(0) var<uniform> cfg:Settings;
@group(0) @binding(1) var source:texture_2d<f32>;
@group(0) @binding(2) var albedo:texture_2d<f32>;
@group(0) @binding(3) var channels:texture_2d<u32>;
@group(0) @binding(4) var<storage,read> edges:array<Barrier>;
@group(0) @binding(5) var<storage,read_write> stencil:array<Neighbors>;
@group(0) @binding(6) var<storage,read> incoming:array<vec4f>;
@group(0) @binding(7) var<storage,read_write> next:array<vec4f>;
@group(0) @binding(8) var<storage,read_write> irradiance:array<vec4f>;

const OFFSETS=array<vec2i,8>(
    vec2i(-1,0),vec2i(1,0),vec2i(0,-1),vec2i(0,1),
    vec2i(-1,-1),vec2i(1,-1),vec2i(-1,1),vec2i(1,1)
);
fn wedge(a:vec2f,b:vec2f)->f32{return a.x*b.y-a.y*b.x;}
fn cell(id:u32)->vec2i{return vec2i(vec2u(id%cfg.dims.x,id/cfg.dims.x));}
fn index(p:vec2i)->u32{return u32(p.x)+u32(p.y)*cfg.dims.x;}
fn mask(p:vec2i)->u32{
    let m=textureLoad(channels,p,0).x;
    return select(m,0xffffffffu,m==0u);
}
@compute @workgroup_size(64)
fn gather(@builtin(global_invocation_id) gid:vec3u){
    let i=gid.x;
    if i>=cfg.dims.z{return;}
    let pixel=cell(i);
    let position=cfg.origin_step.xy+(vec2f(pixel)+.5)*cfg.origin_step.zw;
    let membership=mask(pixel);
    var neighbors=Neighbors();
    neighbors.diffuse=clamp(textureLoad(albedo,pixel,0),vec4f(0.),vec4f(1.));
    for(var k=0u;k<8u;k++){
        let other=pixel+OFFSETS[k];
        if all(other>=vec2i(0))&&all(other<vec2i(cfg.dims.xy))&&(mask(other)&membership)!=0u{
            neighbors.attenuation[k]=select(0.1,0.15,k<4u);
        }
    }
    var blocked=0.;
    let reach=cfg.optical.y;
    for(var j=0u;j<cfg.dims.w;j++){
        let edge=edges[j];
        if (edge.mask&membership)==0u{continue;}
        let a=edge.ends.xy-position;
        let b=edge.ends.zw-position;
        let ab=b-a;
        let nearest=a+ab*clamp(-dot(a,ab)/max(dot(ab,ab),1e-12),0.,1.);
        let r=length(nearest);
        if r<reach{
            let angle=atan2(abs(wedge(a,b)),dot(a,b)+1e-12);
            blocked+=edge.opacity*angle*0.31830989*(1.-r/reach);
        }
        if r>length(cfg.origin_step.zw){continue;}
        for(var k=0u;k<8u;k++){
            let d=vec2f(OFFSETS[k])*cfg.origin_step.zw;
            let det=wedge(d,ab);
            if abs(det)<1e-8{continue;}
            let t=wedge(a,ab)/det;
            let u=wedge(a,d)/det;
            if t>0.0001&&t<0.9999&&u>=0.&&u<1.{neighbors.attenuation[k]*=1.-edge.opacity;}
        }
    }
    stencil[i]=neighbors;
    let base=textureLoad(source,pixel,0);
    next[i]=vec4f(clamp(base.xyz,vec3f(0.),vec3f(65504.)),0.);
    irradiance[i]=vec4f(0.,0.,0.,1.-cfg.optical.z*saturate(blocked));
}
@compute @workgroup_size(64)
fn bounce(@builtin(global_invocation_id) gid:vec3u){
    let i=gid.x;
    if i>=cfg.dims.z{return;}
    let stencil_here=stencil[i];
    let p=cell(i);
    var energy=vec3f(0.);
    for(var k=0u;k<8u;k++){
        let w=stencil_here.attenuation[k];
        if w>0.{energy+=incoming[index(p+OFFSETS[k])].rgb*w;}
    }
    energy*=cfg.optical.x;
    let previous=irradiance[i];
    irradiance[i]=vec4f(previous.rgb+energy,previous.a);
    next[i]=vec4f(energy*stencil_here.diffuse.xyz,0.);
}
