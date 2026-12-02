const test = require('node:test');
const assert = require('node:assert/strict');
const { translateAxis, transformAxis } = require('./media/scene-translation');

test('projects a drag along the painted axis, including rotated parents', () => {
    const axis = { screen_delta: [0, -24], perspective: 0 };
    assert.deepEqual(translateAxis(axis, [65, -36], 3.5, 200), {
        value: 5,
        displacement: [0, -36],
    });
});

test('inverts perspective projection in both directions', () => {
    const axis = { screen_delta: [16, 12], perspective: 0.1 };
    for (const offset of [-2, 3]) {
        const screen = axis.screen_delta.map(delta => delta * offset / (1 + 0.1 * offset));
        const translated = translateAxis(axis, screen, 4, 200);
        assert.equal(translated.value, 4 + offset);
        assert.deepEqual(translated.displacement, screen);
    }
});

test('clamps to the authored position range and rejects singular drags', () => {
    assert.equal(translateAxis({ screen_delta: [10, 0], perspective: 0 }, [90, 0], 198, 200).value, 200);
    assert.equal(translateAxis({ screen_delta: [10, 0], perspective: 0.2 }, [60, 0], 0, 200), undefined);
    assert.equal(translateAxis({ screen_delta: [0, 0], perspective: 0 }, [60, 0], 0, 200), undefined);
});

test('rotation handle maps tangent motion to degrees', () => {
    const axis = { screen_delta: [0, 4], perspective: 0 };
    assert.equal(transformAxis('rotate', axis, [120, 25], 15, 200).value, 35);
    assert.equal(transformAxis('rotate', axis, [120, -25], 15, 200).value, -5);
});

test('scaling preserves a mirrored axis and never crosses zero', () => {
    const axis = { screen_delta: [8, 0], perspective: 0 };
    assert.equal(transformAxis('scale', axis, [54 * Math.log(2), 70], -2, 200).value, -4);
    assert.equal(transformAxis('scale', axis, [-9000, 0], -2, 200).value, -0.001);
});
