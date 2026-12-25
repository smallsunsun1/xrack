const assert = require('node:assert/strict');
const { EventEmitter, once } = require('node:events');
const files = require('node:fs/promises');
const Module = require('node:module');
const os = require('node:os');
const path = require('node:path');
const { test } = require('node:test');
const { pathToFileURL } = require('node:url');
const { runInNewContext } = require('node:vm');
const { createSimulationControls } = require('./media/preview-simulation');

test('a stage preview uses the current draft to choose its player', () => {
    const load = Module._load;
    let stagePreview;
    try {
        delete require.cache[require.resolve('./preview')];
        Module._load = (name, ...args) => name === 'vscode' ? {} : load(name, ...args);
        ({ stagePreview } = require('./preview'));
    } finally {
        Module._load = load;
        delete require.cache[require.resolve('./preview')];
    }
    let draft = '// xrack: turn-grid\nS . G';
    const filename = path.join(os.tmpdir(), 'yard "west".xrstage');
    const doc = { uri: { fsPath: filename }, getText: () => draft };
    const turns = stagePreview(doc);
    assert.equal(path.dirname(turns.filename), path.dirname(filename));
    assert.equal(turns.draft, draft);
    assert.equal(turns.startup, 'initialize');
    assert.match(turns.rejectedDraft, /both units/);
    assert(turns.source.includes('inherits GridTurnGame'));
    assert(turns.source.includes(JSON.stringify('./' + path.basename(filename))));
    draft = 'S . G';
    const ordinary = stagePreview(doc);
    assert.equal(ordinary.draft, draft);
    assert.equal(ordinary.startup, 'load-stage');
    assert.match(ordinary.rejectedDraft, /rover/);
    assert(ordinary.source.includes('inherits TileStagePlayer'));
    draft = '// xrack: play "./game room.xr" RidgeGame\nS . G';
    const linked = stagePreview(doc);
    assert.equal(linked.draft, draft);
    assert.equal(linked.startup, 'load-stage');
    assert(linked.source.includes('import { RidgeGame as LinkedStageGame } from "./game room.xr"'));
    assert(linked.source.includes('inherits LinkedStageGame'));
    assert(linked.source.includes(JSON.stringify('./' + path.basename(filename))));
    draft = '// xrack: play "/game.xr" RidgeGame\nS . G';
    assert.throws(() => stagePreview(doc), /relative .xr path/);
    draft = '// xrack: play "./game.xr" RidgeGame\n// xrack: play "./other.xr" Dock\nS . G';
    assert.throws(() => stagePreview(doc), /one XRack play directive/);
});

test('exports a snapshot only after the current preview chooses a destination', async () => {
    const directory = await files.mkdtemp(path.join(os.tmpdir(), 'xrack-preview-export-'));
    try {
        const source = path.join(directory, 'draft.txt');
        const destination = path.join(directory, 'report.txt');
        await files.writeFile(source, 'First draft 巡检');
        await files.writeFile(destination, 'Previous report');
        let current = true;
        let cancel = true;
        const vscode = { Uri: { file: fsPath => ({ fsPath }) }, window: {
            async showSaveDialog({ defaultUri }) {
                assert.equal(defaultUri.fsPath, destination);
                if (cancel) return undefined;
                await files.writeFile(source, 'Edited while choosing the destination');
                return { fsPath: destination };
            },
        } };
        const load = Module._load;
        let presentNativeDialog;
        try {
            delete require.cache[require.resolve('./preview')];
            Module._load = (name, ...args) => name === 'vscode' ? vscode : load(name, ...args);
            ({ presentNativeDialog } = require('./preview'));
        } finally {
            Module._load = load;
            delete require.cache[require.resolve('./preview')];
        }
        const request = {
            kind: 'file', save: true, filters: [], file_name: 'report.txt', export_source: source,
        };
        assert.deepEqual(await presentNativeDialog(request, directory), { outcome: 'canceled' });
        assert.equal(await files.readFile(destination, 'utf8'), 'Previous report');
        cancel = false;
        assert.deepEqual(await presentNativeDialog(request, directory, () => current), { outcome: 'exported' });
        assert.equal(await files.readFile(destination, 'utf8'), 'First draft 巡检');
        current = false;
        assert.deepEqual(await presentNativeDialog(request, directory, () => current), { outcome: 'canceled' });
        assert.equal(await files.readFile(destination, 'utf8'), 'First draft 巡检');
    } finally {
        await files.rm(directory, { recursive: true, force: true });
    }
});

test('preview watches stop at changes, at the step limit and on view replacement', () => {
    const elements = {
        'simulation-values': { children: [], replaceChildren(...children) { this.children = children; } },
    };
    const document = {
        getElementById: id => elements[id] ??= {},
        createElement: () => ({
            dataset: {},
            append(...children) { this.lastElementChild = children.at(-1); },
            setAttribute(name, value) { this[name] = value; },
        }),
    };
    const commands = [];
    let view = 101;
    const simulation = createSimulationControls(document, command => commands.push(command), () => view);
    const rows = elements['simulation-values'];
    const next = elements['watch-simulation'];
    const step = elements['step-simulation'];
    const sample = (steps, hits = '0') => simulation.show({
        paused: true, steps, clocks: [{ tick: String(steps), rate: 30, scale: 1 }],
        values: [['age', String(steps)], ['hits', hits]],
    });
    simulation.show({ paused: true, steps: 0, clocks: [], values: [
        ['phase', '0.7536231884057965'], ['pose', 'O(0, 0, 0) X(1, 0, 0) Y(0, 1, 0) Z(0, 0, 1)'],
    ] });
    assert.deepEqual(rows.children.map(row => row.dataset.wide), ['pair', 'full']);
    sample(0);
    const hits = rows.children[1];
    assert.equal(next.hidden, true);
    hits.onclick();
    assert.equal(hits['aria-pressed'], 'true');
    next.onclick();
    assert.equal(step.disabled, true);
    sample(0); // duplicate redraw
    sample(1);
    sample(2);
    sample(3, '1');
    assert.deepEqual(commands.map(c => c.expectedSteps), [0, 1, 2]);
    assert.ok(commands.every(c => c.type === 'step_simulation' && c.inputView === 101));
    assert.equal(rows.children[1], hits);
    assert.equal(hits.lastElementChild.textContent, '1');
    assert.equal(hits.className, 'changed');
    assert.equal(step.disabled, false);
    assert.equal(next.textContent, 'Next change');

    next.onclick();
    assert.equal(next.textContent, 'Stop');
    next.onclick();
    sample(4, '1'); // one outstanding request completes after Stop
    assert.equal(commands.length, 4);
    next.onclick();
    for (let n = 5; n <= 124; ++n) sample(n, '1');
    assert.equal(commands.length, 124);
    assert.match(elements['watch-result'].textContent, /hits unchanged after 120/);
    assert.equal(step.disabled, false);
    next.onclick();
    simulation.show({ paused: true, steps: 125, clocks: [], values: [] });
    assert.equal(commands.length, 125);
    assert.equal(next.hidden, true);
    sample(126);
    rows.children[0].onclick();
    next.onclick();
    view = 102;
    sample(127);
    assert.equal(commands.length, 126);
    assert.equal(next.hidden, true);
    rows.children[1].onclick();
    next.onclick();
    sample(0);
    assert.equal(next.hidden, true);
    assert.equal(commands.length, 127);
    rows.children[1].onclick();
    next.onclick();
    simulation.show({ paused: false });
    assert.equal(rows.children.length, 0);
    assert.equal(next.hidden, true);
    assert.equal(step.hidden, true);
    sample(0);
    rows.children[0].onclick();
    next.onclick();
    simulation.cancel();
    sample(1);
    assert.equal(next.textContent, 'Next change');
    assert.equal(commands.length, 129);
});

