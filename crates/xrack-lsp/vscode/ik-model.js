const {appendRows, removeRow} = require('./literal-edits');

function keyRows(rig) {
    return rig.track ? rig.keys.rows : [{fields: rig.fields, range: rig.range}];
}

function writable(field) {
    return field && field.value != null && !field.comment;
}

function coordinate(values, size) {
    if (!Array.isArray(values) || values.length !== size || !values.every(Number.isFinite))
        throw Error('Enter finite coordinates.');
    return values.map(value => Object.is(value, -0) ? 0 : value);
}

function literal(rig, name, value) {
    switch (name) {
        case 'time':
            if (!Number.isFinite(value) || value < 0) throw Error('Use a nonnegative time in seconds.');
            return String(value);
        case 'curve':
            if (!['Linear', 'Smooth', 'Hold'].includes(value)) throw Error('Choose a curve.');
            return rig.curve + '::' + value;
        case 'event':
            if (typeof value !== 'string' || /[\u0000-\u001f]/.test(value))
                throw Error('Use a single-line event name.');
            return JSON.stringify(value);
        case 'target':
            return rig.spatial ? 'Point3D.new(' + coordinate(value, 3).join(', ') + ')' :
                                 'Point2D.new(' + coordinate(value, 2).map(x => x + 'px').join(', ') + ')';
        case 'bend-direction':
            if (!rig.spatial) throw Error('Select a 3D chain.');
            return 'Vector3D.new(' + coordinate(value, 3).join(', ') + ')';
        case 'clockwise':
            if (rig.spatial || typeof value !== 'boolean') throw Error('Select a 2D chain.');
            return String(value);
        default:
            throw Error('Unknown IK field.');
    }
}

function checkOrder(times) {
    if (!times.length || times[0] !== 0 ||
        times.some((time, i) => !Number.isFinite(time) || i > 0 && time <= times[i - 1]))
        throw Error('Start at zero and keep key times strictly increasing.');
}

function insertKey(rig, values, textAt, indentAt, eol) {
    const table = rig.keys;
    const rows = table.rows;
    if (rows.length >= 512) throw Error('A timeline can contain up to 512 keys.');
    const fields = ['time', 'target', rig.spatial ? 'bend-direction' : 'clockwise', 'curve', 'event'];
    const record = table.kind + ' { ' + fields.map(k => k + ': ' + literal(rig, k, values[k])).join(', ') + ' }';
    const times = rows.map(r => r.fields.time.value);
    const next = times.findIndex(time => time >= values.time);
    times.splice(next < 0 ? times.length : next, 0, values.time);
    checkOrder(times);
    if (next < 0) return appendRows(table, [record], textAt, indentAt, eol);
    const at = rows[next].range.start;
    // Insert after the preceding record, before comments belonging to the
    // next one. Keep the list's original indentation and line endings.
    const previous = rows[next - 1]?.comma?.end;
    const location = previous ?? at;
    const newline = previous && previous.line !== at.line;
    const gap = newline ? eol + indentAt(at.line) : ' ';
    return [{
        range: {start: location, end: location},
        expected: '',
        text: previous ? gap + record + ',' : record + ', '
    }];
}

function planIK(rig, action, textAt, indentAt, eol) {
    const {type, index, values} = action;
    const rows = keyRows(rig);
    if (type === 'add' && rig.track) return insertKey(rig, values, textAt, indentAt, eol);
    if (!Number.isInteger(index) || !rows[index]) throw Error('Select an existing key.');
    const row = rows[index];
    if (type === 'remove' && rig.track) {
        if (index === 0) throw Error('Keep the first key at time zero.');
        return removeRow(rig.keys, row, textAt);
    }
    if (type !== 'apply' || !values || typeof values !== 'object') throw Error('Unknown IK edit.');
    const changes = [];
    for (const [key, value] of Object.entries(values)) {
        const field = row.fields[key];
        if (!writable(field)) throw Error('Edit this expression in source.');
        if (JSON.stringify(field.value) === JSON.stringify(value)) continue;
        if (key === 'time') checkOrder(rows.map((r, i) => i === index ? value : r.fields.time.value));
        changes.push({...field, text: literal(rig, key, value)});
    }
    return changes;
}

