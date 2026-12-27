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
        publish_bin(level,total);
    }
    var dest=level*frame.scene.x+prefix-size;
    for(var i=first;i<end;i++){
        if (flags[i]&0x7fffffffu)==level+1u {visible[dest]=i;dest++;}
    }
}

fn publish_bin(level:u32,total:u32){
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

// Large crowds build one stable bit mask per 32 rows and LOD. Each row
// contributes to exactly one bin. Keep firstInstance zero on every backend.
@group(0) @binding(5) var<storage,read_write> blocks:array<vec2u>;
var<workgroup> bins:array<atomic<u32>,32>;
fn block_count()->u32 {return (frame.counts.x+31u)/32u;}
@compute @workgroup_size(32)
fn mask_bins(@builtin(global_invocation_id) id:vec3u,@builtin(local_invocation_index) lane:u32){
    if id.x<frame.counts.x {
        let bin=flags[id.x]&0x7fffffffu;
        if bin!=0u {atomicOr(&bins[bin-1u],1u<<lane);}
    }
    workgroupBarrier();
    if lane<frame.scene.y {
        blocks[lane*block_count()+id.x/32u]=vec2u(atomicLoad(&bins[lane]),0u);
    }
}
@compute @workgroup_size(LANES)
fn prefix_bins(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32){
    let count=block_count();
    let width=(count+LANES-1u)/LANES;
    let base=group.x*count;
    let begin=base+lane*width;
    let end=min(begin+width,base+count);
    var n=0u;
    for(var i=begin;i<end;i++){
        blocks[i].y=n;
        n+=countOneBits(blocks[i].x);
    }
    offsets[lane]=n;
    workgroupBarrier();
    var prefix=n;
    for(var stride=1u;stride<LANES;stride*=2u){
        if lane>=stride {prefix+=offsets[lane-stride];}
        workgroupBarrier();
        offsets[lane]=prefix;
        workgroupBarrier();
    }
    if lane==LANES-1u {publish_bin(group.x,prefix);}
    for(var i=begin;i<end;i++){blocks[i].y+=prefix-n;}
}
@compute @workgroup_size(64)
fn scatter_bins(@builtin(global_invocation_id) id:vec3u){
    if id.x>=frame.counts.x {return;}
    let bin=flags[id.x]&0x7fffffffu;
    if bin==0u {return;}
    let block=blocks[(bin-1u)*block_count()+id.x/32u];
    let prior=block.x&((1u<<(id.x%32u))-1u);
    visible[(bin-1u)*frame.scene.x+block.y+countOneBits(prior)]=id.x;
}
