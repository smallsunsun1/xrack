const {appendRows, removeRow} = require('./literal-edits');
const {fields, numeric, editable, read, layout} = require('./media/clip-schedule');

function check(rows, library) {
    const result = layout(rows, library);
    if (result.error) throw Error(result.error);
}

function planClips(model, action, textAt, indentAt, eol) {
    const {segments, library} = model;
    const {index, type, values} = action;
    const rows = segments.rows.map(read);
    if (type === 'add') {
        const clip = library.clips.find(c => c.name === action.clip);
        if (!clip) throw Error('Select a clip.');
        const segment = {clip: clip.name, from: 0, to: clip.duration, speed: 1, overlap: 0};
        check([...rows, segment], library);
        const record =
            segments.kind + ' { ' + fields.map(k => k + ': ' + JSON.stringify(segment[k])).join(', ') + ' }';
        return appendRows(segments, [record], textAt, indentAt, eol);
    }
    if (!Number.isInteger(index) || !rows[index]) throw Error('Select a segment.');
    if (type === 'remove') {
        const next = rows.slice();
        next.splice(index, 1);
        const edits = removeRow(segments, segments.rows[index], textAt);
        if (index === 0 && next[0]?.overlap > 0) {
            const field = segments.rows[1].fields.overlap;
            if (!editable(field))
                throw Error('Clear the second overlap in source before deleting the first clip.');
            edits.push({...field, text: '0'});
            next[0] = {...next[0], overlap: 0};
        }
        check(next, library);
        return edits;
    }
    if (type !== 'apply') throw Error('Unknown sequence command.');
    const edits = [];
    function set(i, changes) {
        for (const [name, value] of Object.entries(changes)) {
            if (!fields.includes(name)) throw Error('Unknown segment field.');
            const field = segments.rows[i].fields[name];
            if (value === field.value) continue;
            if (!editable(field)) throw Error('Edit this expression in source.');
            if (name === 'clip' ? !library.clips.some(c => c.name === value) : !Number.isFinite(value))
                throw Error('Invalid ' + name + '.');
            rows[i][name] = value;
            edits.push({...field, text: JSON.stringify(value)});
        }
    }
    if (action.move != null) {
        if (![-1, 1].includes(action.move) || !rows[index + action.move]) throw Error('No adjacent segment.');
        const other = index + action.move;
        const a = {...rows[index]}, b = {...rows[other]};
        // Keep crossfades on their timeline boundaries when exchanging takes.
        set(index, {...b, overlap: a.overlap});
        set(other, {...a, overlap: b.overlap});
    } else
        set(index, values);
    check(rows, library);
    return edits;
}

function previewSource(text, model, _others, offsetAt) {
    if (/\bxrack-curve-|\bXrackSequenceSnapshot\b/.test(text))
        throw Error('Reserved preview identifier in source.');
    const edits = [];
    const add = (range, text) => edits.push({start: offsetAt(range.start), end: offsetAt(range.end), text});
    const {segments, id} = model;
    segments.rows.forEach(({fields}, i) => {
        for (const key of numeric) {
            const field = fields[key];
            if (editable(field))
                add(field.range,
                    'root.xrack-curve-slot == ' + i + ' ? root.xrack-curve-' + key + ' : ' + field.expected);
        }
    });
    if (segments.binding.expected === ':') add(segments.binding.range, '<-');
    add(model.insert, [
        '',
        '    private property <int> xrack-curve-slot: -1;',
        ...numeric.map(name => '    private property <float> xrack-curve-' + name + ';'),
        '    public function xrack-curve-sample(seconds:float,slot:int,a:float,b:float,c:float,d:float) -> XrackSequenceSnapshot {',
        '        root.xrack-curve-slot = slot;',
        '        root.xrack-curve-from = a; root.xrack-curve-to = b;',
        '        root.xrack-curve-speed = c; root.xrack-curve-overlap = d;',
        '        ' + id + '.seek(seconds);',
        '        let sample = ' + id + '.pose;',
        '        XrackSequenceSnapshot { duration:' + id + '.duration, time:' + id +
            '.time, left:sample.index * 1.0,',
        '            right:sample.next-index * 1.0, local:sample.time, other:sample.next-time, weight:sample.weight }',
        '    }',
        '',
    ].join('\n'));
    for (const edit of edits.sort((a, b) => b.start - a.start))
        text = text.slice(0, edit.start) + edit.text + text.slice(edit.end);
    return text +
        '\nstruct XrackSequenceSnapshot { duration:float,time:float,left:float,right:float,local:float,other:float,weight:float }\n';
}
function frame(model, {slot, time, values}) {
    if (!Array.isArray(values) || values.length !== 4 || !values.every(Number.isFinite)) return;
    if (slot >= 0) {
        const rows = model.segments.rows.map(read);
        if (!rows[slot]) return;
        numeric.forEach((name, i) => {
            if (editable(model.segments.rows[slot].fields[name])) rows[slot][name] = values[i];
        });
        check(rows, model.library);
    }
    return {type: 'curve_frame', slot, time, values};
}
module.exports = {
    planClips,
    previewSource,
    frame
};
