const assert = require('node:assert/strict');
const { spawn } = require('node:child_process');
const { once } = require('node:events');
const fs = require('node:fs/promises');
const net = require('node:net');
const os = require('node:os');
const path = require('node:path');
const readline = require('node:readline');
const { test } = require('node:test');

test('legacy stdio contract stays available independently of Live sockets', async () => {
    const { spawnSync } = require('node:child_process');
    const methods = [
        ['initialize', { protocolVersion: '2025-11-25' }],
        ['tools/list'],
        ['tools/call', { name: 'click', arguments: { session: 's', id: 'b' } }],
        ['tools/call', { name: 'read_model', arguments: {
            session: 's', nodeKey: 'root', property: 'rows', limit: 25,
        } }],
    ];
    const input = methods.map(([method, params], id) =>
        JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n').join('');
    const server = path.join(__dirname, 'xrack-mcp.js');
    const child = spawnSync(process.execPath,
        ['-e', 'require(process.argv[1]).serve(process.cwd())', server],
        { input, encoding: 'utf8', timeout: 5000 });
    assert.equal(child.status, 0, child.stderr);
    const [init, list, missing, invalid] = child.stdout.trim().split('\n').map(JSON.parse);
    assert.equal(init.result.protocolVersion, '2025-11-25');
    const required = {
        click: ['session', 'id', 'generation'], fill: ['session', 'id', 'generation', 'text'],
        get_recording: ['session'], get_update_profile: ['session'],
        wait_for_property: ['session', 'property', 'equals'], list_sessions: [],
        get_ui_tree: ['session'], get_node: ['session', 'nodeKey'],
        read_model: ['session', 'nodeKey', 'property'], get_diagnostics: ['session'],
        get_calls: ['session'], get_call_stack: ['session', 'frame'],
    };
    assert.equal(list.result.tools.length, 12);
    assert.deepEqual(Object.fromEntries(list.result.tools.map(tool =>
        [tool.name, tool.inputSchema.required])), required);
    for (const tool of list.result.tools) {
        assert.equal(tool.inputSchema.additionalProperties, false);
        assert.equal(tool.annotations.readOnlyHint, !['click', 'fill'].includes(tool.name));
    }
    assert.match(missing.result.content[0].text, /Missing argument: generation/);
    assert.match(invalid.result.content[0].text, /Invalid argument: limit/);
});

test('MCP queries, waits for and interacts with the live session', {
    timeout: 6000, skip: process.platform === 'win32',
}, async t => {
    const project = await fs.mkdtemp(path.join(os.tmpdir(), 'xrm-'));
    t.after(() => fs.rm(project, { recursive: true, force: true }));
    const id = process.pid + '-face';
    const socketDir = path.join(project, 'xra-' + id);
    const socket = path.join(socketDir, 's');
    const querySocket = path.join(socketDir, 'q');
    const source = path.join(project, 'search.xr');
    const sourceVersions = { [source]: 42 };
    await fs.mkdir(socketDir, { mode: 0o700 });
    await fs.mkdir(path.join(project, '.xrack-live'));
    await fs.writeFile(path.join(project, '.xrack-live', id + '.json'), JSON.stringify({
        version: 1, pid: process.pid, component: 'Search', source, socket, querySocket,
    }));
    const snapshot = JSON.stringify({
        version: 1, sourceVersions,
        recording: { version: 1, steps: [{ type: 'click', id: 'submit' }] },
        updatePlan: { pipelineApplied: true, entries: [
            { element: 'submit', decisions: { updateEffect: 'paint' } },
            { component: 'Search', element: 'status', decisions: { renderSlot: 0, renderInputs: ['loading'] } },
            { component: 'Dialog', element: 'status', decisions: { renderSlot: 0, renderInputs: ['loading'] } },
        ] },
        renderSamples: [{ frame: 4, geometryUploadBytes: 208 }, { frame: 5, geometryUploadBytes: 0 }],
        updates: [{ id: 1, frame: 4, causes: [{kind:'write',target:'root.health',before:'100',after:'90'}], layoutRuns: 0, layoutReuses: 1,
            layoutReasons: [{ reason: 'CompatibleScene', count: 1 }] }],
        properties: [{ name: 'query', kind: 'String', value: 'xr' }],
        tree: { nodes: [{ key: 'root', parent: null, source: { file: source, line: 1 } }] },
        trace: { generation: 3, captureValues: true, frames: [
            { id: 2, parentId: 1, name: 'search', parameters: [{ name: 'query', value: 'xr' }] },
            { id: 1, parentId: null, name: 'clicked' },
        ] },
    });
    let expiringWait = false;
    const inspection = net.createServer(client => {
        if (expiringWait) {
            // The last wait can hit its 1 ms deadline before this side has
            // finished sending. Only that test permits a peer cancellation.
            client.once('error', error => {
                if (error.code !== 'ECONNRESET' && error.code !== 'EPIPE') throw error;
            });
        }
        client.end(snapshot);
    });
    const queries = net.createServer(client => {
        client.once('data', chunk => {
            const query = JSON.parse(chunk);
            if (query.input) {
                assert.deepEqual(query, { generation: 3, input: { type: 'fill', id: 'query', text: 'cloud' } });
                client.end(JSON.stringify({ generation: 3, applied: true }));
                return;
            }
            assert.deepEqual(query, { nodeKey: 'root', property: 'results', offset: 12, limit: 1, generation: 3 });
            client.end(JSON.stringify({ sourceVersions, count: 13, items: ['result 12'] }));
        });
    });
    inspection.listen(socket);
    queries.listen(querySocket);
    t.after(() => { inspection.close(); queries.close(); });
    await Promise.all([once(inspection, 'listening'), once(queries, 'listening')]);

    const child = spawn(process.execPath, [path.join(__dirname, 'xrack-mcp.js'), '--project', project]);
    t.after(() => child.kill());
    const responses = readline.createInterface({ input: child.stdout })[Symbol.asyncIterator]();
    let sequence = 0;
    async function request(method, params) {
        const id = ++sequence;
        child.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n');
        const response = JSON.parse((await responses.next()).value);
        assert.equal(response.id, id);
        assert.equal(response.error, undefined);
        return response.result;
    }
    const call = (name, args) => request('tools/call', { name, arguments: args });
    assert.equal((await request('initialize', { protocolVersion: '2025-11-25' })).protocolVersion, '2025-11-25');
    assert.equal((await request('tools/list')).tools.length, 12);
    assert.equal((await call('list_sessions')).structuredContent.sessions[0].id, id);
    const recording = await call('get_recording', { session: id });
    assert.deepEqual(recording.structuredContent.steps, [{ type: 'click', id: 'submit' }]);
    const profile = await call('get_update_profile', { session: id, element: 'submit' });
    assert.equal(profile.structuredContent.plan.entries[0].decisions.updateEffect, 'paint');
    assert.equal(profile.structuredContent.updates[0].layoutReuses, 1);
    const frame = await call('get_update_profile', { session: id, frame: 4 });
    assert.equal(frame.structuredContent.updates[0].causes[0].after,'90');
    assert.deepEqual(frame.structuredContent.renderSamples,[{frame:4,geometryUploadBytes:208}]);
    const planned = await call('get_update_profile', { session: id, inputProperty: 'loading', component: 'Search' });
    assert.equal(planned.structuredContent.plan.entries.length, 1);
    assert.equal(planned.structuredContent.plan.entries[0].decisions.renderSlot, 0);
    const unrelated = await call('get_update_profile', { session: id, inputProperty: 'load' });
    assert.deepEqual(unrelated.structuredContent.plan.entries, []);
    assert.deepEqual(profile.structuredContent.updates[0].layoutReasons,
        [{ reason: 'CompatibleScene', count: 1 }]);
    const wait = await call('wait_for_property', { session: id, property: 'query', equals: 'xr' });
    assert.equal(wait.structuredContent.matched, true);
    const node = await call('get_node', { session: id, nodeKey: 'root' });
    assert.equal(node.structuredContent.componentProperties[0].value, 'xr');
    assert.deepEqual(node.structuredContent.sourceVersions, sourceVersions);
    const stack = await call('get_call_stack', { session: id, frame: 2 });
    assert.deepEqual(stack.structuredContent.stack.map(frame => frame.name), ['clicked', 'search']);
    const filled = await call('fill', { session: id, id: 'query', text: 'cloud', generation: 3 });
    assert.equal(filled.structuredContent.applied, true);
    const page = await call('read_model', { session: id, nodeKey: 'root', property: 'results', offset: 12, limit: 1, generation: 3 });
    assert.deepEqual(page.structuredContent.items, ['result 12']);
    const invalid = await call('read_model', { session: id, nodeKey: 'root', property: 'results', limit: 25 });
    assert.equal(invalid.isError, true);
    assert.equal((await call('click', { session: id, nodeKey: 'root' })).isError, true);
    expiringWait = true;
    const unsatisfied = await call('wait_for_property', { session: id, property: 'query', equals: false, timeoutMs: 1 });
    assert.equal(unsatisfied.structuredContent.matched, false);
    child.stdin.end();
    assert.equal((await once(child, 'exit'))[0], 0);
});
