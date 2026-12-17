// Cast the viewport ray against the same deformed triangles and LOD used
// for color. Camera-invisible and explicitly excluded rows never compete.
struct Ray { start:vec4f, dir:vec4f }
struct Hit { t:f32, actor:u32, level:u32, triangle:u32, normal:vec4f }
@group(0) @binding(4) var<storage,read> flags:array<u32>;
@group(0) @binding(5) var<storage,read> ranges:array<GeometryRange>;
@group(0) @binding(6) var<uniform> ray:Ray;
@group(0) @binding(7) var<storage,read_write> hits:array<Hit>;
@group(0) @binding(8) var<storage,read> ignore:array<u32>;
fn nearest(a:Hit,b:Hit)->Hit{
    if b.actor==0u{return a;}
    if a.actor==0u||b.t<a.t{return b;}
    if a.t==b.t&&(b.level>a.level||(b.level==a.level&&(b.actor>a.actor||
        (b.actor==a.actor&&b.triangle>a.triangle)))){return b;}
    return a;
}
fn point(id:u32,vi:u32)->vec3f{
    let v=mesh[vi];
    return world_point(actors[id],v,skin_matrix(id,v));
}
fn intersect(id:u32,level:u32,tri:u32)->Hit{
    let vi=ranges[level].first+3u*tri;
    let a=point(id,vi);
    let ab=point(id,vi+1u)-a;
    let ac=point(id,vi+2u)-a;
    let n=cross(ab,ac);
    let p=cross(ray.dir.xyz,ac);
    let det=dot(ab,p);
    if (frame.work.w&4u)!=0u && det<0. {return Hit();}
    if abs(det)<=1e-7*length(n){return Hit();}
    let s=ray.start.xyz-a;
    let u=dot(s,p)/det;
    let q=cross(s,ab);
    let v=dot(ray.dir.xyz,q)/det;
    let t=dot(ac,q)/det;
    if u<0.||v<0.||u+v>1.||t<ray.start.w||t>ray.dir.w{return Hit();}
    return Hit(t,id+1u,level,tri,vec4f(normalize(n),0.));
}
var<workgroup> candidates:array<Hit,64>;
fn reduce_hits(lane:u32,h:Hit){
    candidates[lane]=h;
    workgroupBarrier();
    for(var k=32u;k!=0u;k>>=1u){
        if lane<k{candidates[lane]=nearest(candidates[lane],candidates[lane+k]);}
        workgroupBarrier();
    }
}
@compute @workgroup_size(64)
fn pick_actor(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32){
    let id=group.x;
    let visible=flags[id]&0x7fffffffu;
    let a=actors[id];
    let center=(a.root.xyz + frame.actor_offset.xyz)-ray.start.xyz;
    let to_ray=center-clamp(dot(center,ray.dir.xyz),ray.start.w,ray.dir.w)*ray.dir.xyz;
    var hit=Hit();
    if visible!=0u&&(ignore[id/32u]&(1u<<(id%32u)))==0u&&length(to_ray)<=a.root.w*a.tint.w+1.e-5{
        for(var k=lane;k<ranges[visible-1u].count/3u;k+=64u){
            hit=nearest(hit,intersect(id,visible-1u,k));
        }
    }
    reduce_hits(lane,hit);
    if lane==0u{hits[1u+id]=candidates[0];}
}
@compute @workgroup_size(64)
fn pick_nearest(@builtin(local_invocation_index) lane:u32){
    var hit=Hit();
    for(var i=lane;i<frame.counts.x;i+=64u){hit=nearest(hit,hits[1u+i]);}
    reduce_hits(lane,hit);
    if lane==0u{hits[0]=candidates[0];}
}
