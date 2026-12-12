const { execFile } = require('node:child_process');
const path = require('node:path');
const vscode = require('vscode');
const { registerCheckpoints } = require('./checkpoint');
const { compilerFor, findCheckout } = require('./preview');

function registerUiTests(context) {
    registerCheckpoints(context);
    const output = vscode.window.createOutputChannel('XRack UI Tests');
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
                    void vscode.window.showErrorMessage('XRack UI test failed. See XRack UI Tests output.');
                } else {
                    void vscode.window.showInformationMessage('XRack UI test passed.');
                }
                resolve(!error);
            });
        });
    }));
}

module.exports = { registerUiTests };