test('paused timeline guards obsolete cursors and preserves watches across Back', () => {
    const elements = {
        'simulation-values': { children: [], replaceChildren(...items) { this.children = items; } },
    };
    const element = () => ({
        dataset: {},
        append(...children) { this.lastElementChild = children.at(-1); },
        setAttribute(key, value) { this[key] = value; },
    });
    const document = { getElementById: id => elements[id] ??= element(), createElement: element };
    let view = 17;
    const sent = [];
    const controls = createSimulationControls(document, message => sent.push(message), () => view);
    const record = elements['record-simulation'], back = elements['history-back'];
    const forward = elements['history-forward'], range = elements['history-range'];
    const sample = (steps, timeline) => controls.show({
        paused: true, steps, clocks: [], values: [['count', String(steps)]], timeline,
    });
    sample(0, undefined);
    assert.equal(elements['game-timeline'].hidden, true);
    sample(0, { recording: false, count: 0, index: 0, revision: 0 });
    assert.equal(elements['game-timeline'].hidden, false);
    assert.equal(back.hidden, true);
    record.onclick();
    assert.deepEqual(sent.pop(), { type: 'record_simulation', enabled: true, inputView: 17, revision: 0 });
    sample(2, { recording: true, count: 3, index: 2, revision: 7 });
    assert.equal(record.textContent, 'Clear history');
    assert.equal(range.max, '2');
    assert.equal(range.value, '2');
    assert.equal(forward.disabled, true);
    assert.equal(back.disabled, false);
    elements['simulation-values'].children[0].onclick();
    back.onclick();
    assert.deepEqual(sent.pop(), { type: 'seek_simulation', index: 1, inputView: 17, revision: 7 });
    sample(1, { recording: true, count: 3, index: 1, revision: 8 });
    assert.equal(elements['simulation-values'].children[0]['aria-pressed'], 'true');
    forward.onclick();
    assert.equal(sent.pop().index, 2);
    range.value = '0';
    range.oninput();
    assert.equal(elements['history-counter'].textContent, '1 / 3');
    assert.equal(sent.length, 0);
    range.onchange();
    assert.equal(range.value, '1');
    assert.deepEqual(sent.pop(), { type: 'seek_simulation', index: 0, inputView: 17, revision: 8 });
    for (const value of ['-1', '9', 'NaN', '0.25']) { range.value = value; range.onchange(); }
    assert.equal(sent.length, 0);
    elements['watch-simulation'].onclick();
    assert(back.disabled && forward.disabled && range.disabled && record.disabled);
    assert.equal(sent.pop().type, 'step_simulation');
    controls.cancel();
    assert.equal(back.disabled, false);
    controls.showNotice('Rejected save');
    assert.equal(elements['history-notice'].textContent, 'Rejected save');
    assert.equal(elements['history-notice'].hidden, false);
    view = 18;
    back.onclick();
    assert.equal(sent.length, 0);
    sample(0, { recording: false, count: 0, index: 0, revision: 9, notice: 'History cleared' });
    assert(range.hidden);
    assert.equal(elements['history-notice'].textContent, 'History cleared');
    controls.show({ paused: false });
    assert.equal(elements['game-timeline'].hidden, true);
});

