// Timings are relative to a single CPU capture or one GPU query domain.
// Keep missing timings out of all totals. Physical groups enter only once.
function traceModel(frame, index) {
    const graph = frame.graphs[index],
        p = graph?.plan;
    const passes = p?.tasks ?? [],
        resources = p?.resources ?? [];
    const ids = new Map(passes.map((t) => [t.id, t]));
    const pos = new Map(passes.map((t, i) => [t.id, i]));
    const images = new Map(resources.map((r) => [r.id, r]));
    const users = new Map(),
        consumers = new Map(),
        owners = new Map();
    function add(map, key, id) {
        if (!map.has(key)) map.set(key, new Set());
        map.get(key).add(id);
    }
    for (const t of passes) {
        for (const dep of t.dependencies) add(consumers, dep, t.id);
        for (const use of t.uses) add(users, use.resource, t.id);
    }
    for (const r of resources) if (r.slot != null) add(owners, r.slot, r.id);

    const linked = (e) => p?.plan_key != null && e.plan_key === p.plan_key;
    const timing = frame.events.find(
        (e) => e.type === "queues" && p?.timing_id != null && e.timing_id === p.timing_id,
    );
    const queue = frame.events.find(
        (e) => e.type === "queue_plan" && (p?.timing_id != null ? e.timing_id === p.timing_id : linked(e)),
    );
    const heap = frame.events.find((e) => e.type === "heap" && linked(e));
    const records = frame.events.filter(
        (e) => ["recording", "preparation"].includes(e.type) && e.spans?.length && Number.isSafeInteger(e.offset_ns),
    );
    const rows = { cpu: [], gpu: [], order: [], memory: [] };
    const gpuTimes = new Map(),
        edges = [];
    const color = (pipe) => (pipe === "Copy" ? "copy" : pipe === "Compute" ? "compute" : "draw");
    const short = (label) => label.split("/").at(-1);
    const view = (axis, row, start, end, label, ids, tone, info = {}) => {
        if (!(Number.isFinite(start) && Number.isFinite(end) && end >= start && start >= 0)) return;
        rows[axis].push({ row, start, end, label, ids, tone, ...info });
    };
    for (const [i, t] of passes.entries()) {
        view("order", t.queue + " · " + t.pipe, i, i + 1, t.label, [t.id], color(t.pipe));
        for (const source of t.waits) edges.push({ source, target: t.id, kind: "Queue wait" });
        for (const tx of t.transitions) {
            if (tx.alias == null) continue;
            const before = images.get(tx.alias);
            if (before)
                edges.push({
                    source: passes[before.last]?.id,
                    target: t.id,
                    kind: "Slot alias",
                    from: tx.alias,
                    to: tx.resource,
                });
        }
    }
    for (const [rid, source, target, hazard, split] of queue?.image_edges || []) {
        if (hazard) edges.push({ source, target, to: rid, kind: split ? "Split transition" : "Transition" });
    }
    for (const sw of heap?.switches || []) {
        edges.push({
            source: passes[sw.release]?.id,
            target: passes[sw.acquire]?.id,
            kind: sw.split ? "Split alias barrier" : "Alias barrier",
            slots: [sw.from, sw.to],
        });
    }
    for (const e of records) {
        const local = linked(e);
        for (const [i, s] of e.spans.entries()) {
            const tasks = local ? (s.tasks || []).filter((id) => ids.has(id)) : [];
            const lane =
                (e.thread === "window" ? "Window" : "CPU") +
                " · " +
                (s.thread_id?.replace(/^ThreadId\((\d+)\)$/, "T$1") ?? "Worker " + (s.worker + 1));
            const label = s.name || (tasks.length === 1 ? ids.get(tasks[0]).label : e.mode + " " + (i + 1));
            view(
                "cpu",
                lane,
                e.offset_ns + s.start_ns,
                e.offset_ns + s.end_ns,
                label,
                tasks,
                local && tasks.length ? color(ids.get(tasks[0])?.pipe) : e.type === "preparation" ? "setup" : "cpu",
                { mode: e.mode, worker: s.worker },
            );
        }
    }
    if (timing) {
        for (const [i, v] of (timing.commands || []).entries()) {
            const label = v.labels.join(" + ");
            view("gpu", v.queue + " queue", v.start_ns, v.end_ns, label, v.passes, color(v.pipe), { group: i + 1 });
            for (const id of v.passes) gpuTimes.set(id, { v, i });
        }
        for (const [i, t] of (timing.intervals || []).entries()) {
            for (const [key, name, tone] of [
                ["compute", "Compute window", "compute"],
                ["graphics", "Graphics prefix", "draw"],
                ["join", "Join window", "wait"],
            ]) {
                const pair = t[key];
                if (pair && pair[1] > pair[0])
                    view("gpu", name, pair[0], pair[1], name + " " + (i + 1), [], tone, { context: true });
            }
        }
    } else {
        // The report generator only tags passes after a complete match.
        const mapped =
            passes.length === frame.timeline.length &&
            graph?.scope === "frame attachments" &&
            passes.every((t) => t.gpu_ns != null);
        frame.timeline.forEach((v, i) =>
            view("gpu", v.domain, v.start_ns, v.end_ns, v.name, mapped ? [passes[i].id] : [], "draw"),
        );
    }
    for (const r of resources.filter((r) => r.bytes > 0)) {
        const slot = r.slot == null ? "External" : "Slot " + r.slot;
        const kind = r.imported ? "Imported" : r.exported ? "Exported" : slot;
        view(
            "memory",
            kind,
            r.first,
            Math.min(r.last + 1, passes.length),
            r.label,
            [...(users.get(r.id) || [])],
            r.imported ? "compute" : r.exported ? "wait" : "draw",
            { rid: r.id, bytes: r.bytes },
        );
    }
    if (queue?.independent)
        for (const v of queue.private_views || []) {
            const uses = (v.tasks || []).filter((id) => pos.has(id));
            if (!uses.length) continue;
            const img = images.get(v.resource);
            if (!img) continue;
            view(
                "memory",
                "Queue slot " + v.slot,
                pos.get(uses[0]),
                pos.get(uses.at(-1)) + 1,
                img.label + (v.recycled ? " · reused" : ""),
                uses,
                "setup",
                { rid: img.id, physical: "Queue", slot: v.slot, bytes: v.bytes, detail: v },
            );
        }
    for (const [set, type, group] of [
        [heap?.slots, "Heap", "heap"],
        [heap?.buffers, "Buffer", "backing"],
    ]) {
        for (const s of set || []) {
            const members = [...(owners.get(s.slot) || [])];
            const tasks = [...new Set(members.flatMap((id) => [...(users.get(id) || [])]))];
            view(
                "memory",
                type + " " + s[group],
                s.first,
                Math.min(s.last + 1, passes.length),
                "Slot " + s.slot + " · " + s.bytes + " B",
                tasks,
                "heap",
                { slot: s.slot, physical: type, bytes: s.bytes, offset: s.offset, detail: s },
            );
        }
    }
    for (const axis of ["memory", "order", "gpu", "cpu"]) {
        rows[axis].sort((a, b) => Number(!!b.physical) - Number(!!a.physical) || a.start - b.start || b.end - a.end);
    }
    function connected(seeds) {
        const all = new Set(seeds);
        for (const up of [true, false]) {
            const stack = [...seeds],
                seen = new Set();
            while (stack.length) {
                const id = stack.pop();
                if (seen.has(id)) continue;
                seen.add(id);
                all.add(id);
                for (const next of (up ? ids.get(id)?.dependencies : consumers.get(id)) || []) stack.push(next);
            }
        }
        return all;
    }
    return {
        frame,
        index,
        graph,
        p,
        passes,
        resources,
        ids,
        pos,
        images,
        users,
        consumers,
        owners,
        gpuTimes,
        timing,
        queue,
        heap,
        rows,
        edges,
        connected,
        short,
    };
}

