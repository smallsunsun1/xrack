"use strict";
const assert = require("node:assert/strict");
const { test } = require("node:test");
const { traceModel, traceMeasure, traceDiff, readFrames, relatedGraph, resourceSeries, liveProfile } = require("./explorer.js");

function frame() {
    const pass = (id, deps = []) => ({
        id,
        label: "Bloom",
        pipe: "Graphics",
        queue: "Primary",
        uses: [{ resource: 1, access: "Color", start: 0, end: 1 }],
        waits: [],
        transitions: [],
        causes: [],
        discard: [],
        dependencies: deps,
        wave: id,
        gpu_ns: null,
        read_bytes: 0,
        write_bytes: 64,
    });
    const resources = [{ id: 1, label: "<em>glow</em>", slot: 0, first: 0, last: 3, exported: true, bytes: 64 }];
    const plan = {
        tasks: [pass(3), pass(7, [3]), pass(9)],
        metrics: { path: { tasks: [] } },
        plan_key: "test",
        timing_id: 12,
        resources,
        culled: [],
    };
    return {
        format: "xrack.rdg.v4",
        graphs: [{ scope: "queue submission", plan }],
        timeline: [],
        events: [
            {
                type: "queues",
                timing_id: 12,
                commands: [
                    {
                        queue: "Primary",
                        pipe: "Graphics",
                        start_ns: 200,
                        end_ns: 600,
                        passes: [3, 7],
                        labels: ["Bloom", "Bloom"],
                    },
                    { queue: "Compute", pipe: "Compute", start_ns: 400, end_ns: 900, passes: [9], labels: ["Bloom"] },
                ],
                intervals: [{ compute: [300, 900], graphics: [100, 700], join: [700, 950] }],
            },
        ],
        samples: [],
        issues: [],
        feedback: [],
        previews: [],
    };
}

test("queue windows, shared timing groups and partially selected work", () => {
    const model = traceModel(frame(), 0);
    assert.equal(model.rows.gpu.length, 5);
    const v = traceMeasure(model.rows.gpu, 350, 800);
    assert.deepEqual(v, { count: 2, busy: 450, sum: 650, laneTime: 650, idle: 0, tasks: [3, 7, 9] });
    assert.equal(traceMeasure(model.rows.gpu, 0, 1000).idle, 300);
    assert.deepEqual([...model.connected([7])], [7, 3]);
    assert.equal(model.gpuTimes.get(3).v, model.gpuTimes.get(7).v);
    assert.equal(model.images.get(1).label, "<em>glow</em>");
});
test("the CPU timestamp domain never uses GPU or unanchored group timestamps", () => {
    const a = frame();
    const e = {
        type: "recording",
        plan_key: "test",
        mode: "window scene",
        offset_ns: 5000,
        spans: [
            { worker: 0, thread_id: "T1", start_ns: 0, end_ns: 500, tasks: [3, 7] },
            { worker: 1, thread_id: "T2", start_ns: 100, end_ns: 300, tasks: [9] },
        ],
    };
    a.events.push(e, { ...e, offset_ns: null }, { ...e, offset_ns: 5100, plan_key: "other" });
    const m = traceModel(a, 0);
    assert.equal(m.rows.cpu.length, 4);
    assert.deepEqual(m.rows.cpu[0].ids, [3, 7]);
    const cpu = traceMeasure(m.rows.cpu, 5000, 5600);
    assert.equal(cpu.busy, 600);
    assert.equal(cpu.laneTime, 900);
    assert.equal(cpu.sum, 1400);
    assert.deepEqual(cpu.tasks, [3, 7, 9]);
});
test("slot names and native backing ranges do not double-count peak memory", () => {
    const a = frame();
    a.events.push({
        type: "heap",
        plan_key: "test",
        switches: [],
        slots: [{ slot: 0, heap: 1, bytes: 256, first: 0, last: 2 }],
    });
    const m = traceModel(a, 0),
        rows = m.rows.memory;
    assert.equal(rows.length, 2);
    assert.deepEqual(liveProfile(rows, m.passes.length), [64, 64, 64]);
    assert.deepEqual(
        liveProfile([...rows, { row: "Imported", rid: 8, start: 1, end: 2, bytes: 512 }], 3),
        [64, 64, 64],
    );
});
test("resource history follows graph and label occurrences across missing frames and resizes", () => {
    const make = (id, bytes) => {
        const f = frame();
        f.id = id;
        const g = structuredClone(f.graphs[0]);
        g.plan.resources.push({ ...g.plan.resources[0], id: 11 + id, bytes, slot: id });
        f.graphs.push(g);
        return f;
    };
    const a = make(1, 512), b = make(2, 1024), c = make(3, 2048), d = make(4, 4096);
    b.graphs[1].plan.resources.pop();
    c.graphs.pop();
    d.graphs.unshift({ ...structuredClone(a.graphs[1]), scope: "other" });
    d.graphs.push(structuredClone(a.graphs[1]));
    const m = traceModel(a, 1);
    const points = resourceSeries([a, b, c, d], m, 12);
    assert.deepEqual(
        points.map((v) => [v.frame, v.graph, v.id, v.bytes, v.slot, v.missing]),
        [
            [1, 1, 12, 512, 1, undefined],
            [2, 1, undefined, undefined, undefined, "resource"],
            [3, -1, undefined, undefined, undefined, "graph"],
            [4, 2, 15, 4096, 4, undefined],
        ],
    );
    assert.ok(points.every((v) => v.occurrence === 2));
    assert.deepEqual(resourceSeries([a, b], m, 999), []);
});
test("graph changes preserve repeated pass names and never divide a merged duration", () => {
    const a = frame(),
        b = frame();
    a.graphs[0].plan.tasks[1].queue = "Compute";
    a.events[0].commands[0].end_ns += 50;
    a.events[0].commands[1].end_ns += 17;
    const diff = traceDiff(traceModel(a, 0), traceModel(b, 0));
    assert.deepEqual(
        diff.map((x) => [x.n, x.time]),
        [
            [3, 17],
            [2, null],
        ],
    );
    a.graphs.push(a.graphs[0]);
    b.graphs.push(b.graphs[0], b.graphs[0]);
    assert.equal(relatedGraph(a, b, 1), 1);
});
test("external lifetime, input validation and unresolved epochs", () => {
    const f = frame();
    assert.equal(readFrames(f).length, 1);
    assert.throws(() => readFrames({ format: "unknown" }));
    f.graphs[0].plan.resources[0].exported = false;
    assert.throws(() => readFrames(f));
    f.graphs[0].plan.resources[0].last = 2;
    f.graphs[0].plan.tasks[0].dependencies = [9];
    assert.throws(() => readFrames(f));
    f.graphs[0].plan.tasks[0].dependencies = [];
    f.graphs[0].plan.timing_id = 55;
    assert.equal(traceModel(f, 0).rows.gpu.length, 0);
});
