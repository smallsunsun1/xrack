const path = require('node:path');
const fs = require('node:fs');
const vscode = require('vscode');
const { platformMapFile, reimportTiledPlatformer, tiledPlatformerSource, writeTiledStageBundle } = require('./tiled-stage');

function registerTiledImport(context, openPreview) {
    const compiler = () => {
        const bundled = context.asAbsolutePath?.(path.join('server', process.platform === 'win32' ? 'xrackc.exe' : 'xrackc'));
        return bundled && fs.existsSync(bundled) ? bundled : undefined;
    };
    const draft = uri => vscode.workspace.textDocuments.find(document => document.isDirty
        && document.uri.toString() === uri.toString())?.getText();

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
            const entry = await writeTiledStageBundle(map.fsPath, parent.fsPath, draft(map), compiler());
            const document = await vscode.workspace.openTextDocument(vscode.Uri.file(entry));
            await vscode.window.showTextDocument(document);
            await openPreview(document);
        } catch (error) {
            void vscode.window.showErrorMessage('Could not import the Tiled stage. ' + error.message);
        }
    }));

    context.subscriptions.push(vscode.commands.registerCommand('xrack.reimportTiledStage', async selected => {
        try {
            const active = selected?.scheme === 'file' ? selected : vscode.window.activeTextEditor?.document.uri;
            if (active?.scheme !== 'file' || !['stage.xr', platformMapFile].includes(path.basename(active.fsPath))) {
                throw new Error('Open the platformer bundle’s stage.xr to reimport it.');
            }
            const directory = path.dirname(active.fsPath);
            const generated = vscode.Uri.file(path.join(directory, platformMapFile));
            if (draft(generated) !== undefined) {
                throw new Error('Move your terrain edits into stage.xr or revert the generated file before reimporting.');
            }
            const source = await tiledPlatformerSource(directory);
            const entry = await reimportTiledPlatformer(source, directory, draft(vscode.Uri.file(source)), compiler());
            await openPreview(await vscode.workspace.openTextDocument(vscode.Uri.file(entry)), undefined, true);
        } catch (error) {
            void vscode.window.showErrorMessage('Could not reimport the Tiled platformer. ' + error.message);
        }
    }));
}

module.exports = { registerTiledImport };
