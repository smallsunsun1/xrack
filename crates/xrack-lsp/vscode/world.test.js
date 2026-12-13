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
    const imported = 'import { GameWorld as Level } from "xrack/ui/game_world.xr";\r\n' + text;
    const entry = {...world, rooms: [{name: 'barn'}], edit: {kind: 'WorldEdit2', import: {
        text: 'WorldEdit as WorldEdit2, ', range: {start: {line: 0, character: 9}}
    }}};
    const batch = inspectionSource(imported, entry, imported.lastIndexOf('}'), 'barn');
    assert(batch.startsWith('import { WorldEdit as WorldEdit2, GameWorld as Level'));
    assert(batch.includes('xrack-world-batch(edits: [WorldEdit2])'));
    assert(batch.includes('stage.apply-edits(edits)'));
    assert(!inspectionSource(imported, entry, imported.lastIndexOf('}')).includes('WorldEdit2'));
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
            toggleAttribute(name, enabled) { this[name] = enabled; },
            querySelectorAll(name) { return this.children.filter(child => child.tag === name); },
            querySelector() { return this.children.find(child => child['aria-pressed'] === 'true'); },
            scrollIntoView() { this.revealed = true; },
        };
    }
    const nodes = {};
    const get = id => nodes[id] ??= element(id);
    let send, edit;
    const requests = [];
    runInNewContext(readFileSync(require.resolve('./media/world.js'), 'utf8'), {
        acquireVsCodeApi: () => ({postMessage(message) { requests.push(message); }}),
        document: {getElementById: get, createElement: element, querySelector: get},
        window: {
            worldLinks: require('./media/world-links'),
            addEventListener(_, fn) { send = data => fn({data: {token: 1, ...data}}); },
            createWorldLayout(post) {
                edit = post;
                return {load() {}, draw() {}};
            }
        },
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

    send({type: 'model', editing: true, names: ['stage'], selected: 0, world});
    frame(lamp);
    edit('move', {id: 'crate'});
    assert(nodes.main.inert);
    edit('remove', {id: 'crate'});
    assert.equal(requests.at(-1).type, 'move');
    send({type: 'model', token: 2, editing: true, names: ['stage'], selected: 0, world});
    frame(lamp); // A late frame from the old document cannot unlock the controls.
    assert(nodes.main.inert);
    send({type: 'frame', token: 2, snapshot: {room: 'pier', visit: 1, rows: [lamp]}});
    assert(!nodes.main.inert);
    send({type: 'updating', token: 2});
    assert(nodes.main.inert);
    send({type: 'frame', token: 2, snapshot: {room: 'pier', visit: 1, rows: [lamp]}});
    edit('undo');
    assert.equal(requests.at(-1).token, 2);
    send({type: 'notice', token: 2, message: 'Edit rejected'});
    assert(!nodes.main.inert);
    send({type:'model',token:3,names:['stage'],selected:0,world:{
        ...world,rooms:[{name:'pier'}],prefabs:[{source:true,parts:[{},{}]}],table:null
    }});
    assert.equal(nodes.layout.textContent,'Edit prefab');
    assert.equal(nodes.layout.disabled,false);
    assert.equal(nodes.links.disabled,true);
});

test('placement changes preserve computed values and touch only the edited literals', () => {
    const {planPlacement} = require('./world-model');
    const fields = {
        id: {value: 'crate'}, prefab: {value: 'Battery'},
        room: {value: 'pier', expected: '"pier"'}, lifetime: {value: 'Room', expected: 'Life::Room'},
        pose: {expected: 'space.pose(-2.00, 1, 0)', value: {
            space: 'space', position: [-2, 1, 0].map((value, i) => ({
                value, expected: i ? String(value) : '-2.00', range: i
            })),
            center: [{value: 1, expected: '1px', range: 3}, {value: 2, expected: '2px', range: 4}],
        }}
    };
    const at = {line: 0, character: 10};
    const row = {fields, range: {start: at, end: at}};
    const entry = {...world, rooms: [{name: 'pier'}],
        table: {kind: 'Place', rows: [row], end: {start: at}, range: {start: at}}};
    const plan = msg => planPlacement(entry, {id: 'crate', ...msg}, () => '', () => '', '\n');
    const move = values => plan({type: 'move', field: 'position', values});
    assert.deepEqual(move([-2, 1, -3.5]), [{range: 2, expected: '0', text: '-3.5'}]);
    assert.deepEqual(plan({type: 'move', field: 'center', values: [15, 2]}),
        [{range: 3, expected: '1px', text: '15px'}]);
    assert.throws(() => move([1, 'bad', 2]), /finite/);
    assert.throws(() => move([1, NaN, 2]), /finite/);
    assert.throws(() => move([1, 2]), /calculated/);
    assert.throws(() => plan({type: 'remove', id: 'runtime'}), /unique/);
    const copy = name => plan({type: 'duplicate', name, prefab: 'Other'});
    assert.throws(() => copy('crate'), /unique/);
    assert.throws(() => copy('bad";'), /unique/);
    assert.equal(copy('second')[0].text,
        ', Place { id: "second", prefab: "Other", room: "pier", lifetime: Life::Room, pose: space.pose(-2.00, 1, 0) }');
    const text = inspectionSource('{}', entry, 1, 'pier');
    assert(text.includes('stage.start("pier")'));
    assert(text.includes('space.z-axis'));
    assert.throws(() => inspectionSource('{}', entry, 1, 'unknown'), /room/);
    fields.pose.value = null;
    assert.throws(() => move([1, 2, 3]), /calculated/);
});

