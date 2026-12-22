// Voxelize dynamic emitter / blocker bounds and inject point-light energy.
// The alpha channel encodes how much energy may pass through a cell.
struct ProbeLights {
    lamps:array<Light,128>,
    origin:vec4f,
    scale:vec4f,
    cells:array<vec4u>,
}
@group(0) @binding(1) var<storage,read> lights:ProbeLights;
@group(0) @binding(2) var<storage,read> boxes:array<Block>;
@group(0) @binding(3) var<storage,read_write> injection:array<vec4f>;
@group(0) @binding(4) var<storage,read> source:array<vec4f>;
@group(0) @binding(5) var<storage,read_write> destination:array<vec4f>;
@group(0) @binding(6) var<storage,read_write> history:array<vec4f>;

fn probe_cell(gid:vec3u)->vec3u{
    return gid+((vec3u(frame.commit_low.w)>>vec3u(0u,8u,16u))&vec3u(255u));
}
@group(0) @binding(7) var<storage,read> actors:array<Actor>;
@compute @workgroup_size(4,4,4)
fn inject(@builtin(global_invocation_id) gid:vec3u){
    let p=probe_cell(gid);
    if any(p>=frame.dims.xyz){return;}
    inject_cell(p);
}
fn inject_cell(p:vec3u){
    let i=index3(p);
    let value=probe_energy(p);
    injection[i]=value;
    destination[i]=value;
}

// The direct renderer and XRS kernels use the same emitter and voxel semantics.
fn probe_energy(p:vec3u)->vec4f{
    let x=frame.volume.xyz+vec3f(p)*frame.volume.w;
    let i=index3(p);
    if frame.scene.z!=0u{
        let hit=occupancy[grid_offset()+i];
        if hit!=0u{
            var surface=vec4f(0.);
            if hit<=frame.counts.x {surface=vec4f(actors[hit-1u].material.rgb,0.);}
            // Shared voxel words encode foreign emission. A native mesh
            // (all ones) remains an opaque, non-emitting blocker.
            if (hit&0xc0000000u)==0x80000000u {
                let rgb=(vec3u(hit)>>vec3u(0u,8u,16u))&vec3u(255u);
                surface=vec4f(vec3f(rgb)*(exp2(f32((hit>>24u)&63u)-32.)/255.),0.);
            }
            return surface;
        }
    }
    var direct=vec3f(0);
    // The same conservative light bins serve surfaces and diffuse
    // probes. Clamping outside the grid is safe: attenuation still
    // checks the exact radius. Preserve source order at every density.
    var candidates=vec4u(0xffffffffu);
    if (frame.work.w&8u)!=0u {
        let dims=light_dims(lights.scale.w);
        let cell=light_cell(x,lights.origin.xyz,lights.scale.xyz,dims);
        candidates=lights.cells[light_index(cell,dims)];
    }
    for(var first=0u;first<frame.counts.z;first+=32u) {
        var mask=candidates.x;
        candidates=vec4u(candidates.yzw,0u);
        while mask!=0u {
            let l=first+firstTrailingBit(mask);
            if l>=frame.counts.z {break;}
            mask=mask&(mask-1u);
            let light=lights.lamps[l];
            let v=attenuate(light,x);
            if all(v==vec3f(0)){continue;}
            var blocked=voxel_shadow(x,light.center.xyz-x,0u);
            for(var b=0u;b<frame.counts.w;b++){
                if occludes(boxes[b],x,light.center.xyz-x){blocked=true; break;}
            }
            if !blocked {direct+=v;}
        }
    }
    var energy=direct;
    var transmission=1.;
    for(var b=0u;b<frame.counts.w;b++){
        let box=boxes[b];
        if all(x>=box.lo.xyz)&&all(x<=box.hi.xyz){
            // A solid voxel emits its own radiance and does not pass light through.
            transmission=0.;
            energy=box.emissive.rgb;
            break;
        }
    }
    return vec4f(energy,transmission);
}

@compute @workgroup_size(4,4,4)
fn propagate(@builtin(global_invocation_id) gid:vec3u){
    let p=probe_cell(gid);
    if any(p>=frame.dims.xyz){return;}
    destination[index3(p)]=bounce_cell(p,material_albedo(p));
}
fn material_albedo(p:vec3u)->vec3f{
    var albedo=vec3f(1.);
    let x=frame.volume.xyz+vec3f(p)*frame.volume.w;
    for(var b=0u;b<frame.counts.w;b++){
        let box=boxes[b];
        let d=length(x-clamp(x,box.lo.xyz,box.hi.xyz));
        if d<frame.volume.w {albedo*=box.albedo.rgb;}
    }
    return albedo;
}
fn bounce_cell(p:vec3u,albedo:vec3f)->vec4f{
    let i=index3(p);
    let initial=injection[i];
    var sum=vec3f(0.);
    for(var axis=0u;axis<3u;axis++){
        var step=vec3u(0u);
        step[axis]=1u;
        if p[axis]>0u {sum+=source[index3(p-step)].rgb;}
        if p[axis]+1u<frame.dims[axis]{sum+=source[index3(p+step)].rgb;}
    }
    // Match the coefficient and final FMA in the XRS stencil contract.
    let coefficient=initial.a*albedo*(frame.params.z/6.);
    return vec4f(fma(sum,coefficient,initial.rgb),initial.a);
}

@compute @workgroup_size(4,4,4)
fn accumulate(@builtin(global_invocation_id) gid:vec3u){
    let p=probe_cell(gid);
    if any(p>=frame.dims.xyz){return;}
    if any(p<frame.commit_low.xyz)||any(p>=frame.commit_high.xyz){return;}
    let i=index3(p);
    store_history(i,source[i]);
}
fn store_history(i:u32,incoming:vec4f){
    let next=vec4f(max(vec3f(0.),incoming.rgb-injection[i].rgb*incoming.a),incoming.a);
    let prev=history[grid_offset()+i];
    var weight=select(0.,frame.params.y,prev.w==next.w);
    if weight>0. && frame.response.w>0. {
        let delta=abs(next.rgb-prev.rgb)/max(max(next.rgb,prev.rgb),vec3f(0.01));
        let reject=smoothstep(0.12,0.75,max(delta.x,max(delta.y,delta.z)));
        weight*=1.-frame.response.w*reject;
    }
    history[grid_offset()+i]=vec4f(mix(next.rgb,prev.rgb,weight),next.w);
}
