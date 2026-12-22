const assert = require("node:assert/strict");

// Sample inside the rendering worker. Measuring two round trips on the main
// thread cannot tell whether work happened while that thread was occupied.
async function sampleDuringStall(page) {
    const result = await page.evaluate(() => new Promise((resolve, reject) => {
        const game = views[0].worker;
        let start = 0, end = 0;
        const timeout = setTimeout(() => reject(Error("Worker sampler did not reply")), 10000);
        function message({data}) {
            if (data.ready) {
                start = performance.timeOrigin + performance.now();
                // Intentionally block the page for less than one second.
                while (performance.timeOrigin + performance.now() - start < 540) {}
                end = performance.timeOrigin + performance.now();
            } else if (data.samples) {
                clearTimeout(timeout);
                game.removeEventListener("message", message);
                const samples = data.samples.filter(([t]) => t >= start && t <= end);
                resolve(samples);
            }
        }
        game.addEventListener("message", message);
        game.postMessage("sample");
    }));
    assert(result.length > 1, "no independent worker samples");
    assert(result.every(([, , pending]) => pending <= 2), "unbounded WebGPU queue");
    const frames = result.at(-1)[1] - result[0][1];
    assert(frames > 0, "game submissions stalled on the document thread");
    console.log("Worker submitted", frames, "frames over", Math.round(result.at(-1)[0] - result[0][0]), "ms of a page stall");
}

// Make only one worker wait for GPU queue completion. Under backpressure
// it should retain the most recent scene and stop submitting stale frames.
async function checkBackpressure(page) {
    const index = (await Promise.all(page.workers().map(w => w.evaluate(() => self.name)))).indexOf("XRack game");
    const game = page.workers()[index];
    await game.evaluate(() => {
        const original = GPUQueue.prototype.onSubmittedWorkDone;
        let complete;
        const held = new Promise(resolve => { complete = resolve; });
        self.resumeQueue = () => {
            GPUQueue.prototype.onSubmittedWorkDone = original;
            complete();
        };
        GPUQueue.prototype.onSubmittedWorkDone = function() {
            return Promise.all([original.call(this), held]);
        };
    });
    const sample = () => page.evaluate(() => new Promise((resolve, reject) => {
        const worker = views[0].worker;
        const timeout = setTimeout(() => reject(Error("No backpressure samples")), 10000);
        function message({data}) {
            if (!data.samples) return;
            clearTimeout(timeout);
            worker.removeEventListener("message", message);
            resolve(data.samples);
        }
        worker.addEventListener("message", message);
        worker.postMessage("sample");
    }));
    try {
        const stalled = await sample();
        const tail = stalled.slice(-5);
        assert(tail.every(([, count, pending]) => pending === 2 && count === tail[0][1]),
            "a stalled WebGPU queue must stop accepting frames at depth two");
        await page.locator("#counter").click({position: {x:90, y:110}});
        await page.getByText("Count: 2", {exact: true}).waitFor({state: "attached"});
    } finally {
        await game.evaluate(() => { self.resumeQueue(); delete self.resumeQueue; });
    }
    const resumed = await sample();
    assert(resumed.at(-1)[1] > resumed[0][1], "worker did not resume on GPU completion");
    console.log("Queue depth, worker isolation and resumption passed");
}

// A worker uses the standalone host module, while a main-thread view uses
// wasm-bindgen's copy. Both must point to their own accessible controls.
async function checkMixedHosts(page) {
    const targets = await page.evaluate(async () => {
        const {mountWorker} = await import("./worker.js");
        const canvas = document.createElement("canvas");
        canvas.id = "extra";
        canvas.style.cssText = "width:320px;height:160px";
        document.body.append(canvas);
        const url = new URL("./entry.js", location.href);
        views.push(await mountWorker(canvas, url, {data:"counter"}));
        return Array.from(document.querySelectorAll("canvas"), el => el.getAttribute("aria-owns"));
    });
    assert.equal(targets.length, 3);
    assert.equal(new Set(targets).size, 3, "mixed views must own distinct accessibility trees");
    const extra = page.locator("#" + targets[2]);
    await extra.getByRole("button", {name:"Increment"}).evaluate(button => button.click());
    await extra.getByText("Count: 1", {exact:true}).waitFor({state:"attached"});
    assert.equal(await page.evaluate(() => Number(views[1].count())), 1);
}

async function play(page) {
    // Send real activations through the semantic action router. A failed
    // attempt only advances the cue. The game's fixed-step clock keeps ticking.
    await page.waitForFunction(() => {
        const lock = document.querySelector("#stage [role=button][aria-label='Lock plate']");
        if (lock) lock.click();
        return !!document.querySelector("#stage [role=button][aria-label='Play again']");
    }, null, {polling: 45, timeout: 20000});
    assert.match(await page.locator("#stage").textContent(), /4\s*\/\s*4\s+LOCKED/);
    // Hit-test a scaled and translated canvas after a viewport change.
    await page.setViewportSize({width: 590, height: 790});
    const stage = page.locator("#game");
    await page.waitForFunction(() => document.querySelector("#game").getBoundingClientRect().width < 600);
    const rect = await stage.boundingBox();
    await page.mouse.click(rect.x + rect.width * 0.72, rect.y + rect.height * 0.79);
    await page.getByRole("button", {name:"Lock plate"}).waitFor({state:"attached"});
    assert.match(await page.locator("#stage").textContent(), /0\s*\/\s*4\s+LOCKED/);
}

module.exports = async function testWorkers(browser, url, software) {
    for (const workers of software ? [true] : [true, false]) {
        const errors = [];
        const page = await browser.newPage({viewport:{width:960,height:900}});
        page.setDefaultTimeout(120000);
        let modules = 0;
        page.on("request", request => { if (request.url().endsWith(".wasm")) modules++; });
        page.on("pageerror", e => errors.push(e.message));
        page.on("console", e => {
            if (e.type() === "error" || /validation error|invalid shader/i.test(e.text()))
                errors.push(e.text());
        });
        try {
            await page.goto(url + "workers.html" + (workers ? "" : "?main"));
            await page.waitForFunction(() => window.views || !document.querySelector("#status").textContent.includes("Starting"));
            assert.equal(errors.length, 0, errors.join("\n"));
            await page.getByRole("button", {name:"Lock plate"}).waitFor({state:"attached"});
            assert.equal(page.workers().length, workers ? 2 : 0);
            assert.equal(modules, 1, "download the Wasm module only once");
            if (workers) {
                const names = await Promise.all(page.workers().map(w => w.evaluate(() => self.name)));
                assert.deepEqual(names.sort(), ["XRack counter", "XRack game"]);
                if (!software) await sampleDuringStall(page);
            }
            await page.locator("#counter").click({position:{x:90,y:110}});
            await page.getByText("Count: 1",{exact:true}).waitFor({state:"attached"});
            if (workers && !software) await checkBackpressure(page);
            if (!software) await play(page);
            if (!workers) await checkMixedHosts(page);
            // Browser process teardown can include pending software pipeline
            // compilation. Require every worker to exit even on CPU adapters.
            const closing = page.workers().map(w => w.waitForEvent("close", {timeout: software ? 60000 : 10000}));
            await page.evaluate(() => views.forEach(handle => handle.free()));
            await Promise.all(closing);
            assert.equal(await page.locator("[data-index]").count(), 0);
            assert.equal(errors.length, 0, errors.join("\n"));
            console.log(workers ? "Two offscreen workers" : "Main-thread game", software ? "smoke passed" : "playthrough and restart passed");
        } finally {
            await page.close();
        }
    }
};