function traceMeasure(items, low, high) {
    let busy = 0,
        end = low,
        sum = 0,
        count = 0;
    const tasks = new Set(),
        queues = new Map();
    const intervals = items
        .filter((b) => !b.context && b.end > low && b.start < high)
        .sort((a, b) => a.start - b.start || a.end - b.end);
    for (const b of intervals) {
        const x = Math.max(low, b.start),
            y = Math.min(high, b.end);
        if (y <= x) continue;
        count++;
        sum += y - x;
        busy += Math.max(0, y - Math.max(x, end));
        end = Math.max(end, y);
        for (const id of b.ids) tasks.add(id);
        if (!queues.has(b.row)) queues.set(b.row, []);
        queues.get(b.row).push([x, y]);
    }
    let laneTime = 0;
    for (const list of queues.values()) {
        let end = low;
        for (const [a, b] of list) {
            laneTime += Math.max(0, b - Math.max(a, end));
            end = Math.max(end, b);
        }
    }
    return { count, busy, sum, laneTime, idle: Math.max(0, high - low - busy), tasks: [...tasks] };
}

// Match by occurrence within one named graph. Identical pass names can
// appear in different views. A merged GPU timestamp stays with its group.
function relatedGraph(frame, prior, index) {
    const current = frame.graphs[index];
    if (!current || !prior) return -1;
    let occurrence = frame.graphs.slice(0, index).filter((g) => g.scope === current.scope).length;
    return prior.graphs.findIndex((g) => g.scope === current.scope && occurrence-- === 0);
}

// IDs and physical slots belong to one plan. Compare logical occurrences
// without implying that a texture survives a resize or a device change.
function resourceSeries(frames, model, id) {
    const item = model.images.get(id);
    if (!item) return [];
    const ordinal = model.resources.filter((r) => r.label === item.label).indexOf(item);
    return frames.map((f, index) => {
        const graph = relatedGraph(model.frame, f, model.index);
        const plan = f.graphs[graph]?.plan;
        let remaining = ordinal;
        const r = plan?.resources.find((v) => v.label === item.label && remaining-- === 0);
        const point = { index, frame: f.id, graph, occurrence: ordinal + 1 };
        if (!r) return { ...point, missing: plan ? "resource" : "graph" };
        const { id, bytes, slot, first, last, imported, exported } = r;
        return { ...point, id, bytes, slot, first, last, imported, exported };
    });
}

function liveProfile(rows, passes) {
    const diff = new Array(passes + 1).fill(0);
    for (const item of rows)
        if (!item.physical && item.rid != null && item.row !== "Imported") {
            diff[item.start] += item.bytes;
            diff[item.end] -= item.bytes;
        }
    let active = 0;
    return diff.slice(0, passes).map((v) => (active += v));
}
function traceDiff(m, b) {
    const rows = [];
    if (!m?.p || !b?.p) return rows;
    const byName = (items, key) => {
        const result = new Map(),
            counts = new Map();
        for (const x of items) {
            const n = (counts.get(key(x)) || 0) + 1;
            counts.set(key(x), n);
            result.set(JSON.stringify([key(x), n]), { x, n });
        }
        return result;
    };
    const duration = (source, t) => {
        if (!t) return null;
        const group = source.gpuTimes.get(t.id)?.v;
        return group ? (group.passes.length === 1 ? group.end_ns - group.start_ns : null) : t.gpu_ns;
    };
    for (const kind of ["passes", "resources"]) {
        const next = byName(m[kind], (x) => x.label),
            prior = byName(b[kind], (x) => x.label);
        for (const key of new Set([...next.keys(), ...prior.keys()])) {
            const a = prior.get(key)?.x,
                c = next.get(key)?.x,
                label = (a || c).label;
            const deltas = [];
            if (!a || !c) deltas.push(a ? "Removed" : "Added");
            const compare = (title, a, c) => {
                if (a !== c) deltas.push(title + " " + a + " → " + c);
            };
            if (a && c) {
                if (kind === "passes") {
                    compare("Queue", a.queue, c.queue);
                    compare("Order", b.pos.get(a.id), m.pos.get(c.id));
                    compare("Wave", a.wave, c.wave);
                    compare("Waits", a.waits.length, c.waits.length);
                    compare("Barriers", a.transitions.length, c.transitions.length);
                    compare("Recording", a.recorded ? "early" : "late", c.recorded ? "early" : "late");
                    compare(
                        "Inputs",
                        a.dependencies.map((id) => b.ids.get(id)?.label).join(", "),
                        c.dependencies.map((id) => m.ids.get(id)?.label).join(", "),
                    );
                } else {
                    compare("Slot", a.slot ?? "external", c.slot ?? "external");
                    compare("Life", a.first + "–" + a.last, c.first + "–" + c.last);
                    compare("Type", a.kind, c.kind);
                }
            }
            const gpu = kind === "passes" ? [duration(b, a), duration(m, c)] : [null, null];
            const bytesFor = (x) => (x ? (x.bytes ?? x.read_bytes + x.write_bytes) : 0);
            const delta = bytesFor(c) - bytesFor(a);
            const time = gpu.includes(null) ? null : gpu[1] - gpu[0];
            if (deltas.length || delta || time)
                rows.push({
                    label,
                    kind,
                    n: (next.get(key) || prior.get(key)).n,
                    current: c?.id,
                    previous: a?.id,
                    deltas,
                    time,
                    delta,
                });
        }
    }
    return rows.sort(
        (a, b) => Math.abs(b.time || 0) - Math.abs(a.time || 0) || Math.abs(b.delta) - Math.abs(a.delta),
    );
}

