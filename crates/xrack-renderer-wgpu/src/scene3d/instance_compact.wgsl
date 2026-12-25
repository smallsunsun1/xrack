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
    low: vec3f,
    elements: u32,
    high: vec3f,
    first_element: u32,
    rows: vec2u,
    first_block: u32,
    first_part: u32,
}
struct VisibleBlock { source:u32, mask:u32, offset:u32, caster_end:u32 }
struct ViewQuery { clip:array<vec4f,4>, flags:vec4u }
@group(0) @binding(3) var<uniform> view_query: ViewQuery;
@group(0) @binding(4) var<storage,read_write> commands: array<u32>;
@group(0) @binding(5) var<storage,read> runs:array<Run>;
@group(0) @binding(6) var<storage,read_write> masks:array<VisibleBlock>;
// Counts and offsets have the same first three words for indexed and
// nonindexed draws. A zero base works on devices without first-instance.
fn write_parts(batch: Run, end: u32, visible: u32) {
    if end == batch.first_part + 1u {
        let base = batch.first_part * 5u;
        commands[base] = batch.elements;
        commands[base + 1u] = visible;
        commands[base + 2u] = batch.first_element;
        commands[base + 3u] = 0u;
        commands[base + 4u] = 0u;
    } else {
        for (var i = batch.first_part; i < end; i++) {
            commands[i * 5u + 1u] = visible;
        }
    }
}
fn outside(a:vec4f,b:vec4f,center:vec3f,radius:vec3f)->bool{
    let plane=a+b;
    let reach=dot(abs(plane.xyz),radius);
    let uncertainty=dot(abs(a)+abs(b),vec4f(abs(center)+radius,1.))*0.000008;
    return dot(plane,vec4f(center,1.))+reach < -uncertainty;
}
// Dynamic vector writes force FXC to unroll the enclosing variable-length
// batch loop. Compute the three axis bounds independently instead.
fn axis_bounds(i:u32,mid:vec3f,extent:vec3f)->vec2f{
    let row=bitcast<vec4f>(vec4u(original[i],original[i+1u],original[i+2u],original[i+3u]));
    // Include transform rounding even for a far-away local origin.
    let radius=dot(abs(row.xyz),extent)+dot(abs(row),vec4f(abs(mid)+extent,1.))*0.000004;
    return vec2f(dot(row,vec4f(mid,1.)),radius);
}
fn in_view(index:u32,query:Run)->bool{
    let mid=0.5*query.low.xyz+0.5*query.high.xyz;
    let extent=0.5*query.high.xyz-0.5*query.low.xyz;
    let base=18u*index;
    let x=axis_bounds(base,mid,extent);
    let y=axis_bounds(base+4u,mid,extent);
    let z_bounds=axis_bounds(base+8u,mid,extent);
    let center=vec3f(x.x,y.x,z_bounds.x);
    let radius=vec3f(x.y,y.y,z_bounds.y);
    let w=view_query.clip[3];
    let z=view_query.clip[2];
    return !(outside(w,view_query.clip[0],center,radius)||outside(w,-view_query.clip[0],center,radius)
        ||outside(w,view_query.clip[1],center,radius)||outside(w,-view_query.clip[1],center,radius)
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
    if lane==0u{masks[group.x]=VisibleBlock(first,atomicLoad(&visible_bits),0u,select(0u,batch.rows.y,view_query.flags.x!=0u));}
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
        write_parts(batch, next.first_part, total);
    }
    workgroupBarrier();
    for(var i=first;i<last;i++){masks[i].offset+=batch.rows.x+sums[lane];}
}

@compute @workgroup_size(32)
fn gather_rows(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32){
    copy_visible(masks[group.x],lane);
}
fn copy_visible(block:VisibleBlock,lane:u32) {
    let bit=1u<<lane;
    let row=block.source+lane;
    let visible=(block.mask&bit)!=0u;
    if !visible && row>=block.caster_end{return;}
    let source=row*18u;
    // Prefix in source order for the camera, suffix in reverse order for
    // rejected casters. This is a bijection even for a partial last block.
    let rank=block.offset+countOneBits(block.mask&(bit-1u));
    var dst=rank;
    if !visible {dst=block.caster_end-1u-(row-rank);}
    let dest=dst*18u;
    for(var i=0u;i<18u;i++){compacted[dest+i]=original[source+i];}
}

// A whole draw fits in one workgroup. Its local bit rank is also its
// global rank. No intermediate mask, global scan or gather pass is needed.
@compute @workgroup_size(32)
fn compact_run(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32){
    let batch=runs[group.x];
    let row=batch.rows.x+lane;
    if row<batch.rows.y && in_view(row,batch){atomicOr(&visible_bits,1u<<lane);}
    workgroupBarrier();
    let bits=atomicLoad(&visible_bits);
    if lane==0u{write_parts(batch,runs[group.x+1u].first_part,countOneBits(bits));}
    if row<batch.rows.y{
        copy_visible(VisibleBlock(batch.rows.x,bits,batch.rows.x,select(0u,batch.rows.y,view_query.flags.x!=0u)),lane);
    }
}
