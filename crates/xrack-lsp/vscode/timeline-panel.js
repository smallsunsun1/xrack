const vscode = require('vscode');
const path = require('node:path');
const {range, createRenderer, sourceHistory} = require('./visual-editor');

// Timeline panels serialize source edits and sample the most recent
// requested frame on a dedicated interpreter. A new revision invalidates
// pending replies from the old controller before a new load is queued.
function registerTimeline(context, fetchEntries, openPreview, options) {
    const panels = new Map();
    context.subscriptions.push(vscode.commands.registerCommand(options.command, () => {
        const editor = vscode.window.activeTextEditor;
        const doc = editor?.document;
        if (doc?.languageId !== 'xrack' || doc.uri.scheme !== 'file') {
            void vscode.window.showInformationMessage(options.hint);
            return;
        }
        const uri = doc.uri.toString();
        if (panels.has(uri)) {
            panels.get(uri).reveal(vscode.ViewColumn.Beside, true);
            return;
        }
        const media = vscode.Uri.joinPath(context.extensionUri, 'media');
        const panel = vscode.window.createWebviewPanel(
            options.panel, options.title + ' · ' + path.basename(doc.fileName),
            {viewColumn: vscode.ViewColumn.Beside, preserveFocus: true},
            {enableScripts: true, localResourceRoots: [media]});
        panels.set(uri, panel);
        let token = 0, selected = 0, disposed = false, busy = false, sampling = false, ready = false;
        let snapshot, entry, renderer, timer, pending;
        let dependencies = new Set();
        const post = message => {
            if (!disposed) void panel.webview.postMessage({token, ...message});
        };
        const source = () => vscode.window.visibleTextEditors.find(view => view.document === doc) ??
            vscode.window.showTextDocument(doc, {viewColumn: editor.viewColumn, preserveFocus: true});
        const history = sourceHistory(doc, source, post);
        const active = id => !disposed && id === token && snapshot?.version === doc.version;
        async function sample() {
            if (sampling || !ready) return;
            sampling = true;
            try {
                while (pending && ready && !disposed) {
                    const query = pending;
                    pending = undefined;
                    if (!active(query.token)) continue;
                    try {
                        const reply = await renderer.request(query.frame);
                        if (!active(query.token)) continue;
                        if (reply.error || !reply[options.response] || !reply.image)
                            throw Error(reply.error ?? 'Timeline sample unavailable.');
                        post({
                            type: 'frame',
                            sequence: query.sequence,
                            [options.result]: reply[options.response],
                            image: reply.image
                        });
                    } catch (error) {
                        if (active(query.token)) post({type: 'error', message: error.message});
                    }
                }
            } finally {
                sampling = false;
                if (pending && ready) void sample();
            }
        }
        async function load(id) {
            try {
                const text = options.previewSource(
                    doc.getText(), entry, snapshot[options.list],
                    p => doc.offsetAt(new vscode.Position(p.line, p.character)));
                if (!renderer?.alive) renderer = createRenderer(context, doc);
                const buffers = Object.fromEntries(
                    vscode.workspace.textDocuments
                        .filter(d => d !== doc && d.isDirty && d.uri.scheme === 'file' && d.languageId === 'xrack')
                        .map(d => [d.fileName, d.getText()]));
                const loaded = await renderer.request(
                    {type: 'load', filename: doc.fileName, text, buffers, component: entry.component, scale: 1.5});
                if (!active(id)) return;
                if (loaded.error || loaded.component !== entry.component)
                    throw Error(loaded.error ?? 'Select a timeline inside an exported window.');
                dependencies = new Set(loaded.inputs?.map(file => path.resolve(file)));
                const started = await renderer.request({type: 'activate'});
                if (!active(id)) return;
                if (started.error) throw Error(started.error);
                ready = true;
                void sample();
            } catch (error) {
                if (active(id)) post({type: 'error', message: error.message});
            }
        }
        function configure() {
            token++;
            ready = false;
            pending = undefined;
            entry = snapshot[options.list][selected];
            const names = snapshot[options.list].map(r => r.label);
            history.report();
            if (!entry || entry.error) {
                post({type: 'empty', names, selected, message: entry?.error ?? options.hint});
                return;
            }
            post({type: 'model', names, selected, [options.model]: entry});
            void load(token);
        }
        function refresh(attempt = 0) {
            clearTimeout(timer);
            ready = false;
            pending = undefined;
            entry = undefined;
            const id = ++token;
            if (disposed || doc.isClosed) return;
            timer = setTimeout(async () => {
                const version = doc.version;
                try {
                    const data = await fetchEntries({textDocument: {uri, version}});
                    if (disposed || id !== token || version !== doc.version) return;
                    if (data?.version !== version) {
                        if (attempt < 6)
                            refresh(attempt + 1);
                        else
                            post({type: 'empty', message: 'Language server not ready. Reload to retry.'});
                        return;
                    }
                    const label = snapshot?.[options.list][selected]?.label;
                    if (!label || label !== data[options.list][selected]?.label)
                        selected = Math.max(
                            0,
                            data[options.list].findIndex(
                                r => label ? r.label === label :
                                             options.contains(r, editor.selection.active, range)));
                    snapshot = data;
                    configure();
                } catch (error) {
                    if (id === token) post({type: 'empty', message: error.message});
                }
            }, 85);
        }
        function dependsOn(other) {
            return dependencies.has(path.resolve(other.fileName)) ||
                options.library?.(entry) === other.uri.toString() ||
                (options.library && entry?.error && other.languageId === 'xrack');
        }
        const listeners = [
            vscode.workspace.onDidChangeTextDocument(e => {
                if (!e.contentChanges.length) return;
                if (e.document === doc) {
                    if (!busy) history.clear();
                    refresh();
                } else if (dependsOn(e.document)) refresh();
            }),
            vscode.workspace.onDidCloseTextDocument(closed => {
                if (doc === closed) panel.dispose();
                else if (dependsOn(closed)) refresh();
            }),
            panel.onDidChangeViewState(() => {
                if (!panel.visible) {
                    token++;
                    ready = false;
                    pending = undefined;
                    clearTimeout(timer);
                    void renderer?.stop();
                    renderer = undefined;
                }
            }),
            panel.webview.onDidReceiveMessage(async message => {
                if (!message || disposed) return;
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
                        snapshot[options.list][message.index]) {
                        selected = message.index;
                        configure();
                        return;
                    }
                    if (!entry || entry.error) return;
                    if (message.type === 'library' && options.definition) {
                        const site = options.definition(entry, message);
                        if (!site) return;
                        const target = vscode.Uri.parse(site.uri);
                        if (target.scheme !== 'file') return;
                        const file = await vscode.workspace.openTextDocument(target);
                        if (!active(message.token)) return;
                        await vscode.window.showTextDocument(file, {
                            viewColumn: editor.viewColumn, preview: false,
                            preserveFocus: true, selection: range(site.range),
                        });
                        return;
                    }
                    if (message.type === 'frame') {
                        const {time, sequence, slot} = message;
                        if (!Number.isSafeInteger(sequence) || !Number.isFinite(time) || time < 0 ||
                            !Number.isInteger(slot) || slot < -1)
                            return;
                        const frame = options.frame(entry, message);
                        if (!frame) return;
                        pending = {token, sequence, frame};
                        void sample();
                    } else if (message.type === 'locate' && Number.isInteger(message.index)) {
                        const target = options.locate(entry, message);
                        const view = await source();
                        if (!active(message.token) || !target) return;
                        const span = range(target);
                        view.selection = new vscode.Selection(span.start, span.end);
                        view.revealRange(span, vscode.TextEditorRevealType.InCenterIfOutsideViewport);
                    } else if (['apply', 'remove', 'add', 'undo', 'redo'].includes(message.type) && !busy) {
                        busy = true;
                        try {
                            await history.apply(
                                message.type, () => active(message.token),
                                (...args) => options.plan(entry, message, ...args));
                        } finally {
                            busy = false;
                        }
                    }
                } catch (error) {
                    post({type: 'notice', message: error.message});
                }
            })
        ];
        panel.onDidDispose(() => {
            disposed = true;
            clearTimeout(timer);
            panels.delete(uri);
            for (const listener of listeners) listener.dispose();
            void renderer?.stop();
        });
        panel.webview.html = options.page(panel.webview, media);
    }));
}

module.exports = {registerTimeline};
