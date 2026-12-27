// The GPU samples raw glTF curves into a dense scratch buffer, resolves all
// parent transforms and packs the visible actor indices for draw_indirect.
struct Bone {
    info:vec4u,     // parent, rest transform encoding, duration bits
    rest:mat4x4f,
    inverse_bind:mat4x4f,
    tracks:array<vec4u,3>, // offset, number of keys, interpolation
}
@group(0) @binding(1) var<storage,read> actors:array<Actor>;
@group(0) @binding(2) var<storage,read> keys:array<vec4f>;
@group(0) @binding(3) var<storage,read_write> poses:array<mat3x4f>;
// Every consumer uses only xyz of the final transform. Keep the hierarchy
// in full precision and pack only after applying the inverse bind.
fn palette_rows(m:mat4x4f)->mat3x4f{
    let rows=transpose(m);
    return mat3x4f(rows[0],rows[1],rows[2]);
}
@group(0) @binding(6) var<storage,read> rig:array<Bone>;
@group(0) @binding(7) var<storage,read_write> transforms:array<mat4x4f>;
@group(0) @binding(8) var<storage,read_write> flags:array<u32>;
@group(0) @binding(9) var<storage,read> ranges:array<GeometryRange>;
// The table contains only active candidates. A collision loses reuse,
// never a pose. Elect a deterministic representative before sampling.
@group(0) @binding(10) var<storage,read_write> ownership:array<atomic<u32>>;
fn buckets(a:Actor, flag:u32)->vec2u{
    let words=bitcast<vec4u>(a.clip);
    var key=(words.x*2654435761u)^(words.y*2246822519u)^(words.z*3266489917u)^words.w;
    key=(key^(key>>16u))*2246822519u;
    // Coarse and full-rate poses use different clocks. Keep two independent
    // candidates per key, in the same bounded ownership table.
    key=key^select(0u,0x9e3779b9u,reduced(a,flag));
    let other=(key^(key>>15u))*0x85ebca6bu;
    return vec2u(2u)+vec2u(key^(key>>13u),other^(other>>16u))%vec2u(frame.scene.x);
}
fn reduced(a:Actor,flag:u32)->bool{
    return frame.work.z!=0u && (flag&0x80000000u)==0u && flag>u32(abs(a.material.w));
}
fn clock(a:Actor,flag:u32)->f32{
    if !reduced(a,flag){return frame.params.x;}
    let hz=f32(frame.work.z);
    let step=frame.params.x*hz;
    if abs(step)>16777216.{return frame.params.x;}
    return floor(step)/hz;
}
fn owns(id:u32,a:Actor,first:bool,queued:bool)->bool{
    let candidates=buckets(a,flags[id]);
    var owner=id;
    for(var k=0u;k<2u;k++){
        let winner=atomicLoad(&ownership[candidates[k]]);
        if winner==0u {continue;}
        let slot=winner-1u;
        if all(bitcast<vec4u>(actors[slot].clip)==bitcast<vec4u>(a.clip))
            && reduced(a,flags[id])==reduced(actors[slot],flags[slot]) {
            owner=slot;
            break;
        }
    }
    if first{
        atomicStore(&ownership[2u+frame.scene.x+id],owner);
        // Only elect_poses has queue storage. Keep the queue index local
        // to the owner branch even when a workgroup has inactive lanes.
        if id==owner {
            let index=atomicAdd(&ownership[0],1u);
            if queued {
                atomicStore(&ownership[2u+2u*frame.scene.x+index],id);
            }
        }else{
            atomicAdd(&ownership[1],1u);
        }
    }
    return id==owner;
}
fn outside(plane:vec4f,p:vec4f,r:f32)->bool{
    return dot(plane,p)< -r*length(plane.xyz);
}
fn rotation_mix(a:vec4f,b:vec4f,k:f32)->vec4f{
    let dest=select(b,-b,dot(a,b)<0.);
    let cosine=clamp(dot(a,dest),0.,1.);
    if cosine>0.9995{return normalize(mix(a,dest,k));}
    let angle=acos(cosine);
    return (a*sin((1.-k)*angle)+dest*sin(k*angle))/sin(angle);
}
fn curve(desc:vec4u,time:f32,initial:vec4f,rotation:bool)->vec4f{
    if desc.y==0u{return initial;}
    let stride=select(2u,4u,desc.z==2u);
    let offset=select(1u,2u,desc.z==2u);
    var a=0u;
    var b=desc.y-1u;
    if time<=keys[desc.x].x{return keys[desc.x+offset];}
    if time>=keys[desc.x+b*stride].x{return keys[desc.x+b*stride+offset];}
    while b-a>1u {
        let mid=(a+b)/2u;
        if keys[desc.x+mid*stride].x<=time{a=mid;}else{b=mid;}
    }
    let i=desc.x+a*stride;
    let j=desc.x+b*stride;
    let dt=keys[j].x-keys[i].x;
    let u=(time-keys[i].x)/max(dt,1.e-9);
    let x=keys[i+offset];
    let y=keys[j+offset];
    if desc.z==0u {return x;}
    if desc.z==2u {
        let t2=u*u;
        let t3=t2*u;
        return (2.*t3-3.*t2+1.)*x+(t3-2.*t2+u)*dt*keys[i+3u]
             + (-2.*t3+3.*t2)*y+(t3-t2)*dt*keys[j+1u];
    }
    if rotation{return rotation_mix(x,y,u);}
    return mix(x,y,u);
}
fn trs(p:vec3f,q:vec4f,s:vec3f)->mat4x4f{
    return mat4x4f(vec4f(rotate_by(q,vec3f(s.x,0.,0.)),0.),
                   vec4f(rotate_by(q,vec3f(0.,s.y,0.)),0.),
                   vec4f(rotate_by(q,vec3f(0.,0.,s.z)),0.),vec4f(p,1.));
}
fn sample_local(actor:Actor,j:u32,seconds:f32)->mat4x4f{
    let bone=rig[j];
    if bone.info.y==1u{return bone.rest;}
    let t=seconds*actor.clip.z+actor.clip.w;
    let duration=max(bitcast<f32>(bone.info.z),1.e-8);
    let time=t-floor(t/duration)*duration;
    let p=curve(bone.tracks[0],time,bone.rest[0],false);
    let q=curve(bone.tracks[1],time,bone.rest[1],true);
    let s=curve(bone.tracks[2],time,bone.rest[2],false);
    return trs(p.xyz,normalize(q),s.xyz);
}
fn cull(actor:Actor)->bool{
    let p=vec4f((actor.root.xyz + frame.actor_offset.xyz),1.);
    let r=(actor.tint.w+frame.actor_offset.w)*actor.root.w;
    let w=frame.clip[3];
    return outside(w+frame.clip[0],p,r)||outside(w-frame.clip[0],p,r)
        || outside(w+frame.clip[1],p,r)||outside(w-frame.clip[1],p,r)
        || outside(frame.clip[2],p,r)||outside(w-frame.clip[2],p,r);
}
// A visible range is stored one-based. The high bit marks a voxel
// contributor, including objects outside the main camera's frustum.
fn desired_level(id:u32)->u32{
    let a=actors[id];
    let r=a.root.w*(a.tint.w+frame.actor_offset.w);
    let previous=flags[id]&0x7fffffffu;
    var flag=0u;
    if !cull(a){
        let w=dot(frame.clip[3],vec4f((a.root.xyz + frame.actor_offset.xyz),1.));
        let projected=frame.view.x*r*length(frame.clip[1].xyz)/max(w,1.e-6);
        let base=u32(abs(a.material.w))-1u;
        var index=base;
        for(var level=base+1u;level<ranges[base].end;level++){
            var threshold=ranges[level].threshold;
            if previous>base&&previous<=ranges[base].end{
                threshold*=select(1.-frame.view.y,1.+frame.view.y,previous>level);
            }
            if projected>=threshold{break;}
            index=level;
        }
        flag=index+1u;
    }
    if frame.scene.z!=0u&&a.material.w>0.{
        for(var i=0u;i<frame.cache.x;i++){
            let p=grid_point((a.root.xyz + frame.actor_offset.xyz),i);
            let extent=r/frame.grids[i].w+0.5;
            if all(p>=vec3f(-extent))&&all(p<=vec3f(frame.dims.xyz-1u)+extent){flag|=0x80000000u;break;}
        }
    }
    return flag;
}
@compute @workgroup_size(64)
fn classify(@builtin(global_invocation_id) gid:vec3u){
    let id=gid.x;
    if id>=frame.counts.x{return;}
    let a=actors[id];
    let flag=desired_level(id);
    flags[id]=flag;
    if (frame.work.w&16u)==0u && (flag!=0u||(frame.work.w&2u)!=0u){
        let candidates=buckets(a,flag);
        atomicMax(&ownership[candidates.x],id+1u);
        if candidates.y!=candidates.x {atomicMax(&ownership[candidates.y],id+1u);}
    }
}
// Baked transforms already include hierarchy and inverse bind. Keep this
// kernel free of rig lookups, dynamic track searches and group memory.
@compute @workgroup_size(64)
fn animate(@builtin(workgroup_id) id:vec3u,@builtin(local_invocation_index) lane:u32){
    let actor=actors[id.x];
    if flags[id.x]==0u&&(frame.work.w&2u)==0u{return;}
    if !owns(id.x,actor,lane==0u,false){return;}
    sample_baked(id.x,actor,lane);
}
fn sample_baked(slot:u32,actor:Actor,lane:u32){
    let t=clock(actor,flags[slot])*actor.clip.z+actor.clip.w;
    for(var j=lane;j<frame.counts.y;j+=64u){
        let n=actor.clip.y;
        let sample=t-floor(t/n)*n;
        let a=u32(sample)%u32(n);
        let b=(a+1u)%u32(n);
        let i=2u*((u32(actor.clip.x)+a)*frame.counts.y+j);
        let k=2u*((u32(actor.clip.x)+b)*frame.counts.y+j);
        poses[slot*frame.counts.y+j]=palette_rows(trs(mix(keys[i+1u].xyz,keys[k+1u].xyz,fract(sample)),rotation_mix(keys[i],keys[k],fract(sample)),vec3f(1.)));

    }
}
// Flatten the joint table rather than allocating the maximum possible
// skeleton as shared memory for every actor. A second dispatch provides
// the global barrier required to follow parents in arbitrary node order.
@compute @workgroup_size(64)
fn animate_rig(@builtin(global_invocation_id) gid:vec3u){
    let count=frame.counts.y;
    let id=gid.x/count;
    if id>=frame.counts.x{return;}
    let actor=actors[id];
    let j=gid.x%count;
    if flags[id]==0u&&(frame.work.w&2u)==0u{return;}
    if !owns(id,actor,j==0u,false){return;}
    transforms[gid.x]=sample_local(actor,j,clock(actor,flags[id]));
}
@compute @workgroup_size(64)
fn assemble(@builtin(global_invocation_id) gid:vec3u){
    let count=frame.counts.y;
    let slot=gid.x/count;
    if slot>=frame.counts.x||(flags[slot]==0u&&(frame.work.w&2u)==0u){return;}
    if atomicLoad(&ownership[2u+frame.scene.x+slot])!=slot{return;}
    assemble_joint(slot,gid.x%count);
}
fn assemble_joint(slot:u32,j:u32){
    let count=frame.counts.y;
    let base=slot*count;
    var result=transforms[base+j];
    var parent=rig[j].info.x;
    for(var depth=0u;parent<count&&depth<count;depth++){
        result=transforms[base+parent]*result;
        parent=rig[parent].info.x;
    }
    poses[base+j]=palette_rows(result*rig[j].inverse_bind);
}