test('keeps the activated frame interactive when a newer edit fails', { timeout: 5000 }, async () => {
    const events = new EventEmitter();
    const messages = [];
    const disposable = () => ({ dispose() {} });
    const uri = fsPath => ({ fsPath, scheme: 'file', toString: () => pathToFileURL(fsPath).href });
    const fileName = path.join(os.tmpdir(), 'probe.xr');
    let text = 'valid';
    const document = { fileName, uri: uri(fileName), languageId: 'xrack', getText: () => text };
    const on = name => listener => {
        events.on(name, listener);
        return { dispose: () => events.off(name, listener) };
    };
    const panel = {
        webview: {
            asWebviewUri: value => value,
            onDidReceiveMessage: on('incoming'),
            postMessage(message) {
                messages.push(message);
                events.emit(message.status, message);
                if (message.image) events.emit('previewFrame', message);
                if (message.sceneEdit) events.emit('sceneEdit', message.sceneEdit);
                if (message.sceneInstanceError) events.emit('sceneInstanceError', message);
                if (message.sceneMeasurement) events.emit('sceneMeasurement', message);
                if (message.gamepadAcknowledged) events.emit('gamepadAck', message.gamepadAcknowledged);
            },
        },
        onDidDispose: on('dispose'),
    };
    let openPreview;
    const vscode = {
        Uri: { joinPath: (value, ...parts) => uri(path.join(value.fsPath, ...parts)) },
        ViewColumn: { Beside: 2 },
        commands: { registerCommand: (_, command) => { openPreview = command; } },
        window: { activeTextEditor: { document }, createWebviewPanel: () => panel },
        workspace: {
            textDocuments: [document],
            getWorkspaceFolder: () => undefined,
            getConfiguration: () => ({ get: (_, fallback) => fallback }),
            createFileSystemWatcher: () => ({
                ...disposable(), onDidCreate: disposable, onDidChange: disposable, onDidDelete: disposable,
            }),
            onDidChangeTextDocument: on('edit'),
            onDidSaveTextDocument: disposable,
            onDidCloseTextDocument: disposable,
        },
    };
    const nodeReference = '@xrack-node/0000000000000001/0000000000000002/mesh';
    let instanceRow = 2;
    const clockActions = [];
    const simulation = { paused: false, steps: 0, clocks: [], values: [] };
    class PreviewProcess {
        alive = true;

        request(message) {
            switch (message.type) {
                case 'load':
                    if (message.text === 'invalid') return { error: 'syntax error' };
                    return { image: 'image', size: [120, 80], component: 'Probe', components: ['Probe'],
                        inputs: [], scene_editing: true, gamepad_enabled: true };
                case 'gamepad':
                    events.emit('gamepadRequest', message.input);
                    return {};
                case 'activate':
                    return new Promise(resolve => events.emit('activating', resolve, message.scene_selection));
                case 'click':
                    events.emit('previewInput', message);
                    if (message.x === 12) return { window_closed: true };
                    return { image: 'clicked', size: [120, 80], next_frame_ms: 0 };
                case 'frame':
                    return { image: 'animated', size: [120, 80] };
                case 'pointer':
                    events.emit('previewInput', message);
                    return {};
                case 'select_window':
                    return { image: 'selected-window', size: [140, 80], window: message.window, simulation };
                case 'record_simulation':
                case 'seek_simulation':
                    clockActions.push(message.type);
                    return {
                        image: 'history-' + clockActions.length, size: [140, 80],
                        simulation: {
                            ...simulation, values: [], timeline: { count: 2, index: message.index ?? 1,
                                revision: message.revision + 1, recording: true },
                        },
                    };
                case 'pause_simulation':
                case 'step_simulation':
                    clockActions.push(message.type);
                    simulation.paused = message.paused ?? simulation.paused;
                    if (message.type === 'step_simulation') simulation.steps++;
                    return {
                        image: 'clock-' + clockActions.length, size: [140, 80],
                        simulation: { ...simulation, values: [['hits', String(simulation.steps)]],
                            timeline: { recording: false, index: 0, count: 0, revision: 0 } },
                    };
                case 'scale':
                    if (message.scale === 3) return { image: 'resized', size: [140, 80] };
                    instanceRow = 6;
                    return { image: 'scaled', size: [120, 80], scene_editing: true };
                case 'frame_scene_selection':
                    assert.deepEqual(message.viewport_path, [0]);
                    assert.equal(message.row, 6);
                    assert.deepEqual(message.instance, [-1, 1]);
                    return { image: 'framed', size: [120, 80], scene_editing: true,
                        camera_framed: true, camera_overridden: true };
                case 'use_scene_camera':
                    assert.deepEqual(message, { type: 'use_scene_camera', viewport_path: [0], row: 4, id: 'side-eye' });
                    return { image: 'side-eye', size: [120, 80], scene_editing: true, camera_overridden: true };
                case 'measure_scene_point':
                    assert.equal(message.x, 32);
                    assert.equal(message.y, 24);
                    assert.equal(message.follow_surface, true);
                    return { scene_measurement: {
                        point_count: 3, total_distance: 4.5, segment_length: 2.0, angle_degrees: 90,
                        tracked_count: 2,
                        overlay: { clip: [[10, 10], [100, 10], [100, 74], [10, 74]],
                            markers: [[24, 20], [32, 24], [32, 34]],
                            segments: [[[24, 20], [32, 24]], [[32, 24], [32, 34]]],
                            angle_arc: [[[26, 21], [27, 23]], [[27, 23], [32, 29]]] },
                    } };
                case 'undo_scene_measurement':
                    return { scene_measurement: { point_count: 2, total_distance: 2.5, segment_length: 2.5 } };
                case 'clear_scene_measurement':
                    return { scene_measurement: { point_count: 0, total_distance: 0, segment_length: 0 } };
                case 'reset_scene_camera':
                    return { image: 'restored', size: [120, 80], scene_editing: true, camera_framed: false };
                case 'navigate_scene_camera':
                    assert.deepEqual(message.orbit, [18, -7]);
                    assert.deepEqual(message.pan, [8, 3]);
                    assert.equal(message.zoom, -20);
                    return { image: 'navigated', size: [120, 80], scene_editing: true,
                        camera_framed: true, camera_overridden: true };
                case 'select_scene_node':
                    assert.deepEqual(message.viewport_path, [0]);
                    assert.equal(message.row, 4);
                    assert.equal(message.id, 'side-eye');
                    return { scene_object: {
                        id: 'side-eye', kind: 'Camera3D', viewport_path: [0], row: 4, camera_available: true,
                    } };
                case 'select_scene_instance':
                    assert.deepEqual(message.viewport_path, [0]);
                    if (message.node_reference === undefined) assert.equal(message.row, 2);
                    else assert.equal(message.node_reference, nodeReference);
                    assert.equal(message.mesh_node, -1);
                    if (message.index === 8) return {};
                    assert.equal(message.index, 1);
                    return { scene_object: {
                        id: 'mesh/body', tree_id: 'mesh', kind: 'Model3D',
                        row: instanceRow, node_reference: nodeReference, viewport_path: [0], instance: true,
                        instance_options: { count: 2, mesh_node: -1, index: 1 },
                        instance_anchor: [31, 24],
                        outline: [[20, 12], [42, 12], [42, 36], [20, 36]],
                        frameable: true,
                    } };
                default:
                    assert.fail(`Unexpected request: ${message.type}`);
            }
        }
        stop() {}
    }
    const load = Module._load;
    let registerPreview;
    try {
        Module._load = (name, ...args) => {
            if (name === 'vscode') return vscode;
            if (name === './preview-process') return { PreviewProcess };
            return load(name, ...args);
        };
        ({ registerPreview } = require('./preview'));
    } finally {
        Module._load = load;
    }
    registerPreview({
        subscriptions: [],
        asAbsolutePath: item => item.startsWith('server') ? process.execPath : path.join(os.tmpdir(), item),
        extensionUri: uri(os.tmpdir()),
        globalStorageUri: uri(os.tmpdir()),
    });
    await openPreview();
    try {
        const activating = once(events, 'activating');
        assert.match(panel.webview.html, /<script nonce="[a-f0-9]+" src="[^"]*preview-client\.js"><\/script>/);
        const script = await files.readFile(path.join(__dirname, 'media', 'preview-client.js'), 'utf8');
        const svgAttributes = new Map();
        const polygonAttributes = new Map();
        const svg = {
            style: {},
            querySelector: () => ({ setAttribute: (name, value) => polygonAttributes.set(name, value) }),
            setAttribute: (name, value) => svgAttributes.set(name, value),
            toggleAttribute(name, force) { this[name] = force; },
        };
        const bounds = { left: 34, top: 55, width: 240, height: 160 };
        const imageListeners = new Map();
        const editorListeners = new Map();
        let editorFocused = false;
        const windowListeners = new Map();
        const imageCommands = [];
        let recordImageCommands = false;
        const measureAttributes = new Map();
        const measureSvg = {
            style: {},
            toggleAttribute(name, value) { this[name] = value; },
            setAttribute: (name, value) => measureAttributes.set(name, value),
        };
        const elements = {
            'scene-outline': svg,
            'use-scene-camera': {},
            'scene-measure-overlay': measureSvg,
            'scene-measure-mask': { setAttribute() {} },
            'scene-measure-markers': { setAttribute() {} },
            'scene-measure-lines': { setAttribute: (name, value) => measureAttributes.set(name, value) },
            'scene-measure-angle': { setAttribute: (_, value) => measureAttributes.set('arc', value) },
            'scene-measure-status': {},
            'scene-measure-undo': {},
            'scene-measure-clear': {},
            snapshot: {
                addEventListener: (type, listener) => imageListeners.set(type, listener),
                getBoundingClientRect: () => bounds,
                setPointerCapture() {},
            },
            editor: {
                style: {},
                addEventListener: (type, listener) => editorListeners.set(type, listener),
                focus() { editorFocused = true; },
            },
            canvas: { addEventListener() {}, getBoundingClientRect: () => ({ left: 10, top: 20, right: 310, bottom: 220, width: 300, height: 200 }) },
        };
        const webview = {
            acquireVsCodeApi: () => ({
                postMessage(message) {
                    if (recordImageCommands) imageCommands.push(message);
                    else events.emit('incoming', message);
                },
            }),
            createSimulationControls,
            setTimeout,
            document: { addEventListener() {}, getElementById: id => elements[id] ?? { addEventListener() {} } },
            navigator: { platform: 'MacIntel' },
            ResizeObserver: class { observe() {} },
            window: { addEventListener: (type, listener) => windowListeners.set(type, listener),
                matchMedia: () => ({ addEventListener() {} }) },
        };
        runInNewContext(script + `
            this.setOutline = (selection, selectedFrame, editing = true) => {
                sceneSelection = selection;
                frame = selectedFrame;
                editingScene = editing;
                logicalWidth = 120;
                logicalHeight = 80;
                positionSceneOutline();
            };
            this.setTestMeasurement = (measurement, selectedFrame, editing = true) => {
                editingScene = editing;
                frame = selectedFrame;
                sceneMeasurement = measurement;
                positionSceneMeasurement();
            };
            this.positionIme = area => { imeArea = area; positionEditor(); };
            this.beginInputTest = (inputFrame, view) => {
                editingScene = false;
                dynamic = true;
                skipClick = false;
                frame = inputFrame;
                inputView = view;
                logicalWidth = 120;
                logicalHeight = 80;
            };
        `, webview, { filename: 'xrack-preview-webview.js', timeout: 1000 });
        const [activate] = await activating;
        assert.equal(messages.some(message => message.image), false);

        const failed = once(events, 'Preview unavailable');
        text = 'invalid';
        events.emit('edit', { document, contentChanges: [{}] });
        activate({});
        assert.equal((await failed)[0].error, 'syntax error');
        const frame = messages.find(message => message.image);
        assert.equal(frame?.status, 'Live preview');
        webview.beginInputTest(frame.frame, frame.inputView);
        webview.window.devicePixelRatio = 2;
        webview.positionIme([20, 10, 14]);
        const caretStyle = elements.editor.style;
        assert.deepEqual([caretStyle.left, caretStyle.top, caretStyle.height, caretStyle.lineHeight],
            ['74px', '75px', '28px', '28px']);
        webview.positionIme([220, 160, 12]);
        assert.deepEqual([caretStyle.left, caretStyle.top], ['309px', '196px']);
        webview.positionIme([-120, -90, 12]);
        assert.deepEqual([caretStyle.left, caretStyle.top], ['10px', '20px']);
        webview.positionIme(undefined);
        assert.deepEqual([caretStyle.left, caretStyle.top, caretStyle.height, caretStyle.lineHeight], ['', '', '', '']);
        delete webview.window.devicePixelRatio;
        await new Promise(resolve => setImmediate(resolve));
        assert.ok(frame.gamepadTarget);
        const delivered = once(events, 'gamepadRequest');
        const ack = once(events, 'gamepadAck');
        const input = { reset: true, samples: [] };
        events.emit('incoming', { type: 'gamepad', target: frame.gamepadTarget, batch: 1, input });
        assert.deepEqual(await delivered, [input]);
        assert.deepEqual(await ack, [{ target: frame.gamepadTarget, batch: 1 }]);
        let stale = false;
        events.once('gamepadRequest', () => { stale = true; });
        const staleAck = once(events, 'gamepadAck');
        events.emit('incoming', { type: 'gamepad', target: frame.gamepadTarget + 1, batch: 2, input });
        await staleAck;
        assert.equal(stale, false);
        events.emit('incoming', { type: 'scene_edit_mode', enabled: true });
        const edit = once(events, 'sceneEdit');
        const address = { type: 'select_scene_instance', frame: frame.frame, viewport_path: [0], row: 2, mesh_node: -1 };
        events.emit('incoming', { ...address, index: 1 });
        const [{ selection }] = await edit;
        assert.deepEqual(selection.point, { x: 31, y: 24, frame: frame.frame });
        assert.deepEqual(selection.outline, {
            corners: [[20, 12], [42, 12], [42, 36], [20, 36]], frame: frame.frame,
        });
        webview.setOutline(selection, frame.frame);
        recordImageCommands = true;
        const clickImage = imageListeners.get('click');
        assert.ok(clickImage);
        clickImage({ button: 0, clientX: 90, clientY: 90 });
        clickImage({ button: 0, clientX: 90, clientY: 90, shiftKey: true });
        recordImageCommands = false;
        assert.deepEqual(imageCommands.map(message => message.type), ['pick_scene_object', 'click']);
        assert.equal(svg.hidden, false);
        assert.deepEqual(svg.style, { left: '24px', top: '35px', width: '240px', height: '160px' });
        assert.equal(svgAttributes.get('viewBox'), '0 0 120 80');
        assert.equal(polygonAttributes.get('points'), '20,12 42,12 42,36 20,36');
        bounds.width = 120;
        bounds.height = 80;
        webview.setOutline(selection, frame.frame);
        assert.equal(svg.style.width, '120px');
        webview.setOutline(selection, frame.frame + 1);
        assert.equal(svg.hidden, true);
        webview.setOutline(selection, frame.frame, false);
        assert.equal(svg.hidden, true);
        assert.equal(selection.treeKey, JSON.stringify([[0], 'mesh', 2]));
        assert.equal(selection.nodeReference, nodeReference);
        assert.equal(selection.instances.index, 1);
        assert.equal(selection.fields, undefined);
        const zoomed = once(events, 'previewFrame');
        events.emit('incoming', { type: 'scale', scale: 2 });
        const [scaled] = await zoomed;
        assert.deepEqual(scaled.sceneOutline, { token: selection.token, corners: selection.outline.corners,
            row: 6, treeKey: JSON.stringify([[0], 'mesh', 6]), frameable: true, cameraAvailable: false });
        assert.ok(scaled.frame > selection.outline.frame);
        const reframed = once(events, 'previewFrame');
        const reselected = once(events, 'sceneEdit');
        events.emit('incoming', { type: 'frame_scene_selection', frame: scaled.frame, selection: selection.token });
        const [focused] = await reframed;
        const [{ selection: fresh }] = await reselected;
        assert.equal(focused.cameraOverridden, true);
        assert.equal(fresh.frame, focused.frame);
        assert.notEqual(fresh.token, selection.token);
        const navigated = once(events, 'previewFrame');
        const navigation = focused.cameraNavigation;
        assert.ok(Number.isSafeInteger(navigation));
        events.emit('incoming', { type: 'navigate_scene_camera', navigation: navigation + 1, orbit: [100, 0], pan: [0, 0], zoom: 0 });
        events.emit('incoming', { type: 'navigate_scene_camera', navigation, orbit: [14, -7], pan: [0, 0], zoom: 0 });
        events.emit('incoming', { type: 'navigate_scene_camera', navigation, orbit: [4, 0], pan: [8, 3], zoom: -20 });
        const [moved] = await navigated;
        assert.equal(moved.cameraNavigation, navigation);
        assert.equal(moved.sceneOutline.token, fresh.token);
        const finished = once(events, 'sceneEdit');
        events.emit('incoming', { type: 'finish_scene_camera', navigation });
        const [{ selection: movedSelection }] = await finished;
        assert.equal(movedSelection.frame, moved.frame);
        assert.notEqual(movedSelection.token, fresh.token);
        const reset = once(events, 'previewFrame');
        const resetSelection = once(events, 'sceneEdit');
        events.emit('incoming', { type: 'reset_scene_camera', frame: moved.frame });
        const [restored] = await reset;
        await resetSelection;
        assert.equal(restored.cameraOverridden, false);
        const invalid = once(events, 'sceneInstanceError');
        events.emit('incoming', { ...address, frame: restored.frame, index: 8 });
        assert.equal((await invalid)[0].sceneInstanceFrame, restored.frame);
        const selectedLens = once(events, 'sceneEdit');
        events.emit('incoming', { type: 'select_scene_node', frame: restored.frame, viewport_path: [0],
            row: 4, id: 'side-eye' });
        const [{ selection: lens }] = await selectedLens;
        assert.equal(lens.cameraAvailable, true);
        webview.setOutline(lens, restored.frame + 1);
        assert.equal(elements['use-scene-camera'].disabled, true);
        webview.setOutline(lens, restored.frame);
        assert.equal(elements['use-scene-camera'].disabled, false);
        const switched = once(events, 'previewFrame');
        const selectedAgain = once(events, 'sceneEdit');
        elements['use-scene-camera'].onclick();
        const [throughLens] = await switched;
        await selectedAgain;
        assert.equal(throughLens.image, 'side-eye');
        assert.equal(throughLens.cameraOverridden, true);
        assert.equal(throughLens.cameraNavigation, undefined);

        const measured = once(events, 'sceneMeasurement');
        events.emit('incoming', { type: 'measure_scene_point', frame: throughLens.frame - 1, x: 999, y: 999 });
        events.emit('incoming', { type: 'measure_scene_point', frame: throughLens.frame, x: 32, y: 24, follow_surface: true });
        const [reading] = await measured;
        assert.equal(reading.sceneMeasurementFrame, throughLens.frame);
        assert.equal(reading.sceneMeasurement.total_distance, 4.5);
        webview.setTestMeasurement(reading.sceneMeasurement, throughLens.frame);
        assert.equal(measureSvg.hidden, false);
        assert.equal(measureAttributes.get('viewBox'), '0 0 120 80');
        assert.equal(measureAttributes.get('d'), 'M24,20L32,24 M32,24L32,34');
        assert.equal(measureAttributes.get('arc'), 'M26,21L27,23 M27,23L32,29');
        assert.match(elements['scene-measure-status'].textContent, /3 points.*4\.500.*world units.*Angle 90\.0°/);
        assert.match(elements['scene-measure-status'].textContent, /2 attached/);
        webview.setTestMeasurement(reading.sceneMeasurement, throughLens.frame, false);
        assert.equal(measureSvg.hidden, false);
        assert.equal(elements['scene-measure-undo'].disabled, true);
        webview.setTestMeasurement({ point_count: 3, tracked_count: 2, unavailable_count: 1 }, throughLens.frame);
        assert.match(elements['scene-measure-status'].textContent, /1 unavailable/);
        assert.doesNotMatch(elements['scene-measure-status'].textContent, /Total/);
        const undid = once(events, 'sceneMeasurement');
        elements['scene-measure-undo'].onclick();
        const [afterUndo] = await undid;
        assert.equal(afterUndo.sceneMeasurement.point_count, 2);
        assert.equal(afterUndo.sceneMeasurement.angle_degrees, undefined);
        const cleared = once(events, 'sceneMeasurement');
        elements['scene-measure-clear'].onclick();
        const [none] = await cleared;
        webview.setTestMeasurement(none.sceneMeasurement, throughLens.frame);
        assert.equal(measureSvg.hidden, true);
        assert.equal(elements['scene-measure-undo'].disabled, true);

        const reloading = once(events, 'activating');
        const reloadedFrame = once(events, 'previewFrame');
        const reloadedSelection = once(events, 'sceneEdit');
        text = 'valid-again';
        events.emit('edit', { document, contentChanges: [{}] });
        const [activateReload, locator] = await reloading;
        assert.deepEqual(locator, { viewport_path: [0], row: 4, id: 'side-eye', node_reference: undefined });
        activateReload({
            game_save_files: { load: true, save: true },
            scene_measurement: reading.sceneMeasurement,
            scene_object: {
                id: 'side-eye', kind: 'Camera3D', viewport_path: [1], row: 7, camera_available: true,
            },
        });
        const [reloaded] = await reloadedFrame;
        assert.deepEqual(reloaded.sceneMeasurement, reading.sceneMeasurement);
        const [{ selection: restoredLens }] = await reloadedSelection;
        assert.equal(restoredLens.frame, reloaded.frame);
        assert.equal(restoredLens.row, 7);
        assert.equal(restoredLens.treeKey, JSON.stringify([[1], 'side-eye', 7]));
        assert.equal(restoredLens.cameraAvailable, true);

        await new Promise(resolve => setImmediate(resolve));
        events.emit('incoming', { type: 'scene_edit_mode', enabled: false });

        // Input uses the viewport that produced the picture, even while decoding another frame.
        const event = { button: 0, isPrimary: true, pointerId: 1, pointerType: 'mouse',
            clientX: bounds.left + bounds.width / 4, clientY: bounds.top + bounds.height / 4 };
        webview.beginInputTest(reloaded.frame, reloaded.inputView);
        recordImageCommands = true;
        imageCommands.length = 0;
        windowListeners.get('message')({ data: { image: 'decoding', inputView: reloaded.inputView } });
        imageListeners.get('click')(event);
        editorFocused = false;
        let prevented = false;
        imageListeners.get('pointerdown')({ ...event, preventDefault() { prevented = true; } });
        // Chromium's default mousedown blurs the textarea after pointerdown.
        if (!prevented) editorFocused = false;
        imageListeners.get('pointerup')(event);
        imageListeners.get('click')(event);
        assert.ok(editorFocused, 'left click must keep the preview keyboard target focused');
        assert.deepEqual(imageCommands.map(message => [message.type, message.phase, message.inputView]), [
            ['click', undefined, reloaded.inputView], ['pointer', 'press', reloaded.inputView],
            ['pointer', 'release', reloaded.inputView],
        ]);
        assert.equal(imageCommands[0].x, 30);
        assert.equal(imageCommands[2].click, true);
        const keyEvent = { code: 'KeyA', key: 'a', preventDefault() {} };
        editorListeners.get('keydown')(keyEvent);
        editorListeners.get('keyup')(keyEvent);
        assert.deepEqual(imageCommands.slice(3).map(m => [m.type, m.pressed, m.text]), [
            ['key', true, 'a'], ['key', false, ''],
        ]);
        imageCommands.length = 0;
        editorListeners.get('keydown')({ ...keyEvent, keyCode: 229 });
        editorListeners.get('compositionstart')();
        editorListeners.get('keydown')({ ...keyEvent, isComposing: true });
        editorListeners.get('compositionupdate')({ data: 'ni' });
        editorListeners.get('compositionend')({ data: '你' });
        editorListeners.get('keyup')(keyEvent);
        editorListeners.get('beforeinput')({ inputType: 'insertText', data: '你', preventDefault() {} });
        assert.deepEqual(imageCommands.map(m => [m.type, m.phase, m.text]), [
            ['composition', 'start', undefined], ['composition', 'update', 'ni'], ['composition', 'commit', '你'],
        ]);
        webview.beginInputTest(reloaded.frame, reloaded.inputView);
        imageCommands.length = 0;
        windowListeners.get('message')({ data: { image: 'decoding-resize', inputView: reloaded.inputView + 1 } });
        imageListeners.get('click')(event);
        imageListeners.get('pointerdown')(event);
        assert.deepEqual(imageCommands, []);
        recordImageCommands = false;

        // Animation advances the picture sequence while retaining its input viewport.
        assert.notEqual(reloaded.inputView, throughLens.inputView);
        const inputs = [];
        events.on('previewInput', message => inputs.push(message));
        const waitForImage = async (image, after = 0) => {
            const matches = message => message.image === image && message.frame > after;
            while (!messages.some(matches)) await once(events, 'previewFrame');
            return messages.find(matches);
        };
        events.emit('incoming', { type: 'click', inputView: throughLens.inputView, x: 90, y: 16 });
        events.emit('incoming', { type: 'click', inputView: reloaded.inputView, x: 20, y: 16 });
        const animated = await waitForImage('animated');
        assert.ok(animated.frame > reloaded.frame);
        assert.equal(animated.inputView, reloaded.inputView);
        assert.deepEqual(inputs.map(input => input.x), [20]);

        const clicked = once(events, 'previewInput');
        events.emit('incoming', { type: 'click', frame: reloaded.frame, inputView: reloaded.inputView, x: 30, y: 16 });
        assert.equal((await clicked)[0].x, 30);
        const pressed = once(events, 'previewInput');
        events.emit('incoming', { type: 'pointer', phase: 'press', contact: 2, inputView: reloaded.inputView, x: 32, y: 16 });
        assert.equal((await pressed)[0].phase, 'press');
        const secondAnimation = await waitForImage('animated', animated.frame);
        assert.equal(secondAnimation.inputView, reloaded.inputView);
        const releaseOnSameView = once(events, 'previewInput');
        events.emit('incoming', { type: 'pointer', phase: 'release', contact: 2, inputView: reloaded.inputView,
            x: 32, y: 16, click: true });
        const [completed] = await releaseOnSameView;
        assert.equal(completed.phase, 'release');
        assert.equal(completed.click, true);

        const beforeResize = once(events, 'previewInput');
        events.emit('incoming', { type: 'pointer', phase: 'press', contact: 3, inputView: reloaded.inputView, x: 32, y: 16 });
        await beforeResize;
        events.emit('incoming', { type: 'scale', scale: 3 });
        const resized = await waitForImage('resized');
        assert.notEqual(resized.inputView, reloaded.inputView);
        events.emit('incoming', { type: 'click', inputView: reloaded.inputView, x: 90, y: 16 });
        const released = once(events, 'previewInput');
        events.emit('incoming', { type: 'pointer', phase: 'release', contact: 3, inputView: reloaded.inputView,
            x: 32, y: 16, click: true });
        const [canceled] = await released;
        assert.equal(canceled.phase, 'cancel');
        assert.equal(canceled.click, false);

        events.emit('incoming', { type: 'select_window', window: 3 });
        const childWindow = await waitForImage('selected-window');
        assert.notEqual(childWindow.inputView, resized.inputView);
        events.emit('incoming', { type: 'click', inputView: resized.inputView, x: 90, y: 16 });
        events.emit('incoming', { type: 'select_window', window: null });
        const rootWindow = await waitForImage('selected-window', childWindow.frame);
        assert.notEqual(rootWindow.inputView, resized.inputView);
        events.emit('incoming', { type: 'click', inputView: resized.inputView, x: 90, y: 16 });
        assert.equal(inputs.filter(input => input.x === 90).length, 0);

        // A stale window, an invalid flag and a step during live playback cannot move the clock.
        const inputView = rootWindow.inputView;
        events.emit('incoming', { type: 'pause_simulation', inputView: childWindow.inputView, paused: true });
        events.emit('incoming', { type: 'pause_simulation', inputView, paused: 'true' });
        events.emit('incoming', { type: 'step_simulation', inputView });
        events.emit('incoming', { type: 'pause_simulation', inputView, paused: true });
        assert.equal((await waitForImage('clock-1')).simulation.paused, true);
        events.emit('incoming', { type: 'step_simulation', inputView });
        // A watch started on the old image must not skip another step.
        events.emit('incoming', { type: 'step_simulation', inputView, expectedSteps: 0 });
        events.emit('incoming', { type: 'step_simulation', inputView, expectedSteps: 1 });
        const secondStep = await waitForImage('clock-3');
        assert.deepEqual(secondStep.simulation.values, [['hits', '2']]);
        assert.equal(secondStep.simulation.steps, 2);
        events.emit('incoming', { type: 'record_simulation', enabled: 'true', inputView, revision: 0 });
        events.emit('incoming', { type: 'record_simulation', enabled: true, inputView, revision: 0 });
        const history = await waitForImage('history-4');
        assert.equal(history.simulation.timeline.recording, true);
        for (const [view, revision, index] of [[childWindow.inputView, 1, 0], [inputView, 0, 0],
            [inputView, 1, -1], [inputView, 1, 0.5], [inputView, 1, 2], [inputView, 1, 1]]) {
            events.emit('incoming', { type: 'seek_simulation', inputView: view, revision, index });
        }
        events.emit('incoming', { type: 'seek_simulation', inputView, revision: 1, index: 0 });
        // Queued against an older cursor. Validate again just before dispatch.
        events.emit('incoming', { type: 'seek_simulation', inputView, revision: 1, index: 0 });
        assert.equal((await waitForImage('history-5')).simulation.timeline.index, 0);
        events.emit('incoming', { type: 'pause_simulation', inputView, paused: false });
        assert.equal((await waitForImage('clock-6')).simulation.paused, false);
        assert.deepEqual(clockActions, [
            'pause_simulation', 'step_simulation', 'step_simulation', 'record_simulation', 'seek_simulation', 'pause_simulation',
        ]);

        const closed = once(events, 'Preview window closed');
        events.emit('incoming', { type: 'click', inputView: rootWindow.inputView, x: 12, y: 16 });
        assert.equal((await closed)[0].windowClosed, true);
        assert.equal(inputs.filter(input => input.x === 90).length, 0);
    } finally {
        events.emit('dispose');
    }
});

