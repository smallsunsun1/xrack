const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const { test } = require('node:test');
const { createGameProject } = require('./game-project');

test('creates a complete game tree and preserves existing projects', async () => {
    const parent = await fs.mkdtemp(path.join(os.tmpdir(), 'xrack-game-project-'));
    try {
        const entry = await createGameProject(parent, 'My game');
        const project = path.join(parent, 'My game');
        assert.equal(entry, path.join(project, 'ui', 'switchyard.xr'));
        const scenario = JSON.parse(await fs.readFile(path.join(project, 'switchyard.xrtest'), 'utf8'));
        assert.equal(path.join(project, scenario.source), entry);
        assert.equal(scenario.component, 'Switchyard');
        assert.ok(scenario.steps.some(step => step.type === 'advance_frames'));
        assert.deepEqual((await fs.readdir(path.dirname(entry))).sort(), ['dock.xrstage', 'ridge.xrstage', 'switchyard.xr']);
        await fs.writeFile(entry, 'local changes');
        await assert.rejects(createGameProject(parent, 'My game'), { code: 'EEXIST' });
        assert.equal(await fs.readFile(entry, 'utf8'), 'local changes');
        await assert.rejects(createGameProject(parent, '../outside'), /folder name/);
    } finally {
        await fs.rm(parent, { recursive: true, force: true });
    }
});

for (const [id, component, moduleName] of [
    ['lane-shift', 'LaneShift', 'navigation_grid'],
    ['switchline', 'Switchline', 'cooperative_navigation'],
    ['passing-bay', 'PassingBay', 'cooperative_motion'],
    ['prism-link', 'PrismLink', 'spawn_pool'],
]) {
    test(component + ' creates a portable preview with its matching playthrough', async () => {
        const parent = await fs.mkdtemp(path.join(os.tmpdir(), 'xrack-preview-template-'));
        try {
            const file = await createGameProject(parent, 'Dispatch', id);
            const project = path.join(parent, 'Dispatch');
            assert.equal(file, path.join(project, id + '.xr'));
            const extras = id === 'prism-link' ? ['prism-pieces.xr'] : [];
            assert.deepEqual((await fs.readdir(project)).sort(), [id + '.xr', id + '.xrtest', ...extras].sort());
            const source = await fs.readFile(file, 'utf8');
            assert(source.includes('from "xrack/ui/' + moduleName + '.xr"'));
            assert.doesNotMatch(source, /\.\.\//);
            for (const module of extras) {
                assert(source.includes('from "' + module + '"'));
                const text = await fs.readFile(path.join(project, module), 'utf8');
                assert.match(text, /export component PrismPiece inherits SceneView3D/);
                assert.match(text, /export component PrismTile inherits Rectangle/);
                assert.doesNotMatch(text, /\.\.\//);
            }
            const scenario = JSON.parse(await fs.readFile(path.join(project, id + '.xrtest'), 'utf8'));
            assert.equal(scenario.source, path.basename(file));
            assert.equal(scenario.component, component);
            await assert.rejects(createGameProject(parent, 'Dispatch', id), { code: 'EEXIST' });
            await assert.rejects(createGameProject(parent, 'Broken', '../outside'), /Unknown game template/);
            assert.deepEqual(await fs.readdir(parent), ['Dispatch']);
        } finally {
            await fs.rm(parent, { recursive: true, force: true });
        }
    });
}

const { checkpointIndex } = require('./checkpoint');

test('checkpoint references use earlier steps, JSON escaping and exact source ranges', () => {
    const steps = [
        { type: 'expect_property', name: 'state', value: [{ type: 'checkpoint', name: 'fake' }] },
        { type: 'restore_checkpoint', name: 'late' },
        { name: '🚋 "station"', type: 'checkpoint' },
        { type: 'checkpoint', name: 'station' },
        { type: 'checkpoint', name: 'station' },
        { type: 'expect_checkpoint', name: '🚋 "station"' },
        { type: 'checkpoint', name: 'late' },
    ];
    const text = JSON.stringify({ steps }, null, 2);
    const data = checkpointIndex(text);
    const reference = data.at(text.lastIndexOf('🚋') + 1);
    assert.equal(reference.step, 6);
    const declaration = data.definition(reference);
    assert.equal(declaration.step, 3);
    assert.equal(JSON.parse('"' + text.slice(declaration.start, declaration.end) + '"'), steps[2].name);
    assert.deepEqual(data.candidates(reference).map(x => x.step), [3, 4]);
    assert.deepEqual(data.candidates(declaration), []);
    assert.equal(data.definition(data.at(text.indexOf('late'))), undefined);
    assert.deepEqual(data.problems.map(problem => problem.entry.step), [2, 5]);
    assert.equal(data.at(text.indexOf('fake')), undefined);
    assert.equal(data.at(text.indexOf('state')), undefined);
});

test('offers checkpoint names while typing incomplete references and ignores non-step fields', () => {
    for (const suffix of ['"', '"ex', '"ex"', '"ex"}]}']) {
        const text = '{"steps":[{"type":"checkpoint","name":"exit"},{"type":"restore_checkpoint","name":' + suffix;
        const data = checkpointIndex(text);
        const entry = data.at(text.length - suffix.length + 1);
        assert.deepEqual(data.candidates(entry).map(item => item.name), ['exit']);
        assert.equal(entry.closed, suffix.length > 3);
    }
    assert.deepEqual(checkpointIndex('{"steps":{} }').problems, []);
    assert.deepEqual(checkpointIndex('{"steps":[null,23,{}]}').problems, []);
});

test('the JSON schema exposes game ticks and all checkpoint operations', () => {
    const shapes = require('./schemas/xrtest.schema.json').properties.steps.items.oneOf;
    const properties = name => shapes.find(step => step.properties.type.const === name).properties;
    assert.equal(properties('advance_ticks').ticks.minimum, 1);
    for (const type of ['checkpoint', 'restore_checkpoint', 'expect_checkpoint']) {
        assert(!new RegExp(properties(type).name.pattern).test('  '));
    }
});
