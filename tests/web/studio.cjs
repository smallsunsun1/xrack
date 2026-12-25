// Integration test for a static Field Kit release. Only shipped player APIs
// and normal browser input are used. Each run owns a new storage origin.
const assert = require("node:assert/strict");
const fs = require("node:fs/promises");
const path = require("node:path");
const {createServer, launch} = require("../../examples/web/tests/browser.cjs");

function checkPurchase(text, scene) {
    const save = JSON.parse(text);
    assert(save.tick > 0, "Expected a real saved checkpoint");
    assert.equal(save.progress.route.current, scene);
    assert.equal(save.progress.values.gold, 25);
    const items = save.progress.members.captain.components.Inventory;
    assert.equal(items["stacks[0].item.id"], "42");
    assert.equal(items["stacks[0].equipped"], "true");
}

function checkActor(text) {
    const save = JSON.parse(text);
    const fields = save.rows.find(row => row.id === 3).components["studio.actor-state"];
    assert(fields, "Actor storage is missing");
    const state = JSON.parse(fields.snapshot);
    assert.equal(state.values.total.Int, save.tick + 1);
    assert.equal(state.values.visits.Int, 3 * (save.tick + 1));
    assert(!("stride" in state.values), "An inspector input leaked into actor state");
    assert.deepEqual(state.output.pose, [3 * (save.tick + 1) % 360, Math.min(300, 101 + save.tick)]);
    return save.tick;
}

// The optional crew check runs against the Field Kit's shared arena script.
// Read persisted values through the shipping player and storage interface.
async function checkCrew(page, deliveries, automatic) {
    const save = JSON.parse(await page.evaluate(() => {
        xrackGame.save();
        return Object.entries(localStorage).find(([key]) => key.endsWith(".arena"))[1];
    }));
    for (const id of [1, 2]) {
        const data = save.rows.find(row => row.id === id).components;
        const values = JSON.parse(data["studio.actor-state"].snapshot).values;
        assert.equal(values.received.Int, deliveries);
        assert.equal(values["last-state"].Int, 3);
        assert(!("hold-frames" in values));
        assert.equal(data.Groups["names[0]"], "crew");
        assert.equal(data.Groups["pending.len"], "0");
        if (automatic) assert.equal(data.MotionPlayback.mode, "Automatic");
    }
    return save.tick;
}

