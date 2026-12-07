const assert = require('node:assert/strict');
const { test } = require('node:test');
const { PreviewGamepads } = require('./media/preview-gamepad');

function fixture() {
    const sent = [];
    const frames = new Map();
    let pads = [];
    let next = 0;
    const gamepads = new PreviewGamepads(message => sent.push(message), () => pads,
        callback => { frames.set(++next, callback); return next; },
        handle => frames.delete(handle));
    const sample = (...current) => {
        pads = current;
        const [entry] = frames;
        assert.ok(entry, 'focused preview should have a sampling frame');
        frames.delete(entry[0]);
        entry[1]();
    };
    return { gamepads, sent, frames, sample };
}

function pad(index, axes, pressed = [], mapping = 'standard') {
    return {
        index, axes, mapping, connected: true,
        buttons: Array.from({ length: 17 }, (_, i) => ({
            pressed: pressed.includes(i),
            value: i === 6 ? 0.25 : i === 7 ? 0.75 : Number(pressed.includes(i)),
        })),
    };
}

test('maps Standard Gamepad and delivers both edges under backpressure', () => {
    const { gamepads, sent, frames, sample } = fixture();
    gamepads.setTarget(41);
    assert.equal(frames.size, 0);
    gamepads.setFocused(true);
    const axes = [0.5, -0.25, 0, 1];
    sample(pad(0, axes, [8, 10, 11, 15, 7]), pad(3, axes, [], ''));
    assert.deepEqual(sent[0].input, { reset: false, samples: [{
        device: 1, connected: true, left: [0.5, -0.25], right: [0, 1],
        buttons: 512 | 64 | 128 | 8192 | 32768, triggers: [0.25, 0.75],
    }] });
    sample(pad(0, axes, [0]));
    sample(pad(0, axes));
    sample(pad(0, axes));
    assert.equal(sent.length, 1);
    gamepads.acknowledge(41, sent[0].batch);
    assert.deepEqual(sent[1].input.samples.map(sample => sample.buttons), [1, 0]);
    sample();
    gamepads.acknowledge(41, sent[1].batch);
    assert.deepEqual(sent[2].input.samples, [{ device: 1, connected: false }]);
});

test('releases on blur, ignores stale acknowledgements, and resamples on a new target', () => {
    const { gamepads, sent, frames, sample } = fixture();
    const controller = pad(2, [1, 0, 0, 0], [0]);
    gamepads.setTarget(1);
    gamepads.setFocused(true);
    sample(controller);
    gamepads.setFocused(false);
    assert.equal(frames.size, 0);
    gamepads.acknowledge(1, sent[0].batch);
    assert.deepEqual(sent[1].input, { reset: true, samples: [] });

    gamepads.setTarget(2);
    gamepads.setFocused(true);
    sample(controller);
    sample(pad(2, [1, 0, 0, 0]));
    gamepads.acknowledge(1, sent[1].batch);
    assert.equal(sent.length, 3);
    gamepads.acknowledge(2, sent[2].batch);
    assert.equal(sent[3].input.samples[0].buttons, 0);
    gamepads.setTarget(null);
    assert.equal(frames.size, 0);
});

test('resynchronizes after a long stall without unbounded buffering', () => {
    const { gamepads, sent, sample } = fixture();
    gamepads.setTarget(3);
    gamepads.setFocused(true);
    const axes = [0, 0, 0, 0];
    sample(pad(0, axes, [0]));
    for (let i = 0; i < 130; i++) sample(pad(0, axes, i % 2 ? [0] : []));
    gamepads.acknowledge(3, sent[0].batch);
    assert.equal(sent[1].input.reset, true);
    assert.ok(sent[1].input.samples.length < 5);
    assert.equal(sent[1].input.samples.at(-1).buttons, 1);
});
