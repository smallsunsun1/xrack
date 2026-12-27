// A cluster contains at most 64 consecutive triangles. Compute bounds
// from the current skinned positions. Discard only when every overlapping
// pyramid cell is closer than the nearest possible point of the cluster.
@group(0) @binding(4) var<storage,read> visible:array<u32>;
@group(0) @binding(6) var<storage,read> ranges:array<GeometryRange>;
@group(0) @binding(7) var<storage,read> pyramid:array<vec2f>;
@group(0) @binding(8) var<storage,read_write> clusters:array<vec4u>;
@group(0) @binding(9) var<storage,read_write> args:array<atomic<u32>>;
@group(0) @binding(10) var<storage,read_write> order:array<u32>;

fn clip(id:u32,i:u32)->vec4f{
    let v=mesh[i];
    return project(world_point(actors[id],v,skin_matrix(id,v)));
}
@vertex fn depth_vertex(@builtin(vertex_index) vi:u32,@builtin(instance_index) ii:u32)->@builtin(position) vec4f{
    let v=mesh[vi];
    let id=visible[u32(v.uv.z)*frame.scene.x+ii];
    return clip(id,vi);
}

// Depth and color must use the identical resident cut. A coarse proxy
// can bridge a door that the resident child geometry leaves open.
@group(0) @binding(12) var<storage,read> depth_pieces:array<vec4u>;
@group(0) @binding(13) var<storage,read> depth_order:array<u32>;
@vertex fn cut_depth(@builtin(vertex_index) vi:u32,@builtin(instance_index) ii:u32)->@builtin(position) vec4f{
    let piece=depth_pieces[depth_order[ii]];
    return clip(piece.x,piece.y+min(vi,piece.z-1u));
}

fn depth_extent()->vec2u{return frame.screen.xy;}

// 0 = refine individual triangles, 1 = wholly visible, 2 = wholly hidden.
// For a point p + delta the deviation of the projected coordinate from
// its center c is dot(row.xyz - c * row_w.xyz, delta) / (p.w + delta.w).
// Bound the numerator over the sphere and use the smallest positive w.
// This retains the z/w correlation even for a very small near plane.
fn coarse(actor:Actor)->u32{
    let p=project((actor.root.xyz + frame.actor_offset.xyz));
    let r=actor.root.w*(actor.tint.w+frame.actor_offset.w);
    let w=frame.clip[3].xyz;
    let near_w=p.w-length(w)*r;
    if near_w<=1.e-6{return 0u;}
    let center=p.xyz/p.w;
    let extent=vec3f(length(frame.clip[0].xyz-center.x*w),
                     length(frame.clip[1].xyz-center.y*w),
                     length(frame.clip[2].xyz-center.z*w))*(r/near_w)+vec3f(0.000002);
    let lo=center-extent;
    let hi=center+extent;
    if any(abs(center.xy)+extent.xy>=vec2f(1.))||lo.z<=0.||hi.z>=1.{return 0u;}
    if frame.screen.w==0u{return 1u;}
    let z=select(vec2f(lo.z,hi.z),vec2f(1.-hi.z,1.-lo.z),frame.screen.z!=0u);
    let bounds=depth_bounds(lo.xy,hi.xy);
    if z.x>bounds.y+0.00002{return 2u;}
    if z.y<=bounds.x{return 1u;}
    return 0u;
}
@group(0) @binding(5) var<storage,read_write> refine:array<vec4u>;
@group(0) @binding(11) var<storage,read_write> grid:array<atomic<u32>>;

@compute @workgroup_size(64)
fn select_meshlets(@builtin(global_invocation_id) gid:vec3u){
    let ordinal=gid.x;
    if ordinal>=frame.counts.x{return;}
    if ordinal==0u{
        atomicStore(&grid[0],frame.work.x);
        atomicStore(&grid[2],1u);
    }
    let index=ordinal*frame.work.x;
    for(var j=0u;j<frame.work.x;j++){clusters[index+j]=vec4u(0u);}
    var k=ordinal;
    for(var level=0u;level<frame.scene.y;level++){
        let n=visible[frame.scene.x*frame.scene.y+level];
        if k>=n{k-=n;continue;}
        let id=visible[frame.scene.x*level+k];
        let geo=ranges[level];
        let num=(geo.count+191u)/192u;
        atomicAdd(&args[4],num);
        let result=coarse(actors[id]);
        if result==0u{
            // Dispatch order is independent of the final stable color order.
            let slot=atomicAdd(&grid[1],1u);
            refine[slot]=vec4u(index,id,geo.first,geo.count);
            atomicAdd(&args[8],num);
        }else if result==2u{
            atomicAdd(&args[6],num);
        }else{
            for(var j=0u;j<num;j++){
                let start=j*192u;
                clusters[index+j]=vec4u(id,geo.first+start,min(geo.count-start,192u),level);
            }
            atomicAdd(&args[7],geo.count/3u);
        }
        return;
    }
}

