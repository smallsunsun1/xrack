import init, {worker_view} from "./xrack_web_example.js";
import {serveWorker} from "./worker.js";

serveWorker(async (canvas, data, requestRedraw) => {
    // A single-canvas embedder can also pass a view name and let us load Wasm.
    const {kind, module} = typeof data === "string" ? {kind: data} : data;
    await init(module ? {module_or_path: module} : undefined);
    const app = await worker_view(canvas, kind);
    // This optional application channel is independent from the XRack input port.
    self.onmessage = event => {
        if (event.data === "frames")
            self.postMessage({frames: Number(app.submitted_frames()), backend: app.backend()});
        if (event.data === "redraw") requestRedraw();
        if (event.data === "sample") {
            const samples = [];
            const sample = () => samples.push([performance.timeOrigin + performance.now(), Number(app.submitted_frames()), app.pending_frames()]);
            sample();
            self.postMessage({ready:true});
            const timer = setInterval(() => {
                sample();
                if (samples.length === 13) {
                    clearInterval(timer);
                    self.postMessage({samples});
                }
            }, 60);
        }
    };
    return app;
});
