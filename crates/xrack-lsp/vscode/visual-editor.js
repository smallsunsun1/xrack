const vscode = require('vscode');
const fs = require('node:fs');
const path = require('node:path');
const {findCheckout, interpreterFor} = require('./preview');
const {PreviewProcess} = require('./preview-process');
const {transaction} = require('./literal-edits');

function range({start, end}) {
    return new vscode.Range(start.line, start.character, end.line, end.character);
}

function createRenderer(context, doc) {
    const checkout =
        findCheckout(path.dirname(doc.fileName)) ?? findCheckout(context.asAbsolutePath('preview-sdk'));
    // The editor protocols ship with the extension. A contributor's
    // bazel-bin can contain a renderer from an older branch.
    const executable = interpreterFor(context) ?? interpreterFor(context, checkout);
    if (!executable) throw Error('Install the XRack VSIX with xrack-preview to see the models.');
    const roots = [context.asAbsolutePath('share'), checkout && path.join(checkout, 'crates')];
    const imports = roots.filter(root => root && fs.existsSync(path.join(root, 'xrack/ui')));
    const env = {
        ...process.env,
        XRACK_IMPORT_PATH: [...imports, process.env.XRACK_IMPORT_PATH].filter(Boolean).join(path.delimiter)
    };
    return new PreviewProcess(executable, undefined, path.dirname(doc.fileName), 1, undefined, undefined, env);
}

// A separate history per panel. Any external edit invalidates all saved
// offsets, including edits from another panel on the very same document.
function sourceHistory(main, primary, post) {
    // One panel may edit both the scene and a shared prefab library. Keep
    // chronological history, with the original target for every operation.
    const versions = new Map([[main, main.version]]);
    const undo = [], redo = [];
    const report = () => post({type: 'history', undo: undo.length > 0, redo: redo.length > 0});
    function clear() {
        undo.length = redo.length = 0;
        versions.clear();
        versions.set(main, main.version);
        report();
    }
    const apply = async (type, active, plan, target = {doc: main, source: primary}) => {
        if (!active()) throw Error('The source changed. Select the row again.');
        const backwards = type === 'undo';
        const forwards = type === 'redo';
        for (const [file, version] of versions) {
            if (file.isClosed || file.version !== version) {
                clear();
                break;
            }
        }
        let entry;
        if (backwards || forwards) {
            entry = (backwards ? undo : redo).at(-1);
            if (!entry) throw Error('The source has changed. There is no edit to restore.');
            target = entry.target;
        }
        const {doc, source} = target;
        const version = doc.version;
        if (!entry) {
            const changes = plan(
                span => doc.getText(range(span)), line => doc.lineAt(line).text.match(/^\s*/)[0],
                doc.eol === vscode.EndOfLine.CRLF ? '\r\n' : '\n');
            if (!changes.length) {
                post({type: 'notice', message: 'No changes to apply.'});
                return;
            }
            entry = transaction(changes.map(change => ({
                                                offset: doc.offsetAt(range(change.range).start),
                                                expected: change.expected,
                                                text: change.text,
                                            })));
            entry.target = target;
        }
        const edits =
            (backwards ? entry.reverse : entry.forward)
                .map(edit => ({
                         range: new vscode.Range(
                             doc.positionAt(edit.offset), doc.positionAt(edit.offset + edit.expected.length)),
                         text: edit.text,
                         expected: edit.expected,
                     }));
        const view = await source();
        if (!active() || doc.isClosed || doc.version !== version || view.document !== doc ||
            edits.some(edit => doc.getText(edit.range) !== edit.expected))
            throw Error('The document changed. Reload and retry.');
        const applied = await view.edit(builder => {
            for (const edit of edits) builder.replace(edit.range, edit.text);
        }, {undoStopBefore: true, undoStopAfter: true});
        if (!applied) throw Error('VS Code could not apply the edit. Reload and retry.');
        if (doc.version !== version + 1) {
            undo.length = redo.length = 0;
        } else if (backwards) {
            redo.push(undo.pop());
        } else {
            if (forwards)
                redo.pop();
            else
                redo.length = 0;
            undo.push(entry);
            if (undo.length > 100) undo.shift();
        }
        versions.set(doc, doc.version);
        report();
    };

    return {apply, report, clear};
}

module.exports = {
    createRenderer,
    range,
    sourceHistory
};