function renderTraceSvg({
    canvas,
    axisBar,
    width,
    height,
    gutter,
    axis,
    lanes,
    shown,
    left,
    right,
    selection,
    model,
    svg,
    clip,
    px,
    barText,
    fitLabel,
    palette,
}) {
    const { resource, chosen, picks } = selection,
        m = model;
    const timed = () => axis === "cpu" || axis === "gpu";
    const length = () => right - left;
    const rect = (parent, x, y, w, h, fill, extra = {}) =>
        svg(parent, "rect", { x, y, width: w, height: h, fill, ...extra });
    const line = (node, x, y, x2, y2, stroke, extra = {}) =>
        svg(node, "line", { x1: x, y1: y, x2, y2, stroke, ...extra });
    const label = (node, x, y, text, color = "#b6c7d8", extra = {}) =>
        svg(
            node,
            "text",
            {
                x,
                y,
                fill: color,
                "font-size": 11,
                "font-family": "system-ui, sans-serif",
                "pointer-events": "none",
                ...extra,
            },
            text,
        );
    rect(canvas, 0, 0, width, height, "#101a25");
    rect(axisBar, 0, 0, width, 31, "#192737");
    label(axisBar, 10, 20, timed() ? "Time · µs" : "Position", "#99adc4");
    for (const [i, lane] of [...lanes.values()].entries()) {
        if (i % 2 === 0) rect(canvas, 0, lane.y, width, lane.h, "#14202e");
        const name = label(canvas, 10, lane.y + 24, fitLabel(lane.label, gutter - 14), "#cbd8e9");
        svg(name, "title", {}, lane.label);
        line(canvas, 0, lane.y + lane.h - 1, width, lane.y + lane.h - 1, "#243446");
    }
    const span = length() / Math.max(2, (width - gutter) / 96),
        power = 10 ** Math.floor(Math.log10(span));
    let tick = [1, 2, 5, 10].find((v) => v * power >= span) * power;
    if (!timed()) tick = Math.max(1, Math.ceil(tick));
    for (let i = Math.ceil(left / tick), n = 0; i * tick < right && n < 200; i++, n++) {
        const v = i * tick,
            x = px(v);
        line(axisBar, x, 23, x, 31, "#66809c");
        line(canvas, x, 0, x, height, "#2b3e51", { "stroke-dasharray": "2 4" });
        const val = timed()
            ? (v / 1000).toFixed(clip(3 - Math.floor(Math.log10(tick)), 0, 3))
            : String(Math.round(v));
        if (x + val.length * 7 < width) label(axisBar, x + 3, 17, val);
    }
    if (axis === "memory") {
        const history = liveProfile(shown, m.passes.length);
        const peak = history.reduce((v, n) => Math.max(v, n), 0);
        let path = "M" + gutter + " 59";
        for (let i = Math.floor(left); i < Math.ceil(right); i++) {
            const y = 59 - (46 * (history[i] || 0)) / (peak || 1);
            path += " V" + y + " H" + clip(px(i + 1), gutter, width);
        }
        svg(canvas, "path", { d: path + " V59 Z", fill: "#28514e", stroke: "#6ddbc5", "stroke-width": 1.5 });
        label(canvas, 10, 25, "Live bytes");
        label(canvas, 10, 45, bytes(peak), "#71dcc6", { "font-weight": "bold" });
    }
    line(canvas, gutter, 0, gutter, height, "#3d5268");
    const data = new Map(),
        marks = new Map();
    for (const lane of lanes.values()) {
        for (const [v, depth] of lane.bars) {
            if (v.end < left || v.start > right) continue;
            const x = clip(px(v.start), gutter, width - 1),
                end = clip(px(v.end), gutter, width);
            const y = lane.y + 7 + depth * 26,
                w = Math.max(2, end - x - 1);
            const picked =
                resource != null ? v.rid === resource : chosen ? v === chosen : v.ids.some((id) => picks.has(id));
            const related = resource != null && v.ids.some((id) => picks.has(id));
            const i = data.size;
            data.set(i, v);
            const g = svg(canvas, "g", {
                "data-index": i,
                "data-picked": picked,
                role: "button",
                tabindex: 0,
                "aria-label": barText(v),
                class: "segment",
            });
            const c = palette[v.tone];
            rect(g, x, y, w, 22, c, {
                rx: 3,
                "fill-opacity": picked ? 1 : v.context ? 0.33 : related ? 0.93 : 0.73,
                stroke: picked ? "#ffffff" : related ? "#e8c487" : "none",
                "stroke-width": 1.5,
            });
            const text = w < 62 && w > 16 && v.ids.length === 1 ? "#" + v.ids[0] : fitLabel(v.label, w - 12);
            if (text && w > text.length * 6.4 + 4)
                label(g, x + (w > 32 ? 6 : 2), y + 15, text, v.context ? "#eff7ff" : "#0b1822", {
                    "font-weight": 650,
                });
            if (!v.physical) for (const id of v.ids) if (!marks.has(id)) marks.set(id, { x, end, y: y + 11 });
        }
    }
    if (!data.size) label(canvas, 14, 36, "No matching intervals in this range", "#efb164");
    canvas.entries = data;
    const overlay = svg(canvas, "g", { "pointer-events": "none" });
    if (axis !== "memory")
        for (const e of m.edges) {
            const a = marks.get(e.source),
                b = marks.get(e.target);
            if (!a || !b || a === b) continue;
            const highlight = picks.has(e.source) || picks.has(e.target);
            if (!highlight && !e.kind.startsWith("Split") && e.kind !== "Queue wait") continue;
            const c = e.kind.startsWith("Split") ? "#e3b3ff" : "#ffc579";
            const mx = (a.end + b.x) / 2;
            const lift = a.y === b.y ? 13 : 0;
            svg(overlay, "path", {
                d:
                    "M" +
                    a.end +
                    " " +
                    a.y +
                    " C" +
                    mx +
                    " " +
                    (a.y - lift) +
                    " " +
                    mx +
                    " " +
                    (b.y - lift) +
                    " " +
                    b.x +
                    " " +
                    b.y,
                fill: "none",
                stroke: c,
                opacity: highlight ? 1 : 0.66,
                "stroke-dasharray": e.kind === "Queue wait" ? "4 3" : "none",
                "stroke-width": highlight ? 2.1 : 1.35,
            });
            svg(overlay, "circle", { cx: b.x, cy: b.y, r: 2.7, fill: c });
        }
    if (axis === "memory")
        for (const e of m.heap?.switches || []) {
            const x = px(e.acquire);
            if (x < gutter || x > width) continue;
            line(overlay, x, 0, x, height, e.split ? "#e0afff" : "#ffc579", {
                "stroke-dasharray": "5 3",
                opacity: 0.75,
            });
        }
    rect(overlay, gutter, 0, 0, height, "#a5d4ff", { id: "band", "fill-opacity": 0.16, stroke: "#b8deff" });
    line(overlay, 0, 0, 0, height, "#e1ebff", { id: "cursor-line", visibility: "hidden", opacity: 0.65 });
}

