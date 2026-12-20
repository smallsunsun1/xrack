const fs = require('node:fs/promises');
const path = require('node:path');

// VSIX ships the materialized catalog. Bazel tests use the same packed
// bytes as the native launchers. An unpackaged extension reads the checkout.
async function loadCatalog() {
    const root = path.resolve(__dirname, '../../..');
    for (const [filename, mode] of [
        [path.join(__dirname, 'templates', 'catalog.json'), 'extension'],
        [path.join(root, 'templates', 'packed.json'), 'packed'],
        [path.join(root, 'templates', 'catalog.json'), 'checkout'],
    ]) {
        let data;
        try {
            data = JSON.parse(await fs.readFile(filename, 'utf8'));
        } catch (error) {
            if (error.code === 'ENOENT') continue;
            throw error;
        }
        if (data.version !== 1 || !Array.isArray(data.templates)) throw new Error('Invalid XRack template catalog.');
        return { ...data, root, mode };
    }
    throw new Error('XRack template catalog is missing.');
}

function resolveTemplate(catalog, id) {
    const item = catalog.templates.find(t => t.id === id || t.aliases?.includes(id));
    if (!item) throw new Error('Unknown game template.');
    return item;
}

function validPath(name) {
    return typeof name === 'string' && name.split('/').every(part =>
        /^[A-Za-z0-9_][A-Za-z0-9_.+-]*$/u.test(part) && validFolderName(part));
}

async function readTemplate(catalog, template, file) {
    const input = template.files[file];
    if (catalog.mode === 'packed') return Buffer.from(catalog.payload[input]);
    if (catalog.mode === 'extension') {
        return fs.readFile(path.join(__dirname, 'templates', template.id, file));
    }
    if (!validPath(input)) throw new Error('Invalid template input.');
    const data = await fs.readFile(path.join(catalog.root, input));
    if (!file.endsWith('.xr') && !file.endsWith('.xrtest')) return data;
    let text = data.toString('utf8');
    for (const [from, to] of Object.entries(template.replace ?? {})) text = text.replaceAll(from, () => to);
    return text;
}

function validFolderName(name) {
    return Boolean(name) && name !== '.' && name !== '..'
        && !/[<>:"/\\|?*\u0000-\u001f]|[. ]$/u.test(name)
        && !/^(con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\.|$)/iu.test(name);
}

async function createGameProject(parent, name, templateId = 'switchyard', catalog) {
    if (!validFolderName(name)) throw new Error('Enter a valid project folder name.');
    catalog ??= await loadCatalog();
    const template = resolveTemplate(catalog, templateId);
    const names = Object.keys(template.files);
    if (!validFolderName(template.id) || !names.includes(template.entry) || !names.every(validPath)) {
        throw new Error('Invalid template file path.');
    }
    const contents = await Promise.all(names.map(file => readTemplate(catalog, template, file)));
    const destination = path.join(parent, name);
    await fs.mkdir(destination);
    const directories = [destination];
    const files = [];
    try {
        for (const [index, file] of names.entries()) {
            let folder = destination;
            for (const part of file.split('/').slice(0, -1)) {
                folder = path.join(folder, part);
                if (!directories.includes(folder)) {
                    await fs.mkdir(folder);
                    directories.push(folder);
                }
            }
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
    return path.join(destination, template.entry);
}

function registerGameProject(context, openPreview) {
    const vscode = require('vscode');
    const create = defaultId => async (parent, projectName, templateId) => {
        let catalog;
        try {
            catalog = await loadCatalog();
        } catch (error) {
            void vscode.window.showErrorMessage(error.message);
            return;
        }
        const templates = catalog.templates;
        const selected = templateId ?? (parent instanceof vscode.Uri || typeof projectName === 'string'
            ? defaultId
            : (await vscode.window.showQuickPick(templates, { title: 'Choose an XRack project template', matchOnDescription: true }))?.id);
        if (!selected) return;
        const [folder] = parent instanceof vscode.Uri ? [parent] : await vscode.window.showOpenDialog({
            canSelectFiles: false,
            canSelectFolders: true,
            canSelectMany: false,
            defaultUri: vscode.workspace.workspaceFolders?.[0]?.uri,
            openLabel: 'Select parent folder',
        }) ?? [];
        if (!folder) return;
        if (folder.scheme !== 'file') {
            void vscode.window.showErrorMessage('Choose a local folder for the XRack project.');
            return;
        }
        const name = typeof projectName === 'string' ? projectName : await vscode.window.showInputBox({
            prompt: 'Name the new project folder',
            value: selected,
            validateInput: value => validFolderName(value) ? undefined : 'Enter a valid project folder name.',
        });
        if (!name) return;
        try {
            const file = await createGameProject(folder.fsPath, name, selected, catalog);
            const document = await vscode.workspace.openTextDocument(vscode.Uri.file(file));
            await vscode.window.showTextDocument(document);
            if (file.endsWith('.xr')) await openPreview(document);
        } catch (error) {
            const detail = error.code === 'EEXIST' ? 'The project folder already exists.' : error.message;
            void vscode.window.showErrorMessage(`XRack could not create the project. ${detail}`);
        }
    };
    context.subscriptions.push(
        vscode.commands.registerCommand('xrack.createProject', create('basic')),
        vscode.commands.registerCommand('xrack.createGameProject', create('switchyard')),
    );
}

module.exports = { createGameProject, loadCatalog, registerGameProject };