// Only streamed batches create this pipeline. Keep requested LOD separate
// from the complete level used for color, meshlet culling and picking.
@group(0) @binding(11) var<storage,read_write> geometry_demand:array<atomic<u32>>;
@compute @workgroup_size(64)
fn classify_streamed(@builtin(global_invocation_id) gid:vec3u){
    if gid.x>=frame.counts.x{return;}
    let original=desired_level(gid.x);
    let wanted=original&0x7fffffffu;
    if wanted==0u{flags[gid.x]=original;return;}
    var level=wanted-1u;
    atomicAdd(&geometry_demand[level],1u);
    let last=ranges[level].end-1u;
    while level<last && ranges[level].count==0u{level++;}
    if level!=wanted-1u {atomicAdd(&geometry_demand[frame.scene.y],1u);}
    flags[gid.x]=(original&0x80000000u)|(level+1u);
}

// Elect once per active actor. Keep the original palette addresses so every
// geometry consumer, including off-camera shadow casters, uses the same pose.
@compute @workgroup_size(64)
fn elect_poses(@builtin(global_invocation_id) gid:vec3u){
    let id=gid.x;
    if id>=frame.counts.x || (flags[id]==0u && (frame.work.w&2u)==0u) {return;}
    _ = owns(id,actors[id],true,true);
}
fn pose_owner(job:u32)->u32{
    return atomicLoad(&ownership[2u+2u*frame.scene.x+job]);
}
@compute @workgroup_size(64)
fn sample_poses(@builtin(workgroup_id) job:vec3u,@builtin(local_invocation_index) lane:u32){
    let id=pose_owner(job.x);
    sample_baked(id,actors[id],lane);
}
@compute @workgroup_size(64)
fn sample_rigs(@builtin(workgroup_id) job:vec3u,@builtin(local_invocation_index) lane:u32){
    let id=pose_owner(job.x);
    let actor=actors[id];
    let seconds=clock(actor,flags[id]);
    for(var j=lane;j<frame.counts.y;j+=64u){
        transforms[id*frame.counts.y+j]=sample_local(actor,j,seconds);
    }
}
@compute @workgroup_size(64)
fn assemble_rigs(@builtin(workgroup_id) job:vec3u,@builtin(local_invocation_index) lane:u32){
    let id=pose_owner(job.x);
    for(var j=lane;j<frame.counts.y;j+=64u){assemble_joint(id,j);}
}
