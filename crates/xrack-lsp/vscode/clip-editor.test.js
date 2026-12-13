const assert = require('node:assert/strict');
const {test} = require('node:test');
const {layout, read} = require('./media/clip-schedule');
const {planClips, previewSource, frame} = require('./clip-model');
const {transaction} = require('./literal-edits');
function project() {
    const library = {
        clips: [
            {name: 'Leap', duration: 2, cues: [{name: 'hit', time: 1}]},
            {name: 'Roll', duration: 2, cues: [{name: 'first', time: 0.1}, {name: 'last', time: 1}]}
        ]
    };
    let text = '// 🪐\r\n';
    const offset = p => text.indexOf('\n') + 1 + p.character;
    const at = () => ({line: 1, character: text.length - text.indexOf('\n') - 1});
    function field(expected, value) {
        const start = at();
        text += expected;
        return {range: {start, end: at()}, expected, value};
    }
    const binding = field(':');
    const start = at();
    text += ' [';
    function row(clip, from, to, overlap) {
        const start = at();
        text += 'Part { clip: ';
        const fields = {clip: field(JSON.stringify(clip), clip)};
        for (const [key, value] of Object.entries({from, to, speed: 1, overlap})) {
            text += ', ' + key + ': ';
            fields[key] = field(String(value), value);
        }
        text += ' }';
        const range = {start, end: at()};
        const comma = field(',').range;
        text += ' /* keep */ ';
        return {range, fields, comma};
    }
    const rows = [row('Leap', 0, 2, 0), row('Roll', 0.25, 1.75, 0.5), row('Leap', 2, 0, 0.5)];
    const close = at();
    text += '];';
    const segments = {kind: 'Part', rows, binding, range: {start, end: at()}, end: {start: close, end: close}};
    const model = {library, id: 'film', segments, insert: {start: at(), end: at()}};
    const apply = action => {
        const edits = planClips(
            model, action, range => text.slice(offset(range.start), offset(range.end)), () => '', '\r\n');
        const {forward, reverse} = transaction(edits.map(e => ({...e, offset: offset(e.range.start)})));
        function splice(doc, changes) {
            for (const e of changes.slice().reverse()) {
                assert.equal(doc.slice(e.offset, e.offset + e.expected.length), e.expected);
                doc = doc.slice(0, e.offset) + e.text + doc.slice(e.offset + e.expected.length);
            }
            return doc;
        }
        const out = splice(text, forward);
        assert.equal(splice(out, reverse), text);
        return out;
    };
    return {rows, library, model, apply, text, offset};
}
test('trim, overlap, reversal and cue positions share sequence coordinates', () => {
    const {rows, library} = project();
    const plan = layout(rows.map(read), library);
    assert.equal(plan.duration, 4.5);
    assert.deepEqual(plan.spans.map(s => [s.start, s.end]), [[0, 2], [1.5, 3], [2.5, 4.5]]);
    assert.deepEqual(plan.spans.flatMap(s => s.markers.map(c => c.at)), [1, 2.25, 3.5]);
    assert(plan.spans[2].reverse);
});
test('one trim never mutates a second reference and rejects triple blends', () => {
    const {apply, rows, text} = project();
    const edit = values => apply({type: 'apply', index: 1, values});
    assert.throws(() => edit({speed: 2}), /Overlap/);
    assert.throws(() => edit({to: 9}), /source times/);
    assert.throws(() => edit({clip: 'Other'}), /Invalid/);
    assert.throws(() => edit({speed: 0}), /positive/);
    assert.equal(edit({overlap: 0.25}), text.replace('overlap: 0.5', 'overlap: 0.25'));
    rows[1].fields.to.comment = true;
    assert.throws(() => edit({to: 1.8}), /expression/);
});
test('reorder, append and removal retain aliases, boundary overlaps and comments', () => {
    const {apply} = project();
    const moved = apply({type: 'apply', index: 1, move: -1});
    assert.match(moved, /Part \{ clip: "Roll", from: 0.25, to: 1.75, speed: 1, overlap: 0 \}/);
    assert.equal(moved.split('/* keep */').length, 4);
    const removed = apply({type: 'remove', index: 0});
    assert.equal(removed.split('Part {').length, 3);
    assert.match(removed, /clip: "Roll".+?overlap: 0 \}/);
    assert.match(
        apply({type: 'add', clip: 'Roll'}), /Part \{ clip: "Roll", from: 0, to: 2, speed: 1, overlap: 0 \}/);
});
test('instrumentation uses numeric overrides and the original scene clock', () => {
    const {model, text, offset} = project();
    const scene = previewSource(text, model, [], offset);
    assert.match(scene, /film.seek\(seconds\)/);
    assert.match(scene, /xrack-curve-slot == 2/);
    const sample = {time: 1.5, slot: 1, values: [0.25, 1.75, 1, 0.25]};
    assert.equal(frame(model, sample).type, 'curve_frame');
    assert.throws(() => frame(model, {...sample, values: [0.25, 1.75, 1, 1.8]}), /Overlap/);
    assert.equal(frame(model, {...sample, slot: 4}), undefined);
});
