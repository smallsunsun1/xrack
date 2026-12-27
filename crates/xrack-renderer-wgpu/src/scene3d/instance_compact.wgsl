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
    lod: vec4f,
    output_start:u32,
    perspective:f32,
    padding:vec2u,
    rows: vec2u,
    first_block: u32,
    first_part: u32,
}
struct VisibleBlock { source:u32, mask:u32, offset:u32, caster_end:u32 }
struct ViewQuery { clip:array<vec4f,4>, flags:vec4u }
@group(0) @binding(3) var<uniform> view_query: ViewQuery;
@group(0) @binding(4) var<storage,read_write> commands: array<u32>;
// Normal and mixed draws retain the 48-byte (three vector) descriptor.
// Only screen-space bins insert two additional vectors before the row range.
@group(0) @binding(5) var<storage,read> runs:array<vec4u>;
fn run_stride()->u32 { return select(3u,5u,view_query.flags.y!=0u); }
fn load_run(i:u32)->Run {
    let stride=run_stride();
    let start=i*stride;
    let lo=runs[start];
    let hi=runs[start+1u];
    let end=runs[start+stride-1u];
    var lod=vec4f(0.);
    var output_start=end.x;
    var perspective=0.;
    var first_instance=0u;
    if stride==5u {
        lod=bitcast<vec4f>(runs[start+2u]);
        output_start=runs[start+3u].x;
        perspective=bitcast<f32>(runs[start+3u].y);
        first_instance=runs[start+3u].z;
    }
    return Run(bitcast<vec3f>(lo.xyz),lo.w,bitcast<vec3f>(hi.xyz),hi.w,
        lod,output_start,perspective,vec2u(first_instance,0u),end.xy,end.z,end.w);
}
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
        commands[base + 4u] = batch.padding.x;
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
    // Never send reserved rows outside the active table slice to a draw.
    if (original[18u * index + 16u] & 0x80000000u) != 0u { return false; }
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
    if query.lod.z > 0. {
        // Same logical-pixel diameter as LodProjection::size; objects
        // intersecting the near plane always belong to the finest bin.
        let r=length(radius);
        var pixels=r*query.lod.z;
        if query.perspective>0. {
            let nearest=dot(w,vec4f(center,1.))-r;
            pixels=select(3.402823e38,pixels/max(1.e-30,nearest),nearest>query.lod.w);
        }
        if pixels<=query.lod.x || (query.lod.y>0. && pixels>query.lod.y) {return false;}
    }
    return !(outside(w,view_query.clip[0],center,radius)||outside(w,-view_query.clip[0],center,radius)
        ||outside(w,view_query.clip[1],center,radius)||outside(w,-view_query.clip[1],center,radius)
        ||outside(z,vec4f(0.),center,radius)||outside(w,-z,center,radius));
}
var<workgroup> visible_bits: atomic<u32>;
fn batch_for(block: u32) -> Run {
    // The last record is the exclusive end sentinel.
    var left=0u;
    var right=arrayLength(&runs)/run_stride()-1u;
    while right-left>1u{
        let mid=(left+right)/2u;
        if load_run(mid).first_block<=block {left=mid;}else{right=mid;}
    }
    return load_run(left);
}
@compute @workgroup_size(32)
fn classify_rows(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32){
    let batch=batch_for(group.x);
    let first=batch.rows.x+(group.x-batch.first_block)*32u;
    let row=first+lane;
    if row<batch.rows.y && in_view(row,batch){atomicOr(&visible_bits,1u<<lane);}
    workgroupBarrier();
    if lane==0u{masks[group.x]=VisibleBlock(first,atomicLoad(&visible_bits),0u,select(0u,batch.rows.y,view_query.flags.x!=0u));}
}

// Each rectangle lies strictly inside the projection of a filled box.
// Use the farthest depth of the box and the nearest depth of the candidate.
// Near-plane crossings and uncertain depth or coverage remain visible.
struct ScreenBox { rect: vec4f, depth: vec4f }
struct Screens { config: vec4u, boxes: array<ScreenBox,8> }
@group(0) @binding(8) var<uniform> screens: Screens;

fn interval(row:vec4f,c:vec3f,e:vec3f)->vec2f {
    let mid=dot(row,vec4f(c,1.));
    let half_width=dot(abs(row.xyz),e)+dot(abs(row),vec4f(abs(c)+e,1.))*0.000016;
    return mid+vec2f(-half_width,half_width);
}
fn covered(index:u32,query:Run)->bool {
    let mid=0.5*(query.low+query.high);
    let extent=0.5*(query.high-query.low);
    let base=18u*index;
    let x=axis_bounds(base,mid,extent);
    let y=axis_bounds(base+4u,mid,extent);
    let z=axis_bounds(base+8u,mid,extent);
    let c=vec3f(x.x,y.x,z.x);
    let e=vec3f(x.y,y.y,z.y);
    let w=interval(view_query.clip[3],c,e);
    let clip_w=view_query.clip[3];
    let clip_z=view_query.clip[2];
    if w.x<=0.0001 || interval(clip_z,c,e).x<=0. || interval(clip_w-clip_z,c,e).x<=0. {
        return false;
    }
    let ix=interval(view_query.clip[0],c,e);
    let iy=interval(view_query.clip[1],c,e);
    let a=vec2f(ix.x,iy.x);
    let b=vec2f(ix.y,iy.y);
    let lo=min(a/w.x,a/w.y);
    let hi=max(b/w.x,b/w.y);
    // Transform the depth inequality before bounding it. Dividing
    // independent z and w intervals loses their perspective correlation.
    let depth=select(clip_z,clip_w-clip_z,screens.config.y!=0u);
    for(var i=0u;i<screens.config.x;i++){
        let wall=screens.boxes[i];
        if all(lo>wall.rect.xy) && all(hi<wall.rect.zw) {
            let behind=depth-wall.depth.x*clip_w;
            if interval(behind,c,e).x>0.000008*w.y {return true;}
        }
    }
    return false;
}