test('moves a selected section through its normal and applies one source edit', { timeout: 5000 }, async () => {
    const { translateAxis } = require('./media/scene-translation');
    const events = new EventEmitter();
    const disposable = () => ({ dispose() {} });
    const uri = fsPath => ({ fsPath, scheme: 'file', toString: () => pathToFileURL(fsPath).href });
    const fileName = path.join(os.tmpdir(), 'section-probe.xr');
    const on = name => listener => {
        events.on(name, listener);
        return { dispose: () => events.off(name, listener) };
    };
    let text = 'Point3D.new(-0.2, 3, 4)';
    let edits = 0;
    const document = {
        uri: uri(fileName), fileName, languageId: 'xrack', version: 1,
        getText: range => range ? text.slice(range.start, range.end) : text,
    };
    const panel = {
        webview: {
            asWebviewUri: value => value,
            onDidReceiveMessage: on('incoming'),
            postMessage(message) {
                events.emit(message.status, message);
                if (message.sceneEdit) events.emit('sceneEdit', message.sceneEdit);
            },
        },
        onDidDispose: on('dispose'),
    };
    let openPreview;
    const vscode = {
        Uri: { joinPath: (value, ...parts) => uri(path.join(value.fsPath, ...parts)) },
        ViewColumn: { Beside: 2 },
        Range: class {
            constructor(_line, start, _endLine, end) {
                this.start = start;
                this.end = end;
            }
        },
        WorkspaceEdit: class {
            changes = [];
            replace(target, range, replacement) { this.changes.push({ target, range, replacement }); }
        },
        commands: { registerCommand: (_, command) => { openPreview = command; } },
        window: { activeTextEditor: { document }, createWebviewPanel: () => panel },
        workspace: {
            textDocuments: [document],
            getWorkspaceFolder: () => undefined,
            getConfiguration: () => ({ get: (_, fallback) => fallback }),
            createFileSystemWatcher: () => ({
                ...disposable(), onDidCreate: disposable, onDidChange: disposable, onDidDelete: disposable,
            }),
            onDidChangeTextDocument: on('edit'),
            onDidSaveTextDocument: disposable,
            onDidCloseTextDocument: disposable,
            applyEdit(edit) {
                assert.equal(edit.changes.length, 1);
                const [{ target, range, replacement }] = edit.changes;
                assert.equal(target, document.uri);
                assert.equal(replacement, '0.35');
                text = text.slice(0, range.start) + replacement + text.slice(range.end);
                edits += 1;
                document.version += 1;
                events.emit('edit', { document, contentChanges: [{}] });
                return true;
            },
        },
    };
    const axis = { screen_delta: [50, 0], perspective: 0 };
    class PreviewProcess {
        alive = true;
        request(message) {
            switch (message.type) {
                case 'load':
                    assert.equal(message.text, text);
                    return { image: text, size: [120, 80], component: 'Probe', components: ['Probe'],
                        inputs: [], scene_editing: true, window: null };
                case 'activate': return {};
                case 'pick_scene_object': return { scene_object: {
                    id: 'body', kind: 'Model3D', row: 2, viewport: 'view', viewport_path: [0], instance: true,
                    source: { file: path.join(os.tmpdir(), 'body.xr'), line: 8, column: 1 },
                    section: {
                        index: 1, source_row: 0, equation: [1, 0, 0, Math.fround(0.2)],
                        origin: [45, 37], axis,
                        source: { file: fileName, line: 1, column: 1 },
                    },
                } };
                default: assert.fail('Unexpected request: ' + message.type);
            }
        }
        stop() {}
    }
    const modulePath = require.resolve('./preview');
    const cached = require.cache[modulePath];
    delete require.cache[modulePath];
    const load = Module._load;
    let registerPreview;
    try {
        Module._load = (name, ...args) => {
            if (name === 'vscode') return vscode;
            if (name === './preview-process') return { PreviewProcess };
            return load(name, ...args);
        };
        ({ registerPreview } = require('./preview'));
    } finally {
        Module._load = load;
        if (cached) require.cache[modulePath] = cached;
        else delete require.cache[modulePath];
    }

    const coordinates = text.substring(text.indexOf('(') + 1, text.indexOf(')')).split(',');
    let start = text.indexOf('(') + 1;
    const fields = coordinates.map(piece => {
        const literal = piece.trim();
        const first = start + piece.indexOf(literal);
        start += piece.length + 1;
        return { literal, value: Number(literal),
            range: { start: { line: 0, character: first }, end: { line: 0, character: first + literal.length } } };
    });
    registerPreview({
        subscriptions: [],
        asAbsolutePath: item => item.startsWith('server') ? process.execPath : path.join(os.tmpdir(), item),
        extensionUri: uri(os.tmpdir()),
        globalStorageUri: uri(os.tmpdir()),
    }, params => {
        assert.equal(params.textDocument.uri, document.uri.toString());
        assert.equal(params.version, document.version);
        assert.equal(params.viewport, 'view');
        assert.equal(params.section.sourceRow, 0);
        assert.deepEqual(params.section.equation, [1, 0, 0, Math.fround(0.2)]);
        return document.version === 1
            ? { fields, offset: -0.2, normal: [1, 0, 0], range: fields[0].range }
            : { fields: [], range: fields[0].range };
    });

    const first = once(events, 'Live preview');
    await openPreview();
    try {
        events.emit('incoming', { type: 'ready', scale: 1 });
        const [frame] = await first;
        await new Promise(resolve => setImmediate(resolve));
        events.emit('incoming', { type: 'scene_edit_mode', enabled: true });
        const edit = once(events, 'sceneEdit');
        events.emit('incoming', { type: 'pick_scene_object', frame: frame.frame, x: 40, y: 36 });
        const [{ selection }] = await edit;
        assert.equal(selection.section, true);
        assert.deepEqual(selection.fields, [{ name: 'offset', value: -0.2 }]);
        assert.deepEqual(selection.point, { x: 45, y: 37, frame: frame.frame });
        const move = translateAxis(selection.translation.axes[0], [27.5, 0], -0.2, 10);
        const changed = once(events, 'Live preview');
        const apply = { type: 'apply_scene_transform', frame: frame.frame,
            selection: selection.token, values: { offset: move.value } };
        const applied = once(events, 'sceneEdit');
        events.emit('incoming', apply);
        assert.match((await applied)[0].message, /Applied to the editor/);
        const [next] = await changed;
        assert.equal(text, 'Point3D.new(0.35, 3, 4)');
        assert.equal(next.image, text);
        assert.equal(edits, 1);
        await new Promise(resolve => setImmediate(resolve));

        const readOnly = once(events, 'sceneEdit');
        events.emit('incoming', { type: 'pick_scene_object', frame: next.frame, x: 41, y: 36 });
        const [computed] = await readOnly;
        assert.deepEqual(computed.selection.fields, []);
        assert.equal(computed.selection.translation, undefined);
        assert.match(computed.message, /Read-only plane/);
        const rejected = once(events, 'sceneEdit');
        events.emit('incoming', apply);
        assert.match((await rejected)[0].message, /source changed/);
        assert.equal(edits, 1);
    } finally {
        events.emit('dispose');
    }
});

