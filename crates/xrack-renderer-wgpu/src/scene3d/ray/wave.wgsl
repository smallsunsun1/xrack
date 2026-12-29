// Four disjoint lists, one entry per pixel per list at most. Lane zero
// resolves active pixels, the others trace shadow, hemisphere and mirror rays.
struct Streams { count:array<atomic<u32>,4>, index:array<u32> }
struct Packet { surface:vec4f, z:f32, old_pixel:u32, change:f32, bits:u32 }
@group(0) @binding(16) var<storage,read_write> streams:Streams;
@group(0) @binding(17) var<storage,read_write> packets:array<Packet>;
// Shadows only consume distance. Keep the bit-exact float and omit
// both unused IDs. Two full hits follow the distance plane.
@group(0) @binding(18) var<storage,read_write> contacts:array<u32>;
@group(0) @binding(19) var<storage,read_write> args:array<u32,12>;
var<workgroup> counts:array<atomic<u32>,4>;
var<workgroup> starts:array<u32,4>;

fn grid_size()->vec2u {
    let step=u32(u.viewport.z);
    return (vec2u(u.viewport.xy)+step-1u)/step;
}
fn stream_at(kind:u32,offset:u32)->u32{
    let size=grid_size();
    return kind*size.x*size.y+offset;
}
@compute @workgroup_size(8,8)
fn compact(@builtin(global_invocation_id) gid:vec3u,@builtin(local_invocation_index) local:u32) {
    let r=prepare_receiver(gid);
    let key=gid.y*grid_size().x+gid.x;
    var rank:array<u32,4>;
    var bits=0u;
    if r.live {
        for (var i=0u;i<4u;i++){
            if needed(r,i){
                rank[i]=atomicAdd(&counts[i],1u);
                bits|=1u<<i;
            }
        }
        let prev=vec2u(r.old_pixel);
        let flags=bits|select(0u,16u,r.accept)|select(0u,32u,r.stable);
        packets[key]=Packet(vec4f(r.n,r.roughness),r.z,prev.x|(prev.y<<16u),r.change,flags);
    }
    workgroupBarrier();
    if local<4u{
        let n=atomicLoad(&counts[local]);
        if n>0u {starts[local]=atomicAdd(&streams.count[local],n);}
    }
    workgroupBarrier();
    if r.live {
        for(var i=0u;i<4u;i++){
            if (bits&(1u<<i))!=0u {streams.index[stream_at(i,starts[i]+rank[i])]=key;}
        }
    }
}

@compute @workgroup_size(4)
fn indirect_args(@builtin(local_invocation_index) i:u32){
    args[i*3u]=(atomicLoad(&streams.count[i])+63u)/64u;
    args[i*3u+1u]=1u;
    args[i*3u+2u]=1u;
}

fn coords(key:u32)->vec2u{
    let width=grid_size().x;
    return vec2u(key%width,key/width);
}
fn restore_receiver(key:u32)->Receiver{
    let data=packets[key];
    let step=u32(u.viewport.z);
    let pixel=vec2i(min(coords(key)*step+step/2u,vec2u(u.viewport.xy)-1u));
    let uv=(vec2f(pixel)+0.5)/u.viewport.xy;
    let p=world(uv,data.z);
    let view=normalize(p-world(uv,u.options.y));
    let bias=clamp(distance(p,world(uv+vec2f(1./u.viewport.x,0.),data.z))*0.4,0.002,0.04);
    let old_pixel=vec2i(i32(data.old_pixel&65535u),i32(data.old_pixel>>16u));
    let seed=key*3919u+u32(u.viewport.w)*7331u;
    return Receiver(pixel,seed,data.z,data.surface.xyz,data.surface.w,p+data.surface.xyz*bias,view,
        miss(0.),old_pixel,(data.bits&16u)!=0u,(data.bits&32u)!=0u,data.change,true,false,false);
}

fn trace_stream(index:u32,kind:u32) {
    if index>=atomicLoad(&streams.count[kind]){return;}
    let key=streams.index[stream_at(kind,index)];
    let hit=cast_one(restore_receiver(key),kind);
    if kind==1u {
        contacts[key]=select(0u,bitcast<u32>(hit.t),valid(hit));
        return;
    }
    let first=stream_at(select(1u,4u,kind==3u),key*3u);
    contacts[first]=bitcast<u32>(hit.t);
    contacts[first+1u]=hit.id;
    contacts[first+2u]=hit.tri;
}
fn read_contact(plane:u32,key:u32)->Hit{
    let first=stream_at(plane,key*3u);
    return Hit(bitcast<f32>(contacts[first]),contacts[first+1u],contacts[first+2u]);
}
@compute @workgroup_size(64) fn trace_sun(@builtin(global_invocation_id) gid:vec3u){trace_stream(gid.x,1u);}
@compute @workgroup_size(64) fn trace_diffuse(@builtin(global_invocation_id) gid:vec3u){trace_stream(gid.x,2u);}
@compute @workgroup_size(64) fn trace_mirror(@builtin(global_invocation_id) gid:vec3u){trace_stream(gid.x,3u);}

@compute @workgroup_size(64)
fn resolve_wave(@builtin(global_invocation_id) gid:vec3u){
    if gid.x>=atomicLoad(&streams.count[0]){return;}
    let key=streams.index[gid.x];
    let r=restore_receiver(key);
    let bits=packets[key].bits;
    var hits=ResultSet(miss(0.),miss(0.),miss(0.));
    if (bits&2u)!=0u {
        let t=bitcast<f32>(contacts[key]);
        if t>0. {hits.sun=Hit(t,0u,0u);}
    }
    if (bits&4u)!=0u {hits.diffuse=read_contact(1u,key);}
    if (bits&8u)!=0u {hits.mirror=read_contact(4u,key);}
    let base=textureLoad(source,r.pixel,0).rgb;
    let lit=shade_receiver(r,hits,base);
    accumulate(vec2i(coords(key)),r,base,lit.delta);
}
