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
fn caster_level(id:u32)->u32{
    if id>=frame.counts.x{return 32u;}
    let actor=actors[id];
    if actor.material.w<=0. {return 32u;}
    let p=vec4f((actor.root.xyz + frame.actor_offset.xyz),1.);
    let r=actor.root.w*actor.tint.w;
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
    let level=caster_level(gid.x);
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
    if level<32u {light_slots[level*frame.scene.x+starts[level]+slot]=gid.x;}
}
@vertex fn shadow_vertex(@builtin(vertex_index) vi:u32, @builtin(instance_index) ii:u32)->@builtin(position) vec4f{
    let v=mesh[vi];
    let id=light_visible[u32(v.uv.z)*frame.scene.x+ii];
    let p=vec4f(world_point(actors[id],v,skin_matrix(id,v)),1.);
    return vec4f(dot(light_rows[0],p),dot(light_rows[1],p),dot(light_rows[2],p),dot(light_rows[3],p));
}
