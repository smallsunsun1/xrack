const assert = require('node:assert/strict');
const { EventEmitter, once } = require('node:events');
const Module = require('node:module');
const os = require('node:os');
const path = require('node:path');
const { test } = require('node:test');
const { pathToFileURL } = require('node:url');
const { runInNewContext } = require('node:vm');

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
                if (message.sceneEdit) events.emit('sceneEdit', message.sceneEdit);
                if (message.sceneInstanceError) events.emit('sceneInstanceError', message);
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
    class PreviewProcess {
        alive = true;

        request(message) {
            switch (message.type) {
                case 'load':
                    if (message.text === 'invalid') return { error: 'syntax error' };
                    return { image: 'image', size: [120, 80], component: 'Probe', components: ['Probe'],
                        inputs: [], scene_editing: true };
                case 'activate':
                    return new Promise(resolve => events.emit('activating', resolve));
                case 'click':
                    return { window_closed: true };
                case 'select_scene_instance':
                    assert.deepEqual(message.viewport_path, [0]);
                    assert.equal(message.row, 2);
                    assert.equal(message.mesh_node, -1);
                    if (message.index === 8) return {};
                    assert.equal(message.index, 1);
                    return { scene_object: {
                        id: 'mesh/body', tree_id: 'mesh', kind: 'Model3D',
                        row: 2, viewport_path: [0], instance: true,
                        instance_options: { count: 2, mesh_node: -1, index: 1 },
                        instance_anchor: [31, 24],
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
        const script = [...panel.webview.html.matchAll(/<script\b[^>]*>([\s\S]*?)<\/script>/g)]
            .find(([, body]) => body.includes('acquireVsCodeApi()'))?.[1];
        assert.ok(script, 'missing the inline preview webview script');
        runInNewContext(script, {
            acquireVsCodeApi: () => ({ postMessage: message => events.emit('incoming', message) }),
            document: { getElementById: () => ({ addEventListener() {} }) },
            navigator: { platform: 'MacIntel' },
            ResizeObserver: class { observe() {} },
            window: { addEventListener() {}, matchMedia: () => ({ addEventListener() {} }) },
        }, { filename: 'xrack-preview-webview.js', timeout: 1000 });
        const [activate] = await activating;
        assert.equal(messages.some(message => message.image), false);

        const failed = once(events, 'Preview unavailable');
        text = 'invalid';
        events.emit('edit', { document, contentChanges: [{}] });
        activate({});
        assert.equal((await failed)[0].error, 'syntax error');
        const frame = messages.find(message => message.image);
        assert.equal(frame?.status, 'Live preview');
        await new Promise(resolve => setImmediate(resolve));
        events.emit('incoming', { type: 'scene_edit_mode', enabled: true });
        const edit = once(events, 'sceneEdit');
        const address = { type: 'select_scene_instance', frame: frame.frame, viewport_path: [0], row: 2, mesh_node: -1 };
        events.emit('incoming', { ...address, index: 1 });
        const [{ selection }] = await edit;
        assert.deepEqual(selection.point, { x: 31, y: 24, frame: frame.frame });
        assert.equal(selection.treeKey, JSON.stringify([[0], 'mesh', 2]));
        assert.equal(selection.instances.index, 1);
        assert.equal(selection.fields, undefined);
        const invalid = once(events, 'sceneInstanceError');
        events.emit('incoming', { ...address, index: 8 });
        assert.equal((await invalid)[0].sceneInstanceFrame, frame.frame);
        events.emit('incoming', { type: 'scene_edit_mode', enabled: false });
        const closed = once(events, 'Preview window closed');
        events.emit('incoming', { type: 'click', frame: frame.frame, x: 12, y: 16 });
        assert.equal((await closed)[0].windowClosed, true);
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
