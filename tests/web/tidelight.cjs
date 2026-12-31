// Run a real WebGPU canvas, a keyboard takeover and a touch-only campaign.
// The demo uses ordinary game controls. There is no transition or score API.
const assert = require("node:assert/strict");
const {once} = require("node:events");
const path = require("node:path");
const fs = require("node:fs/promises");
const {launch} = require("../../examples/web/tests/browser.cjs");
const {siteServer} = require("../../examples/tidelight/serve.cjs");

async function exercise(browser, url, captures) {
    const page = await browser.newPage({hasTouch:true, viewport:{width:1280,height:720}});
    const errors = [];
    let fail;
    const startup = new Promise((resolve, reject) => {fail = reject;});
    page.on("pageerror", err => {
        errors.push(err.stack || String(err));
        fail(err);
    });
    page.on("console", message => {
        if (message.type() === "error" || /uncaptured|validation error|device lost/i.test(message.text())) {
            errors.push(message.text().slice(0,800));
        }
    });
    page.on("response", res => {
        if (res.status() >= 400) errors.push(res.status()+" "+new URL(res.url()).pathname);
    });
    const shot = async name => {
        if (captures) await page.screenshot({path:path.join(captures, name+".png")});
    };
    const deadline = 120_000;
    const mode = n=>page.waitForFunction(v=>Number(tidelight.mode())===v,n,{timeout:deadline});
    try {
        page.setDefaultTimeout(deadline);
        await page.goto(url);
        await Promise.race([startup, page.waitForFunction(()=>globalThis.tidelight?.frames() > 0n || document.querySelector("#load[data-error]"))]);
        const error=await page.locator("#load[data-error]").textContent({timeout:180}).catch(()=>null);
        assert.equal(error,null);
        assert.equal(await page.evaluate(()=>tidelight.backend()), "webgpu");
        await mode(0);
        console.log("WebGPU title ready");
        await shot("web-intro");
        await page.touchscreen.tap(120,485);
        await mode(1);
        await page.waitForFunction(()=>tidelight.demo() && tidelight.elapsed() > 0);
        await page.keyboard.down("d");
        await page.waitForFunction(()=>!tidelight.demo());
        await page.keyboard.up("d");
        await page.keyboard.press("e");
        await page.waitForFunction(()=>tidelight.outfit());
        await page.keyboard.press("p");
        await mode(2);
        const at = await page.evaluate(()=>tidelight.elapsed());
        await page.setViewportSize({width:896,height:504});
        await page.waitForFunction(()=>document.querySelector("canvas").width===896);
        assert.equal(await page.evaluate(()=>tidelight.elapsed()), at);
        await shot("web-pause");
        await page.touchscreen.tap(498,342);
        await mode(0);
        await page.touchscreen.tap(82,339);
        await mode(1);
        console.log("Control handover, outfit and pause verified");
        for (let chapter=0;chapter<3;chapter++){
            await page.waitForFunction(n=>Number(tidelight.chapter())===n && tidelight.mode()===1n,chapter,{timeout:deadline});
            await page.waitForFunction(()=>tidelight.embers()>0n);
            await shot("web-stage-"+(chapter+1));
            console.log("Crossing",chapter+1,"frames",String(await page.evaluate(()=>tidelight.frames())));
        }
        await mode(5);
        const result=await page.evaluate(()=>[Number(tidelight.medals()),Number(tidelight.embers()),Math.round(tidelight.elapsed()*60),tidelight.error()]);
        console.log("Campaign",result);
        assert.deepEqual(result,[3,48,1763,""]);
        await shot("web-finish");
        assert.deepEqual(errors,[]);
    } catch (error) {
        console.error("Diagnostics",errors.slice(0,6),await page.evaluate(()=>({
            status:document.querySelector("#load")?.textContent,mode:globalThis.tidelight?.mode(),
            elapsed:globalThis.tidelight?.elapsed(),frames:globalThis.tidelight?.frames(),
            fail:globalThis.tidelight?.error()
        })).catch(()=>null));
        await shot("web-failure").catch(()=>{});
        throw error;
    } finally {
        await page.close();
    }
}

