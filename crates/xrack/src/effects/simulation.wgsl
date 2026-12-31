// Ordered stationary storage. Slots are partitioned by emitter and recycled
// in ascending order. A single GPU event snapshot separates simulation ticks.
struct Particle {
    data: array<vec4f, 15>,
    tag: vec4u,
    status: vec4u,
}
struct Signals {
    counters: array<atomic<u32>, 8>,
    items: array<Particle>,
}
struct Control {
    // current tick, external inputs, slot count and event capacity
    header: vec4u,
    // dt, elapsed, planar, reserved
    clock: vec4f,
    user: array<vec4f, 128>,
    births: array<vec4u, 128>,
}
struct Layer {
    slots: vec4u, // base, count, trail start and history
    position_size: vec4f,
    tint: vec4f,
    velocity_life: vec4f,
    spread: vec4f,
    gravity: vec4f,
    response: vec4f, // radius, restitution, friction, kill
    routing: vec4u, // links offset, count, allowed bounces, reserved
}
struct Route {
    ids:vec4u, // source, signal, count, attribute mask
    transfer:vec4f, // velocity factor, normal impulse, tint, reserved
}
struct System {
    // layer count, seed, collider count and field count
    header:vec4u,
    layer:array<Layer,128>,
    links:array<Route>,
}
@group(0) @binding(0) var<uniform> frame:Control;
@group(0) @binding(1) var<storage,read> config:System;
@group(0) @binding(2) var<storage,read> tables:array<u32>;
@group(0) @binding(3) var<storage,read> incoming:array<Particle>;
@group(0) @binding(4) var<storage,read_write> particles:array<Particle>;
@group(0) @binding(5) var<storage,read_write> channels:Signals;
@group(0) @binding(6) var<storage,read_write> requests:array<vec4u>;
@group(0) @binding(7) var<storage,read_write> scratch:array<u32>;
@group(0) @binding(8) var<storage,read_write> trails:array<vec4f>;

fn hash(x0:u32)->u32{
    var x=x0;
    x=(x^(x>>16u))*0x7feb352du;
    x=(x^(x>>15u))*0x846ca68bu;
    return x^(x>>16u);
}
fn random4(seed:u32)->vec4f{
    let k=0x9e3779b9u;
    let x=seed+k;
    return vec4f(vec4u(hash(seed),hash(x),hash(x+k),hash(x+k+k))>>vec4u(8u))*(1./16777216.);
}
fn spin(p:vec4f)->vec4f {
    return vec4f(cos(p.y+p.w)-sin(p.z-p.w*.7),cos(p.z+p.w*.7)-sin(p.x-p.w*.3),
        cos(p.x+p.w*.3)-sin(p.y-p.w),0.);
}
fn safe_unit(p:vec3f)->vec3f {
    let d=dot(p,p);
    return select(vec3f(0.),p*inverseSqrt(max(d,1e-12)),d>1e-12);
}

fn field_f(at:u32)->f32{return bitcast<f32>(tables[at]);}
fn field_v(at:u32)->vec3f{return vec3f(field_f(at),field_f(at+1u),field_f(at+2u));}
fn sample_field(id:u32,p:vec3f,channels_n:u32)->vec3f{
    let origin=field_v(id);
    let step=field_v(id+4u);
    let dims=vec3u(tables[id+8u],tables[id+9u],tables[id+10u]);
    let maximum=dims-1u;
    let at=clamp((p-origin)/step,vec3f(0.),vec3f(maximum));
    let base=vec3u(at);
    let t=fract(at);
    var v=vec3f(0.);
    for(var i=0u;i<8u;i++){
        let corner=vec3u(i,i>>1u,i>>2u)&vec3u(1u);
        let index=min(base+corner,maximum);
        let w=select(1.-t,t,corner!=vec3u(0u));
        let start=tables[id+11u]+(index.x+dims.x*(index.y+dims.y*index.z))*channels_n;
        var cell=vec3f(field_f(start),0.,0.);
        if channels_n==3u{cell=field_v(start);}
        v+=cell*(w.x*w.y*w.z);
    }
    if channels_n==1u{
        let delta=select(p-clamp(p,origin,origin+step*vec3f(maximum)),vec3f(0.),dims==vec3u(1u));
        v.x+=length(delta);
    }
    return v;
}
fn table_row(at:u32)->vec4f{
    return vec4f(field_v(at),field_f(at+3u));
}

