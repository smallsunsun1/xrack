// A workgroup chooses a disjoint cut. A group has one or two parents
// sharing the same decision and exactly one page containing both children.
struct Node {
    sphere: vec4f,
    links: vec4u, // parent, first child, root address or child offset, count
    metric: vec4f, // object error divided by pixel tolerance, depth, split owner, paired page + 1
}
const ABSENT = 0xffffffffu;
@group(0) @binding(1) var<storage,read> actors: array<Actor>;
@group(0) @binding(2) var<storage,read> flags: array<u32>;
@group(0) @binding(3) var<storage,read> nodes: array<Node>;
@group(0) @binding(4) var<storage,read> pages: array<u32>;
@group(0) @binding(5) var<storage,read_write> demand: array<atomic<u32>>;
@group(0) @binding(6) var<storage,read_write> pieces: array<vec4u>;
@group(0) @binding(7) var<storage,read_write> args: array<atomic<u32>>;
@group(0) @binding(8) var<uniform> prediction:vec4f;

fn cluster_radius(a:Actor,n:Node)->f32{
    return (select(a.tint.w,n.sphere.w,(frame.work.w&16u)!=0u)+frame.actor_offset.w)*a.root.w;
}
fn position(a:Actor, n:Node)->vec3f{
    if (frame.work.w&16u)==0u {return a.root.xyz+frame.actor_offset.xyz;}
    return a.root.xyz+frame.actor_offset.xyz+rotate_by(a.orientation,n.sphere.xyz*a.root.w);
}
fn outside(plane:vec4f,p:vec4f,r:f32)->bool{
    return dot(plane,p)< -length(plane.xyz)*r;
}
fn culled(a:Actor,n:Node)->bool{
    let p=vec4f(position(a,n),1.);
    let r=cluster_radius(a,n);
    let w=frame.clip[3];
    return outside(w+frame.clip[0],p,r)||outside(w-frame.clip[0],p,r)
        || outside(w+frame.clip[1],p,r)||outside(w-frame.clip[1],p,r)
        || outside(frame.clip[2],p,r)||outside(w-frame.clip[2],p,r);
}
fn priority(a:Actor,n:Node)->f32{
    let w=frame.clip[3];
    let near=dot(w,vec4f(position(a,n),1.))-length(w.xyz)*cluster_radius(a,n);
    return n.metric.x*a.root.w*frame.view.x*length(frame.clip[1].xyz)/max(near,1.e-6);
}
fn split_score(a:Actor,n:Node)->f32{
    let score=priority(a,n);
    if n.metric.w>0. {return max(score,priority(a,nodes[u32(n.metric.w)-1u]));}
    return score;
}
fn ready(page:u32)->bool{
    let peer=u32(nodes[page].metric.w);
    return pages[page]!=ABSENT && (peer==0u || pages[peer-1u]!=ABSENT);
}
// 0 outside the target cut, 1 wanted but an ancestor is pending,
// 2 eligible to draw. Metadata is always resident. Request descendants
// without waiting an extra GPU readback and upload cycle at every depth.
fn path_state(a:Actor,first:u32)->u32{
    var p=first;
    var state=2u;
    while p!=ABSENT {
        if split_score(a,nodes[p])<=1. || culled(a,nodes[p]){return 0u;}
        if !ready(p){state=1u;}
        p=nodes[p].links.x;
    }
    return state;
}
var<workgroup> missing: atomic<u32>;
var<workgroup> depths: atomic<u32>;
@compute @workgroup_size(64)
fn select_clusters(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32){
    let id=group.x;
    let a=actors[id];
    let visible=(flags[id]&0x7fffffffu)!=0u;
    let size=frame.work.x;
    for(var i=lane;i<size;i+=64u){
        let slot=id*size+i;
        pieces[slot]=vec4u(0u);
        let n=nodes[i];
        // A translated actor projects into the future translation-only
        // frustum. Speculation only writes demand, never the current cut.
        // Current split scores exceed one, so they always win atomicMax.
        if prediction.w!=0. && n.links.y!=ABSENT {
            var future=a;
            future.root=vec4f(a.root.xyz-prediction.xyz,a.root.w);
            if !culled(future,n) && path_state(future,n.links.x)!=0u {
                let priority_next=split_score(future,n);
                if priority_next>1. {
                    let owner=u32(n.metric.z);
                    let score=clamp(1.-1./priority_next,0.001,0.999);
                    atomicMax(&demand[owner],bitcast<u32>(score));
                }
            }
        }
        if !visible{continue;}
        let state=path_state(a,n.links.x);
        if state==0u{continue;}
        atomicAdd(&args[4],1u);
        if culled(a,n){atomicAdd(&args[5],1u);continue;}
        if n.links.y!=ABSENT {
            let score=split_score(a,n);
            if score>1. {
                // Positive f32 bit patterns sort in ascending numeric order.
                let owner=u32(n.metric.z);
                if owner==i {atomicMax(&demand[owner],bitcast<u32>(min(score,1.e30)));}
                if state==1u{continue;}
                if ready(owner) {atomicAdd(&args[8],1u);continue;}
                atomicStore(&missing,1u);
                atomicAdd(&demand[size+4u],1u);
            }
        }
        if state==1u{continue;}
        var base=n.links.z;
        if n.links.x!=ABSENT {base+=pages[n.links.x];}
        pieces[slot]=vec4u(id,base,n.links.w,0u);
        atomicAdd(&args[7],n.links.w/3u);
        atomicAdd(&demand[size+2u],1u);
        atomicOr(&depths,1u<<min(u32(n.metric.y),31u));
    }
    workgroupBarrier();
    if lane==0u && visible{
        atomicAdd(&demand[size],1u);
        atomicAdd(&demand[size+1u],atomicLoad(&missing));
        if countOneBits(atomicLoad(&depths))>1u{atomicAdd(&demand[size+3u],1u);}
    }
}