test('map and perspective handles track the same snapped world displacement', () => {
    const {handlesFor, moveAxis, translate, poseAt} = require('./media/world-layout');
    const axis = (x, y, perspective = 0) => ({screen_delta: [x, y], perspective});
    const handles = {
        map: {origin: [120, 40], axes: [axis(0, 2), axis(-2, 0)]},
        scene: {origin: [420, 80], axes: [axis(12, -6, 0.25), axis(0, -8), axis(5, 6)]}
    };
    const [scene, map] = handlesFor({handles}, {position: [], space: 'board'},
        {board: [[20, 0], [0, 0], [0, -16]]});
    assert.deepEqual(map.axes.map(a => a.screen_delta), [[0, 40], [0, 0], [32, 0]]);
    assert.equal(moveAxis(map.axes[1], [10, 20], 0, 1), undefined);
    assert.equal(moveAxis(map.axes[0], [0, 79], -1, 0.5), 1);
    assert.deepEqual(translate(map, 0, 2), [120, 120]);
    assert.deepEqual(translate(scene, 0, 2), [436, 72]);
    assert.equal(moveAxis(scene.axes[0], [16, -8], -1, 0), 1);
    assert.equal(translate(scene, 0, -4), undefined);
    assert.equal(handlesFor({handles}, {center: []})[0].field, 'center');
    assert.deepEqual(handlesFor({}, {}, {}), []);
    const item = {center: [100, 50], position: [1, 2, 3]};
    const basis = [[12, 3], [0, 0], [2, -24]];
    assert.deepEqual(poseAt(item, basis, 'position', 2, 0.5), {center: [101, 38], position: [1, 2, 3.5]});
    assert.deepEqual(poseAt(item, basis, 'position', 2, 0), item);
    assert.deepEqual(poseAt(item, undefined, 'center', 0, 42), {center: [142, 50], position: [1, 2, 3]});
});

test('rotation and scale follow local axes after a roll and preserve perspective', () => {
    const tools = require('./media/world-transform');
    const axis = (x, y, perspective = 0) => ({screen_delta: [x, y], perspective});
    const basis = [axis(64, 0, 0.05), axis(0, -48), axis(5, 22, -0.02)];
    const item = {rotation: [0, 0, 90], scale: [1, 1, 1], handles: {
        map: {origin: [40, 10], axes: [axis(1, 0), axis(0, 1)]},
        scene: {origin: [220, 20], axes: basis},
    }};
    const [map, scene] = tools.handlesFor(item, 'scale');
    assert.equal(map.controls.length, 2);
    assert.equal(scene.controls.length, 3);
    assert(Math.abs(map.controls[1].axis.screen_delta[0] + 1) < 1e-6);
    assert(Math.abs(scene.controls[1].axis.screen_delta[0] + 64) < 1e-6);
    assert(Math.abs(scene.controls[1].axis.perspective + 0.05) < 1e-6);
    for (const control of scene.controls) {
        const from = tools.endpoint(control, 1, 1);
        const next = tools.endpoint(control, 1, 1.5);
        const displacement = next.map((n, i) => n - from[i]);
        assert.equal(tools.dragValue({control, start: 1}, displacement, 0.25), 1.5);
        assert.equal(tools.dragValue({control, start: 1}, from.map(n => -n), 1), 0.01);
    }
    const [flat, space] = tools.handlesFor(item, 'rotation');
    assert.deepEqual(flat.controls.map(c => c.index), [2]);
    for (const control of [...flat.controls, ...space.controls]) {
        const offset = tools.endpoint(control, 90, 90);
        const drag = {control, offset, angle: control.ring.angle(offset), start: 90, total: 0};
        for (const n of [168, 267, 358, 449]) {
            const to = tools.endpoint(control, 90, n);
            const delta = to.map((v, i) => v - offset[i]);
            assert.equal(tools.dragValue(drag, delta, 15), Math.round(n / 15) * 15);
        }
    }
});

