// A cube of angular bins per light. Each record holds the first possible
// owner, the minimum distance to any owner and to a different owner, and a
// distance at which the first owner covers the entire beam. Distances are
// unsigned offsets on the face's major axis, measured in fine grid cells.
struct ShadowBounds {
    lamps:array<Light,128>,
    origin:vec4f,
    scale:vec4f,
    cells:array<vec4u>,
}
// The linked grids have identical occupied coordinates but different
// local actor IDs. Each lane keeps its own self-occlusion bounds.
struct Beam {
    first: vec4u,
    near: f32,
    second: vec4f,
    full: vec4f,
}
fn record_of(beam:Beam, lane:u32)->vec4u {
    return vec4u(beam.first[lane],bitcast<u32>(beam.near),
        bitcast<u32>(beam.second[lane]),bitcast<u32>(beam.full[lane]));
}

@compute @workgroup_size(64)
fn build_shadow_bounds(@builtin(global_invocation_id) gid:vec3u){
    let face_size=SHADOW_BINS*SHADOW_BINS;
    if gid.x>=6u*face_size || gid.y>=frame.counts.z {return;}
    let slot=8192u+gid.x+gid.y*6u*face_size;
    let lamp=bounds0.lamps[gid.y].center;
    let size=frame.dims.xyz;
    let spacing=frame.grids[0].w;
    let width=lamp.w/spacing;
    let extent=0.006+frame.response.z*0.66/spacing;
    if !(width>=0. && width<=24. && extent<0.49) || frame.cache.x>2u || frame.cache.y!=0u ||
        any(abs(frame.grids[0].xyz)>vec3f(4096.*spacing)){
        publish(slot,Beam());
        return;
    }
    var first=vec4u(0u);
    var near=1.e6;
    var second=vec4f(1.e6);
    var full=vec4f(1.e6);
    let face=gid.x/face_size;
    let axis=face/2u;
    let sign=select(-1.,1.,(face&1u)==1u);
    let uv=vec2u(gid.x%SHADOW_BINS,(gid.x/SHADOW_BINS)%SHADOW_BINS);
    let slope=vec2f(uv)*(2./f32(SHADOW_BINS))-1.;
    let lo=slope-0.0002;
    let hi=slope+2./f32(SHADOW_BINS)+0.0002;
    // A lamp outside a fine grid can still illuminate a receiver in it.
    // Walk each cascade in its own cell units and combine distances in fine
    // units. The first owner is a candidate, not necessarily the closest one.
    for(var level=0u;level<frame.cache.x;level++){
        let coord=grid_point(lamp.xyz,level)+0.5;
        let scale=frame.grids[level].w/spacing;
        let reach=width/scale+0.004;
        let pad=0.006+frame.response.z*0.66/frame.grids[level].w;
        if any(coord<vec3f(-reach-pad))||any(coord>vec3f(size)+reach+pad){continue;}
        var center=coord;
        var dims=size;
        var stride=vec3u(1u,size.x,size.x*size.y);
        if axis==0u {
            center=coord.yzx;
            dims=size.yzx;
            stride=stride.yzx;
        }else if axis==1u{
            center=coord.zxy;
            dims=size.zxy;
            stride=stride.zxy;
        }
        let start=i32(floor(center.z-sign*pad));
        // The segment to a disk sample is a convex combination of the
        // centre ray and the emitter offset. Its deviation never exceeds pad.
        // Do not stop the outer cascade at a previous hit until its next
        // slab cannot improve any receiver's alternate-owner bound.
        for(var k=0;k<28;k++){
            let plane=start+k*i32(sign);
            let dz=(f32(plane)+0.5-center.z)*sign;
            let a=max(0.,dz-0.5-pad);
            let b=min(reach,dz+0.5+pad);
            if b<0. {continue;}
            if a>b || all(second<=vec4f(a*scale)) {break;}
            if plane<0 || plane>=i32(dims.z){continue;}
            let low=vec2i(max(vec2f(0.),floor(center.xy+min(lo*a,lo*b)-pad)));
            let high=vec2i(min(vec2f(dims.xy-1u),floor(center.xy+max(hi*a,hi*b)+pad)));
            for(var y=low.y;y<=high.y;y++){
                for(var x=low.x;x<=high.x;x++){
                    let cell=vec3u(u32(x),u32(y),u32(plane));
                    let index=level*frame.cache.z+dot(cell,stride);
                    let primary=occluders0[index];
                    if primary==0u {continue;}
                    // Apply exactly the same overlap rule as shadow_at.
                    // Swizzle back before testing the coarse cell center.
                    if level!=0u {
                        var pos=cell;
                        if axis==0u{pos=cell.zxy;}else if axis==1u{pos=cell.yzx;}
                        let world=frame.grids[level].xyz+vec3f(pos)*frame.grids[level].w;
                        if inside_volume(grid_point(world,level-1u)){continue;}
                    }
                    let owner=owners(index,primary);
                    if first.x==0u {first=owner;}
                    near=min(near,a*scale);
                    second=select(second,min(second,vec4f(a*scale)),first!=owner);
                    // Only classify an entire beam as blocked when its padded
                    // cross section is strictly inside one occupied voxel.
                    let q=max(0.002,dz);
                    let lower=vec2f(cell.xy);
                    if abs(q-dz)<0.499-pad && all(center.xy+lo*q>lower+pad) && all(center.xy+hi*q<lower+1.-pad) {
                        full=select(full,min(full,vec4f((q+0.004)*scale)),owner==first);
                    }
                }
            }
        }
    }
    publish(slot,Beam(first,near,second,full));
}
