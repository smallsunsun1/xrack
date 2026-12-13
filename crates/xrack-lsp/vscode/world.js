const vscode = require('vscode');
const path = require('node:path');
const {randomBytes} = require('node:crypto');
const {playScene} = require('./scene-player');
const links = require('./media/world-links');
const {range, sourceHistory} = require('./visual-editor');
const {definition, inspectionSource, planPlacement, copyIds, migrateColliders} = require('./world-model');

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
        <button id="layout" disabled>Edit layout</button>
        <button id="restart">Restart</button><button id="live">Live Preview</button></header>
    <section id="tools" class="bar" hidden>
        <label>Room <select id="level"></select></label>
        <div class="mode" role="group" aria-label="Transform tool">
            <button id="move" aria-pressed="true">Move</button>
            <button id="rotate" aria-pressed="false">Rotate</button>
            <button id="scale" aria-pressed="false">Scale</button>
        </div>
        <label id="position-step">Snap <select id="snap"><option value="0">Off</option><option>0.1</option>
            <option>0.25</option><option>0.5</option><option>1</option><option>5</option></select></label>
        <label id="angle-step" hidden>Snap <select id="degrees">
            <option value="0">Off</option><option value="5">5°</option><option value="15">15°</option>
            <option value="30">30°</option><option value="45">45°</option><option value="90">90°</option>
        </select></label>
        <button id="undo" disabled>Undo</button><button id="redo" disabled>Redo</button>
        <label><input type="checkbox" id="links">Edit shared prefab</label>
    </section>
    <p id="notice" role="status">Loading world…</p>
    <button hidden id="upgrade">Upgrade box declarations</button>
    <main hidden>
        <div class="bar"><strong id="room"></strong><span id="visit"></span><span id="counts"></span>
            <label><input type="checkbox" id="collisions">Colliders</label></div>
        <div id="selection" class="bar" hidden>
            <strong id="selection-count"></strong>
            <label id="pivot-label">Pivot <select id="pivot">
                <option value="each">Individual</option><option value="active">Active</option>
            </select></label>
            <span id="selection-help">Shift-click or drag a box to select multiple placements</span>
            <button id="single">Keep active</button>
        </div>
        <div id="canvas">
            <img id="render" alt="Running world. Click its controls to play." draggable="false">
            <svg id="handles" tabindex="0" aria-label="Placement transform handles" hidden></svg>
            <svg id="boxes" tabindex="0" aria-label="2D and 3D collider bounds" hidden></svg>
        </div>
        <section id="physics" hidden>
            <div class="bar">
                <div class="mode" role="group" aria-label="Physics tool">
                    <button id="show-shapes" aria-pressed="true">Shapes</button>
                    <button id="show-dynamics" aria-pressed="false">Dynamics</button>
                    <button id="show-joints" aria-pressed="false">Joints</button>
                </div>
                <strong id="box-id"></strong><span id="box-status"></span>
                <span id="box-count"></span></div>
            <div id="dynamics" hidden>
                <div class="bar" id="body-readout">
                    <strong id="body-state"></strong><span id="body-speed"></span><span id="body-spin"></span>
                </div>
                <div id="body-test" class="bar" hidden>
                    <button id="body-run">Run</button><button id="body-step">Step</button>
                    <button id="body-reset">Reset</button><output id="body-clock"></output>
                    <form id="body-push">
                        <label>X <input type="number" step="any" id="push-x" value="0" required></label>
                        <label>Y <input type="number" step="any" id="push-y" value="4.8" required></label>
                        <label>Z <input type="number" step="any" id="push-z" value="0" required></label>
                        <button id="push-apply">Impulse</button>
                    </form>
                </div>
                <div id="contact-settings" class="bar" hidden>
                    <label><input id="contact-break" type="checkbox">Pause on impact</label>
                    <label>Threshold <input id="contact-threshold" type="number" min="0.0001" step="any"
                        value="0.5" required> N·s</label>
                    <output id="contact-break-state" role="status"></output>
                </div>
                <div id="contact-inspector">
                    <div class="bar"><strong>Solid contacts</strong><span id="contact-summary"></span>
                        <div id="contact-peers"></div></div>
                    <div id="contact-points"></div>
                </div>
                <section id="joint-panel" hidden>
                    <div class="bar">
                        <select id="joint-list" aria-label="Selected joint"></select>
                        <button id="joint-new">New joint</button>
                        <button id="joint-first-owner">First body</button>
                        <button id="joint-second-owner">Second body</button>
                    </div>
                    <div id="joint-readout" class="bar"><strong id="joint-position"></strong>
                        <span id="joint-limit"></span><span id="joint-load"></span></div>
                    <form id="joint-test" class="bar" hidden>
                        <label>Test target <input id="joint-trial" type="number" step="any" required></label>
                        <input id="joint-range" type="range" step="any" aria-label="Test motor target">
                        <button id="joint-drive">Drive</button>
                    </form>
                    <p id="joint-help"></p>
                    <form id="joint-form" hidden>
                        <div class="bar">
                            <input id="joint-id" placeholder="Joint ID" aria-label="Joint ID" required maxlength="96">
                            <select id="joint-kind" aria-label="Joint type">
                                <option>Prismatic</option><option>Revolute</option><option>Fixed</option>
                                <option>Spherical</option><option>Distance</option>
                            </select>
                            <label>First <select id="joint-first" required></select></label>
                            <label>Second <select id="joint-second" required></select></label>
                        </div>
                        <div id="joint-frames"></div>
                        <div class="bar" id="joint-bounds">
                            <label>Min <input type="number" id="joint-min" required step="any"></label>
                            <label>Max <input type="number" id="joint-max" required step="any"></label>
                            <label><input id="joint-motor" type="checkbox">Position motor</label>
                        </div>
                        <div id="joint-settings"></div>
                        <div class="bar">
                            <button id="joint-apply">Apply</button>
                            <button type="button" id="joint-cancel">Cancel</button>
                            <button type="button" id="joint-remove">Remove joint</button>
                        </div>
                    </form>
                </section>

                <div id="body-tip"></div>
                <div class="bar"><button id="body-add" hidden>Add rigid body</button></div>
                <form id="body-form" hidden>
                    <div class="bar">
                        <select id="body-mode" aria-label="Body mode">
                            <option>Planar</option><option>Spatial</option><option>Fixed</option>
                        </select>
                        <label><input type="checkbox" id="body-lock">Lock rotation</label>
                        <button type="submit" id="body-apply">Apply</button>
                        <button type="button" id="body-remove">Remove rigid body</button>
                    </div>
                    <div id="body-fields"></div>
                </form>
            </div>

            <div class="bar" id="shape-tools">
                <select id="shape-piece" aria-label="Selected shape"></select>
                <select id="shape-add-kind" aria-label="New shape kind">
                    <option>Box</option><option>Sphere</option><option>Capsule</option>
                </select>
                <button type="button" id="box-add">Add shape</button>
            </div>
            <div class="bar"><span id="box-help"></span><div id="box-contacts"></div></div>
            <form id="box-form" hidden>
                <div id="box-fields"></div>
                <div class="bar">
                <label>Shape <select id="shape-kind">
                    <option>Box</option><option>Sphere</option><option>Capsule</option>
                </select></label>
                <select id="box-role" aria-label="Collider role">
                    <option value="sensor">Sensor</option><option value="body">Body</option>
                </select><button type="submit" id="box-apply">Apply</button>
                <button type="button" id="box-remove">Remove box</button></div>
            </form>
        </section>
        <section id="placement" hidden>
            <div class="bar"><strong id="placement-id"></strong><span id="hint"></span></div>
            <div id="coordinates"></div>
            <div class="bar">
                <select id="asset" aria-label="Prefab for new placement"></select>
                <input id="new-id" placeholder="New instance ID" aria-label="New placement ID" maxlength="96">
                <button id="copy">Place copy</button><button id="remove">Remove</button>
            </div>
        </section>
        <section id="hierarchy" hidden>
            <div class="bar"><strong id="link-asset"></strong><span id="link-scope"></span></div>
            <div id="link-help"></div>
            <div class="bar">
                <label>New parent <select id="link-target"></select></label>
                <select id="link-space" aria-label="Pose after reparenting">
                    <option value="world">Keep world pose</option><option value="local">Keep local offset</option>
                </select>
                <button id="reparent">Reparent</button>
            </div>
        </section>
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
    <script nonce="${nonce}" src="${asset('scene-translation.js')}"></script>
    <script nonce="${nonce}" src="${asset('world-transform.js')}"></script>
    <script nonce="${nonce}" src="${asset('world-group.js')}"></script>
    <script nonce="${nonce}" src="${asset('world-layout.js')}"></script>
    <script nonce="${nonce}" src="${asset('world-links.js')}"></script>
    <script nonce="${nonce}" src="${asset('world-joints.js')}"></script>
    <script nonce="${nonce}" src="${asset('world-dynamics.js')}"></script>
    <script nonce="${nonce}" src="${asset('world-colliders.js')}"></script>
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
        let scene, model, timer, upgrade, simulation = false;
        let token = 0, selected = 0, disposed = false;
        let editing = false, shared = false, overlay = false, room, versionSeen, focus, snapshot, writing = false;
        const post = data => {
            if (!disposed) void panel.webview.postMessage({token, ...data});
        };
        const source = () => vscode.window.visibleTextEditors.find(e => e.document === doc) ??
            vscode.window.showTextDocument(doc, {viewColumn: editor.viewColumn, preserveFocus: true});
        const history = sourceHistory(doc, source, post);
        async function reparent(message, active) {
            if (!snapshot || !scene || !shared || typeof message.keep !== 'boolean')
                throw Error('Choose Edit shared prefab to change the hierarchy.');
            const {index, parent, keep} = message;
            const {asset, part, child, owner} = links.request(model, snapshot.rows, index, parent, keep);
            const uri = vscode.Uri.parse(model.library);
            if (uri.scheme !== 'file' || !uri.fsPath.endsWith('.xr')) throw Error('Open a local prefab library.');
            const file = await vscode.workspace.openTextDocument(uri);
            const version = file.version;
            const fresh = () => active() && shared && !file.isClosed && file.version === version &&
                file.getText(range(asset.source.range)) === asset.source.expected;
            if (!fresh()) throw Error('The prefab changed. Select the part again.');
            const pose = await scene.offset(index, child.ticket, parent, owner.ticket);
            if (!fresh()) throw Error('The prefab changed. Select the part again.');
            const reveal = () => vscode.window.visibleTextEditors.find(e => e.document === file) ??
                vscode.window.showTextDocument(file, {
                    viewColumn: editor.viewColumn, preview: false, preserveFocus: true,
                    selection: range(part.parent.range)
                });
            focus = {id:child.id, part:child.part};
            await history.apply('reparent', fresh, () => links.plan(model, snapshot.rows, index, parent, keep, pose),
                {doc: file, source: reveal});
        }
        function stop() {
            clearTimeout(timer);
            token++;
            scene?.stop();
            scene = undefined;
        }
        function refresh(attempt = 0) {
            // Disable the current view before invalidating its source token.
            // Library edits may arrive independently of webview commands.
            if (attempt === 0 && model) post({type: 'updating'});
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
                    versionSeen = version;
                    simulation = false;
                    snapshot = undefined;
                    if (!model.rooms.length) editing = false;
                    if (!editing) shared = false;
                    else if (!model.table) shared = true;
                    if (!model.rooms.some(r => r.name === room)) room = model.rooms[0]?.name;
                    // The preview compiles the entire document. Offer each
                    // flat list in source order, even outside the active room.
                    upgrade = result.worlds.find(w => w.colliders?.legacy);
                    if (upgrade) {
                        post({type:'upgrade', world:upgrade.label});
                        return;
                    }
                    const point = model.insert.start;
                    const text = inspectionSource(
                        doc.getText(), model, doc.offsetAt(new vscode.Position(point.line, point.character)),
                        editing ? room : undefined);
                    // Full source guards stay on the extension side.
                    const prefabs = model.prefabs.map(({source, ...asset}) => ({...asset, source: Boolean(source)}));
                    post({type: 'model', world: {...model, prefabs}, names: result.worlds.map(w => w.label), selected,
                          editing, shared, room, focus});
                    focus = undefined;
                    history.report();
                    scene = playScene(context, doc, model, message => {
                        if (!active()) return;
                        if (message.snapshot) snapshot = message.snapshot;
                        if (!editing && message.snapshot?.room) room = message.snapshot.room;
                        post(message);
                    }, {type: 'world_snapshot', text, views: editing ? model.views : undefined,
                        overlay: overlay ? model.views : undefined});
                } catch (error) {
                    if (active()) post({type: 'error', message: error.message});
                }
            }, 90);
        }
        const dependsOn = d => model?.library === d.uri.toString() || model?.scene === d.uri.toString() ||
            scene?.dependsOn(d.fileName);
        const listeners = [
            vscode.workspace.onDidChangeTextDocument(e => {
                if (!e.contentChanges.length || (e.document !== doc && !dependsOn(e.document))) return;
                refresh();
                if (!writing) history.clear();
            }),
            vscode.workspace.onDidCloseTextDocument(d => {
                if (d === doc)
                    panel.dispose();
                else if (dependsOn(d)) {
                    refresh();
                    history.clear();
                }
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
                    if (message.type === 'upgrade' && upgrade && !writing) {
                        writing = true;
                        try {
                            await history.apply('upgrade', () => !disposed && token === message.token &&
                                versionSeen === doc.version, textAt => migrateColliders(upgrade.colliders,textAt));
                        } finally {
                            writing = false;
                        }
                    } else if (message.type === 'select' && Number.isInteger(message.index) && message.index >= 0) {
                        selected = message.index;
                        editing = false;
                        room = undefined;
                        history.clear();
                        refresh();
                    } else if (message.type === 'mode') {
                        editing = message.editing === true;
                        refresh();
                    } else if (message.type === 'collisions') {
                        overlay = message.enabled === true;
                        if (!editing) scene?.overlay(overlay ? model.views : undefined);
                    } else if (message.type === 'shared' && editing) {
                        shared = !model.table || message.enabled === true;
                    } else if (message.type === 'simulate' && editing && !shared && scene && !writing &&
                               versionSeen === doc.version) {
                        simulation = true;
                        const current = scene;
                        try {
                            const sample = await current.physics(message);
                            if (current === scene) post({type:'stepped',steps:sample?.steps ?? 0,paused:sample?.paused});
                        } catch (error) {
                            if (current === scene) post({type:'stepped',error:error.message});
                        }
                    } else if (message.type === 'room' && editing &&
                               model.rooms.some(r => r.name === message.name)) {
                        room = message.name;
                        refresh();
                    } else if (editing && !writing && !simulation &&
                               ['move', 'duplicate', 'remove', 'undo', 'redo', 'reparent', 'collider', 'body', 'joint'].includes(message.type)) {
                        writing = true;
                        try {
                            const active = () => !disposed && editing && token === message.token &&
                                versionSeen === doc.version;
                            if (message.type === 'reparent') {
                                await reparent(message, active);
                                return;
                            }
                            if (message.type === 'duplicate') focus = copyIds(message);
                            await history.apply(message.type, active,
                                (...args) => planPlacement(model, message, ...args, snapshot));
                        } catch (error) {
                            focus = undefined;
                            throw error;
                        } finally {
                            writing = false;
                        }
                    } else if (message.type === 'sample' && editing && !simulation && versionSeen === doc.version) {
                        scene?.sample(message);
                    } else if (message.type === 'click' && !editing) {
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
