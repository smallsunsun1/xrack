// Serve only Tidelight's staged public files. The development server binds
// exclusively to loopback and needs no package manager or third-party modules.
const {createServer} = require("node:http");
const {createReadStream} = require("node:fs");
const {realpath,stat} = require("node:fs/promises");
const {join,sep} = require("node:path");
const {spawn} = require("node:child_process");

const mime = {
    html:"text/html; charset=utf-8", js:"text/javascript; charset=utf-8",
    wasm:"application/wasm", wav:"audio/wav", png:"image/png", ttf:"font/ttf",
    txt:"text/plain; charset=utf-8", json:"application/json",
};
const files = /^(?:index\.html|catalog\.json|ui\.ttf|font-license\.txt|tidelight(?:\.js|_bg\.wasm)|snippets\/(?:[a-z0-9_-]+\/)*[a-z0-9_-]+\.js|content\/[a-z0-9_-]+\.(?:xratlas|xrworld|xrchunk|xrvfx|xrvfxlib|xrwater|png|wav))$/i;

async function start(){
    const root = await realpath(__dirname);
    await Promise.all(["index.html","catalog.json","tidelight_bg.wasm"].map(name=>stat(join(root,name))));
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
            if(!files.test(relative)) throw Error("Unknown route");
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
start().catch(e=>{console.error(e.message);process.exitCode=1;});
