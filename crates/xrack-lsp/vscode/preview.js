const { execFile } = require('node:child_process');
const { randomBytes } = require('node:crypto');
const fs = require('node:fs');
const files = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const vscode = require('vscode');
const { PreviewQueue } = require('./preview-queue');
const { PreviewProcess } = require('./preview-process');
const { stageLink } = require('./stage-link');
const { readGameFile, validateStageText, writeGameFile } = require('./game-file');

const gameFileFormats = {
    replay: { label: 'Replay', saveTitle: 'Save Replay', description: 'replay', suffix: '.replay.json',
        extension: 'json', capabilities: 'replayFiles', input: 'tokens' },
    game_save: { label: 'Game Save', saveTitle: 'Save Game', description: 'game save', suffix: '.save.json',
        extension: 'json', capabilities: 'gameSaveFiles', input: 'tokens' },
    stage: { label: 'Stage', saveTitle: 'Save Stage', description: 'stage', suffix: '.xrstage',
        extension: 'xrstage', capabilities: 'stageFiles', input: 'contents' },
};

function run(command, args, cwd, input, env) {
    return new Promise((resolve, reject) => {
        const child = execFile(command, args, {
            cwd, env, windowsHide: true, maxBuffer: 64 * 1024 * 1024, timeout: 10 * 60 * 1000,
        }, (error, stdout, stderr) => {
            if (error) reject(new Error(stderr.trim() || error.message));
            else resolve(stdout);
        });
        child.stdin.on('error', () => {});
        child.stdin.end(input);
    });
}

async function presentNativeDialog(panel, cwd, isCurrent = () => true) {
    if (panel.kind === 'file') {
        if (panel.filter_error) return { outcome: 'failed', message: panel.filter_error };
        const title = panel.title || undefined;
        const directory = panel.directory && path.resolve(cwd, panel.directory);
        const location = panel.file_name ? path.join(directory || cwd, panel.file_name) : directory;
        const defaultUri = location ? vscode.Uri.file(location) : undefined;
        const filters = Object.create(null);
        const allFiles = panel.filters.some(([, extensions]) => extensions.includes('*'));
        if (!(process.platform === 'darwin' && allFiles)) {
            for (const [name, extensions] of panel.filters) {
                filters[name] = [...new Set([...(filters[name] || []), ...extensions])];
            }
        }
        const fileFilters = Object.keys(filters).length ? filters : undefined;
        if (panel.save) {
            if (panel.export_source) {
                const staging = await files.mkdtemp(path.join(os.tmpdir(), 'xrack-export-'));
                try {
                    const source = panel.export_source;
                    if (!(await files.stat(source)).isFile()) throw new Error('The export source must be a file.');
                    const snapshot = path.join(staging, 'copy');
                    await files.copyFile(source, snapshot);
                    if (!isCurrent()) return { outcome: 'canceled' };
                    const file = await vscode.window.showSaveDialog({ title, defaultUri, filters: fileFilters });
                    if (!file || !isCurrent()) return { outcome: 'canceled' };
                    const destination = file.fsPath;
                    const pending = await files.mkdtemp(path.join(path.dirname(destination), '.xrack-export-'));
                    try {
                        const output = path.join(pending, 'copy');
                        await files.copyFile(snapshot, output);
                        if (!isCurrent()) return { outcome: 'canceled' };
                        await files.rename(output, destination);
                    } finally {
                        await files.rm(pending, { recursive: true, force: true });
                    }
                    return { outcome: 'exported' };
                } finally {
                    await files.rm(staging, { recursive: true, force: true });
                }
            }
            const file = await vscode.window.showSaveDialog({ title, defaultUri, filters: fileFilters });
            return file ? { outcome: 'files', paths: [file.fsPath] } : { outcome: 'canceled' };
        }
        const selected = await vscode.window.showOpenDialog({
            title, defaultUri, filters: fileFilters, canSelectFiles: !panel.directories,
            canSelectFolders: panel.directories, canSelectMany: panel.multiple,
        });
        return selected?.length ? { outcome: 'files', paths: selected.map(file => file.fsPath) } : { outcome: 'canceled' };
    }
    const labels = { ok: vscode.l10n.t('OK'), yes: vscode.l10n.t('Yes'),
        no: vscode.l10n.t('No'), cancel: vscode.l10n.t('Cancel') };
    const choices = panel.buttons.map(id => ({ id, title: labels[id], isCloseAffordance: id === 'cancel' }));
    const show = {
        info: 'showInformationMessage', warning: 'showWarningMessage', error: 'showErrorMessage',
    }[panel.level];
    const detail = (panel.title ? [panel.text, panel.informative_text] : [panel.informative_text])
        .filter(Boolean).join('\n\n');
    const choice = await vscode.window[show](panel.title || panel.text, { modal: true, detail }, ...choices);
    return { outcome: 'button', button: choice?.id ?? 'cancel' };
}

function findCheckout(directory) {
    while (directory) {
        if (fs.existsSync(path.join(directory, 'crates/xrack-runtime/Cargo.toml'))
            && fs.existsSync(path.join(directory, 'crates/xrack-renderer-wgpu/Cargo.toml'))) {
            return directory;
        }
        const parent = path.dirname(directory);
        if (parent === directory) break;
        directory = parent;
    }
}

function compilerFor(context, document, checkout) {
    const root = vscode.workspace.getWorkspaceFolder(document.uri)?.uri.fsPath
        ?? path.dirname(document.uri.fsPath);
    const configured = vscode.workspace.getConfiguration('xrack', document.uri)
        .get('preview.compilerPath', '').trim();
    if (configured) return path.resolve(root, configured);
    const executable = process.platform === 'win32' ? 'xrackc.exe' : 'xrackc';
    const bundled = context.asAbsolutePath(path.join('server', executable));
    const built = checkout && path.join(checkout, 'bazel-bin/crates/xrack-compiler', executable);
    if (built && fs.existsSync(built)) return built;
    return fs.existsSync(bundled) ? bundled : executable;
}

function compilerSetup(context, document) {
    const checkout = findCheckout(path.dirname(document.uri.fsPath))
        ?? findCheckout(context.asAbsolutePath('preview-sdk'));
    const compiler = compilerFor(context, document, checkout);
    const sdk = checkout ?? (path.isAbsolute(compiler) && findCheckout(path.dirname(compiler)));
    const cwd = sdk || path.dirname(document.uri.fsPath);
    const importRoots = [
        sdk && path.join(sdk, 'crates'),
        context.asAbsolutePath('share'),
    ].filter(root => root && fs.existsSync(path.join(root, 'xrack/ui')));
    const importPath = [process.env.XRACK_IMPORT_PATH, ...importRoots]
        .filter(Boolean).join(path.delimiter);
    const env = importPath ? { ...process.env, XRACK_IMPORT_PATH: importPath } : undefined;
    return { checkout, compiler, sdk, cwd, env };
}

function interpreterFor(context, checkout) {
    const executable = process.platform === 'win32' ? 'xrack-preview.exe' : 'xrack-preview';
    const built = checkout && path.join(checkout, 'bazel-bin/crates/xrack-preview', executable);
    if (built && fs.existsSync(built)) return built;
    const bundled = context.asAbsolutePath(path.join('server', executable));
    return fs.existsSync(bundled) ? bundled : undefined;
}

async function inspectGltfResources(filename) {
    const extension = path.extname(filename).toLowerCase();
    if (extension !== '.gltf' && extension !== '.glb') return [];
    // Inspect only the manifest. The renderer still loads the actual resources.
    const maxManifestBytes = 4 * 1024 * 1024;
    try {
        const handle = await files.open(filename, 'r');
        try {
            let offset = 0;
            let length = (await handle.stat()).size;
            if (extension === '.glb') {
                const header = Buffer.alloc(20);
                const { bytesRead } = await handle.read(header, 0, header.length, 0);
                if (bytesRead !== header.length || header.toString('ascii', 0, 4) !== 'glTF'
                    || header.toString('ascii', 16, 20) !== 'JSON') return [];
                offset = header.length;
                length = header.readUInt32LE(12);
            }
            if (length === 0 || length > maxManifestBytes) return [];
            const manifest = Buffer.alloc(length);
            const { bytesRead } = await handle.read(manifest, 0, length, offset);
            if (bytesRead !== length) return [];
            const asset = JSON.parse(manifest.toString('utf8'));
            const images = Array.isArray(asset.images) ? asset.images : [];
            const buffers = Array.isArray(asset.buffers) ? asset.buffers : [];
            const linked = [...new Set([...buffers, ...images]
                .map(entry => entry?.uri)
                .filter(uri => typeof uri === 'string' && uri && !uri.startsWith('data:')))];
            const embedded = images.filter(image => image?.bufferView !== undefined ||
                (typeof image?.uri === 'string' && image.uri.startsWith('data:'))).length;
            return [
                ...(linked.length ? [['Linked resources', linked.slice(0, 16).join(', ')
                    + (linked.length > 16 ? '…' : '')]] : []),
                ...(embedded ? [['Embedded images', String(embedded)]] : []),
            ];
        } finally {
            await handle.close();
        }
    } catch {
        return [];
    }
}

function canonical(file) {
    try {
        return fs.realpathSync(file);
    } catch {
        return path.normalize(file);
    }
}

async function prepareProject(context) {
    const directory = await files.mkdtemp(path.join(os.tmpdir(), 'xrack-preview-'));
    try {
        await files.mkdir(path.join(directory, 'src'));
        await files.copyFile(context.asAbsolutePath('preview-host.rs'), path.join(directory, 'src/main.rs'));
        return directory;
    } catch (error) {
        await files.rm(directory, { recursive: true, force: true });
        throw error;
    }
}

