// Verify a published Cargo game using only the static output directory.
const {createServer, launch} = require("../../examples/web/tests/browser.cjs");
const assert = require("node:assert/strict");
const path = require("node:path");
const {existsSync} = require("node:fs");

async function main() {
    const site = path.resolve(process.argv[2]);
    const server = createServer(site);
    await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
    let browser;
    try {
        browser = await launch();
        const page = await browser.newPage({viewport:{width:1280,height:720}});
        const errors = [];
        const resources = [];
        page.on("response", response => {
            const filename = new URL(response.url()).pathname;
            if (filename.endsWith(".xra")) resources.push([filename, response.status()]);
        });
        page.on("pageerror", error => errors.push(error.message));
        page.on("console", message => {
            if (message.type() === "error" && !message.text().includes("404")) errors.push(message.text());
        });
        await page.goto("http://127.0.0.1:" + server.address().port + "/index.html");
        await page.waitForFunction(() => document.querySelector("output").hidden ||
            !document.querySelector("output").textContent.includes("Loading"),null,{timeout:60000});
        assert.equal(await page.locator("canvas").getAttribute("data-backend"),"webgpu",
            await page.locator("output").textContent());
        const first = await page.screenshot();
        await page.waitForTimeout(630);
        const last = await page.screenshot(process.argv[3]?{path:process.argv[3]}:{});
        assert(last.length > 10000 && !first.equals(last),"Expected the ECS-driven image to advance");
        assert.deepEqual(errors,[]);
        if (existsSync(path.join(site, "content", "world.xra"))) {
            assert.deepEqual(resources.sort(), [["/content/world.xra", 200], ["/content/xrack_ui.xra", 200]]);
            // Avoid an accidental pass from the network or program cache.
            const missing = await browser.newPage();
            await missing.route("**/content/xrack_ui.xra", route => route.fulfill({status:404}));
            await missing.goto(new URL("/index.html", page.url()).href);
            await missing.waitForFunction(() =>
                document.querySelector("output").textContent.includes("xrack_ui.xra"), null, {timeout:60000});
            assert.equal(await missing.locator("canvas").getAttribute("data-backend"), null);
            await missing.close();
        }
        console.log("WebGPU game advanced",first.length,last.length);
    } finally {
        await browser?.close();
        server.close();
    }
}
main().catch(e=>{console.error(e);process.exitCode=1;});
