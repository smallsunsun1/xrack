// Dedicated-worker transport for XRack. Use one port per canvas so an app
// can exchange its own messages with the worker without protocol collisions.
import {attach, reserve, release} from "./host.js";

const channel = "xrack:canvas:1";

// Run on the page. A worker owns the canvas for its lifetime. To replace an
// already transferred application use a fresh HTMLCanvasElement.
export async function mountWorker(canvas, url, {data, signal, captureWheel = false, onError} = {}) {
    if (typeof canvas.transferControlToOffscreen !== "function" || typeof Worker === "undefined")
        throw new Error("Dedicated workers and OffscreenCanvas are required");
    signal?.throwIfAborted();
    if (!reserve(canvas)) throw new Error("This canvas already hosts an XRack application");
    const {port1, port2} = new MessageChannel();
    let controller, worker, failure;
    let closed = false;
    let editing = false;
    let initial = null;
    const dispose = () => {
        if (closed) return;
        closed = true;
        signal?.removeEventListener("abort", abort);
        controller?.detach();
        port1.close();
        port2.close();
        worker?.terminate();
        release(canvas);
    };
    const abort = () => {
        failure?.(signal.reason);
        dispose();
    };
    const fail = error => {
        if (closed) return;
        dispose();
        if (failure) failure(error);
        else if (onError) onError(error);
        else console.error(error);
    };
    const send = (op, ...args) => {
        if (!closed) port1.postMessage({op, args});
    };
    // Only the DOM thread can synchronously prevent a browser default. The
    // worker processes ordered input before painting its next display frame.
    const proxy = {
        remote: true,
        frame() { send("wake"); return -1; },
        free() {},
        editing() { return editing; },
        semantics() { const snapshot = initial; initial = null; return snapshot; },
        access(...args) { send("access", ...args); return true; },
        wheel(...args) { send("wheel", ...args); return captureWheel; },
        key(...args) {
            send("key", ...args);
            const [key,, mask] = args;
            return !(mask & 16) && (editing || [" ", "Enter", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"].includes(key));
        },
    };
    let dimensions;
    proxy.resize = (w, h, scale) => {
        if (dimensions && dimensions[0] === w && dimensions[1] === h && dimensions[2] === scale) return;
        dimensions = [w, h, scale];
        send("resize", ...dimensions);
    };
    for (const op of ["focus", "pause", "pointer", "composition", "insert"])
        proxy[op] = (...args) => send(op, ...args);

    try {
        worker = new Worker(url, {type: "module", name: "XRack " + (canvas.id || "view")});
        signal?.addEventListener("abort", abort, {once:true});
        const backend = await new Promise((resolve, reject) => {
            failure = reject;
            worker.onerror = event => fail(new Error(event.message || "Could not start XRack worker"));
            port1.onmessageerror = () => fail(new Error("Unreadable XRack worker message"));
            port1.onmessage = event => {
                const msg = event.data;
                if (closed) return;
                if (msg.type === "error") return fail(new Error(msg.message));
                if (msg.type === "ready") {
                    try {
                        const surface = canvas.transferControlToOffscreen();
                        port1.postMessage({surface, data}, [surface]);
                    } catch (e) { fail(e); }
                } else if (msg.type === "mounted") {
                    resolve(msg.backend);
                } else if (msg.type === "state") {
                    editing = msg.editing;
                    if (controller) controller.presented(msg.snapshot);
                    else initial = msg.snapshot;
                }
            };
            worker.postMessage({channel, port:port2}, [port2]);
        });
        signal?.throwIfAborted();
        controller = attach(canvas, proxy);
        failure = null;
        return {backend, worker, requestRedraw:controller.schedule, free:dispose};
    } catch (e) {
        dispose();
        throw e;
    }
}

// Run once in the worker entry module. Construct the Wasm instance here, not
// on the page. requestAnimationFrame and GPU submission stay on this thread.
export function serveWorker(factory) {
    function connect(event) {
        if (event.data?.channel !== channel) return;
        self.removeEventListener("message", connect);
        const port = event.data.port;
        let surface, view;
        let raf = null, timer = null, paused = true, editing = false;
        const fail = error => {
            cancel();
            paused = true;
            port.postMessage({type:"error", message:String(error?.stack || error)});
        };
        function cancel() {
            if (raf !== null) cancelAnimationFrame(raf);
            if (timer !== null) clearTimeout(timer);
            timer = raf = null;
        }
        function requestRedraw() {
            if (paused || raf !== null) return;
            if (timer !== null) clearTimeout(timer);
            timer = null;
            raf = requestAnimationFrame(draw);
        }
        function draw() {
            raf = null;
            try {
                const delay = view.frame();
                const snapshot = view.semantics();
                const next = view.editing();
                if (snapshot || next !== editing) {
                    editing = next;
                    port.postMessage({type:"state", snapshot, editing});
                }
                if (delay >= 0) {
                    if (delay <= 16) requestRedraw();
                    else timer = setTimeout(requestRedraw, Math.min(delay, 2147483647));
                }
            } catch (e) { fail(e); }
        }
        function input({data: {op, args}}) {
            try {
                switch (op) {
                case "pause":
                    paused = true;
                    cancel();
                    view.pause();
                    break;
                case "resize": {
                    const [w, h, scale] = args;
                    if (surface.width !== w) surface.width = w;
                    if (surface.height !== h) surface.height = h;
                    view.resize(w, h, scale);
                    break;
                }
                case "wake":
                    paused = false;
                    requestRedraw();
                    break;
                case "focus": case "key": case "pointer": case "wheel":
                case "composition": case "insert": case "access":
                    view[op](...args);
                    requestRedraw();
                    break;
                }
            } catch (e) { fail(e); }
        }
        port.onmessage = async ({data}) => {
            try {
                surface = data.surface;
                view = await factory(surface, data.data, requestRedraw);
                port.onmessage = input;
                port.postMessage({type:"mounted", backend:view.backend()});
            } catch (e) { fail(e); }
        };
        port.postMessage({type:"ready"});
    }
    self.addEventListener("message", connect);
}
