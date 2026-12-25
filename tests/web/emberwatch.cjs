// Real keyboard input, persistence and a fresh wasm instance on reload.
const assert = require("node:assert/strict");
const {createServer, launch} = require("../../examples/web/tests/browser.cjs");
const path = require("node:path");

async function touchAndRotate(browser,server,folder,errors) {
    const page=await browser.newPage({hasTouch:true, isMobile:true, viewport:{width:390,height:844},deviceScaleFactor:2});
    page.on("pageerror", error => errors.push(String(error)));
    page.setDefaultTimeout(20000);
    await page.goto("http://127.0.0.1:"+server.address().port+"/");
    await page.waitForFunction(()=>globalThis.expedition?.phase()===0n);
    const fit=async (width,height)=>{
        await page.setViewportSize({width,height});
        await page.waitForFunction(([w,h])=>{
            const canvas=document.querySelector("#game");
            return canvas.width===w*2 && canvas.height===h*2 && document.documentElement.scrollWidth===w;
        },[width,height]);
        await page.waitForTimeout(200);
    };
    await fit(390,844);
    await page.touchscreen.tap(195,791);
    await page.waitForFunction(()=>expedition.phase()===1n);
    const finger = (id,x,y) => ({id,x,y});
    const input=await page.context().newCDPSession(page);
    const send=(type,...touchPoints)=>input.send("Input.dispatchTouchEvent",{type,touchPoints});
    // Move and attack with different fingers. Releasing one must not cancel the other.
    await send("touchStart",finger(1,65,779));
    await send("touchMove",finger(1,92,779));
    await send("touchStart",finger(1,92,779),finger(2,344,798));
    await page.waitForFunction(()=>expedition.hero_x()>0n && expedition.attacking());
    // For a partial touchEnd, Chrome takes the contact that is ending.
    await send("touchEnd",finger(1,92,779));
    const [still, tickAtRelease] = await page.evaluate(()=>[expedition.hero_x(),Number(expedition.ticks())]);
    // A strike lasts 16 steps. Crossing that boundary proves the other
    // contact is still held, rather than observing the previous swing.
    await page.waitForFunction(t=>Number(expedition.ticks())>=t+20,tickAtRelease);
    assert.equal(await page.evaluate(()=>expedition.hero_x()),still);
    assert.equal(await page.evaluate(()=>expedition.attacking()),true);
    await send("touchCancel");
    await page.waitForFunction(()=>!expedition.attacking());
    assert.equal(await page.evaluate(()=>expedition.hero_x()),still);
    await page.touchscreen.tap(340,30);
    await page.waitForFunction(()=>expedition.paused());
    const tick=await page.evaluate(()=>expedition.ticks());
    if (folder) await page.screenshot({path:path.join(folder,"pack-portrait.png")});
    await fit(844,390);
    assert.equal(await page.evaluate(()=>expedition.ticks()),tick);
    await page.touchscreen.tap(795,30);
    await page.waitForFunction(()=>!expedition.paused());
    if (folder) await page.screenshot({path:path.join(folder,"landscape.png")});
    await fit(320,480);
    if (folder) await page.screenshot({path:path.join(folder,"phone-small.png")});
    assert.equal(await page.evaluate(()=>expedition.phase()),1n);
    await page.close();
    console.log("WebGPU simultaneous movement, strike, cancellation and rotation passed");
}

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
        assert.deepEqual([data[0],data[1],data[2],data[4],data[5]],[2,1,0,1,1]);
        assert.deepEqual(data.slice(7),[1,2,42,43]);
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
        await page.close();
        await touchAndRotate(browser,server,process.argv[3],errors);
        assert.deepEqual(errors,[]);
        console.log("WebGPU reached victory after a cold save restore");
    } finally {
        await browser?.close();
        server.close();
    }
}
run().catch(error=>{console.error(error);process.exitCode=1;});
