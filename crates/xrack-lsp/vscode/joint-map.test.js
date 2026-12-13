const assert = require('node:assert/strict');
const {test} = require('node:test');
const {modelFor, planEdits, previewSource} = require('./joint-map-model');
const {transaction} = require('./literal-edits');

const point = character => ({line: 0, character});
const range = (start, end = start) => ({start: point(start), end: point(end)});
const joint = (id, name, parent = null, mesh = false) =>
    ({id, name, path: '/' + name, selector: name, parent, mesh});
function mapFor(text) {
    const rows = [];
    for (const found of text.matchAll(
             /Link \{ source-node: ("[^"]*"), target-node: ("[^"]*"), translation-scale: ([0-9.]+) \}/gd)) {
        const field = i => ({expected: found[i], value: JSON.parse(found[i]), range: range(...found.indices[i])});
        const end = found.indices[0][1];
        rows.push({
            source: field(1),
            target: field(2),
            scale: field(3),
            range: range(...found.indices[0]),
            comma: text[end] === ',' ? range(end, end + 1) : null
        });
    }
    const end = text.lastIndexOf(']');
    return {
        source: {
            file: 'first.gltf',
            joints: [
                joint(0, 'Base'), joint(1, 'Arm', 0), joint(2, 'Head', 0), joint(3, 'Hand', 1),
                joint(4, 'Mesh', null, true)
            ]
        },
        target: {
            file: 'second.glb',
            joints: [
                joint(9, 'Base'), joint(10, 'Arm', 9), joint(11, 'Head', 9), joint(12, 'Palm', 10),
                joint(13, 'Mesh', null, true)
            ]
        },
        mapping: {kind: 'Link', rows, range: range(0, end + 1), end: range(end)}
    };
}

function apply(text, action) {
    const edits =
        planEdits(mapFor(text), action, r => text.slice(r.start.character, r.end.character), () => '', '\n');
    for (const edit of edits.sort((a, b) => b.range.start.character - a.range.start.character)) {
        const {start, end} = edit.range;
        assert.equal(text.slice(start.character, end.character), edit.expected);
        text = text.slice(0, start.character) + edit.text + text.slice(end.character);
    }
    return text;
}

const pair = 'Link { source-node: "#0", target-node: "/Base", translation-scale: 1.00 }';
const arm = 'Link { source-node: "Arm", target-node: "Arm", translation-scale: 0 }';
const hand = 'Link { source-node: "Hand", target-node: "Palm", translation-scale: 0 }';
test('updates only changed literals and preserves aliases, numeric selectors and comments', () => {
    const text = '[/*π*/ ' + pair + ', /*arm*/ ' + arm + ',]';
    assert.equal(
        apply(text, {type: 'apply', index: 0, source: 0, target: 9, scale: 0.35}), text.replace('1.00', '0.35'));
    assert.equal(
        apply(text, {type: 'apply', index: 1, source: 1, target: 11, scale: 0}),
        text.replace('target-node: "Arm"', 'target-node: "Head"'));
    assert.equal(apply(text, {type: 'remove', index: 1}), text.replace(arm + ',', ''));
    assert.equal(apply(text, {type: 'remove', index: 0}), text.replace(pair + ',', ''));
    assert.equal(apply(text, {type: 'apply', index: 0, source: 0, target: 9, scale: 1}), text);
});

test('adds a pair to inline and multiline arrays and matches only unused unique transforms', () => {
    const action = {type: 'apply', index: -1, source: 1, target: 10, scale: 0};
    assert.equal(apply('[]', action), '[' + arm + ']');
    assert.equal(apply('[' + pair + ']', action), '[' + pair + ', ' + arm + ']');
    const map = mapFor('[]');
    map.mapping.end = {start: {line: 2, character: 4}, end: {line: 2, character: 4}};
    assert.equal(planEdits(map, action, () => '    ', () => '', '\r\n')[0].text, '        ' + arm + ',\r\n');
    const added = mapFor(apply('[' + pair + ']', {type: 'match'}));
    assert.deepEqual(modelFor(added).map(r => r.source), [0, 1, 2]);
    assert.throws(() => apply('[' + pair + ']', {...action, target: 9}), /Duplicate/);
    assert.throws(() => apply('[]', {...action, source: 50}), /Select/);
    assert.throws(() => apply('[]', {...action, scale: -1}), /nonnegative/);
});

test(
    'rejects inconsistent ancestry, keeps repairable rows visible, and does not copy DSL expressions into the preview',
    () => {
        const text = '[' + pair + ', ' + arm + ', ' + hand + ']';
        assert.throws(() => apply(text, {type: 'apply', index: 2, source: 3, target: 11, scale: 0}), /ancestors/);
        const broken = text.replace('"Palm"', '"Unknown"');
        assert.match(modelFor(mapFor(broken))[2].problem, /Unknown/);
        assert.equal(apply(broken, {type: 'apply', index: 2, source: 3, target: 12, scale: 0}), text);
        const model = mapFor(text);
        model.source.joints[0].name = '*/unexpected';
        const source = previewSource(model);
        assert.match(source, /source-node: "#3", target-node: "#12"/);
        assert.doesNotMatch(source, /unexpected/);
        model.target.file = 'bad").gltf';
        assert.throws(() => previewSource(model), /relative/);
    });

test('undo and redo preserve offsets through UTF-16, CRLF, width changes and adjacent deletes', () => {
    const first = '[// 🦊\r\n    ' + pair + ', ' + arm + ', ' + hand + ']';
    const changes = transaction([
        {offset: first.indexOf(arm), expected: arm, text: ''},
        {offset: first.indexOf(arm) + arm.length, expected: ',', text: ''},
        {offset: first.indexOf('1.00'), expected: '1.00', text: '125.25'},
        {offset: first.indexOf('Palm'), expected: 'Palm', text: 'A'},
    ]);
    const splice = (text, edits) => {
        for (const {offset, expected, text: replacement} of edits.slice().reverse()) {
            assert.equal(text.slice(offset, offset + expected.length), expected);
            text = text.slice(0, offset) + replacement + text.slice(offset + expected.length);
        }
        return text;
    };
    assert.equal(changes.reverse.length, 3);
    const second = first.replace(arm + ',', '').replace('1.00', '125.25').replace('Palm', 'A');
    assert.equal(splice(first, changes.forward), second);
    assert.equal(splice(second, changes.reverse), first);
});

test('removes standalone records without collecting blank lines or erasing comments', () => {
    const map = mapFor('[' + pair + ',]');
    const start = {line: 1, character: 4};
    const end = {line: 1, character: 4 + pair.length};
    const row = map.mapping.rows[0];
    row.range = {start, end};
    row.comma = {start: end, end: {line: 1, character: end.character + 1}};
    map.mapping.end = {start: {line: 2, character: 0}, end: {line: 2, character: 0}};
    function removed(suffix) {
        const line = '    ' + pair + ',' + suffix + '\r\n';
        const at = point => point.line === 2 ? line.length : point.character;
        const edits = planEdits(
            map, {type: 'remove', index: 0}, span => line.slice(at(span.start), at(span.end)), () => '', '\r\n');
        return edits.map(edit => edit.expected);
    }
    assert.deepEqual(removed(''), ['    ' + pair + ',\r\n']);
    assert.deepEqual(removed(' // keep'), [pair, ',']);
});