async function phone(browser, url, captures) {
    const page=await browser.newPage({
        hasTouch:true, isMobile:true, viewport:{width:390,height:844}, deviceScaleFactor:2,
    });
    page.setDefaultTimeout(90_000);
    const errors=[];
    page.on("pageerror",err=>errors.push(err.stack||String(err)));
    const shot=async name=>{
        if(captures)await page.screenshot({path:path.join(captures,name+".png")});
    };
    const resize=async (width,height)=>{
        await page.setViewportSize({width,height});
        await page.waitForFunction(([w,h])=>{
            const canvas = document.querySelector("#game");
            return canvas.width===2*w && canvas.height===2*h && document.documentElement.scrollWidth===w;
        },[width,height]);
    };
    try{
        await page.goto(url);
        await page.waitForFunction(()=>globalThis.tidelight?.frames()>0n);
        await resize(390,844);
        await shot("web-phone-title");
        await page.touchscreen.tap(196,546);
        await page.waitForFunction(()=>tidelight.mode()===1n);
        const cdp=await page.context().newCDPSession(page);
        const send=(type,...touchPoints)=>cdp.send("Input.dispatchTouchEvent",{type,touchPoints});
        const right={id:1,x:149,y:554};
        const jump={id:2,x:335,y:554};
        const start=await page.evaluate(()=>tidelight.progress());
        await send("touchStart",right);
        await send("touchStart",right,jump);
        await page.waitForFunction(v=>tidelight.progress()>v+0.009,start);
        await send("touchEnd",jump);
        const after=await page.evaluate(()=>tidelight.progress());
        await page.waitForFunction(v=>tidelight.progress()>v+0.016,after);
        await shot("web-phone-play");
        await send("touchEnd");
        await page.touchscreen.tap(151,621);
        await page.waitForFunction(()=>tidelight.outfit());
        await page.touchscreen.tap(280,685);
        await page.waitForFunction(()=>tidelight.mode()===2n);
        const at=await page.evaluate(()=>tidelight.elapsed());
        await resize(844,390);
        await shot("web-phone-landscape");
        assert.equal(await page.evaluate(()=>tidelight.elapsed()),at);
        await page.touchscreen.tap(422,231);
        await page.waitForFunction(()=>tidelight.mode()===1n && tidelight.elapsed()>0);
        await resize(390,844);
        await page.touchscreen.tap(281,687);
        await page.waitForFunction(()=>tidelight.mode()===2n);
        await page.touchscreen.tap(287,612);
        await page.waitForFunction(()=>tidelight.mode()===0n);
        assert.equal(await page.evaluate(()=>tidelight.error()),"");
        assert.deepEqual(errors,[]);
        console.log("Portrait controls, multi-touch, rotation and resume verified");
    }catch(error){
        await shot("web-phone-error").catch(()=>{});
        console.error(errors.slice(0,3));
        throw error;
    }finally{
        await page.close();
    }
}

async function stageCheck(browser,url,captures,stage,tier,take=""){
    const page=await browser.newPage({hasTouch:true,viewport:{width:1280,height:720}});
    const failures=[],seen=[];
    page.on("pageerror",err=>failures.push(err.message));
    page.on("console",v=>{if(v.type()==="error")failures.push(v.text().slice(0,200));});
    page.on("response",response=>{
        if(!response.ok())failures.push(response.status()+" "+response.url());
        const name=decodeURIComponent(new URL(response.url()).pathname);
        if(name.startsWith("/content/"))seen.push(name.slice(9));
    });
    page.setDefaultTimeout(90000);
    try{
        const params=new URLSearchParams({stage,tier,take});
        await page.goto(url+"?"+params);
        await page.waitForFunction(()=>globalThis.tidelight?.frames()>3n||document.getElementById("load")?.dataset.error);
        const panel=await page.evaluate(()=>document.getElementById("load")?.textContent);
        assert.ok(!panel,panel);
        assert.equal(await page.evaluate(()=>tidelight.backend()),"webgpu");
        assert.equal(await page.evaluate(()=>tidelight.tier()),tier);
        assert.equal(await page.evaluate(()=>tidelight.mode()),6n);
        await page.waitForFunction(()=>tidelight.stage_tick()>12n);
        assert.equal(await page.evaluate(()=>tidelight.recorded()),!!take);
        const tap=(x)=>page.touchscreen.tap(x,54);
        await tap(389);
        const now=await page.evaluate(()=>Number(tidelight.stage_tick()));
        await tap(490);
        await page.waitForFunction(t=>Number(tidelight.stage_tick())===t+1,now);
        await tap(294);
        await page.waitForFunction(t=>Number(tidelight.stage_tick())===t,now);
        await tap(600);
        await page.waitForFunction(prev=>tidelight.recorded()!==prev,!!take);
        assert.equal(await page.evaluate(()=>Number(tidelight.stage_tick())),now);
        await tap(755);
        await page.waitForFunction(()=>tidelight.stage_tick()===0n);
        await tap(390);
        await page.waitForFunction(()=>tidelight.stage_tick()>=50n);
        const frame=await page.evaluate(()=>[Number(tidelight.stage_tick()),tidelight.error()]);
        if(captures)await page.screenshot({path:path.join(captures,"stage-"+tier+(take?"-replay":"")+".png")});
        assert.equal(frame[1],"");
        const prefix=stage.slice(0,stage.lastIndexOf("/")+1);
        if(prefix)assert.ok(seen.every(k=>k.startsWith(prefix)||k===take),seen.join(", "));
        assert.deepEqual(failures,[]);
        console.log("Web stage",stage,tier,"files",seen.length,"paused",now,"resumed",frame[0]);
        return seen;
    }catch(error){
        console.error("stage",stage,"failed",failures.slice(0,3),await page.evaluate(()=>[document.getElementById("load")?.textContent,globalThis.tidelight?.stage_tick(),globalThis.tidelight?.error()]).catch(()=>null));
        throw error;
    }finally{await page.close();}
}

