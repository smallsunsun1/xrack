// A seekable contact solver. Each segment starts at the last verified
// surface. The probe retrieves a candidate plane, then we solve for the
// incoming root and check the actual point on the sphere against the depth.
struct ContactHit {
    time: f32,
    normal: vec3f,
}

struct ContactMotion {
    center: vec3f,
    velocity_offset: vec3f,
}

fn arc_position(origin: vec3f, velocity: vec3f, gravity: vec3f, t: f32) -> vec3f {
    return origin + t * (velocity + .5 * gravity * t);
}

fn supports_sphere(center: vec3f, normal: vec3f, radius: f32) -> bool {
    let surface = center - normal * radius;
    let plane = contact_plane(surface);
    return dot(plane.xyz, normal) >= .75
        && abs(dot(plane, vec4f(surface, 1.))) <= max(.004, .25 * radius);
}

fn arc_steps(velocity: vec3f, gravity: vec3f, duration: f32, radius: f32) -> u32 {
    let length_bound = duration * (length(velocity) + .5 * duration * length(gravity));
    return u32(clamp(ceil(length_bound / max(.20, 3. * radius)), 1., 12.));
}

fn first_contact(origin: vec3f, velocity: vec3f, gravity: vec3f, duration: f32, radius: f32) -> ContactHit {
    let samples = arc_steps(velocity, gravity, duration, radius);
    let step = duration / f32(samples);
    var nearest = ContactHit(duration + 1., vec3f(0.));
    for (var i = 0u; i < samples; i++) {
        let time = (f32(i) + .5) * step;
        if time - step > nearest.time { break; }
        let plane = contact_plane(arc_position(origin, velocity, gravity, time));
        let n = plane.xyz;
        if dot(n, n) < .5 { continue; }
        let gap = dot(plane, vec4f(origin, 1.)) - radius;
        // A hit reconstructed with a neighboring pixel's plane may differ
        // by a few ULPs. Never attach a particle already behind a surface.
        if gap < -max(.0001, .005 * radius) { continue; }
        let start = max(gap, 0.);
        let speed = dot(velocity, n);
        let accel = dot(gravity, n);
        let discriminant = speed * speed - 2. * accel * start;
        if !(discriminant >= 0.) { continue; }
        let approach = sqrt(discriminant);
        var hit = 0.;
        if speed > 0. {
            if accel >= 0. { continue; }
            hit = -(speed + approach) / accel;
        } else if approach - speed > 1e-8 {
            hit = 2. * start / (approach - speed);
        } else if !(start == 0. && accel < 0.) {
            continue;
        }
        // A sphere born at rest on its support has a double root at
        // time zero. It must start sliding before gravity can pull it in.
        if !(hit >= 0. && hit <= duration && hit < nearest.time && abs(hit - time) <= step) { continue; }
        if supports_sphere(arc_position(origin, velocity, gravity, hit), n, radius) {
            nearest = ContactHit(hit, n);
        }
    }
    return nearest;
}

// Slide only while the surface is still present. Locate the edge inside
// the first unsupported interval before resuming free fall.
fn support_duration(origin: vec3f, velocity: vec3f, gravity: vec3f,
                    duration: f32, radius: f32, normal: vec3f) -> f32 {
    let samples = arc_steps(velocity, gravity, duration, radius);
    var lo = 0.;
    for (var i = 1u; i <= samples; i++) {
        var hi = duration * (f32(i) / f32(samples));
        if supports_sphere(arc_position(origin, velocity, gravity, hi), normal, radius) {
            lo = hi;
            continue;
        }
        for (var j = 0u; j < 7u; j++) {
            let mid = .5 * (lo + hi);
            if supports_sphere(arc_position(origin, velocity, gravity, mid), normal, radius) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        return hi;
    }
    return duration;
}

// response: collision radius, normal restitution, tangential loss, bounce count.
// A zero bounce count still permits sliding and dropping onto a lower surface.
fn contact_motion(center: vec3f, velocity: vec3f, gravity: vec3f, age: f32, response: vec4f) -> ContactMotion {
    let radius = response.x;
    if radius <= 0. || age <= 0. { return ContactMotion(center, vec3f(0.)); }
    let free_velocity = velocity + gravity * age;
    var origin = center - age * (velocity + .5 * gravity * age);
    var speed = velocity;
    var remaining = age;
    var bounces = u32(response.w);
    // At most six rebounds plus two sliding contacts, including a landing
    // after crossing an edge. All paths have a bounded reconstruction cost.
    for (var event = 0u; event < 8u && remaining > 0.; event++) {
        let hit = first_contact(origin, speed, gravity, remaining, radius);
        if hit.time > remaining {
            if event == 0u { return ContactMotion(center, vec3f(0.)); }
            break;
        }
        let n = hit.normal;
        origin = arc_position(origin, speed, gravity, hit.time);
        remaining = max(0., remaining - hit.time);
        let incoming = speed + gravity * hit.time;
        let normal_speed = dot(incoming, n);
        let reflected = max(0., -normal_speed * response.y);
        speed = (incoming - normal_speed * n) * (1. - response.z);
        // Settle rebounds whose maximum separation is below depth precision.
        let load = max(0., -dot(gravity, n));
        if bounces > 0u && reflected * reflected > 2. * load * max(.0001, .005 * radius) {
            speed += n * reflected;
            bounces--;
            continue;
        }
        if load <= 0. { continue; }
        let tangent_gravity = gravity + n * load;
        let slide = support_duration(origin, speed, tangent_gravity, remaining, radius, n);
        origin = arc_position(origin, speed, tangent_gravity, slide);
        speed += tangent_gravity * slide;
        remaining = max(0., remaining - slide);
    }
    return ContactMotion(arc_position(origin, speed, gravity, remaining),
                         speed + gravity * remaining - free_velocity);
}
