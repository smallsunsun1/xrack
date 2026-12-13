// Placement rotations follow Quaternion3D.from-euler (Rz Ry Rx). Combine
// homogeneous derivatives, including their perspective terms, before dragging.
(function(root) {
    const tx = typeof module === 'undefined' ? root.sceneTransforms : require('./scene-translation');
    const radians = degrees => degrees % 360 * Math.PI / 180;
    const identity = field => field === 'scale' ? [1, 1, 1] : [0, 0, 0];

    function combine(axes, weights) {
        const sum = read => axes.reduce((acc, axis, i) => acc + read(axis) * weights[i], 0);
        return {screen_delta: [0, 1].map(i => sum(axis => axis.screen_delta[i])),
                perspective: sum(axis => axis.perspective)};
    }

    function rotationBasis(rotation) {
        const [x, y, z] = rotation.map(radians);
        const [cx, cy, cz] = [Math.cos(x), Math.cos(y), Math.cos(z)];
        const [sx, sy, sz] = [Math.sin(x), Math.sin(y), Math.sin(z)];
        return [
            [cz * cy, sz * cy, -sy],
            [cz * sy * sx - sz * cx, sz * sy * sx + cz * cx, cy * sx],
            [cz * sy * cx + sz * sx, sz * sy * cx - cz * sx, cy * cx]
        ];
    }

    function localAxes(axes, rotation, map) {
        if (!map) return rotationBasis(rotation).map(column => combine(axes, column));
        // Map Y grows downwards. The positive local Y handle points up
        // before applying the placement's roll, just like the 3D frame.
        const z = radians(rotation[2]);
        const cz = Math.cos(z), sz = Math.sin(z);
        return [combine(axes, [cz, -sz]), combine(axes, [-sz, -cz])];
    }

    function handlesFor(item, field) {
        if (!item?.handles || !item.rotation || !item.scale) return [];
        const result = [];
        for (const view of ['map', 'scene']) {
            const frame = item.handles[view];
            if (!frame) continue;
            const map = view === 'map';
            const local = localAxes(frame.axes, item.rotation, map);
            const handle = {field, view, origin: frame.origin, controls: []};
            if (field === 'scale') {
                local.forEach((axis, index) => {
                    const length = tx.scaleHandleLength(axis, 47);
                    if (length > 5) handle.controls.push({axis, index, length});
                });
            } else {
                const basis = {axes: frame.axes, rotation_axes: local};
                const occupied = [];
                for (const index of map ? [2] : [2, 1, 0]) {
                    const plane = map ? [frame.axes[0], combine(frame.axes, [0, -1])] :
                        tx.rotationPlane(basis, index, item.rotation[1], item.rotation[2]);
                    const ring = tx.rotationRing(plane, 45);
                    if (!ring) continue;
                    const angle = tx.rotationHandleAngle(ring, -Math.PI / 4, occupied);
                    occupied.push(ring.project(angle));
                    handle.controls.push({index, ring, angle});
                }
            }
            if (handle.controls.length) result.push(handle);
        }
        return result;
    }

    function dragValue(drag, delta, snap) {
        const {control, start} = drag;
        let value;
        if (control.ring) {
            const point = drag.offset.map((x, i) => x + delta[i]);
            const angle = control.ring.angle(point);
            if (angle === undefined) return;
            drag.total = tx.dragRotation(drag.angle, angle, drag.total);
            drag.angle = angle;
            value = tx.rotationValue(start, drag.total);
        } else {
            value = tx.scaleAxis(control.axis, delta, start, control.length, [0.01, 100])?.value;
        }
        if (!Number.isFinite(value)) return;
        if (snap > 0) value = Number((Math.round(value / snap) * snap).toFixed(6));
        return control.ring ? Math.max(-1e6, Math.min(1e6, value)) : Math.max(0.01, Math.min(100, value));
    }

    function endpoint(control, start, value) {
        if (control.ring) return control.ring.project(control.angle + radians(value - start));
        const {axis, length} = control;
        const magnitude = Math.hypot(...axis.screen_delta);
        const initial = length / (magnitude - length * axis.perspective);
        const distance = initial * value / start;
        const w = 1 + axis.perspective * distance;
        // The control remains usable even if an extreme value would bring
        // the end of the line through the camera plane.
        const pixels = w > 0 ? Math.min(130, magnitude * distance / w) : 130;
        return axis.screen_delta.map(v => v / magnitude * pixels);
    }

    function fieldsFor(table, id, field) {
        if (!table?.rows) return;
        const match = table.rows.find(r => r.fields.id.value === id);
        if (match) return match.fields[field].value;
        return identity(field).map(value => ({value}));
    }

    const api = {handlesFor, localAxes, endpoint, dragValue, fieldsFor, identity, rotationBasis};
    if (typeof module !== 'undefined') module.exports = api;
    else root.worldTransform = api;
})(globalThis);
