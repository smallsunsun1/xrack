// The inverse accepts depth measured from the far plane. Reconstruct the
// far end in homogeneous space so an infinite lens never divides by zero.
fn ray_point(uv:vec2f,far_depth:f32)->vec4f{
    return vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),far_depth,1.)*u.inv;
}
fn world(uv:vec2f,z:f32)->vec3f{
    let point=ray_point(uv,select(1.-z,z,u.options.y==1.));
    return point.xyz/point.w;
}
// Alpha-tested surfaces can stand in front of the opaque BLAS. A few
// units of device-depth rounding may exceed the world-space bias at a
// distance. A real foreground occluder must pass both tests.
fn raster_occludes(raster_z:f32,z:f32,bound:f32,hit:f32,reversed:bool)->bool {
    if raster_z==select(1.,0.,reversed) {return false;}
    let gap=select(z-raster_z,raster_z-z,reversed);
    let depth_slop=2.3841858e-7*max(abs(z),abs(raster_z));
    return gap>depth_slop && bound+max(.003,bound*.0002)<hit;
}

// The footprint belongs to the visible surface. Including the tested hit
// in its radius would admit material hidden behind the foreground.
fn same_raster_surface(raster:vec3f,adjacent:vec3f,p:vec3f,geometric:vec3f)->bool {
    let pixel=adjacent-raster;
    let delta=p-raster;
    let pixel2=dot(pixel,pixel);
    let d2=dot(delta,delta);
    return d2<=max(.003*.003,4.*pixel2) || grazing_sample(delta,pixel2,geometric);
}
fn grazing_sample(delta:vec3f,pixel2:f32,geometric:vec3f)->bool {
    // A pixel-center ray and MSAA depth sample zero can be far apart
    // along a grazing floor. Test separation perpendicular to the hit
    // plane, bounded along the ray so an edge cannot reach across a room.
    let height=dot(delta,geometric);
    return dot(delta,delta)<=1024.*pixel2 && height*height<=pixel2;
}
