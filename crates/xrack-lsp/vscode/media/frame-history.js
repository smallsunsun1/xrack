// One row per submitted frame. An absent stage is different from zero work.
(function (scope) {
    function summarize(snapshot, generation) {
        const frames = new Map();
        function entry(frame) {
            if (!frames.has(frame)) frames.set(frame, {frame, changes: []});
            return frames.get(frame);
        }
        for (const update of snapshot.updates ?? []) {
            if (update.generation === generation && Number.isSafeInteger(update.frame))
                entry(update.frame).changes.push(update);
        }
        for (const render of snapshot.renderSamples ?? []) {
            if (render.generation === generation && Number.isSafeInteger(render.frame))
                entry(render.frame).render = render;
        }
        const rows = [...frames.values()].sort((a, b) => a.frame - b.frame);
        for (const row of rows) {
            const {changes, render} = row;
            row.events = [...changes, ...(render ? [render] : [])].flatMap(s => s.causes ?? []);
            row.truncated = [...changes, render].some(s => s?.causesTruncated);
            row.click = row.events.find(e => e.kind === 'click')?.target;
            row.inputUs = render?.inputToPresentSubmitMicros;
            row.updateUs = changes.length ? changes.reduce((n, s) => n + (s.cpuMicros ?? 0), 0) : null;
            row.drawUs = render?.cpuMicros;
            row.workerUs = render?.worker?.encodeSubmitUs;
            row.pressureUs = render?.worker?.pressureUs;
            if (render) {
                row.bytes = (render.imageUploadBytes ?? 0) + (render.geometryUploadBytes ?? 0) +
                    (render.batchedVertexBytes ?? 0);
            }
        }
        return rows;
    }
    // Resolve an actual read against the active binding scope. Limit joins
    // to the observed frame; never infer execution from a compiler input list.
    function links(events) {
        const writes = new Map();
        const edges = [];
        for (const event of events) {
            if (event.kind === 'write') writes.set(event.target, event);
            if (event.source && ['read', 'hit', 'evaluate'].includes(event.kind)) {
                const write = writes.get(event.target);
                if (write) edges.push({write, binding: event.source});
            }
        }
        return edges;
    }
    scope.xrackFrames = {summarize, links};
})(globalThis);
