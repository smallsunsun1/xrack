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
