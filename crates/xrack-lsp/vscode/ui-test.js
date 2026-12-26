const { execFile } = require('node:child_process');
const path = require('node:path');
const vscode = require('vscode');
const { registerCheckpoints } = require('./checkpoint');
const fs = require('node:fs/promises');
const os = require('node:os');
const { promisify } = require('node:util');
const { compilerFor, findCheckout, interpreterFor } = require('./preview');

function escapeHtml(value) {
    return String(value).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;')
        .replaceAll('"', '&quot;').replaceAll("'", '&#39;');
}

function observedWork(failure) {
    if (!failure) return '';
    const source = failure.source;
    const parts = [failure.message];
    if (source) parts.push(source.component + '.' + source.element + ' · ' +
        path.basename(source.file) + ':' + source.line + ':' + source.column);
    if (failure.expected != null || failure.actual != null) {
        parts.push('Expected ' + JSON.stringify(failure.expected) + ' · observed ' + JSON.stringify(failure.actual));
    }
    const lines = [];
    for (const step of failure.timeline ?? []) {
        if (!step.events.length && !step.layoutRuns && !step.layoutReuses) continue;
        const action = failure.reproduction?.steps[step.step - 1];
        lines.push('Step ' + step.step + '  ' + (action?.type ?? '') + ' ' + (action?.id ?? ''));
        for (const event of step.events) {
            let label = event.kind + '  ' + event.target;
            if (event.kind === 'write') label += '  ' + (event.before ?? '?') + ' → ' + (event.after ?? '?');
            if (event.source) label += (event.kind === 'invalidate' ? ' from ' : ' during ') + event.source;
            if (event.nanos != null) label += '  ' + (event.nanos / 1e6).toFixed(4) + ' ms';
            if (event.bytes != null) label += '  ' + event.bytes + ' B';
            lines.push('  ' + label);
        }
        lines.push('  Layout runs ' + step.layoutRuns + ' · reuses ' + step.layoutReuses);
        if (step.truncated) lines.push('  … event limit reached');
    }
    return '<p>' + parts.map(escapeHtml).join('<br>') + '</p><details open><summary>Observed work · interpreter replay</summary><pre>' +
        escapeHtml(lines.join('\n')) + '</pre></details>';
}

async function replay(context, record, output) {
    if (!vscode.workspace.isTrusted) throw new Error('Trust the workspace before executing a replay.');
    if (!record) return vscode.window.showInformationMessage('No recorded failure in this workspace.');
    const { file, test } = record;
    const preview = interpreterFor(context, findCheckout(path.dirname(file)));
    if (!preview) throw new Error('XRack Preview is required to render pixel differences.');
    const dir = await fs.mkdtemp(path.join(path.dirname(test), 'frames-'));
    await promisify(execFile)(preview, ['--replay-ui-test', test, dir], {
        cwd: path.dirname(file), windowsHide: true, timeout: 120000, maxBuffer: 16 * 1024 * 1024,
    });
    const result = JSON.parse(await fs.readFile(path.join(dir, 'result.json'), 'utf8'));
    const status = result.report.failure ? 'Replay failed at step ' + Number(result.report.failure.step) : 'Replay passed';
    output.appendLine(status + ' · ' + result.changedPixels + ' changed pixels · ' + dir);
    const panel = vscode.window.createWebviewPanel('xrack.replay', 'XRack · UI replay', vscode.ViewColumn.Beside,
        { enableScripts: false, localResourceRoots: [vscode.Uri.file(dir)] });
    const pictures = [['before','Before last input'], ['actual','After replay'], ['diff','Changed pixels']].map(([key, caption]) =>
        `<figure><figcaption>${caption}</figcaption><img src="${panel.webview.asWebviewUri(vscode.Uri.file(path.join(dir,key + '.png')))}"></figure>`).join('');
    panel.webview.html = `<!doctype html><html><head><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src ${panel.webview.cspSource}; style-src 'unsafe-inline'">
        <style>pre{max-height:18em;overflow:auto}figure{margin:16px 0}img{max-width:100%}figcaption{padding:6px 0;font-weight:bold}</style></head>
        <body><h2>${status}</h2>${observedWork(result.report.failure)}<p>${Number(result.changedPixels)} pixels differ from the pre-input frame in the current viewport.</p>${pictures}</body></html>`;
}