fn cell_at(base:u32,d:vec3u,cell:vec3u)->vec4f{
    return table_row(base+4u*(cell.x+d.x*(cell.y+d.y*cell.z)));
}
fn read_table(id:u32,p:vec4f)->vec4f{
    let loc=16u*(config.header.z+config.header.w+id);
    let kind=tables[loc];let width=tables[loc+1u];let height=tables[loc+2u];
    let base=tables[loc+3u];
    if kind==0u{
        return vec4f(dot(table_row(base),p),dot(table_row(base+4u),p),dot(table_row(base+8u),p),dot(table_row(base+12u),p));
    }
    if kind==1u{
        let dim=vec2u(width,height);
        let xy=min(vec2u(saturate(p.xy)*vec2f(dim)),dim-vec2u(1u));
        return table_row(base+4u*(xy.x+width*xy.y));
    }

    if kind>=3u{
        let d=vec3u(width,height,tables[loc+4u]);
        if kind==3u{return table_row(base+4u*min(u32(max(0.,p.x)),d.x*d.y*d.z-1u));}
        let extent=d-vec3u(1u);
        let scaled=saturate(p.xyz)*vec3f(extent);
        if kind==4u{return cell_at(base,d,min(vec3u(scaled+vec3f(0.5)),extent));}
        let lo=vec3u(scaled);
        let hi=min(lo+vec3u(1u),extent);
        let f=fract(scaled);
        let a=mix(cell_at(base,d,lo),cell_at(base,d,vec3u(hi.x,lo.y,lo.z)),f.x);
        let b=mix(cell_at(base,d,vec3u(lo.x,hi.y,lo.z)),cell_at(base,d,vec3u(hi.xy,lo.z)),f.x);
        let c=mix(cell_at(base,d,vec3u(lo.xy,hi.z)),cell_at(base,d,vec3u(hi.x,lo.y,hi.z)),f.x);
        let e=mix(cell_at(base,d,vec3u(lo.x,hi.y,hi.z)),cell_at(base,d,hi),f.x);
        return mix(mix(a,b,f.y),mix(c,e,f.y),f.z);
    }
    return table_row(base+4u*min(u32(max(0.,p.x)),width-1u));
}
fn vector_at(i:u32,p:vec3f)->vec4f{
    return vec4f(sample_field(16u*(config.header.z+i),p,3u),0.);
}
fn scene_sdf(p:vec3f)->f32{
    var distance=1e20;
    for(var i=0u;i<config.header.z;i++){
        let base=i*16u;
        let kind=tables[base+12u];
        let a=field_v(base);
        let radius=field_f(base+3u);
        var d=0.;
        if kind==0u{d=dot(safe_unit(a),p)-radius;}
        else if kind==1u{d=length(p-a)-radius;}
        else if kind==2u{
            let q=abs(p-a)-field_v(base+4u);
            d=length(max(q,vec3f(0.)))+min(max(max(q.x,q.y),q.z),0.);
        }
        else if kind==3u{
            let axis=field_v(base+4u)-a;
            d=length(p-a-axis*clamp(dot(p-a,axis)/max(1e-20,dot(axis,axis)),0.,1.))-radius;
        }
        else if kind==6u{
            let delta=p-a;
            let oriented=vec3f(dot(delta,field_v(base+4u)),dot(delta,field_v(base+8u)),dot(delta,field_v(base+13u)));
            let q=abs(oriented)-vec3f(radius,field_f(base+7u),field_f(base+11u));
            d=length(max(q,vec3f(0.)))+min(max(max(q.x,q.y),q.z),0.);
        }
        else{d=sample_field(base,p,1u).x;}
        distance=min(distance,d);
    }
    return distance;
}
struct Hit { t:f32, n:vec3f, push:f32 }
fn cast_ray(origin:vec3f,delta:vec3f,r:f32)->Hit{
    let stride=length(delta);
    let eps=max(.0001,r*.001);
    var travel=0.;
    for(var i=0u;i<48u;i++){
        let t=travel/max(stride,1e-10);
        let p=origin+delta*t;
        let gap=scene_sdf(p)-r;
        if gap<=eps {
            let x=vec3f(eps,0.,0.);
            var n=safe_unit(vec3f(scene_sdf(p+x)-scene_sdf(p-x),
                scene_sdf(p+x.yxz)-scene_sdf(p-x.yxz),scene_sdf(p+x.yzx)-scene_sdf(p-x.yzx)));
            if dot(n,n)<.5 {n=safe_unit(-delta);}
            if dot(n,n)<.5 {n=vec3f(0.,1.,0.);}
            if gap<0. || dot(delta,n)<0. {return Hit(t,n,eps*2.-gap);}
            if stride<=eps{break;}
            travel+=eps*2.;
        }else{travel+=gap*.9;}
        if travel>stride{break;}
    }
    return Hit(-1.,vec3f(0.),0.);
}
fn move_body(input:Particle,c:Layer)->Particle{
    var p=input;
    var pos=p.data[0].xyz;
    var v=p.data[1].xyz+c.gravity.xyz*frame.clock.x;
    if frame.clock.z>0. {v.z=0.;pos.z=0.;}
    let r=c.response;
    var remain=frame.clock.x;
    if r.x>0. {
        for(var i=0u;i<4u;i++){
            let delta=v*remain;
            let contact=cast_ray(pos,delta,r.x);
            if contact.t<0.{pos+=delta;break;}
            pos+=delta*contact.t+contact.n*contact.push;
            let speed=min(dot(v,contact.n),0.);
            let bounce=select(0.,r.y,p.tag.w<c.routing.z);
            v=(v-contact.n*speed)*(1.-r.z)-contact.n*speed*bounce;
            if frame.clock.z>0.{pos.z=0.;v.z=0.;}
            p.tag.w++;
            p.data[4]=vec4f(contact.n,-speed);
            p.data[6]=vec4f(pos-contact.n*r.x,1.);
            p.status.y|=2u;
            remain*=1.-contact.t;
            if r.w>0. || remain<=1e-7 || dot(v,v)<1e-12 {break;}
        }
    }else{pos+=v*remain;}
    p.data[0]=vec4f(pos,p.data[0].w+frame.clock.x);
    p.data[1]=vec4f(v,p.data[1].w);
    return p;
}

