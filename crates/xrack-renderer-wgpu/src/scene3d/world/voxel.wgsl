@group(0) @binding(4) var<storage,read> ranges:array<GeometryRange>;
@group(0) @binding(5) var<storage,read> flags:array<u32>;
fn posed_point(actor:Actor,id:u32,vertex:u32)->vec3f{
    let v=mesh[vertex];
    // Keep indirect occupancy stable under small, high-frequency leaf motion.
    return rest_point(actor,v,skin_matrix(id,v));
}
// Skip skinning a distant actor before reading its triangle data.
// Large boxes use the clipped triangle path instead of scanning many tiles.
fn needed(a:Actor)->bool{
    for(var i=0u;i<frame.cache.x;i++){
        if (frame.cache.w&(1u<<i))==0u{continue;}
        if !partial(i){return true;}
        let p=grid_point((a.root.xyz + frame.actor_offset.xyz),i);
        let r=a.root.w*a.tint.w/frame.grids[i].w+0.501;
        if any(p+r<vec3f(0.))||any(p-r>vec3f(frame.dims.xyz-1u)){continue;}
        let low=vec3u(max(p-r,vec3f(0.)))>>brick_shift();
        let high=vec3u(min(p+r,vec3f(frame.dims.xyz-1u)))>>brick_shift();
        if any(high-low>vec3u(2u)){return true;}
        for(var z=low.z;z<=high.z;z++){
            for(var y=low.y;y<=high.y;y++){
                for(var x=low.x;x<=high.x;x++){
                    if dirty_tile(vec3u(x,y,z),i){return true;}
                }
            }
        }
    }
    return false;
}
@group(0) @binding(10) var<storage,read_write> selected_rows:array<u32>;
@group(0) @binding(11) var<storage,read_write> dispatch:array<atomic<u32>>;
@compute @workgroup_size(64)
fn select_occupants(@builtin(global_invocation_id) gid:vec3u){
    let id=gid.x;
    if id>=frame.counts.x||(flags[id]&0x80000000u)==0u{return;}
    if needed(actors[id]) {
        let dest=atomicAdd(&dispatch[1],1u);
        selected_rows[dest]=id;
    }
}

@compute @workgroup_size(64)
fn voxelize(@builtin(global_invocation_id) gid:vec3u){
    // Binding 5 is the compact list only for partial updates.
    var id=gid.y;
    if (frame.cache.w&0xf00u)!=0u {id=flags[gid.y];}
    else if (flags[id]&0x80000000u)==0u{return;}
    cover_actor(id,gid.x);
}

// The direct path for dense, low-triangle proxy batches spreads eight
// actors across the same workgroup. Partial repairs keep the original
// indirect dispatch and compact row list.
@compute @workgroup_size(8,8)
fn voxelize_rows(@builtin(global_invocation_id) gid:vec3u){
    if gid.y>=frame.counts.x || (flags[gid.y]&0x80000000u)==0u{return;}
    cover_actor(gid.y,gid.x);
}
fn cover_actor(id:u32,triangle:u32){
    let actor=actors[id];
    // Camera-independent geometry prevents lighting changes at view LOD boundaries.
    let root=u32(actor.material.w)-1u;
    let range=ranges[min(root+(frame.work.w>>8u),ranges[root].end-1u)];
    if triangle>=range.count/3u{return;}
    let base=range.first+triangle*3u;
    let p=posed_point(actor,id,base);
    let q=posed_point(actor,id,base+1u);
    let r=posed_point(actor,id,base+2u);
    cover_triangle(p,q,r,id+1u);
}
