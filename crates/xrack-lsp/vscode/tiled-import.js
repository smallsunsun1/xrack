const path = require('node:path');
const fs = require('node:fs');
const vscode = require('vscode');
const { writeTiledStageBundle } = require('./tiled-stage');

function registerTiledImport(context, openPreview) {
    context.subscriptions.push(vscode.commands.registerCommand('xrack.importTiledStage', async selected => {
        try {
            const map = selected?.scheme === 'file' ? selected : (await vscode.window.showOpenDialog({
                title: 'Import Tiled Stage', filters: { 'Tiled maps': ['tmx', 'tmj', 'json'] },
                canSelectMany: false,
            }))?.[0];
            if (!map) return;
            const parent = (await vscode.window.showOpenDialog({
                title: 'Choose a Parent Folder for the XRack Stage',
                defaultUri: vscode.Uri.file(path.dirname(map.fsPath)),
                canSelectFolders: true, canSelectFiles: false, canSelectMany: false,
            }))?.[0];
            if (!parent) return;
            if (map.scheme !== 'file' || parent.scheme !== 'file') {
                throw new Error('Choose a local Tiled map and output folder.');
            }
            const draft = vscode.workspace.textDocuments.find(document => document.isDirty
                && document.uri.toString() === map.toString());
            const bundled = context.asAbsolutePath?.(path.join('server', process.platform === 'win32' ? 'xrackc.exe' : 'xrackc'));
            const compiler = bundled && fs.existsSync(bundled) ? bundled : undefined;
            const entry = await writeTiledStageBundle(map.fsPath, parent.fsPath, draft?.getText(), compiler);
            const document = await vscode.workspace.openTextDocument(vscode.Uri.file(entry));
            await vscode.window.showTextDocument(document);
            await openPreview(document);
        } catch (error) {
            void vscode.window.showErrorMessage('Could not import the Tiled stage. ' + error.message);
        }
    }));
}

module.exports = { registerTiledImport };
