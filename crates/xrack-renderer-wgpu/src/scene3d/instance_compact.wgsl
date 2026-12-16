// One group per 32 source rows. Prefix offsets preserve draw order even
// across multiple fragmented materials. Copy raw bits including packed flags.
struct Block {
    mask: u32,
    offset: u32,
}
@group(0) @binding(0) var<storage, read> original: array<u32>;
@group(0) @binding(1) var<storage, read_write> blocks: array<Block>;
@group(0) @binding(2) var<storage, read_write> compacted: array<u32>;

@compute @workgroup_size(32)
fn compact_instances(@builtin(workgroup_id) group: vec3<u32>,
                     @builtin(local_invocation_index) lane: u32) {
    let block = blocks[group.x];
    let bit = 1u << lane;
    if (block.mask & bit) == 0u { return; }
    let source = (group.x * 32u + lane) * 18u;
    let dest = (block.offset + countOneBits(block.mask & (bit - 1u))) * 18u;
    for (var i = 0u; i < 18u; i++) {
        compacted[dest + i] = original[source + i];
    }
}

// Each contiguous mesh/material run owns disjoint rows and indirect
// arguments. Prefixes are relative to the run's vertex slice, so no
// INDIRECT_FIRST_INSTANCE feature is needed.
struct Run {
    low: vec4f,
    high: vec4f,
    rows: vec2u,
    first_block: u32,
    first_part: u32,
}
struct VisibleBlock { source:u32, mask:u32, offset:u32 }
@group(0) @binding(3) var<uniform> clip: array<vec4f,4>;
@group(0) @binding(4) var<storage,read_write> commands: array<u32>;
@group(0) @binding(5) var<storage,read> runs:array<Run>;
@group(0) @binding(6) var<storage,read_write> masks:array<VisibleBlock>;
fn outside(a:vec4f,b:vec4f,center:vec3f,radius:vec3f)->bool{
    let plane=a+b;
    let reach=dot(abs(plane.xyz),radius);
    let uncertainty=dot(abs(a)+abs(b),vec4f(abs(center)+radius,1.))*0.000008;
    return dot(plane,vec4f(center,1.))+reach < -uncertainty;
}
fn in_view(index:u32,query:Run)->bool{
    let mid=0.5*query.low.xyz+0.5*query.high.xyz;
    let extent=0.5*query.high.xyz-0.5*query.low.xyz;
    var center:vec3f;
    var radius:vec3f;
    for(var axis=0u;axis<3u;axis++){
        let i=18u*index+4u*axis;
        let row=bitcast<vec4f>(vec4u(original[i],original[i+1u],original[i+2u],original[i+3u]));
        center[axis]=dot(row,vec4f(mid,1.));
        // Include transform rounding even for a far-away local origin.
        radius[axis]=dot(abs(row.xyz),extent)+dot(abs(row),vec4f(abs(mid)+extent,1.))*0.000004;
    }
    let w=clip[3];
    let z=clip[2];
    return !(outside(w,clip[0],center,radius)||outside(w,-clip[0],center,radius)
        ||outside(w,clip[1],center,radius)||outside(w,-clip[1],center,radius)
        ||outside(z,vec4f(0.),center,radius)||outside(w,-z,center,radius));
}
var<workgroup> visible_bits: atomic<u32>;
@compute @workgroup_size(32)
fn classify_rows(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32){
    // The last record is the exclusive end sentinel.
    var left=0u;
    var right=arrayLength(&runs)-1u;
    while right-left>1u{
        let mid=(left+right)/2u;
        if runs[mid].first_block<=group.x {left=mid;}else{right=mid;}
    }
    let batch=runs[left];
    let first=batch.rows.x+(group.x-batch.first_block)*32u;
    let row=first+lane;
    if row<batch.rows.y && in_view(row,batch){atomicOr(&visible_bits,1u<<lane);}
    workgroupBarrier();
    if lane==0u{masks[group.x]=VisibleBlock(first,atomicLoad(&visible_bits),0u);}
}

var<workgroup> sums:array<u32,32>;
@compute @workgroup_size(32)
fn prefix_rows(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32){
    let batch=runs[group.x];
    let next=runs[group.x+1u];
    let span=(next.first_block-batch.first_block+31u)/32u;
    let first=batch.first_block+lane*span;
    let last=min(first+span,next.first_block);
    var count=0u;
    for(var i=first;i<last;i++){
        masks[i].offset=count;
        count+=countOneBits(masks[i].mask);
    }
    sums[lane]=count;
    workgroupBarrier();
    if lane==0u{
        var total=0u;
        for(var i=0u;i<32u;i++){
            let size=sums[i];
            sums[i]=total;
            total+=size;
        }
        // Both indexed and unindexed indirect commands have count at word 1.
        for(var i=batch.first_part;i<next.first_part;i++){commands[i*5u+1u]=total;}
    }
    workgroupBarrier();
    for(var i=first;i<last;i++){masks[i].offset+=batch.rows.x+sums[lane];}
}

@compute @workgroup_size(32)
fn gather_rows(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32){
    let block=masks[group.x];
    let bit=1u<<lane;
    if (block.mask&bit)==0u{return;}
    let source=(block.source+lane)*18u;
    let dest=(block.offset+countOneBits(block.mask&(bit-1u)))*18u;
    for(var i=0u;i<18u;i++){compacted[dest+i]=original[source+i];}
}
