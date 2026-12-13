const fs = require('node:fs/promises');
const path = require('node:path');

function previewTemplate(id, label, description, example = 'relay-outpost', modules = []) {
    return {
        id, label, description, entry: id + '.xr',
        directories: [], files: [id + '.xr', id + '.xrtest', ...modules], example,
    };
}

const relayAssets = ['../beacon-relay/courier.gltf', '../beacon-relay/runner-atlas.png', '../puzzle3d/models/animated-panel.glb', 'assets/motion-courier.gltf'];

const templates = [
    {
        id: 'switchyard',
        label: 'Switchyard',
        description: 'Cargo project · two editable stages',
        entry: 'ui/switchyard.xr',
        directories: ['src', 'ui'],
        files: ['Cargo.toml', 'build.rs', 'README.md', 'src/main.rs', 'switchyard.xrtest',
            'ui/switchyard.xr', 'ui/dock.xrstage', 'ui/ridge.xrstage'],
    },
    previewTemplate('lane-shift', 'Lane Shift', 'Live Preview · dynamic navigation and crowd steering'),
    previewTemplate('switchline', 'Switchline', 'Live Preview · coordinated rail traffic and overpasses'),
    previewTemplate('orbit-yard', 'Orbit Yard', 'Live Preview · a cargo crane with parent and child entities', 'beacon-relay'),
    previewTemplate('pocket-port', 'Pocket Port', 'World Inspector · carry a battery across rooms in 2D and 3D', 'beacon-relay', ['courier.gltf', 'port-kit.xr']),
    previewTemplate('prism-stage', 'Prism Stage', 'Clip Sequencer · time two dancers with a reusable move library', 'beacon-relay', ['courier.gltf', 'amber-fox.gltf', 'dance-library.xr']),
    previewTemplate('sky-rings', 'Sky Rings', 'Curve Editor · fly a courier through three sky rings', 'beacon-relay', ['courier.gltf']),
    previewTemplate('crane-loop', 'Crane Loop', 'IK Timeline · time a pickup with paired 2D and 3D arms', 'relay-outpost', ['ik-arm.gltf']),
    previewTemplate('animation-relay', 'Animation Relay', 'Animation Graph · one state machine drives a sprite and a 3D model', 'relay-outpost', relayAssets.map(asset => path.basename(asset))),
    previewTemplate('pose-echo', 'Pose Echo', 'Live Preview · transfer moves to another skeleton and repeat the pattern', 'beacon-relay', ['courier.gltf', 'amber-fox.gltf']),
    previewTemplate('step-deck', 'Step Deck', 'Live Preview · solve a landing puzzle with 2D and 3D foot IK', 'beacon-relay', ['courier.gltf', 'runner-rig.xr']),
    previewTemplate('twin-run', 'Twin Run', 'Live Preview · a 2D runner and a skinned 3D courier with root motion', 'beacon-relay', ['courier.gltf', 'runner-rig.xr']),
    previewTemplate('prism-link', 'Prism Link', 'Live Preview · reusable 2D and 3D pieces', 'beacon-relay', ['prism-pieces.xr']),
    previewTemplate('passing-bay', 'Passing Bay', 'Live Preview · tile reservations and rerouting', 'beacon-relay'),
];

async function readTemplate(template, file) {
    try {
        return await fs.readFile(path.join(__dirname, 'templates', template.id, file));
    } catch (error) {
        // An unpackaged development host runs directly from the source tree.
        if (!template.example || error.code !== 'ENOENT') throw error;
        const assets = template.id === 'animation-relay' ? relayAssets : template.id === 'crane-loop' ? ['assets/ik-arm.gltf'] : [];
        const asset = assets.find(source => path.basename(source) === file);
        const source = path.resolve(__dirname, '../../../examples', template.example, asset ?? file);
        if (asset) return fs.readFile(source);
        let contents = (await fs.readFile(source, 'utf8')).replaceAll('../../crates/xrack/ui/', 'xrack/ui/');
        for (const input of assets) contents = contents.replaceAll(input, path.basename(input));
        return contents;
    }
}

function validFolderName(name) {
    return Boolean(name) && name !== '.' && name !== '..'
        && !/[<>:"/\\|?*\u0000-\u001f]|[. ]$/u.test(name)
        && !/^(con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\.|$)/iu.test(name);
}

async function createGameProject(parent, name, templateId = 'switchyard') {
    if (!validFolderName(name)) throw new Error('Enter a valid project folder name.');
    const template = templates.find(item => item.id === templateId);
    if (!template) throw new Error('Unknown game template.');
    const contents = await Promise.all(template.files.map(file => readTemplate(template, file)));
    const destination = path.join(parent, name);
    await fs.mkdir(destination);
    const directories = [destination];
    const files = [];
    try {
        for (const subfolder of template.directories) {
            const folder = path.join(destination, subfolder);
            await fs.mkdir(folder);
            directories.push(folder);
        }
        for (const [index, file] of template.files.entries()) {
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
    context.subscriptions.push(vscode.commands.registerCommand('xrack.createGameProject', async (parent, projectName, templateId) => {
        const selected = templateId ?? (parent instanceof vscode.Uri || typeof projectName === 'string'
            ? 'switchyard'
            : (await vscode.window.showQuickPick(templates, { title: 'Choose an XRack game template' }))?.id);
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
            void vscode.window.showErrorMessage('Choose a local folder for the XRack game project.');
            return;
        }
        const name = typeof projectName === 'string' ? projectName : await vscode.window.showInputBox({
            prompt: 'Name the new game project folder',
            value: selected,
            validateInput: value => validFolderName(value) ? undefined : 'Enter a valid project folder name.',
        });
        if (!name) return;
        try {
            const file = await createGameProject(folder.fsPath, name, selected);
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
