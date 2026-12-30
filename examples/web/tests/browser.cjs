const {open, readFile} = require("node:fs/promises");
const http = require("node:http");
const {join} = require("node:path");
const {chromium} = require("playwright-core");

function packagePath(mode) {
    return join(__dirname, "..", mode === "full" ? "pkg" : "pkg-" + mode);
}

function createServer(site, encodedWasm) {
    const mime = {json: "application/json", html: "text/html", js: "text/javascript", wasm: "application/wasm", xra: "application/octet-stream", ttf: "font/ttf", png: "image/png", wav: "audio/wav"};
    return http.createServer(async (request, response) => {
        const path = request.url.split("?")[0];
        if (path === "/empty") {
            response.writeHead(200, {"Content-Type":"text/html"});
            response.end('<!doctype html><link rel="icon" href="data:,"><canvas style="width:320px;height:180px"></canvas>');
            return;
        }
        if (path === "/echo" && request.method === "POST") {
            response.writeHead(200, {"Content-Type":"application/octet-stream"});
            request.pipe(response);
            return;
        }
        const file = path === "/" ? "index.html" : path.slice(1);
        try {
            if (!/^[a-z0-9_/-]+\.(html|js|wasm|json|xra|xratlas|xrworld|xrchunk|xrvfx|xrvfxlib|xrwater|png|wav|ttf)$/i.test(file)) throw Error("unknown asset");
            if (encodedWasm && file === "xrack_web_example_bg.wasm" &&
                request.headers["accept-encoding"]?.split(/, */).includes("br")) {
                response.writeHead(200, {"Content-Type": mime.wasm, "Content-Encoding":"br",
                    "Content-Length":encodedWasm.length, "Vary":"Accept-Encoding"});
                response.end(encodedWasm);
                return;
            }
            if (file.endsWith(".xra")) {
                // A large game should not need a second copy in the test server.
                const handle = await open(join(site, file), "r");
                const stream = handle.createReadStream();
                stream.on("error", error => response.destroy(error));
                response.on("close", () => stream.destroy());
                response.writeHead(200, {"Content-Type": mime.xra});
                stream.pipe(response);
                return;
            }
            const bytes = await readFile(join(site, file));
            response.writeHead(200, {"Content-Type": mime[file.split(".").pop()] || mime.xra});
            response.end(bytes);
        } catch {
            response.writeHead(404).end();
        }
    });
}

function launch() {
    const args = [];
    if (process.env.XRACK_SOFTWARE_GPU === "1") {
        args.push("--enable-unsafe-webgpu", "--enable-unsafe-swiftshader", "--use-angle=swiftshader");
        // Headless Linux Chrome needs a Vulkan backing for the shared images
        // used by WebGPU and the compositor. ANGLE alone only selects GL.
        if (process.platform === "linux") {
            args.push("--use-vulkan=swiftshader", "--enable-features=Vulkan");
        }
    }
    return chromium.launch({
        ...(process.env.XRACK_CHROME ? {executablePath: process.env.XRACK_CHROME} : {channel: "chrome"}),
        args,
    });
}

module.exports = {createServer, launch, packagePath};
