const path = require('node:path');
const {randomBytes} = require('node:crypto');
const vscode = require('vscode');
const {planGraph, rowFor} = require('./animation-graph-model');
const {range, sourceHistory} = require('./visual-editor');
const {playScene} = require('./scene-player');

function page(webview, media) {
    const nonce = randomBytes(16).toString('hex');
    const asset = file => webview.asWebviewUri(vscode.Uri.joinPath(media, file));
    return `<!doctype html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width,initial-scale=1">
    <meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src ${
        webview.cspSource}; script-src 'nonce-${nonce}';">
    <link rel="stylesheet" href="${asset('animation-graph.css')}">
    <title>Animation Graph</title>
</head>
<body>
    <header>
        <h1>Animation Graph</h1>
        <select id="graph" aria-label="Graph"></select>
        <button id="undo" disabled>Undo</button><button id="redo" disabled>Redo</button>
        <button id="refresh">Reload</button><button id="live">Live Preview</button>
    </header>
    <p id="notice" role="status">Reading the current document…</p>
    <main hidden>
        <div class="bar">
            <span id="counts"></span>
            <button id="add">+ State</button><button id="connect">+ Transition</button>
            <button id="layout">Arrange</button>
            <button id="run" class="primary">▶ Run scene</button>
        </div>
        <section id="board" aria-label="Drag a state to move it. Drag its port to another state to connect them.">
            <svg id="canvas" xmlns="http://www.w3.org/2000/svg" role="group" aria-label="Animation state machine">
                <defs>
                    <marker id="arrow" viewBox="0 0 9 8" refX="8" refY="4" markerWidth="8" markerHeight="7" orient="auto"><path d="M0 0 L9 4 L0 8Z"/></marker>
                    <marker id="active-arrow" viewBox="0 0 9 8" refX="8" refY="4" markerWidth="8" markerHeight="7" orient="auto"><path d="M0 0 L9 4 L0 8Z"/></marker>
                </defs>
                <g id="edges"></g><g id="nodes"></g>
                <path id="draft"></path>
            </svg>
        </section>
        <div class="bar inspector">
            <select id="row" aria-label="State or transition"></select>
            <button id="locate">Go to source</button>
            <button id="remove">Remove</button>
        </div>
        <form id="form">
            <div id="fields"></div>
            <div class="bar"><span id="hint"></span><button type="submit" id="apply" class="primary">Apply</button></div>
        </form>
        <section id="stage" hidden>
            <div class="bar"><strong id="state"></strong><span id="event"></span><button id="follow">Follow edge</button><button id="restart">Restart</button></div>
            <div id="trail" aria-label="Recent requests"></div>
            <img id="render" alt="Running scene. Use the scene's own controls." draggable="false">
            <p id="detail"></p>
        </section>
    </main>
    <script nonce="${nonce}" src="${asset('animation-graph.js')}"></script>
</body>
</html>`;
}

