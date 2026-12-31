// A resident block and a streamed leaf use the same 32-triangle address
// space. Three dispatches preserve authored primitive order, including ties.
struct BlockMask { kept:u32, sampled:u32, first:u32 }
@group(0) @binding(5) var<storage,read_write> masks:array<BlockMask>;
@group(0) @binding(6) var<storage,read_write> elements:array<u32>;
@group(0) @binding(7) var<storage,read_write> command:array<u32>;

var<workgroup> projected:array<vec4f,96>;
var<workgroup> kept_bits:atomic<u32>;
var<workgroup> sampled_bits:atomic<u32>;
fn visible_triangle(block:u32,lane:u32)->u32 {
    let k=lane*3u;
    if k>=block_size(block){return 0u;}
    let a=projected[k];
    let b=projected[k+1u];
    let c=projected[k+2u];
    if min(a.w,min(b.w,c.w))<=1.e-5 {return 1u;}
    let pa=a.xyz/a.w;
    let pb=b.xyz/b.w;
    let pc=c.xyz/c.w;
    let lo=min(pa,min(pb,pc));
    let hi=max(pa,max(pb,pc));
    if any(lo>vec3f(1.0001))||any(hi<vec3f(-1.0001,-1.0001,-0.0001)){return 0u;}
    if hidden(lo,hi){return 0u;}
    let size=target_size();
    let scale=vec2f(0.5,-0.5)*size;
    let sa=pa.xy*scale+0.5*size;
    let sb=pb.xy*scale+0.5*size;
    let sc=pc.xy*scale+0.5*size;
    let lower=min(sa,min(sb,sc));
    let upper=max(sa,max(sb,sc));
    let rect=scissor_bounds();
    if any(lower>rect.zw+1.)||any(upper<rect.xy-1.){return 0u;}
    // Multisample patterns and clipping stay entirely in fixed function.
    if !one_sample() || lo.z<=0. || hi.z>=1. || any(lower<vec2f(0.)) || any(upper>=size) {return 1u;}
    let center=floor(lower)+0.5;
    // Be conservative about subpixel rounding and edge ownership.
    if any(floor(lower)!=floor(upper)){return 1u;}
    if any(upper<center-0.03125)||any(lower>center+0.03125){return 0u;}
    let ab=sb-sa;
    let ac=sc-sa;
    let p=center-sa;
    let det=ab.x*ac.y-ac.x*ab.y;
    if abs(det)<0.001{return 1u;}
    let uv=vec2f(p.x*ac.y-ac.x*p.y,ab.x*p.y-p.x*ab.y)/det;
    let weights=vec3f(1.-uv.x-uv.y,uv.x,uv.y);
    let distances=weights*abs(det)/max(vec3f(length(sc-sb),length(ac),length(ab)),vec3f(1.e-6));
    if any(distances<vec3f(-0.03125)){return 0u;}
    if any(distances<vec3f(0.03125)){return 1u;}
    let perspective=weights/vec3f(a.w,b.w,c.w);
    let bary=perspective/dot(perspective,vec3f(1.));
    return cover(block*32u+lane,vec2u(center),bary,dot(weights,vec3f(pa.z,pb.z,pc.z)));
}

@compute @workgroup_size(32)
fn classify_triangles(@builtin(workgroup_id) g:vec3u,@builtin(local_invocation_index) lane:u32){
    if lane==0u {
        atomicStore(&kept_bits,0u);
        atomicStore(&sampled_bits,0u);
    }
    for(var i=lane;i<block_size(g.x);i+=32u){projected[i]=clip_vertex(g.x,i);}
    workgroupBarrier();
    let mode=visible_triangle(g.x,lane);
    if mode!=0u{atomicOr(&kept_bits,1u<<lane);}
    if mode==2u{atomicOr(&sampled_bits,1u<<lane);}
    workgroupBarrier();
    if lane==0u {masks[g.x]=BlockMask(atomicLoad(&kept_bits),atomicLoad(&sampled_bits),0u);}
}
var<workgroup> ranks:array<vec2u,64>;
@compute @workgroup_size(64)
fn prefix_triangles(@builtin(local_invocation_index) lane:u32){
    let total=block_count();
    let span=(total+63u)/64u;
    let start=span*lane;
    let end=min(start+span,total);
    var count=vec2u(0u);
    for(var i=start;i<end;i++){
        count+=vec2u(countOneBits(masks[i].kept),countOneBits(masks[i].sampled));
    }
    ranks[lane]=count;
    workgroupBarrier();
    if lane==0u {
        var sum=vec2u(0u);
        for(var i=0u;i<64u;i++){
            let n=ranks[i];ranks[i]=sum;sum+=n;
        }
        command[0]=3u*sum.x;
        command[1]=1u;
        command[2]=0u;
        command[3]=0u;
        command[4]=0u;
        command[5]=sum.x;
        command[6]=sum.y;
    }
    workgroupBarrier();
    var at=ranks[lane].x;
    for(var i=start;i<end;i++){
        masks[i].first=at;
        at+=countOneBits(masks[i].kept);
    }
}
@compute @workgroup_size(32)
fn emit_triangles(@builtin(workgroup_id) g:vec3u,@builtin(local_invocation_index) lane:u32){
    let bits=masks[g.x].kept;
    let bit=1u<<lane;
    if (bits&bit)==0u{return;}
    let base=3u*(masks[g.x].first+countOneBits(bits&(bit-1u)));
    let flag=select(0u,0x80000000u,(masks[g.x].sampled&bit)!=0u);
    for(var j=0u;j<3u;j++){elements[base+j]=flag|color_index(g.x,3u*lane+j);}
}
