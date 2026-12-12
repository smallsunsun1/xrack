const { findNodeAtLocation, parseTree } = require('jsonc-parser');

// Keep source offsets even for unfinished strings. A payload in expect_property
// may itself contain objects called "checkpoint", so only index direct steps.
function checkpointIndex(text) {
    const errors = [];
    const root = parseTree(text, errors, { disallowComments: true });
    const errorOffsets = new Set(errors.map(error => error.offset));
    const steps = root && findNodeAtLocation(root, ['steps']);
    const definitions = new Map();
    const entries = [];
    const problems = [];
    if (steps?.type === 'array') {
        for (const [index, step] of steps.children.entries()) {
            const type = findNodeAtLocation(step, ['type'])?.value;
            if (!['checkpoint', 'restore_checkpoint', 'expect_checkpoint'].includes(type)) continue;
            const name = findNodeAtLocation(step, ['name']);
            if (name?.type !== 'string') continue;
            const end = name.offset + name.length;
            const closed = name.length > 1 && text[end - 1] === '"'
                && !errorOffsets.has(name.offset);
            const entry = {
                name: name.value, start: name.offset + 1, end: closed ? end - 1 : end,
                closed, step: index + 1, declaration: type === 'checkpoint',
            };
            entries.push(entry);
            if (errors.length || !entry.name.trim()) continue; // Handled by JSON validation.
            const previous = definitions.get(entry.name);
            if (entry.declaration && !previous) {
                definitions.set(entry.name, entry);
            } else if (entry.declaration || !previous) {
                const message = previous
                    ? 'Checkpoint already defined at step ' + previous.step + '.'
                    : 'No earlier checkpoint named ' + JSON.stringify(entry.name) + '.';
                problems.push({ entry, message });
            }
        }
    }
    return {
        problems,
        at(offset) {
            return entries.find(entry => entry.start <= offset && offset <= entry.end);
        },
        candidates(entry) {
            if (!entry || entry.declaration) return [];
            const prior = new Map();
            for (const item of entries) {
                if (item === entry) break;
                if (item.declaration && item.closed && item.name.trim() && !prior.has(item.name)) {
                    prior.set(item.name, item);
                }
            }
            return [...prior.values()];
        },
        definition(entry) {
            const target = definitions.get(entry?.name);
            return target && target.step < entry.step ? target : undefined;
        },
    };
}

function registerCheckpoints(context) {
    const vscode = require('vscode');
    const selector = { scheme: 'file', pattern: '**/*.xrtest' };
    const diagnostics = vscode.languages.createDiagnosticCollection('xrack-checkpoints');
    const cache = new WeakMap();
    function index(document) {
        let cached = cache.get(document);
        if (cached?.version !== document.version) {
            cached = { version: document.version, value: checkpointIndex(document.getText()) };
            cache.set(document, cached);
        }
        return cached.value;
    }
    function range(document, entry) {
        return new vscode.Range(document.positionAt(entry.start), document.positionAt(entry.end));
    }
    function validate(document) {
        if (!vscode.languages.match(selector, document)) return;
        diagnostics.set(document.uri, index(document).problems.map(({ entry, message }) => {
            const problem = new vscode.Diagnostic(range(document, entry), message, vscode.DiagnosticSeverity.Error);
            problem.source = 'XRack';
            return problem;
        }));
    }
    context.subscriptions.push(
        diagnostics,
        vscode.workspace.onDidOpenTextDocument(validate),
        vscode.workspace.onDidChangeTextDocument(event => validate(event.document)),
        vscode.workspace.onDidCloseTextDocument(document => diagnostics.delete(document.uri)),
        vscode.languages.registerCompletionItemProvider(selector, {
            provideCompletionItems(document, position) {
                const data = index(document);
                const entry = data.at(document.offsetAt(position));
                return data.candidates(entry).map(saved => {
                    const item = new vscode.CompletionItem(saved.name, vscode.CompletionItemKind.Reference);
                    item.detail = 'Checkpoint at step ' + saved.step;
                    item.range = range(document, entry);
                    item.insertText = JSON.stringify(saved.name).slice(1, entry.closed ? -1 : undefined);
                    return item;
                });
            },
        }, '"'),
        vscode.languages.registerDefinitionProvider(selector, {
            provideDefinition(document, position) {
                const data = index(document);
                const entry = data.definition(data.at(document.offsetAt(position)));
                if (entry) return new vscode.Location(document.uri, range(document, entry));
            },
        }),
    );
    vscode.workspace.textDocuments.forEach(validate);
}

module.exports = { checkpointIndex, registerCheckpoints };
