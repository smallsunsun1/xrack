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
// Evaluate each edge in a canonical order. Reversing the shared edge
// must reverse exactly the same computed sign even on FMA hardware.
fn edge_side(a:vec2f,b:vec2f)->f32 {
    let flip=a.x>b.x || (a.x==b.x && a.y>b.y);
    let x=select(a,b,flip);
    let y=select(b,a,flip);
    let w=x.x*y.y-x.y*y.x;
    return select(w,-w,flip);
}
fn in_triangle(a:vec3f,b:vec3f,c:vec3f)->bool {
    let dir=ray.dir.xyz;
    let d=abs(dir);
    var k=select(0u,1u,d.y>d.x);
    if d.z>d[k]{k=2u;}
    let x=(k+1u)%3u;
    let y=(k+2u)%3u;
    let shear=vec2f(dir[x],dir[y])/dir[k];
    let p=vec2f(a[x],a[y])-a[k]*shear;
    let q=vec2f(b[x],b[y])-b[k]*shear;
    let r=vec2f(c[x],c[y])-c[k]*shear;
    let edges=vec3f(edge_side(p,q),edge_side(q,r),edge_side(r,p));
    return all(edges>=vec3f(0.)) || all(edges<=vec3f(0.));
}
fn intersect(id:u32,level:u32,tri:u32,vi:u32)->Hit{
    let a=point(id,vi);
    let b=point(id,vi+1u);
    let c=point(id,vi+2u);
    let ab=b-a;
    let ac=c-a;
    let n=cross(ab,ac);
    let p=cross(ray.dir.xyz,ac);
    let det=dot(ab,p);
    if (frame.work.w&4u)!=0u && det<0. {return Hit();}
    if abs(det)<=1e-7*length(n){return Hit();}
    let s=ray.start.xyz-a;
    if !in_triangle(-s,b-ray.start.xyz,c-ray.start.xyz){return Hit();}
    let q=cross(s,ab);
    let t=dot(ac,q)/det;
    if t<ray.start.w||t>ray.dir.w{return Hit();}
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
    if visible!=0u&&(ignore[id/32u]&(1u<<(id%32u)))==0u&&length(to_ray)<=a.root.w*(a.tint.w+frame.actor_offset.w)+1.e-5{
        for(var k=lane;k<ranges[visible-1u].count/3u;k+=64u){
            hit=nearest(hit,intersect(id,visible-1u,k,ranges[visible-1u].first+3u*k));
        }
    }
    reduce_hits(lane,hit);
    if lane==0u{hits[1u+id]=candidates[0];}
}
// Read exactly the node descriptors that the color pass compacted.
// The returned triangle ID is stable across physical page relocations.
@group(0) @binding(9) var<storage,read> pieces:array<vec4u>;
@compute @workgroup_size(64)
fn pick_clusters(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32){
    let id=group.x;
    var hit=Hit();
    if (flags[id]&0x7fffffffu)!=0u && (ignore[id/32u]&(1u<<(id%32u)))==0u{
        for(var i=0u;i<frame.work.x;i++){
            let node=pieces[id*frame.work.x+i];
            if lane<node.z/3u{
                hit=nearest(hit,intersect(id,0u,i*32u+lane,node.y+3u*lane));
            }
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
