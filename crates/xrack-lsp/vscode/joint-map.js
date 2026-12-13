const vscode = require('vscode');
const {randomBytes} = require('node:crypto');
const path = require('node:path');
const {createRenderer, range, sourceHistory} = require('./visual-editor');
const {modelFor, planEdits, previewSource} = require('./joint-map-model');

function page(webview, media) {
    const nonce = randomBytes(16).toString('hex');
    const asset = file => webview.asWebviewUri(vscode.Uri.joinPath(media, file));
    return `<!doctype html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src ${
        webview.cspSource}; script-src 'nonce-${nonce}';">
    <link rel="stylesheet" href="${asset('joint-map.css')}">
    <title>XRack Joint Map</title>
</head>
<body>
    <header>
        <h1>Joint Map</h1>
        <select id="controller" aria-label="Retarget controller"></select>
        <button id="undo" disabled title="Undo joint edit">Undo</button>
        <button id="redo" disabled title="Redo joint edit">Redo</button>
        <button id="refresh" title="Reload the current assets">Reload</button>
        <button id="preview">Live Preview</button>
    </header>
    <p id="status" role="status">Reading the current document…</p>
    <main hidden>
        <div class="bar">
            <label>Clip <select id="clip"></select></label>
            <label class="amount">Mix <input id="mix" type="range" min="0" max="100" step="1" value="100"><output id="percent">100%</output></label>
            <button id="bones" aria-pressed="true">Bones</button>
            <button id="reset-view" title="Restore the camera angle">Reset view</button>
        </div>
        <section id="stage" aria-label="Drag to orbit. Click a joint to select it.">
            <img id="render" draggable="false" alt="Source and target pose">
            <svg id="points" viewBox="0 0 760 304" aria-hidden="true"></svg>
            <div class="tag source" id="left-label"></div><div class="tag target" id="right-label"></div>
            <div id="loading">Preparing models…</div>
        </section>
        <div class="bar timeline">
            <button id="play" aria-label="Play animation">▶</button>
            <input id="time" type="range" min="0" max="1000" step="1" value="0" aria-label="Clip position">
            <output id="position">0.00 / 0.00 s</output>
        </div>
        <div class="summary">
            <strong id="count"></strong>
            <input id="filter" type="search" placeholder="Find a joint" aria-label="Filter joints">
            <button id="auto" title="Link unclaimed joints by unique name">Match names</button>
        </div>
        <div id="problems" aria-label="Invalid rows"></div>
        <section id="lists" aria-label="Joint hierarchies">
            <svg id="connections" aria-hidden="true"></svg>
            <div id="source" class="tree source" aria-label="Source joints"></div>
            <div id="target" class="tree target" aria-label="Target joints"></div>
        </section>
        <footer>
            <div class="selection">
                <span id="from" class="source"></span><span>→</span><span id="to" class="target"></span>
                <button id="locate">Go to source</button>
            </div>
            <div class="actions">
                <label>Translation scale <input id="scale" type="number" min="0" step="any" value="0"></label>
                <button id="clear">Clear pick</button>
                <button id="unlink">Unlink</button>
                <button class="primary" id="apply">Apply</button>
            </div>
        </footer>
    </main>
    <script nonce="${nonce}" src="${asset('joint-map.js')}"></script>
</body></html>`;
}

