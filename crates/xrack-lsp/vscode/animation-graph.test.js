const assert = require('node:assert/strict');
const {test} = require('node:test');
const {planGraph} = require('./animation-graph-model');
const {transaction} = require('./literal-edits');

function setup() {
    let text = '';
    const point = () => ({line: 0, character: text.length});
    const field = (value, expected = JSON.stringify(value)) => {
        const start = point();
        text += expected;
        return {range: {start, end: point()}, value, expected};
    };
    function row(kind, data) {
        const start = point();
        text += kind + ' { ';
        const fields = {};
        for (const [key, value] of Object.entries(data)) {
            if (Object.keys(fields).length) text += ', ';
            text += key + ': ';
            fields[key] = Array.isArray(value) ? field(...value) : field(value);
        }
        text += ' }';
        return {range: {start, end: point()}, fields};
    }
    function table(kind, records) {
        const start = point();
        text += '[';
        const rows = [];
        for (const record of records) {
            if (rows.length) rows.at(-1).comma = field(null, ',').range;
            rows.push(row(kind, record));
        }
        const end = point();
        text += '];';
        return {kind, range: {start, end}, end: {start: end, end}, rows};
    }
    const states = table('Pose', [
        {id: 'still', clip: 'Idle', looping: true, rate: [1, '1.0']},
        {id: 'walk', clip: 'Move', looping: true, rate: 1}
    ]);
    const on = {kind: 'signal', signal: 'go'};
    const transitions = table('Link', [{
                                  from: 'still',
                                  to: 'walk',
                                  on: [on, 'When::Signal("go")'],
                                  enabled: [null, 'root.allowed(a, b)'],
                                  priority: ['9223372036854775807', '9223372036854775807'],
                                  blend: [0.25, '0.250']
                              }]);
    text += 'controller.start(';
    const references = [field('still')];
    text += ');';
    const graph = {states, transitions, references, trigger: 'When'};
    const read = range => text.slice(range.start.character, range.end.character);
    const run = action => {
        const edits = planGraph(graph, action, read, () => '', '\n');
        const {forward, reverse} = transaction(edits.map(e => ({...e, offset: e.range.start.character})));
        const splice = (doc, changes) => {
            for (const {offset, expected, text} of changes.slice().reverse()) {
                assert.equal(doc.slice(offset, offset + expected.length), expected);
                doc = doc.slice(0, offset) + text + doc.slice(offset + expected.length);
            }
            return doc;
        };
        const next = splice(text, forward);
        assert.equal(splice(next, reverse), text);
        return next;
    };
    return {
        text,
        run,
        graph,
        state: {
            type: 'apply',
            table: 'states',
            index: 0,
            values: {id: 'still', clip: 'Idle', rate: 1, looping: true}
        },
        edge: {
            type: 'apply',
            table: 'transitions',
            index: 0,
            values: {from: 'still', to: 'walk', on, priority: '9223372036854775807', blend: 0.25}
        }
    };
}

test('renaming updates endpoints and literal calls together without touching clips', () => {
    const {text, run, state} = setup();
    assert.equal(run(state), text);
    state.values.id = 'walk';
    assert.throws(() => run(state), /unique/);
    state.values.id = 'rest "here"';
    assert.equal(run(state), text.replaceAll('"still"', JSON.stringify(state.values.id)));
    assert.throws(() => run({...state, type: 'remove'}), /referenced/);
});

test('keeps expressions, aliases, and the original spelling of unedited numbers', () => {
    const {text, run, edge, graph} = setup();
    assert.equal(run(edge), text);
    edge.values.on = {kind: 'finished'};
    assert.equal(run(edge), text.replace('When::Signal("go")', 'When::Finished'));
    graph.transitions.rows[0].fields.on.comment = true;
    assert.throws(() => run(edge), /preserve/);
    delete edge.values.on;
    edge.values.enabled = false;
    assert.throws(() => run(edge), /preserve/);
});

test('checks signed priorities, rate, endpoints, signal and blend before writing', () => {
    const {run, edge, state} = setup();
    for (const update
             of [{priority: '9223372036854775808'}, {priority: '5.2'}, {to: 'missing'}, {blend: -1},
                 {on: {kind: 'signal', signal: ''}}, {on: {kind: 'raw', signal: 'false'}}])
        assert.throws(() => run({...edge, values: {...edge.values, ...update}}));
    assert.throws(() => run({...state, values: {...state.values, rate: 0}}), /nonzero/);
    assert.throws(() => run({...state, table: 'constructor'}), /Select/);
});

test('appends typed states and wildcard edges and can remove an edge', () => {
    const {run, edge, state} = setup();
    state.index = -1;
    state.values.id = 'beat';
    assert.match(run(state), /Pose \{ id: "beat", clip: "Idle", looping: true, rate: 1 \}/);
    const added = run({...edge, index: -1, values: {...edge.values, enabled: false, from: '', priority: '-2'}});
    assert.match(
        added,
        /Link \{ from: "", to: "walk", on: When::Signal\("go"\), enabled: false, priority: -2, blend: 0.25 \}/);
    assert.doesNotMatch(run({...edge, type: 'remove'}), /Link \{/);
});
