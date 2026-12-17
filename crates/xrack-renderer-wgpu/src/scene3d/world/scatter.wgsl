// Each row occurs once in the packed update buffer. Its destination is
// independent of every other invocation, including across dispatch chunks.
struct Patch {
    index: u32,
    words: array<u32,20>,
}
@group(0) @binding(1) var<storage,read> patches: array<Patch>;
@group(0) @binding(2) var<storage,read_write> output_words: array<u32>;

@compute @workgroup_size(64)
fn scatter_actors(@builtin(global_invocation_id) tid: vec3u) {
    if tid.x >= arrayLength(&patches) { return; }
    let base = patches[tid.x].index * 20u;
    for (var i = 0u; i < 20u; i++) {
        output_words[base+i] = patches[tid.x].words[i];
    }
}