function registerJointMap(context, fetchMaps, openPreview) {
    const panels = new Map();
    context.subscriptions.push(vscode.commands.registerCommand('xrack.openJointMap', () => {
        const editor = vscode.window.activeTextEditor;
        const doc = editor?.document;
        if (doc?.languageId !== 'xrack' || doc.uri.scheme !== 'file') {
            void vscode.window.showInformationMessage(
                'Open a local .xr file with an AnimationRetarget3D mapping.');
            return;
        }
        const uri = doc.uri.toString();
        if (panels.has(uri)) {
            panels.get(uri).reveal(vscode.ViewColumn.Beside, true);
            return;
        }
        const media = vscode.Uri.joinPath(context.extensionUri, 'media');
        const panel = vscode.window.createWebviewPanel(
            'xrackJointMap', 'Joint Map · ' + path.basename(doc.fileName),
            {viewColumn: vscode.ViewColumn.Beside, preserveFocus: true},
            {enableScripts: true, localResourceRoots: [media]});
        panels.set(uri, panel);
        let disposed = false;
        let busy = false;
        let ready = false;
        let revision = 0;
        let timer;
        let snapshot;
        let current;
        let selected = 0;
        let renderer;
        let queued;
        let sampling = false;
        const post = message => {
            if (!disposed) void panel.webview.postMessage(message);
        };
        const status = message => post({type: 'notice', message});
        const source = () => vscode.window.visibleTextEditors.find(item => item.document === doc) ??
            vscode.window.showTextDocument(doc, {viewColumn: editor.viewColumn, preserveFocus: true});
        const active = token => !disposed && token === revision && snapshot?.version === doc.version;
        const sample = async () => {
            if (sampling || !ready) return;
            sampling = true;
            try {
                while (queued && ready && !disposed) {
                    const {token, frame, generation} = queued;
                    queued = undefined;
                    if (!active(token)) continue;
                    try {
                        const reply = await renderer.request(frame);
                        if (!active(token)) continue;
                        if (reply.error || !reply.joint_frame || !reply.image)
                            throw Error(reply.error ?? 'No joint positions returned.');
                        post({type: 'frame', token, generation, pose: reply.joint_frame, image: reply.image});
                    } catch (error) {
                        if (active(token)) post({type: 'render-error', token, generation, message: error.message});
                    }
                }
            } finally {
                sampling = false;
                if (ready && queued) void sample();
            }
        };
        const load = async (map, token) => {
            try {
                if (!renderer?.alive) {
                    renderer = createRenderer(context, doc);
                }
                const loaded = await renderer.request({
                    type: 'load',
                    filename: doc.fileName,
                    text: previewSource(map),
                    component: 'XrackJointPreview',
                    scale: 1.5
                });
                if (!active(token)) return;
                if (loaded.error) throw Error(loaded.error);
                const started = await renderer.request({type: 'activate'});
                if (!active(token)) return;
                if (started.error) throw Error(started.error);
                ready = true;
                void sample();
            } catch (error) {
                if (active(token)) post({type: 'render-error', token, message: error.message});
            }
        };
        const showMap = () => {
            ready = false;
            queued = undefined;
            const token = ++revision;
            current = snapshot.maps[selected];
            history.report();
            const names = snapshot.maps.map(m => m.label);
            if (!current || current.error) {
                post({
                    type: 'empty',
                    message:
                        current?.error ?? 'Add an AnimationRetarget3D with an inline mapping to this document.',
                    names,
                    selected,
                    token
                });
                return;
            }
            post({
                type: 'model',
                token,
                names,
                selected,
                rows: modelFor(current),
                source: current.source,
                target: current.target,
                clip: current.clip,
                fallback: !current.alignment
            });
            void load(current, token);
        };
        const refresh = (attempt = 0) => {
            clearTimeout(timer);
            const token = ++revision;
            ready = false;
            queued = undefined;
            current = undefined;
            if (disposed || doc.isClosed) return;
            timer = setTimeout(async () => {
                const version = doc.version;
                try {
                    const result = await fetchMaps({textDocument: {uri, version}});
                    if (disposed || token !== revision || doc.version !== version) return;
                    if (result?.version !== version) {
                        if (attempt < 4)
                            refresh(attempt + 1);
                        else
                            post({
                                type: 'empty',
                                message: 'The language server could not read this revision. Reload to retry.'
                            });
                        return;
                    }
                    const label = snapshot?.maps[selected]?.label;
                    if (!label || label !== result.maps[selected]?.label) {
                        selected = Math.max(
                            0,
                            result.maps.findIndex(
                                m =>
                                    label ? m.label === label : range(m.range).contains(editor.selection.active)));
                    }
                    snapshot = result;
                    showMap();
                } catch (error) {
                    if (token === revision) post({type: 'empty', message: error.message});
                }
            }, 60);
        };
        const history = sourceHistory(doc, source, post);
        const action = message => history.apply(
            message.type, () => active(message.token) && current && !current.error,
            (...args) => planEdits(current, message, ...args));
        const listeners = [
            vscode.workspace.onDidChangeTextDocument(event => {
                if (event.document !== doc || !event.contentChanges.length) return;
                if (!busy) history.clear();
                refresh();
            }),
            vscode.workspace.onDidSaveTextDocument(asset => {
                if (current && !current.error && [
                        current.source, current.target
                    ].some(side => path.resolve(path.dirname(doc.fileName), side.file) === asset.fileName))
                    refresh();
            }),
            vscode.workspace.onDidCloseTextDocument(closed => {
                if (doc === closed) panel.dispose();
            }),
            panel.webview.onDidReceiveMessage(async message => {
                if (!message || disposed) return;
                try {
                    if (message.type === 'ready' || message.type === 'refresh') {
                        refresh();
                        return;
                    }
                    if (message.type === 'preview') {
                        await openPreview(doc);
                        return;
                    }
                    if (!active(message.token)) return;
                    if (message.type === 'select' && Number.isInteger(message.index) &&
                        snapshot.maps[message.index]) {
                        selected = message.index;
                        showMap();
                        return;
                    }
                    if (!current || current.error) return;
                    if (message.type === 'frame') {
                        if (![message.time, message.yaw, message.pitch, message.strength].every(Number.isFinite))
                            return;
                        if (message.clip !== '' && !current.source.clips.includes(message.clip)) return;
                        const frame = {
                            type: 'joint_frame',
                            time: message.time,
                            yaw: message.yaw,
                            pitch: message.pitch,
                            strength: message.strength,
                            clip: message.clip,
                            joints: [current.source, current.target].map(side => side.joints.map(j => j.id))
                        };
                        queued = {token: revision, frame, generation: message.generation};
                        void sample();
                    } else if (message.type === 'locate' && Number.isInteger(message.index)) {
                        const row = current.mapping.rows[message.index];
                        if (!row) return;
                        const view = await source();
                        if (!active(message.token)) return;
                        const span = range(row.range);
                        view.selection = new vscode.Selection(span.start, span.end);
                        view.revealRange(span, vscode.TextEditorRevealType.InCenterIfOutsideViewport);
                    } else if (['apply', 'remove', 'match', 'undo', 'redo'].includes(message.type) && !busy) {
                        busy = true;
                        try {
                            await action(message);
                        } finally {
                            busy = false;
                        }
                    }
                } catch (error) {
                    status(error.message);
                }
            }),
        ];
        panel.onDidDispose(() => {
            disposed = true;
            revision++;
            clearTimeout(timer);
            panels.delete(uri);
            for (const listener of listeners) listener.dispose();
            void renderer?.stop();
        });
        panel.webview.html = page(panel.webview, media);
    }));
}

module.exports = {registerJointMap};
