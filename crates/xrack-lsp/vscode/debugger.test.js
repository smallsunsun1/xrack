const assert = require('node:assert/strict');
const Module = require('node:module');
const path = require('node:path');
const { test } = require('node:test');

test('debug adapter verifies source breakpoints, exposes scopes, and resumes paused preview', async () => {
    let factory;
    const vscode = {
        EventEmitter: class {
            event = callback => { this.callback = callback; };
            fire(message) { this.callback(message); }
            dispose() {}
        },
        Uri: { file: fsPath => ({ fsPath }) },
        workspace: { openTextDocument: async uri => ({ uri }) },
        debug: { registerDebugAdapterDescriptorFactory: (_, descriptorFactory) => { factory = descriptorFactory; } },
        DebugAdapterInlineImplementation: class {
            constructor(adapter) { this.adapter = adapter; }
        },
        commands: { registerCommand() {} },
    };
    const load = Module._load;
    let registerDebugger;
    try {
        Module._load = (name, ...args) => name === 'vscode' ? vscode : load(name, ...args);
        ({ registerDebugger } = require('./debugger'));
    } finally {
        Module._load = load;
    }
    const file = path.resolve('counter.xr');
    const sent = [];
    let resume;
    let closed = false;
    const renderer = {
        alive: true,
        exited: new Promise(() => {}),
        request: async message => { sent.push(message); return {}; },
        resumeDebug: async (action, breakpoints) => { resume = { action, breakpoints }; },
    };
    registerDebugger({ subscriptions: [] }, async ({ uri }, debug) => {
        assert.equal(uri.fsPath, file);
        await debug.loaded(renderer, { [file]: [8, 9] });
        return { dispose: () => { closed = true; } };
    });
    const { adapter } = factory.createDebugAdapterDescriptor();
    const messages = [];
    adapter.onDidSendMessage(message => messages.push(message));
    let seq = 0;
    const request = async (command, args) => {
        const id = ++seq;
        await adapter.handleMessage({ command, seq: id, arguments: args });
        const reply = messages.find(message => message.request_seq === id);
        assert.ok(reply.success, reply.message);
        return reply.body;
    };

    await request('initialize');
    await request('launch', { program: file });
    const args = { source: { path: file }, breakpoints: [{ line: 8 }, { line: 10 }] };
    assert.deepEqual((await request('setBreakpoints', args)).breakpoints.map(item => item.verified), [false, false]);
    await request('configurationDone');
    assert.deepEqual(sent[0].breakpoints[file], [8]);
    assert.ok(messages.some(message => message.event === 'breakpoint' && message.body.breakpoint.verified));

    adapter.stop({
        breakpoint: true,
        frames: [{ name: 'Counter.clicked', location: { file, line: 8, column: 12 } }],
        locals: [['step', '1']],
        properties: [['count', '0']],
    });
    assert.ok(messages.some(message => message.event === 'stopped'));
    const stack = await request('stackTrace', { threadId: 1 });
    assert.equal(stack.stackFrames[0].line, 8);
    const scopes = await request('scopes', { frameId: stack.stackFrames[0].id });
    const locals = await request('variables', { variablesReference: scopes.scopes[0].variablesReference });
    assert.equal(locals.variables[0].name, 'step');
    await request('setBreakpoints', { ...args, breakpoints: [{ line: 9 }] });
    assert.equal(sent.length, 1);
    await request('next', { threadId: 1 });
    assert.equal(resume.action, 'next');
    assert.deepEqual(resume.breakpoints[file], [9]);
    await request('disconnect');
    assert.ok(closed);
});
