// Current-frame intervals from the game world's multisample-aware reducer.
// depth_bounds includes a pixel guard and samples all overlapping mip cells.
@group(0) @binding(9) var<storage,read> pyramid:array<vec2f>;
fn depth_extent()->vec2u {
    return vec2u(view_query.flags.z,view_query.flags.w & 0x7fffffffu);
}

fn hidden_by_scene(index:u32, query:Run)->bool {
    let mid=0.5*(query.low+query.high);
    let extent=0.5*(query.high-query.low);
    let base=18u*index;
    let x=axis_bounds(base,mid,extent);
    let y=axis_bounds(base+4u,mid,extent);
    let z=axis_bounds(base+8u,mid,extent);
    let center=vec3f(x.x,y.x,z.x);
    let radius=vec3f(x.y,y.y,z.y);
    let clip_w=view_query.clip[3];
    let clip_z=view_query.clip[2];
    let w=interval(clip_w,center,radius);
    if w.x<=0.0001 || interval(clip_z,center,radius).x<=0. ||
        interval(clip_w-clip_z,center,radius).x<=0. {return false;}
    let a=interval(view_query.clip[0],center,radius);
    let b=interval(view_query.clip[1],center,radius);
    let lo=min(vec2f(a.x,b.x)/w.x,vec2f(a.x,b.x)/w.y);
    let hi=max(vec2f(a.y,b.y)/w.x,vec2f(a.y,b.y)/w.y);
    if any(lo<=vec2f(-1.)) || any(hi>=vec2f(1.)){return false;}
    let far=depth_bounds(lo,hi).y;
    let depth=select(clip_z,clip_w-clip_z,(view_query.flags.w>>31u)!=0u);
    return interval(depth-far*clip_w,center,radius).x>0.00002*w.y;
}

@compute @workgroup_size(32)
fn classify_hiz(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32) {
    let batch=batch_for(group.x);
    let first=batch.rows.x+(group.x-batch.first_block)*32u;
    let row=first+lane;
    if row<batch.rows.y && in_view(row,batch) && !hidden_by_scene(row,batch) {
        atomicOr(&visible_bits,1u<<lane);
    }
    workgroupBarrier();
    if lane==0u {masks[group.x]=VisibleBlock(first,atomicLoad(&visible_bits),0u,0u);}
}
