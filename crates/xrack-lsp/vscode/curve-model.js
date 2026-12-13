const {appendRows, removeRow} = require('./literal-edits');
const curves = ['Hold', 'Linear', 'Smooth', 'Cubic'];
const modes = ['Override', 'Additive', 'Multiply'];
const numeric = ['time', 'value', 'incoming', 'outgoing'];
const writable = field => field?.value != null && !field.comment;

function laneAt(model, lane) {
    if (lane === 'cues') return {kind: 'cue', table: model.cues};
    if (!Number.isInteger(lane) || lane < 0) return undefined;
    const mixer = lane >= model.tracks.length;
    const source = mixer ? model.mixers[lane - model.tracks.length] : model.tracks[lane];
    return source && {...source, kind: mixer ? 'layer' : 'key'};
}
function literal(model, key, value) {
    if (numeric.includes(key) || key === 'weight') {
        if (!Number.isFinite(value)) throw Error('Enter a finite number.');
        if (key === 'time' && value < 0) throw Error('Time cannot be negative.');
        if (key === 'weight' && (value < 0 || value > 1)) throw Error('Use a weight between zero and one.');
        return String(value);
    }
    if (key === 'name' && typeof value === 'string' && value.trim() && !/[\x00-\x1f]/.test(value))
        return JSON.stringify(value);
    if (key === 'curve' && model.curve && curves.includes(value)) return model.curve + '::' + value;
    if (key === 'mode' && model.blend && modes.includes(value)) return model.blend + '::' + value;
    if (key === 'enabled' && typeof value === 'boolean') return String(value);
    throw Error('Invalid ' + key + '.');
}
function changed(model, row, values, keys) {
    const edits = [];
    for (const [key, value] of Object.entries(values)) {
        const field = row.fields[key];
        if (!keys.includes(key) || !writable(field))
            throw Error('Edit ' + key + ' in source to preserve the expression.');
        if (field.value !== value) edits.push({...field, text: literal(model, key, value)});
    }
    return edits;
}
function insert(table, index, record, textAt, indentAt, eol) {
    if (table.rows.length >= 512) throw Error('The editor supports 512 records per table.');
    if (index === table.rows.length) return appendRows(table, [record], textAt, indentAt, eol);
    const start = table.rows[index].range.start;
    const previous = table.rows[index - 1]?.comma?.end;
    const location = previous ?? start;
    const gap = (previous?.line ?? table.range.start.line) !== start.line ? eol + indentAt(start.line) : ' ';
    return [{
        range: {start: location, end: location},
        expected: '',
        text: previous ? gap + record + ',' : record + ',' + gap
    }];
}
// Split a Hermite interval by evaluating the polynomial and its derivative.
// A Smooth interval has zero endpoint derivatives. Reparameterizing each
// half as Smooth would introduce a stop at the new key.
function splitSegment(a, b, at) {
    const dt = b.time - a.time;
    const t = (at - a.time) / dt;
    const s = 1 - t;
    if (!(dt > 0 && t > 0 && t < 1)) throw Error('Choose a time strictly between two keys.');
    if (a.curve === 'Hold') return {time: at, value: a.value, incoming: 0, outgoing: 0, curve: 'Hold'};
    if (a.curve === 'Linear') {
        const slope = (b.value - a.value) / dt;
        return {time: at, value: a.value * s + b.value * t, incoming: slope, outgoing: slope, curve: 'Linear'};
    }
    const m = a.curve === 'Smooth' ? 0 : a.outgoing;
    const n = a.curve === 'Smooth' ? 0 : b.incoming;
    if (![a.value, b.value, m, n].every(Number.isFinite) || !['Smooth', 'Cubic'].includes(a.curve))
        throw Error('To insert a key here, use literal endpoints and tangents.');
    const w = t * t * (3 - 2 * t);
    const value = a.value * (1 - w) + b.value * w + dt * t * s * (s * m - t * n);
    const slope = 6 * t * s * (b.value - a.value) / dt + s * (1 - 3 * t) * m + t * (3 * t - 2) * n;
    return {time: at, value, incoming: slope, outgoing: slope, curve: 'Cubic'};
}

