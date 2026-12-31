// Assemble content beside the wasm-bindgen output. Run again after art changes.
// The font and its redistribution terms travel together outside the module.
const fs = require("node:fs");
const path = require("node:path");

const {validPage} = require("./serve.cjs");
const [destination, font, license, language = "en-US", input] = process.argv.slice(2);
if (!destination || !font || !license || !["en-US", "zh-CN"].includes(language)) {
    throw Error("node stage.cjs <site> <font.ttf> <license> [en-US|zh-CN] [content-root]");
}
const site = fs.realpathSync(destination);
const source = fs.realpathSync(input || path.join(__dirname, "content"));
const content = path.join(site, "content");
const wasm = fs.readFileSync(path.join(site, "tidelight_bg.wasm"));
if (!fs.existsSync(path.join(site, "tidelight.js")) || site === __dirname || site === source) {
    throw Error("Choose an independent wasm-bindgen output directory");
}
// Keep the web and native players on the same content inventory.
const native = JSON.parse(fs.readFileSync(path.join(__dirname, "release.json"), "utf8"));
const contentTree = native.chunks.core.find(item => item.tree === "tide-content");
const extensions = new Set(contentTree.extensions);
const pages = [], names = new Map();
function inventory(dir,prefix) {
    for(const entry of fs.readdirSync(dir,{withFileTypes:true})) {
        const file=prefix+entry.name;
        if (!validPage(file) || entry.isSymbolicLink()) throw Error("Invalid resource path "+file);
        const portable=file.normalize("NFC").toLowerCase();
        if(names.has(portable)) throw Error("Duplicate resource names: "+file+" and "+names.get(portable));
        names.set(portable,file);
        if(entry.isDirectory()) {
            inventory(path.join(dir,entry.name),file+"/");
        }else if(entry.isFile() && extensions.has(path.extname(file).toLowerCase())) {
            pages.push(file);
        }else if(!entry.isFile()){
            throw Error("Expected an ordinary file: "+file);
        }
    }
}
if (site.startsWith(source+path.sep) || source.startsWith(content+path.sep)) {
    throw Error("Choose separate source and destination trees");
}
inventory(source,"");
pages.sort();
if (!pages.length) throw Error("No publishable content");
const files=new Set(pages);
const documents=new Map();
// Follow typed references only. An actor ID, binding value or marker label
// can have the same spelling as an asset without becoming a dependency.
function closure(roots){
    const pending=roots.map(file=>[file,path.posix.dirname(file)]);
    const found=new Set(), traversed=new Set();
    while(pending.length){
        const [file,base]=pending.pop();
        const identity=JSON.stringify([file,base]);
        if(traversed.has(identity)) continue;
        traversed.add(identity);
        found.add(file);
        const doc=documents.get(file);
        if(!doc)continue;
        const add=(name,shared=false)=>{
            if(name===undefined||name===null)return;
            if(!validPage(name))throw Error("Invalid reference in "+file);
            const target=path.posix.join(base,name);
            if(!files.has(target))throw Error("Missing dependency of "+file+": "+target);
            // Nested effect libraries use their owning graph's root.
            pending.push([target,shared?base:path.posix.dirname(target)]);
        };
        switch(path.posix.extname(file).toLowerCase()){
        case ".xrstage":
            add(doc.map);add(doc.background);add(doc.water?.file);
            for (const actor of doc.actors||[])add(actor.atlas);
            for (const cast of doc.casts||[])add(cast.skill);
            for (const page of Object.values(doc.geometry||{}))add(page.file);
            break;
        case ".xrskill":
            add(doc.graph);add(doc.class);
            for (const cue of doc.cues||[])add(cue.action.Sound?.file);
            break;
        case ".xrworld":
            add(doc.atlas);add(doc.light_map);
            for (const section of doc.irradiance||[])add(section.file);
            for (const region of doc.chunks||[])add(region[1]);
            break;
        case ".xratlas":
            for(const page of doc.pages||[])add(page.file);
            break;
        case ".xrvfx":
        case ".xrvfxlib":
            for(const key of Object.values(doc.imports||{}))add(key,true);
            for(const layer of doc.emitters||[]){
                for(const output of layer.outputs||[])add(output.Sprite?.sheet?.image);
            }
            break;
        }
    }
    return [...found].sort();
}
let total=0;
const directory=path.resolve(content);
for (const file of pages) {
    const bytes = fs.readFileSync(path.join(source,file));
    if (!bytes.length || wasm.indexOf(bytes)!==-1) throw Error("Empty or embedded page "+file);
    if(/\.(?:xrstage|xrskill|xrworld|xratlas|xrvfx|xrvfxlib)$/i.test(file)){
        documents.set(file,JSON.parse(bytes.toString("utf8")));
    }
    total+=bytes.length;
}
const stages=Object.fromEntries(pages.filter(f=>f.endsWith(".xrstage")).map(f=>[f,closure([f])]));
const campaign=closure(pages.filter(f=>!f.includes("/") && !/\.(?:xrstage|xrskill|xrtake|xrchunk|xrlight)$/i.test(f)));
fs.mkdirSync(content,{recursive:true});
if(fs.realpathSync(content)!==directory || directory===source)throw Error("Invalid site directory");
for (const file of pages) {
    let parent=directory;
    for(const segment of file.split("/").slice(0,-1)){
        parent=path.join(parent,segment);
        if(!fs.existsSync(parent))fs.mkdirSync(parent);
        if(fs.lstatSync(parent).isSymbolicLink() || fs.realpathSync(parent)!==parent)throw Error("Linked site folder");
    }
    const dest=path.join(directory,file);
    if(fs.lstatSync(dest,{throwIfNoEntry:false})?.isSymbolicLink())throw Error("Linked site file");
    fs.copyFileSync(path.join(source,file),dest);
}
fs.copyFileSync(font, path.join(site, "ui.ttf"));
fs.copyFileSync(license, path.join(site, "font-license.txt"));
fs.copyFileSync(path.join(__dirname, "index.html"), path.join(site, "index.html"));
fs.copyFileSync(path.join(__dirname, "serve.cjs"), path.join(site, "serve.cjs"));
fs.writeFileSync(path.join(site, "catalog.json"), JSON.stringify({pages, language, stages, campaign}, null, 2)+"\n");
console.log("External content", pages.length, "files", total, "bytes");
