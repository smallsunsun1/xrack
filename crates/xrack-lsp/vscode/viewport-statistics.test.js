const assert = require('node:assert/strict');
const { test } = require('node:test');
require('./media/viewport-statistics.js');

test('formats per-pass commands and truncation without GPU timestamps', () => {
    const view = {
        id: 'main-view', path: [0], work: 'offscreen', outputSize: [100, 80],
        cpuRecordMicros: 120, meshDraws: 1, meshVertices: 6, renderPasses: 2,
        drawCalls: 1, drawVertexReferences: 6, computePasses: 1, computeDispatches: 4,
    };
    const report = { frame: 5, views: [view], gpuTimingSupported: false };
    assert.match(globalThis.formatViewportStatistics(report), /GPU timestamps unavailable/);
    view.commandPasses = [
        { name: 'Shadow atlas', kind: 'render', count: 2, drawCalls: 1, drawVertexReferences: 6, complete: false },
        { name: 'Particle sort', kind: 'compute', count: 1, computeDispatches: 4, complete: true },
    ];
    view.commandPassesTruncated = true;
    const text = globalThis.formatViewportStatistics(report);
    assert.match(text, /Shadow atlas · 2× render · 1 draws · 6 vertex\/index references · Native commands may be missing/);
    assert.match(text, /Particle sort · 1× compute · 4 dispatches/);
    assert.match(text, /first 128 distinct pass groups/);
});

test('displays viewport-bound assets with their allocation sizes', () => {
    const view = {
        id: 'main', path: [], work: 'offscreen', outputSize: [640, 480],
        cpuRecordMicros: 100, meshDraws: 2, meshVertices: 6,
        assets: {
            meshes: [{ label: 'Box', vertexBytes: 1152, indexBytes: 72, draws: 2 }],
            textures: [{ format: 'Rgba8Unorm', extent: [4, 4, 1], mipLevels: 1, bytes: 64, bindings: 2 }],
            truncated: true,
        },
    };
    const text = globalThis.formatViewportStatistics({ frame: 3, views: [view], gpuTimingSupported: false });
    assert.match(text, /Box · 2 draws · .*vertices · 72 B indices/);
    assert.match(text, /Rgba8Unorm · 4 × 4 × 1 · 1 mip levels · 64 B · 2 bindings/);
    assert.match(text, /up to 128 mesh and 128 texture allocations/);
});

test('selection filters CPU and GPU views by path when viewport IDs repeat', () => {
    const first = {
        id: 'view', path: [0, 0], work: 'offscreen', outputSize: [128, 96],
        cpuRecordMicros: 10, meshDraws: 1, meshVertices: 6,
    };
    const second = { ...first, path: [0, 1], outputSize: [200, 150] };
    const report = {
        frame: 2, views: [first, second], gpuTimingSupported: true,
        gpu: { frame: 1, views: [
            { ...first, gpuNanos: 21000, passes: [{ name: 'First pass', count: 1, gpuNanos: 21000 }] },
            { ...second, gpuNanos: 32000, passes: [{ name: 'Second pass', count: 1, gpuNanos: 32000 }] },
        ] },
    };
    const text = globalThis.formatViewportStatistics(report, [0, 1]);
    assert.match(text, /Selected viewport/);
    assert.match(text, /200 × 150 px/);
    assert.match(text, /Second pass/);
    assert.doesNotMatch(text, /128 × 96|First pass/);
});