fn issue(layer:u32,rule:u32,id:u32,n:u32,slot:ptr<function,u32>,serial:ptr<function,u32>){
    var left=n;
    let end=config.layer[layer].slots.x+min(config.layer[layer].slots.y,frame.births[layer].y);
    while left>0u && *slot<end{
        let i=*slot;
        *slot=i+1u;
        if particles[i].status.x!=0u{continue;}
        *serial+=1u;
        requests[i]=vec4u(layer+1u,*serial,rule,id);
        left--;
    }
    if left>0u{atomicAdd(&channels.counters[6],left);}
}
// One allocator per disjoint emitter range. No global free-list race and
// child order is independent of GPU invocation order.
@compute @workgroup_size(1)
fn route(@builtin(global_invocation_id) gid:vec3u){
    let i=gid.x;
    let layer=config.layer[i];
    if layer.slots.y==0u{return;}
    var first=layer.slots.x;
    var serial=scratch[i];
    issue(i,0u,0u,frame.births[i].x,&first,&serial);
    for(var j=0u;j<layer.routing.y;j++){
        let index=layer.routing.x+j;
        let rule=config.links[index];
        let ext=rule.ids.x==0xffffffffu;
        let count=select(atomicLoad(&channels.counters[4]),frame.header.y,ext);
        for(var k=0u;k<count;k++){
            var tag:vec4u;
            var status:vec4u;
            if ext{tag=incoming[k].tag;status=incoming[k].status;}
            else{tag=channels.items[k].tag;status=channels.items[k].status;}
            if tag.x==rule.ids.x && (status.y&rule.ids.y)!=0u && tag.z<8u{
                issue(i,index+1u,k,rule.ids.z,&first,&serial);
            }
        }
    }
    scratch[i]=serial;
}

