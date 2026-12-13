// Layout projection for the sequencer. The scene and reported playhead values
// always come from ClipSequence in the interpreter.
(() => {
    const fields = ['clip', 'from', 'to', 'speed', 'overlap'];
    const numeric = fields.slice(1);
    const editable = field => field?.value != null && !field.comment;
    const read = row => Object.fromEntries(fields.map(k => [k, row.fields[k].value]));
    function layout(rows, library) {
        let end = 0, available = 0;
        const spans = [];
        for (const [i, row] of rows.entries()) {
            const fail = message =>
                ({spans, error: 'Segment ' + (i + 1) + ' · ' + message, index: i, duration: end});
            const resource = library.clips.find(c => c.name === row.clip);
            if (!resource) return fail('Select a clip from the library.');
            if (!numeric.every(k => Number.isFinite(row[k]))) return fail('Use literal times, speed and overlap.');
            const lo = Math.min(row.from, row.to), hi = Math.max(row.from, row.to);
            if (lo < 0 || hi > resource.duration || lo === hi)
                return fail('Use different source times in 0 to ' + resource.duration + ' s.');
            const length = (hi - lo) / row.speed;
            if (row.speed <= 0 || !Number.isFinite(length) || length <= 0) return fail('Speed must be positive.');
            if (row.overlap < 0 || row.overlap >= length || row.overlap > available)
                return fail('Overlap must fit the previous free interval and be shorter than this clip.');
            const start = end - row.overlap;
            if (!Number.isFinite(start + length) || start + length <= end)
                return fail('Duration is out of range.');
            end = start + length;
            const markers =
                resource.cues.filter(c => c.time >= lo && c.time <= hi)
                    .map(c => ({
                             ...c,
                             at: c.time === row.to ? end : start + Math.abs(c.time - row.from) / row.speed
                         }));
            spans.push({...row, start, end, length, markers, available, resource, reverse: row.to < row.from});
            available = length - row.overlap;
        }
        return {spans, duration: end};
    }
    const api = Object.freeze({fields, numeric, editable, read, layout});
    if (typeof module === 'object' && module.exports)
        module.exports = api;
    else
        window.clipSchedule = api;
})();
