const assert = require('node:assert/strict');
const { EventEmitter, once } = require('node:events');
const Module = require('node:module');
const { test } = require('node:test');

function loadGrid(vscode) {
    const original = Module._load;
    try {
        delete require.cache[require.resolve('./stage-grid')];
        Module._load = (name, ...args) => name === 'vscode' ? vscode : original(name, ...args);
        return require('./stage-grid');
    } finally {
        Module._load = original;
        delete require.cache[require.resolve('./stage-grid')];
    }
}

function model(version, text) {
    return {
        version,
        layout: {
            editable: true,
            cells: [0, 2, 4, 6, 8].map((column, index) => ({
                tile: text[column],
                paintable: index === 1 || index === 3,
                range: { start: { line: 0, character: column }, end: { line: 0, character: column + 1 } },
            })),
        },
    };
}

test('a paint stroke validates every cell and discards repeated or unchanged edits', () => {
    const { paintChanges } = loadGrid({});
    const state = model(4, 'S . . # G');
    assert.deepEqual(paintChanges(state, { version: 4, tile: '#', cells: [1, 1, 3] }), [state.layout.cells[1]]);
    assert.equal(paintChanges(state, { version: 4, tile: '#', cells: [1, 2] }), undefined);
    assert.equal(paintChanges(state, { version: 3, tile: '#', cells: [1] }), undefined);
    assert.equal(paintChanges(state, { version: 4, tile: 'G', cells: [1] }), undefined);
    assert.deepEqual(paintChanges(state, { version: 4, tile: '#', cells: [3] }), []);
});

test('the stage panel applies strokes and versioned object edits as undoable transactions', { timeout: 5000 }, async () => {
    const events = new EventEmitter();
    let text = 'S . . . G';
    let command;
    let transaction;
    let latest;
    let requested;
    const document = {
        version: 1,
        languageId: 'xrack-stage',
        uri: { scheme: 'file', toString: () => 'file:///room.xrstage' },
        fileName: '/room.xrstage',
        getText: range => text.slice(range.start.character, range.end.character),
    };
    const on = type => listener => {
        events.on(type, listener);
        return { dispose: () => events.off(type, listener) };
    };
    const panel = {
        webview: {
            asWebviewUri: value => value,
            postMessage(message) {
                if (message.type === 'grid') latest = message.model;
                events.emit(message.type, message);
            },
            onDidReceiveMessage: on('message'),
        },
        onDidDispose: on('dispose'),
        dispose: () => events.emit('dispose'),
    };
    const editor = {
        document,
        edit(apply, options) {
            const edits = [];
            apply({ replace: (range, tile) => edits.push({ range, tile }) });
            transaction = { edits, options };
            for (const { range, tile } of edits) {
                text = text.slice(0, range.start.character) + tile + text.slice(range.end.character);
            }
            document.version++;
            events.emit('changed', { document, contentChanges: edits });
            return true;
        },
    };
    const { registerStageGrid } = loadGrid({
        commands: { registerCommand(_, run) { command = run; return { dispose() {} }; } },
        window: { activeTextEditor: editor, visibleTextEditors: [editor], createWebviewPanel: () => panel },
        workspace: { onDidChangeTextDocument: on('changed'), onDidCloseTextDocument: on('closed') },
        Uri: { joinPath: (_, ...parts) => parts.join('/') },
        ViewColumn: { Beside: 2 },
        Range: class {
            constructor(line, start, endLine, end) {
                this.start = { line, character: start };
                this.end = { line: endLine, character: end };
            }
        },
    });
    registerStageGrid({ extensionUri: '', subscriptions: [] },
        request => model(request.textDocument.version, text), () => {}, request => {
            requested = request;
            return {
                version: request.textDocument.version,
                edits: [
                    { range: latest.layout.cells[0].range, newText: '.' },
                    { range: latest.layout.cells[2].range, newText: 'S' },
                ],
            };
        });
    command();
    const firstGrid = once(events, 'grid');
    events.emit('message', { type: 'ready' });
    await firstGrid;
    const forbidden = once(events, 'status');
    events.emit('message', { type: 'paint', version: 1, tile: '#', cells: [1, 2, 3] });
    await forbidden;
    assert.equal(transaction, undefined);

    const changed = once(events, 'grid');
    events.emit('message', { type: 'paint', version: 1, tile: '#', cells: [1, 3] });
    await changed;
    assert.equal(text, 'S # . # G');
    assert.equal(transaction.edits.length, 2);
    assert.deepEqual(transaction.options, { undoStopBefore: true, undoStopAfter: true });
    assert.equal(latest.version, 2);

    const action = { kind: 'moveAnchor', anchor: 'S', cell: 2 };
    const stale = once(events, 'status');
    events.emit('message', { type: 'objects', version: 1, action });
    await stale;
    assert.equal(requested, undefined);
    const moved = once(events, 'grid');
    events.emit('message', { type: 'objects', version: 2, action });
    await moved;
    assert.deepEqual(requested, { textDocument: { uri: 'file:///room.xrstage', version: 2 }, action });
    assert.equal(text, '. # S # G');
    assert.equal(transaction.edits.length, 2);
    assert.deepEqual(transaction.options, { undoStopBefore: true, undoStopAfter: true });
    panel.dispose();
});
