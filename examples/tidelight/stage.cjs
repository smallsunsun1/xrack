// Assemble content beside the wasm-bindgen output. Run again after art changes.
// The font and its redistribution terms travel together outside the module.
const fs = require("node:fs");
const path = require("node:path");

const [destination, font, license, language = "en-US"] = process.argv.slice(2);
if (!destination || !font || !license || !["en-US", "zh-CN"].includes(language)) {
    throw Error("node stage.cjs <site> <font.ttf> <license> [en-US|zh-CN]");
}
const site = fs.realpathSync(destination);
const source = path.join(__dirname, "content");
const content = path.join(site, "content");
const wasm = fs.readFileSync(path.join(site, "tidelight_bg.wasm"));
if (!fs.existsSync(path.join(site, "tidelight.js")) || site === __dirname || site === source) {
    throw Error("Choose an independent wasm-bindgen output directory");
}
// Keep the web and native players on the same content inventory.
const native = JSON.parse(fs.readFileSync(path.join(__dirname, "release.json"), "utf8"));
const contentTree = native.chunks.core.find(item => item.tree === "tide-content");
const extensions = new Set(contentTree.extensions);
const pages = fs.readdirSync(source).sort();
if (!pages.length || pages.some(file => !/^[a-z0-9_-]+\.[a-z0-9]+$/i.test(file) ||
    !extensions.has(path.extname(file).toLowerCase()))) {
    throw Error("Unexpected Tidelight content");
}
fs.mkdirSync(content, {recursive: true});
if (fs.realpathSync(content) === fs.realpathSync(source)) throw Error("Destination resolves to source content");
let total = 0;
for (const file of pages) {
    const bytes = fs.readFileSync(path.join(source, file));
    if (!bytes.length || wasm.indexOf(bytes) !== -1) throw Error("Empty or embedded page " + file);
    fs.writeFileSync(path.join(content, file), bytes);
    total += bytes.length;
}
fs.copyFileSync(font, path.join(site, "ui.ttf"));
fs.copyFileSync(license, path.join(site, "font-license.txt"));
fs.copyFileSync(path.join(__dirname, "index.html"), path.join(site, "index.html"));
fs.copyFileSync(path.join(__dirname, "serve.cjs"), path.join(site, "serve.cjs"));
fs.writeFileSync(path.join(site, "catalog.json"), JSON.stringify({pages, language}, null, 2)+"\n");
console.log("External content", pages.length, "files", total, "bytes");