function manifest(name, version, checkout) {
    if (!/^\d+\.\d+\.\d+(?:[-+][\w.+-]+)?$/.test(version)) {
        throw new Error('xrackc returned an invalid preview version');
    }
    const dependency = name => checkout
        ? `{ path = ${JSON.stringify(path.join(checkout, 'crates', name))} }`
        : `"=${version}"`;
    return `[package]
name = "${name}"
version = "0.0.0"
edition = "2024"
publish = false

[workspace]

[profile.dev.package.${name}]
debug = 0

[dependencies]
xrack-runtime = ${dependency('xrack-runtime')}
xrack-layout = ${dependency('xrack-layout')}
xrack-renderer-wgpu = ${dependency('xrack-renderer-wgpu')}
pollster = "1.0"
serde_json = "1.0"
tracing = { version = "0.1.44", default-features = false, features = ["std"] }
tracing-subscriber = { version = "0.3.23", default-features = false, features = ["fmt"] }
wgpu = { version = "=30.0.0", default-features = false, features = ["std", "wgsl", "metal", "vulkan", "dx12"] }
`;
}

async function writeChanged(file, content) {
    const old = await files.readFile(file, 'utf8').catch(error => {
        if (error.code !== 'ENOENT') throw error;
    });
    if (old !== content) await files.writeFile(file, content);
}

async function buildPreview(name, directory, target, cwd) {
    const args = ['build', '--quiet', '--message-format=json-render-diagnostics',
        '--manifest-path', path.join(directory, 'Cargo.toml'), '--target-dir', target];
    let output;
    try {
        // A populated local cache should not have to wait for the registry.
        output = await run('cargo', [...args, '--offline'], cwd);
    } catch (error) {
        if (!/offline mode|--offline was specified/.test(error.message)) throw error;
        output = await run('cargo', args, cwd);
    }
    const artifact = output.split('\n').filter(line => line.startsWith('{'))
        .map(line => JSON.parse(line))
        .find(message => message.reason === 'compiler-artifact' && message.target.name === name
            && message.executable);
    if (!artifact) throw new Error('Cargo did not produce a preview executable.');
    const program = path.join(directory, `live-${randomBytes(6).toString('hex')}${process.platform === 'win32' ? '.exe' : ''}`);
    await files.copyFile(artifact.executable, program, fs.constants.COPYFILE_FICLONE);
    return program;
}

function page(webview, media, filename) {
    const nonce = randomBytes(16).toString('hex');
    const resource = name => webview.asWebviewUri(vscode.Uri.joinPath(media, name));
    const title = filename.replace(/[&<>"']/g, char => ({
        '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
    })[char]);
    return `<!doctype html>
<html lang="en">
<head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src ${webview.cspSource} data:; style-src ${webview.cspSource}; script-src 'nonce-${nonce}';">
<link rel="stylesheet" href="${resource('preview.css')}">
<title>XRack Preview</title></head>
<body>
<header class="toolbar">
    <div class="brand">
        <img src="${resource('xrack.png')}" alt="" width="34" height="34">
        <div class="brand-copy">
            <h1>XRack Preview</h1>
            <div class="filename" title="${title}">${title}</div>
        </div>
    </div>
    <div class="controls">
        <label class="component" for="component">Component <select id="component" disabled></select></label>
        <label class="component" id="window-picker" for="window" hidden>Window <select id="window"></select></label>
        <div class="view-controls" id="view-controls" role="group" aria-label="Preview view" hidden>
            <button type="button" id="pan-mode" aria-pressed="false" title="Pan by dragging (or Alt + drag)">Pan</button>
            <button type="button" id="zoom-out" aria-label="Zoom out" title="Zoom out (Alt + wheel)">−</button>
            <button type="button" id="zoom-actual" aria-label="Reset to actual size" title="Reset to actual size">100%</button>
            <button type="button" id="zoom-in" aria-label="Zoom in" title="Zoom in (Alt + wheel)">+</button>
            <button type="button" id="zoom-fit" title="Fit preview to panel">Fit</button>
        </div>
        <div class="view-controls" id="game-file-controls" role="group" aria-label="Game files" hidden>
            <button type="button" id="open-replay">Open Replay…</button>
            <button type="button" id="save-replay">Save Replay…</button>
            <button type="button" id="open-game-save">Open Game Save…</button>
            <button type="button" id="write-game-save">Save Game…</button>
            <button type="button" id="keep-game" aria-pressed="false" hidden
                title="On each edit, transfer the game's export-save data into the new component">Keep game</button>
            <button type="button" id="open-stage">Open Stage…</button>
            <button type="button" id="save-stage">Save Stage…</button>
        </div>
        <div class="view-controls" id="simulation-controls" role="group" aria-label="Simulation clocks" hidden>
            <button type="button" id="pause-simulation" title="Pause GameClock, FrameAnimation and Timer">Pause clocks</button>
            <button type="button" id="step-simulation" title="Advance to the next game tick" hidden disabled>Step</button>
            <button type="button" id="watch-simulation" hidden>Next change</button>
        </div>
        <button type="button" id="inspect" hidden>Inspect</button>
        <button type="button" id="scene-edit-toggle" aria-pressed="false" hidden>3D Edit</button>
        <button type="button" id="viewport-stats-toggle" aria-pressed="false" hidden>3D Stats</button>
        <span class="status" id="status" data-phase="busy" role="status">Starting preview…</span>
    </div>
</header>
<div class="preview-details">
<details id="diagnostics" class="diagnostics" hidden open>
    <summary>Preview diagnostics</summary>
    <pre id="error"></pre>
</details>
<details id="simulation-state" class="diagnostics scene-tree" hidden open>
    <summary id="simulation-summary">Paused</summary>
    <div id="game-timeline" hidden>
        <div class="history-controls" role="group" aria-label="Paused game history">
            <button type="button" id="record-simulation" aria-pressed="false">Record history</button>
            <button type="button" id="history-back" title="Restore the previous saved state" hidden>Back</button>
            <input type="range" id="history-range" aria-label="Saved game state" min="0" max="0" step="1" hidden>
            <output id="history-counter" for="history-range" hidden></output>
            <button type="button" id="history-forward" title="Restore the next saved state" hidden>Forward</button>
        </div>
        <div id="history-notice" role="status" hidden></div>
    </div>
    <div id="watch-result" role="status" hidden></div>
    <div id="simulation-values" role="group" aria-label="Select a cached public property to watch for changes"></div>
</details>
<details id="scene-tree" class="diagnostics scene-tree" hidden open>
    <summary>Scene tree</summary>
    <div id="scene-elements" role="group" aria-label="Preview elements"></div>
    <pre id="scene-properties"></pre>
</details>
<details id="viewport-stats" class="diagnostics scene-tree" hidden open>
    <summary>3D viewport statistics</summary>
    <pre id="viewport-stats-data"></pre>
</details>
<section id="scene-edit" class="diagnostics" hidden aria-label="3D object editor">
    <details id="scene-browser" open>
        <summary>3D scene tree</summary>
        <div id="scene-browser-views"></div>
        <p id="scene-browser-note" hidden></p>
    </details>
    <p id="scene-edit-status" role="status">Select a node in the tree or preview.</p>
    <div id="scene-camera-controls">
        <button type="button" id="frame-scene-selection" disabled>Frame selected</button>
        <button type="button" id="use-scene-camera" disabled>View through camera</button>
        <button type="button" id="navigate-scene-camera" aria-pressed="false" disabled
            title="Drag to orbit, Shift + drag to pan, wheel to zoom">Navigate</button>
        <button type="button" id="reset-scene-camera" disabled>Reset camera</button>
    </div>
    <div id="scene-measure-controls">
        <button type="button" id="scene-measure-toggle" aria-pressed="false">Measure</button>
        <label><input type="checkbox" id="scene-measure-follow" disabled> Follow surfaces</label>
        <button type="button" id="scene-measure-undo" disabled>Undo point</button>
        <button type="button" id="scene-measure-clear" disabled>Clear points</button>
    </div>
    <p id="scene-measure-status" role="status" hidden></p>
    <form id="scene-instance" hidden>
        <span id="scene-instance-count"></span>
        <label>Mesh node index
            <input id="scene-instance-mesh" type="number" min="-1" step="1" required
                title="-1 for a model without an imported mesh node">
        </label>
        <label>Instance index <input id="scene-instance-index" type="number" min="0" step="1" required></label>
        <button type="submit">Inspect instance</button>
    </form>
    <dl id="scene-node-properties" hidden></dl>
    <div id="scene-asset" hidden>
        <span id="scene-asset-path"></span>
        <button type="button" id="scene-asset-reveal" hidden>Reveal asset</button>
        <button type="button" id="scene-asset-replace">Replace mesh…</button>
    </div>
    <form id="scene-transform">
        <label id="scene-mode-label" hidden>Transform
            <select id="scene-transform-mode">
                <option value="move">Move</option>
                <option value="rotate">Rotate</option>
                <option value="scale">Scale</option>
            </select>
        </label>
        <div id="scene-transform-fields"></div>
        <button type="submit" id="scene-apply" hidden>Apply to source</button>
        <button type="button" id="scene-source" hidden>Go to source</button>
    </form>
</section>
</div>
<main class="canvas" id="canvas" aria-label="Component preview">
    <div class="waiting" id="waiting">
        <strong>Waiting for the first frame</strong>
        <p>The rendered component appears here once loading completes.</p>
    </div>
    <div id="inspect-highlight" hidden></div>
    <svg id="scene-outline" aria-hidden="true" preserveAspectRatio="none" hidden><polygon></polygon></svg>
    <svg id="scene-measure-overlay" aria-hidden="true" preserveAspectRatio="none" hidden>
        <defs><clipPath id="scene-measure-clip"><polygon id="scene-measure-mask"></polygon></clipPath></defs>
        <g clip-path="url(#scene-measure-clip)">
            <path id="scene-measure-lines"></path><path id="scene-measure-angle"></path>
            <path id="scene-measure-markers"></path>
        </g>
    </svg>
    <div id="scene-pick-point" hidden></div>
    <div id="scene-translation" role="group" aria-label="Transform selected 3D object" hidden></div>
    <img id="snapshot" alt="XRack component preview" draggable="false" hidden>
    <button type="button" id="restore-window" class="restore-window" hidden>Restore preview window</button>
    <textarea id="editor" class="preview-editor" aria-label="XRack preview keyboard input" tabindex="-1"></textarea>
</main>
<footer class="statusbar">
    <span>Refreshes as you edit</span>
    <span id="dimensions">No frame yet</span>
</footer>
<script nonce="${nonce}" src="${resource('viewport-statistics.js')}"></script>
<script nonce="${nonce}" src="${resource('scene-translation.js')}"></script>
<script nonce="${nonce}" src="${resource('preview-gamepad.js')}"></script>
<script nonce="${nonce}" src="${resource('preview-simulation.js')}"></script>
<script nonce="${nonce}" src="${resource('preview-client.js')}"></script>
</body></html>`;
}