async function run(browser, base, output, stateful, crew) {
    const page = await browser.newPage({hasTouch: true, viewport: {width: 1096, height: 720}});
    const errors = [];
    page.setDefaultTimeout(30000);
    page.on("pageerror", e => errors.push(String(e)));
    page.on("console", message => {
        if (message.type() === "error" || /validation error|invalid shader/i.test(message.text())) {
            errors.push(message.text());
        }
    });
    // Observe the browser's actual audio sink. No sound device is required.
    await page.addInitScript(() => {
        globalThis.scheduled = 0;
        globalThis.peak = 0;
        const start = AudioBufferSourceNode.prototype.start;
        AudioBufferSourceNode.prototype.start = function(...args) {
            if (this.buffer) {
                globalThis.scheduled++;
                for (const sample of this.buffer.getChannelData(0)) {
                    globalThis.peak = Math.max(globalThis.peak, Math.abs(sample));
                }
            }
            return start.apply(this, args);
        };
    });
    const screenshot = async name => {
        if (output) await page.screenshot({path:path.join(output, name + ".png")});
    };
    const level = async name => {
        await page.waitForFunction(name => globalThis.xrackGame?.level() === name && xrackGame.tick() > 6n, name);
        await page.waitForTimeout(220);
        console.log("level", name, await page.evaluate(() => [xrackGame.backend(),Number(xrackGame.tick())]));
        await screenshot(name);
    };
    try {
        await page.goto(base);
        await level("scene");
        // The transport belongs to the application. Exercise the actual
        // compiled packet codec and cross the browser's binary message boundary.
        const snapshot = await page.evaluate(async () => {
            const { MotionChannel } = await import("./xrack_studio_web.js");
            const tx = new MotionChannel(5n, new BigUint64Array([8n, 9n]));
            const rx = new MotionChannel(5n, new BigUint64Array([8n]));
            const next = new MotionChannel(6n, new BigUint64Array([8n]));
            const wire = new MessageChannel();
            try {
                const pose = new Float32Array([3, 4, 5]);
                for (const id of [8n, 9n]) tx.offer(id, 12n, pose, new Float32Array(3), 1);
                const bytes = tx.drain();
                const answer = new Promise(resolve => { wire.port2.onmessage = event => resolve(event.data); });
                wire.port1.postMessage(bytes, [bytes.buffer]);
                const packet = await answer;
                const count = rx.receive(packet, 10n, 13n);
                let rejected = false;
                try { next.receive(packet, 10n, 13n); } catch { rejected = true; }
                return [count, rx.receive(packet, 10n, 13n), ...rx.sample(8n, 12n, 0, 0),
                        rx.sample(9n, 12n, 0, 0).length, rejected];
            } finally {
                wire.port1.close(); wire.port2.close();
                tx.free(); rx.free(); next.free();
            }
        });
        assert.deepEqual(snapshot, [1, 0, 3, 4, 5, 0, true]);
        await page.touchscreen.tap(545,374);
        await level("board");
        const initial = await page.evaluate(() => Array.from(xrackGame.position()));
        await page.keyboard.down("d");
        await page.waitForFunction(x => xrackGame.position()[0] > x+0.01, initial[0], {timeout:5000});
        await page.keyboard.up("d");
        const moved = await page.evaluate(() => Array.from(xrackGame.position()));
        await page.touchscreen.tap(1040,663);
        await page.waitForFunction(() => scheduled>0 && peak>0, null, {timeout:5000});
        console.log("input",initial,moved,await page.evaluate(() => ({scheduled,peak})));
        await page.mouse.click(348,30);
        await page.waitForTimeout(150);
        const t=await page.evaluate(() => Number(xrackGame.tick()));
        await page.waitForTimeout(220);
        assert.equal(await page.evaluate(() => Number(xrackGame.tick())),t);
        await page.mouse.click(348,30);
        await page.waitForFunction(t => Number(xrackGame.tick())>t+2, t);
        await page.mouse.click(258,32);
        await page.waitForTimeout(140);
        await page.mouse.click(546,360);
        await page.waitForTimeout(140);
        await page.mouse.click(546,360);
        await screenshot("equipment");
        await page.mouse.click(455,416);
        await page.waitForTimeout(120);
        const save=await page.evaluate(() => Object.entries(localStorage).find(([key])=>key.endsWith(".board"))?.[1]);
        checkPurchase(save, "board");
        if (stateful) checkActor(save);
        assert(await page.evaluate(() => xrackGame.durable()));
        await page.mouse.click(639,416);
        await page.waitForTimeout(150);
        await page.mouse.click(911,82);
        await level("arena");
        if (crew) {
            await page.waitForFunction(() => xrackGame.tick() >= 45n);
            const before = await checkCrew(page, 1, true);
            await page.keyboard.down("Space");
            await page.waitForFunction(t => Number(xrackGame.tick()) >= t + 8, before);
            await page.keyboard.up("Space");
            await checkCrew(page, 2, false);
        }
        await page.evaluate(()=>xrackGame.save());
        await page.reload();
        await level("arena");
        if (crew) {
            const restored = await checkCrew(page, 2, false);
            await page.waitForFunction(t => Number(xrackGame.tick()) > t + 40, restored);
            const settled = await checkCrew(page, 2, true);
            console.log("crew restored", {restored, settled, deliveries: 2});
        }
        await page.evaluate(()=>xrackGame.save());
        checkPurchase(await page.evaluate(() => Object.entries(localStorage)
            .find(([key]) => key.endsWith(".arena"))?.[1]), "arena");
        console.log("persisted", {gold: 25, item: 42, equipped: true});
        await page.evaluate(()=>xrackGame.navigate("platform"));
        await level("platform");
        await page.evaluate(()=>xrackGame.navigate("board"));
        await level("board");
        await page.evaluate(()=>xrackGame.load());
        assert.equal((await page.evaluate(()=>xrackGame.position()[0])).toFixed(3),moved[0].toFixed(3));
        if (stateful) {
            const snapshot = () => page.evaluate(() => {
                xrackGame.save();
                return Object.entries(localStorage).find(([key]) => key.endsWith(".board"))[1];
            });
            await page.waitForFunction(() => xrackGame.tick() >= 245n);
            const before = checkActor(await snapshot());
            await page.reload();
            await page.waitForFunction(t => globalThis.xrackGame?.level() === "board" &&
                Number(xrackGame.tick()) >= t + 3, before);
            const after = checkActor(await snapshot());
            assert(after > before);
            console.log("stateful actor restored", {before, after});
        }
        assert.deepEqual(errors,[]);
    } catch (err) {
        await screenshot("failure");
        console.error(errors.slice(0,5),await page.locator("#message").textContent().catch(()=>null));
        throw err;
    } finally {
        await page.close();
    }
}
async function storageFailure(browser, base, mode) {
    const page = await browser.newPage();
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    try {
        await page.addInitScript(mode => {
            if (mode === "disabled") {
                Object.defineProperty(window, "localStorage", {
                    get() { throw new DOMException("No access", "SecurityError"); }
                });
            } else if (mode === "quota") {
                Storage.prototype.setItem = () => { throw new DOMException("Full", "QuotaExceededError"); };
            } else {
                localStorage.setItem("xrack.game.path:.board", "incompatible");
            }
        }, mode);
        await page.goto(base + (mode === "travel" ? "" : "?scene=board"));
        await page.waitForFunction(() => globalThis.xrackGame?.tick() > 6n);
        if (mode === "travel") {
            await page.evaluate(() => xrackGame.navigate("board"));
            await page.waitForFunction(() => xrackGame.level() === "board" && xrackGame.tick() > 6n);
        }
        const tick = await page.evaluate(() => {
            xrackGame.save();
            return xrackGame.tick();
        });
        assert.equal(await page.evaluate(() => xrackGame.durable()), false);
        await page.waitForFunction(t => Number(xrackGame.tick()) > t + 2, Number(tick));
        assert.equal(await page.evaluate(() => {
            xrackGame.pause(true);
            xrackGame.load();
            return xrackGame.tick();
        }), tick);
        await page.evaluate(() => { xrackGame.pause(false); xrackGame.navigate("arena"); });
        await page.waitForFunction(() => xrackGame.level() === "arena" && xrackGame.tick() > 6n);
        if (mode === "corrupt" || mode === "travel") {
            assert.equal(await page.evaluate(() => localStorage.getItem("xrack.game.path:.board")), "incompatible");
        }
        assert.deepEqual(errors, []);
        console.log("tab save and navigation", mode, "passed");
    } finally {
        await page.close();
    }
}

async function main() {
    const site=path.resolve(process.argv[2]);
    const output=process.argv[3];
    if (output) await fs.mkdir(output,{recursive:true});
    const wasm = await fs.readFile(path.join(site, "xrack_studio_web_bg.wasm"));
    for (const prefix of ["/Users/", "/var/folders/", process.cwd() + path.sep]) {
        assert(!wasm.includes(prefix), "Local build path found in the Web release");
    }
    const server=createServer(site);
    await new Promise(resolve=>server.listen(0,"127.0.0.1",resolve));
    let browser;
    try {
        browser=await launch();
        const base = "http://127.0.0.1:" + server.address().port + "/index.html";
        await run(browser, base, output, process.argv.includes("--stateful"), process.argv.includes("--crew"));
        for (const mode of ["disabled", "quota", "corrupt", "travel"]) {
            await storageFailure(browser, base, mode);
        }
    } finally {
        await browser?.close();
        server.close();
    }
}
main().catch(error=>{console.error(error);process.exitCode=1;});