function registerAnimationGraph(context, fetchGraphs, openPreview) {
    const panels = new Map();
    context.subscriptions.push(vscode.commands.registerCommand('xrack.openAnimationGraph', () => {
        const editor = vscode.window.activeTextEditor;
        const doc = editor?.document;
        if (doc?.languageId !== 'xrack' || doc.uri.scheme !== 'file') {
            void vscode.window.showInformationMessage('Open a local .xr file with a GameAnimationGraph.');
            return;
        }
        const uri = doc.uri.toString();
        if (panels.has(uri)) {
            panels.get(uri).reveal(vscode.ViewColumn.Beside, true);
            return;
        }
        const media = vscode.Uri.joinPath(context.extensionUri, 'media');
        const panel = vscode.window.createWebviewPanel(
            'xrackAnimationGraph', 'Graph · ' + path.basename(doc.fileName),
            {viewColumn: vscode.ViewColumn.Beside, preserveFocus: true},
            {enableScripts: true, localResourceRoots: [media]});
        panels.set(uri, panel);
        let selected = 0, token = 0;
        let snapshot, current, scene, timer;
        let disposed = false, busy = false, running = false;
        const post = message => {
            if (!disposed) void panel.webview.postMessage({token, ...message});
        };
        const source = () => vscode.window.visibleTextEditors.find(e => e.document === doc) ??
            vscode.window.showTextDocument(doc, {viewColumn: editor.viewColumn, preserveFocus: true});
        const history = sourceHistory(doc, source, post);
        const active = id => !disposed && id === token && snapshot?.version === doc.version;
        const stop = () => {
            scene?.stop();
            scene = undefined;
        };
        function run() {
            stop();
            const id = token;
            if (!running || !current?.id || current.error) {
                running = false;
                post({type: 'stopped'});
                return;
            }
            post({type: 'running'});
            try {
                scene = playScene(context, doc, current, message => {
                    if (!active(id)) return;
                    if (message.type === 'stopped') running = false;
                    post(message);
                });
            } catch (error) {
                running = false;
                post({type: 'stopped', message: error.message});
            }
        }
        function show() {
            stop();
            token++;
            current = snapshot.graphs[selected];
            const names = snapshot.graphs.map(g => g.label);
            history.report();
            if (!current || current.error) {
                post({
                    type: 'empty',
                    names,
                    selected,
                    message: current?.error ?? 'Add a GameAnimationGraph with inline states and transitions.'
                });
                return;
            }
            post({type: 'model', current, names, selected});
            run();
        }
        function refresh(attempt = 0) {
            stop();
            clearTimeout(timer);
            const id = ++token;
            current = undefined;
            if (disposed || doc.isClosed) return;
            timer = setTimeout(async () => {
                const version = doc.version;
                try {
                    const data = await fetchGraphs({textDocument: {uri, version}});
                    if (disposed || id !== token || version !== doc.version) return;
                    if (data?.version !== version) {
                        if (attempt < 6)
                            refresh(attempt + 1);
                        else
                            post({type: 'empty', message: 'Language server not ready. Reload to retry.'});
                        return;
                    }
                    const name = snapshot?.graphs[selected]?.label;
                    if (!name || name !== data.graphs[selected]?.label)
                        selected = Math.max(
                            0,
                            data.graphs.findIndex(
                                g => name ? g.label === name : range(g.range).contains(editor.selection.active)));
                    snapshot = data;
                    show();
                } catch (error) {
                    if (id === token) post({type: 'empty', message: error.message});
                }
            }, 100);
        }
        const listeners = [
            vscode.workspace.onDidChangeTextDocument(e => {
                if (!e.contentChanges.length) return;
                if (e.document === doc) {
                    if (!busy) history.clear();
                    refresh();
                } else if (scene?.dependsOn(e.document.fileName))
                    refresh();
            }),
            vscode.workspace.onDidCloseTextDocument(d => {
                if (d === doc) panel.dispose();
            }),
            panel.onDidChangeViewState(() => {
                if (!panel.visible) {
                    stop();
                    running = false;
                }
            }),
            panel.webview.onDidReceiveMessage(async message => {
                if (disposed || !message) return;
                try {
                    if (message.type === 'ready' || message.type === 'refresh') {
                        refresh();
                        return;
                    }
                    if (message.type === 'live') {
                        await openPreview(doc);
                        return;
                    }
                    if (!active(message.token)) return;
                    if (message.type === 'select' && Number.isInteger(message.index) &&
                        snapshot.graphs[message.index]) {
                        selected = message.index;
                        running = false;
                        show();
                        return;
                    }
                    if (!current || current.error) return;
                    switch (message.type) {
                        case 'run':
                            running = message.enabled === true;
                            run();
                            break;
                        case 'click':
                            scene?.click(message.x, message.y);
                            break;
                        case 'locate': {
                            const row = rowFor(current, message.table, message.index);
                            if (!row) return;
                            const span = range(row.range);
                            const view = await source();
                            if (!active(message.token)) return;
                            view.selection = new vscode.Selection(span.start, span.end);
                            view.revealRange(span, vscode.TextEditorRevealType.InCenterIfOutsideViewport);
                            break;
                        }
                        case 'apply':
                        case 'remove':
                        case 'undo':
                        case 'redo':
                            if (busy) return;
                            busy = true;
                            try {
                                await history.apply(
                                    message.type, () => active(message.token),
                                    (...args) => planGraph(current, message, ...args));
                            } finally {
                                busy = false;
                            }
                            break;
                    }
                } catch (error) {
                    post({type: 'notice', message: error.message});
                }
            }),
        ];
        panel.onDidDispose(() => {
            disposed = true;
            clearTimeout(timer);
            stop();
            panels.delete(uri);
            for (const listener of listeners) listener.dispose();
        });
        panel.webview.html = page(panel.webview, media);
    }));
}

module.exports = {registerAnimationGraph};
