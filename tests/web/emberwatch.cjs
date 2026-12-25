// Real keyboard input, persistence and a fresh wasm instance on reload.
const assert = require("node:assert/strict");
const {createServer, launch} = require("../../examples/web/tests/browser.cjs");
const path = require("node:path");

async function run() {
    const folder = path.resolve(process.argv[2]);
    const server = createServer(folder);
    await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
    let browser;
    try {
        browser = await launch();
        const page = await browser.newPage({viewport:{width:920,height:590}});
        page.setDefaultTimeout(25000);
        const errors = [];
        page.on("pageerror", error => errors.push(String(error)));
        page.on("console", msg => {
            if (msg.type() === "error" && !msg.text().includes("404")) {
                console.log(msg.text());
                errors.push(msg.text());
            }
        });
        const phase = n => page.waitForFunction(n => Number(globalThis.expedition?.phase()) === n, n);
        const capture = async id => {
            if (process.argv[3]) await page.screenshot({path:path.join(process.argv[3],id+".png")});
        };
        await page.goto("http://127.0.0.1:" + server.address().port + "/");
        await phase(0);
        await page.waitForTimeout(500);
        await capture("forge");
        await page.mouse.click(460,528);
        await phase(1);
        await page.keyboard.down("j");
        await page.waitForTimeout(550);
        await capture("patrol");
        await phase(2);
        await page.keyboard.up("j");
        await page.mouse.click(430,528);
        await page.waitForFunction(()=>expedition.gold()===0n);
        await page.mouse.click(653,528);
        await page.waitForFunction(()=>!!localStorage.getItem("xrack.emberwatch.v1"));
        const data=await page.evaluate(()=>JSON.parse(localStorage.getItem("xrack.emberwatch.v1")));
        assert.deepEqual([data[0],data[1],data[2],data[4],data[5]],[1,1,0,1,1]);
        await page.reload();
        await phase(0);
        await page.mouse.click(747,36);
        await phase(2);
        assert.equal(await page.evaluate(()=>expedition.seals()),1n);
        await capture("restored");
        for (const target of [2,3]) {
            await page.mouse.click(280,528);
            await phase(1);
            await page.keyboard.down("j");
            await phase(target);
            await page.keyboard.up("j");
        }
        await capture("victory");
        assert.deepEqual(errors,[]);
        console.log("WebGPU reached victory after a cold save restore");
    } finally {
        await browser?.close();
        server.close();
    }
}
run().catch(error=>{console.error(error);process.exitCode=1;});
