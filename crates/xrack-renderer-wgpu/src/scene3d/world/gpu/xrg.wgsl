// Specialized kernels for xrg.finish and xrg.albedo. One material buffer
// is reused by every active grid. All cells are initialized before propagation.
@group(0) @binding(8) var<storage,read_write> materials:array<vec4f>;

@compute @workgroup_size(4,4,4)
fn inject_cached(@builtin(global_invocation_id) gid:vec3u){
    let p=probe_cell(gid);
    if any(p>=frame.dims.xyz){return;}
    inject_cell(p);
    materials[index3(p)]=vec4f(material_albedo(p),0.);
}

@compute @workgroup_size(4,4,4)
fn propagate_cached(@builtin(global_invocation_id) gid:vec3u){
    let p=probe_cell(gid);
    if any(p>=frame.dims.xyz){return;}
    let i=index3(p);
    destination[i]=bounce_cell(p,materials[i].rgb);
}

// A storage-buffer round trip used to separate propagation from subtraction.
// Round in workgroup memory before mixing history, otherwise the driver can
// cancel the injected light algebraically, changing the low bits of history.
// All lanes in partial tiles participate in the barrier.
var<workgroup> incoming_tile:array<vec4f,64>;

@compute @workgroup_size(4,4,4)
fn finish_direct(@builtin(global_invocation_id) gid:vec3u,
                 @builtin(local_invocation_index) lane:u32){
    let p=probe_cell(gid);
    if all(p<frame.dims.xyz){
        incoming_tile[lane]=bounce_cell(p,material_albedo(p));
    }
    workgroupBarrier();
    if all(p>=frame.commit_low.xyz)&&all(p<frame.commit_high.xyz){
        store_history(index3(p),incoming_tile[lane]);
    }
}

@compute @workgroup_size(4,4,4)
fn finish_cached(@builtin(global_invocation_id) gid:vec3u,
                 @builtin(local_invocation_index) lane:u32){
    let p=probe_cell(gid);
    if all(p<frame.dims.xyz){
        incoming_tile[lane]=bounce_cell(p,materials[index3(p)].rgb);
    }
    workgroupBarrier();
    if all(p>=frame.commit_low.xyz)&&all(p<frame.commit_high.xyz){
        store_history(index3(p),incoming_tile[lane]);
    }
}
