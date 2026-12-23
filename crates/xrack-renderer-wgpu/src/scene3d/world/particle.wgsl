// Persistent particles in world coordinates. Simulation and ordered
// visibility compaction precede an indirect draw into the scene depth.
struct Particle{center:vec4f,velocity:vec4f,color:vec4f}
struct Output{
    @builtin(position) clip:vec4f,
    @location(0) uv:vec2f,
    @location(1) tint:vec3f,
}
struct ForceNode { data:vec4f, extra:vec4f }
struct ParticleProgram { count:vec4u, nodes:array<ForceNode,16> }
@group(0) @binding(9) var<uniform> program:ParticleProgram;
@group(0) @binding(1) var<storage,read_write> state:array<Particle>;
@group(0) @binding(2) var<storage,read> voxels:array<u32>;
@group(0) @binding(3) var<storage,read> solids:array<Block>;
@group(0) @binding(4) var<storage,read_write> alive:array<u32>;
@group(0) @binding(5) var<storage,read_write> indirect:array<u32>;
@group(0) @binding(6) var<storage,read_write> summary:array<u32>;
fn occupied(x:vec3f)->bool{
    if frame.scene.z!=0u{
        for(var level=0u;level<frame.cache.x;level++){
            let p=grid_point(x,level);
            if inside_volume(p){
                if voxels[level*frame.cache.z+index3(cell_of(p))]!=0u{return true;}
                break;
            }
        }
    }
    for(var j=0u;j<frame.counts.w;j++){
        if all(x>=solids[j].lo.xyz)&&all(x<=solids[j].hi.xyz){return true;}
    }
    return false;
}
@compute @workgroup_size(64)
fn simulate(@builtin(global_invocation_id) id:vec3u){
    integrate_particle(id, false);
}
@compute @workgroup_size(64)
fn simulate_linear(@builtin(global_invocation_id) id:vec3u){
    integrate_particle(id, true);
}
fn integrate_particle(id:vec3u, linear:bool){
    if id.x>=frame.scene.w{return;}
    let particle=state[id.x];
    var pos=particle.center.xyz;
    var v=particle.velocity.xyz;
    var life=select(particle.velocity.w,0.,frame.collision.y>0.);
    let radius=particle.center.w;
    let dt=frame.view.z;
    for(var i=0u;i<u32(frame.view.w)&&life>0.;i++){
        life=max(0.,life-dt);
        v=(v+frame.gravity.xyz*dt)*exp(-frame.gravity.w*dt);
        for(var j=0u;j<program.count.x;j++){
            let op=program.nodes[j];
            // The linear kernel only reads precomputed wind increments and
            // drag coefficients. Preserve the authored instruction order.
            if linear {
                if op.data.w==0. { v+=op.extra.xyz; } else { v*=op.extra.z; }
                continue;
            }
            switch u32(op.data.w){
                case 0u:{v+=op.data.xyz*dt;}
                case 1u,2u:{
                    let rel=op.data.xyz-pos;
                    let distance_to_center=length(rel);
                    let falloff=max(0.,1.-distance_to_center/op.extra.y);
                    let dir=rel/max(0.0001,distance_to_center);
                    let swirl=vec3f(-dir.z,0.,dir.x);
                    v+=select(dir,swirl,op.data.w==2.)*(dt*op.extra.x*falloff);
                }
                case 3u:{v*=exp(-op.extra.x*dt);}
                case 4u:{v*=min(1.,op.extra.x/max(length(v),0.0001));}
                default:{}
            }
        }
        let parts=clamp(ceil(length(v)*dt/(0.45*frame.volume.w)),1.,32.);
        for(var segment=0u;segment<u32(parts);segment++){
            for(var axis=0u;axis<3u;axis++){
                if abs(v[axis])<0.000001{continue;}
                var probe=pos;
                let step=v[axis]*dt/parts;
                probe[axis]+=step+sign(step)*radius;
                if occupied(probe){
                    v[axis]*= -frame.collision.x;
                }else{
                    pos[axis]+=step;
                }
            }
        }
    }
    state[id.x].center=vec4f(pos,radius);
    state[id.x].velocity=vec4f(v,life);
}
var<workgroup> counts:array<u32,64>;
@compute @workgroup_size(64)
fn pack_particles(@builtin(local_invocation_index) lane:u32){
    let chunk=(frame.scene.w+63u)/64u;
    let start=lane*chunk;
    let end=min(frame.scene.w,start+chunk);
    var size=0u;
    for(var i=start;i<end;i++){if state[i].velocity.w>0.{size++;}}
    counts[lane]=size;
    workgroupBarrier();
    if lane==0u{
        var total=0u;
        for(var i=0u;i<64u;i++){
            let len=counts[i];
            counts[i]=total;
            total+=len;
        }
        summary[3]=total;
        indirect[0]=6u;
        indirect[1]=total;
        indirect[2]=0u;
        indirect[3]=0u;
    }
    workgroupBarrier();
    var dst=counts[lane];
    for(var i=start;i<end;i++){
        if state[i].velocity.w>0.{alive[dst]=i;dst++;}
    }
}
// Up to 65535 particles, 32 adjacent IDs per mask. The two arrays in
// each record are the live bit mask and its exclusive base in the output.
@group(0) @binding(10) var<storage,read_write> masks:array<vec2u>;

