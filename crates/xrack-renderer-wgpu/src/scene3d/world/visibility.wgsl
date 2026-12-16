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
        if any(cell<vec3i(0))||any(cell>=vec3i(frame.dims.xyz)){break;}
        let hit=occupancy[level*frame.cache.z+index3(vec3u(cell))];
        if hit!=0u && hit!=owner{
            let center=frame.grids[level].xyz+vec3f(cell)*frame.grids[level].w;
            if level==frame.cache.y||!inside_volume(grid_point(center,level-1u)){return true;}
        }
        let boundary=min(t.x,min(t.y,t.z));
        if boundary>=finish{break;}
        let step=t<=vec3f(boundary);
        cell+=select(vec3i(0),dir_sign,step);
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
    let margin=frame.collision.w*1.1e-6/frame.grids[0].w+0.0001;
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
    let safe=select(dir,vec3f(1.e-7),abs(dir)<vec3f(1.e-7));
    let delta=abs(1./safe);
    let cell=floor(origin+dir*1.e-6);
    var t=(cell+select(vec3f(0.),vec3f(1.),safe>vec3f(0.))-origin)/safe;
    let stride=vec3i(1,i32(frame.dims.x),i32(frame.dims.x*frame.dims.y));
    let step=select(-stride,stride,safe>vec3f(0.));
    var index=i32(index3(vec3u(cell)));
    let first=occupancy[u32(index)];
    if first!=0u && first!=owner{return true;}
    for(var j=1u;j<384u;j++){
        let boundary=min(t.x,min(t.y,t.z));
        if boundary>=1.{return false;}
        let crossed=t<=vec3f(boundary);
        let change=select(vec3i(0),step,crossed);
        index+=change.x+change.y+change.z;
        t+=select(vec3f(0.),delta,crossed);
        let hit=occupancy[u32(index)];
        if hit!=0u && hit!=owner{return true;}
    }
    return false;
}