test('transfers game files through the preview file picker and guards stale or dirty destinations', { timeout: 10000 }, async () => {
    const fs = require('node:fs/promises');
    const { readGameFile } = require('./game-file');
    const directory = await fs.mkdtemp(path.join(os.tmpdir(), 'xrack-preview-replay-'));
    const inputs = path.join(directory, 'initial.replay.json');
    const output = path.join(directory, 'exported.replay.json');
    const saveInput = path.join(directory, 'initial.save.json');
    const saveOutput = path.join(directory, 'exported.save.json');
    const stageInput = path.join(directory, 'frontier.xrstage');
    const stageOutput = path.join(directory, 'frontier-edited.xrstage');
    const brokenStage = path.join(directory, 'bad.xrstage');
    const importRoot = path.join(directory, 'share');
    await fs.mkdir(path.join(importRoot, 'xrack', 'ui'), { recursive: true });
    const corrupt = path.join(directory, 'truncated.replay.json');
    const large = path.join(directory, 'oversized.replay.json');
    const tokens = ['xrack-game-save-1', '选手\nA'];
    const saveTokens = ['xrack-game-save-1', 'world', 'Outpost'];
    const diskStage = 'S . G\r\n[markers]\r\nspawn 车手 0 0\r\n';
    const draftStage = diskStage.replace('车手', '领航员');
    const editedStage = draftStage.replace('spawn', 'pickup');
    await fs.writeFile(inputs, JSON.stringify(tokens));
    await fs.writeFile(saveInput, JSON.stringify(saveTokens));
    await fs.writeFile(stageInput, diskStage);
    await fs.writeFile(stageOutput, diskStage);
    await fs.writeFile(brokenStage, Buffer.from([0xff, 0xfe]));
    await fs.writeFile(corrupt, '["missing-end"');
    await fs.writeFile(large, Buffer.alloc(1024 * 1024 + 1, 32));
    await assert.rejects(readGameFile(large), /exceeds 1 MiB/);
    await assert.rejects(readGameFile(brokenStage, 'stage'), /not valid UTF-8/);
    assert.equal(await readGameFile(stageInput, 'stage'), diskStage);

    const events = new EventEmitter();
    const disposable = () => ({ dispose() {} });
    const uri = fsPath => ({ fsPath, scheme: 'file', toString: () => pathToFileURL(fsPath).href });
    const fileName = path.join(directory, 'game.xr');
    const document = { fileName, uri: uri(fileName), languageId: 'xrack', getText: () => '' };
    const stageDocument = { uri: uri(stageInput), isDirty: false, getText: () => draftStage };
    const on = name => listener => {
        events.on(name, listener);
        return { dispose: () => events.off(name, listener) };
    };
    const panel = {
        webview: {
            asWebviewUri: value => value,
            onDidReceiveMessage: on('incoming'),
            postMessage(message) {
                if (message.image) events.emit('frame', message);
                if (message.gameFileBusy === false) events.emit('done');
                if (message.error) events.emit('rejectedDraft', message.error);
                if (!message.image && 'keepGame' in message) events.emit('keep', message.keepGame);
            },
        },
        onDidDispose: on('dispose'),
    };
    let input = inputs;
    let defer = false;
    let calls = 0;
    let saveLoads = 0;
    let keepRequested = false;
    let rejectDraft = false;
    let stageLoads = 0;
    let stageSaves = 0;
    let deferStageSave = false;
    let component = 'Replay';
    const warnings = [];
    const vscode = {
        Uri: {
            joinPath: (value, ...parts) => uri(path.join(value.fsPath, ...parts)),
            file: uri,
        },
        ViewColumn: { Beside: 2 },
        commands: { registerCommand: disposable },
        window: {
            createWebviewPanel: () => panel,
            showOpenDialog: () => defer
                ? new Promise(resolve => events.emit('picking', resolve))
                : [uri(input)],
            showSaveDialog: options => {
                if (options.title === 'Save Game') return uri(saveOutput);
                if (options.title === 'Save Stage') {
                    assert.deepEqual(options.filters, { 'XRack Stage': ['xrstage'] });
                    return uri(stageOutput);
                }
                return uri(output);
            },
            showWarningMessage: message => warnings.push(message),
            showInformationMessage() {},
        },
        workspace: {
            textDocuments: [document, stageDocument],
            getWorkspaceFolder: () => undefined,
            getConfiguration: () => ({ get: (_, fallback) => fallback }),
            createFileSystemWatcher: () => ({
                ...disposable(), onDidCreate: disposable, onDidChange: disposable, onDidDelete: disposable,
            }),
            onDidChangeTextDocument: on('edit'),
            onDidSaveTextDocument: disposable,
            onDidCloseTextDocument: disposable,
        },
    };
    class PreviewProcess {
        alive = true;
        constructor(_program, _component, _cwd, _scale, _log, _debug, env) {
            assert(env.XRACK_IMPORT_PATH.split(path.delimiter).includes(importRoot));
        }
        request(message) {
            switch (message.type) {
                case 'load':
                    keepRequested = message.keep_game === true;
                    if (keepRequested && rejectDraft) return { error: 'Invalid game checkpoint' };
                    component = message.component ?? 'Replay';
                    return { image: 'live', size: [120, 80], component, components: ['Replay', 'Other', 'Save', 'Stage'], inputs: [] };
                case 'activate':
                    if (component === 'Replay') return { replay_files: { load: true, save: true } };
                    if (component === 'Save') return { game_save_files: { load: true, save: true } };
                    if (component === 'Stage') return { stage_files: { load: true, save: true } };
                    return {};
                case 'load_replay':
                    assert.equal(component, 'Replay');
                    assert.deepEqual(message.tokens, tokens);
                    calls += 1;
                    return { image: 'loaded', size: [120, 80], replay_loaded: true };
                case 'save_replay': return { replay_tokens: tokens };
                case 'load_game_save':
                    assert.equal(component, 'Save');
                    assert.deepEqual(message.tokens, saveTokens);
                    saveLoads += 1;
                    return { image: 'loaded-game', size: [120, 80], game_save_loaded: true };
                case 'save_game_save':
                    assert.equal(component, 'Save');
                    return { game_save_tokens: saveTokens };
                case 'load_stage':
                    assert.equal(component, 'Stage');
                    assert.deepEqual(message, { type: 'load_stage', contents: stageLoads ? draftStage : diskStage });
                    stageLoads += 1;
                    return { image: 'loaded-stage', size: [120, 80], stage_loaded: true };
                case 'save_stage':
                    assert.equal(component, 'Stage');
                    stageSaves += 1;
                    if (deferStageSave) return new Promise(resolve => events.emit('exporting-stage', resolve));
                    return { stage_contents: editedStage };
                default: assert.fail('Unexpected request: ' + message.type);
            }
        }
        stop() {}
    }

    const modulePath = require.resolve('./preview');
    const cached = require.cache[modulePath];
    delete require.cache[modulePath];
    const load = Module._load;
    let registerPreview;
    try {
        Module._load = (name, ...args) => {
            if (name === 'vscode') return vscode;
            if (name === './preview-process') return { PreviewProcess };
            return load(name, ...args);
        };
        ({ registerPreview } = require('./preview'));
    } finally {
        Module._load = load;
        if (cached) require.cache[modulePath] = cached;
        else delete require.cache[modulePath];
    }
    const open = registerPreview({
        subscriptions: [],
        asAbsolutePath: item => item.startsWith('server') ? process.execPath : path.join(directory, item),
        extensionUri: uri(directory),
        globalStorageUri: uri(directory),
    });
    async function transfer(type) {
        const finished = once(events, 'done');
        events.emit('incoming', { type });
        await finished;
    }
    try {
        await open(document);
        assert.match(panel.webview.html, /id="open-replay"/);
        assert.match(panel.webview.html, /id="open-game-save"/);
        assert.match(panel.webview.html, /id="open-stage"/);
        const first = once(events, 'frame');
        events.emit('incoming', { type: 'ready' });
        assert.deepEqual((await first)[0].replayFiles, { load: true, save: true });
        await new Promise(resolve => setImmediate(resolve));

        await transfer('open_replay_file');
        assert.equal(calls, 1);
        await transfer('save_replay_file');
        assert.deepEqual(await readGameFile(output), tokens);

        input = corrupt;
        await transfer('open_replay_file');
        assert.equal(calls, 1);
        assert.match(warnings.pop(), /not valid UTF-8 JSON/);

        // The webview cannot send raw tokens directly to the preview host.
        events.emit('incoming', { type: 'load_replay', tokens });
        defer = true;
        const picking = once(events, 'picking');
        const finished = once(events, 'done');
        events.emit('incoming', { type: 'open_replay_file' });
        const [choose] = await picking;
        const switched = once(events, 'frame');
        events.emit('incoming', { type: 'select', component: 'Other' });
        assert.equal((await switched)[0].replayFiles, null);
        choose([uri(inputs)]);
        await finished;
        assert.equal(calls, 1);

        defer = false;
        input = saveInput;
        const switchedToSave = once(events, 'frame');
        events.emit('incoming', { type: 'select', component: 'Save' });
        const [saveFrame] = await switchedToSave;
        assert.equal(saveFrame.replayFiles, null);
        assert.deepEqual(saveFrame.gameSaveFiles, { load: true, save: true });
        await new Promise(resolve => setImmediate(resolve));
        assert.equal(saveFrame.keepGame, false);
        assert.match(panel.webview.html, /id="keep-game"/);
        const toggles = [];
        events.on('keep', enabled => toggles.push(enabled));
        const toggle = (frame, enabled) => events.emit('incoming', {
            type: 'keep_game', inputView: frame.inputView, enabled,
        });
        toggle({ inputView: saveFrame.inputView + 1 }, true);
        toggle(saveFrame, 'true');
        assert.deepEqual(toggles, []);
        toggle(saveFrame, true);
        assert.deepEqual(toggles, [true]);
        const reloaded = once(events, 'frame');
        events.emit('edit', { document, contentChanges: [{}] });
        const [kept] = await reloaded;
        assert(keepRequested && kept.keepGame);
        rejectDraft = true;
        const rejected = once(events, 'rejectedDraft');
        events.emit('edit', { document, contentChanges: [{}] });
        assert.deepEqual(await rejected, ['Invalid game checkpoint']);
        await new Promise(resolve => setImmediate(resolve));
        const retry = once(events, 'frame');
        toggle(kept, false);
        const [fresh] = await retry;
        assert.equal(keepRequested, false);
        assert.equal(fresh.keepGame, false);
        assert.deepEqual(toggles, [true, false]);
        rejectDraft = false;
        await new Promise(resolve => setImmediate(resolve));
        await transfer('open_game_save_file');
        assert.equal(saveLoads, 1);
        await transfer('write_game_save_file');
        assert.deepEqual(await readGameFile(saveOutput, 'game save'), saveTokens);

        input = stageInput;
        const switchedToStage = once(events, 'frame');
        events.emit('incoming', { type: 'select', component: 'Stage' });
        const [stageFrame] = await switchedToStage;
        assert.equal(stageFrame.gameSaveFiles, null);
        assert.equal(stageFrame.keepGame, null);
        assert.equal(keepRequested, false);
        assert.deepEqual(stageFrame.stageFiles, { load: true, save: true });
        await new Promise(resolve => setImmediate(resolve));
        events.emit('incoming', { type: 'load_stage', contents: 'raw webview input' });
        await transfer('open_stage_file');
        stageDocument.isDirty = true;
        await transfer('open_stage_file');
        assert.equal(stageLoads, 2);

        stageDocument.uri = uri(stageOutput);
        await transfer('save_stage_file');
        assert.equal(stageSaves, 0);
        assert.equal(await fs.readFile(stageOutput, 'utf8'), diskStage);
        assert.match(warnings.pop(), /unsaved stage changes/);
        stageDocument.isDirty = false;
        deferStageSave = true;
        const exporting = once(events, 'exporting-stage');
        const finishing = transfer('save_stage_file');
        const [finishExport] = await exporting;
        stageDocument.isDirty = true;
        finishExport({ stage_contents: editedStage });
        await finishing;
        assert.equal(stageSaves, 1);
        assert.equal(await fs.readFile(stageOutput, 'utf8'), diskStage);
        assert.match(warnings.pop(), /unsaved stage changes/);
        assert.deepEqual((await fs.readdir(directory)).filter(name => name.startsWith('.xrack-game-')), []);

        stageDocument.isDirty = false;
        deferStageSave = false;
        await transfer('save_stage_file');
        assert.equal(stageSaves, 2);
        assert.equal(await fs.readFile(stageOutput, 'utf8'), editedStage);
    } finally {
        events.emit('dispose');
        await fs.rm(directory, { recursive: true, force: true });
    }
});

