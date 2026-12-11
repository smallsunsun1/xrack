const vscode = require('vscode');
const path = require('node:path');
const { randomBytes } = require('node:crypto');

function paintChanges(model, message) {
    const layout = model?.layout;
    if (!layout?.editable || model.version !== message.version
        || !['.', '#'].includes(message.tile)
        || !Array.isArray(message.cells) || message.cells.length > layout.cells.length) return undefined;
    const changes = [];
    for (const index of new Set(message.cells)) {
        const cell = Number.isSafeInteger(index) ? layout.cells[index] : undefined;
        if (!cell?.paintable) return undefined;
        if (cell.tile !== message.tile) changes.push(cell);
    }
    return changes;
}

function sourceRange({ start, end }) {
    return new vscode.Range(start.line, start.character, end.line, end.character);
}

function page(webview, media) {
    const nonce = randomBytes(16).toString('hex');
    const asset = name => webview.asWebviewUri(vscode.Uri.joinPath(media, name));
    return `<!doctype html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src ${webview.cspSource}; script-src 'nonce-${nonce}';">
    <link rel="stylesheet" href="${asset('stage-grid.css')}">
    <title>XRack Stage Grid</title>
</head>
<body>
    <header>
        <div class="heading"><h1>Stage Grid</h1><span id="dimensions"></span></div>
        <div class="toolbar">
            <div id="palette" role="group" aria-label="Grid tool">
                <button type="button" data-tool="inspect" aria-pressed="true">Inspect</button>
                <button type="button" data-tool="." aria-pressed="false">Floor</button>
                <button type="button" data-tool="#" aria-pressed="false">Wall</button>
                <button type="button" data-tool="objects" aria-pressed="false">Objects</button>
            </div>
            <button type="button" id="play">Live Preview</button>
        </div>
    </header>
    <main>
        <div id="board" role="grid" aria-label="Stage terrain"></div>
        <section id="objects" hidden aria-label="Stage objects">
            <div class="object-actions">
                <button type="button" id="move-entry">Move entry</button>
                <button type="button" id="move-objective">Move objective</button>
                <button type="button" id="cancel-move" hidden>Cancel move</button>
            </div>
            <form id="marker-form">
                <div class="marker-fields">
                    <label>Marker<select id="markers"></select></label>
                    <label>Kind<select id="marker-kind"></select></label>
                    <label>ID<input id="marker-id" type="text" required></label>
                    <label><span id="marker-tag-label">Tag</span><input id="marker-tag" type="text"></label>
                </div>
                <datalist id="marker-targets"></datalist>
                <div class="object-actions">
                    <button type="submit" id="write-marker">Add marker</button>
                    <button type="button" id="move-marker" hidden>Move</button>
                    <button type="button" id="reveal-marker" hidden>Go to source</button>
                    <button type="button" id="remove-marker" hidden>Remove</button>
                </div>
            </form>
        </section>
        <p id="status" role="status">Reading the stage…</p>
    </main>
    <script nonce="${nonce}" src="${asset('stage-grid.js')}"></script>
</body>
</html>`;
}

