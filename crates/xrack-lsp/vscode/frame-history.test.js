const assert = require('node:assert/strict');
const { test } = require('node:test');
require('./media/frame-history');

test('merge only submitted samples in the selected source generation', () => {
    const frames = xrackFrames.summarize({
        updates: [
            {frame: null, generation: 2, causes: [{kind: 'click', target: 'pending'}]},
            {frame: 5, generation: 1, causes: [{kind: 'click', target: 'old'}]},
            {frame: 5, generation: 2, cpuMicros: 25, causes: [{kind: 'click', target: 'reduce'}]},
            {frame: 5, generation: 2, cpuMicros: 75, causesTruncated: true},
        ],
        renderSamples: [
            {frame: 6, generation: 2, cpuMicros: 50},
            {frame: 5, generation: 2, cpuMicros: 80, geometryUploadBytes: 42, imageUploadBytes: 8,
             worker: {encodeSubmitUs: 150, pressureUs: 12}},
        ],
    }, 2);
    assert.deepEqual(frames.map(r => r.frame), [5, 6]);
    assert.equal(frames[0].updateUs, 100);
    assert.equal(frames[0].click, 'reduce');
    assert.equal(frames[0].workerUs, 150);
    assert.equal(frames[0].pressureUs, 12);
    assert.equal(frames[0].bytes, 50);
    assert.equal(frames[0].truncated, true);
    assert.equal(frames[1].updateUs, null);
    assert.equal(frames[1].workerUs, undefined);
});

test('link only observed reads after the most recent write', () => {
    const target = 'root.health';
    const read = {kind: 'read', target, source: 'healthText.text'};
    const write = {kind: 'write', target, before: '100', after: '90'};
    const second = {...write, before: '90', after: '80'};
    const events = [read, write, {kind: 'dirty', target, source:'paint'}, read, second, {...read, kind:'hit'}];
    assert.deepEqual(xrackFrames.links(events), [{write, binding:read.source}, {write:second, binding:read.source}]);
    assert.deepEqual(xrackFrames.links([read]), []);
});
