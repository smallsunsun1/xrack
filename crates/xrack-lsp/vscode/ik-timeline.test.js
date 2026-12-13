const assert = require('node:assert/strict');
const {test} = require('node:test');
const {planIK, previewSource} = require('./ik-model');
function fixture() {
    let text = '// 🧭\r\n';
    const offset = p => text.indexOf('\n') + 1 + p.character;
    const at = () => ({line: 1, character: text.length - text.indexOf('\n') - 1});
    const literal = (expected, value) => {
        const start = at();
        text += expected;
        return {expected, value, range: {start, end: at()}};
    };
    text += 'machine := Motion { keys';
    const binding = literal(':');
    const start = at();
    text += ' [';
    function row(time) {
        const start = at();
        text += 'K { time: ';
        const fields = {time: literal(String(time), time)};
        text += ', target: ';
        fields.target = literal('Point3D.new(1, 0.25, -1)', [1, 0.25, -1]);
        text += ', bend-direction: ';
        fields['bend-direction'] = literal('root.bend', null);
        text += ', curve: ';
        fields.curve = literal('Ease::Smooth', 'Smooth');
        text += ', event: ';
        fields.event = literal('"hit"', 'hit');
        text += ' }';
        const range = {start, end: at()};
        const comma = literal(',').range;
        return {fields, range, comma};
    }
    const first = row(0);
    text += ' /* next key */ ';
    const second = row(2);
    const end = at();
    text += ']; }';
    const rig = {
        id: 'machine',
        component: 'Test',
        spatial: true,
        track: true,
        curve: 'Ease',
        insert: {start: at(), end: at()},
        keys: {kind: 'K', rows: [first, second], binding, end: {start: end, end}, range: {start, end}}
    };
    function apply(action) {
        let next = text;
        const edits =
            planIK(rig, action, span => text.slice(offset(span.start), offset(span.end)), () => '', '\r\n');
        for (const {range, text: change, expected} of edits.sort(
                 (a, b) => offset(b.range.start) - offset(a.range.start))) {
            const start = offset(range.start), end = offset(range.end);
            assert.equal(next.slice(start, end), expected);
            next = next.slice(0, start) + change + next.slice(end);
        }
        return next;
    }
    return {rig, text, offset, apply};
}
test('IK edit keeps aliases, comments and expression-backed fields intact', () => {
    const {text, apply} = fixture();
    const edit = values => apply({type: 'apply', index: 1, values});
    assert.equal(
        edit({time: 2, curve: 'Hold', event: 'new'}),
        text.replace(/Ease::Smooth, event: "hit" },];/, 'Ease::Hold, event: "new" },];'));
    assert.equal(edit({target: [1, 0.25, -1]}), text);
    assert.throws(() => edit({'bend-direction': [1, 0, 1]}), /source/);
    assert.throws(() => edit({target: [1, NaN, 0]}), /finite/);
    assert.throws(() => edit({curve: 'Hold, event: x'}), /curve/);
    assert.throws(() => edit({time: 0}), /increasing/);
    assert.throws(() => apply({type: 'remove', index: 0}), /first key/);
});
test('IK insert uses the correct chronological slot and keeps the next comment', () => {
    const {apply} = fixture();
    const add = time => apply({
        type: 'add',
        values: {time, target: [1, -2, 3], 'bend-direction': [0, 1, 0], curve: 'Linear', event: 'raise "A"'}
    });
    const next = add(0.5);
    assert.equal(next.split('K { time: ').length, 4);
    assert(next.indexOf('K { time: 0.5') < next.indexOf('/* next key */'));
    assert.match(next, /curve: Ease::Linear, event: "raise \\"A\\""/);
    assert.throws(() => add(2), /increasing/);
    assert.match(add(3), /time: 3, target: Point3D/);
    assert.doesNotMatch(apply({type: 'remove', index: 1}), /time: 2/);
});
test('only literal inputs can be overridden in an isolated scene', () => {
    const {rig, text, offset} = fixture();
    const preview = previewSource(text, rig, [rig], offset);
    assert.match(preview, /keys\s*<-\s*\[K/);
    assert.match(preview, /slot == 2/);
    assert.doesNotMatch(preview, /slot == 1/);
    assert.match(preview, /machine.seek\(seconds\)/);
    assert.equal(preview.split('root.bend').length, 3);
    rig.keys.rows[1].fields.target.comment = true;
    assert.throws(() => planIK(rig, {type: 'apply', index: 1, values: {target: [0, 1, 2]}}), /source/);
});
test('2D solver edits use px and never replace its property reference', () => {
    const range = {start: {line: 0, character: 1}, end: {line: 0, character: 20}};
    const rig = {
        track: false,
        spatial: false,
        fields: {target: {expected: 'Point2D.new(0px,0px)', value: [0, 0], range}}
    };
    const edit = v => planIK(rig, {type: 'apply', index: 0, values: {target: v}});
    assert.equal(edit([-8, 12.25])[0].text, 'Point2D.new(-8px, 12.25px)');
    assert.throws(() => edit([0, 0, 0]), /coordinates/);
});