function createTraceExplorer() {
    const canvas = $("tracks"),
        host = $("viewport"),
        info = $("trace-focus");
    const ns = "http://www.w3.org/2000/svg";
    const palette = {
        draw: "#66d7c1",
        compute: "#87baff",
        copy: "#c8a1f5",
        wait: "#f5b65a",
        setup: "#df9ac7",
        heap: "#d5a2f2",
        cpu: "#90a6c1",
    };
    let m,
        b,
        match,
        axis,
        active,
        chosen,
        resource,
        isolated = false,
        drag;
    let base = 0,
        limit = 1,
        left = 0,
        right = 1,
        range = null,
        shown = [],
        width = 0,
        gutter = 0;
    const views = new Map();
    const svg = (root, tag, attrs, text) => {
        const v = document.createElementNS(ns, tag);
        for (const [k, value] of Object.entries(attrs)) v.setAttribute(k, String(value));
        if (text != null) v.textContent = String(text);
        root.appendChild(v);
        return v;
    };
    const button = (parent, title, action, cls) => {
        const v = el(parent, "button", title, cls);
        v.type = "button";
        v.onclick = action;
        return v;
    };
    const clip = (x, a, b) => Math.min(b, Math.max(a, x));
    const timed = () => axis === "cpu" || axis === "gpu";
    const units = (x) => (timed() ? us(x) + " µs" : Number(x.toFixed(2)) + "");
    const length = () => right - left;
    const absolute = () => limit - base;
    const describe = (r) => r.label + " · " + bytes(r.bytes);
    const taskName = (id) => m.ids.get(id)?.label ?? "Pass " + id;
    const selection = () =>
        resource != null
            ? [...(m.users.get(resource) || [])]
            : chosen?.ids.length
              ? chosen.ids
              : active != null
                ? [active]
                : [];
    const tasksOf = (items) => [...new Set(items.flatMap((x) => x.ids))];
    const barText = (item) =>
        [
            item.label,
            item.row,
            item.mode,
            item.bytes == null ? null : bytes(item.bytes),
            units(item.start) + " – " + units(item.end),
            timed() ? units(item.end - item.start) : null,
        ]
            .filter(Boolean)
            .join(" · ");
    function note(parent, text, style = "muted") {
        return el(parent, "div", text, style);
    }
    function saveFile(name, mime, source) {
        const a = document.createElement("a"),
            url = URL.createObjectURL(new Blob([source], { type: mime }));
        a.href = url;
        a.download = name;
        document.body.appendChild(a);
        a.click();
        a.remove();
        setTimeout(() => URL.revokeObjectURL(url), 1000);
    }
    function center(items) {
        const [lo, hi] = items.reduce(([a, b], x) => [Math.min(a, x.start), Math.max(b, x.end)], [limit, base]);
        if (hi < lo || (lo >= left && hi <= right)) return;
        const n = Math.max(length(), (hi - lo) * 1.1);
        bounds((lo + hi - n) / 2, (lo + hi + n) / 2);
    }
    function bounds(a, b) {
        const min = Math.min(absolute(), timed() ? Math.max(1, absolute() / 5000) : 1);
        const n = clip(b - a, min, absolute());
        left = clip(a, base, limit - n);
        right = left + n;
    }
    function zoom(factor, at = (left + right) / 2) {
        bounds(at - (at - left) * factor, at + (right - at) * factor);
        paint();
    }
    function reset() {
        left = base;
        right = limit;
        range = null;
    }
    function changeAxis(name, keep = true) {
        if (!m?.rows[name]?.length) return;
        if (keep && axis) views.set(axis, { left, right, range });
        axis = name;
        chosen = null;
        base = 0;
        limit = timed() ? m.rows[axis].reduce((n, x) => Math.max(n, x.end), 1) : Math.max(1, m.passes.length);
        if (axis === "gpu" && m.timing) limit = Math.max(limit, m.timing.gpu_ns);
        if (axis === "cpu") base = m.rows.cpu.reduce((n, x) => Math.min(n, x.start), limit - 1);
        reset();
        if (keep && views.has(axis)) {
            const old = views.get(axis);
            bounds(old.left, old.right);
            range = old.range;
        }
        host.scrollTop = 0;
        paint();
        detail();
    }
    function pickTask(id, scroll = false) {
        if (!m?.ids.has(id)) return;
        active = id;
        resource = null;
        chosen = null;
        if (scroll) center(m.rows[axis].filter((v) => v.ids.includes(id)));
        if (graphInspect) graphInspect(id, false);
        paint();
        detail();
        if (scroll) reveal();
    }
    function pickResource(id, scroll = false) {
        if (!m?.images.has(id)) return;
        resource = id;
        chosen = null;
        if (scroll && axis !== "memory") changeAxis("memory");
        if (scroll) center(m.rows[axis].filter((v) => v.rid === id));
        paint();
        detail();
        if (scroll) reveal();
    }
    function reveal() {
        const bar = canvas.querySelector('[data-picked="true"]');
        if (!bar) return;
        const y = bar.getBBox().y;
        if (y < host.scrollTop || y + 25 > host.scrollTop + host.clientHeight)
            host.scrollTop = Math.max(0, y - host.clientHeight / 2);
    }
    function choose(item) {
        if (item.rid != null) {
            pickResource(item.rid);
            return;
        }
        chosen = item;
        resource = null;
        active = item.ids[0];
        if (!item.ids.length) isolated = false;
        if (active != null && graphInspect) graphInspect(active, false);
        paint();
        detail();
    }
    function passLinks(parent, title, ids) {
        const list = [...new Set(ids || [])].filter((id) => m.ids.has(id));
        if (!list.length) return;
        el(parent, "h4", title);
        const row = el(parent, "div", null, "tokens");
        for (const id of list) button(row, id + " · " + taskName(id), () => pickTask(id, true));
    }
    function showPreview(parent, rid) {
        for (const v of m.frame.previews || []) {
            if (v.resource !== rid || !m.ids.has(v.after) || taskName(v.after) !== v.pass) continue;
            button(parent, "Inspect pixels or bytes after " + v.pass, () => {
                currentPreview = v.download;
                previews(m.frame);
                $("previews").scrollIntoView({ block: "center" });
            });
        }
    }
    function historyFor(r) {
        if (frames.length < 2) return;
        const points = resourceSeries(frames, m, r.id);
        const present = points.filter((v) => !v.missing);
        const peak = present.reduce((n, v) => Math.max(n, v.bytes), 0);
        const current = +scrub.value;
        el(info, "h4", "Resource history · " + present.length + "/" + points.length + " frames");
        const bars = el(info, "div", null, "resource-history");
        const display = note(info, "");
        const summary = "Peak " + bytes(peak) + " · matched by graph and name #" + points[0].occurrence;
        display.textContent = summary;
        for (const v of points) {
            const source = sources.get(frames[v.index]);
            const title = (source ? source + " · " : "") + "Frame " + v.frame + " · " +
                (v.missing ? "No matching " + v.missing :
                    bytes(v.bytes) + " · " + (v.slot == null ? "External" : "Slot " + v.slot) +
                    " · Pass " + v.first + "–" + v.last);
            const bar = button(bars, "", () => {
                scrub.value = v.index;
                show(v.graph);
                pickResource(v.id, true);
                info.querySelector('[aria-current="true"]')?.focus({ preventScroll: true });
            });
            bar.title = title;
            bar.setAttribute("aria-label", title);
            bar.disabled = !!v.missing;
            bar.style.setProperty("--fill", Math.max(5, (100 * (v.bytes || 0)) / (peak || 1)) + "%");
            if (v.index === current) bar.setAttribute("aria-current", "true");
            bar.onpointerenter = bar.onfocus = () => (display.textContent = title);
            bar.onpointerleave = bar.onblur = () => (display.textContent = summary);
        }
        const here = bars.children[current];
        if (here) bars.scrollLeft = here.offsetLeft - (bars.clientWidth - here.offsetWidth) / 2;
    }
    function detail() {
        info.replaceChildren();
        const r = m.images.get(resource),
            t = m.ids.get(active),
            item = chosen;
        if (r) {
            note(
                info,
                r.imported ? "Imported resource" : r.exported ? "Exported resource" : "Transient resource",
                "eyebrow",
            );
            el(info, "h3", r.label);
            note(
                info,
                bytes(r.bytes) +
                    " · " +
                    (r.slot == null ? "External" : "Slot " + r.slot) +
                    " · Pass " +
                    r.first +
                    "–" +
                    r.last,
            );
            note(info, r.kind);
            historyFor(r);
            showPreview(info, r.id);
            const uses = el(info, "div", null, "access-list");
            for (const id of m.users.get(r.id) || []) {
                const pass = m.ids.get(id);
                for (const u of pass.uses.filter((u) => u.resource === r.id)) {
                    const entry = button(uses, pass.label, () => pickTask(id, true));
                    el(entry, "small", u.access + "  [" + u.start + ", " + u.end + ")");
                }
            }
            const neighbors = m.owners.get(r.slot);
            if (neighbors?.size > 1) {
                el(info, "h4", "Other owners of slot " + r.slot);
                for (const id of neighbors)
                    if (id !== r.id) button(info, describe(m.images.get(id)), () => pickResource(id, true));
            }
            const physical = m.heap?.slots.find((v) => v.slot === r.slot);
            if (physical) {
                note(info, "Heap " + physical.heap + " · " + bytes(physical.bytes) + " at " + bytes(physical.offset));
                if (physical.initialize?.length)
                    note(
                        info,
                        "Activation clears " +
                            physical.initialize.map(([a, b]) => "[" + a + ", " + b + ")").join(" "),
                    );
                for (const sw of m.heap.switches.filter((e) => e.from === r.slot || e.to === r.slot)) {
                    const name = (sw.split ? "Split" : "Immediate") + " · " + sw.from + " → " + sw.to;
                    passLinks(info, name, [m.passes[sw.release].id, m.passes[sw.acquire].id]);
                }
            }
            for (const v of m.queue?.private_views || []) {
                if (v.resource !== r.id) continue;
                const parts = (v.ranges || [[v.start, v.end]]).map(([a, b]) => "[" + a + ", " + b + ")");
                note(
                    info,
                    "Private view " +
                        parts.join(" ") +
                        " · " +
                        bytes(v.bytes) +
                        (v.slot != null ? " · Queue slot " + v.slot : "") +
                        (v.recycled ? (v.full_overwrite ? " · Reused, full overwrite" : " · Reused, cleared") : "") +
                        (v.snapshot ? " · Snapshot" : "") +
                        (v.writeback ? " · Write-back" : ""),
                );
            }
            return;
        }
        if (item) {
            note(info, item.mode || item.row, "eyebrow");
            el(info, "h3", item.label);
            note(
                info,
                units(item.start) + " – " + units(item.end) + (timed() ? " · " + units(item.end - item.start) : ""),
            );
            if (item.physical) {
                note(info, item.physical + " offset " + bytes(item.offset) + " · " + bytes(item.bytes));
                for (const id of m.owners.get(item.slot) || [])
                    button(info, describe(m.images.get(id)), () => pickResource(id, true));
            }
            if (item.ids.length > 1) passLinks(info, "Logical passes in this group", item.ids);
            if (!t) {
                note(info, "No verified pass link in this graph.");
                return;
            }
        }
        if (!t) {
            note(info, "Selection", "eyebrow");
            el(info, "h3", "Select an interval");
            note(info, "Choose a command, pass or texture to inspect its dependencies and lifetime.");
            return;
        }
        if (!item) {
            note(info, "Pass " + t.id + " · " + t.queue, "eyebrow");
            el(info, "h3", t.label);
        }
        note(info, t.pipe + " · Wave " + t.wave + (t.recorded ? " · Pre-recorded" : ""));
        const group = m.gpuTimes.get(t.id);
        if (group)
            note(
                info,
                "GPU " +
                    (group.v.passes.length > 1 ? "group " + (group.i + 1) + " · " : "") +
                    commandTime(group.v) +
                    " µs",
                "good",
            );
        else if (t.gpu_ns != null) note(info, "GPU " + us(t.gpu_ns) + " µs", "good");
        const cpu = m.rows.cpu.filter((s) => s.ids.includes(t.id));
        if (cpu.length) {
            const total = traceMeasure(cpu, 0, Number.MAX_SAFE_INTEGER);
            const btn = button(info, "CPU intervals · " + us(total.busy) + " µs", () => {
                changeAxis("cpu");
                center(cpu);
                paint();
                reveal();
            });
            btn.title = "Union of linked preparation and recording spans, including shared groups";
        }
        note(info, "Read " + bytes(t.read_bytes) + " · Write " + bytes(t.write_bytes));
        passLinks(info, "Waits for", t.waits);
        passLinks(
            info,
            "Inputs",
            t.dependencies.filter((id) => !t.waits.includes(id)),
        );
        if (m.queue?.terminal_producers?.includes(t.id)) note(info, "Published at submission end", "good");
        passLinks(info, "Consumers", m.consumers.get(t.id));
        for (const edge of m.edges.filter((e) => e.source === t.id || e.target === t.id)) {
            if (edge.kind === "Queue wait") continue;
            const neighbor = edge.source === t.id ? edge.target : edge.source;
            if (m.ids.has(neighbor))
                button(
                    info,
                    edge.kind + " · " + edge.source + " → " + edge.target,
                    () => pickTask(neighbor, true),
                    "edge-link",
                );
        }
        const list = t.uses.filter((u) => m.images.get(u.resource)?.bytes > 0);
        if (list.length) {
            el(info, "h4", "Resource ranges");
            const box = el(info, "div", null, "access-list");
            for (const u of list) {
                const img = m.images.get(u.resource);
                const chip = button(box, img.label, () => pickResource(u.resource, true));
                el(chip, "small", u.access + "  [" + u.start + ", " + u.end + ")");
                showPreview(info, u.resource);
            }
        }
        if (t.causes.length) details(info, "Dependency causes", t.causes);
        if (t.transitions.length) details(info, "Transitions", t.transitions);
        button(info, "Show in dependency map", () => {
            if (graphInspect) graphInspect(t.id, true);
            $("map").scrollIntoView({ block: "center" });
        });
    }

    function summarize() {
        const [lo, hi] = range || [left, right],
            target = $("range-info");
        target.replaceChildren();
        $("zoom-selection").disabled = $("clear-range").disabled = !range;
        const chip = (k, v) => {
            const a = el(target, "span");
            el(a, "small", k);
            el(a, "strong", v);
        };
        const tally = traceMeasure(shown, lo, hi);
        chip(range ? "Selection" : "Visible", units(hi - lo) + (timed() ? "" : " passes"));
        if (timed()) {
            chip("Intervals", tally.count);
            chip("Covered", units(tally.busy));
            chip("Gaps", units(tally.idle));
            chip(axis === "gpu" ? "Queue overlap" : "Parallel work", units(Math.max(0, tally.laneTime - tally.busy)));
        } else {
            const tasks = new Set(tally.tasks);
            const active = m.passes.filter((p, i) => i < hi && i + 1 > lo && tasks.has(p.id));
            if (axis === "memory") {
                const events = [];
                for (const v of shown)
                    if (
                        !v.physical &&
                        v.rid != null &&
                        v.end > lo &&
                        v.start < hi &&
                        !m.images.get(v.rid)?.imported
                    ) {
                        events.push([Math.max(v.start, lo), v.bytes], [Math.min(v.end, hi), -v.bytes]);
                    }
                events.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
                let live = 0,
                    peak = 0;
                for (const [, delta] of events) {
                    live += delta;
                    peak = Math.max(peak, live);
                }
                chip("Peak live", bytes(peak));
                if (m.heap)
                    chip(
                        "Heap savings",
                        bytes(m.heap.before - m.heap.after + m.heap.buffer_before - m.heap.buffer_after),
                    );
                if (m.queue?.independent) chip("Queue scratch", bytes(m.queue.staging_bytes));
            } else {
                chip("Reads", bytes(active.reduce((n, t) => n + t.read_bytes, 0)));
                chip("Writes", bytes(active.reduce((n, t) => n + t.write_bytes, 0)));
            }
            chip(
                "Waits",
                active.reduce((n, t) => n + t.waits.length, 0),
            );
            chip(
                "Transitions",
                active.reduce((n, t) => n + t.transitions.length, 0),
            );
        }
        const box = $("band");
        if (box) {
            const l = clip(px(lo), gutter, width),
                r = clip(px(hi), gutter, width);
            box.setAttribute("x", l);
            box.setAttribute("width", range ? Math.max(0, r - l) : 0);
        }
    }
    const px = (x) => gutter + ((x - left) * (width - gutter)) / length();
    const timeAt = (x) => left + clip((x - gutter) / (width - gutter), 0, 1) * length();
    const localX = (e) => e.clientX - canvas.getBoundingClientRect().left;
    const fitLabel = (s, w) =>
        s.length * 6.7 < w ? s : w > 22 ? s.slice(0, Math.max(1, Math.floor(w / 7) - 1)) + "…" : "";
    function paint() {
        if (!m || !axis || !host.clientWidth) return;
        const picks = new Set(selection()),
            chain = isolated ? m.connected(picks) : null;
        const tests = (v) =>
            match(v.label) ||
            match(v.row) ||
            match(v.mode || "") ||
            v.ids.some((id) => {
                const task = m.ids.get(id);
                return (
                    task && (match(task.label) || task.uses.some((u) => match(m.images.get(u.resource)?.label || "")))
                );
            });
        shown = m.rows[axis].filter((v) => (!chain || v.ids.some((id) => chain.has(id))) && tests(v));
        const lanes = new Map();
        for (const v of shown) {
            if (!lanes.has(v.row)) lanes.set(v.row, { ends: [], bars: [], label: v.row });
            const lane = lanes.get(v.row);
            let depth = lane.ends.findIndex((end) => end <= v.start);
            if (depth < 0) depth = lane.ends.length;
            lane.ends[depth] = v.end;
            lane.bars.push([v, depth]);
        }
        let height = axis === "memory" ? 68 : 0;
        for (const lane of lanes.values()) {
            lane.y = height;
            lane.h = lane.ends.length * 26 + 14;
            height += lane.h;
        }
        height = Math.max(94, height);
        const head = $("track-head");
        head.replaceChildren();
        note(
            head,
            axis === "memory"
                ? "Memory ownership · pass positions"
                : axis === "order"
                  ? "Submission order · zero-based positions"
                  : axis === "cpu"
                    ? "CPU · µs since capture start"
                    : m.timing
                      ? "GPU · submission " + m.timing.timing_id + " · µs"
                      : "GPU · frame timestamps · µs",
            "axis-label",
        );
        if (axis === "gpu" && !m.timing && shown.length && !shown.some((v) => v.ids.length)) {
            const target = m.frame.graphs.findIndex(
                (g) => g.scope === "frame attachments" && g.plan.tasks.some((t) => t.gpu_ns != null),
            );
            if (target >= 0)
                button(head, "Open measured graph", () => {
                    pick.selectedIndex = target;
                    show();
                });
            else note(head, "No verified pass match");
        }
        const splits = m.edges.filter((e) => e.kind.startsWith("Split")).length;
        note(head, shown.length + " intervals · " + splits + (splits === 1 ? " split barrier" : " split barriers"));
        const legend = $("explore-legend");
        legend.replaceChildren();
        const swatch = (s, c) => {
            const x = el(legend, "span", s);
            x.style.setProperty("--swatch", c);
        };
        if (axis === "memory") {
            swatch("Logical lifetime", palette.draw);
            swatch("Native heap", palette.heap);
            if (m.queue?.independent) swatch("Queue use", palette.setup);
            if (m.heap?.switches.length) swatch("Ownership change", palette.wait);
        } else {
            swatch("Graphics", palette.draw);
            swatch("Compute", palette.compute);
            if (shown.some((e) => e.tone === "copy")) swatch("Copy", palette.copy);
            if (m.edges.some((e) => e.kind === "Queue wait")) swatch("Queue wait", palette.wait);
            if (splits) swatch("Split barrier", palette.heap);
        }
        if (axis === "gpu" && m.timing?.command_error)
            note(head, "Command timestamps rejected · " + m.timing.command_error, "warn");
        for (const btn of document.querySelectorAll("[data-axis]")) {
            const key = btn.dataset.axis;
            btn.disabled = !m.rows[key].length;
            btn.setAttribute("aria-pressed", String(key === axis));
            btn.title = btn.disabled ? "No matching observations for this graph" : "";
        }
        $("isolate").disabled = !picks.size;
        $("isolate").setAttribute("aria-pressed", String(isolated));
        $("zoom-out").disabled = $("pan").disabled = length() >= absolute() - 0.0001;
        $("zoom-in").disabled =
            length() <= Math.min(absolute(), timed() ? Math.max(1, absolute() / 5000) : 1) + 0.0001;
        $("zoom-level").textContent = (absolute() / length()).toFixed(1) + "×";
        $("pan").value = $("pan").disabled ? 0 : Math.round(((left - base) / (absolute() - length())) * 10000);
        canvas.replaceChildren();
        const ruler = $("ruler");
        ruler.replaceChildren();
        const axisBar = svg(ruler, "svg", { width: "100%", height: 31 });
        canvas.setAttribute("height", height);
        canvas.setAttribute("width", "100%");
        width = Math.max(20, host.clientWidth);
        gutter = Math.min(width * 0.32, width < 560 ? 100 : 147);
        renderTraceSvg({
            canvas,
            axisBar,
            width,
            height,
            gutter,
            axis,
            lanes,
            shown,
            left,
            right,
            selection: { resource, chosen, picks },
            model: m,
            svg,
            clip,
            px,
            barText,
            fitLabel,
            palette,
        });
        summarize();
    }

    function differences() {
        const panel = $("diff-panel"),
            root = $("diff-body");
        panel.hidden = !b?.p || !m?.p;
        root.replaceChildren();
        if (panel.hidden) return;
        const deltas = traceDiff(m, b).filter((x) => match(x.label) || x.deltas.some(match));
        const signed = (n, fmt) => (n === null ? "—" : n === 0 ? "0" : (n > 0 ? "+" : "−") + fmt(Math.abs(n)));
        $("diff-summary").textContent =
            " · " +
            deltas.length +
            " changed · allocation " +
            signed(m.p.allocated_bytes - b.p.allocated_bytes, bytes) +
            " · peak " +
            signed(m.p.metrics.peak_live_bytes - b.p.metrics.peak_live_bytes, bytes);
        if (!deltas.length) {
            note(root, "No differences in the matching graph.");
            return;
        }
        note(
            root,
            "Matched by graph, name and occurrence. Traffic is logical for passes. Duration changes require individual timestamps in both captures.",
        );
        const row = table(root, ["Item", "Kind", "Change", "Traffic / size", "GPU Δ µs"], true);
        for (const v of deltas) {
            const c = row([
                "",
                v.kind === "passes" ? "Pass" : "Resource",
                v.deltas.join(" · ") || "Measured cost",
                signed(v.delta, bytes),
                signed(v.time, us),
            ]);
            const label = v.label + " #" + v.n;
            if (v.current == null) c[0].textContent = label;
            else
                button(c[0], label, () => {
                    if (v.kind === "passes") pickTask(v.current, true);
                    else pickResource(v.current, true);
                    $("explore").scrollIntoView({ block: "center" });
                });
            c[4].className = v.time > 0 ? "warn" : v.time < 0 ? "good" : "muted";
        }
    }
    function readout() {
        const [start, end] = range || [left, right];
        const intervals = shown.filter((v) => v.end > start && v.start < end);
        const passes = tasksOf(intervals);
        const used = new Set(
            intervals.flatMap((v) =>
                v.rid != null ? [v.rid] : v.ids.flatMap((id) => m.ids.get(id)?.uses.map((u) => u.resource) || []),
            ),
        );
        return {
            format: "xrack.selection.v1",
            frame: m.frame.id,
            graph: m.graph?.scope,
            plan_key: m.p?.plan_key,
            timing_id: m.p?.timing_id,
            axis,
            units: timed() ? "ns" : "pass index",
            range: [start, end],
            search: $("search").value,
            focus: active,
            resource,
            resource_history: resource == null ? undefined : resourceSeries(frames, m, resource),
            isolated,
            intervals,
            coverage: timed() ? traceMeasure(intervals, start, end) : null,
            tasks: passes.map((id) => m.ids.get(id)),
            resources: m.resources.filter((r) => used.has(r.id)),
            edges: m.edges.filter((e) => passes.includes(e.source) || passes.includes(e.target)),
        };
    }
    function bookmark() {
        const record = {
            index: +scrub.value,
            graph: +pick.value,
            axis,
            left,
            right,
            range: range?.slice(),
            active,
            resource,
            isolated,
            search: $("search").value,
            base: baseline.value,
        };
        const row = $("bookmarks");
        row.hidden = false;
        const group = el(row, "div", null, "bookmark");
        const name = resource != null ? m.images.get(resource)?.label : active != null ? taskName(active) : axis;
        const target = button(
            group,
            "F" +
                m.frame.id +
                " · " +
                name +
                " · " +
                units((range || [left, right])[1] - (range || [left, right])[0]),
            () => {
                baseline.value = record.base;
                scrub.value = record.index;
                $("search").value = record.search;
                show(record.graph);
                isolated = record.isolated;
                resource = record.resource;
                active = record.active;
                if (active != null && graphInspect) graphInspect(active, false);
                changeAxis(record.axis, false);
                bounds(record.left, record.right);
                range = record.range?.slice() || null;
                paint();
                detail();
                reveal();
            },
        );
        target.title = axis.toUpperCase() + " · " + (m.graph?.scope || "Frame");
        const remove = button(group, "×", () => {
            group.remove();
            row.hidden = !row.children.length;
        });
        remove.setAttribute("aria-label", "Remove " + target.textContent);
    }
    function rangeFrom(a, b) {
        let lo = Math.min(a, b),
            hi = Math.max(a, b);
        lo = Math.floor(lo);
        hi = Math.ceil(hi);
        range = hi > lo ? [clip(lo, base, limit), clip(hi, base, limit)] : null;
        summarize();
    }
    function clearHover() {
        $("tooltip").hidden = true;
        $("cursor-line")?.setAttribute("visibility", "hidden");
    }
    function beginGesture(e) {
        clearHover();
        if (e.button !== 0 || drag) return;
        const x = localX(e),
            target = e.target.closest("[data-index]");
        if (x < gutter && !target) return;
        drag = {
            x,
            anchor: timeAt(x),
            left,
            right,
            pointer: e.pointerId,
            pan: e.shiftKey,
            bar: target && canvas.entries.get(+target.dataset.index),
        };
        canvas.setPointerCapture(e.pointerId);
        canvas.focus({ preventScroll: true });
    }
    function move(e) {
        const x = localX(e);
        if (drag) {
            if (drag.pointer !== e.pointerId) return;
            if (!drag.moved && Math.abs(drag.x - x) < 4) return;
            drag.moved = true;
            if (drag.pan) {
                const delta = ((drag.x - x) * (drag.right - drag.left)) / (width - gutter);
                bounds(drag.left + delta, drag.right + delta);
                paint();
            } else rangeFrom(drag.anchor, timeAt(x));
            return;
        }
        if (x < gutter) {
            clearHover();
            return;
        }
        const line = $("cursor-line");
        if (!line) return;
        line.setAttribute("visibility", "visible");
        line.setAttribute("x1", x);
        line.setAttribute("x2", x);
        const target = e.target.closest("[data-index]"),
            bar = target && canvas.entries.get(+target.dataset.index);
        const tip = $("tooltip");
        tip.textContent = bar ? barText(bar) : units(timeAt(x));
        tip.hidden = false;
        tip.style.left = Math.max(4, Math.min(e.clientX + 14, innerWidth - tip.offsetWidth - 8)) + "px";
        tip.style.top = Math.max(4, Math.min(e.clientY + 14, innerHeight - tip.offsetHeight - 8)) + "px";
    }
    function endGesture(e) {
        if (!drag || e.pointerId !== drag.pointer) return;
        if (e.type === "pointerup") move(e);
        const last = drag;
        drag = null;
        if (canvas.hasPointerCapture(e.pointerId)) canvas.releasePointerCapture(e.pointerId);
        if (e.type === "pointerup" && !last.moved) {
            if (last.bar) choose(last.bar);
            else {
                range = null;
                summarize();
            }
        }
    }
    canvas.addEventListener("pointerdown", beginGesture);
    canvas.addEventListener("pointermove", move);
    for (const key of ["pointerup", "pointercancel", "lostpointercapture"]) canvas.addEventListener(key, endGesture);
    canvas.addEventListener("pointerleave", clearHover);
    canvas.addEventListener(
        "wheel",
        (e) => {
            if (!(e.ctrlKey || e.metaKey)) return;
            e.preventDefault();
            zoom(e.deltaY < 0 ? 0.74 : 1 / 0.74, timeAt(localX(e)));
        },
        { passive: false },
    );
    canvas.onkeydown = (e) => {
        if (e.ctrlKey || e.metaKey || e.altKey) return;
        const item = e.target.closest("[data-index]");
        if ((e.key === "Enter" || e.key === " ") && item) {
            choose(canvas.entries.get(+item.dataset.index));
            canvas.focus({ preventScroll: true });
        } else if (e.key === "+" || e.key === "=") zoom(0.5);
        else if (e.key === "-") zoom(2);
        else if (e.key === "Home") {
            reset();
            paint();
        } else if (e.key === "Escape") {
            isolated = false;
            range = null;
            paint();
        } else if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
            const delta = length() * (e.key === "ArrowLeft" ? -0.15 : 0.15);
            bounds(left + delta, right + delta);
            paint();
        } else return;
        e.stopPropagation();
        e.preventDefault();
    };
    for (const btn of document.querySelectorAll("[data-axis]")) btn.onclick = () => changeAxis(btn.dataset.axis);
    $("fit").onclick = () => {
        reset();
        paint();
    };
    $("zoom-in").onclick = () => zoom(0.5);
    $("zoom-out").onclick = () => zoom(2);
    $("clear-range").onclick = () => {
        range = null;
        summarize();
    };
    $("zoom-selection").onclick = () => {
        if (range) {
            bounds(...range);
            paint();
        }
    };
    $("pan").oninput = (e) => {
        const a = base + (Number(e.target.value) / 10000) * (absolute() - length());
        bounds(a, a + length());
        paint();
    };
    $("isolate").onclick = () => {
        isolated = !isolated;
        paint();
    };
    $("mark").onclick = bookmark;
    $("save-range").onclick = () =>
        saveFile("xrack-range-" + m.frame.id + ".json", "application/json", JSON.stringify(readout(), null, 2));
    $("save-svg").onclick = () => {
        const pic = document.createElementNS(ns, "svg");
        pic.setAttribute("width", width);
        pic.setAttribute("height", +canvas.getAttribute("height") + 31);
        const ruler = $("ruler").firstChild.cloneNode(true),
            body = canvas.cloneNode(true);
        body.setAttribute("y", "31");
        body.setAttribute("width", width);
        body.querySelector("#cursor-line")?.remove();
        pic.append(ruler, body);
        saveFile(
            "xrack-" + axis + "-" + m.frame.id + ".svg",
            "image/svg+xml",
            new XMLSerializer().serializeToString(pic),
        );
    };
    function refresh(frame, baselineFrame, predicate) {
        const graph = frame.graphs[+pick.value];
        const changed = frame !== m?.frame || graph !== m?.graph;
        const last = active != null ? m?.ids.get(active) : null;
        const previousResource = resource == null ? null : m?.images.get(resource);
        const old = m;
        m = traceModel(frame, +pick.value);
        match = predicate;
        const other = relatedGraph(frame, baselineFrame, +pick.value);
        b = other < 0 ? null : traceModel(baselineFrame, other);
        const keys = Object.keys(m.rows).filter((k) => m.rows[k].length);
        $("explore").hidden = !keys.length;
        for (const id of ["save-range", "save-svg"]) $(id).disabled = !keys.length;
        differences();
        if (!keys.length) {
            axis = null;
            return;
        }
        if (changed) {
            views.clear();
            chosen = null;
            resource = null;
            isolated = false;
            active = undefined;
            if (old?.graph && graph && relatedGraph(old.frame, frame, old.index) === m.index) {
                if (last) {
                    const at = old.passes.filter((t) => t.label === last.label).indexOf(last);
                    active = m.passes.filter((t) => t.label === last.label)[at]?.id;
                }
                if (previousResource) resource = resourceSeries([frame], old, previousResource.id)[0].id;
            }
            const linkedCPU = m.rows.cpu.filter((x) => x.ids.length);
            const preferred =
                m.timing?.commands?.length || m.rows.gpu.some((s) => s.ids.length)
                    ? "gpu"
                    : linkedCPU.length
                      ? "cpu"
                      : m.heap?.slots.length
                        ? "memory"
                        : m.rows.order.length
                          ? "order"
                          : m.rows.gpu.length
                            ? "gpu"
                            : keys[0];
            active ??=
                m.passes.find((t) => t.waits.length)?.id ??
                (linkedCPU.length && preferred === "cpu" ? linkedCPU[0].ids[0] : null) ??
                m.passes.find((t) => t.uses.some((u) => m.images.get(u.resource)?.bytes))?.id;
            const keepAxis = old?.graph?.scope === graph?.scope && keys.includes(axis);
            changeAxis(keepAxis ? axis : preferred, false);
        } else {
            paint();
            detail();
        }
    }
    new ResizeObserver(() => {
        if (host.clientWidth > 0 && Math.abs(host.clientWidth - width) > 0.5) paint();
    }).observe(host);
    return { refresh, pass: pickTask, resource: pickResource };
}