// Package two distinct atlases under the same basename, then play them
// together. A dependency failure must leave the last valid catalog intact.
async function nestedStage(browser,dir) {
    const execFile = require("node:util").promisify(require("node:child_process").execFile);
    const temp = await fs.mkdtemp(path.join(require("node:os").tmpdir(), "tidelight-"));
    let server;
    try {
        const site = path.join(temp, "site"), content = path.join(temp, "content");
        await fs.mkdir(site);
        for (const file of ["tidelight.js", "tidelight_bg.wasm"]) {
            await fs.copyFile(path.join(dir,file),path.join(site,file));
        }
        if ((await fs.readdir(dir)).includes("snippets")) {
            await fs.cp(path.join(dir,"snippets"),path.join(site,"snippets"),{recursive:true});
        }
        const stage = "展厅/同名图集.xrstage";
        const actors = [], expected = [stage];
        const input = path.join(dir, "content");
        for (const [folder, source, sprite, x] of [
            ["场景 A", "pilot.xratlas", "hull", 390],
            ["场景 B", "props.xratlas", "crab", 890],
        ]) {
            const alias = folder + "/actor.xratlas";
            const atlas = await fs.readFile(path.join(input,source));
            const subdir = path.join(content,"展厅",folder);
            await fs.mkdir(subdir, {recursive:true});
            await fs.writeFile(path.join(subdir,"actor.xratlas"),atlas);
            actors.push({id:sprite,atlas:alias,sprite,at:[x,360]});
            expected.push("展厅/"+alias);
            for (const page of JSON.parse(atlas.toString("utf8")).pages) {
                await fs.copyFile(path.join(input,page.file),path.join(subdir,page.file));
                expected.push("展厅/"+folder+"/"+page.file);
            }
        }
        const writeScene = () => fs.writeFile(path.join(content,stage),JSON.stringify({duration:240,actors}));
        const pack = () => execFile(process.execPath, [
            require.resolve("../../examples/tidelight/stage.cjs"),site,
            path.join(dir,"ui.ttf"),path.join(dir,"font-license.txt"),"zh-CN",content,
        ]);
        await writeScene();
        await pack();
        const catalog = () => fs.readFile(path.join(site,"catalog.json"),"utf8");
        const good = await catalog();
        assert.deepEqual(JSON.parse(good).stages[stage],expected.sort());
        actors[0].atlas = "场景 A/missing.xratlas";
        await writeScene();
        await assert.rejects(pack(), /Missing dependency/);
        actors[0].atlas = "../actor.xratlas";
        await writeScene();
        await assert.rejects(pack(), /Invalid reference/);
        assert.equal(await catalog(),good);
        server = await siteServer(site);
        server.listen(0,"127.0.0.1");
        await once(server,"listening");
        const url = "http://127.0.0.1:" + server.address().port + "/";
        const received = await stageCheck(browser,url,null,stage,"desktop");
        assert.deepEqual(received.sort(),expected);
    } finally {
        server?.close();
        await fs.rm(temp,{recursive:true,force:true});
    }
}

async function main() {
    const dir=path.resolve(process.argv[2]);
    const captures=process.argv[3];
    if(captures) await fs.mkdir(captures,{recursive:true});
    const server=await siteServer(dir);
    server.listen(0,"127.0.0.1");
    await once(server,"listening");
    let browser;
    try{
        browser=await launch();
        const url="http://127.0.0.1:"+server.address().port+"/";
        const {pages,stages,campaign} = await (await fetch(url+"catalog.json")).json();
        const nested = ["impact/direction/sparks.xrvfxlib","impact/surface/sparks.xrvfxlib"];
        for (const name of nested) {
            assert.ok(stages["bridge.xrstage"].includes(name));
            assert.ok(campaign.includes(name));
        }
        const first=await (await fetch(url+"content/"+nested[0])).text();
        const second=await (await fetch(url+"content/"+nested[1])).text();
        assert.ok(first.includes("faceNormal") && first.includes("weapon"));
        assert.ok(second.includes("surfaceId"));
        assert.notEqual(first,second);
        for (const file of pages) {
            const response = await fetch(url+"content/"+file.split("/").map(encodeURIComponent).join("/"), {method:"HEAD"});
            assert.equal(response.status, 200, file);
            assert.ok(Number(response.headers.get("Content-Length")) > 0, file);
        }
        assert.equal((await fetch(url+"content/not-in-catalog.xrstage")).status, 404);
        await phone(browser,url,captures);
        await exercise(browser,url,captures);
        await stageCheck(browser,url,captures,"bridge.xrstage","mobile-cpu");
        await nestedStage(browser,dir);
    }finally{
        await browser?.close();
        server.close();
    }
}
main().catch(error=>{console.error(error);process.exitCode=1;});
