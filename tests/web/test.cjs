// Exercise an independent Cargo consumer with no handwritten bindings.
const assert = require("node:assert/strict");
const {join} = require("node:path");
const {createServer, launch} = require("../../examples/web/tests/browser.cjs");

async function main() {
    const server = createServer(join(__dirname, "pkg"));
    let browser;
    try {
        await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
        browser = await launch();
        const page = await browser.newPage();
        page.setDefaultTimeout(90000);
        const errors = [];
        page.on("pageerror", e => errors.push(String(e)));
        page.on("console", e => { if (e.type() === "error") errors.push(e.text()); });
        await page.goto("http://127.0.0.1:" + server.address().port + "/empty");
        const result = await page.evaluate(async () => {
            const sdk = await import("./xrack_browser_consumer.js");
            await sdk.default();
            const app = await sdk.Sample.mount(document.querySelector("canvas"));
            window.contract = app;
            const row = {
                longName: "Ångström", position: {x:1,y:2}, height:56, code:-(1n<<63n),
                active:true, weights:[1n,3n], when:{year:2024,month:2,day:29},
                at:{hour:22,minute:15,second:1}, theme:"dark", pos:{x:3,y:4,z:5},
                tint:0x12345678, fraction:1.37
            };
            const data = x => JSON.stringify(x, (_,v) => typeof v === "bigint" ? v + "n" : v);
            app.settingsLocaleName = "zh-CN";
            app.markers = [row];
            app.notice = {tag:"Fault", fields:{fields:901n,outCode:"E01"}};
            const notice = app.notice;
            app.notice = {tag:"Item", values:[row]};
            const roundTrip = [app.markers[0], app.notice.values[0], app.echo(row)]
                .every(value => data(row) === data(value));
            let events = 0;
            const sub = app.onSeen(value => { if (data(value) === data(row)) events++; });
            app.showIt(row);
            sub.free();
            app.showIt(row);
            app.surfaceTint = 0xffaf00ff;
            app.distance = 8.25;
            app.theme = "light";
            app.alarm = row.at;
            app.selectedDate = row.when;
            let invalid = 0;
            for (const write of [
                () => app.alarm = {...row.at, hour:24},
                () => app.selectedDate = {...row.when, year:2025},
                () => app.theme = "sepia",
                () => app.distance = NaN,
                () => app.surfaceTint = -1,
                () => app.surfaceTint = 2**32,
            ]) {
                try { write(); } catch { invalid++; }
            }
            return [roundTrip, events, invalid, app.settingsLocaleName, app.surfaceTint,
                app.distance, app.theme, app.alarm.hour, app.selectedDate.day,
                String(notice.fields.fields), String(app.total)];
        });
        assert.deepEqual(result, [true,1,6,"zh-CN",0xffaf00ff,8.25,"light",22,29,"901","1"]);
        const button = page.getByRole("button", {name:"Apply"});
        assert.equal(await button.getAttribute("aria-disabled"), "true");
        const stale = await button.elementHandle();
        await button.evaluate(el => el.click());
        assert.equal(await page.evaluate(() => contract.presses), 0n);
        const toggle = page.getByRole("checkbox", {name:"Allow changes"});
        await toggle.evaluate(el => el.click());
        await page.waitForFunction(() => contract.allow && document.querySelector("[role=checkbox]").ariaChecked === "true");
        await stale.evaluate(el => el.click());
        assert.equal(await page.evaluate(() => contract.presses), 0n);
        await button.evaluate(el => el.click());
        await page.waitForFunction(() => document.querySelector('[aria-live="polite"]')?.textContent === "Applied 1");
        const slider = page.getByRole("slider", {name:"Level"});
        assert.equal(await slider.inputValue(), "10.25");
        await slider.evaluate(el => el.dispatchEvent(new KeyboardEvent("keydown",
            {key:"ArrowUp", bubbles:true, cancelable:true})));
        // The handler commits the property synchronously. The DOM mirror
        // receives the corresponding frame on the next animation callback.
        await page.waitForFunction(() => contract.amount === 10.75 &&
            document.querySelector('[role="slider"]').valueAsNumber === contract.amount);
        assert.equal(await slider.getAttribute("aria-valuenow"), "10.75");
        await slider.evaluate(el => el.dispatchEvent(new KeyboardEvent("keydown",
            {key:"ArrowDown", bubbles:true, cancelable:true})));
        await page.waitForFunction(() => contract.amount === 10.25 &&
            document.querySelector('[role="slider"]').valueAsNumber === contract.amount);
        await slider.evaluate(el => {
            el.value = "37";
            el.dispatchEvent(new Event("input",{bubbles:true}));
        });
        assert.equal(await page.evaluate(() => contract.amount),37);
        assert.equal(await page.locator("input[type=password]").inputValue(),"");
        assert(!await page.evaluate(() => document.body.innerHTML.includes("not-for-dom")));
        await page.evaluate(() => contract.free());
        assert.equal(errors.length,0,errors.join("\n"));
        console.log("11 scalar types, globals, records, enums, signals and semantic controls passed");
    } finally {
        await browser?.close();
        server.close();
    }
}
main().catch(e=>{console.error(e);process.exitCode=1});
