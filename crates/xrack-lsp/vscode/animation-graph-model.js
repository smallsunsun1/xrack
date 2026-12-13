const {appendRows, removeRow} = require('./literal-edits');

const fields = {
    states: ['id', 'clip', 'looping', 'rate'],
    transitions: ['from', 'to', 'on', 'enabled', 'priority', 'blend'],
};

function nonempty(value, label) {
    if (typeof value !== 'string' || !value.trim() || /[\x00-\x1f]/.test(value))
        throw Error('Enter a valid ' + label + '.');
    return JSON.stringify(value);
}

function literal(name, value, graph) {
    switch (name) {
        case 'id':
        case 'clip':
            return nonempty(value, name);
        case 'from':
        case 'to':
            if (name === 'from' && value === '') return '""';
            if (!graph.states.rows.some(row => row.fields.id.value === value && value))
                throw Error('Select an existing ' + name + ' state.');
            return nonempty(value, 'state ID');
        case 'on':
            if (value?.kind === 'finished') return graph.trigger + '::Finished';
            if (value?.kind !== 'signal') throw Error('Choose a trigger.');
            return graph.trigger + '::Signal(' + nonempty(value.signal, 'signal name') + ')';
        case 'priority':
            if (typeof value !== 'string' || !/^-?\d{1,19}$/.test(value) ||
                BigInt.asIntN(64, BigInt(value)) !== BigInt(value))
                throw Error('Priority must be a signed 64-bit integer.');
            return String(BigInt(value));
        case 'enabled':
        case 'looping':
            if (typeof value !== 'boolean') throw Error('Select true or false.');
            return String(value);
        case 'rate':
            if (!Number.isFinite(value) || value === 0) throw Error('Rate must be finite and nonzero.');
            return String(value);
        case 'blend':
            if (!Number.isFinite(value) || value < 0) throw Error('Blend time must be finite and nonnegative.');
            return String(value);
        default:
            throw Error('Unknown graph field.');
    }
}

function uses(graph, id) {
    const references = graph.references.filter(ref => ref.value === id);
    for (const row of graph.transitions.rows) {
        for (const field of [row.fields.from, row.fields.to]) {
            if (field.value === id) references.push(field);
        }
    }
    return references;
}

function rowFor(graph, table, index) {
    if (!Object.hasOwn(fields, table) || !Number.isInteger(index) || index < -1 ||
        index >= graph[table].rows.length)
        throw Error('Select a state or transition.');
    return graph[table].rows[index];
}

// Only literals known to the language server are writable. A client message
// may supply data, never a source range, arbitrary expression, or record type.
function planGraph(graph, action, textAt, indentAt, eol) {
    const {table, index, values} = action;
    const row = rowFor(graph, table, index);
    const rows = graph[table];
    const state = table === 'states';
    const original = state && row?.fields.id.value;
    if (action.type === 'remove') {
        if (!row) throw Error('Select a row to remove.');
        if (state && uses(graph, original).length)
            throw Error('This state is still referenced. Remove its links and start or named calls first.');
        return removeRow(rows, row, textAt);
    }
    if (action.type !== 'apply' || !values || typeof values !== 'object') throw Error('Unknown graph edit.');
    if (state && (!row || original !== values.id) &&
        rows.rows.some((r, i) => index !== i && r.fields.id.value === values.id))
        throw Error('State IDs must be unique.');
    const edits = [];
    const initial = [];
    for (const key of fields[table]) {
        const current = row?.fields[key];
        const next = values[key];
        if (current && (current.value == null || current.comment)) {
            if (Object.hasOwn(values, key)) throw Error('Edit ' + key + ' in source to preserve its expression.');
            continue;
        }
        if (current &&
            (current.value === next ||
             (key === 'on' && current.value.kind === next?.kind && current.value.signal === next?.signal)))
            continue;
        const text = literal(key, next, graph);
        if (!row) {
            initial.push(key + ': ' + text);
            continue;
        }
        if (key === 'id') {
            if (!original || rows.rows.some((r, i) => i !== index && r.fields.id.value === original))
                throw Error('Resolve ambiguous state IDs in source before renaming.');
            for (const ref of uses(graph, original)) edits.push({...ref, text});
        }
        edits.push({...current, text});
    }
    if (row) return edits;
    const record = rows.kind + ' { ' + initial.join(', ') + ' }';
    return appendRows(rows, [record], textAt, indentAt, eol);
}

module.exports = {
    planGraph,
    rowFor
};
