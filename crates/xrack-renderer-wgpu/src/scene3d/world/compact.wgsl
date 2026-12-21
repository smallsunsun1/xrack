// One stable prefix scan per mesh/LOD. Slot zero holds aggregate
// telemetry only. Draws share the compacted index buffer without requiring
// the optional INDIRECT_FIRST_INSTANCE feature.
struct Totals {
    voxels:atomic<u32>, visible:atomic<u32>, coarse:atomic<u32>, particles:atomic<u32>,
    draws:array<vec4u>,
}
@group(0) @binding(1) var<storage,read> flags:array<u32>;
@group(0) @binding(2) var<storage,read> ranges:array<GeometryRange>;
@group(0) @binding(3) var<storage,read_write> visible:array<u32>;
@group(0) @binding(4) var<storage,read_write> summary:Totals;
var<workgroup> offsets:array<u32,LANES>;
@compute @workgroup_size(LANES)
fn compact(@builtin(workgroup_id) gid:vec3u,@builtin(local_invocation_index) lane:u32){
    let level=gid.x;
    let chunk=(frame.counts.x+LANES-1u)/LANES;
    let first=lane*chunk;
    let end=min(first+chunk,frame.counts.x);
    var size=0u;
    for(var i=first;i<end;i++){
        if (flags[i]&0x7fffffffu)==level+1u {size++;}
    }
    // Inclusive scan in shared memory, followed by a per-lane exclusive
    // offset. Every lane participates even when its chunk is empty.
    var prefix=size;
    offsets[lane]=prefix;
    workgroupBarrier();
    for(var stride=1u;stride<LANES;stride*=2u){
        if lane>=stride {prefix+=offsets[lane-stride];}
        workgroupBarrier();
        offsets[lane]=prefix;
        workgroupBarrier();
    }
    if lane==LANES-1u{
        let total=prefix;
        visible[frame.scene.x*frame.scene.y+level]=total;
        let range=ranges[level];
        let args=vec4u(range.count,total,range.first,0u);
        summary.draws[level]=args;
        // The optional indexed command has a fifth word for first_instance.
        // Keep the original commands for the meshlet depth producer.
        let indexed=frame.scene.y+level*2u;
        summary.draws[indexed]=args;
        summary.draws[indexed+1u]=vec4u(0u);
        atomicAdd(&summary.visible,total);
        if range.threshold<3.4e38{atomicAdd(&summary.coarse,total);}
    }
    var dest=level*frame.scene.x+prefix-size;
    for(var i=first;i<end;i++){
        if (flags[i]&0x7fffffffu)==level+1u {visible[dest]=i;dest++;}
    }
}
