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
    let visible = (bits & bit) != 0u;
    if visible || (view_query.flags.x != 0u && row < batch.rows.y) {
        var dst = batch.rows.x + prior + countOneBits(bits & (bit - 1u));
        if !visible { dst = batch.rows.y - 1u - (row - dst); }
        for (var i = 0u; i < 18u; i++) {
            compacted[dst * 18u + i] = original[row * 18u + i];
        }
    }
    return prior + countOneBits(bits);
}
fn finish_batch(batch: Run, count: u32) {
    // The first block word holds the part count on this path.
    write_parts(batch, batch.first_part + batch.first_block, count);
}
@compute @workgroup_size(32)
fn short_runs(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    let batch = load_run(group.x);
    let count = emit_rows(batch, batch.rows.x, lane, 0u);
    if lane == 0u { finish_batch(batch, count); }
}
@compute @workgroup_size(32)
fn long_runs(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    let batch = load_run(group.x);
    var count = 0u;
    for (var first = batch.rows.x; first < batch.rows.y; first += 32u) {
        if lane == 0u { atomicStore(&visible_bits, 0u); }
        workgroupBarrier();
        count = emit_rows(batch, first, lane, count);
        workgroupBarrier();
    }
    if lane == 0u { finish_batch(batch, count); }
}

// Four independent masks process 128 rows in parallel. Prefixes are
// computed in source order. Hidden shadow casters occupy the reverse tail.
var<workgroup> lanes: array<atomic<u32>, 4>;
@compute @workgroup_size(128)
fn wide_runs(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    let batch = load_run(group.x);
    let word = lane >> 5u;
    let bit = 1u << (lane & 31u);
    var count = 0u;
    for (var first = batch.rows.x; first < batch.rows.y; first += 128u) {
        if lane < 4u { atomicStore(&lanes[lane], 0u); }
        workgroupBarrier();
        let row = first + lane;
        let alive = row < batch.rows.y;
        let visible = alive && in_view(row, batch);
        if visible { atomicOr(&lanes[word], bit); }
        workgroupBarrier();
        let mask = vec4u(atomicLoad(&lanes[0]), atomicLoad(&lanes[1]),
                         atomicLoad(&lanes[2]), atomicLoad(&lanes[3]));
        let sizes = countOneBits(mask);
        let sums = vec4u(0u, sizes.x, sizes.x + sizes.y, sizes.x + sizes.y + sizes.z);
        if visible || (alive && view_query.flags.x != 0u) {
            var dst = batch.rows.x + count + sums[word] + countOneBits(mask[word] & (bit - 1u));
            if !visible { dst = batch.rows.y - 1u - (row - dst); }
            for (var i = 0u; i < 18u; i++) {
                compacted[dst * 18u + i] = original[row * 18u + i];
            }
        }
        count += sums.w + sizes.w;
        workgroupBarrier();
    }
    if lane == 0u { finish_batch(batch, count); }
}
