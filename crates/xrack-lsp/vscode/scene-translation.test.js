const test = require('node:test');
const assert = require('node:assert/strict');
const {
    translateAxis, scaleAxis, scaleHandleLength, rotationPlane, rotationRing, rotationHandleAngle,
    dragRotation, rotationValue,
} = require('./media/scene-translation');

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

test('inverts an oblique rotation ring under perspective and a mirrored basis', () => {
    const ring = rotationRing([
        { screen_delta: [-88, 16], perspective: 0.2 },
        { screen_delta: [14, 31], perspective: -0.15 },
    ], 47);
    assert.ok(ring);
    let total = 0;
    let previous = ring.angle(ring.project(0));
    for (let step = 1; step <= 12; step++) {
        const angle = step * Math.PI / 4;
        const projected = ring.project(angle);
        const recovered = ring.angle(projected);
        total = dragRotation(previous, recovered, total);
        assert.ok(Math.abs(total - angle) < 1e-12);
        previous = recovered;
    }
    assert.equal(rotationValue(15, total), 555);
    assert.equal(ring.angle([0, 0]), undefined);
});

test('keeps axis labels apart where projected rings overlap', () => {
    const ring = rotationRing([
        { screen_delta: [100, 0], perspective: 0 },
        { screen_delta: [0, 74], perspective: 0 },
    ], 47);
    const occupied = [];
    for (let axis = 0; axis < 3; axis++) {
        const point = ring.project(rotationHandleAngle(ring, 0, occupied));
        assert.ok(occupied.every(([x, y]) => Math.hypot(point[0] - x, point[1] - y) > 24));
        occupied.push(point);
    }
});

test('yaw uses the authored roll including the supplementary Euler branch', () => {
    const parent = [
        { screen_delta: [64, 10], perspective: 0.1 },
        { screen_delta: [12, -54], perspective: -0.04 },
        { screen_delta: [5, -17], perspective: 0.12 },
    ];
    const roll = 27 * Math.PI / 180;
    const yaw = 118;
    const projection = Math.cos(yaw * Math.PI / 180);
    const transform = {
        axes: parent, rotation_axes: parent,
        yaw_horizontal: [Math.cos(roll) * projection, Math.sin(roll) * projection],
    };
    const literal = rotationPlane(transform, 1, yaw, 27);
    const derived = rotationPlane(transform, 1, yaw, undefined);
    assert.deepEqual(literal[0], parent[2]);
    assert.ok(Math.abs(literal[1].perspective - derived[1].perspective) < 1e-12);
    assert.ok(literal[1].screen_delta.every((value, i) =>
        Math.abs(value - derived[1].screen_delta[i]) < 1e-12));
    assert.equal(rotationPlane({ ...transform, yaw_horizontal: [0, 0] }, 1, 90), undefined);
    assert.deepEqual(rotationPlane(transform, 0, yaw), [parent[1], parent[2]]);
    assert.deepEqual(rotationPlane(transform, 2, yaw), [parent[0], parent[1]]);
});

test('edge-on rings leave the numeric editor available', () => {
    assert.equal(rotationRing([
        { screen_delta: [50, 5], perspective: 0 },
        { screen_delta: [20, 2], perspective: 0.1 },
    ], 47), undefined);
});

test('scaling follows perspective and keeps a mirrored component on its side of zero', () => {
    const axis = { screen_delta: [42, -30], perspective: 0.22 };
    const magnitude = Math.hypot(...axis.screen_delta);
    const length = scaleHandleLength(axis, 54);
    const reference = length / (magnitude - length * axis.perspective);
    const moved = magnitude * 2 * reference / (1 + 2 * reference * axis.perspective);
    const displacement = axis.screen_delta.map(value => value * (moved - length) / magnitude);
    const result = scaleAxis(axis, displacement, -2, length, [0.0001, 200]);
    assert.equal(result.value, -4);
    assert.ok(Math.abs(result.handleLength - moved) < 1e-12);
    assert.equal(scaleAxis(axis, [-9000, 0], -2, length, [0.0001, 200]).value, -0.0001);
    assert.equal(scaleAxis(axis, [9000, -9000], -2, length, [0.0001, 200]).value, -200);
});