test('MLIR reports send unsaved imports and navigate to Unicode source columns', async () => {
    const { showReport } = require('./optimization-report');
    const doc = (name, text) => ({
        languageId: 'xrack', uri: { fsPath: path.resolve(name), scheme: 'file' },
        version: 3, isDirty: true, getText: () => text, lineAt: () => ({ text }),
    });
    const main = doc('main.xr', '// unsaved');
    const child = doc('actor.xr', '⚡🧭x + 0');
    const picks = [];
    let selection;
    const vscode = {
        window: {
            activeTextEditor: { document: main },
            showQuickPick: async items => { picks.push(items); return items[0]; },
            showTextDocument: (file, options) => { assert.equal(file, child); selection = options.selection; },
        },
        workspace: {
            textDocuments: [main, child],
            openTextDocument: async file => { assert.equal(file, child.uri.fsPath); return child; },
        },
        Uri: { file: p => p },
        Range: class { constructor(...args) { this.args = args; } },
    };
    const site = { file: child.uri.fsPath, line: 1, column: 3, operation: 'xr.binary', change: 'removed' };
    const run = async (_, args, cwd, input) => {
        assert.deepEqual(args, [main.uri.fsPath, '--emit', 'optimization-report', '--editor-buffers']);
        assert.deepEqual(JSON.parse(input), { text: '// unsaved', buffers: { [child.uri.fsPath]: child.getText() } });
        return JSON.stringify({ version: 1, before: 3, after: 2, passes: [
            { pass: 'cse', before: 3, after: 3, added: 0, changed: 0, removed: 0, sites: [] },
            { pass: 'xr-simplify-expressions', before: 3, after: 2, added: 0, changed: 0, removed: 1, sites: [site, site] },
        ] });
    };
    await showReport({}, vscode, () => ({}), run);
    assert.equal(picks[0][0].label, 'xr-simplify-expressions');
    assert.equal(picks[1].length, 1);
    assert.deepEqual(selection.args, [0, 3, 0, child.getText().length]);
    await assert.rejects(() => showReport({}, vscode, () => ({}), async (...args) => {
        child.version++;
        return run(...args);
    }), /source changed/);
});
