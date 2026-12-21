// Conservative triangle/voxel overlap: project onto the dominant plane,
// visit only overlapping columns, and bound the depth interval of each.
// The highest input slot wins a tie, independent of workgroup order.
@group(0) @binding(6) var<storage,read_write> occupancy:array<atomic<u32>>;
@group(0) @binding(7) var<storage,read_write> summary:array<atomic<u32>>;

// Four grids of up to 16^3 bricks. Keep the mask in uniform memory
// so skinning stays within the eight storage buffer limit.
@group(0) @binding(8) var<uniform> dirty:array<vec4u,128>;
@group(0) @binding(9) var<storage,read> jobs:array<u32>;
fn brick_shift()->vec3u{
    return (vec3u(frame.cache.w)>>vec3u(12u,14u,16u))&vec3u(3u);
}
fn partial(level:u32)->bool{return (frame.cache.w&(256u<<level))!=0u;}
fn dirty_tile(b:vec3u,level:u32)->bool{
    let key=(level<<12u)|(b.z<<8u)|(b.y<<4u)|b.x;
    return (dirty[key/128u][(key/32u)%4u] & (1u<<(key%32u)))!=0u;
}
@compute @workgroup_size(8,8)
fn clear_bricks(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_id) lane:vec3u){
    let key=jobs[group.x];
    let level=key>>12u;
    let edge_size=vec3u(1u)<<brick_shift();
    if any(lane>=edge_size){return;}
    let first=((vec3u(key)>>vec3u(0u,4u,8u))&vec3u(15u))*edge_size+lane;
    if any(first>=frame.dims.xyz){return;}
    var count=0u;
    for(var z=0u;z<edge_size.z && first.z+z<frame.dims.z;z++){
        let index=level*frame.cache.z+index3(first+vec3u(0,0,z));
        if atomicExchange(&occupancy[index],0u)!=0u{count++;}
    }
    if level==0u&&count>0u{atomicSub(&summary[0],count);}
}

fn edge(a:vec2f,b:vec2f,p:vec2f,orientation:f32)->bool{
    let d=b-a;
    return orientation*dot(vec2f(-d.y,d.x),p-a)>= -0.5*(abs(d.x)+abs(d.y))-1.e-5;
}
fn permute(v:vec3f,axis:u32)->vec3f{
    if axis==0u{return v.yzx;}
    if axis==1u{return v.zxy;}
    return v;
}
fn mark(cell:vec3u,owner:u32,level:u32){
    if partial(level)&&!dirty_tile(cell>>brick_shift(),level){return;}
    let address=level*frame.cache.z+index3(cell);
    // A mesh often contributes many small triangles to a single coarse
    // cell. Ownership can only increase during this dispatch.
    if atomicLoad(&occupancy[address])>=owner{return;}
    let old=atomicMax(&occupancy[address],owner);
    if old==0u&&level==0u{atomicAdd(&summary[0],1u);}
}
fn cover_level(p:vec3f,q:vec3f,r:vec3f,owner:u32,level:u32){
    let cross_product=cross(q-p,r-p);
    let magnitude=abs(cross_product);
    // Reject sub-cell triangles before dynamic axis permutation. Match
    // the general path's degeneracy threshold and unclipped bounds.
    let low=ceil(min(p,min(q,r))-0.50001);
    let high=floor(max(p,max(q,r))+0.50001);
    if all(low==high) {
        if all(low>=vec3f(0.)) && all(low<vec3f(frame.dims.xyz)) && any(magnitude>=vec3f(1.e-10)){
            mark(vec3u(low),owner,level);
        }
        return;
    }
    let axis=select(select(2u,1u,magnitude.y>magnitude.z),0u,magnitude.x>max(magnitude.y,magnitude.z));
    if magnitude[axis]<1.e-10{return;}
    let a=permute(p,axis);
    let b=permute(q,axis);
    let c=permute(r,axis);
    let n=permute(cross_product,axis);
    let orientation=sign(n.z);
    let half_width=0.5*(1.+(abs(n.x)+abs(n.y))/abs(n.z))+1.e-5;
    let max_cell=permute(vec3f(frame.dims.xyz-1u),axis);
    let first_cell=permute(low,axis);
    let last_cell=permute(high,axis);
    let lo=vec3i(max(first_cell,vec3f(0.)));
    let hi=vec3i(min(last_cell,max_cell));
    if any(hi<lo){return;}
    if partial(level) {
        var lower=vec3u(lo);
        var upper=vec3u(hi);
        if axis==0u{lower=lower.zxy;upper=upper.zxy;}
        if axis==1u{lower=lower.yzx;upper=upper.yzx;}
        let tile=lower>>brick_shift();
        if all(tile==(upper>>brick_shift()))&&!dirty_tile(tile,level){return;}
    }
    for(var y=lo.y;y<=hi.y;y++){
        for(var x=lo.x;x<=hi.x;x++){
            let point=vec2f(f32(x),f32(y));
            if !edge(a.xy,b.xy,point,orientation)||!edge(b.xy,c.xy,point,orientation)||!edge(c.xy,a.xy,point,orientation){continue;}
            let depth=a.z-dot(point-a.xy,n.xy)/n.z;
            let first=max(lo.z,i32(ceil(depth-half_width)));
            let end=min(hi.z,i32(floor(depth+half_width)));
            for(var z=first;z<=end;z++){
                var cell=vec3u(vec3i(x,y,z));
                if axis==0u{cell=cell.zxy;}
                if axis==1u{cell=cell.yzx;}
                mark(cell,owner,level);
            }
        }
    }
}

// Transform each triangle once and reuse the skinned world positions
// across all invalidated grids. Clean grid slices are left untouched.
fn cover_triangle(a:vec3f,b:vec3f,c:vec3f,owner:u32){
    for(var level=0u;level<frame.cache.x;level++){
        if (frame.cache.w&(1u<<level))==0u{continue;}
        cover_level(grid_point(a,level),grid_point(b,level),grid_point(c,level),owner,level);
    }
}
