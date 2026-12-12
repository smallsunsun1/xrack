const fs = require('node:fs/promises');
const path = require('node:path');

const templateFiles = [
    'Cargo.toml', 'build.rs', 'README.md', 'src/main.rs', 'switchyard.xrtest',
    'ui/switchyard.xr', 'ui/dock.xrstage', 'ui/ridge.xrstage',
];

function validFolderName(name) {
    return Boolean(name) && name !== '.' && name !== '..'
        && !/[<>:"/\\|?*\u0000-\u001f]|[. ]$/u.test(name)
        && !/^(con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\.|$)/iu.test(name);
}

async function createGameProject(parent, name) {
    if (!validFolderName(name)) throw new Error('Enter a valid project folder name.');
    const template = path.join(__dirname, 'templates', 'switchyard');
    const contents = await Promise.all(templateFiles.map(file => fs.readFile(path.join(template, file))));
    const destination = path.join(parent, name);
    await fs.mkdir(destination);
    const directories = [destination];
    const files = [];
    try {
        for (const subfolder of ['src', 'ui']) {
            const folder = path.join(destination, subfolder);
            await fs.mkdir(folder);
            directories.push(folder);
        }
        for (const [index, file] of templateFiles.entries()) {
            const entry = path.join(destination, file);
            const handle = await fs.open(entry, 'wx');
            files.push(entry);
            try {
                await handle.writeFile(contents[index]);
            } finally {
                await handle.close();
            }
        }
    } catch (error) {
        await Promise.allSettled(files.map(file => fs.unlink(file)));
        for (const folder of directories.reverse()) {
            await fs.rmdir(folder).catch(() => {});
        }
        throw error;
    }
    return path.join(destination, 'ui', 'switchyard.xr');
}

function registerGameProject(context, openPreview) {
    const vscode = require('vscode');
    context.subscriptions.push(vscode.commands.registerCommand('xrack.createGameProject', async (parent, projectName) => {
        const [folder] = parent instanceof vscode.Uri ? [parent] : await vscode.window.showOpenDialog({
            canSelectFiles: false,
            canSelectFolders: true,
            canSelectMany: false,
            defaultUri: vscode.workspace.workspaceFolders?.[0]?.uri,
            openLabel: 'Select parent folder',
        }) ?? [];
        if (!folder) return;
        if (folder.scheme !== 'file') {
            void vscode.window.showErrorMessage('Choose a local folder for the XRack game project.');
            return;
        }
        const name = typeof projectName === 'string' ? projectName : await vscode.window.showInputBox({
            prompt: 'Name the new game project folder',
            value: 'switchyard',
            validateInput: value => validFolderName(value) ? undefined : 'Enter a valid project folder name.',
        });
        if (!name) return;
        try {
            const file = await createGameProject(folder.fsPath, name);
            const document = await vscode.workspace.openTextDocument(vscode.Uri.file(file));
            await vscode.window.showTextDocument(document);
            await openPreview(document);
        } catch (error) {
            const detail = error.code === 'EEXIST' ? 'The project folder already exists.' : error.message;
            void vscode.window.showErrorMessage(`XRack could not create the game project. ${detail}`);
        }
    }));
}

module.exports = { createGameProject, registerGameProject };
