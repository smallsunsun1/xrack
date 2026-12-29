// The center sample must be on a visible opaque surface. Favor the
// same side of a depth discontinuity when reconstructing its tangent.
fn contact_slope(z:f32, low:f32, high:f32, clear:f32)->f32 {
    if low==clear {return select(high-z,0.,high==clear);}
    if high==clear {return z-low;}
    return select(high-z,z-low,abs(z-low)<abs(high-z));
}

fn contact_plane(center:vec3f)->vec4f {
    let clip=trail_clip(center);
    if !(clip.w>1e-6) {return vec4f(0.);}
    let uv=clip.xy/clip.w*vec2f(.5,-.5)+.5;
    if any(uv<vec2f(0.)) || any(uv>=vec2f(1.)) {return vec4f(0.);}
    let viewport=intersection_projection.viewport;
    let width=u32(viewport.x);
    let size=vec2u(width,u32(round(1./viewport.w)));
    let pixel=min(vec2u(uv*vec2f(size)),size-1u);
    let index=pixel.y*width+pixel.x;
    let z=opaque_particle_depth[index];
    if z==viewport.y {return vec4f(0.);}
    let lo=select(pixel-1u,pixel,pixel==vec2u(0u));
    let hi=min(pixel+1u,size-1u);
    let dx=contact_slope(z,opaque_particle_depth[pixel.y*width+lo.x],
        opaque_particle_depth[pixel.y*width+hi.x],viewport.y);
    let dy=contact_slope(z,opaque_particle_depth[lo.y*width+pixel.x],
        opaque_particle_depth[hi.y*width+pixel.x],viewport.y);
    // Device depth is affine across a projected plane. Pull its
    // homogeneous equation back to world space, also for reverse Z.
    let slope=vec2f(dx,dy)*vec2f(.5,-.5)*vec2f(size);
    let at=(vec2f(pixel)+.5)*viewport.zw*vec2f(2.,-2.)+vec2f(-1.,1.);
    let plane=view.clip_z-slope.x*view.clip_x-slope.y*view.clip_y-(z-dot(at,slope))*view.clip_w;
    let len2=dot(plane.xyz,plane.xyz);
    if !(len2>1e-20 && len2<1e20) {return vec4f(0.);}
    return plane*(select(1.,-1.,viewport.y>.5)*inverseSqrt(len2));
}

// Search for a visible piece of the trajectory, including sparks whose
// unconstrained endpoint has passed the far edge of a platform. Solve the
// crossing time analytically and verify the reconstructed contact against
// the surface there. No simulation history or CPU readback is required.
fn contact_position(center:vec3f,velocity:vec3f,gravity:vec3f,age:f32,response:vec2f)->vec3f {
    if response.x<=0. || age<=0. {return center;}
    let origin=center-age*(velocity+.5*gravity*age);
    let travel=age*(length(velocity)+.5*age*length(gravity));
    let samples=u32(clamp(ceil(travel/max(.20,3.*response.x)),1.,12.));
    let step=age/f32(samples);
    for (var i=0u;i<samples;i++) {
        let time=(f32(i)+.5)*step;
        let probe=origin+time*(velocity+.5*gravity*time);
        let plane=contact_plane(probe);
        let n=plane.xyz;
        if dot(n,n)<.5 {continue;}
        let start=dot(plane,vec4f(origin,1.))-response.x;
        if start<0. {continue;}
        let speed=dot(velocity,n);
        let accel=dot(gravity,n);
        let discriminant=speed*speed-2.*accel*start;
        if !(discriminant>0.) {continue;}
        let approach=sqrt(discriminant);
        // Select a stable root even for an initially ascending particle.
        var hit=0.;
        if speed>0. {
            if accel>=0. {continue;}
            hit=-(speed+approach)/accel;
        }else if approach-speed>1e-8 {
            hit=2.*start/(approach-speed);
        }else{continue;}
        if !(hit>=0. && hit<=age && abs(hit-time)<=step) {continue;}
        let contact=origin+hit*(velocity+.5*gravity*hit)-n*response.x;
        let check=contact_plane(contact);
        if dot(check.xyz,n)<.75 || abs(dot(check,vec4f(contact,1.)))>max(.004,.25*response.x) {continue;}
        let lift=(1.+response.y)*approach*(age-hit);
        let gap=dot(plane,vec4f(center,1.))-response.x;
        // A second impact settles at the contact radius.
        return center+n*max(lift,-gap);
    }
    return center;
}