function registerStageGrid(context, fetchGrid, openPreview, editObjects) {
    const panels = new Map();
    const command = vscode.commands.registerCommand('xrack.openStageGrid', () => {
        const source = vscode.window.activeTextEditor;
        const document = source?.document;
        if (document?.languageId !== 'xrack-stage' || document.uri.scheme !== 'file') {
            void vscode.window.showInformationMessage('Open an .xrstage file to edit its grid.');
            return;
        }
        const uri = document.uri.toString();
        if (panels.has(uri)) {
            panels.get(uri).reveal(vscode.ViewColumn.Beside, true);
            return;
        }
        const media = vscode.Uri.joinPath(context.extensionUri, 'media');
        const panel = vscode.window.createWebviewPanel(
            'xrackStageGrid', `Stage Grid · ${path.basename(document.fileName)}`,
            { viewColumn: vscode.ViewColumn.Beside, preserveFocus: true },
            { enableScripts: true, localResourceRoots: [media] },
        );
        panels.set(uri, panel);
        let model;
        let timer;
        let editInProgress = false;
        let disposed = false;
        let ready = false;
        const post = (type, data) => {
            if (!disposed) void panel.webview.postMessage({ type, ...data });
        };
        const status = message => post('status', { message });
        const refresh = (attempt = 0) => {
            clearTimeout(timer);
            model = undefined;
            if (!ready || disposed) return;
            timer = setTimeout(async () => {
                const version = document.version;
                try {
                    const result = await fetchGrid({ textDocument: { uri, version } });
                    if (disposed || document.version !== version) return;
                    if (result?.version === version) {
                        model = result;
                        post('grid', { model });
                    } else if (attempt < 2) {
                        refresh(attempt + 1);
                    } else status('Stage data is unavailable.');
                } catch (error) {
                    status(error.message);
                }
            }, 35);
        };
        const sourceEditor = () => vscode.window.visibleTextEditors.find(editor => editor.document === document)
            ?? vscode.window.showTextDocument(document, { viewColumn: source.viewColumn, preserveFocus: true });
        const applyEdits = async (version, edits, success) => {
            const editor = await sourceEditor();
            const applied = !disposed && document.version === version
                && edits.every(edit => edit.expected === undefined || document.getText(edit.range) === edit.expected)
                && await editor.edit(builder => {
                    for (const edit of edits) builder.replace(edit.range, edit.text);
                }, { undoStopBefore: true, undoStopAfter: true });
            status(applied ? success : 'The stage changed before the edit could be applied.');
        };
        const paint = async message => {
            const changes = paintChanges(model, message);
            if (!changes || document.version !== message.version) {
                status('Stroke skipped. Paint only current floor or wall cells away from markers.');
                return;
            }
            if (changes.length === 0) {
                status('These cells already use that tile.');
                return;
            }
            const edits = changes.map(cell => ({ range: sourceRange(cell.range), text: message.tile, expected: cell.tile }));
            await applyEdits(message.version, edits, `Painted ${edits.length} ${edits.length === 1 ? 'cell' : 'cells'}.`);
        };
        const changeObjects = async message => {
            const { version, action } = message;
            if (!model || version !== model.version || document.version !== version) {
                status('The stage changed. Select the object again.');
                return;
            }
            const result = await editObjects({ textDocument: { uri, version }, action });
            if (result?.version !== version || document.version !== version) {
                status('Stage object data changed or is unavailable.');
                return;
            }
            if (!result.edits?.length) {
                status(result.message ?? 'The stage already matches this edit.');
                return;
            }
            const edits = result.edits.map(edit => ({ range: sourceRange(edit.range), text: edit.newText }));
            await applyEdits(version, edits, 'Stage objects updated.');
        };
        const subscriptions = [
            vscode.workspace.onDidChangeTextDocument(event => {
                if (event.document === document && event.contentChanges.length) refresh();
            }),
            vscode.workspace.onDidCloseTextDocument(closed => {
                if (closed === document) panel.dispose();
            }),
            panel.webview.onDidReceiveMessage(async message => {
                try {
                    switch (message.type) {
                        case 'ready':
                            ready = true;
                            refresh();
                            break;
                        case 'play':
                            openPreview(document);
                            break;
                        case 'paint':
                        case 'objects':
                            if (editInProgress) break;
                            editInProgress = true;
                            try {
                                await (message.type === 'paint' ? paint(message) : changeObjects(message));
                            } finally {
                                editInProgress = false;
                            }
                            break;
                        case 'reveal': {
                            const layout = model?.layout;
                            const cell = Number.isSafeInteger(message.cell) && layout?.cells[message.cell];
                            if (cell && model.version === message.version && document.version === message.version) {
                                const rangeModel = message.marker === undefined ? cell.range
                                    : cell.markers.find(marker => marker.id === message.marker)?.range;
                                if (!rangeModel) break;
                                const editor = await sourceEditor();
                                if (document.version !== message.version || disposed) break;
                                const range = sourceRange(rangeModel);
                                editor.selection = new vscode.Selection(range.start, range.end);
                                editor.revealRange(range);
                            }
                            break;
                        }
                    }
                } catch (error) {
                    status(error.message);
                }
            }),
        ];
        panel.onDidDispose(() => {
            disposed = true;
            clearTimeout(timer);
            panels.delete(uri);
            for (const subscription of subscriptions) subscription.dispose();
        });
        panel.webview.html = page(panel.webview, media);
    });
    context.subscriptions.push(command, { dispose: () => {
        for (const panel of panels.values()) panel.dispose();
    } });
}

module.exports = { paintChanges, registerStageGrid };
