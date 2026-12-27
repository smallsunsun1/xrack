@group(0) @binding(4) var<uniform> light_rows:array<vec4f,4>;
@group(0) @binding(5) var<storage,read> light_visible:array<u32>;
@group(0) @binding(6) var<storage,read> shadow_ranges:array<GeometryRange>;
@group(0) @binding(7) var<storage,read_write> light_slots:array<u32>;
@group(0) @binding(8) var<storage,read_write> shadow_args:array<atomic<u32>>;

fn shadow_outside(plane:vec4f,p:vec4f,r:f32)->bool{
    return dot(plane,p)< -r*length(plane.xyz);
}
// Preserve independent light-frustum selection. A camera-invisible actor
// can still cast into this view. Return a sentinel for inactive lanes.
// Compute binds the persistent source candidates at binding 5. The
// vertex stage binds the compacted light-visible indices there instead.
fn source_caster(slot:u32)->u32{
    let size=light_visible[0];
    if size==0u {return slot;}
    if slot>=size {return frame.counts.x;}
    return light_visible[slot+1u];
}
fn caster_level(id:u32)->u32{
    if id>=frame.counts.x{return 32u;}
    let actor=actors[id];
    if actor.material.w<=0. {return 32u;}
    let p=vec4f((actor.root.xyz + frame.actor_offset.xyz),1.);
    let r=actor.root.w*(actor.tint.w+frame.actor_offset.w);
    let w=light_rows[3];
    if shadow_outside(w+light_rows[0],p,r)||shadow_outside(w-light_rows[0],p,r)
        ||shadow_outside(w+light_rows[1],p,r)||shadow_outside(w-light_rows[1],p,r)
        ||shadow_outside(light_rows[2],p,r)||shadow_outside(w-light_rows[2],p,r){return 32u;}
    let first=u32(actor.material.w)-1u;
    return min(first+u32(frame.collision.z),shadow_ranges[first].end-1u);
}

// Catalog limits geometry to 32 ranges. Reserve a contiguous run per
// nonempty range in this workgroup. Depth does not depend on actor order.
var<workgroup> counts:array<atomic<u32>,32>;
var<workgroup> starts:array<u32,32>;
@compute @workgroup_size(64)
fn cull_casters(@builtin(global_invocation_id) gid:vec3u,@builtin(local_invocation_index) lane:u32){
    let id=source_caster(gid.x);
    let level=caster_level(id);
    var slot=0u;
    if level<32u {slot=atomicAdd(&counts[level],1u);}
    workgroupBarrier();
    if lane<frame.scene.y {
        let size=atomicLoad(&counts[lane]);
        if size>0u {
            let dest=atomicAdd(&shadow_args[lane*8u+1u],size);
            starts[lane]=dest;
            if dest==0u {
                atomicStore(&shadow_args[lane*8u],shadow_ranges[lane].count);
                atomicStore(&shadow_args[lane*8u+2u],shadow_ranges[lane].first);
            }
        }
    }
    workgroupBarrier();
    if level<32u {light_slots[level*frame.scene.x+starts[level]+slot]=id;}
}
@vertex fn shadow_vertex(@builtin(vertex_index) vi:u32, @builtin(instance_index) ii:u32)->@builtin(position) vec4f{
    let v=mesh[vi];
    let id=light_visible[u32(v.uv.z)*frame.scene.x+ii];
    let p=vec4f(world_point(actors[id],v,skin_matrix(id,v)),1.);
    return vec4f(dot(light_rows[0],p),dot(light_rows[1],p),dot(light_rows[2],p),dot(light_rows[3],p));
}

// Fine directional shadow pages traverse the resident geometry in light
// space. A hidden camera actor may still project onto a visible receiver.
// Metadata and offsets are the same buffers used by select_clusters.
struct CasterNode { sphere:vec4f, links:vec4u, metric:vec4f }
@group(0) @binding(9) var<storage,read> light_nodes:array<CasterNode>;
@group(0) @binding(10) var<storage,read> light_pages:array<u32>;
const NO_PAGE=0xffffffffu;
fn light_ready(page:u32)->bool{
    let peer=u32(light_nodes[page].metric.w);
    return light_pages[page]!=NO_PAGE && (peer==0u || light_pages[peer-1u]!=NO_PAGE);
}
@compute @workgroup_size(64)
fn cull_light_cut(@builtin(workgroup_id) g:vec3u,@builtin(local_invocation_index) lane:u32){
    let id=source_caster(g.x);
    if caster_level(id)>=32u{return;}
    let a=actors[id];
    for(var i=lane;i<frame.work.x;i+=64u){
        let n=light_nodes[i];
        if n.links.y!=NO_PAGE && light_ready(u32(n.metric.z)) {continue;}
        var parent=n.links.x;
        var valid=true;
        while parent!=NO_PAGE {
            if !light_ready(parent) {valid=false;break;}
            parent=light_nodes[parent].links.x;
        }
        if !valid {continue;}
        let p=vec4f(a.root.xyz+frame.actor_offset.xyz+rotate_by(a.orientation,n.sphere.xyz*a.root.w),1.);
        let r=(n.sphere.w+frame.actor_offset.w)*a.root.w;
        let w=light_rows[3];
        if (frame.work.w&16u)!=0u && (shadow_outside(w+light_rows[0],p,r)||shadow_outside(w-light_rows[0],p,r)
            ||shadow_outside(w+light_rows[1],p,r)||shadow_outside(w-light_rows[1],p,r)
            ||shadow_outside(light_rows[2],p,r)||shadow_outside(w-light_rows[2],p,r)){continue;}
        var start=n.links.z;
        if n.links.x!=NO_PAGE {start+=light_pages[n.links.x];}
        let slot=3u*atomicAdd(&shadow_args[1],1u);
        atomicMax(&shadow_args[0],n.links.w);
        light_slots[slot]=id;
        light_slots[slot+1u]=start;
        light_slots[slot+2u]=n.links.w;
    }
}
@vertex fn shadow_piece(@builtin(vertex_index) vi:u32,@builtin(instance_index) ii:u32)->@builtin(position) vec4f {
    let id=light_visible[3u*ii];
    let v=mesh[light_visible[3u*ii+1u]+min(vi,light_visible[3u*ii+2u]-1u)];
    let p=vec4f(world_point(actors[id],v,skin_matrix(id,v)),1.);
    return vec4f(dot(light_rows[0],p),dot(light_rows[1],p),dot(light_rows[2],p),dot(light_rows[3],p));
}
