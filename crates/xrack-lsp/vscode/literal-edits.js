// Shared by the joint and animation graph editors. All positions refer to
// the exact document revision that the language server parsed.
function removeRow(mapping, row, textAt) {
    // Consume indentation and the newline only for a standalone record.
    // A comment on either side must survive the deletion.
    const start = row.range.start;
    const end = (row.comma ?? row.range).end;
    if (end.line < mapping.end.start.line) {
        const line = {start: {line: start.line, character: 0}, end: {line: end.line + 1, character: 0}};
        if (!textAt({start: line.start, end: start}).trim() && !textAt({start: end, end: line.end}).trim() &&
            (!row.comma || !textAt({start: row.range.end, end: row.comma.start}).trim())) {
            return [{range: line, expected: textAt(line), text: ''}];
        }
    }
    const edits = [{range: row.range, expected: textAt(row.range), text: ''}];
    if (row.comma) edits.push({range: row.comma, expected: ',', text: ''});
    return edits;
}

function appendRows(mapping, records, textAt, indentAt, eol) {
    if (mapping.rows.length + records.length > 512)
        throw Error('This editor supports up to 512 records in each list.');
    const last = mapping.rows.at(-1);
    const edits = [];
    const close = mapping.end;
    const line = close.start.line;
    const lineStart = {line, character: 0};
    const before = textAt({start: lineStart, end: close.start});
    const multi = line !== mapping.range.start.line && !before.trim();
    if (last && !last.comma) {
        const at = last.range.end;
        edits.push({range: {start: at, end: at}, expected: '', text: ','});
    }
    const indent = last && last.range.start.line !== mapping.range.start.line ? indentAt(last.range.start.line) :
                                                                                before + '    ';
    const insertion = multi ? lineStart : close.start;
    const record = records.join(multi ? ',' + eol + indent : ', ');
    const text = multi ? indent + record + ',' + eol : (last ? ' ' : '') + record + (last?.comma ? ',' : '');
    if (edits.length && last.range.end.line === insertion.line &&
        last.range.end.character === insertion.character) {
        edits[0].text += text;
    } else
        edits.push({range: {start: insertion, end: insertion}, expected: '', text});
    return edits;
}

// VS Code offsets and JS strings both count UTF-16 code units. Merge
// adjacent operations so undoing a row + comma has just one insertion.
function transaction(splices) {
    const forward = [];
    for (const edit of splices.slice().sort((a, b) => a.offset - b.offset)) {
        const previous = forward.at(-1);
        if (previous && previous.offset + previous.expected.length === edit.offset) {
            previous.expected += edit.expected;
            previous.text += edit.text;
        } else {
            forward.push({...edit});
        }
    }
    let shift = 0;
    const reverse = forward.map(edit => {
        const offset = edit.offset + shift;
        shift += edit.text.length - edit.expected.length;
        return {offset, expected: edit.text, text: edit.expected};
    });
    return {forward, reverse};
}

module.exports = {
    appendRows,
    removeRow,
    transaction
};
