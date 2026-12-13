const assert = require('node:assert/strict');
const {test} = require('node:test');
const {inspectionSource, definition} = require('./world-model');
const world = {
    id: 'stage',
    scene: 'file:///scene.xr',
    library: 'file:///kit.xr',
    placements: [{name: 'crate', prefab: 'Battery', range: 'placement'}],
    prefabs: [
        {name: 'Other', parts: [{name: 'cell', range: 'wrong'}]},
        {name: 'Battery', parts: [{name: 'cell', range: 'right'}]}
    ]
};
test('a world probe only projects explicit fields and preserves the original component', () => {
    const text = 'export component Demo inherits Window { stage := GameWorld {} }';
    const source = inspectionSource(text, world, text.lastIndexOf('}'));
    assert(source.startsWith(text.slice(0, -1)));
    assert(source.includes('stage.part-at(index)'));
    assert(source.includes('stage.handle-at(index)'));
    assert(!source.includes('stage.snapshot()'));
    assert(!source.includes('stage.find('));
    assert(!source.includes('item.data'));
    assert.throws(() => inspectionSource(source, world, 0), /reserved/);
    assert.throws(() => inspectionSource(text, {id: 'stage;clock'}, 0), /Invalid/);
});
test('source links use the authored placement and its matching prefab', () => {
    assert.deepEqual(definition(world, 'crate', 'cell', false), {uri: world.library, range: 'right'});
    assert.deepEqual(definition(world, 'crate', 'cell', true), {uri: world.scene, range: 'placement'});
    assert.equal(definition(world, 'other', 'cell', false), undefined);
    assert.equal(definition(world, 'new', 'cell', true, 'Battery'), undefined);
    assert.deepEqual(definition(world, 'new', 'cell', false, 'Battery'), {uri: world.library, range: 'right'});
    assert.equal(definition(world, 'crate', 'other', false), undefined);
});

test('motion keeps tree nodes and recent changes follow a part until it leaves the world', () => {
    const {readFileSync} = require('node:fs');
    const {runInNewContext} = require('node:vm');
    function element(tag) {
        return {
            tag, children: [], dataset: {}, value: '',
            append(...children) { this.children.push(...children); },
            prepend(child) { this.children.unshift(child); },
            replaceChildren(...children) { this.children = children; },
            get childElementCount() { return this.children.length; },
            setAttribute(name, value) { this[name] = value; },
            querySelectorAll(name) { return this.children.filter(child => child.tag === name); },
            querySelector() { return this.children.find(child => child['aria-pressed'] === 'true'); },
            scrollIntoView() { this.revealed = true; },
        };
    }
    const nodes = {};
    const get = id => nodes[id] ??= element(id);
    let send;
    runInNewContext(readFileSync(require.resolve('./media/world.js'), 'utf8'), {
        acquireVsCodeApi: () => ({postMessage() {}}),
        document: {getElementById: get, createElement: element, querySelector: get},
        window: {addEventListener(_, fn) { send = data => fn({data: {token: 1, ...data}}); }},
        Option: function() {}
    });
    send({type: 'model', names: ['stage'], selected: 0, world});
    const frame = (...rows) => send({type: 'frame', snapshot: {room: 'pier', visit: 1, rows}});
    const lamp = {
        id: 'crate', part: 'cell', kind: 'light', prefab: 'Battery', parent: -1,
        scope: 'Room', home: 'pier', ticket: '9', slot: 1, value: '0', removed: false,
        center: [0, 0], position: [0, 0, 0]
    };
    frame(lamp);
    const first = nodes.tree.children[0];
    frame({...lamp, value: '1', position: [1, 2, 3]});
    assert.equal(nodes.tree.children[0], first);
    assert.equal(nodes.properties.children.at(-1).textContent, '1  ·  2  ·  3');
    assert.match(nodes.events.children[0].textContent, /0 → 1/);
    const other = {...lamp, id: 'extra', ticket: '10', slot: 2};
    frame(lamp, other);
    const created = nodes.events.children.find(item => item.textContent.includes('extra / cell created'));
    nodes.filter.value = 'crate';
    frame(lamp, {...other, ticket: '0', removed: true});
    created.onclick();
    assert.equal(nodes.title.textContent, 'extra / cell');
    assert.equal(nodes.filter.value, '');
    assert.equal(nodes.all.checked, true);
    assert.equal(nodes.tree.children[1].revealed, true);
    frame(lamp, {...other, ticket: '11'});
    assert.equal(nodes.title.textContent, 'extra / cell');
    assert.equal(nodes.properties.children[9].textContent, '2 / #11');
    frame(lamp);
    assert.equal(created.disabled, true);
    assert.equal(nodes.title.textContent, 'crate / cell');
});
