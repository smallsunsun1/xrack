const fs = require('node:fs');
const path = require('node:path');
const vscode = require('vscode');
const { registerAttach } = require('./attach');
const { registerDebugger } = require('./debugger');
const { registerGameProject } = require('./game-project');
const { registerJointMap } = require('./joint-map');
const { registerIKTimeline } = require('./ik-timeline');
const { registerCurves } = require('./curve-editor');
const { registerClips } = require('./clip-editor');
const { registerWorld } = require('./world');
const { registerAnimationGraph } = require('./animation-graph');
const { registerPreview, compilerSetup, run } = require('./preview');
const { registerOptimizationReport } = require('./optimization-report');
const { registerStageGrid } = require('./stage-grid');
const { registerStageLinks } = require('./stage-link');
const { registerTiledImport } = require('./tiled-import');
const { registerUiTests } = require('./ui-test');
const { LanguageClient, TransportKind } = require('vscode-languageclient/node');

let client;

function serverCommand(context) {
    const active = vscode.window.activeTextEditor?.document;
    const document = active?.languageId === 'xrack'
        ? active
        : vscode.workspace.textDocuments.find(doc => doc.languageId === 'xrack');
    const workspace = (document && vscode.workspace.getWorkspaceFolder(document.uri))
        ?? vscode.workspace.workspaceFolders?.[0];
    const root = workspace?.uri.fsPath;
    const configured = vscode.workspace.getConfiguration('xrack', document?.uri)
        .get('server.path', '').trim();
    if (configured) {
        return root && !path.isAbsolute(configured) ? path.resolve(root, configured) : configured;
    }
    const executable = process.platform === 'win32' ? 'xrack-lsp.exe' : 'xrack-lsp';
    const bundled = context.asAbsolutePath(path.join('server', executable));
    if (fs.existsSync(bundled)) {
        return bundled;
    }
    if (root) {
        const built = path.join(root, 'bazel-bin', 'crates', 'xrack-lsp', executable);
        if (fs.existsSync(built)) {
            return built;
        }
    }
    return executable;
}

function nativePreview(context,document) {
    if (!document || document.uri.scheme!=='file' || !vscode.workspace.isTrusted) {
        return vscode.window.showWarningMessage('Open a local XR file in a trusted Cargo workspace.');
    }
    const folder=vscode.workspace.getWorkspaceFolder(document.uri);
    if (!folder) return vscode.window.showWarningMessage('Open the application folder first.');
    let dir=path.dirname(document.fileName);
    while (!fs.existsSync(path.join(dir,'Cargo.toml'))) {
        if (dir===folder.uri.fsPath || dir===path.dirname(dir)) return vscode.window.showWarningMessage('No application Cargo.toml was found.');
        dir=path.dirname(dir);
    }
    if (document.isDirty) return vscode.window.showWarningMessage('Save the XR file before launching the native host.');
    const manifest=path.join(dir,'Cargo.toml');
    const setup=compilerSetup(context,document);
    const env={...setup.env};
    if(path.isAbsolute(setup.compiler)) env.XRACKC=setup.compiler;
    if(setup.checkout&&!process.env.CARGO_TARGET_DIR) env.CARGO_TARGET_DIR=path.join(setup.checkout,'.tools','cargo-build','preview');
    const task=new vscode.Task({type:'xrack-native-preview', manifest},folder,'Native UI preview','XRack',
        new vscode.ProcessExecution('cargo',['run','--manifest-path',manifest],{cwd:dir,env}),'$rustc');
    return vscode.tasks.executeTask(task);
}

async function activate(context) {
    const openPreview = registerPreview(context, params =>
        client?.isRunning() ? client.sendRequest('xrack/sceneObjectSource', params) : undefined);
    registerStageGrid(context, params =>
        client?.isRunning() ? client.sendRequest('xrack/stageGrid', params) : undefined, openPreview, params =>
        client?.isRunning() ? client.sendRequest('xrack/stageEditObjects', params) : undefined);
    registerWorld(context, params =>
        client?.isRunning() ? client.sendRequest('xrack/gameWorlds', params) : undefined, openPreview);
    registerClips(context, params =>
        client?.isRunning() ? client.sendRequest('xrack/clipSequences', params) : undefined, openPreview);
    registerCurves(context, params =>
        client?.isRunning() ? client.sendRequest('xrack/curves', params) : undefined, openPreview);
    registerIKTimeline(context, params =>
        client?.isRunning() ? client.sendRequest('xrack/ikTimeline', params) : undefined, openPreview);
    registerAnimationGraph(context, params =>
        client?.isRunning() ? client.sendRequest('xrack/animationGraph', params) : undefined, openPreview);
    registerJointMap(context, params =>
        client?.isRunning() ? client.sendRequest('xrack/jointMap', params) : undefined, openPreview);
    registerStageLinks(context);
    context.subscriptions.push(vscode.commands.registerCommand('xrack.nativePreview', () => nativePreview(context, vscode.window.activeTextEditor?.document)));
    registerDebugger(context, openPreview);
    registerGameProject(context, openPreview);
    registerTiledImport(context, openPreview);
    registerAttach(context);
    registerUiTests(context);
    registerOptimizationReport(context, vscode, compilerSetup, run);
    const command = serverCommand(context);
    const watcher = vscode.workspace.createFileSystemWatcher('**/{*.xr,*.wgsl,xrack-module.json,kit.json}');
    context.subscriptions.push(watcher);
    client = new LanguageClient(
        'xrack',
        'XRack',
        { command, transport: TransportKind.stdio },
        {
            documentSelector: [{ language: 'xrack' }, { language: 'xrack-stage' }],
            synchronize: { fileEvents: watcher },
            initializationOptions: {
                indexCacheUri: context.storageUri?.scheme === 'file'
                    ? vscode.Uri.joinPath(context.storageUri, 'index').toString()
                    : undefined,
            },
        },
    );
    try {
        await client.start();
    } catch (error) {
        void vscode.window.showErrorMessage(
            `XRack could not start ${command}: ${error.message}. Build xrack-lsp or set xrack.server.path.`,
        );
    }
}

async function deactivate() {
    await client?.dispose();
}

module.exports = { activate, deactivate };
