// Shared by the extension and webview. Derive each preview and final edit
// from the same initial positions. The first selected root is the pivot.
(function(root) {
    const shape = typeof module === 'undefined' ? root.worldTransform : require('./world-transform');
    const basis = shape.rotationBasis;
    const dot = (v, w) => v.reduce((n, a, i) => n + a * w[i], 0);
    const apply = (cols, v) => v.map((_, i) => cols.reduce((n, c, j) => n + c[i] * v[j], 0));
    const minus = (a, b) => a.map((v, i) => v - b[i]);
    const plus = (a, b) => a.map((v, i) => v + b[i]);
    const clean = n => Math.abs(n) < 1e-9 ? 0 : Number(n.toFixed(9));
    const unchanged = (a, b) => a.every((v, i) => Math.abs(v - b[i]) < 1e-9);

    // Return the nearest equivalent Euler triple. At a pole, hold the
    // previous roll and solve for the remaining pitch.
    function angles([x, y, z], reference) {
        const cy = Math.hypot(x[0], x[1]);
        const yaw = Math.atan2(-x[2], cy) * 180 / Math.PI;
        const roll = cy > 1e-8 ? Math.atan2(x[1], x[0]) * 180 / Math.PI : reference[2];
        const pitch = cy > 1e-8 ? Math.atan2(y[2], z[2]) * 180 / Math.PI :
            Math.atan2(-z[1], y[1]) * 180 / Math.PI + Math.sign(yaw) * roll;
        const near = values => values.map((n, i) => n + 360 * Math.round((reference[i] - n) / 360));
        const first = near([pitch, yaw, roll]);
        const second = near([pitch + 180, 180 - yaw, roll + 180]);
        return (Math.hypot(...minus(first, reference)) <= Math.hypot(...minus(second, reference)) ?
            first : second).map(clean);
    }

    function selection(entry, snapshot, ids) {
        if (!Array.isArray(ids) || ids.length < 2 || ids.length > 512 || new Set(ids).size !== ids.length)
            throw Error('Select 2 to 512 different placements.');
        const roots = new Map();
        snapshot?.rows.forEach((item, index) => {
            if (item.parent < 0 && item.ticket !== '0') roots.set(item.id, {item, index});
        });
        const rows = new Map(entry.table.rows.map(row => [row.fields.id.value, row]));
        return ids.map(id => {
            const current = roots.get(id);
            const row = rows.get(id);
            if (!current || !row) throw Error('Select placements active in this room.');
            const pose = row.fields.pose.value;
            const axes = {...pose};
            for (const key of ['rotation', 'scale'])
                axes[key] = shape.fieldsFor(entry.transforms, id, key);
            const projection = pose?.space && snapshot.spaces?.[pose.space];
            return {...current, id, axes, projection, linked: Boolean(pose?.space)};
        });
    }

    function literal(member, key) {
        const list = member.axes[key];
        if (!list) throw Error(member.id + ' has no editable ' + key + '. No placements changed.');
        return list.map(x => x.value);
    }

    function original({item, index}) {
        const {ticket, center, position, rotation, scale} = item;
        return {index, ticket, center, position, rotation, scale};
    }

    function plan(members, field, values, pivot, reset = false) {
        if (!['position', 'center', 'rotation', 'scale'].includes(field) ||
            !['each', 'active'].includes(pivot)) throw Error('Invalid group operation.');
        if (reset && field !== 'rotation' && field !== 'scale') throw Error('Only rotation and scale can reset.');
        const first = members[0], start = literal(first, field);
        if (!Array.isArray(values) || values.length !== start.length || !values.every(Number.isFinite))
            throw Error('Invalid group coordinates.');
        const delta = minus(values, start);
        const active = !reset && pivot === 'active';
        const turn = active && field === 'rotation';
        const resize = active && field === 'scale';
        const from = turn && basis(start), to = turn && basis(values);
        const rotate = vector => apply(to, from.map(column => dot(column, vector)));
        const ratios = field === 'scale' && values.map((v, i) => v / start[i]);
        const ratio = resize ? ratios.find(n => Math.abs(n - 1) > 1e-9) ?? 1 : 1;
        if (resize && ratios.some(n => Math.abs(n - 1) > 1e-9 && Math.abs(n - ratio) > 1e-9))
            throw Error('Use one uniform factor about the active pivot.');
        return members.map(member => {
            const {id, item, linked, projection} = member;
            const edit = original(member);
            const changes = {};
            function write(key, next) {
                const base = literal(member, key);
                if (next.some(n => !Number.isFinite(n) || (key === 'scale' ? n < 0.01 || n > 100 : Math.abs(n) > 1e6)))
                    throw Error(id + ' would be outside the allowed ' + key + ' range. No placements changed.');
                if (!unchanged(next, base)) changes[key] = next;
            }
            if (reset) {
                edit[field] = shape.identity(field);
                write(field, edit[field]);
                return {id, changes, edit};
            }
            if (field === 'rotation') {
                edit.rotation = member === first ? values :
                    turn ? angles(basis(item.rotation).map(rotate), item.rotation) : plus(item.rotation, delta).map(clean);
                write(field, edit.rotation);
            }
            if (field === 'scale') {
                edit.scale = item.scale.map((n, i) => clean(n * (resize ? ratio : ratios[i])));
                write(field, edit.scale);
            }
            let displacement, pixels;
            if (field === 'position') displacement = delta;
            if (field === 'center') pixels = delta;
            if ((turn || resize) && member !== first) {
                const v = minus(item.position, first.item.position);
                displacement = minus(turn ? rotate(v) : v.map(n => n * ratio), v);
                if (!linked) {
                    const [x, y] = minus(item.center, first.item.center);
                    const angle = turn ? -delta[2] * Math.PI / 180 : 0;
                    const c = ratio * Math.cos(angle), s = ratio * Math.sin(angle);
                    pixels = [x * c - y * s - x, x * s + y * c - y];
                }
            }
            if (displacement && (field === 'position' || displacement.some(d => Math.abs(d) > 1e-9))) {
                const base = literal(member, 'position');
                const next = plus(base, displacement).map(clean);
                write('position', next);
                const d = minus(next, base);
                edit.position = plus(item.position, d);
                if (linked) {
                    if (!projection) throw Error('Missing map projection for ' + id);
                    edit.center = item.center.map((n, i) => n + dot(d, projection.map(axis => axis[i])));
                }
            }
            if (pixels && (field === 'center' || pixels.some(d => Math.abs(d) > 1e-9))) {
                const base = literal(member, 'center');
                const next = plus(base, pixels).map(clean);
                write('center', next);
                edit.center = plus(item.center, minus(next, base));
            }
            return {id, changes, edit};
        });
    }

    const api = {selection, original, plan, angles};
    if (typeof module !== 'undefined') module.exports = api;
    else root.worldGroup = api;
})(globalThis);
