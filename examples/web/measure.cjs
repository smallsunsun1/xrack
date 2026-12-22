// Compare one identical AOT counter in each build. No DOM game or second canvas.
// Timings end at WebGPU queue completion, not compositor presentation.
const {createServer, launch, packagePath} = require("./tests/browser.cjs");
const {readFile} = require("node:fs/promises");
const {join, resolve} = require("node:path");
const {gzipSync, brotliCompressSync, constants} = require("node:zlib");
const {createHash} = require("node:crypto");

const modes = process.argv.slice(2);
if (!modes.length) modes.push("2d", "2d-gl", "full");
const rounds = Number(process.env.XRACK_WEB_ROUNDS || 3);
if (!Number.isSafeInteger(rounds) || rounds < 0) throw Error("Expected a nonnegative number of rounds");

async function measure(browser, server, expectedBytes) {
    const page = await browser.newPage({viewport:{width: 400, height: 260}, deviceScaleFactor: 1});
    page.setDefaultTimeout(90000);
    try {
        await page.goto("http://127.0.0.1:" + server.address().port + "/empty");
        const boot = await page.evaluate(async () => {
            const now = () => performance.now();
            const submitted = GPUQueue.prototype.submit;
            let queue;
            GPUQueue.prototype.submit = function(...args) {
                queue = this;
                return submitted.apply(this, args);
            };
            const begin = now();
            const sdk = await import("./xrack_web_example.js");
            await sdk.default();
            const init = now();
            const canvas = document.querySelector("canvas");
            window.app = await sdk.start(canvas, false, "webgpu");
            const mounted = now();
            await queue.onSubmittedWorkDone();
            const complete = now();
            window.settle = async () => {
                await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
                await queue.onSubmittedWorkDone();
            };
            canvas.addEventListener("pointerup", () => { window.released = now(); }, {capture:true});
            const wasm = performance.getEntriesByType("resource").filter(item => item.name.endsWith(".wasm"));
            if (wasm.length !== 1) throw Error("expected one Wasm resource");
            return {encodedBytes:wasm[0].encodedBodySize, initMs:init-begin,
                mountMs:mounted-init, firstQueueCompletionMs:complete-begin};
        });
        if (boot.encodedBytes !== expectedBytes) throw Error("Chrome received an unexpected body size");
        const updates = [];
        for (let i = 1; i <= 6; i++) {
            await page.locator("canvas").click({position:{x:155, y:120}});
            const elapsed = await page.evaluate(async expected => {
                await window.settle();
                if (Number(app.count()) !== expected) throw Error("counter update failed");
                return performance.now() - window.released;
            }, i);
            if (i > 1) updates.push(elapsed);
        }
        await page.evaluate(() => app.free());
        return {...boot, settledUpdateMs:median(updates)};
    } finally { await page.close(); }
}

function median(values) {
    const sorted = [...values].sort((a,b) => a-b);
    return (sorted[Math.floor((sorted.length-1)/2)] + sorted[Math.floor(sorted.length/2)]) / 2;
}

async function main() {
    const sites = new Map();
    let browser;
    try {
        for (const mode of modes) {
            const site = mode.includes("/") ? resolve(mode) : packagePath(mode);
            const wasm = await readFile(join(site, "xrack_web_example_bg.wasm"));
            const js = await readFile(join(site, "xrack_web_example.js"));
            const encoded = brotliCompressSync(wasm, {params:{[constants.BROTLI_PARAM_QUALITY]:11}});
            const sizes = {
                wasmBytes:wasm.length, gzipBytes:gzipSync(wasm,{level:9}).length,
                brotliBytes:encoded.length,
                generatedJsBytes:js.length, generatedJsGzipBytes:gzipSync(js,{level:9}).length,
                sha256:createHash("sha256").update(wasm).digest("hex"),
            };
            sites.set(mode,{sizes,samples:[]});
            if (rounds > 0) {
                const server = createServer(site, encoded);
                await new Promise(resolve => server.listen(0,"127.0.0.1",resolve));
                sites.get(mode).server = server;
            }
        }
        for (const [smaller, larger] of [["2d", "2d-gl"], ["2d-gl", "full"]]) {
            if (!sites.has(smaller) || !sites.has(larger)) continue;
            if (sites.get(smaller).sizes.gzipBytes >= sites.get(larger).sizes.gzipBytes)
                throw Error(smaller + " did not remove any compressed code vs " + larger);
        }
        if (rounds > 0) browser = await launch();
        for (let round=0;round<rounds;round++) {
            const order = round % 2 === 0 ? modes : [...modes].reverse();
            for (const mode of order) {
                const run = sites.get(mode);
                run.samples.push(await measure(browser, run.server, run.sizes.brotliBytes));
            }
        }
        for (const [mode,{sizes,samples}] of sites) {
            const medians = Object.fromEntries(Object.keys(samples[0]||{}).map(name =>
                [name, Number(median(samples.map(s=>s[name])).toFixed(2))]));
            console.log(JSON.stringify({mode,...sizes, chrome: browser?.version(), samples, medians}));
        }
    } finally {
        for (const {server} of sites.values()) server?.close();
        await browser?.close();
    }
}
main().catch(error => { console.error(error); process.exitCode = 1; });
