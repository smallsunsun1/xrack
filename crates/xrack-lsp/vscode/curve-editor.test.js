const assert = require('node:assert/strict');
const {test} = require('node:test');
const {planCurve, splitSegment, frame, previewSource} = require('./curve-model');

function fixture() {
    let text = '// 🎛️\r\n';
    const offset = p => text.indexOf('\n') + 1 + p.character;
    const at = () => ({line: 1, character: text.length - text.indexOf('\n') - 1});
    const token = (expected, value) => {
        const start = at();
        text += expected;
        return {expected, value, range: {start, end: at()}};
    };
    function table(kind, entries) {
        const binding = token(':');
        const start = at();
        text += '[';
        const rows = entries.map(item => {
            const start = at();
            text += kind + ' { ';
            const fields = {};
            for (const [k, v] of Object.entries(item)) {
                text += k + ': ';
                fields[k] = token(...v);
                text += ', ';
            }
            text += '}';
            const range = {start, end: at()};
            const comma = token(',').range;
            text += ' /* preserve */ ';
            return {range, comma, fields};
        });
        const close = at();
        text += '];';
        return {kind, binding, range: {start, end: at()}, end: {start: close, end: close}, rows};
    }
    text += 'keys';
    const keys = table('K', [
        {
            time: ['0', 0],
            value: ['0', 0],
            incoming: ['0', 0],
            outgoing: ['3', 3],
            curve: ['Ease::Smooth', 'Smooth']
        },
        {
            time: ['2', 2],
            value: ['2.00', 2],
            incoming: ['-1', -1],
            outgoing: ['8', 8],
            curve: ['Ease::Linear', 'Linear']
        },
    ]);
    text += 'layers';
    const layers = table('L', [{
                             name: ['"gust"', 'gust'],
                             value: ['wind.value', null],
                             enabled: ['root.gusts', null],
                             weight: ['0.25', 0.25],
                             mode: ['Blend::Additive', 'Additive']
                         }]);
    text += 'cues';
    const cues = table('Cue', [{time: ['2', 2], name: ['"stop"', 'stop']}]);
    const model = {
        id: 'clock',
        curve: 'Ease',
        blend: 'Blend',
        insert: {start: at(), end: at()},
        tracks: [{id: 'wind', table: keys}],
        mixers: [{id: 'altitude', table: layers}],
        cues
    };
    const apply = action => {
        const edits =
            planCurve(model, action, span => text.slice(offset(span.start), offset(span.end)), () => '', '\r\n');
        let next = text;
        for (const {range, expected, text: code} of edits.sort(
                 (a, b) => offset(b.range.start) - offset(a.range.start))) {
            const start = offset(range.start), end = offset(range.end);
            assert.equal(next.slice(start, end), expected);
            next = next.slice(0, start) + code + next.slice(end);
        }
        return next;
    };
    return {text, model, keys, layers, apply, offset};
}

test('inserting a key preserves the entire Hermite segment and derivative in seconds', () => {
    for (const curve of ['Cubic', 'Linear', 'Hold', 'Smooth']) {
        const a = {time: 0.12, value: -3, curve, outgoing: 3.75}, b = {time: 4.3, value: 2.6, incoming: -1.3};
        const mid = splitSegment(a, b, 1.2);
        const left = curve === 'Smooth' ? {...a, curve: 'Cubic', outgoing: 0} : a;
        const right = curve === 'Smooth' ? {...b, incoming: 0} : b;
        for (let i = 1; i < 99; i++) {
            const t = a.time + (b.time - a.time) * i / 100;
            const direct = splitSegment(a, b, t);
            const split = t < 1.2 ? splitSegment(left, mid, t) : splitSegment(mid, right, t);
            assert(Math.abs(direct.value - split.value) < 1e-11);
            assert(Math.abs(direct.outgoing - split.outgoing) < 1e-11);
        }
    }
});

test('a smooth split promotes only the adjacent spans and retains aliases and comments', () => {
    const {apply, keys} = fixture();
    const inserted = apply({type: 'add', lane: 0, values: {time: 1}});
    assert.match(inserted, /time: 1, value: 1, curve: Ease::Cubic, incoming: 1.5, outgoing: 1.5/);
    assert.match(inserted, /value: 2.00, incoming: 0, outgoing: 8, curve: Ease::Linear/);
    assert.equal(inserted.split('/* preserve */').length, 5);
    keys.rows[0].fields.outgoing.comment = true;
    assert.throws(() => apply({type: 'add', lane: 0, values: {time: 1}}), /source/);
    assert.throws(() => apply({type: 'add', lane: 0, values: {time: 2}}), /unique/);
});

test('signed slopes, layer edits and quoted markers remain scoped to the typed table', () => {
    const {text, apply} = fixture();
    const edit = (lane, values) => apply({type: 'apply', index: 0, lane, values});
    assert.equal(edit(0, {outgoing: -2}), text.replace('outgoing: 3', 'outgoing: -2'));
    assert.equal(edit(1, {weight: 0.7}), text.replace('weight: 0.25', 'weight: 0.7'));
    assert.equal(edit('cues', {name: 'new "label"'}), text.replace('"stop"', JSON.stringify('new "label"')));
    assert.throws(() => edit(1, {enabled: false}), /source/);
    assert.throws(() => edit(0, {time: 2}), /neighbors/);
    assert.throws(() => edit(1, {weight: 2}), /weight/);
    assert.throws(() => edit(0, {curve: 'Cubic, value: 0'}), /curve/);
});

test('preview uses the scene clock and validates temporary weights before sampling', () => {
    const {text, model, offset} = fixture();
    const source = previewSource(text, model, [], offset);
    assert.match(source, /clock.seek\(seconds\)/);
    assert.match(source, /slot == 512/);
    assert.match(source, /track1: altitude.value/);
    assert.match(source, /enabled: root.gusts/);
    const query = {slot: 512, time: 1, values: [0, 0.9, 0, 0]};
    assert.equal(frame(model, query).type, 'curve_frame');
    assert.equal(frame(model, {...query, values: [0, 2, 0, 0]}), undefined);
    assert.equal(frame(model, {...query, slot: 513}), undefined);
});
