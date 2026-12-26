// Rest poses and tracks stay resident across frames. Absolute-time sampling
// makes pause, backward seeks and changes of simulation rate deterministic.
struct Wave { sine_phase: vec4f, cosine_speed: vec4f }
struct Track { first: Wave, second: Wave }
@group(0) @binding(1) var<storage, read> rest: array<Actor>;
@group(0) @binding(2) var<storage, read> tracks: array<Track>;
@group(0) @binding(3) var<storage, read_write> sampled: array<Actor>;
fn displacement(w: Wave) -> vec3f {
    let angle = w.sine_phase.w + w.cosine_speed.w * frame.params.x;
    return w.sine_phase.xyz * sin(angle) + w.cosine_speed.xyz * cos(angle);
}
@compute @workgroup_size(64)
fn sample_root_motion(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i >= frame.counts.x { return; }
    var actor = rest[i];
    let t = tracks[i];
    actor.root = vec4f(actor.root.xyz + displacement(t.first) + displacement(t.second), actor.root.w);
    sampled[i] = actor;
}
