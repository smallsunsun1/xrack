// Every batch owns its output slice. A group-local prefix preserves source
// order without global atomics or indirect-first-instance support.
fn emit_rows(batch: Run, first: u32, lane: u32, prior: u32) -> u32 {
    let row = first + lane;
    if row < batch.rows.y && in_view(row, batch) {
        atomicOr(&visible_bits, 1u << lane);
    }
    workgroupBarrier();
    let bits = atomicLoad(&visible_bits);
    let bit = 1u << lane;
    if (bits & bit) != 0u {
        let dst = batch.rows.x + prior + countOneBits(bits & (bit - 1u));
        for (var i = 0u; i < 18u; i++) {
            compacted[dst * 18u + i] = original[row * 18u + i];
        }
    }
    return prior + countOneBits(bits);
}
fn finish_batch(batch: Run, count: u32) {
    // The first block word holds the part count on this path.
    for (var i = 0u; i < batch.first_block; i++) {
        commands[(batch.first_part + i) * 5u + 1u] = count;
    }
}
@compute @workgroup_size(32)
fn short_runs(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    let batch = runs[group.x];
    let count = emit_rows(batch, batch.rows.x, lane, 0u);
    if lane == 0u { finish_batch(batch, count); }
}
@compute @workgroup_size(32)
fn long_runs(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    let batch = runs[group.x];
    var count = 0u;
    for (var first = batch.rows.x; first < batch.rows.y; first += 32u) {
        if lane == 0u { atomicStore(&visible_bits, 0u); }
        workgroupBarrier();
        count = emit_rows(batch, first, lane, count);
        workgroupBarrier();
    }
    if lane == 0u { finish_batch(batch, count); }
}