var<workgroup> lows:array<vec4f,64>;
var<workgroup> highs:array<vec4f,64>;
@compute @workgroup_size(64)
fn test_meshlets(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32){
    let job=refine[group.y];
    let index=job.x+group.x;
    let id=job.y;
    let start=group.x*192u;
    var lo=vec4f(1.e30);
    var hi=vec4f(-1.e30);
    let count=select(0u,min(192u,job.w-start),start<job.w);
    for(var k=lane;k<count;k+=64u){
        let p=clip(id,job.z+start+k);
        let ndc=p.xyz/max(1.e-7,p.w);
        let d=select(ndc.z,1.-ndc.z,frame.screen.z!=0u);
        let v=vec4f(ndc.xy,d,p.w);
        lo=min(lo,v);hi=max(hi,v);
    }
    lows[lane]=lo;highs[lane]=hi;
    workgroupBarrier();
    for(var stride=32u;stride>0u;stride>>=1u){
        if lane<stride{
            lows[lane]=min(lows[lane],lows[lane+stride]);
            highs[lane]=max(highs[lane],highs[lane+stride]);
        }
        workgroupBarrier();
    }
    if lane!=0u{return;}
    if count==0u{return;}
    lo=lows[0];hi=highs[0];
    // Near-plane straddlers have unbounded screen extents.
    if hi.w<=0.|| (lo.w>1.e-6 && (any(hi.xy<vec2f(-1.))||any(lo.xy>vec2f(1.))||hi.z<0.||lo.z>1.)){
        atomicAdd(&args[5],1u);
        return;
    }
    if frame.screen.w!=0u&&lo.w>1.e-6&&lo.z>0.&&lo.z<=1.&&lo.z>depth_bounds(lo.xy,hi.xy).y+0.00002{
        atomicAdd(&args[6],1u);
        return;
    }
    clusters[index]=vec4u(id,job.z+start,count,u32(mesh[job.z].uv.z));
    atomicAdd(&args[7],count/3u);
}

// One invocation per packed piece. The order array is immutable until
// the subsequent compaction dispatch. No delayed readback gates drawing.
@compute @workgroup_size(64)
fn occlude_cut(@builtin(global_invocation_id) gid:vec3u){
    if gid.x>=atomicLoad(&args[1]){return;}
    let index=order[gid.x];
    let piece=clusters[index];
    var lo=vec3f(1.e30);
    var hi=vec3f(-1.e30);
    for(var i=0u;i<piece.z;i++){
        let p=clip(piece.x,piece.y+i);
        if p.w<=1.e-6{return;}
        let ndc=p.xyz/p.w;
        let q=vec3f(ndc.xy,select(ndc.z,1.-ndc.z,frame.screen.z!=0u));
        lo=min(lo,q);
        hi=max(hi,q);
    }
    if lo.z>0. && lo.z<=1. && lo.z>depth_bounds(lo.xy,hi.xy).y+0.00002{
        clusters[index]=vec4u(0u);
        atomicAdd(&args[6],1u);
        atomicSub(&args[7],piece.z/3u);
    }
}

// Order follows logical LOD bins, not the physical addresses of the pages.
// Relocation can reverse the address order of two visible levels.
fn first_cluster(level:u32,total:u32)->u32 {
    var lo=0u;
    var hi=total;
    while lo<hi {
        let mid=(lo+hi)/2u;
        if clusters[order[mid]].w<level {lo=mid+1u;} else {hi=mid;}
    }
    return lo;
}