function stagePreview(document) {
    const filename = document.uri.fsPath;
    const name = path.basename(filename);
    const text = document.getText();
    const link = stageLink(text);
    if (link) {
        return {
            filename: path.join(path.dirname(filename), '.' + name + '.xr'),
            source: 'import { ' + link.component + ' as LinkedStageGame } from ' + JSON.stringify(link.entry) + ';\n'
                + 'export component StagePlay inherits LinkedStageGame { '
                + 'stage-text: @text-file(' + JSON.stringify('./' + name) + '); }\n',
            startup: 'load-stage',
            rejectedDraft: 'The linked game kept its current run. Check the stage and its game rules.',
            draft: text,
        };
    }
    const turns = text.split(/\r?\n/).some(line => line.trim() === '// xrack: turn-grid');
    const component = turns ? 'GridTurnGame' : 'TileStagePlayer';
    const module = turns ? 'grid_turn_game.xr' : 'stage_player.xr';
    const property = turns ? 'initial-stage' : 'stage-text';
    return {
        filename: path.join(path.dirname(filename), '.' + name + '.xr'),
        source: 'import { ' + component + ' } from "xrack/ui/' + module + '";\n'
            + 'export component StagePlay inherits ' + component + ' { '
            + property + ': @text-file(' + JSON.stringify('./' + name) + ');'
            + (turns ? ' initial-stage-id: "stage-preview";' : '') + ' }\n',
        startup: turns ? 'initialize' : 'load-stage',
        rejectedDraft: turns
            ? 'The current run was kept. Check the stage diagnostics and keep both units on walkable cells.'
            : 'The current run was kept. Check the map and avoid placing a wall on the rover.',
        draft: text,
    };
}

// Selection is local to a panel. A source lookup or file picker can finish
// after reload, so read the host's current frame again after each await.
function createSceneEditor(host) {
    const { panel, document, sceneObjectSource, appendLog } = host;
    function stopTracking() {
        outlineTarget = undefined;
        reloadTarget = undefined;
    }
    function clearSelection() {
        sceneSelection = undefined;
        stopTracking();
    }
    let sceneSelection;
    let outlineTarget;
    let reloadTarget;
    let nextSelection = 0;
    const sceneEditMessage = (message, selection) =>
        panel.webview.postMessage({ sceneEdit: { message, selection } });
    const sourceRange = range => new vscode.Range(
        range.start.line, range.start.character, range.end.line, range.end.character,
    );
    async function pickSceneObject(active, message, hit) {
        clearSelection();
        if (!hit) {
            await sceneEditMessage('No 3D object at this point.');
            return;
        }
        const version = active.sourceVersion;
        const section = hit.section;
        const locationHint = section ? section.source : hit.source;
        const navigation = locationHint && path.isAbsolute(locationHint.file)
            ? locationHint : undefined;
        const foreign = navigation && canonical(navigation.file) !== canonical(document.uri.fsPath);
        const sourcePath = foreign ? canonical(navigation.file) : canonical(document.uri.fsPath);
        const target = foreign
            ? vscode.workspace.textDocuments.find(doc => doc.uri.scheme === 'file' &&
                canonical(doc.uri.fsPath) === sourcePath)
            : document;
        const targetVersion = foreign ? active.sourceVersions?.get(sourcePath) : version;
        if (foreign && target && targetVersion === undefined && host.dependencies.has(sourcePath)) {
            host.queue.refresh(0);
        }
        const canResolveSource = (section || !hit.instance || !navigation) && active.window === null && version === document.version
            && target && targetVersion !== undefined && target.version === targetVersion
            && (!foreign || host.dependencies.has(sourcePath));
        let source;
        if (canResolveSource) {
            try {
                source = await sceneObjectSource?.({
                    textDocument: { uri: target.uri.toString() },
                    version: targetVersion, component: active.component, viewport: hit.viewport, object: hit.tree_id ?? hit.id,
                    ...(navigation && { sourceLocation: { line: navigation.line, column: navigation.column } }),
                    ...(section && { section: { sourceRow: section.source_row ?? null, equation: section.equation } }),
                });
            } catch (error) {
                appendLog('3D source lookup: ' + error.message + '\n');
            }
        }
        if (source && hit.translation?.quaternion_rotation && !source.quaternionRotation) {
            source = { ...source, fields: source.fields?.filter(
                field => !['pitch', 'yaw', 'roll'].includes(field.name),
            ) };
        }
        const resources = !section && !hit.instance && source?.asset?.fromFile
            ? await inspectGltfResources(path.resolve(path.dirname(target.uri.fsPath), source.asset.path))
            : [];
        if (host.disposed || host.session !== active || message.frame !== host.frame) return;
        const token = ++nextSelection;
        if (!section && !hit.instance && active.window === null) {
            reloadTarget = {
                active,
                locator: {
                    viewport_path: hit.viewport_path,
                    row: hit.row,
                    id: hit.tree_id ?? hit.id,
                    node_reference: hit.node_reference,
                },
            };
        }
        if ((hit.node_reference || hit.outline || hit.frameable || hit.camera_available)
            && Number.isSafeInteger(hit.row)) {
            const target = { viewport_path: hit.viewport_path, row: hit.row, node_reference: hit.node_reference };
            const instance = hit.instance && hit.instance_options;
            const request = instance
                ? { type: 'select_scene_instance', ...target, mesh_node: instance.mesh_node, index: instance.index }
                : { type: 'select_scene_node', ...target, id: hit.tree_id ?? hit.id };
            outlineTarget = {
                token, active, frame: host.frame, request,
                frameable: Boolean(hit.frameable), cameraAvailable: Boolean(hit.camera_available),
            };
        }
        if ((source || navigation) && version === document.version) {
            const current = source && !target.isClosed && target.version === targetVersion;
            sceneSelection = { token, version, source: current ? source : undefined, navigation,
                target, targetVersion, section: Boolean(section), readOnly: hit.instance && !section };
        }
        const location = hit.hit_position?.map(value => value.toFixed(2)).join(', ');
        const address = hit.instance && hit.instance_options;
        const title = hit.id + (hit.kind ? ' · ' + hit.kind : '')
            + (address ? ' · Instance ' + address.index : '')
            + (location ? ' · World (' + location + ')' : '');
        const editable = !sceneSelection?.readOnly && sceneSelection?.source;
        const fields = section
            ? Number.isFinite(editable?.offset) ? [{ name: 'offset', value: editable.offset }] : []
            : editable?.fields;
        const detail = !sceneSelection ? ' · Source unavailable'
            : section && !fields.length ? ' · Read-only plane'
                : !section && !hit.instance && !fields?.length ? ' · No editable transform literals' : '';
        const anchor = section ? section.origin : message.type === 'select_scene_node'
            ? hit.translation?.origin : message.type === 'select_scene_instance'
                ? hit.instance_anchor : [message.x, message.y];
        const translation = section
            ? { origin: section.origin, axes: [section.axis], local_limit: Number.MAX_VALUE }
            : hit.translation;
        const selectedTitle = section ? 'Section plane ' + section.index + ' · ' + title : title;
        await sceneEditMessage(selectedTitle + detail, {
            token,
            frame: message.frame,
            frameable: Boolean(hit.frameable),
            cameraAvailable: Boolean(hit.camera_available),
            section: Boolean(section),
            source: Boolean(sceneSelection),
            fields,
            point: anchor && { x: anchor[0], y: anchor[1], frame: message.frame },
            outline: hit.outline && { corners: hit.outline, frame: message.frame },
            translation: editable && fields?.length ? translation : undefined,
            properties: [
                ...(hit.properties ?? []),
                ...(editable ? resources : []),
                ...(editable?.bindings ?? []).map(field => [field, 'Source binding']),
            ],
            viewportPath: hit.viewport_path,
            row: hit.row,
            nodeReference: hit.node_reference,
            instances: section ? undefined : hit.instance_options,
            treeKey: JSON.stringify([hit.viewport_path, hit.tree_id ?? hit.id, hit.row ?? null]),
            asset: editable?.asset && {
                path: source.asset.path, fromFile: source.asset.fromFile,
            },
        });
    }
    async function editSceneObject(message) {
        const selected = sceneSelection;
        if (!selected || message.selection !== selected.token
            || document.version !== selected.version || host.queue.busy
            || (message.frame !== undefined && message.frame !== host.frame)) {
            await sceneEditMessage('The source changed. Pick the object again.');
            return;
        }
        if (message.type === 'reveal_scene_source') {
            const viewColumn = vscode.window.visibleTextEditors.find(editor => editor.document === document)
                ?.viewColumn ?? vscode.ViewColumn.One;
            if (selected.source && !selected.target.isClosed && selected.target.version === selected.targetVersion) {
                await vscode.window.showTextDocument(selected.target, {
                    viewColumn, preserveFocus: true, selection: sourceRange(selected.source.range),
                });
            } else if (selected.navigation) {
                const file = await vscode.workspace.openTextDocument(vscode.Uri.file(selected.navigation.file));
                const line = Math.min(file.lineCount - 1, selected.navigation.line - 1);
                const prefix = Array.from(file.lineAt(line).text).slice(0, selected.navigation.column - 1).join('');
                const position = new vscode.Position(line, prefix.length);
                await vscode.window.showTextDocument(file, {
                    viewColumn, preserveFocus: true, selection: new vscode.Range(position, position),
                });
                if (host.dependencies.has(canonical(file.uri.fsPath))) host.queue.refresh(0);
            }
            return;
        }
        if (!selected.source || selected.readOnly) return;
        const { target } = selected;
        if (target.isClosed || target.version !== selected.targetVersion) {
            await sceneEditMessage('The source changed. Pick the object again.');
            return;
        }
        const asset = selected.source.asset;
        if (message.type === 'reveal_scene_asset') {
            if (asset?.fromFile) await vscode.commands.executeCommand(
                'revealInExplorer', vscode.Uri.file(path.resolve(path.dirname(target.uri.fsPath), asset.path)),
            );
            return;
        }
        const fields = [];
        if (message.type === 'replace_scene_mesh') {
            if (!asset) return;
            const [chosen] = await vscode.window.showOpenDialog({
                defaultUri: vscode.Uri.file(path.resolve(path.dirname(target.uri.fsPath),
                    asset.fromFile ? path.dirname(asset.path) : '.')),
                openLabel: 'Use mesh',
                canSelectMany: false,
                canSelectFiles: true,
                canSelectFolders: false,
                filters: { '3D assets': ['glb', 'gltf', 'obj', 'png'] },
            }) ?? [];
            if (!chosen) return;
            if (host.disposed || !host.editingSceneView || sceneSelection !== selected
                || document.version !== selected.version || target.isClosed
                || target.version !== selected.targetVersion || host.queue.busy) {
                await sceneEditMessage('The source changed. Pick the object again.');
                return;
            }
            const directory = path.dirname(target.uri.fsPath);
            const relative = path.relative(directory, chosen.fsPath);
            if (chosen.scheme !== 'file' || path.isAbsolute(relative)
                || !/\.(glb|gltf|obj|png)$/i.test(relative)) {
                throw Error('Choose a GLB, glTF, OBJ or heightfield PNG on the same filesystem volume.');
            }
            const meshPath = relative.split(path.sep).join('/');
            if (asset.fromFile && path.resolve(directory, asset.path) === path.resolve(chosen.fsPath)) return;
            fields.push({ range: asset.range, literal: asset.literal,
                replacement: asset.prefix + JSON.stringify(meshPath) + asset.suffix });
        } else if (selected.section) {
            const { source } = selected;
            if (!Number.isFinite(source.offset) || source.fields.length !== 3) return;
            const offset = message.values?.offset;
            if (!Number.isFinite(offset) || !Number.isFinite(Math.fround(offset))) {
                throw Error('Enter a finite section offset.');
            }
            const delta = offset - source.offset;
            for (const [index, { range, literal, value }] of source.fields.entries()) {
                const next = value + delta * source.normal[index];
                if (!Number.isFinite(Math.fround(next))) throw Error('Enter a finite section offset.');
                if (next === value) continue;
                const rounded = Number(next.toPrecision(15));
                const replacement = Math.fround(rounded) === Math.fround(next) ? rounded : next;
                fields.push({ range, literal, replacement: String(replacement) });
            }
        } else {
            for (const { name, literal, value, range } of selected.source.fields) {
                if (!Object.hasOwn(message.values ?? {}, name)) continue;
                const next = message.values[name];
                if (!Number.isFinite(next) || !Number.isFinite(Math.fround(next))) {
                    throw Error('Enter a finite transform value.');
                }
                if (next !== value) fields.push({ range, literal, replacement: String(next) });
            }
        }
        if (!fields.length) return;
        const edit = new vscode.WorkspaceEdit();
        for (const { range, literal, replacement } of fields) {
            const span = sourceRange(range);
            if (target.getText(span) !== literal) {
                await sceneEditMessage('The source changed. Pick the object again.');
                return;
            }
            edit.replace(target.uri, span, replacement);
        }
        sceneSelection = undefined;
        const applied = await vscode.workspace.applyEdit(edit);
        await sceneEditMessage(applied
            ? 'Applied to the editor. Refreshing the preview.'
            : 'VS Code could not apply the scene edit.');
    }

    return {
        pick: pickSceneObject,
        edit: editSceneObject,
        report: sceneEditMessage,
        clearSelection,
        stopTracking,
        get hasSelection() { return Boolean(reloadTarget || outlineTarget || sceneSelection); },
        get outlineTarget() { return outlineTarget; },
        get reloadTarget() { return reloadTarget; },
    };
}

