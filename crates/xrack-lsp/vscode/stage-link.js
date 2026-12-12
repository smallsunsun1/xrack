const path = require('node:path');

function stageLink(text) {
    const lines = text.split(/\r?\n/);
    const directive = /^[ \t]*\/\/[ \t]*xrack[ \t]*:[ \t]*play\b/;
    let link;
    for (const [line, contents] of lines.entries()) {
        if (!directive.test(contents)) continue;
        if (link) throw new Error('A stage can have one XRack play directive.');
        const match = contents.match(/^[ \t]*\/\/[ \t]*xrack[ \t]*:[ \t]*play[ \t]+("(?:[^"\\]|\\.)*")[ \t]+([a-zA-Z_][a-zA-Z_0-9]*(?:-[a-zA-Z_0-9]+)*)[ \t]*$/);
        if (!match) throw new Error('Use // xrack: play "./game.xr" ComponentName.');
        const [, literal, component] = match;
        let entry;
        try { entry = JSON.parse(literal); }
        catch { throw new Error('Use a quoted .xr path in the stage play directive.'); }
        if (!entry.endsWith('.xr') || path.posix.isAbsolute(entry) || path.win32.isAbsolute(entry)
            || /^[A-Za-z]:/.test(entry) || /[\u0000-\u001f\\]/u.test(entry)) {
            throw new Error('The stage play directive requires a relative .xr path.');
        }
        const start = contents.indexOf(literal) + 1;
        const relative = entry.startsWith('./') || entry.startsWith('../');
        link = { entry: relative ? entry : './' + entry, component,
            line, start, end: start + literal.length - 2 };
    }
    return link;
}

function registerStageLinks(context) {
    const vscode = require('vscode');
    context.subscriptions.push(vscode.languages.registerDocumentLinkProvider(
        { language: 'xrack-stage', scheme: 'file' },
        { provideDocumentLinks(document) {
            let link;
            try { link = stageLink(document.getText()); } catch { return []; }
            if (!link) return [];
            return [new vscode.DocumentLink(
                new vscode.Range(link.line, link.start, link.line, link.end),
                vscode.Uri.file(path.resolve(path.dirname(document.uri.fsPath), link.entry)),
            )];
        } },
    ));
}

module.exports = { stageLink, registerStageLinks };
