const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const { test } = require('node:test');
const { createGameProject, loadCatalog } = require('./game-project');

test('all catalog entries and aliases create the declared files', async t => {
    const catalog = await loadCatalog();
    const parent = await fs.mkdtemp(path.join(os.tmpdir(), 'xrack-templates-'));
    t.after(() => fs.rm(parent, { recursive: true, force: true }));
    for (const template of catalog.templates) {
        for (const id of [template.id, ...(template.aliases ?? [])]) {
            const root = path.join(parent, id);
            assert.equal(await createGameProject(parent, id, id), path.join(root, template.entry));
            for (const [file, index] of Object.entries(template.files)) {
                const actual = await fs.readFile(path.join(root, file));
                assert.ok(actual.length > 0, file);
                if (catalog.mode === 'packed') assert.deepEqual(actual, Buffer.from(catalog.payload[index]), file);
            }
        }
    }
    await assert.rejects(createGameProject(parent, 'unknown', '../basic'), /Unknown game template/);
    await assert.rejects(fs.stat(path.join(parent, 'unknown')), { code: 'ENOENT' });
});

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
    ['orbit-yard', 'OrbitYard', 'spawn_pool'],
    ['twin-run', 'TwinRun', 'character_motor'],
    ['step-deck', 'StepDeck', 'foot_ik'],
    ['animation-relay', 'AnimationRelay', 'animation_graph'],
    ['crane-loop', 'CraneLoop', 'ik_track'],
    ['sky-rings', 'SkyRings', 'property_animation'],
    ['prism-stage', 'PrismStage', 'animation_clips'],
    ['pocket-port', 'PocketPort', 'game_world'],
    ['pose-echo', 'PoseEcho', 'animation_retarget3d'],
    ['prism-link', 'PrismLink', 'spawn_pool'],
]) {
    test(component + ' creates a portable preview with its matching playthrough', async () => {
        const parent = await fs.mkdtemp(path.join(os.tmpdir(), 'xrack-preview-template-'));
        try {
            const file = await createGameProject(parent, 'Dispatch', id);
            const project = path.join(parent, 'Dispatch');
            assert.equal(file, path.join(project, id + '.xr'));
            const courier = id === 'twin-run' || id === 'step-deck';
            const extras = id === 'pocket-port' ? ['courier.gltf', 'port-kit.xr']
                : id === 'prism-stage' ? ['courier.gltf', 'amber-fox.gltf', 'dance-library.xr']
                : id === 'sky-rings' ? ['courier.gltf']
                : id === 'crane-loop' ? ['ik-arm.gltf']
                : id === 'animation-relay' ? ['courier.gltf','runner-atlas.png','animated-panel.glb','motion-courier.gltf']
                : id === 'pose-echo' ? ['courier.gltf', 'amber-fox.gltf']
                : id === 'prism-link' ? ['prism-pieces.xr'] : courier ? ['courier.gltf', 'runner-rig.xr'] : [];
            assert.deepEqual((await fs.readdir(project)).sort(), [id + '.xr', id + '.xrtest', ...extras].sort());
            const source = await fs.readFile(file, 'utf8');
            assert(source.includes('from "xrack/ui/' + moduleName + '.xr"'));
            assert.doesNotMatch(source, /\.\.\//);
            if (id === 'sky-rings') {
                assert(source.includes('@mesh-url("courier.gltf")'));
                const rig = JSON.parse(await fs.readFile(path.join(project, 'courier.gltf'), 'utf8'));
                assert(rig.nodes.some(node => node.name === 'Drive'));
            }
            if (id === 'crane-loop') {
                assert(source.includes('@mesh-url("ik-arm.gltf")'));
                const arm = JSON.parse(await fs.readFile(path.join(project,'ik-arm.gltf'),'utf8'));
                assert(arm.nodes.some(n=>n.name==='Tip'));
            }
            if (id === 'animation-relay') {
                for (const file of extras) assert(source.includes('"' + file + '"'));
                assert.equal((await fs.readFile(path.join(project,'animated-panel.glb'))).toString('ascii',0,4), 'glTF');
            }
            if (id === 'pose-echo') {
                const [actor, target] = await Promise.all(extras.map(async file =>
                    JSON.parse(await fs.readFile(path.join(project, file), 'utf8'))));
                assert(actor.animations.length >= 4);
                assert.equal(target.animations?.length ?? 0, 0);
                assert(target.skins[0].joints.length > actor.skins[0].joints.length);
                assert(target.buffers.every(buffer => buffer.uri.startsWith('data:')));
                assert(target.nodes.some(node => node.name === 'Waist mount'));
            }
            if (courier) {
                if (id === 'twin-run') assert(source.includes('from "xrack/ui/character_animation.xr"'));
                assert(source.includes('@mesh-url("courier.gltf")'));
                const rig = JSON.parse(await fs.readFile(path.join(project, 'courier.gltf'), 'utf8'));
                assert(rig.skins[0].joints.length > 10);
                assert(rig.animations.some(clip => clip.name === 'Wave'));
                assert(rig.buffers.every(buffer => buffer.uri.startsWith('data:')));
                assert.deepEqual(rig.animations.slice(0, 7).map(clip => clip.name),
                    ['Idle', 'Walk', 'Run', 'Rise', 'Fall', 'Land', 'Brace']);
            }
            for (const module of extras.filter(file => file.endsWith('.xr'))) {
                assert(source.includes('from "' + module + '"'));
                const text = await fs.readFile(path.join(project, module), 'utf8');
                if (id === 'pocket-port') {
                    assert.match(text, /export component PortKit inherits Object/);
                    assert(text.includes('from "xrack/ui/game_world.xr"'));
                    assert(text.includes('id: "Battery"'));
                    assert(source.includes('@mesh-url("courier.gltf")'));
                } else if (id === 'prism-stage') {
                    assert.match(text, /export component DanceLibrary inherits Object/);
                    assert(text.includes('from "xrack/ui/animation_clips.xr"'));
                    assert(text.includes('name: "Vault"'));
                } else if (courier) {
                    assert.match(text, /export component RunnerRig inherits Rectangle/);
                    assert(text.includes('from "xrack/ui/skeleton2d.xr"'));
                } else {
                    assert.match(text, /export component PrismPiece inherits SceneView3D/);
                    assert.match(text, /export component PrismTile inherits Rectangle/);
                }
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

test('mobile scenarios describe insets, keyboard bounds, lifecycle and Back', () => {
    const schema = require('./schemas/xrtest.schema.json');
    const steps = schema.properties.steps.items.oneOf;
    const step = name => steps.find(item => item.properties.type.const === name);
    assert.equal(step('set_viewport').properties.safe_area.minItems, 4);
    assert.equal(step('show_keyboard').properties.bounds.$ref, '#/definitions/keyboard');
    assert.equal(schema.definitions.keyboard.items[2].exclusiveMinimum, 0);
    assert.deepEqual(step('hide_keyboard').required, ['type']);
    assert.deepEqual(step('set_application_state').properties.state.enum,
        ['active', 'inactive', 'background']);
    assert.equal(step('system_back').properties.handled.type, 'boolean');
    assert.equal(step('submit_editor').properties.accepted.type, 'boolean');
    assert.equal(step('expect_in_view').properties.min_height.minimum, 0);
});