function registerPreview(context, sceneObjectSource) {
    let current;
    let output;
    const appendLog = text => {
        if (!output) {
            output = vscode.window.createOutputChannel('XRack Preview');
            context.subscriptions.push(output);
        }
        output.append(text);
    };
    function openPreview(document, debug, refreshExisting = false) {
        const stageFile = !debug && document?.languageId === 'xrack-stage';
        if ((!stageFile && document?.languageId !== 'xrack') || document.uri.scheme !== 'file') {
            void vscode.window.showInformationMessage('Open a saved .xr or .xrstage file to start its preview.');
            return;
        }
        if (!debug && current?.uri === document.uri.toString()) {
            current.panel.reveal(vscode.ViewColumn.Beside, true);
            if (refreshExisting) current.refresh?.();
            return;
        }
        current?.panel.dispose();
        const media = vscode.Uri.joinPath(context.extensionUri, 'media');
        const panel = vscode.window.createWebviewPanel(
            'xrackPreview', `XRack Preview · ${path.basename(document.fileName)}`,
            { viewColumn: vscode.ViewColumn.Beside, preserveFocus: true },
            { enableScripts: true, retainContextWhenHidden: true, localResourceRoots: [media] },
        );
        panel.iconPath = {
            light: vscode.Uri.joinPath(media, 'preview-light.svg'),
            dark: vscode.Uri.joinPath(media, 'preview-dark.svg'),
        };
        current = { panel, uri: document.uri.toString() };
        let project;
        let buildCwd;
        let dependencies;
        let dependencyVersion = 0;
        const target = path.join(context.globalStorageUri.fsPath, 'preview-target');
        const name = `xrack-editor-preview-${randomBytes(6).toString('hex')}`;
        let component = debug?.component;
        let session;
        let starting;
        let interpreter;
        let interactions = Promise.resolve();
        let animationTimer;
        let disposed = false;
        let frame = 0;
        let nextInputView = 0;
        let gameFileBusy = false;
        const supportsKeepGame = active => !debug && !stageFile && active?.dynamic && !active.closed
            && active.gameSaveFiles?.load && active.gameSaveFiles?.save;
        let nextGamepadTarget = 0;
        let ready = false;
        let scale = 1;
        let editingSceneView = false;
        let nextCameraNavigation = 0;
        const editor3d = createSceneEditor({
            panel, document, sceneObjectSource, appendLog,
            get session() { return session; },
            get dependencies() { return dependencies; },
            get queue() { return queue; },
            get frame() { return frame; },
            get disposed() { return disposed; },
            get editingSceneView() { return editingSceneView; },
        });
        const showFrame = (image, metadata = {}) => {
            if (session) {
                const { component, window, windowMinimized, size } = session;
                const previous = session.inputView;
                if (!previous || previous.component !== component || previous.window !== window
                    || previous.minimized !== Boolean(windowMinimized)
                    || previous.width !== size?.[0] || previous.height !== size?.[1]) {
                    session.inputView = {
                        id: ++nextInputView, component, window, minimized: Boolean(windowMinimized),
                        width: size?.[0], height: size?.[1],
                    };
                }
            }
            if (session?.gamepadEnabled && !session.windowMinimized) {
                if (!session.gamepadTarget || session.gamepadWindow !== session.window) {
                    session.gamepadTarget = ++nextGamepadTarget;
                    session.gamepadWindow = session.window;
                }
            } else if (session) {
                session.gamepadTarget = undefined;
            }
            void panel.webview.postMessage({
                ...metadata, image, size: session?.size, dynamic: session?.dynamic, frame: ++frame,
                inputView: session?.inputView?.id,
                simulation: debug ? undefined : stageFile && session?.simulation?.timeline
                    ? { ...session.simulation, timeline: undefined } : session?.simulation,
                gamepadTarget: session?.gamepadTarget ?? null,
                viewportStatistics: session?.viewportStatistics,
                sceneEditing: session?.sceneEditing && !debug,
                replayFiles: session?.window === null && !session.windowMinimized ? session.replayFiles ?? null : null,
                gameSaveFiles: session?.window === null && !session.windowMinimized ? session.gameSaveFiles ?? null : null,
                keepGame: supportsKeepGame(session) && session.window === null && !session.windowMinimized
                    ? Boolean(session.keepGame) : null,
                stageFiles: session?.window === null && !session.windowMinimized ? session.stageFiles ?? null : null,
                cameraOverridden: session?.cameraOverridden,
                cameraNavigation: session?.cameraNavigation,
                sceneMeasurement: session?.sceneMeasurement,
            });
        };
        async function refreshSceneOutline(active, window) {
            const target = editor3d.outlineTarget;
            if (!editingSceneView || !target || target.active !== active || target.frame !== frame
                || window !== active.window || active.windowMinimized) return;
            try {
                const reply = await active.renderer.request(target.request);
                if (disposed || session !== active || editor3d.outlineTarget !== target || !editingSceneView) return;
                const selection = reply.scene_object;
                target.frame = frame + 1;
                target.frameable = Boolean(selection?.frameable);
                target.cameraAvailable = Boolean(selection?.camera_available);
                if (selection) target.request = { ...target.request, row: selection.row };
                if (selection && editor3d.reloadTarget?.active === active) editor3d.reloadTarget.locator.row = selection.row;
                return {
                    token: target.token, corners: selection?.outline, row: selection?.row,
                    treeKey: selection && JSON.stringify([
                        selection.viewport_path, selection.tree_id ?? selection.id, selection.row ?? null,
                    ]),
                    frameable: target.frameable, cameraAvailable: target.cameraAvailable,
                };
            } catch (error) {
                appendLog('3D outline refresh: ' + error.message + '\n');
            }
        }
        const queue = new PreviewQueue(async isCurrent => {
            const post = payload => {
                if (isCurrent()) void panel.webview.postMessage(payload);
            };
            try {
                const stage = stageFile ? stagePreview(document) : undefined;
                const sourceVersion = document.version;
                const sourcesRevision = dependencyVersion;
                const active = session;
                if (stage && active?.renderer.alive && !active.closed
                    && active.stageSource === stage.source && active.dependencyVersion === sourcesRevision) {
                    const update = interactions.then(async () => {
                        if (!isCurrent() || session !== active) return;
                        if (stage.draft !== active.stageDraft) {
                            const reply = await active.renderer.request({ type: 'reload_stage', contents: stage.draft });
                            if (disposed || session !== active) return;
                            if (reply.error || !reply.stage_loaded) {
                                post({
                                    status: 'Stage draft rejected', phase: 'error',
                                    error: reply.error ?? stage.rejectedDraft,
                                });
                                return;
                            }
                            active.stageDraft = stage.draft;
                            active.inputView = undefined;
                            if (reply.window_closed) {
                                closePreviewWindow(active);
                                return;
                            }
                            if (reply.image) applyDynamicFrame(active, reply, 'reload_stage', active.window);
                        }
                        active.sourceVersion = sourceVersion;
                        if (isCurrent()) showActiveFrame(active, undefined, { status: 'Live preview', phase: 'live' });
                    });
                    interactions = update.catch(() => {});
                    await update;
                    return;
                }
                post({ status: 'Compiling preview…', phase: 'busy' });
                const { checkout, compiler, sdk, cwd, env } = compilerSetup(context, document);
                const sources = vscode.workspace.textDocuments
                    .filter(doc => doc.uri.scheme === 'file' && doc !== document && doc.isDirty
                        && (dependencies?.has(canonical(doc.uri.fsPath)) ||
                            doc.languageId === 'xrack' || path.extname(doc.uri.fsPath) === '.xrstage'));
                const sourceVersions = new Map(sources.map(doc => [canonical(doc.uri.fsPath), doc.version]));
                const buffers = Object.fromEntries(sources.map(doc => [doc.uri.fsPath, doc.getText()]));
                if (stage) buffers[document.uri.fsPath] = stage.draft;
                const preserve = supportsKeepGame(active) && active.keepGame && component === active.component;
                const executable = interpreterFor(context, checkout);
                if (preserve && (!executable || !interpreter?.alive || active.renderer !== interpreter)) {
                    throw new Error('The previous game is unavailable. Turn off Keep game to restart.');
                }
                if (executable) {
                    if (!interpreter?.alive) {
                        interpreter = new PreviewProcess(executable, undefined, cwd, 1, appendLog,
                            debug && (snapshot => debug.stop(snapshot)), env);
                    }
                    const renderer = interpreter;
                    const requestedScale = scale;
                    const reply = await renderer.request({
                        type: 'load', filename: stage?.filename ?? document.uri.fsPath,
                        text: stage?.source ?? document.getText(), buffers, component: stage ? 'StagePlay' : component,
                        startup: stage?.startup, scale: requestedScale,
                        ...(preserve && { keep_game: true }),
                    });
                    if (!isCurrent()) return;
                    if (!reply.unsupported) {
                        if (reply.error) throw new Error(reply.error);
                        if (!reply.image) throw new Error('Preview interpreter returned no image');
                        if (debug) await debug.loaded(renderer, reply.debug_locations);
                        const activate = interactions.then(async () => {
                            if (!isCurrent()) return;
                            const selected = reply.component;
                            const restore = editingSceneView && editor3d.reloadTarget?.active === session
                                && session?.renderer === renderer && session.component === selected
                                && session.window === null ? editor3d.reloadTarget.locator : undefined;
                            const activated = await renderer.request({
                                type: 'activate', scene_selection: restore,
                            });
                            if (disposed) return;
                            if (activated.error) throw new Error(activated.error);
                            // This frame is now active in the host, even if another edit is queued.
                            const hadSelection = editor3d.hasSelection;
                            if (session?.renderer !== renderer) void session?.renderer.stop();
                            if (isCurrent()) component = selected;
                            dependencies = new Set(reply.inputs.map(canonical));
                            pointerSessions.clear();
                            editor3d.clearSelection();
                            const active = session = {
                                renderer, image: reply.image, component: selected, dynamic: true, cwd, window: reply.window ?? null,
                                size: reply.size, scale: requestedScale, windowMinimized: reply.window_minimized,
                                gamepadEnabled: Boolean(reply.gamepad_enabled),
                                simulation: reply.simulation,
                                replayFiles: debug ? undefined : activated.replay_files,
                                gameSaveFiles: debug ? undefined : activated.game_save_files,
                                keepGame: Boolean(preserve),
                                stageFiles: debug ? undefined : activated.stage_files,
                                viewportStatistics: reply.viewport_statistics,
                                sceneMeasurement: activated.scene_measurement,
                                sourceVersion, sourceVersions, sceneEditing: !stageFile && Boolean(reply.scene_editing),
                                stageSource: stage?.source, stageDraft: stage?.draft, dependencyVersion: sourcesRevision,
                            };
                            showFrame(reply.image, {
                                status: debug ? 'Debug preview' : 'Live preview', phase: 'live',
                                components: debug ? [selected] : reply.components, component: selected,
                                windows: reply.windows, window: reply.window,
                                imeArea: reply.ime_area,
                                windowMinimized: reply.window_minimized,
                            });
                            if (activated.window_closed) closePreviewWindow(active);
                            else {
                                if (editingSceneView && restore && activated.scene_object) {
                                    await editor3d.pick(active, { type: 'select_scene_node', frame }, activated.scene_object);
                                } else if (editingSceneView && hadSelection) {
                                    await editor3d.report('Select a node in the new preview.');
                                }
                                scheduleNativeDialog(active, activated.native_dialog);
                                scheduleAnimation(active, reply.next_frame_ms);
                            }
                        });
                        interactions = activate.catch(() => {});
                        await activate;
                        return;
                    }
                    if (preserve) throw new Error(reply.error ?? 'Turn off Keep game to use the compiled fallback.');
                    if (debug) throw new Error(reply.error ?? 'Component is unavailable in the XRack interpreter.');
                    if (stageFile) throw new Error(reply.error ?? 'This stage is unavailable in the XRack interpreter.');
                    post({ status: 'Building preview for this component…', phase: 'busy' });
                }
                if (debug) throw new Error('Build xrack-preview or use an extension with a bundled interpreter.');
                if (stageFile) throw new Error('Stage preview requires the XRack interpreter.');
                const output = await run(compiler, [document.uri.fsPath, '--emit', 'preview'], cwd,
                    JSON.stringify({ text: document.getText(), buffers }), env);
                if (!isCurrent()) return;
                const compiled = JSON.parse(output);
                if (compiled.protocol !== 2) {
                    throw new Error('Live preview needs the current xrackc. Rebuild it or use the bundled compiler.');
                }
                const { components, rust, version, inputs } = compiled;
                dependencies = new Set(inputs.map(canonical));
                if (!components.length) throw new Error('This file has no component to preview.');
                if (!components.includes(component)) [component] = components;
                const selected = component;
                const config = manifest(name, version, sdk);
                if (session?.rust === rust && session.config === config && session.renderer.alive) {
                    const previous = session;
                    if (previous.component !== selected) {
                        Object.assign(previous, await previous.renderer.frame('select\t' + selected));
                        previous.component = selected;
                        previous.gamepadTarget = undefined;
                        scheduleAnimation(previous, previous.nextFrameDelay);
                    }
                    if (isCurrent()) showFrame(previous.image, {
                        status: 'Live preview', phase: 'live', components, component: selected,
                    });
                    return;
                }
                const directory = await (project ??= prepareProject(context));
                await Promise.all([
                    writeChanged(path.join(directory, 'src/ui.rs'), rust),
                    writeChanged(path.join(directory, 'Cargo.toml'), config),
                ]);
                if (!isCurrent()) return;
                post({ status: 'Building preview…', phase: 'busy' });
                buildCwd = cwd;
                const program = await buildPreview(name, directory, target, cwd);
                if (!isCurrent()) {
                    await files.rm(program, { force: true });
                    return;
                }
                post({ status: 'Rendering preview…', phase: 'busy' });
                const requestedScale = scale;
                const renderer = new PreviewProcess(program, selected, cwd, requestedScale, appendLog);
                starting = renderer;
                try {
                    const rendered = await renderer.frame();
                    if (!isCurrent()) return;
                    if (session?.renderer !== interpreter) void session?.renderer.stop();
                    session = { renderer, ...rendered, scale: requestedScale, rust, config, component: selected };
                    showFrame(rendered.image, { status: 'Live preview', phase: 'live', components, component: selected });
                    scheduleAnimation(session, rendered.nextFrameDelay);
                } finally {
                    starting = undefined;
                    if (session?.renderer !== renderer) void renderer.stop();
                }
            } catch (error) {
                if (debug && isCurrent()) debug.fail(error);
                if (isCurrent()) {
                    dependencies = undefined;
                    if (session?.keepGame) session.reloadFailed = true;
                }
                post({ status: 'Preview unavailable', phase: 'error', error: error.message });
            }
        });
        if (!debug) current.refresh = () => {
            dependencyVersion++;
            queue.refresh(0);
        };
        function scheduleAnimation(active, delay) {
            clearTimeout(animationTimer);
            active.nextFrameDelay = delay;
            if (editingSceneView || !Number.isFinite(delay) || disposed || session !== active) return;
            animationTimer = setTimeout(() => {
                if (disposed || session !== active) return;
                if (queue.busy) scheduleAnimation(active, 16);
                else interact({ type: 'frame' });
            }, delay);
        }
        let nativePanels = Promise.resolve();
        function scheduleNativeDialog(active, request) {
            if (!request) return;
            nativePanels = nativePanels.then(async () => {
                const isCurrent = () => !disposed && session === active && !active.closed;
                if (!isCurrent()) return;
                let result;
                try {
                    result = await presentNativeDialog(request, active.cwd, isCurrent);
                } catch (error) {
                    result = { outcome: 'failed', message: error.message || String(error) };
                }
                if (isCurrent()) {
                    interact({ type: 'native_dialog_result', id: request.id, ...result });
                }
            });
        }
        function closePreviewWindow(active) {
            if (session !== active || disposed) return;
            active.closed = true;
            clearTimeout(animationTimer);
            void panel.webview.postMessage({
                status: 'Preview window closed', phase: 'waiting', windowClosed: true,
            });
        }
        let pendingUpdate;
        let pendingCameraMotion;
        let updatingScale = false;
        let fileDropSequence = 0;
        let compositionSession;
        const pointerSessions = new Map();
        function updateScale() {
            if (disposed || updatingScale || session?.closed) return;
            updatingScale = true;
            let pending;
            if (queue.busy) {
                pending = queue.running;
            } else if (session?.size && session.scale !== scale) {
                pending = interact({ type: 'scale', scale });
            }
            if (pending) {
                void pending.finally(() => {
                    updatingScale = false;
                    updateScale();
                });
            } else {
                updatingScale = false;
            }
        }
        function applyDynamicFrame(active, reply, type, inputWindow) {
            active.image = reply.image;
            active.size = reply.size;
            active.controlNavigationEnabled = reply.control_navigation_enabled;
            active.menuOpen = reply.menu_open;
            active.cursor = reply.cursor;
            active.imeArea = reply.ime_area;
            active.windows = reply.windows;
            active.window = reply.window ?? null;
            active.windowMinimized = reply.window_minimized;
            active.gamepadEnabled = Boolean(reply.gamepad_enabled);
            active.simulation = reply.simulation;
            active.viewportStatistics = reply.viewport_statistics;
            active.sceneEditing = !stageFile && Boolean(reply.scene_editing);
            active.sceneMeasurement = reply.scene_measurement;
            active.cameraFramed = Boolean(reply.camera_framed);
            active.cameraOverridden = Boolean(reply.camera_overridden);
            if (!active.cameraFramed) {
                active.cameraNavigation = undefined;
            } else if (type === 'frame_scene_selection' || active.window !== inputWindow) {
                active.cameraNavigation = ++nextCameraNavigation;
            }
            if (session === active && !disposed) scheduleAnimation(active, reply.next_frame_ms);
        }

        function showActiveFrame(active, sceneOutline, metadata) {
            showFrame(active.image, {
                ...metadata,
                controlNavigationEnabled: active.controlNavigationEnabled,
                menuOpen: active.menuOpen,
                cursor: active.cursor,
                imeArea: active.imeArea,
                windows: active.windows,
                window: active.window,
                windowMinimized: active.windowMinimized,
                sceneOutline,
            });
        }

        async function chooseGameFile(save, kind) {
            const format = gameFileFormats[kind];
            const { label, description, suffix, input } = format;
            const active = session;
            const capabilities = active?.[format.capabilities];
            const canTransfer = () => !disposed && !queue.busy && active && active === session
                && !active.closed && !active.windowMinimized && active.window === null
                && (save ? capabilities?.save : capabilities?.load);
            if (debug || gameFileBusy || !canTransfer()) return;
            const revision = queue.revision;
            const current = () => canTransfer() && queue.revision === revision;
            gameFileBusy = true;
            void panel.webview.postMessage({ gameFileBusy: true });
            try {
                const options = { filters: { ['XRack ' + label]: [format.extension] } };
                const chosen = save ? await vscode.window.showSaveDialog({
                    ...options, title: format.saveTitle, defaultUri: vscode.Uri.file(
                        document.uri.fsPath.replace(/\.(?:xrstage|xr)$/i, suffix)),
                }) : (await vscode.window.showOpenDialog({
                    ...options, title: 'Open ' + label, canSelectFiles: true, canSelectFolders: false,
                    canSelectMany: false,
                }))?.[0];
                if (!chosen || !current()) return;
                if (chosen.scheme !== 'file') throw new Error('Choose a local ' + description + ' file.');
                const target = canonical(chosen.fsPath);
                const dirtyStage = () => kind === 'stage' && vscode.workspace.textDocuments.find(doc =>
                    doc.isDirty && doc.uri.scheme === 'file' && canonical(doc.uri.fsPath) === target);
                const canReplace = () => {
                    if (!current()) return false;
                    if (dirtyStage()) throw new Error('Save or discard the unsaved stage changes in the editor first.');
                    return true;
                };
                if (save && !canReplace()) return;
                const draft = !save && dirtyStage();
                const value = save ? undefined
                    : draft ? validateStageText(draft.getText()) : await readGameFile(chosen.fsPath, description);
                const exchange = interactions.then(async () => {
                    if (!current()) return;
                    const reply = await active.renderer.request(save
                        ? { type: 'save_' + kind }
                        : { type: 'load_' + kind, [input]: value });
                    if (!save && kind === 'stage' && reply.stage_loaded === true) active.stageDraft = undefined;
                    if (!current()) return;
                    if (reply.error) throw new Error(reply.error);
                    if (save) return reply[kind + '_' + input];
                    if (reply[kind + '_loaded'] === true) active.inputView = undefined;
                    scheduleNativeDialog(active, reply.native_dialog);
                    if (reply.window_closed) closePreviewWindow(active);
                    else if (reply.image) {
                        applyDynamicFrame(active, reply, 'load_' + kind, active.window);
                        showActiveFrame(active);
                    }
                    if (reply[kind + '_loaded'] !== true) throw new Error('The game did not accept this ' + description + ' file.');
                });
                interactions = exchange.catch(() => {});
                const exported = await exchange;
                if (save && current()) {
                    const written = await writeGameFile(chosen.fsPath, exported, description, canReplace);
                    if (written && !disposed) void vscode.window.showInformationMessage('XRack ' + description + ' saved.');
                }
            } catch (error) {
                if (current()) void vscode.window.showWarningMessage(error.message);
            } finally {
                gameFileBusy = false;
                if (!disposed) void panel.webview.postMessage({ gameFileBusy: false });
            }
        }

        function interact(message) {
            const gamepad = message.type === 'gamepad';
            if (debug?.stopped && !gamepad) return;
            const pointer = message.type === 'pointer';
            const viewClick = message.type === 'click' || message.type === 'context_menu';
            const timelineControl = message.type === 'record_simulation' || message.type === 'seek_simulation';
            const clockControl = timelineControl || message.type === 'pause_simulation' || message.type === 'step_simulation';
            const composing = message.type === 'composition';
            const ending = pointer && (message.phase === 'release' || message.phase === 'cancel')
                || composing && (message.phase === 'commit' || message.phase === 'cancel')
                || (message.type === 'delay_key' || message.type === 'key') && !message.pressed
                || message.type === 'native_dialog_result';
            if ((!ending && !gamepad && queue.busy) || !session || session.closed) return;
            const active = session;
            if (gamepad && message.target !== active.gamepadTarget) return;
            const cameraMotion = message.type === 'navigate_scene_camera';
            const cameraFinish = message.type === 'finish_scene_camera';
            const cameraGesture = cameraMotion || cameraFinish;
            if (cameraGesture && (!editingSceneView || active.cameraNavigation === undefined
                || message.navigation !== active.cameraNavigation)) return;
            if (message.type === 'inspect' && message.frame !== frame) return;
            if (active.windowMinimized && !ending
                && !['restore_window', 'select_window', 'frame', 'scale'].includes(message.type)) return;
            const inputWindow = active.window;
            const inputView = active.inputView;
            const fromInputView = inputView && (message.inputView === undefined
                ? message.frame === frame : message.inputView === inputView.id);
            if (viewClick && !fromInputView) return;
            if (clockControl && (debug || !active.simulation || !inputView || message.inputView !== inputView.id)) return;
            const framePoint = ['wheel', 'hover', 'file_drop'].includes(message.type);
            if (framePoint && message.frame !== frame) return;
            if ((viewClick || framePoint) && (!Number.isFinite(message.x) || !Number.isFinite(message.y)
                || message.x < 0 || message.y < 0 || message.x >= 2048 || message.y >= 2048)) return;
            if (!active.dynamic && !gamepad && !['click', 'scale'].includes(message.type)
                && !(message.type === 'frame' && active.gamepadEnabled)) return;
            if (composing) {
                if (message.phase === 'start') compositionSession = { active, inputWindow, id: message.id };
                else if (compositionSession?.active !== active || compositionSession.inputWindow !== inputWindow
                    || compositionSession.id !== message.id) return;
                if (ending) compositionSession = undefined;
            }
            if (message.type === 'file_drop') {
                if (typeof message.uris !== 'string') return;
                try {
                    const uris = message.uris.split(/\r?\n/).map(line => line.trim())
                        .filter(line => line && !line.startsWith('#'))
                        .map(line => vscode.Uri.parse(line, true));
                    if (!uris.length || uris.some(uri => uri.scheme !== 'file')) return;
                    message = {
                        type: 'file_drag', sequence: ++fileDropSequence, x: message.x, y: message.y,
                        paths: uris.map(uri => uri.fsPath), drop: true,
                    };
                } catch {
                    return;
                }
            }
            const contact = message.contact ?? 0;
            let gesture;
            if (pointer && message.phase === 'press') {
                if (!fromInputView) return;
                pointerSessions.set(contact, { active, inputWindow, inputView });
            }
            if (pointer) {
                gesture = pointerSessions.get(contact);
                if (gesture?.active !== active || gesture.inputWindow !== inputWindow
                    || (message.inputView !== undefined && message.inputView !== gesture.inputView.id)) return;
                if (ending) pointerSessions.delete(contact);
                else if (gesture.inputView !== inputView) return;
            }
            if (message.type === 'select_window') pointerSessions.clear();
            let move;
            if (pointer && message.phase === 'move' || message.type === 'hover'
                || composing && message.phase === 'update') {
                if (pendingUpdate?.active === active && pendingUpdate.message.type === message.type
                    && pendingUpdate.message.contact === message.contact
                    && pendingUpdate.message.id === message.id) {
                    pendingUpdate.message = message;
                    return;
                }
                move = pendingUpdate = { active, message };
            } else if (pointer || composing || message.type === 'leave' || message.type === 'select_window') {
                pendingUpdate = undefined;
            }
            let movement;
            if (cameraMotion) {
                const pair = value => Array.isArray(value) && value.length === 2 && value.every(Number.isFinite);
                if (!pair(message.orbit) || !pair(message.pan) || !Number.isFinite(message.zoom)) return;
                if (pendingCameraMotion?.active === active && pendingCameraMotion.message.navigation === message.navigation) {
                    const pending = pendingCameraMotion.message;
                    pending.orbit = pending.orbit.map((value, axis) => value + message.orbit[axis]);
                    pending.pan = pending.pan.map((value, axis) => value + message.pan[axis]);
                    pending.zoom += message.zoom;
                    return;
                }
                movement = pendingCameraMotion = { active, message };
            } else if (cameraFinish) {
                pendingCameraMotion = undefined;
            }
            return interactions = interactions.then(async () => {
                if (move) {
                    message = move.message;
                    if (pendingUpdate === move) pendingUpdate = undefined;
                }
                if (movement) {
                    message = movement.message;
                    if (pendingCameraMotion === movement) pendingCameraMotion = undefined;
                }
                if (disposed || session !== active || active.closed) return;
                if ((viewClick || clockControl) && active.inputView !== inputView) return;
                if (message.type === 'step_simulation' && (!active.simulation?.paused
                    || (message.expectedSteps !== undefined && message.expectedSteps !== active.simulation.steps))) return;
                if (timelineControl) {
                    const history = active.simulation?.timeline;
                    if (!history || !active.simulation.paused || history.revision !== message.revision
                        || active.window !== null || gameFileBusy || !supportsKeepGame(active)) return;
                    if (message.type === 'seek_simulation'
                        && (!history.recording || message.index >= history.count || message.index === history.index)) return;
                }
                if (gamepad && message.target !== active.gamepadTarget) return;
                if (cameraGesture && (!editingSceneView || active.cameraNavigation !== message.navigation)) return;
                const sceneRead = ['scene_tree', 'select_scene_node', 'select_scene_instance'].includes(message.type);
                const cameraEdit = ['frame_scene_selection', 'use_scene_camera', 'reset_scene_camera'].includes(message.type);
                const measureEdit = ['measure_scene_point', 'undo_scene_measurement', 'clear_scene_measurement'].includes(message.type);
                const sceneRequest = sceneRead || cameraEdit || measureEdit || message.type === 'pick_scene_object';
                if ((sceneRequest || message.type === 'inspect') && message.frame !== frame) return;
                if (sceneRequest && (!active.sceneEditing || debug || !editingSceneView)) return;
                if (active.windowMinimized && !ending
                    && !['restore_window', 'select_window', 'frame', 'scale'].includes(message.type)) return;
                if (active.window !== inputWindow
                    && !['select_window', 'frame', 'scale', 'native_dialog_result'].includes(message.type)) return;
                if (queue.busy && !ending && !sceneRead && !gamepad) {
                    if (message.type === 'frame') scheduleAnimation(active, 16);
                    return;
                }
                const cameraTarget = cameraEdit && editor3d.outlineTarget?.frame === frame ? editor3d.outlineTarget : undefined;
                if (message.type === 'frame_scene_selection') {
                    if (!cameraTarget?.frameable || cameraTarget.active !== active || cameraTarget.token !== message.selection) return;
                    const { viewport_path, row, mesh_node, index } = cameraTarget.request;
                    message = {
                        type: 'frame_scene_selection', viewport_path, row,
                        instance: index === undefined ? undefined : [mesh_node, index],
                    };
                } else if (message.type === 'use_scene_camera') {
                    if (!cameraTarget?.cameraAvailable || cameraTarget.active !== active
                        || cameraTarget.token !== message.selection) return;
                    const { viewport_path, row, id } = cameraTarget.request;
                    message = { type: 'use_scene_camera', viewport_path, row, id };
                }
                if (gesture && (queue.busy || gesture.inputView !== active.inputView)) {
                    if (!ending) return;
                    message = { ...message, phase: 'cancel', click: false };
                }
                if (composing && ending && queue.busy) message = { ...message, phase: 'cancel' };
                try {
                    if (cameraFinish) {
                        const target = editor3d.outlineTarget;
                        if (!target || target.frame !== frame || target.active !== active) return;
                        const reply = await active.renderer.request(target.request);
                        if (editor3d.outlineTarget === target && active.cameraNavigation === message.navigation) {
                            await editor3d.pick(active, { ...target.request, frame: target.frame }, reply.scene_object);
                        }
                        return;
                    }
                    if (active.dynamic) {
                        let reply = await active.renderer.request(message);
                        scheduleNativeDialog(active, reply.native_dialog);
                        while (reply.clipboard && session === active && !disposed) {
                            const { id, text: write } = reply.clipboard;
                            const result = { type: 'clipboard_result', id, success: false };
                            try {
                                if (write === null) result.text = await vscode.env.clipboard.readText();
                                else await vscode.env.clipboard.writeText(write);
                                result.success = true;
                            } catch {
                                // A failed write must leave the editor selection untouched.
                            }
                            const updated = await active.renderer.request(result);
                            scheduleNativeDialog(active, updated.native_dialog);
                            if (!updated.image && !updated.error) break;
                            reply = updated;
                        }
                        if (reply.error) {
                            if (timelineControl) {
                                if (session === active) void panel.webview.postMessage({
                                    historyError: reply.error, inputView: inputView.id,
                                });
                                return;
                            }
                            if (session === active) void panel.webview.postMessage({
                                status: 'Preview input error', phase: 'error', error: reply.error,
                            });
                            return;
                        }
                        if (reply.window_closed) {
                            closePreviewWindow(active);
                            return;
                        }
                        if (reply.inspection) {
                            if (session === active && !disposed) void panel.webview.postMessage({
                                inspection: reply.inspection, inspectedFrame: message.frame,
                            });
                            return;
                        }
                        if (message.type === 'scene_tree') {
                            if (session === active && !disposed && message.frame === frame) {
                                void panel.webview.postMessage({
                                    sceneTree: reply.scene_tree, sceneTreeFrame: message.frame,
                                });
                            }
                            return;
                        }
                        if (measureEdit) {
                            if (session === active && !disposed && message.frame === frame) {
                                active.sceneMeasurement = reply.scene_measurement;
                                void panel.webview.postMessage({
                                    sceneMeasurement: reply.scene_measurement, sceneMeasurementFrame: frame,
                                });
                            }
                            return;
                        }
                        if (message.type === 'select_scene_instance' && !reply.scene_object) {
                            if (session === active && !disposed && message.frame === frame) {
                                void panel.webview.postMessage({
                                    sceneInstanceError: 'No drawable instance at that address.',
                                    sceneInstanceFrame: message.frame,
                                });
                            }
                            return;
                        }
                        if (message.type === 'pick_scene_object' || message.type === 'select_scene_node' ||
                            message.type === 'select_scene_instance') {
                            await editor3d.pick(active, message, reply.scene_object);
                            return;
                        }
                        if (!reply.image) return;
                        applyDynamicFrame(active, reply, message.type, inputWindow);
                    } else {
                        let command;
                        switch (message.type) {
                            case 'scale': command = `scale\t${message.scale}`; break;
                            case 'frame': command = 'frame\t'; break;
                            case 'gamepad': command = `gamepad\t${JSON.stringify(message.input)}`; break;
                            default: command = `click\t${message.x}\t${message.y}`;
                        }
                        Object.assign(active, await active.renderer.frame(command));
                        if (session === active && !disposed) scheduleAnimation(active, active.nextFrameDelay);
                    }
                    let sceneOutline;
                    if (message.type === 'scale') {
                        active.scale = message.scale;
                    }
                    if (message.type === 'scale' || cameraMotion) sceneOutline = await refreshSceneOutline(active, inputWindow);
                    if (!disposed && session === active) {
                        showActiveFrame(active, sceneOutline);
                        if (cameraTarget && editingSceneView && editor3d.outlineTarget === cameraTarget) {
                            const selectionFrame = frame;
                            const selected = await active.renderer.request(cameraTarget.request);
                            if (session === active && !disposed && editingSceneView && editor3d.outlineTarget === cameraTarget) {
                                await editor3d.pick(active, { ...cameraTarget.request, frame: selectionFrame }, selected.scene_object);
                            }
                        }
                    }
                } catch (error) {
                    if (!disposed && session === active) {
                        debug?.fail(error);
                        session = undefined;
                        void panel.webview.postMessage({ status: 'Preview unavailable', phase: 'error', error: error.message });
                        void panel.webview.postMessage({ gamepadTarget: null });
                    }
                }
            });
        }
        const affected = uri => !debug && ready && uri.scheme === 'file' && (
            uri.toString() === document.uri.toString()
            || (dependencies ? dependencies.has(canonical(uri.fsPath)) : path.extname(uri.fsPath) === '.xr')
        );
        const watcher = vscode.workspace.createFileSystemWatcher('**/*.{xr,xrstage,txt,md,json,csv,png,jpg,jpeg,svg,gif,ttf,otf,ttc,otc,toml,ftl,gltf,glb,bin,xml,hdr,wgsl,[oO][bB][jJ],[mM][tT][lL]}');
        const refreshSource = uri => {
            if (!affected(uri)) return;
            if (uri.toString() !== document.uri.toString()) dependencyVersion++;
            queue.refresh();
        };
        const events = [
            watcher,
            watcher.onDidCreate(refreshSource),
            watcher.onDidChange(refreshSource),
            watcher.onDidDelete(refreshSource),
            panel.webview.onDidReceiveMessage(message => {
                if (message.type === 'ready') {
                    if (Number.isFinite(message.scale)) scale = Math.min(4, Math.max(1, message.scale));
                    ready = true;
                    queue.refresh(0);
                } else if (message.type === 'scale' && Number.isFinite(message.scale)) {
                    scale = Math.min(4, Math.max(1, message.scale));
                    updateScale();
                } else if (!debug && message.type === 'select' && typeof message.component === 'string') {
                    component = message.component;
                    queue.refresh(0);
                } else if (message.type === 'keep_game' && typeof message.enabled === 'boolean'
                    && supportsKeepGame(session) && !gameFileBusy && !queue.busy
                    && session.window === null && !session.windowMinimized
                    && session.inputView && message.inputView === session.inputView.id) {
                    session.keepGame = message.enabled;
                    void panel.webview.postMessage({ keepGame: message.enabled });
                    if (!message.enabled && session.reloadFailed) queue.refresh(0);
                } else if (!debug && message.type === 'record_simulation' && typeof message.enabled === 'boolean'
                    && Number.isSafeInteger(message.revision) && message.revision >= 0) {
                    interact({ type: message.type, inputView: message.inputView, enabled: message.enabled, revision: message.revision });
                } else if (!debug && message.type === 'seek_simulation'
                    && Number.isSafeInteger(message.revision) && message.revision >= 0
                    && Number.isSafeInteger(message.index) && message.index >= 0) {
                    interact({ type: message.type, inputView: message.inputView, index: message.index, revision: message.revision });
                } else if (!debug && message.type === 'pause_simulation' && typeof message.paused === 'boolean') {
                    interact({ type: 'pause_simulation', paused: message.paused, inputView: message.inputView });
                } else if (!debug && message.type === 'step_simulation') {
                    interact({ type: 'step_simulation', inputView: message.inputView, expectedSteps: message.expectedSteps });
                } else if (!debug && message.type === 'scene_edit_mode') {
                    editingSceneView = Boolean(message.enabled) && Boolean(session?.sceneEditing);
                    if (!editingSceneView) {
                        editor3d.stopTracking();
                    }
                    if (session) {
                        session.cameraNavigation = editingSceneView && session.cameraFramed ? ++nextCameraNavigation : undefined;
                        void panel.webview.postMessage({ cameraNavigationChanged: true, cameraNavigation: session.cameraNavigation });
                    }
                    if (session) scheduleAnimation(session, session.nextFrameDelay);
                } else if (!debug && ['apply_scene_transform', 'reveal_scene_source', 'reveal_scene_asset', 'replace_scene_mesh'].includes(message.type)) {
                    void editor3d.edit(message).catch(error => editor3d.report(error.message));
                } else if (message.type === 'open_replay_file' || message.type === 'save_replay_file') {
                    void chooseGameFile(message.type === 'save_replay_file', 'replay');
                } else if (message.type === 'open_game_save_file' || message.type === 'write_game_save_file') {
                    void chooseGameFile(message.type === 'write_game_save_file', 'game_save');
                } else if (message.type === 'open_stage_file' || message.type === 'save_stage_file') {
                    void chooseGameFile(message.type === 'save_stage_file', 'stage');
                } else if (message.type === 'gamepad' && Number.isSafeInteger(message.target)
                    && Number.isSafeInteger(message.batch) && typeof message.input?.reset === 'boolean'
                    && Array.isArray(message.input.samples) && message.input.samples.length <= 128) {
                    const acknowledge = () => {
                        if (!disposed) void panel.webview.postMessage({
                            gamepadAcknowledged: { target: message.target, batch: message.batch },
                        });
                    };
                    void Promise.resolve(interact(message)).then(acknowledge, acknowledge);
                } else if (['click', 'wheel', 'edit', 'composition', 'escape', 'pointer', 'delay_key', 'key', 'context_menu', 'hover', 'leave', 'select_window', 'restore_window', 'file_drop', 'inspect', 'viewport_statistics', 'pick_scene_object', 'scene_tree', 'select_scene_node', 'select_scene_instance', 'frame_scene_selection', 'use_scene_camera', 'reset_scene_camera', 'navigate_scene_camera', 'finish_scene_camera', 'measure_scene_point', 'undo_scene_measurement', 'clear_scene_measurement'].includes(message.type)) {
                    interact(message);
                }
            }),
            vscode.workspace.onDidChangeTextDocument(event => {
                if (event.contentChanges.length) refreshSource(event.document.uri);
            }),
            vscode.workspace.onDidSaveTextDocument(saved => refreshSource(saved.uri)),
            vscode.workspace.onDidCloseTextDocument(closed => {
                if (closed === document) panel.dispose();
                else refreshSource(closed.uri);
            }),
        ];
        panel.onDidDispose(() => {
            disposed = true;
            debug?.finish();
            clearTimeout(animationTimer);
            if (current?.panel === panel) current = undefined;
            for (const event of events) event.dispose();
            void Promise.allSettled([queue.dispose(), session?.renderer.stop(), interpreter?.stop(), starting?.stop()])
                .then(() => project)
                .then(async directory => {
                    if (!directory) return;
                    if (buildCwd && fs.existsSync(path.join(directory, 'Cargo.lock'))) {
                        // Remove this panel's executable and incremental data, keeping shared dependencies.
                        await run('cargo', ['clean', '--quiet', '--offline', '--package', name,
                            '--manifest-path', path.join(directory, 'Cargo.toml'), '--target-dir', target],
                        buildCwd).catch(() => {});
                    }
                    await files.rm(directory, { recursive: true, force: true });
                })
                .catch(() => {});
        });
        panel.webview.html = page(panel.webview, media, path.basename(document.fileName));
        return panel;
    }

    context.subscriptions.push(vscode.commands.registerCommand('xrack.openPreview', () =>
        openPreview(vscode.window.activeTextEditor?.document)));
    return openPreview;
}

module.exports = { compilerFor, compilerSetup, run, findCheckout, interpreterFor, presentNativeDialog, registerPreview, stagePreview };
