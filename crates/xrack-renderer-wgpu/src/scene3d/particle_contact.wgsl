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

fn emitter_motion(emitter: Emitter, center: vec3f, velocity: vec3f, age: f32) -> ContactMotion {
    return contact_motion(center, velocity, emitter.gravity.xyz, age,
                          vec4f(emitter.interaction.xy, emitter.contact.xy));
}

fn contact_sprite(source: ParticleCenter) -> ParticleCenter {
    let emitter = source.particle.emitter;
    let motion = emitter_motion(emitter, source.center, source.start_velocity, source.age);
    var moved = source;
    moved.center = motion.center;
    moved.velocity_offset += select(motion.velocity_offset, -motion.velocity_offset, reversed_life(emitter));
    return moved;
}