test('sparse transforms share the placement transaction and never overwrite a binding', () => {
    const {planPlacement} = require('./world-model');
    const at = {line: 0, character: 0};
    const range = {start: at, end: at};
    const row = {range, fields: {
        id: {value: 'crate'}, room: {value: 'hall', expected: '"hall"'},
        lifetime: {value: 'Room', expected: 'Life::Room'},
        pose: {value: {space: 'space'}, expected: 'space.pose(0,1,0)'}
    }};
    const table = {kind: 'Place', rows: [row], range, end: range};
    const transforms = {kind: 'Shape', rows: [], range, end: range};
    const entry = {...world, table, transforms};
    const plan = msg => planPlacement(entry, {id: 'crate', ...msg}, () => '', () => '', '\n');
    const edit = (field, values) => plan({type: 'move', field, values});
    const rotate = () => edit('rotation', [0, 30, 90]);
    assert.equal(rotate()[0].text,
        'Shape { id: "crate", rotation: Vector3D.new(0, 30, 90), scale: Vector3D.new(1, 1, 1) }');
    transforms.insert = range;
    assert.match(rotate()[0].text, /transforms: \[\n +Shape /);
    transforms.import = {range, expected: '', text: 'WorldTransform as Shape, '};
    assert.deepEqual(rotate()[1], transforms.import);
    delete transforms.import;
    delete transforms.insert;
    const vector = values => ({
        expected: 'Vector3D.new(' + values.join(',') + ')',
        value: values.map((value, i) => ({range: i, expected: String(value), value}))
    });
    const shape = {range, fields: {id: {value: 'crate'}, rotation: vector([0, 30, 0]), scale: vector([1, 2, 3])}};
    transforms.rows.push(shape);
    assert.deepEqual(rotate(), [{range: 2, expected: '0', text: '90'}]);
    for (const invalid of [0, -1, 101, NaN, '1'])
        assert.throws(() => edit('scale', [invalid, 1, 1]), /finite/);
    assert.equal(plan({type: 'remove'}).length, 2);
    const copy = () => plan({type: 'duplicate', name: 'new', prefab: 'Other'});
    const changes = copy();
    assert.equal(changes.length, 2);
    assert.match(changes[1].text, /Shape \{ id: "new".*scale: Vector3D.new\(1,2,3\)/);
    shape.fields.rotation.value = null;
    assert.throws(rotate, /calculated/);
    assert.throws(copy, /computed/);
    assert.equal(edit('scale',[1,3,3]).length,1);
    entry.transforms = null;
    assert.throws(() => plan({type:'remove'}), /computed/);
});

function groupFixture() {
    const poses = [[0, 0, 0], [2, 0, 0], [2, 1, 0]];
    const ids = ['pilot', 'gate', 'beacon'];
    const vector = (coords, key) => coords.map((value, i) => ({value, range: key + i, expected: String(value)}));
    const point = line => ({line, character: 0});
    const span = (a, b) => ({start: point(a), end: point(b)});
    const table = {kind: 'Place', range: span(0, 4), end: span(4, 4),
        rows: ids.map((value, n) => ({range: span(n + 1, n + 1), fields: {
            id: {value}, room: {value: 'pier', expected: '"pier"'}, lifetime: {value: 'Room', expected: 'Life::Room'},
            pose: {expected: 'map.pose(' + poses[n].join(',') + ')',
                value: {position: vector(poses[n], value), space: 'map'}},
        }}))};
    const transforms = {kind: 'Shape', rows: [], insert: span(0, 0),
        import: {range: span(0, 0), text: 'WorldTransform as Shape, ', expected: ''}};
    const entry = {...world, table, transforms};
    const snapshot = {spaces: {map: [[4, 1], [0, -5], [3, 2]]}, rows: ids.map((id, i) => ({
        id, parent: -1, ticket: String(11 + i), rotation: [0, 0, 0], scale: [1, 1, 1],
        center: [4 * poses[i][0], poses[i][0] - 5 * poses[i][1]], position: poses[i],
        prefab: i === 1 ? 'Other' : 'Battery'
    }))};
    return {entry, ids, snapshot};
}

test('group moves preserve the offset of each map and active rotations orbit the first placement', () => {
    const {selection, plan} = require('./media/world-group');
    const {entry, ids, snapshot} = groupFixture();
    const members = selection(entry, snapshot, ids);
    const moved = plan(members, 'position', [1.5, 0, 1], 'each');
    assert.deepEqual(moved[1].edit.position, [3.5, 0, 1]);
    assert.deepEqual(moved[1].edit.center, [17, 5.5]);
    assert.deepEqual(moved.map(x => x.edit.ticket), ['11', '12', '13']);
    const turn = plan(members, 'rotation', [0, 0, 90], 'active');
    assert.deepEqual(turn.map(x => x.edit.position), [[0, 0, 0], [0, 2, 0], [-1, 2, 0]]);
    assert.deepEqual(turn[1].edit.center, [0, -10]);
    assert.deepEqual(turn[2].changes.rotation, [0, 0, 90]);
    assert.deepEqual(plan(members, 'rotation', [0, 0, 90], 'each')[1].edit.position, [2, 0, 0]);
    const resized = plan(members, 'scale', [1, 2, 1], 'active');
    assert.deepEqual(resized[2].edit.scale, [2, 2, 2]);
    assert.deepEqual(resized[2].edit.position, [4, 2, 0]);
    assert.deepEqual(snapshot.rows[2].position, [2, 1, 0]);
    assert.throws(() => plan(members, 'scale', [1, 2, 3], 'active'), /uniform/);
    members[1].axes.scale = [2, 3, 1].map(value => ({value}));
    members[1].item.scale = [2, 3, 1];
    const reset = plan(members, 'scale', [1, 1, 1], 'active', true);
    assert.deepEqual(reset[1].changes, {scale: [1, 1, 1]});
    assert.deepEqual(reset[1].edit.position, [2, 0, 0]);
    assert.deepEqual(reset[0].changes, {});
    assert.throws(() => selection(entry, snapshot, ['pilot', 'pilot']), /different/);
    snapshot.rows[1].ticket = '0';
    assert.throws(() => selection(entry, snapshot, ids), /active/);
});

test('a pivot change preserves relative orientations including both Euler poles', () => {
    const {selection, plan, angles} = require('./media/world-group');
    const {rotationBasis} = require('./media/world-transform');
    const close = (a, b) => a.flat().forEach((v, i) => assert(Math.abs(v - b.flat()[i]) < 1e-7, v + ' vs ' + b.flat()[i]));
    const relative = (a, b) => rotationBasis(b).map(v =>
        rotationBasis(a).map(axis => axis.reduce((d, n, i) => d + n * v[i], 0)));
    for (const yaw of [90, -90, 0, 120, 89.999]) {
        const target = [48, yaw, 380];
        const basis = rotationBasis(target);
        close(rotationBasis(angles(basis, [-20, 90, 41])), basis);
        const {entry, snapshot, ids} = groupFixture();
        const first = snapshot.rows[0].rotation = [-30, 10, 20];
        const second = snapshot.rows[1].rotation = [270, 37, -42];
        entry.transforms.rows = [first, second].map((a, i) => ({
            fields: {id: {value: ids[i]}, rotation: {value: a.map(value => ({value}))}, scale: {value: []}}
        }));
        const result = plan(selection(entry, snapshot, ids), 'rotation', target, 'active');
        close(relative(first, second), relative(target, result[1].edit.rotation));
    }
});

test('multi-edit plans coalesce sparse shape declarations and reject one locked member atomically', () => {
    const {planPlacement} = require('./world-model');
    const {entry, ids, snapshot} = groupFixture();
    const edit = cmd => planPlacement(entry, {id: ids[0], ids, ...cmd}, () => '', () => '  ', '\r\n', snapshot);
    const rotate = () => edit({type: 'move', field: 'rotation', values: [0, 0, 90], pivot: 'active'});
    const result = rotate();
    assert.equal(result.filter(e => e.text.includes('WorldTransform as Shape')).length, 1);
    const block = result.filter(e => e.text.includes('transforms:'));
    assert.equal(block.length, 1);
    assert.equal(block[0].text.match(/Shape \{/g).length, 3);
    assert.equal(result.filter(e => e.range === 'gate1').length, 1);
    const copies = edit({type: 'duplicate', name: 'my-set'});
    // The last existing row has no comma. Insert that separately, then
    // append the whole new group as a single block before the closing bracket.
    assert.equal(copies.length, 2);
    assert.equal(copies[0].text, ',');
    assert.equal(copies[1].text.match(/Place \{/g).length, 3);
    assert(copies[1].text.includes('my-set-2", prefab: "Other"'));
    assert.equal(edit({type: 'remove'}).length, 3);
    entry.table.rows[2].fields.pose.value = null;
    assert.throws(rotate, /beacon.*position/);
    assert.throws(() => edit({type: 'move', field: 'position', values: [1, 0, 0], pivot: 'each'}), /beacon/);
});

test('a full room adds 512 transforms in one list without inserting overlapping edits', () => {
    const {planPlacement} = require('./world-model');
    const {entry, snapshot} = groupFixture();
    const ids = Array.from({length: 512}, (_, i) => 'unit-' + i);
    const row = entry.table.rows[0], item = snapshot.rows[0];
    entry.table.rows = ids.map(value => ({...row, fields: {...row.fields, id: {value}}}));
    snapshot.rows = ids.map((id, i) => ({...item, id, ticket: String(9007199254740993n + BigInt(i))}));
    const apply = cmd => planPlacement(entry, {id: ids[0], ids, ...cmd}, () => '', () => '', '\n', snapshot);
    const edits = apply({type: 'move', field: 'rotation', values: [0, 0, 15], pivot: 'each'});
    assert.equal(edits.length, 2);
    assert.equal(edits[0].text.match(/Shape \{/g).length, 512);
    assert.equal(edits[1].text, 'WorldTransform as Shape, ');
    assert.throws(() => apply({type: 'duplicate', name: 'too-many'}), /512 records/);
    ids.push('unit-512');
    assert.throws(() => apply({type: 'remove'}), /512 different/);
});

test('one preview frame is in flight, cancellation restores the previous group before a new selection', async () => {
    const {readFileSync} = require('node:fs');
    const {runInNewContext} = require('node:vm');
    const later = () => new Promise(resolve => setImmediate(resolve));
    const calls = [], frames = [], releases = [];
    const renderer = {
        request(q) {
            if (q.type === 'load') return {component: 'Probe', size: [400, 200], image: 'stage'};
            if (q.type === 'activate') return {};
            if (q.type === 'world_snapshot') return {world_snapshot: {room: 'dock', rows: []}};
            assert.equal(q.type, 'world_batch');
            calls.push(q.edits.map(v => v.position[0]).join(','));
            return new Promise(resolve => releases.push(() => resolve({image: 'sample'})));
        },
        stop() {}
    };
    const mod = {};
    runInNewContext(readFileSync(require.resolve('./scene-player.js'), 'utf8'), {
        require: name => {
            if (name === 'vscode') return {workspace: {textDocuments: []}};
            if (name === './visual-editor') return {createRenderer: () => renderer};
            if (name === 'node:path') return require(name);
            throw Error(name);
        },
        module: mod, clearTimeout, setTimeout
    });
    const player = mod.exports.playScene({}, {fileName: 'dock.xr'}, {component: 'Probe', id: 'stage'},
        frame => frames.push(frame), {type: 'world_snapshot', text: 'Probe', views: {}});
    await later();
    assert.equal(frames[0].type, 'frame');
    const sample = (ids, dx) => player.sample({sample: dx, edits: ids.map(index => ({
        index, ticket: String(index + 1), position: [index + dx, 0, 0],
    }))});
    sample([0, 1], 10);
    sample([0, 1], 20);
    sample([0, 1], 0);
    sample([1, 2], 30);
    assert.deepEqual(calls, ['10,11']);
    releases.shift()();
    await later();
    assert.deepEqual(calls, ['10,11', '0,1']);
    releases.shift()();
    await later();
    assert.deepEqual(calls, ['10,11', '0,1', '31,32']);
    player.stop();
    releases.shift()();
    await later();
    assert.deepEqual(frames.map(f => f.type), ['frame', 'projection', 'projection']);
});

test('prefab hierarchy follows forward edges and filters the entire moved subtree', () => {
    const links = require('./media/world-links');
    const rows = [-1, 3, 1, 0, 2, 0, -1].map((parent, i) => ({
        id: i === 6 ? 'other' : 'box', parent, ticket: String(i + 1)
    }));
    assert.deepEqual(links.treeOrder(rows), [[0, 0], [3, 1], [1, 2], [2, 3], [4, 4], [5, 1], [6, 0]]);
    assert.deepEqual(links.candidates(rows, 1), [0, 5]);
    assert.deepEqual(links.candidates(rows, 3), [5]);
    assert.deepEqual(links.candidates(rows, 0), []);
    rows[1].ticket = '0';
    assert.deepEqual(links.candidates(rows, 1), []);
    rows[1].ticket = '2';
    rows[3].parent = 4;
    assert.deepEqual(links.treeOrder(rows), [[0, 0], [5, 1], [6, 0]]);
});

test('a prefab edit preserves unrelated source fields and refuses to bake a computed offset', () => {
    const links = require('./media/world-links');
    const rows = ['case','cell','arm'].map((part, i) => ({
        id:'box', prefab:'Battery', part, ticket:String(i + 1), parent:i ? 0 : -1
    }));
    const field = (value, range) => ({value, range, expected: JSON.stringify(value)});
    const part = {name:'cell', parent:field('case', 'parent'), offset:{
        center: [field(0,'u'),field(-14,'v')], position:[field(0,'x'),field(0.51,'y'),field(0,'z')],
        orientation:field([0,0,0,1],'q')
    }};
    const entry = {...world, prefabs:[{name:'Battery',source:true,parts:[part]}]};
    const pose = {center:[-22,-6], position:[0.2700000000000001,0.65,0], orientation:[0,0,-0.6,0.8]};
    const changes = keep => links.plan(entry,rows,1,2,keep,pose).map(e => [e.range,e.text]);
    assert.deepEqual(changes(true), [['parent','"arm"'], ['u','-22px'], ['v','-6px'], ['x','0.27'],
        ['y','0.65'], ['q','Quaternion3D.new(0, 0, -0.6, 0.8)']]);
    assert.throws(() => links.plan(entry,rows,1,1,true,pose), /different parent/);
    part.offset.orientation.comment = true;
    assert.throws(() => changes(true), /comments/);
    pose.orientation = [0,0,0,-1];
    assert.equal(changes(true).length, 5);
    part.offset = null;
    assert.throws(() => changes(true), /literal/);
    assert.deepEqual(changes(false), [['parent','"arm"']]);
    part.parent.value = 'different';
    assert.throws(() => changes(false), /changed/);
});

test('undo and redo use the original document across window and prefab edits', async () => {
    const {readFileSync} = require('node:fs');
    const {runInNewContext} = require('node:vm');
    class Range {
        constructor(...args) {
            if (args.length === 2) [this.start, this.end] = args;
            else [this.start, this.end] = [{character:args[1]}, {character:args[3]}];
        }
    }
    const mod = {};
    runInNewContext(readFileSync(require.resolve('./visual-editor'), 'utf8'), {
        require: name => {
            if (name === 'vscode') return {Range, EndOfLine:{CRLF:2}};
            if (name === './literal-edits') return require(name);
            return {};
        },
        module:mod
    });
    const file = text => {
        const doc = {
            version:1, value:text, positionAt:character => ({character}), offsetAt:p => p.character,
            getText(r) { return this.value.slice(r.start.character,r.end.character); }
        };
        const source = () => ({document:doc, edit:async fn => {
            fn({replace(r, value) {doc.value = doc.value.slice(0,r.start.character) + value + doc.value.slice(r.end.character);}});
            doc.version++;
            return true;
        }});
        return {doc,source};
    };
    const scene = file('a'), kit = file('b');
    const history = mod.exports.sourceHistory(scene.doc, scene.source, () => {});
    const apply = (type, target, text) => history.apply(type, () => true, () => [{
        range:new Range(0,0,0,1), expected:target.doc.value, text
    }], target);
    await apply('move',scene,'A');
    await apply('reparent',kit,'B');
    await apply('undo');
    assert.equal(scene.doc.value + kit.doc.value, 'Ab');
    await apply('undo');
    assert.equal(scene.doc.value + kit.doc.value,'ab');
    await apply('redo');
    await apply('redo');
    assert.equal(scene.doc.value + kit.doc.value,'AB');
    kit.doc.value='manual';
    kit.doc.version++;
    await assert.rejects(apply('undo'), /source has changed/);
    assert.equal(scene.doc.value + kit.doc.value,'Amanual');
});

test('compound edits use the authored part, preserve units and share copy and delete history', () => {
    const {planPlacement} = require('./world-model');
    const at = {line:0,character:10}, range = {start:at,end:at};
    const id = {value:'crate', expected:'"crate"', range};
    const place = {range, fields:{id, prefab:{value:'Battery'}, room:{value:'hall', expected:'"hall"'},
        pose:{value:{space:'space'}, expected:'space.pose(0,0,0)'}, lifetime:{value:'Room',expected:'Life::Room'}}};
    const table = {kind:'Place',rows:[place],range,end:range};
    const colliders = {kind:'Hit',shape:'Piece',variant:'Kind',rows:[],insert:range,import:{range,expected:'',text:'WorldCollider as Hit, '}};
    const entry = {...world, table, colliders};
    const plan = msg => planPlacement(entry, {id:'crate',part:'cell',type:'collider',piece:0,kind:'Box',...msg}, () => '', () => '', '\n');
    const add = plan({action:'add'});
    assert.match(add[0].text, /colliders: \[\n +Hit \{ id: "crate", part: "cell"/);
    assert.equal(add[1].text, 'WorldCollider as Hit, ');
    assert.throws(() => plan({action:'add',part:'missing'}), /authored/);
    assert.match(add[0].text,/shapes: \[Piece \{ kind: Kind::Box/);
    const geometry = {kind:{expected:'Kind::Box',value:'Box',range},
        'map-size':{expected:'Vector2D.new(7px, 8px)',value:[7,8].map(value => ({value,range,expected:value+'px'}))},
        size:{expected:'Vector3D.new(1, 2, 3)',value:[1,2,3].map(value => ({value,range,expected:String(value)}))}};
    const shapes = {kind:'Piece',rows:[{fields:geometry,range}],range,end:range};
    const fields = {id, part:{value:'cell', expected:'"cell"'}, mask:{value:1,expected:'1',range},
        shapes:{expected:'[Piece { kind: Kind::Box }]',value:shapes}};
    entry.colliders = {kind:'Hit',shape:'Piece',variant:'Kind',rows:[{fields,range}],range,end:range};
    const extra = plan({action:'add',kind:'Capsule'});
    assert.match(extra[0].text,/Piece \{ kind: Kind::Capsule/);
    assert.throws(() => plan({action:'add',kind:'invalid'}),/Unknown/);
    assert.throws(() => plan({action:'remove',piece:1}),/existing shape/);
    const update = changes => plan({action:'update',changes});
    assert.deepEqual(update({'map-size':[7,12.5]}),[{range,expected:'8px',text:'12.5px'}]);
    assert.deepEqual(update({mask:0}),[{range,expected:'1',text:'0'}]);
    assert.throws(() => update({kind:'Sphere'}),/diameter/);
    assert.throws(() => update({kind:'Capsule',size:[1,0.5,1]}),/diameter/);
    assert.throws(() => update({kind:'Capsule',size:[1,2,2]}),/diameter/);
    assert.deepEqual(update({kind:'Capsule',size:[1,2,1]}),[
        {range,expected:'Kind::Box',text:'Kind::Capsule'},{range,expected:'3',text:'1'}]);
    assert.throws(() => update({kind:'Sphere',size:[1,1,1],'map-size':[10,11]}),/diameter/);
    const converted = update({kind:'Sphere',size:[1,1,1],'map-size':[7,7]});
    assert.equal(converted.length,4);
    assert.equal(converted[0].text,'Kind::Sphere');
    for (const mask of [-1,0.2,2**32,'0']) assert.throws(() => update({mask}), /32-bit/);
    for (const n of [0,-1,Infinity,NaN]) assert.throws(() => update({'map-size':[1,n]}), /positive/);
    assert.throws(() => update({id:[1,2,3]}), /vector/);
    assert.equal(plan({type:'remove'}).length,2);
    const clone = prefab => plan({type:'duplicate', name:'twin', prefab});
    assert.match(clone('Battery')[1].text, /Hit \{ id: "twin"/);
    assert.equal(clone('Other').length,1);
    fields.mask.value = null;
    assert.throws(() => update({mask:7}),/calculated/);
    assert.throws(() => clone('Battery'), /calculated/);
    entry.colliders = null;
    assert.throws(() => plan({type:'remove'}), /calculated/);
    const source = inspectionSource('{}',entry,1);
    assert(source.includes('stage.map-overlaps') && source.includes('stage.scene-overlaps'));
    assert(!source.includes('.data'));
});

test('box outlines and resize grips follow rotation, camera perspective and authored scale', () => {
    const {geometry,resized} = require('./media/world-colliders');
    const axis = (x,y,k=0) => ({screen_delta:[x,y],perspective:k});
    const q = Math.SQRT1_2;
    const box = {angle:90, mapSize:[24,40], orientation:[0,0,q,q], size:[4,1,2], handles:{
        map:{origin:[50,20],axes:[axis(1,0),axis(0,1)]},
        scene:{origin:[50,20],axes:[axis(10,0),axis(0,12,0.25),axis(2,1)]}
    }};
    const map = geometry(box,'map');
    assert.deepEqual(map.faces.map(p => p.map(Math.round)),[[50,32],[30,20]]);
    assert.equal(resized(map.axes[0],24,12,[0,6]),18);
    const scene = geometry(box,'scene');
    assert(Math.abs(scene.faces[0][1]-36)<1e-6);
    const larger = geometry({...box,size:[6,1,2]},'scene');
    const delta = larger.faces[0].map((n,i) => n-scene.faces[0][i]);
    assert.equal(resized(scene.axes[0],4,2,delta),3);
    assert.equal(geometry({...box,size:[16,1,2]},'scene'),undefined);
    assert.equal(geometry({...box,handles:null},'map'),undefined);
});

test('collider events track both tickets across reordering and recycling', () => {
    const {changes} = require('./media/world-colliders');
    const area = {slot:1, ticket:'9007199254740992'};
    const body = {slot:0, ticket:'1'};
    const sample = {rows:[area,body],contacts:[{view:'scene',sensor:0,body:1}]};
    const reordered = {rows:[body,area],contacts:[{view:'scene',sensor:1,body:0}]};
    assert.deepEqual(changes(sample,reordered),[]);
    const replacement = {...area,ticket:'9007199254740993'};
    assert.deepEqual(changes(sample,{...sample,rows:[replacement,body]}),[
        {area,occupant:body,view:'scene',entering:false},
        {area:replacement,occupant:body,view:'scene',entering:true}
    ]);
});

test('migration preserves calculated fields, aliases and the original document guard', () => {
    const {migrateColliders} = require('./world-model');
    const fields = Object.fromEntries(Object.entries({
        id:'"hero"',part:'"hand"',layer:'2',mask:'root.mask',sensor:'true',
        'map-size':'root.bounds','map-offset':'Vector2D.new(0px,0px)',
        offset:'Vector3D.new(0,0,0)',size:'Vector3D.new(1,2,3)'
    }).map(([k,expected]) => [k,{expected}]));
    const table = {kind:'Hit',shape:'Shape',variant:'ShapeKind',legacy:true,
        rows:[{range:2,fields}], import:{text:'WorldShape as Shape, '}};
    const edits = migrateColliders(table, () => 'old');
    assert.equal(edits[0].expected,'old');
    assert.match(edits[0].text,/mask: root.mask, shapes: \[Shape \{ kind: ShapeKind::Box/);
    assert.match(edits[0].text,/map-size: root.bounds/);
    assert.equal(edits[1],table.import);
    assert.throws(() => migrateColliders(table, () => '/* retain me */'),/comments/);
});

test('projected capsule and sphere outlines enclose the correct round caps', () => {
    const {geometry,fit,resizedShape,previewDimensions} = require('./media/world-colliders');
    const axis = (x,y,k=0) => ({screen_delta:[x,y],perspective:k});
    const box = {kind:'Capsule', angle:0, mapSize:[10,30],
        orientation:[0,0,0,1], size:[2,4,2],handles:{
            map:{origin:[0,0],axes:[axis(1,0),axis(0,1)]},
            scene:{origin:[0,0],axes:[axis(10,0),axis(0,10),axis(0,0,0.5)]}
        }};
    const points = geo => geo.path.slice(1,-1).split('L').map(p => p.split(',').map(Number));
    const map = geometry(box,'map');
    const xy = points(map);
    assert.equal(Math.max(...xy.map(p=>p[0])),5);
    assert.equal(Math.min(...xy.map(p=>p[1])),-15);
    // A perspective sphere's silhouette is larger than its central section.
    const sphere = geometry({...box,kind:'Sphere',size:[2,2,2]},'scene');
    for (const p of points(sphere)) assert(Math.abs(Math.hypot(...p) - 10/Math.sqrt(0.75)) < 1e-5);
    assert.equal(geometry({...box,kind:'Sphere',size:[4,4,4]},'scene'),undefined);
    assert.deepEqual(fit('Sphere',[3,5,2]),[3,3,3]);
    assert.deepEqual(fit('Capsule',[3,1,2]),[3,3,3]);
    const drag = {kind:'Capsule',axis:0,values:[5,25],vertical:1,size:[10,30],axes:map.axes};
    const next = resizedShape(drag,[2,0]);
    assert.deepEqual(next,[7,25]);
    assert.deepEqual(previewDimensions({...drag,next}),[14,32]);
    assert.deepEqual(resizedShape({...drag,axis:1},[0,3]),[5,31]);
});

test('rigid bodies require a root collider and remain attached through copy and delete', () => {
    const {planPlacement} = require('./world-model');
    const at = {line:0,character:10},range={start:at,end:at};
    const field = value => ({value,expected:String(value),range});
    const id = {value:'crate',expected:'"crate"',range};
    const place = {range, fields:{id, prefab:{value:'Battery'},room:{value:'hall', expected:'"hall"'},
        pose:{value:{space:'space'}, expected:'space.pose(0,0,0)'}, lifetime:{value:'Room',expected:'Life::Room'}}};
    const table = {kind:'Place',rows:[place],range,end:range};
    const collider = {range,fields:{id, part:{value:'cell',expected:'"cell"'},sensor:field(false),
        shapes:{value:{rows:[{range,fields:{}}]},expected:'[Shape {kind:Kind::Box}]'}}};
    const entry = {...world, table, colliders:{kind:'Hit',rows:[collider],range,end:range,shape:'Shape',variant:'Kind'},
        bodies:{kind:'Mass',variant:'Mode',rows:[],insert:range,import:{range,expected:'',text:'WorldRigidBody as Mass, '}}};
    const plan = msg => planPlacement(entry,{id:'crate',part:'cell',type:'body',...msg},() => '',() => '  ','\n');
    assert.match(plan({action:'add'})[0].text,/rigid-bodies: \[\n +Mass .*Mode::Planar/);
    assert.throws(() => plan({action:'add',part:'child'}),/placement root/);
    collider.fields.sensor.value = true;
    assert.throws(() => plan({action:'add'}),/body collider/);
    collider.fields.sensor.value = false;
    const values = {mode:'Planar',mass:1,'gravity-scale':1,friction:0.5,restitution:0,
        'lock-rotation':true,velocity:[0,0,0],'angular-velocity':[0,0,0]};
    const fields = {id};
    for (const [key,value] of Object.entries(values)) {
        fields[key] = Array.isArray(value) ? {value:value.map(field),expected:'Vector3D.new(0, 0, 0)'} : field(value);
    }
    fields.mode.expected='Mode::Planar';
    entry.bodies={kind:'Mass',variant:'Mode',rows:[{fields,range}],range,end:range};
    const update = patch => plan({action:'update',values:{...values,...patch}});
    assert.deepEqual(update({mass:2}),[{range,expected:'1',text:'2'}]);
    assert.deepEqual(update({mode:'Spatial',velocity:[0,0,2]}),[
        {range,expected:'Mode::Planar',text:'Mode::Spatial'}, {range,expected:'0',text:'2'}]);
    for (const change of [{velocity:[0,0,1]},{'angular-velocity':[0,0,1]},{mass:0},{restitution:1.2},
        {'gravity-scale':NaN},{friction:-1},{mode:'Other'},{velocity:[]}])
        assert.throws(() => update(change));
    assert.throws(() => plan({type:'collider',piece:0,action:'remove'}),/rigid body/);
    assert.throws(() => plan({type:'collider',piece:0,action:'update',changes:{sensor:true}}),/rigid body/);
    assert.equal(plan({type:'remove'}).length,3);
    const copy = plan({type:'duplicate',name:'twin',prefab:'Battery'});
    assert.equal(copy.length,3);
    assert.match(copy[2].text,/Mass \{ id: "twin".*Mode::Planar/);
    assert.equal(plan({type:'duplicate',name:'twin',prefab:'Other'}).length,1);
    fields.mass.value = null;
    assert.throws(() => update({mass:2}),/calculated/);
    const play = inspectionSource('{}',entry,1);
    assert(play.includes('stage.motions') && !play.includes('xrack-world-step'));
    const edit = inspectionSource('{}',{...entry,rooms:[{name:'hall'}]},1,'hall');
    assert(edit.includes('stage.step-physics()') && edit.includes('stage.apply-impulse(h,v)'));
    assert.throws(() => inspectionSource('xrack-world-impulse',entry,1),/reserved/);
});

test('velocity arrows use the camera derivative, reject near-plane crossings and suppress rest', () => {
    const {arrow} = require('./media/world-dynamics');
    const axis = (screen_delta,perspective=0) => ({screen_delta,perspective});
    const view = {origin:[10,20],axes:[axis([20,0]),axis([0,-10]),axis([0,5],-0.5)]};
    assert.match(arrow(view,[2,0,0]),/^M10,20L18,20/);
    assert.match(arrow(view,[2,0,5]),/^M10,20L26,30/);
    assert.equal(arrow(view,[0,0,0]),undefined);
    assert.equal(arrow(view,[1,2,10]),undefined);
    assert.equal(arrow(null,[1,2,3]),undefined);
});

test('solid contact receivers see opposite normals, stable phases and sleeping peers', () => {
    const {contactView,contactChanges,normalArrow} = require('./media/world-dynamics');
    const runner = {ticket:'9007199254740993'}, dock = {ticket:'4'}, replacement = {ticket:'9007199254740992'};
    const sample = {position:[1,0,0],normal:[0,1,0],mapNormal:[0,-32],impulse:[0,4,0],strength:4};
    const frame = {rows:[runner,dock],impacts:[{body:0,other:1,touching:true,
        points:[sample,{...sample,strength:0.5,impulse:[0,0.5,0]}],strength:4.5}]};
    const [hit] = contactView(frame,0), [other] = contactView(frame,1);
    assert.equal(hit.peer,dock);
    assert.equal(other.peer,runner);
    assert.equal(hit.strength,other.strength);
    assert.deepEqual(other.points[0].normal,[0,-1,0]);
    assert.deepEqual(other.points[1].impulse,[0,-0.5,0]);
    assert.deepEqual(sample.normal,[0,1,0]);
    const map = {origin:[10,20],axes:[{screen_delta:[2,0]},{screen_delta:[0,2]}]};
    assert.match(normalArrow(map,hit.points[0].mapNormal),/^M10,20L10,-9/);
    assert.match(normalArrow(map,other.points[0].mapNormal),/^M10,20L10,49/);
    assert.equal(normalArrow(map,[0,0]),undefined);
    assert.equal(normalArrow(undefined,[0,1,0]),undefined);
    const asleep = {...frame,impacts:[{...frame.impacts[0],points:[],strength:0}]};
    assert.deepEqual(contactChanges(frame,asleep),[]);
    assert.deepEqual(contactChanges(asleep,{...asleep,rows:[replacement,dock]}),[
        {body:runner,other:dock,entering:false},{body:replacement,other:dock,entering:true}
    ]);
    const swept = {...frame,impacts:[{...frame.impacts[0],touching:false}]};
    assert.deepEqual(contactChanges({rows:[],impacts:[]},swept),[]);
    assert.equal(contactView(swept,0)[0].strength,4.5);
    assert.deepEqual(contactChanges(asleep,swept),[{body:runner,other:dock,entering:false}]);
});
