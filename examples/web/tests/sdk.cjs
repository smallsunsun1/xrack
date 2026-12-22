const assert = require("node:assert/strict");
const {readFile} = require("node:fs/promises");

module.exports = async function checkSdk(browser, url) {
    const page = await browser.newPage({acceptDownloads: true});
    page.setDefaultTimeout(90000);
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    page.on("console", e => { if (e.type() === "error") errors.push(e.text()); });
    try {
        await page.goto(url + "sdk.html");
        await page.waitForFunction(() => window.probe || document.querySelector("#status").textContent !== "Loading…");
        assert.equal(errors.length, 0, errors.join("\n"));
        const run = await page.evaluate(async () => {
            const {app, sdk} = window.probe;
            const place = {name: "Lake", tags: ["blue", "湖"]};
            const row = {label: "One", score: 3.5, place};
            app.rows = [row];
            row.place.tags.push("local");
            const received = app.rows;
            let invalid = 0;
            for (const attempt of [
                () => app.rows = [{...row, score: NaN}],
                () => app.rows = [{...row, place: {name: "Missing tags"}}],
                () => app.state = {tag: "Missing"},
                () => app.state = {tag: "Ready", values: []},
                () => app.select(row, 1),
                () => app.select(row, 1n << 63n),
                () => app.onSearch(42),
            ]) {
                try { attempt(); } catch { invalid++; }
            }
            const count = app.count;
            const readOnly = !Object.getOwnPropertyDescriptor(Object.getPrototypeOf(app), "count").set;
            const states = [];
            for (const state of [{tag:"Idle"}, {tag:"Ready", values: [place]},
                {tag: "Failed", fields: {message: "Try again", retryable: true}}]) {
                app.state = state;
                states.push(JSON.stringify(app.state) === JSON.stringify(state));
            }
            const calls = [];
            const sub = app.onSelected((row, i) => calls.push([row.label, String(i)]));
            app.select(row, 9007199254740993n);
            sub.disconnect();
            app.select(row, 4n);
            const connected = sub.connected;
            sub.free();
            let point;
            const positions = app.onAimed(p => { point = p; });
            app.aim({x: 16.5, y: -4});
            positions.free();
            app.onEcho(r => ({...r, score: r.score + 1}));
            const score = app.echo(row).score;
            app.onEcho(() => { throw new Error("handler failed"); });
            let threw = false;
            try { app.echo(row); } catch (e) { threw = e.message === "handler failed"; }
            const bytes = new Uint8Array([0,1,255,12]);
            const echoed = [...await sdk.post_bytes("./echo", bytes)];
            let rejected = 0;
            for (const [path,limit] of [["./places.json", 3],["./missing.txt", 32]]) {
                try { await sdk.load_bytes(path, limit); } catch { rejected++; }
            }
            let advanced = false;
            queueMicrotask(() => {advanced = true;});
            await sdk.after(5);
            return {received, invalid, count: String(count), readOnly, states, calls, connected,
                point, score, threw, echoed, rejected, advanced};
        });
        assert.deepEqual(run, {
            received: [{label: "One", score: 3.5, place: {name: "Lake", tags: ["blue","湖"]}}],
            invalid: 7, count: "1", readOnly: true, states: [true,true,true],
            calls: [["One","9007199254740993"]], connected: false,
            point: {x: 16.5, y: 0, z: -4}, score: 4.5, threw: true,
            echoed: [0,1,255,12], rejected: 2, advanced: true,
        });
        await page.locator("#search").click({position: {x: 90, y: 37}});
        await page.getByRole("button", {name: "Forest trail"}).click();
        await page.waitForFunction(() => probe.app.state.values?.[0]?.name === "Trail");
        const picker = page.waitForEvent("filechooser");
        await page.locator("#load").click();
        const note = "An XRack file · 文件";
        await (await picker).setFiles({name: "note.txt", mimeType: "text/plain", buffer: Buffer.from(note)});
        await page.waitForFunction(note => document.querySelector("#note").value === note, note);
        await page.locator("#name").fill("Aster");
        await page.locator("#save").click();
        await page.getByText("Saved on this device").waitFor();
        await page.reload();
        await page.getByText("Ready", {exact: true}).waitFor();
        assert.equal(await page.locator("#name").inputValue(), "Aster");
        assert.equal(await page.locator("#note").inputValue(), note);
        const downloading = page.waitForEvent("download");
        await page.locator("#export").click();
        const download = await downloading;
        assert.equal(download.suggestedFilename(), "xrack-notes.txt");
        assert.equal(await readFile(await download.path(), "utf8"), note);
        await page.locator("#clear").click();
        await page.getByText("Cleared", {exact: true}).waitFor();
        assert(await page.evaluate(async () => !probe.sdk.nickname() && !await probe.sdk.read_note()));
        // Unmounting from the callback itself must not drop a borrowed Rust session.
        await page.evaluate(() => {
            probe.app.onSearch(() => { probe.selected.free(); probe.app.free(); });
        });
        await page.locator("#search").click({position:{x: 90, y: 37}});
        assert.equal(await page.locator("[data-index]").count(), 0);
        // The negative fetch case reports an expected native network error.
        const unexpected = errors.filter(e => !e.includes("404 (Not Found)"));
        assert.equal(unexpected.length, 0, unexpected.join("\n"));
        console.log("Browser host contract, async, network, files and storage passed");
    } finally {
        await page.close();
    }
};
