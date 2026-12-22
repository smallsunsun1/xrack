// Browser integration tests for the packaged site. No dev server or internet needed.
const assert = require("node:assert/strict");
const {createServer, launch, packagePath} = require("./tests/browser.cjs");

const mode = process.argv[2] || "full";
assert(["full", "2d", "2d-gl"].includes(mode), "Expected full, 2d or 2d-gl");
const server = createServer(process.env.XRACK_WEB_DIR || packagePath(mode));

async function exercise(browser, mode, scale, hasScene) {
    const page = await browser.newPage({deviceScaleFactor: scale, hasTouch: true, viewport: {width: 920, height: 840}});
    page.setDefaultTimeout(90000);
    const errors = [];
    page.on("pageerror", error => errors.push(String(error)));
    page.on("console", message => {
        if (message.type() === "error" || /validation error|invalid shader/i.test(message.text()))
            errors.push(message.text());
    });
    if (mode === "fallback") {
        await page.addInitScript(() => Object.defineProperty(navigator, "gpu", {value: undefined}));
    }
    try {
        await page.goto("http://127.0.0.1:" + server.address().port + "/?backend=" +
            (mode === "fallback" ? "auto" : mode));
        await page.waitForFunction(() => window.demo || document.querySelector("output").textContent !== "Loading…");
        assert.equal(errors.length, 0, errors.join("\n"));
        const backend = await page.evaluate(() => demo.apps.get("counter").backend());
        assert.equal(backend, mode === "fallback" ? "webgl2" : mode);
        if (backend === "webgpu" && hasScene) {
            const scene = page.locator("#ring");
            const before = await scene.screenshot();
            await page.locator("#angle").press("End");
            await page.evaluate(() => new Promise(resolve =>
                requestAnimationFrame(() => requestAnimationFrame(resolve))));
            assert(!(await scene.screenshot()).equals(before), "rotating the scene must change pixels");
            await page.evaluate(() => demo.unmount("ring"));
        } else {
            assert(await page.locator("#ring").isHidden());
        }
        const counter = page.locator("#counter");
        const native = page.locator("#native");
        const count = id => page.evaluate(id => Number(demo.apps.get(id).count()), id);
        const name = () => page.evaluate(() => demo.apps.get("native").text());
        await page.waitForFunction(scale => {
            const el = document.querySelector("#counter");
            return el.width === Math.round(el.clientWidth * scale);
        }, scale);
        const passThrough = await counter.evaluate(canvas => {
            const rect = canvas.getBoundingClientRect();
            return canvas.dispatchEvent(new WheelEvent("wheel", {cancelable: true,
                clientX: rect.left + 10, clientY: rect.top + 10, deltaY: 64}));
        });
        assert(passThrough, "the page must be able to scroll over a static counter");
        const before = await counter.screenshot();
        await counter.click({position: {x: 100, y: 120}});
        assert.equal(await count("counter"), 1);
        assert.equal(await count("native"), 0);
        assert(!(await counter.screenshot()).equals(before), "counter pixels must change");
        await page.keyboard.press("Space");
        assert.equal(await count("counter"), 2);

        await native.click({position: {x: 90, y: 48}});
        assert.equal(await page.evaluate(() => document.activeElement.tagName), "TEXTAREA");
        await page.keyboard.type("Atlas");
        await page.keyboard.press("Backspace");
        assert.equal(await name(), "Atla");
        await page.keyboard.insertText("中文");
        assert.equal(await name(), "Atla中文");
        const cdp = await page.context().newCDPSession(page);
        await cdp.send("Input.imeSetComposition", {text: "pi", selectionStart: 2, selectionEnd: 2});
        await cdp.send("Input.insertText", {text: "拼"});
        assert.equal(await name(), "Atla中文拼");
        // Exercise ClipboardEvent without reading or modifying the machine's clipboard.
        await page.keyboard.press("ControlOrMeta+a");
        const helper = await page.evaluate(() => {
            const el = document.activeElement;
            const data = new DataTransfer();
            const send = type => el.dispatchEvent(new ClipboardEvent(type, {
                clipboardData: data, cancelable: true, bubbles: true
            }));
            send("copy");
            const copied = data.getData("text/plain");
            send("cut");
            const afterCut = demo.apps.get("native").text();
            send("paste");
            return {copied, afterCut, afterPaste: demo.apps.get("native").text()};
        });
        assert.deepEqual(helper, {copied:"Atla中文拼", afterCut:"", afterPaste:"Atla中文拼"});
        await native.tap({position: {x: 80, y: 120}});
        assert.equal(await count("native"), 1);

        // Resize and apply a visual transform with a different origin and scale.
        await counter.evaluate(el => {
            el.style.width = "284px";
            el.style.transform = "translate(10px, 6px) scale(0.7)";
        });
        await page.waitForFunction(s => document.querySelector("#counter").width === 284 * s, scale);
        const bounds = await counter.boundingBox();
        await page.mouse.click(bounds.x + bounds.width * .8, bounds.y + bounds.height * .72);
        assert.equal(await count("counter"), 3);
        await assert.rejects(page.evaluate(() => demo.mount("counter")), /already hosts/);
        await page.evaluate(() => demo.unmount("counter"));
        assert.equal(await counter.getAttribute("tabindex"), null);
        assert.equal(await page.locator("textarea").count(), 1);
        await page.evaluate(async () => { await demo.mount("counter"); });
        assert.equal(await count("counter"), 0);
        await page.mouse.click(bounds.x + bounds.width * .8, bounds.y + bounds.height * .72);
        assert.equal(await count("counter"), 1);
        await require("./tests/accessibility.cjs")(page);
        await page.evaluate(() => { demo.unmount("counter"); demo.unmount("native"); });
        assert.equal(await page.locator("[data-index]").count(), 0);
        assert.equal(await counter.getAttribute("aria-owns"), null);
        assert.equal(await page.locator("textarea").count(), 0);
        assert.equal(errors.length, 0, errors.join("\n"));
        console.log(mode, backend, "DPR", scale, "passed");
    } catch (error) {
        if (errors.length) console.error(errors.join("\n"));
        throw error;
    } finally {
        await page.close();
    }
}

async function main() {
    await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
    let browser;
    try {
        browser = await launch();
        if (mode === "full") await require("./tests/sdk.cjs")(browser, "http://127.0.0.1:" + server.address().port + "/");
        await exercise(browser, "webgpu", 2, mode === "full");
        if (mode === "full") {
            const base = "http://127.0.0.1:" + server.address().port + "/";
            const software = process.env.XRACK_SOFTWARE_GPU === "1";
            await require("./tests/workers.cjs")(browser, base, software);
            await require("./tests/relay.cjs")(browser, base, software);
        }
        if (mode !== "2d") {
            await exercise(browser, "webgl2", 1, false);
            await exercise(browser, "fallback", 2, false);
        } else {
            const page = await browser.newPage();
            await page.addInitScript(() => Object.defineProperty(navigator, "gpu", {value: undefined}));
            await page.goto("http://127.0.0.1:" + server.address().port);
            await page.waitForFunction(() => document.querySelector("output").textContent.includes("WebGPU requires"));
            assert.equal(await page.locator("textarea").count(), 0);
            await page.close();
        }
    } finally {
        await browser?.close();
        server.close();
    }
}
main().catch(error => { console.error(error); process.exitCode = 1; });