var<workgroup> ranks:array<u32,64>;
// Stable parallel compaction. Short final clusters are padded by
// degenerate triangles in the vertex shader, never by out-of-range reads.
@compute @workgroup_size(64)
fn pack_meshlets(@builtin(local_invocation_index) lane:u32){
    let len=frame.counts.x*frame.work.x;
    let size=(len+63u)/64u;
    let start=size*lane;
    let end=min(start+size,len);
    var n=0u;
    var longest=0u;
    for(var i=start;i<end;i++){
        let count=clusters[i].z;
        if count!=0u{n++;longest=max(longest,count);}
    }
    atomicMax(&args[0],longest);
    ranks[lane]=n;
    workgroupBarrier();
    if lane==0u{
        var offset=0u;
        for(var i=0u;i<64u;i++){
            let count=ranks[i];
            ranks[i]=offset;offset+=count;
        }
        atomicStore(&args[1],offset);
    }
    workgroupBarrier();
    var dst=ranks[lane];
    for(var i=start;i<end;i++){
        if clusters[i].z!=0u{order[dst]=i;dst++;}
    }
    storageBarrier();
    finish_meshlet_bins(lane);
}

fn finish_meshlet_bins(lane:u32){
    // The final 32 words (at most) point to disjoint LOD subranges. Encode
    // the level in firstVertex so firstInstance remains zero on all adapters.
    if lane<frame.scene.y{
        let total=atomicLoad(&args[1]);
        let range=ranges[lane];
        let left=first_cluster(lane,total);
        let right=first_cluster(lane+1u,total);
        order[frame.scene.x*frame.work.x+lane]=left;
        let base=12u+lane*4u;
        let vertices=select(min(range.count,192u),atomicLoad(&args[0]),(frame.work.w&64u)!=0u);
        atomicStore(&args[base],vertices);
        atomicStore(&args[base+1u],right-left);
        atomicStore(&args[base+2u],lane*192u);
        atomicStore(&args[base+3u],0u);
        atomicAdd(&args[9],(right-left)*vertices);
    }
}

// Two words per 32 candidates. A separate final dispatch makes all writes
// to order visible before the per-LOD lower-bound searches.
@group(0) @binding(15) var<storage,read_write> cluster_masks:array<vec2u>;
var<workgroup> alive:atomic<u32>;
var<workgroup> longest_piece:atomic<u32>;
@compute @workgroup_size(32)
fn mark_meshlets(@builtin(global_invocation_id) id:vec3u,@builtin(local_invocation_index) lane:u32){
    if id.x<frame.counts.x*frame.work.x {
        let n=clusters[id.x].z;
        if n!=0u {
            atomicOr(&alive,1u<<lane);
            atomicMax(&longest_piece,n);
        }
    }
    workgroupBarrier();
    if lane==0u {
        cluster_masks[id.x/32u]=vec2u(atomicLoad(&alive),0u);
        atomicMax(&args[0],atomicLoad(&longest_piece));
    }
}
@compute @workgroup_size(64)
fn prefix_meshlets(@builtin(local_invocation_index) lane:u32){
    let n=(frame.counts.x*frame.work.x+31u)/32u;
    let width=(n+63u)/64u;
    let start=lane*width;
    let end=min(start+width,n);
    var count=0u;
    for(var i=start;i<end;i++){
        cluster_masks[i].y=count;
        count+=countOneBits(cluster_masks[i].x);
    }
    ranks[lane]=count;
    workgroupBarrier();
    var prefix=count;
    for(var stride=1u;stride<64u;stride*=2u){
        if lane>=stride {prefix+=ranks[lane-stride];}
        workgroupBarrier();
        ranks[lane]=prefix;
        workgroupBarrier();
    }
    if lane==63u {atomicStore(&args[1],prefix);}
    for(var i=start;i<end;i++){cluster_masks[i].y+=prefix-count;}
}
@compute @workgroup_size(64)
fn scatter_meshlets(@builtin(global_invocation_id) id:vec3u){
    if id.x>=frame.counts.x*frame.work.x {return;}
    let mask=cluster_masks[id.x/32u];
    let bit=1u<<(id.x%32u);
    if (mask.x&bit)!=0u {order[mask.y+countOneBits(mask.x&(bit-1u))]=id.x;}
}
@compute @workgroup_size(32)
fn publish_meshlets(@builtin(local_invocation_index) lane:u32){
    finish_meshlet_bins(lane);
}
