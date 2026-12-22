const assert = require("node:assert/strict");

module.exports = async function relayGame(browser, url, software) {
    const page = await browser.newPage({viewport:{width: 950, height: 720}});
    const errors = [];
    page.on("pageerror", e=>errors.push(String(e)));
    page.on("console", e=>{
        if (e.type()==="error" || /validation error|invalid shader/i.test(e.text())) errors.push(e.text());
    });
    page.setDefaultTimeout(software ? 120000 : 30000);
    try {
        await page.goto(url+"relay.html");
        await page.waitForFunction(() => window.relay || !document.querySelector("output").textContent.includes("Starting"));
        assert.equal(errors.length, 0, errors.join("\n"));
        await page.waitForFunction(() => relay.tick > 0n);
        const canvas=page.locator("canvas");
        await canvas.click({position:{x:170,y:148}, modifiers:["Shift"]});
        await page.waitForFunction(() => relay.droneX !== 2 || relay.droneY !== 4);
        await canvas.click({position:{x:94,y:142}});
        await page.keyboard.down("ArrowRight");
        await page.waitForFunction(() => relay.playerX > 1.1);
        await page.keyboard.up("ArrowRight");
        await page.evaluate(() => {
            relay.reset();
            relay.steer(0n,1n);
        });
        await page.waitForFunction(() => relay.tick > 9n);
        assert(await page.evaluate(() => Math.abs(relay.playerY-2.2) < 1e-6 && relay.playerX === 1), "wall collision");
        if (!software) {
            const pixels = async (x, width) => {
                const bounds=await canvas.boundingBox();
                return page.screenshot({clip:{x:bounds.x+x,y:bounds.y+92,width,height:258}});
            };
            await page.evaluate(() => { relay.paused = true; });
            const before = [await pixels(24,364), await pixels(412,364)];
            await page.evaluate(() => {
                relay.reset();
                relay.steer(1n,0n);
                relay.sendDrone(12n);
            });
            await page.waitForFunction(() => relay.beacons === 1n);
            await page.evaluate(() => { relay.paused = true; });
            assert(!before[0].equals(await pixels(24,364)), "2D tile map should reflect the move");
            assert(!before[1].equals(await pixels(412,364)), "3D stage should reflect the move");
            await canvas.click({position:{x:662,y:428}});
            await page.waitForFunction(() => relay.followCamera);

            // Same route as the native AOT/interpreter GameClock fixture. Change
            // direction on frame boundaries so this is independent of refresh rate.
            await page.evaluate(() => {
                relay.steer(-1n,0n);
                relay.paused = false;
                let leg = 0;
                const follow = () => {
                    if (!relay.playing) return;
                    if (leg === 0 && relay.playerX <= 3.10) {
                        relay.steer(0n,1n);
                        leg++;
                    } else if (leg === 1 && relay.beacons === 2n) {
                        relay.steer(0n,-1n);
                        leg++;
                    } else if (leg === 2 && relay.playerY <= 1.10) {
                        relay.steer(1n,0n);
                        leg++;
                    }
                    requestAnimationFrame(follow);
                };
                requestAnimationFrame(follow);
            });
            await page.waitForFunction(() => relay.beacons === 3n && !relay.playing);
            await canvas.click({position:{x:588,y:383}});
            await page.waitForFunction(() => relay.playing && relay.beacons === 0n);
        }
        await page.evaluate(() => relay.free());
        assert.equal(errors.length, 0, errors.join("\n"));
        console.log("Beacon Relay", software ? "movement and collision passed" : "2D/3D playthrough and restart passed");
    } catch (e) {
        if (errors.length) console.error(errors.join("\n"));
        throw e;
    } finally {
        await page.close();
    }
};
