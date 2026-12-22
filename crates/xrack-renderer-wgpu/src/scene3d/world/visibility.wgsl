// Probe centers are integer coordinates. Walk grid boundaries from the
// clipped entry of the segment and ignore the receiver's own voxels.
@group(0) @binding(11) var<storage,read> occupancy:array<u32>;
fn shadow_at(p:vec3f,ray:vec3f,owner:u32,level:u32)->bool{
    if frame.scene.z==0u{return false;}
    let origin=grid_point(p,level)+0.5;
    let dir=ray/frame.grids[level].w;
    // The next grid skips cells whose centers are inside the finer one.
    // Avoid the entire traversal when both endpoints are well inside it.
    if level>frame.cache.y {
        let a=grid_point(p,level-1u);
        let b=grid_point(p+ray,level-1u);
        let margin=frame.grids[level].w/frame.grids[level-1u].w;
        if all(min(a,b)>=vec3f(margin)) && all(max(a,b)<vec3f(frame.dims.xyz)-1.-margin){return false;}
    }
    let safe=select(dir,vec3f(1.e-7),abs(dir)<vec3f(1.e-7));
    let t0= -origin/safe;
    let t1=(vec3f(frame.dims.xyz)-origin)/safe;
    let a=min(t0,t1);
    let b=max(t0,t1);
    let start=max(0.,max(a.x,max(a.y,a.z)));
    let finish=min(1.,min(b.x,min(b.y,b.z)));
    if start>=finish{return false;}
    let delta=abs(1./safe);
    let dir_sign=select(vec3i(-1),vec3i(1),safe>vec3f(0.));
    var cell=vec3i(clamp(floor(origin+dir*(start+1.e-6)),vec3f(0.),vec3f(frame.dims.xyz-1u)));
    var t=(vec3f(cell)+select(vec3f(0.),vec3f(1.),safe>vec3f(0.))-origin)/safe;
    for(var i=0u;i<384u;i++){
        let hit=occupancy[level*frame.cache.z+index3(vec3u(cell))];
        let boundary=min(t.x,min(t.y,t.z));
        if hit!=0u && hit!=owner{
            let center=frame.grids[level].xyz+vec3f(cell)*frame.grids[level].w;
            if level==frame.cache.y||!inside_volume(grid_point(center,level-1u)){return true;}
        }
        if boundary>=finish{break;}
        let step=t<=vec3f(boundary);
        cell+=select(vec3i(0),dir_sign,step);
        // Entry is clamped. Crossing below zero also fails the unsigned
        // upper-bound test, before any memory access in the next iteration.
        if any(vec3u(cell)>=frame.dims.xyz){break;}
        t+=select(vec3f(0.),delta,step);
    }
    return false;
}

fn trace_shadow(p:vec3f,ray:vec3f,owner:u32)->bool{
    // Injection uses its own grid. Surface shading traverses the nested grids.
    let end=select(frame.cache.x,frame.cache.y+1u,owner==0u);
    for(var level=frame.cache.y;level<end;level++){
        if shadow_at(p,ray,owner,level){return true;}
    }
    return false;
}


// If every possible ray starts strictly within the same foreign solid,
// every local light is blocked. Keep edge cases on the ordinary DDA path.
fn blocked_receiver(p:vec3f,owner:u32)->bool{
    if frame.scene.z==0u {return false;}
    let origin=grid_point(p,0u)+0.5;
    if any(origin<vec3f(0.))||any(origin>=vec3f(frame.dims.xyz)){return false;}
    let d=abs(fract(origin)-0.5);
    let margin=(frame.collision.w+frame.response.z)*1.1e-6/frame.grids[0].w+0.0001;
    if any(d>=vec3f(0.5-margin)){return false;}
    let hit=occupancy[index3(vec3u(origin))];
    return hit!=0u && hit!=owner;
}

// A segment wholly inside the fine grid cannot be occluded by a coarser
// level when every possible coarse cell center stays inside its child.
fn voxel_shadow(p:vec3f,ray:vec3f,owner:u32)->bool{
    if frame.scene.z==0u{return false;}
    let origin=grid_point(p,0u)+0.5;
    let dir=ray/frame.grids[0].w;
    let finish=origin+dir;
    // Level one has twice the spacing. Its cell center can be at most
    // one fine cell away per axis. Keep a rounding margin and use the
    // clipped walk for larger worlds or additional levels.
    let guard=select(0.001,1.01,frame.cache.x>1u);
    if owner==0u || frame.cache.y!=0u || frame.cache.x>2u || any(abs(frame.grids[0].xyz)>vec3f(4096.*frame.grids[0].w))
        || any(min(origin,finish)<vec3f(guard)) || any(max(origin,finish)>vec3f(frame.dims.xyz)-guard){
        return trace_shadow(p,ray,owner);
    }
    return interior_blocked(origin,dir,owner,vec3i(1,i32(frame.dims.x),i32(frame.dims.x*frame.dims.y)));
}

fn interior_blocked(origin:vec3f,dir:vec3f,owner:u32,stride:vec3i)->bool{
    let safe=select(dir,vec3f(1.e-7),abs(dir)<vec3f(1.e-7));
    let delta=abs(1./safe);
    let cell=floor(origin+dir*1.e-6);
    var t=(cell+select(vec3f(0.),vec3f(1.),safe>vec3f(0.))-origin)/safe;
    let step=select(-stride,stride,safe>vec3f(0.));
    var index=i32(index3(vec3u(cell)));
    for(var j=0u;j<384u;j++){
        let hit=occupancy[u32(index)];
        let boundary=min(t.x,min(t.y,t.z));
        let blocked=hit!=0u && hit!=owner;
        if blocked || boundary>=1. {return blocked;}
        let crossed=t<=vec3f(boundary);
        let change=select(vec3i(0),step,crossed);
        index+=change.x+change.y+change.z;
        t+=select(vec3f(0.),delta,crossed);
    }
    return false;
}
// Check the entire emitter once. Every sample still traverses its own
// cells, including edge and corner ties. A negative result delegates to
// the clipped walk for rays straddling grids or spanning additional levels.
fn fast_disk(p:vec3f,ray:vec3f,owner:u32)->f32 {
    let origin=grid_point(p,0u)+0.5;
    let end=origin+ray/frame.grids[0].w;
    let guard=select(0.002,1.011,frame.cache.x>1u);
    let ext=guard+frame.response.z/frame.grids[0].w;
    let size=vec3f(frame.dims.xyz);
    if frame.cache.x>2u || frame.cache.y!=0u || any(abs(frame.grids[0].xyz)>vec3f(4096.*frame.grids[0].w))
        || any(min(origin-guard,end-ext)<vec3f(0.))||any(max(origin+guard,end+ext)>size){return -1.;}
    let basis=disk_axes(ray);
    let u=basis[0];
    let v=basis[1];
    let stride=vec3i(1,i32(frame.dims.x),i32(frame.dims.x*frame.dims.y));
    return 0.25*(select(1.,0.,interior_blocked(origin,(ray+u)/frame.grids[0].w,owner,stride))
        +select(1.,0.,interior_blocked(origin,(ray-u)/frame.grids[0].w,owner,stride))
        +select(1.,0.,interior_blocked(origin,(ray+v)/frame.grids[0].w,owner,stride))
        +select(1.,0.,interior_blocked(origin,(ray-v)/frame.grids[0].w,owner,stride)));
}