async function exportFailure(context, file, stdout, output) {
    const failure = JSON.parse(stdout).failure;
    if (!failure?.reproduction) throw new Error('Test did not produce a replayable event prefix.');
    const dir = await fs.mkdtemp(path.join(os.tmpdir(), 'xrack-failure-'));
    const test = path.join(dir,'replay.xrtest');
    const record = { file, test };
    await fs.writeFile(test, JSON.stringify(failure.reproduction,null,2), { mode: 0o600 });
    await fs.writeFile(path.join(dir,'failure.json'),JSON.stringify(failure,null,2),{ mode: 0o600 });
    await context.workspaceState.update('xrack.lastFailure',record);
    output.appendLine('Replay and property snapshot: ' + dir);
    const source = failure.source;
    if (source?.file) output.appendLine(path.resolve(path.dirname(file), source.file) + ':' + source.line + ':' + source.column);
    const actions = ['Open replay', 'Open report'];
    if (source?.file) actions.push('Go to source');
    const answer = vscode.window.showErrorMessage('XRack UI test failed at step ' + failure.step, ...actions);
    const capture = replay(context, record, output).catch(error => output.appendLine('Replay unavailable: ' + error.message));
    switch (await answer) {
        case 'Open replay': await vscode.window.showTextDocument(vscode.Uri.file(test)); break;
        case 'Open report': await vscode.window.showTextDocument(vscode.Uri.file(path.join(dir,'failure.json'))); break;
        case 'Go to source': {
            const pos = new vscode.Position(Math.max(0,source.line - 1),Math.max(0,source.column - 1));
            await vscode.window.showTextDocument(vscode.Uri.file(path.resolve(path.dirname(file),source.file)),{ selection:new vscode.Range(pos,pos) });
        }
    }
    await capture;
}

function registerUiTests(context) {
    registerCheckpoints(context);
    const output = vscode.window.createOutputChannel('XRack UI Tests');
    context.subscriptions.push(vscode.commands.registerCommand('xrack.replayUiFailure', () =>
        replay(context, context.workspaceState.get('xrack.lastFailure'), output).catch(e => vscode.window.showErrorMessage(e.message))));
    context.subscriptions.push(output, vscode.commands.registerCommand('xrack.runUiTest', async () => {
        const document = vscode.window.activeTextEditor?.document;
        if (document?.uri.scheme !== 'file'
            || !/\.(xrtest|xr)$/i.test(document.fileName)) {
            void vscode.window.showInformationMessage('Open an .xrtest or .xr test file.');
            return false;
        }
        if (document.isDirty && !await document.save()) return false;
        const file = document.uri.fsPath;
        const compiler = compilerFor(context, document, findCheckout(path.dirname(file)));
        output.clear();
        output.appendLine(file);
        output.show(true);
        return new Promise(resolve => {
            execFile(compiler, ['--emit', 'ui-test', file], {
                cwd: path.dirname(file),
                windowsHide: true,
                maxBuffer: 16 * 1024 * 1024,
                timeout: 5 * 60 * 1000,
            }, (error, stdout, stderr) => {
                if (stdout.trim()) output.appendLine(stdout.trim());
                if (stderr.trim()) output.appendLine(stderr.trim());
                if (error) {
                    if (!stderr.trim()) output.appendLine(error.message);
                    void exportFailure(context, file, stdout, output).catch(() =>
                        vscode.window.showErrorMessage('XRack UI test failed. See XRack UI Tests output.'));
                } else {
                    void vscode.window.showInformationMessage('XRack UI test passed.');
                }
                resolve(!error);
            });
        });
    }));
}

module.exports = { registerUiTests };