fn birth(request:vec4u)->Particle{
    let i=request.x-1u;
    let c=config.layer[i];
    let seed=request.y^config.header.y^(i*0x85ebca6bu);
    var p:Particle;
    p.tag=vec4u(i,request.y,0u,0u);
    p.status=vec4u(1u,1u,0u,0u);
    let delta=(random4(seed).xyz*2.-1.)*c.spread.xyz;
    p.data[0]=vec4f(c.position_size.xyz,0.);
    p.data[1]=vec4f(c.velocity_life.xyz+delta,c.velocity_life.w);
    p.data[2]=c.tint;
    p.data[3]=vec4f(c.position_size.w,0.,0.,0.);
    if request.z>0u{
        let link=config.links[request.z-1u];
        var parent:Particle;
        if link.ids.x==0xffffffffu{parent=incoming[request.w];}
        else{parent=channels.items[request.w];}
        p.tag.z=parent.tag.z+1u;
        let center=select(parent.data[0].xyz,parent.data[6].xyz,link.ids.y==2u);
        p.data[0]+=vec4f(center,0.);
        p.data[1]+=vec4f(parent.data[1].xyz*link.transfer.x+parent.data[4].xyz*link.transfer.y,0.);
        if link.transfer.z>0.{p.data[2]*=parent.data[2];}
        for(var k=0u;k<8u;k++){if (link.ids.w&(1u<<k))!=0u{p.data[7u+k]=parent.data[7u+k];}}
        p.data[4]=parent.data[4];
        p.data[6]=parent.data[6];
    }
    p.data[5]=p.data[0];
    return p;
}
// Generated stage expressions are derived only from validated typed operations.
// XRACK_EFFECT_GRAPH

@compute @workgroup_size(64)
fn simulate(@builtin(global_invocation_id) gid:vec3u){
    let id=gid.x;
    if id>=frame.header.z{return;}
    let request=requests[id];
    requests[id]=vec4u(0u);
    var p=particles[id];
    var kill=false;
    if request.x!=0u {
        p=birth(request);
        atomicAdd(&channels.counters[1],1u);
        kill=execute(&p,0u);
    }else if p.status.x!=0u{p.status.y=0u;}
    else{particles[id].status=vec4u(0u);return;}
    let c=config.layer[p.tag.x];
    p.data[5]=p.data[0];
    if !kill{kill=execute(&p,1u);}
    if !kill{
        p=move_body(p,c);
        if (p.status.y&2u)!=0u{
            atomicAdd(&channels.counters[2],1u);
            kill=execute(&p,2u)||c.response.w>0.;
        }
    }
    if kill||p.data[0].w+1e-6>=p.data[1].w {
        if p.status.x!=0u{let unused=execute(&p,3u);}
        if p.status.x!=0u{
            p.status.y|=4u;
            atomicAdd(&channels.counters[3],1u);
        }
        p.status.x=0u;
    }
    var bad=(p.status.x==0u && (p.status.y&4u)==0u);
    for(var k=0u;k<15u;k++){
        if !all(abs(p.data[k])<=vec4f(1e7)){bad=true;}
    }
    if bad {
        p.status=vec4u(0u);atomicAdd(&channels.counters[7],1u);
    }else if p.status.x!=0u{
        atomicAdd(&channels.counters[0],1u);
        if c.slots.w>0u{
            let start=c.slots.z+(id-c.slots.x)*c.slots.w;
            trails[start+frame.header.x%c.slots.w]=vec4f(p.data[0].xyz,max(p.data[3].x,0.));
            p.status.w=min(p.status.w+1u,c.slots.w);
        }
    }
    if p.status.y!=0u{filter_payloads(&p);}
    particles[id]=p;
}

var<workgroup> counts:array<u32,64>;
@compute @workgroup_size(64)
fn local_offsets(@builtin(global_invocation_id) gid:vec3u,@builtin(local_invocation_index) lane:u32){
    let id=gid.x;
    var flag=0u;
    if id<frame.header.z {flag=select(0u,1u,particles[id].status.y!=0u);}
    counts[lane]=flag;
    workgroupBarrier();
    for(var step=1u;step<64u;step*=2u){
        let prior=counts[(lane-step)&63u];
        workgroupBarrier();
        if lane>=step{counts[lane]+=prior;}
        workgroupBarrier();
    }
    if lane==63u{scratch[128u+id/64u]=counts[63];}
    if id<frame.header.z{requests[id].y=counts[lane]-flag;}
}
@compute @workgroup_size(1)
fn block_offsets(){
    var total=0u;
    for(var i=0u;i<(frame.header.z+63u)/64u;i++){
        let n=scratch[128u+i];scratch[128u+i]=total;total+=n;
    }
    let used=min(total,frame.header.w);
    atomicStore(&channels.counters[4],used);
    atomicStore(&channels.counters[5],total-used);
}
@compute @workgroup_size(64)
fn scatter(@builtin(global_invocation_id) gid:vec3u){
    let i=gid.x;
    if i>=frame.header.z || particles[i].status.y==0u{return;}
    let output=scratch[128u+i/64u]+requests[i].y;
    if output<frame.header.w{channels.items[output]=particles[i];}
}