@compute @workgroup_size(64)
fn particle_masks(@builtin(global_invocation_id) id:vec3u) {
    let start=id.x*32u;
    if start>=frame.scene.w {return;}
    var mask=0u;
    for(var i=start;i<min(start+32u,frame.scene.w);i++){
        if state[i].velocity.w>0. {mask|=1u<<(i-start);}
    }
    masks[id.x]=vec2u(mask,0u);
}

@compute @workgroup_size(64)
fn particle_offsets(@builtin(local_invocation_index) lane:u32){
    let n=(frame.scene.w+31u)/32u;
    let chunk=(n+63u)/64u;
    let start=lane*chunk;
    let end=min(start+chunk,n);
    var local=0u;
    for(var i=start;i<end;i++){
        masks[i].y=local;
        local+=countOneBits(masks[i].x);
    }
    counts[lane]=local;
    workgroupBarrier();
    for(var stride=1u;stride<64u;stride*=2u){
        let add=select(0u, counts[lane-min(lane,stride)], lane>=stride);
        workgroupBarrier();
        counts[lane]+=add;
        workgroupBarrier();
    }
    if lane==63u {
        let total=counts[lane];
        summary[3]=total;
        indirect[0]=6u;
        indirect[1]=total;
        indirect[2]=0u;
        indirect[3]=0u;
    }
    let base=counts[lane]-local;
    for(var i=start;i<end;i++){masks[i].y+=base;}
}

@compute @workgroup_size(64)
fn scatter_particles(@builtin(global_invocation_id) id:vec3u){
    if id.x>=frame.scene.w {return;}
    let bucket=masks[id.x/32u];
    let bit=1u<<(id.x%32u);
    if (bucket.x & bit)!=0u {
        alive[bucket.y+countOneBits(bucket.x & (bit-1u))]=id.x;
    }
}
@group(0) @binding(7) var<storage,read> particles:array<Particle>;
@group(0) @binding(8) var<storage,read> indices:array<u32>;
@vertex fn particle_vertex(@builtin(vertex_index) vi:u32,@builtin(instance_index) ii:u32)->Output{
    let corners=array<vec2f,6>(vec2f(-1,-1),vec2f(1,-1),vec2f(1,1),vec2f(-1,-1),vec2f(1,1),vec2f(-1,1));
    let p=particles[indices[ii]];
    let uv=corners[vi];
    let right=normalize(frame.clip[0].xyz);
    let up=normalize(frame.clip[1].xyz);
    let x=p.center.xyz+(right*uv.x+up*uv.y)*p.center.w;
    return Output(project(x),uv,p.color.rgb);
}
@fragment fn particle_fragment(input:Output)->@location(0) vec4f{
    let r=dot(input.uv,input.uv);
    if r>1.{discard;}
    return vec4f(input.tint*(0.32+0.68*sqrt(1.-r)),1.);
}