function planCurve(model, action, textAt, indentAt, eol) {
    const {lane, index, type, values} = action;
    const item = laneAt(model, lane);
    if (!item?.table) throw Error('This table is computed. Edit it in source.');
    const {table, kind} = item;
    const rows = table.rows;
    const keys = kind === 'cue' ? ['time', 'name'] :
        kind === 'key'          ? ['time', 'value', 'curve', 'incoming', 'outgoing'] :
                                  ['weight', 'enabled', 'mode'];
    if (type === 'add' && kind !== 'layer') {
        const time = values.time;
        literal(model, 'time', time);
        const edits = [];
        let data = values;
        let at = rows.findIndex(row => row.fields.time.value > time);
        if (at < 0) at = rows.length;
        if (kind === 'key') {
            const authored =
                rows.map(row => Object.fromEntries(Object.entries(row.fields).map(([k, f]) => [k, f.value])));
            if (authored.some((r, i) => r.time === time || (i > 0 && r.time <= authored[i - 1].time)))
                throw Error('Key times must be unique and strictly increasing.');
            const a = authored[at - 1], b = authored[at];
            if (a && b) {
                if (![a.value, b.value].every(Number.isFinite))
                    throw Error('Computed keys must be edited in source.');
                data = splitSegment(a, b, time);
                if (a.curve === 'Smooth') {
                    edits.push(...changed(model, rows[at - 1], {curve: 'Cubic', outgoing: 0}, keys));
                    edits.push(...changed(model, rows[at], {incoming: 0}, keys));
                }
            } else {
                const value = rows.length ? (a ?? b).value : values.value;
                if (a?.curve === 'Cubic') edits.push(...changed(model, rows[at - 1], {outgoing: 0}, keys));
                data = {time, value, curve: 'Linear', incoming: 0, outgoing: 0};
            }
        }
        const record = table.kind + ' { ' + keys.map(k => k + ': ' + literal(model, k, data[k])).join(', ') + ' }';
        return [...edits, ...insert(table, at, record, textAt, indentAt, eol)];
    }
    if (!Number.isInteger(index) || !rows[index]) throw Error('Select a key or a layer.');
    if (type === 'remove' && kind !== 'layer') {
        if (kind === 'key' && rows.length === 1) throw Error('Keep one key to define the track.');
        return removeRow(table, rows[index], textAt);
    }
    if (type !== 'apply' || !values || typeof values !== 'object') throw Error('Invalid curve edit.');
    if (kind === 'key' && Object.hasOwn(values, 'time')) {
        const before = rows[index - 1]?.fields.time.value ?? -Infinity;
        const after = rows[index + 1]?.fields.time.value ?? Infinity;
        if (!(values.time > before && values.time < after)) throw Error('Keep this key between its neighbors.');
    }
    return changed(model, rows[index], values, keys);
}

function frame(model, {slot, time, values}) {
    if (!Array.isArray(values) || values.length !== 4 || !values.every(Number.isFinite)) return;
    if (slot >= 0) {
        const lane = laneAt(model, Math.floor(slot / 512));
        const fields = lane?.table?.rows[slot % 512]?.fields;
        if (!fields) return;
        if (lane.kind === 'layer' && (!writable(fields.weight) || values[1] < 0 || values[1] > 1)) return;
    }
    return {type: 'curve_frame', slot, time, values};
}

function previewSource(text, model, _siblings, offsetAt) {
    if (/\bxrack-curve-|\bXrackCurveSnapshot\b/.test(text))
        throw Error('A reserved curve preview name is in use.');
    const edits = [];
    const add = (range, replacement) =>
        edits.push({start: offsetAt(range.start), end: offsetAt(range.end), replacement});
    const fields = ['duration: float', 'time: float'];
    const results = ['duration: ' + model.id + '.duration', 'time: ' + model.id + '.time'];
    const lanes = [...model.tracks, ...model.mixers];
    lanes.forEach(({id, table}, lane) => {
        const field = 'track' + lane;
        fields.push(field + ': float');
        results.push(field + ': ' + id + '.value');
        if (!table) return;
        let adjusted = false;
        const mixer = lane >= model.tracks.length;
        table.rows.forEach(({fields}, index) => {
            for (const key of mixer ? ['weight'] : numeric) {
                const source = fields[key];
                if (!writable(source)) continue;
                const slot = 512 * lane + index;
                add(source.range,
                    'root.xrack-curve-slot == ' + slot + ' ? root.xrack-curve-' +
                        (key === 'weight' ? 'value' : key) + ' : ' + source.expected);
                adjusted = true;
            }
        });
        if (adjusted && table.binding.expected === ':') add(table.binding.range, '<-');
    });
    add(model.insert, [
        '',
        '    private property <int> xrack-curve-slot: -1;',
        ...numeric.map(name => '    private property <float> xrack-curve-' + name + ';'),
        '    public function xrack-curve-sample(seconds:float,slot:int,at:float,v:float,left:float,right:float) -> XrackCurveSnapshot {',
        '        root.xrack-curve-slot = slot;',
        '        root.xrack-curve-time = at; root.xrack-curve-value = v;',
        '        root.xrack-curve-incoming = left; root.xrack-curve-outgoing = right;',
        '        ' + model.id + '.seek(seconds);',
        '        XrackCurveSnapshot { ' + results.join(', ') + ' }',
        '    }',
        '',
    ].join('\n'));
    for (const edit of edits.sort((a, b) => b.start - a.start))
        text = text.slice(0, edit.start) + edit.replacement + text.slice(edit.end);
    return text + '\nstruct XrackCurveSnapshot { ' + fields.join(', ') + ' }\n';
}
module.exports = {
    frame,
    laneAt,
    planCurve,
    previewSource,
    splitSegment
};