const sources = new WeakMap();
function setupFrames(current = frames.length - 1, reference = -1) {
    $("page").classList.toggle("one", frames.length <= 1);
    baseline.replaceChildren();
    $("strip").replaceChildren();
    const valid = frames
        .filter((f) => f.gpu?.elapsed_ns > 0)
        .map((f) => f.gpu.elapsed_ns)
        .sort((a, b) => a - b);
    const queueCount = frames.reduce((n, f) => n + f.events.filter((v) => v.type === "queues").length, 0);
    const quantile = (q) => valid[Math.max(0, Math.ceil(valid.length * q) - 1)];
    $("summary").textContent =
        (frames.length === 1 ? "Single frame" : frames.length + " frames") +
        (valid.length
            ? " · " + valid.length + " timed · P50 " + us(quantile(0.5)) + " µs · P95 " + us(quantile(0.95)) + " µs"
            : queueCount
              ? " · " + queueCount + (queueCount === 1 ? " queue sample" : " queue samples")
              : " · GPU timings unavailable");
    scrub.max = Math.max(0, frames.length - 1);
    scrub.value = Math.max(0, current);
    el(baseline, "option", "Previous frame").value = "-1";
    maximum = quantile(1);
    strips = frames.map((f, i) => {
        const name = (sources.get(f) ?? "Frame") + " " + f.id;
        el(baseline, "option", name).value = i;
        const v = el($("strip"), "button");
        v.style.height = (maximum && f.gpu ? Math.max(8, (100 * f.gpu.elapsed_ns) / maximum) : 24) + "%";
        v.title = name + " · " + us(f.gpu?.elapsed_ns) + " µs";
        v.setAttribute("aria-label", v.title);
        v.onclick = () => {
            scrub.value = i;
            show();
        };
        return v;
    });
    baseline.value = String(reference);
    $("slow").disabled = !maximum;
}
function readFrames(obj) {
    const list =
        obj?.format === "xrack.history.v4" ? obj.frames : obj?.format === "xrack.rdg.v4" ? [{ ...obj, id: 1 }] : null;
    if (!Array.isArray(list) || !list.length) throw Error("Expected XRack v4 JSON");
    const fields = (v, names) => names.every((k) => Array.isArray(v?.[k]));
    const interval = (s, e) => Number.isSafeInteger(s) && Number.isSafeInteger(e) && s >= 0 && e >= s;
    for (const f of list) {
        if (
            !fields(f, ["timeline", "graphs", "events", "samples", "issues", "feedback", "previews"]) ||
            !Number.isSafeInteger(f.id)
        )
            throw Error("Incomplete XRack frame");
        for (const g of f.graphs) {
            const p = g.plan;
            if (typeof g.scope !== "string" || !fields(p, ["tasks", "resources", "culled"]) || !p.metrics?.path)
                throw Error("Missing execution plan");
            const ids = new Set(),
                rs = new Set();
            for (const r of p.resources) {
                if (
                    typeof r.label !== "string" ||
                    rs.has(r.id) ||
                    !Number.isSafeInteger(r.id) ||
                    !interval(r.first, r.last) ||
                    r.first >= p.tasks.length ||
                    r.last > p.tasks.length ||
                    (r.last === p.tasks.length && !r.exported)
                )
                    throw Error("Invalid resource lifetime");
                rs.add(r.id);
            }
            for (const t of p.tasks) {
                if (
                    typeof t.label !== "string" ||
                    ids.has(t.id) ||
                    !Number.isSafeInteger(t.id) ||
                    !fields(t, ["uses", "dependencies", "waits", "transitions", "causes", "discard"]) ||
                    t.dependencies.some((id) => !ids.has(id)) ||
                    t.uses.some((u) => !rs.has(u.resource) || !interval(u.start, u.end))
                )
                    throw Error("Invalid pass dependencies or resource ranges");
                ids.add(t.id);
            }
        }
        for (const p of f.previews) {
            if (
                typeof p.hex !== "string" ||
                p.hex.length % 2 !== 0 ||
                !/^[0-9a-f]*$/i.test(p.hex) ||
                (p.kind !== "buffer" &&
                    (!Number.isSafeInteger(p.width) ||
                        !Number.isSafeInteger(p.height) ||
                        p.width < 1 ||
                        p.height < 1 ||
                        p.width * p.height > p.hex.length / 2))
            )
                throw Error("Invalid preview");
        }
        for (const v of f.timeline) if (!interval(v.start_ns, v.end_ns)) throw Error("Invalid GPU time");
    }
    return list;
}
async function addFiles(files) {
    if (!files.length) return;
    const count = frames.length,
        current = +scrub.value,
        prior = +baseline.value;
    const status = $("file-status");
    status.textContent = "Reading capture…";
    try {
        const next = [];
        for (const file of files) {
            const group = readFrames(JSON.parse(await file.text()));
            for (const f of group) {
                sources.set(f, file.name);
                next.push(f);
            }
        }
        for (const f of next) frames.push(f);
        setupFrames(frames.length - 1, count ? current : -1);
        show();
        status.textContent = "Added " + next.length + (next.length === 1 ? " frame" : " frames");
        status.className = "good";
    } catch (err) {
        frames.length = count;
        setupFrames(current, prior);
        show();
        status.textContent = "Capture rejected · " + err.message;
        status.className = "bad";
    }
}
function installTraceFiles() {
    $("load-json").onclick = () => $("file-json").click();
    $("file-json").onchange = (e) => {
        addFiles([...e.target.files]);
        e.target.value = "";
    };
    document.addEventListener("dragover", (e) => {
        if (e.dataTransfer.types.includes("Files")) e.preventDefault();
    });
    document.addEventListener("drop", (e) => {
        if (e.dataTransfer.files.length) {
            e.preventDefault();
            addFiles([...e.dataTransfer.files]);
        }
    });
}
if (typeof module === "object" && module.exports)
    module.exports = { traceModel, traceMeasure, traceDiff, readFrames, relatedGraph, resourceSeries, liveProfile };