@compute @workgroup_size(32)
fn classify_covered(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32) {
    let batch=batch_for(group.x);
    let first=batch.rows.x+(group.x-batch.first_block)*32u;
    let row=first+lane;
    if row<batch.rows.y && in_view(row,batch) && !covered(row,batch) {
        atomicOr(&visible_bits,1u<<lane);
    }
    workgroupBarrier();
    if lane==0u {masks[group.x]=VisibleBlock(first,atomicLoad(&visible_bits),0u,0u);}
}

var<workgroup> sums:array<u32,32>;
@compute @workgroup_size(32)
fn prefix_rows(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32){
    let batch=load_run(group.x);
    let next=load_run(group.x+1u);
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
    for(var i=first;i<last;i++){masks[i].offset+=batch.output_start+sums[lane];}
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
    let batch=load_run(group.x);
    let row=batch.rows.x+lane;
    if row<batch.rows.y && in_view(row,batch){atomicOr(&visible_bits,1u<<lane);}
    workgroupBarrier();
    let bits=atomicLoad(&visible_bits);
    if lane==0u{write_parts(batch,load_run(group.x+1u).first_part,countOneBits(bits));}
    if row<batch.rows.y{
        copy_visible(VisibleBlock(batch.rows.x,bits,batch.output_start,select(0u,batch.rows.y,view_query.flags.x!=0u)),lane);
    }
}

// [live row count, dirty translation axes, one dense column per set bit].
@compute @workgroup_size(32)
fn translate_rows(@builtin(global_invocation_id) id:vec3u) {
    let count = original[0];
    if id.x >= count { return; }
    let period = original[1] >> 3u;
    let stride = select(count, period, period != 0u);
    var column = 2u + id.x % stride;
    for(var axis=0u; axis<3u; axis++) {
        if (original[1] & (1u<<axis)) != 0u {
            compacted[id.x*18u+axis*4u+3u] = original[column];
            column += stride;
        }
    }
}

// Local affine rows remain immutable. A parent applies to a contiguous
// output run. Only selection and the private inactive flag are mutable
// in the metadata word. Preserve the shader ID, reflection and LOD bits.
@group(0) @binding(7) var<storage,read> local_poses:array<vec4f>;
fn parent_row(i:u32)->vec4f {
    return bitcast<vec4f>(vec4u(original[i],original[i+1u],original[i+2u],original[i+3u]));
}
@compute @workgroup_size(32)
fn compose_parents(@builtin(global_invocation_id) id:vec3u) {
    let translation=(original[3] & 1u)!=0u;
    let descriptor=id.y*select(16u,8u,translation);
    if id.x>=original[descriptor+2u] {return;}
    let src=(original[descriptor+1u]+id.x)*3u;
    let dest=(original[descriptor]+id.x)*18u;
    let control = original[descriptor + 3u];
    let first = (control >> 2u) & 0x3fffu;
    let end = control >> 16u;
    let active_row = id.x >= first && id.x < end;
    let flag_offset = dest + 16u;
    compacted[flag_offset] = (compacted[flag_offset] & 0x7ffffffeu)
        | ((control >> 1u) & 1u) | select(0x80000000u, 0u, active_row);
    if !active_row { return; }
    let x=local_poses[src];
    let y=local_poses[src+1u];
    let z=local_poses[src+2u];
    for(var i=0u; i<3u; i++) {
        var row=local_poses[src+i];
        if translation {
            row.w+=bitcast<f32>(original[descriptor+4u+i]);
        } else {
            let p=parent_row(descriptor+4u+i*4u);
            row=p.x*x+p.y*y+p.z*z;
            row.w+=p.w;
        }
        let words=bitcast<vec4u>(row);
        let out=dest+4u*i;
        compacted[out]=words.x;
        compacted[out+1u]=words.y;
        compacted[out+2u]=words.z;
        compacted[out+3u]=words.w;
    }
}

// A resident record owns the three XYZ translation lanes of a single
// physical instance. Excluded axes are left for the literal patch list.
@compute @workgroup_size(32)
fn interpolate_rows(@builtin(global_invocation_id) lane: vec3u) {
    let i=lane.x;
    let masks=original[3];
    if i<original[1] {
        let a=local_poses[i*2u];
        let b=local_poses[i*2u+1u];
        let first=u32(a.w)*18u;
        let p=a.xyz+b.xyz*bitcast<f32>(original[0]);
        var skip=0u;
        if masks>0u {skip=original[4u+i/10u]>>((i%10u)*3u);}
        if (skip&1u)==0u {compacted[first+3u]=bitcast<u32>(p.x);}
        if (skip&2u)==0u {compacted[first+7u]=bitcast<u32>(p.y);}
        if (skip&4u)==0u {compacted[first+11u]=bitcast<u32>(p.z);}
    }
    if i<original[2] {
        let at=4u+masks+i*3u;
        let base=original[at];
        var dirty=original[at+1u];
        var src=4u+masks+3u*original[2]+original[at+2u];
        while dirty!=0u {
            compacted[base+firstTrailingBit(dirty)]=original[src];
            src++;
            dirty&=dirty-1u;
        }
    }
}