// Add a sampler to an isolated interpreter copy. All user expressions stay
// in the DSL and use the same solver, world transforms and mesh as the app.
// The webview cannot supply source text, offsets, identifiers or callbacks.
function previewSource(text, rig, rigs, offsetAt) {
    if (/\bxrack-ik-(?:slot|position|sample)\b|\bXrackEditorPose\b/.test(text))
        throw Error('The document already defines a reserved IK preview name.');
    const editable = [];
    const edits = [];
    const add = (location, replacement) =>
        edits.push({start: offsetAt(location.start), end: offsetAt(location.end), replacement});
    const reactive = binding => {
        if (binding?.expected === ':') add(binding.range, '<-');
    };
    keyRows(rig).forEach((row, i) => {
        for (const [j, name] of ['target', 'bend-direction'].entries()) {
            const field = row.fields[name];
            if (!writable(field)) continue;
            const old = field.preview ?? field;
            const point = !rig.spatial ?
                'Point2D.new(root.xrack-ik-position.x * 1px, root.xrack-ik-position.y * 1px)' :
                j === 0 ?
                'root.xrack-ik-position' :
                'Vector3D.new(root.xrack-ik-position.x, root.xrack-ik-position.y, root.xrack-ik-position.z)';
            const slot = i * 2 + j;
            add(old.range, 'root.xrack-ik-slot == ' + slot + ' ? ' + point + ' : ' + old.expected);
            reactive(field.binding);
            editable.push(slot);
        }
    });
    if (editable.length && rig.track) reactive(rig.keys.binding);
    const id = rig.id;
    const seeks = rigs.filter(r => r.component === rig.component && r.track && r.id && !r.error)
                      .map(r => r.id + '.seek(seconds);')
                      .join('\n        ');
    const point = name => rig.spatial ?
        id + '.' + name :
        'Point3D.new(' + id + '.' + name + '.x / 1px, ' + id + '.' + name + '.y / 1px, 0)';
    const pole = rig.spatial ?
        'Point3D.new(' + id + '.bend-direction.x, ' + id + '.bend-direction.y, ' + id + '.bend-direction.z)' :
        'Point3D.new(0,0,0)';
    const scale = rig.spatial ? '' : ' / 1px';
    add(rig.insert, [
        '', '    private property <int> xrack-ik-slot: -1;', '    private property <point3d> xrack-ik-position;',
        '    public function xrack-ik-sample(seconds:float, slot:int, position:point3d) -> XrackEditorPose {',
        '        root.xrack-ik-position = position;', '        root.xrack-ik-slot = slot;', '        ' + seeks,
        '        XrackEditorPose { anchor:' + point('anchor') + ', target:' + point('target') + ', pole:' + pole +
            ',',
        '            joint:' + point('pose.joint') + ', tip:' + point('pose.end') + ',',
        '            upper:' + id + '.upper-length' + scale + ', lower:' + id + '.lower-length' + scale + ',',
        '            valid:' + id + '.pose.valid, reached:' + id +
            '.pose.reached, clockwise:' + (rig.spatial ? 'false' : id + '.clockwise') + ' }',
        '    }', ''
    ].join('\n'));
    for (const edit of edits.sort((a, b) => b.start - a.start)) {
        text = text.slice(0, edit.start) + edit.replacement + text.slice(edit.end);
    }
    return text +
        '\nstruct XrackEditorPose { anchor:point3d, target:point3d, pole:point3d, joint:point3d, tip:point3d, upper:float, lower:float, valid:bool, reached:bool, clockwise:bool }\n';
}

module.exports = {
    keyRows,
    planIK,
    previewSource,
    writable
};
