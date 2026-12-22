const assert = require("node:assert/strict");

// Read Chromium's actual accessibility output as well as testing DOM actions.
module.exports = async function accessibility(page) {
    const cdp = await page.context().newCDPSession(page);
    const read = async () => (await cdp.send("Accessibility.getFullAXTree")).nodes
        .filter(node => !node.ignored).map(node => [node.role.value, node.name?.value]);
    const nodes = await read();
    for (const [role, name] of [["button", "Increment"], ["textbox", "Enter a name"]])
        assert(nodes.some(([r,n]) => r === role && n === name), "Missing " + role + " " + name);
    const input = page.locator("[data-index][role=textbox]");
    await input.evaluate(el => {
        el.value = "Edited via accessibility";
        el.dispatchEvent(new Event("input", {bubbles:true}));
    });
    assert.equal(await page.evaluate(() => demo.apps.get("native").text()), "Edited via accessibility");
    const button = page.getByRole("button", {name:"Increment",exact:true});
    await button.evaluate(el => el.click());
    assert.equal(await page.evaluate(() => Number(demo.apps.get("counter").count())), 2);
    await page.getByText("Count: 2",{exact:true}).waitFor({state:"attached"});
    assert((await read()).some(([r,n]) => r === "StaticText" && n === "Count: 2"));
    await cdp.detach();
};
