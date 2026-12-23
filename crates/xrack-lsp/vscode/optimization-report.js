const path = require('node:path');

function reportItems(report) {
    if (report?.version !== 1 || !Array.isArray(report.passes)) {
        throw new Error('Rebuild xrackc to enable MLIR optimization reports.');
    }
    const choices = report.passes.map(pass => ({
        label: pass.pass,
        description: `+${pass.added}  −${pass.removed}  Δ${pass.changed}    ${pass.elapsedUs} µs`,
        detail: `${pass.before} → ${pass.after} operations` +
            (pass.omitted ? ` · ${pass.omitted} source changes omitted` : ''),
        sites: pass.sites,
    }));
    const changed = p => p.added + p.removed + p.changed > 0;
    const result = choices.filter((_, i) => changed(report.passes[i]));
    if (report.retained?.length) result.push({
        label: 'Retained expressions',
        description: `${report.retained.length} of ${report.retainedCount}`,
        sites: report.retained,
    });
    return result.concat(choices.filter((_, i) => !changed(report.passes[i])));
}

const reasons = {
    'call-in-loop': 'Loop contains a call or signal',
    'observable-write': 'Loop writes to a model or property',
    'handle-order': 'Overlaps use body order',
    'nonzero-or-dynamic-index': 'Row index is nonzero or dynamic',
};

function locations(sites) {
    const rows = new Map();
    for (const site of sites) {
        if (!site.file || !(site.line > 0) || !(site.column > 0)) continue;
        const key = JSON.stringify([site.file, site.line, site.column]);
        const row = rows.get(key) ?? { site, operations: new Set() };
        const why = reasons[site.reason] ?? site.change ?? site.reason;
        row.operations.add(`${site.operation} · ${why}`);
        rows.set(key, row);
    }
    return [...rows.values()].map(({ site, operations }) => ({
        label: `${path.basename(site.file)}  ${site.line}:${site.column}`,
        description: [...operations].join('  '),
        detail: site.file,
        site,
    }));
}

async function showReport(context, vscode, setup, run) {
    const doc = vscode.window.activeTextEditor?.document;
    if (!doc || doc.languageId !== 'xrack' || doc.uri.scheme !== 'file') {
        return vscode.window.showInformationMessage('Open an XRack source file first.');
    }
    const { compiler, cwd, env } = setup(context, doc);
    const imported = vscode.workspace.textDocuments.filter(d =>
        d !== doc && d.isDirty && d.uri.scheme === 'file' && d.languageId === 'xrack');
    const inputs = [doc, ...imported].map(d => [d, d.version]);
    const current = () => {
        if (inputs.some(([d, version]) => d.isClosed || d.version !== version)) {
            throw new Error('The source changed. Run the optimization report again.');
        }
    };
    const payload = JSON.stringify({ text: doc.getText(),
        buffers: Object.fromEntries(imported.map(d => [d.uri.fsPath, d.getText()])) });
    const data = await run(compiler, [doc.uri.fsPath, '--emit', 'optimization-report', '--editor-buffers'],
        cwd, payload, env);
    current();
    const report = JSON.parse(data);
    const choice = await vscode.window.showQuickPick(reportItems(report), {
        title: `MLIR · ${path.basename(doc.uri.fsPath)} · ${report.before} → ${report.after} operations`,
        placeHolder: 'Select a pass to inspect its source locations',
        matchOnDescription: true,
    });
    if (!choice) return;
    const sites = locations(choice.sites);
    if (!sites.length) return vscode.window.showInformationMessage('No recorded source locations for this pass.');
    const row = await vscode.window.showQuickPick(sites, {
        title: choice.label, placeHolder: 'Jump to source', matchOnDescription: true, matchOnDetail: true,
    });
    if (!row) return;
    current();
    const {file, line, column} = row.site;
    const source = await vscode.workspace.openTextDocument(vscode.Uri.file(
        path.resolve(path.dirname(doc.uri.fsPath), file)));
    current();
    const text = source.lineAt(line - 1).text;
    // XR locations count code points. VS Code positions count UTF-16 units.
    const start = Array.from(text).slice(0, column - 1).join('').length;
    const selection = new vscode.Range(line - 1, start, line - 1, text.length);
    return vscode.window.showTextDocument(source, { selection, preview: true });
}

function registerOptimizationReport(context, vscode, setup, run) {
    context.subscriptions.push(vscode.commands.registerCommand('xrack.showOptimizationReport', () =>
        showReport(context, vscode, setup, run).catch(error =>
            vscode.window.showErrorMessage(`XRack MLIR: ${error.message}`))));
}
module.exports = { registerOptimizationReport, showReport, reportItems, locations };
