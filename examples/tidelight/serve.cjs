// Serve only Tidelight's staged public files. The development server binds
// exclusively to loopback and needs no package manager or third-party modules.
const {createServer} = require("node:http");
const {createReadStream} = require("node:fs");
const {realpath,stat,readFile} = require("node:fs/promises");
const {join,sep} = require("node:path");
const {spawn} = require("node:child_process");

const mime = {
    html:"text/html; charset=utf-8", js:"text/javascript; charset=utf-8",
    wasm:"application/wasm", wav:"audio/wav", png:"image/png", ttf:"font/ttf",
    txt:"text/plain; charset=utf-8", json:"application/json",
};
const files = /^(?:index\.html|catalog\.json|ui\.ttf|font-license\.txt|tidelight(?:\.js|_bg\.wasm)|snippets\/(?:[a-z0-9_-]+\/)*[a-z0-9_-]+\.js)$/i;

async function siteServer(folder){
    const root = await realpath(folder);
    const catalog = JSON.parse(await readFile(join(root,"catalog.json"), "utf8"));
    const pages = new Set(catalog.pages.map(name=>{
        if (typeof name !== "string" || !/^[a-z0-9_-]+\.[a-z0-9]+$/i.test(name)) {
            throw Error("Invalid content name");
        }
        return "content/"+name;
    }));
    await Promise.all(["index.html","tidelight_bg.wasm"].map(name=>stat(join(root,name))));
    const server = createServer(async (request,response)=>{
        try{
            if (!["GET","HEAD"].includes(request.method)) {
                response.writeHead(405,{Allow:"GET, HEAD"}).end();
                return;
            }
            if (request.headers.host !== "127.0.0.1:"+server.address().port) {
                response.writeHead(421).end();
                return;
            }
            const relative = request.url.split("?")[0].slice(1) || "index.html";
            if(!files.test(relative) && !pages.has(relative)) throw Error("Unknown route");
            const path = await realpath(join(root,relative));
            if(!path.startsWith(root+sep)) throw Error("External file");
            const info = await stat(path);
            if (!info.isFile()) throw Error("Expected a file");
            response.writeHead(200,{
                "Content-Type":mime[relative.split(".").pop()] || "application/octet-stream",
                "Content-Length":info.size, "Cache-Control":"no-cache",
                "X-Content-Type-Options":"nosniff", "Cross-Origin-Resource-Policy":"same-origin",
            });
            if(request.method==="HEAD"){response.end();return;}
            const stream=createReadStream(path);
            stream.on("error",()=>response.destroy());
            response.on("close",()=>stream.destroy());
            stream.pipe(response);
        }catch{
            response.writeHead(404).end();
        }
    });
    return server;
}

async function start(){
    const server = await siteServer(__dirname);
    server.listen(0,"127.0.0.1",()=>{
        const base="http://127.0.0.1:"+server.address().port+"/";
        const address=base+(process.argv.includes("--en")?"?lang=en-US":"");
        console.log(address);
        console.log("Keep this window open during play. Press Ctrl+C when finished.");
        if (process.argv.includes("--open") && process.platform==="win32") {
            const browser=spawn("rundll32.exe", ["url.dll,FileProtocolHandler",address],
                {windowsHide:true,stdio:"ignore",detached:true});
            browser.on("error",()=>console.log("Open the local address in your WebGPU browser."));
            browser.unref();
        }
    });
}
module.exports = {siteServer};
if (require.main === module) {
    start().catch(e=>{console.error(e.message);process.exitCode=1;});
}
