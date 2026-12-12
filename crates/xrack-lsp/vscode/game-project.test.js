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
]) {
    test(component + ' creates a portable preview with its matching playthrough', async () => {
        const parent = await fs.mkdtemp(path.join(os.tmpdir(), 'xrack-preview-template-'));
        try {
            const file = await createGameProject(parent, 'Dispatch', id);
            const project = path.join(parent, 'Dispatch');
            assert.equal(file, path.join(project, id + '.xr'));
            assert.deepEqual((await fs.readdir(project)).sort(), [id + '.xr', id + '.xrtest']);
            const source = await fs.readFile(file, 'utf8');
            assert(source.includes('from "xrack/ui/' + moduleName + '.xr"'));
            assert.doesNotMatch(source, /\.\.\//);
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
