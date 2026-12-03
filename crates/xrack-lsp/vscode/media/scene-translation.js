(function (root) {
    const dot = ([a, b], [x, y]) => a * x + b * y;
    const rounded = value => Math.round(value * 10000) / 10000;
    const fullTurn = 2 * Math.PI;

    // Homogeneous projection gives the screen motion d*t/(1+k*t).
    function axisDistance(axis, along) {
        const denominator = 1 - along * axis.perspective;
        if (!(denominator > 0)) return undefined;
        const distance = along / denominator;
        return Number.isFinite(distance) ? distance : undefined;
    }

    function translateAxis(axis, displacement, initial, limit) {
        const delta = axis.screen_delta;
        const normSquared = dot(delta, delta);
        if (!(normSquared > 0)) return undefined;
        const offset = axisDistance(axis, dot(displacement, delta) / normSquared);
        if (offset === undefined) return undefined;
        const value = Math.max(-limit, Math.min(limit, rounded(initial + offset)));
        const distance = value - initial;
        const w = 1 + distance * axis.perspective;
        if (!(w > 0)) return undefined;
        return { value, displacement: delta.map(component => component * distance / w) };
    }

    function scaleHandleLength(axis, desiredLength) {
        const magnitude = Math.hypot(...axis.screen_delta);
        if (!(magnitude > 1e-5)) return 0;
        return axis.perspective > 0 ? Math.min(desiredLength, magnitude / axis.perspective * 0.75) : desiredLength;
    }

    function scaleAxis(axis, displacement, initial, length, [minimum, maximum]) {
        const direction = axis.screen_delta;
        const magnitude = Math.hypot(...direction);
        if (!(magnitude > 1e-5 && length > 0 && Math.abs(initial) >= minimum)) return undefined;
        const reference = axisDistance(axis, length / magnitude);
        if (!(reference > 0)) return undefined;
        const along = Math.max(0, length + dot(displacement, direction) / magnitude) / magnitude;
        const distance = axisDistance(axis, along);
        const target = distance === undefined ? maximum : Math.abs(initial) * distance / reference;
        const value = Math.sign(initial) * Math.min(maximum, Math.max(minimum, rounded(target)));
        const local = reference * value / initial;
        const handleLength = magnitude * local / (1 + local * axis.perspective);
        return { value, handleLength };
    }

    function combination(a, b, x, y) {
        return {
            screen_delta: a.screen_delta.map((value, index) => x * value + y * b.screen_delta[index]),
            perspective: x * a.perspective + y * b.perspective,
        };
    }

    function rotationPlane(transform, index, yawDegrees, rollDegrees) {
        const parent = transform.axes;
        const local = transform.rotation_axes;
        if (!local || parent.length !== 3 || local.length !== 3) return undefined;
        if (index === 0) return [local[1], local[2]];
        if (index === 2) return [parent[0], parent[1]];
        // Rz(roll) Ry(yaw) Rx(pitch). Yaw uses the parent Z axis and
        // the parent X axis rotated by roll. A literal roll is exact.
        if (Number.isFinite(rollDegrees)) {
            const roll = (rollDegrees % 360) * Math.PI / 180;
            return [parent[2], combination(parent[0], parent[1], Math.cos(roll), Math.sin(roll))];
        }
        // With a computed roll, recover its direction from the rendered X
        // axis and the sign of cos(authored yaw). At gimbal lock that X
        // projection vanishes, so the numeric field remains available.
        const [x, y] = transform.yaw_horizontal;
        const length = Math.hypot(x, y);
        if (!(length > 1e-5)) return undefined;
        const sign = Math.sign(Math.cos((yawDegrees % 360) * Math.PI / 180));
        return [parent[2], combination(parent[0], parent[1], sign * x / length, sign * y / length)];
    }

    function rotationRing(plane, desiredRadius) {
        if (!plane || !(desiredRadius > 0)) return undefined;
        const [u, v] = plane;
        const [a, c] = u.screen_delta;
        const [b, d] = v.screen_delta;
        const det = a * d - b * c;
        const gain = Math.max(Math.hypot(a, c), Math.hypot(b, d));
        if (!(Math.abs(det) > gain * gain * 0.025)) return undefined;
        const perspective = Math.hypot(u.perspective, v.perspective);
        const radius = Math.min(desiredRadius / gain, perspective > 0 ? 0.45 / perspective : Infinity);
        if (!(radius * gain > desiredRadius * 0.15)) return undefined;
        return {
            project(angle) {
                const x = radius * Math.cos(angle);
                const y = radius * Math.sin(angle);
                const w = 1 + x * u.perspective + y * v.perspective;
                return [(a * x + b * y) / w, (c * x + d * y) / w];
            },
            angle([sx, sy]) {
                const x = (d * sx - b * sy) / det;
                const y = (a * sy - c * sx) / det;
                if (!(Math.hypot(x, y) > radius * 0.1)) return undefined;
                if (!(1 - u.perspective * x - v.perspective * y > 0)) return undefined;
                const angle = Math.atan2(y, x);
                return Number.isFinite(angle) ? angle : undefined;
            },
        };
    }

    function rotationHandleAngle(ring, preferred, occupied) {
        let angle = preferred;
        let bestGap = -1;
        for (let index = 0; index < 24; index++) {
            const candidate = preferred + index * fullTurn / 24;
            const [x, y] = ring.project(candidate);
            const gap = Math.min(Math.hypot(x, y),
                ...occupied.map(([ox, oy]) => Math.hypot(x - ox, y - oy)));
            if (gap > bestGap + 1e-5) {
                bestGap = gap;
                angle = candidate;
            }
        }
        return angle;
    }

    function dragRotation(previousAngle, currentAngle, total) {
        const delta = ((currentAngle - previousAngle + Math.PI) % fullTurn + fullTurn) % fullTurn - Math.PI;
        return total + delta;
    }

    function rotationValue(initial, total) {
        return rounded(initial + total * 180 / Math.PI);
    }

    const transforms = {
        translateAxis, scaleAxis, scaleHandleLength, rotationPlane, rotationRing, rotationHandleAngle,
        dragRotation, rotationValue,
    };
    if (typeof module !== 'undefined') module.exports = transforms;
    else root.sceneTransforms = transforms;
})(globalThis);
