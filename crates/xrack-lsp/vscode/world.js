const vscode = require('vscode');
const path = require('node:path');
const {randomBytes} = require('node:crypto');
const {playScene} = require('./scene-player');
const {range} = require('./visual-editor');
const {definition, inspectionSource} = require('./world-model');

function page(webview, media) {
    const nonce = randomBytes(16).toString('hex');
    const asset = name => webview.asWebviewUri(vscode.Uri.joinPath(media, name));
    return `<!doctype html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width,initial-scale=1">
    <meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src ${
        webview.cspSource}; script-src 'nonce-${nonce}';">
    <link rel="stylesheet" href="${asset('world.css')}">
    <title>World Inspector</title>
</head>
<body>
    <header><h1>World Inspector</h1><select id="world" aria-label="Game world"></select>
        <button id="restart">Restart</button><button id="live">Live Preview</button></header>
    <p id="notice" role="status">Loading world…</p>
    <main hidden>
        <div class="bar"><strong id="room"></strong><span id="visit"></span><span id="counts"></span></div>
        <img id="render" alt="Running world. Click its controls to play." draggable="false">
        <div class="bar"><h2>Instances</h2><input type="search" id="filter" placeholder="Find a placement, part or kind" aria-label="Filter entities">
            <label><input type="checkbox" id="all" checked>Show inactive</label></div>
        <div id="workspace">
            <section id="tree" aria-label="Live entities"></section>
            <section id="details">
                <h2 id="title"></h2>
                <div id="identity"></div>
                <dl id="properties"></dl>
                <div class="bar"><button id="place">Go to placement</button><button id="part">Open prefab</button></div>
            </section>
        </div>
        <div class="bar"><h2>Recent changes</h2><button id="clear">Clear</button></div>
        <section id="events"></section>
    </main>
    <script nonce="${nonce}" src="${asset('world.js')}"></script>
</body></html>`;
}

function registerWorld(context, fetch, openPreview) {
    const panels = new Map();
    context.subscriptions.push(vscode.commands.registerCommand('xrack.openWorldInspector', () => {
        const editor = vscode.window.activeTextEditor;
        const doc = editor?.document;
        if (doc?.languageId !== 'xrack' || doc.uri.scheme !== 'file') {
            void vscode.window.showInformationMessage('Open a local .xr window containing a named GameWorld.');
            return;
        }
        const uri = doc.uri.toString();
        if (panels.has(uri)) {
            panels.get(uri).reveal(vscode.ViewColumn.Beside, true);
            return;
        }
        const media = vscode.Uri.joinPath(context.extensionUri, 'media');
        const panel = vscode.window.createWebviewPanel(
            'xrackWorldInspector', 'World · ' + path.basename(doc.fileName),
            {viewColumn: vscode.ViewColumn.Beside, preserveFocus: true},
            {enableScripts: true, localResourceRoots: [media]});
        panels.set(uri, panel);
        let scene, model, timer;
        let token = 0, selected = 0, disposed = false;
        const post = data => {
            if (!disposed) void panel.webview.postMessage({token, ...data});
        };
        function stop() {
            clearTimeout(timer);
            token++;
            scene?.stop();
            scene = undefined;
        }
        function refresh(attempt = 0) {
            stop();
            const id = token, version = doc.version;
            if (disposed || doc.isClosed || !panel.visible) return;
            timer = setTimeout(async () => {
                const active = () => !disposed && id === token && version === doc.version;
                try {
                    const result = await fetch({textDocument: {uri, version}});
                    if (!active()) return;
                    if (result?.version !== version) {
                        if (attempt < 6)
                            refresh(attempt + 1);
                        else
                            post({type: 'error', message: 'Waiting for the language server. Restart to retry.'});
                        return;
                    }
                    if (!model)
                        selected = Math.max(
                            0, result.worlds.findIndex(w => range(w.range).contains(editor.selection.active)));
                    selected = Math.max(0, Math.min(selected, result.worlds.length - 1));
                    model = result.worlds[selected];
                    if (!model) throw Error('Add a named GameWorld to an exported window.');
                    const point = model.insert.start;
                    const text = inspectionSource(
                        doc.getText(), model, doc.offsetAt(new vscode.Position(point.line, point.character)));
                    post({type: 'model', world: model, names: result.worlds.map(w => w.label), selected});
                    scene = playScene(context, doc, model, message => {
                        if (active()) post(message);
                    }, {type: 'world_snapshot', text});
                } catch (error) {
                    if (active()) post({type: 'error', message: error.message});
                }
            }, 90);
        }
        const dependsOn = d => model?.library === d.uri.toString() || model?.scene === d.uri.toString() ||
            scene?.dependsOn(d.fileName);
        const listeners = [
            vscode.workspace.onDidChangeTextDocument(e => {
                if (e.contentChanges.length && (e.document === doc || dependsOn(e.document))) refresh();
            }),
            vscode.workspace.onDidCloseTextDocument(d => {
                if (d === doc)
                    panel.dispose();
                else if (dependsOn(d))
                    refresh();
            }),
            panel.onDidChangeViewState(() => {
                if (!panel.visible) stop();
            }),
            panel.webview.onDidReceiveMessage(async message => {
                if (disposed || !message) return;
                try {
                    if (message.type === 'ready' || message.type === 'restart') {
                        refresh();
                        return;
                    }
                    if (message.type === 'live') {
                        await openPreview(doc);
                        return;
                    }
                    if (message.token !== token || !model) return;
                    if (message.type === 'select' && Number.isInteger(message.index) && message.index >= 0) {
                        selected = message.index;
                        refresh();
                    } else if (message.type === 'click') {
                        scene?.click(message.x, message.y);
                    } else if (message.type === 'locate') {
                        const target =
                            definition(model, message.id, message.part, message.placement, message.prefab);
                        if (!target) throw Error('No literal declaration is available for this instance.');
                        const address = vscode.Uri.parse(target.uri);
                        if (address.scheme !== 'file') return;
                        const file = await vscode.workspace.openTextDocument(address);
                        if (disposed || message.token !== token) return;
                        await vscode.window.showTextDocument(file, {
                            viewColumn: editor.viewColumn,
                            preview: false,
                            preserveFocus: true,
                            selection: range(target.range)
                        });
                    }
                } catch (error) {
                    post({type: 'notice', message: error.message});
                }
            }),
        ];
        panel.onDidDispose(() => {
            disposed = true;
            stop();
            panels.delete(uri);
            for (const item of listeners) item.dispose();
        });
        panel.webview.html = page(panel.webview, media);
    }));
}
module.exports = {registerWorld};
