// One workgroup per animated pose. A job identifies a compact sequence of
// world matrices, a rig, a retained page and a stable draw uniform slot.
@group(0) @binding(0) var<storage,read> frames: array<vec4u>;
@group(0) @binding(1) var<storage,read> binds: array<vec4f>;
@group(0) @binding(2) var<storage,read_write> pages: array<vec4f>;
@group(0) @binding(3) var<storage,read_write> palettes: array<vec4f>;

// Materialize each product at f32 precision before accumulating. Canonical
// zero also avoids a negative zero from reflected inverse bind matrices.
fn product(s:f32, v:vec4f) -> vec4f {
    let bits=bitcast<vec4u>(s*v);
    return bitcast<vec4f>(select(bits,vec4u(0),bits==vec4u(0x80000000u)));
}

@compute @workgroup_size(64)
fn synthesize(@builtin(workgroup_id) group:vec3u,
              @builtin(local_invocation_index) lane:u32) {
    let job=frames[group.x];
    let joints=job.y&65535u;
    let dst=(job.y>>16u)*384u;
    for(var i=lane; i<joints*3u; i+=64u) {
        if job.z==0xffffffffu {
            palettes[dst+i]=pages[job.w+i];
        } else {
            let row=bitcast<vec4f>(frames[job.x+i]);
            let b=job.z+(i/3u)*3u;
            let pose=product(row.x,binds[b])+product(row.y,binds[b+1u])
                    +product(row.z,binds[b+2u])+vec4f(0.,0.,0.,row.w);
            pages[job.w+i]=pose;
            palettes[dst+i]=pose;
        }
    }
}
