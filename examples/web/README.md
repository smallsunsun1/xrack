# XRack in Chrome

Use an XRack view in a page, or give the whole viewport to a game. The same
Rust runtime, layout, input router and renderer work in both cases. The
browser host is experimental. Its target is `wasm32-unknown-unknown`.

## Try it from a checkout

Use the repository Rust toolchain, rustup, Bazel and Chrome on macOS or Linux.
From the repository root run

```sh
bash examples/web/build.sh
python3 -m http.server 8080 --bind 127.0.0.1 --directory examples/web/pkg
```

- [Playground](http://127.0.0.1:8080/) mounts an [AOT counter](../../templates/rust/ui/counter.xr)
  next to a [Rust view](src/lib.rs). Click both, edit the text, then move
  the HTML slider. It sets a typed property on the [3D ring](scene.xr) and
  requests a redraw. The ring requires WebGPU.
- [Web API](http://127.0.0.1:8080/sdk.html) uses a generated JS class.
  Click Search, select a result, open a local text file, save it, and reload
  the page to exercise [typed bindings and browser services](../../bindings/web/README.md).
- [Beacon Relay](http://127.0.0.1:8080/relay.html) is the [existing .xr game](../beacon-relay/relay.xr)
  compiled for Chrome. Drive with WASD, follow the rover, and Shift-click a tile
  to route the drone. Both the tile map and the 3D stage use the same simulation.
- [Phase Lock](http://127.0.0.1:8080/workers.html) runs a [Rust game](../rust-native/src/lib.rs)
  and an independent counter in two dedicated workers. Match the moving cursor
  to the mint strip to lock a plate. Compare with [main-thread mode](http://127.0.0.1:8080/workers.html?main).

The build installs the target when missing. It installs a matching wasm-bindgen
CLI under `.tools/wasm-sdk` if needed. To skip the Bazel build, set `XRACKC` to
the absolute path of an existing **native** compiler from this checkout. Only
the resulting Wasm, JS and application files are needed on the server.

## Select a build

| Command | Directory | Scope |
| --- | --- | --- |
| `bash examples/web/build.sh 2d` | `pkg-2d` | WebGPU, 2D AOT and Rust views |
| `bash examples/web/build.sh 2d-gl` | `pkg-2d-gl` | Same controls plus WebGL 2 fallback |
| `bash examples/web/build.sh full` | `pkg` | Both backends, typed SDK example, WebGPU scenes and game |
| `bash examples/web/build.sh all` | All three | Reproducible size and behavior comparison |

Serve the selected directory in place of `pkg`. When both backends are included
the host probes for a WebGPU adapter before taking ownership of the canvas. If
the probe fails, it selects WebGL 2. A device failure after context creation is
reported to the caller. The compact 2D build reports a missing WebGPU adapter
instead of attempting to open an unavailable backend.

For an application outside this directory, start with the [Cargo manifest](Cargo.toml).
Use `xrack = { path = "path/to/xrack/crates/xrack", default-features = false }`
for the small 2D build. The following features are additive on the browser target.
Ordinary desktop builds retain their native renderer and format support.

| XRack feature | Browser capability |
| --- | --- |
| `webgl` | WebGL 2 backend, including shader translation |
| `web-3d` | SceneView3D projection, rendering and GPU resource preparation |
| `web-formats` | PDF and additional formats such as JPEG 2000 and ICNS |
| `web-shaders` | Custom 2D WGSL effects |

The 2D profile keeps text shaping, vector and image rendering, input, and DOM
semantics. Shared Rust types can still cause Cargo to compile 3D dependencies.
The comparison measures **linked browser output**. Cargo features unify across
dependencies, so check for a second dependency enabling defaults if the build
is larger than expected.

The example uses size optimization, full LTO, one codegen unit, abort-on-panic
and removal of the Wasm name section. For an additional size experiment, point
`WASM_OPT` at Binaryen's `wasm-opt` executable before running the script. Compare
compressed sizes as well as raw bytes. Binaryen can shrink the raw module and
increase its gzip size.

## Mount a Rust view

Use a `cdylib` with `wasm-bindgen`, `wasm-bindgen-futures`, `web-sys` and
`xrack`. The example uses the [Hack font](Hack-Regular.txt) from
`epaint_default_fonts`. Pass bytes and a face index for each font, or import
fonts in the .xr component. Supply fonts with the required glyph coverage for
your languages. The browser host does not enumerate system fonts.

```rust
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;
use xrack::ui::{Button, State, Window, app};
use xrack::web::{self, Options, WebApp};

#[wasm_bindgen]
pub async fn mount_counter(canvas: HtmlCanvasElement) -> Result<WebApp, JsValue> {
    let count = State::new(0);
    let view = app(move || Window::new().child(
        Button::new()
            .text(count.map(|n| format!("Count {n}")))
            .on_clicked(count.action(|n| *n += 1))
    ));
    let options = Options {
        fonts: vec![(epaint_default_fonts::HACK_REGULAR.to_vec(), 0)],
        ..Default::default()
    };
    web::mount(canvas, view, options).await
}
```

```js
import init, {mount_counter} from "./your_app.js";
await init();
const app = await mount_counter(document.querySelector("canvas"));
// After an external state change call app.request_redraw().
// When removing the component call app.free().
```

Keep the handle alive. Give the canvas a CSS width and height, placing borders
and padding on a wrapper. The host handles device pixel ratio, page scroll,
layout offsets, translation and positive axis-aligned scaling. Rotation and
skew need additional mapping. The browser schedules frames for input, timers
and animations. Changes from an external Rust task require a redraw request.

## Render on a worker

The [worker host](../../crates/xrack/src/web/worker.js) and [DOM adapter](../../crates/xrack/src/web/host.js)
are ordinary ES modules. The build copies them next to the [worker entry](entry.js)
and the Wasm package. A page using only worker views can load the small JS host
without instantiating XRack on the document thread.

```js
import {mountWorker} from "./worker.js";
const view = await mountWorker(canvas, new URL("./entry.js", location.href), {
    data: "counter",
    onError: console.error,
});
// view.worker is available for application messages.
// view.requestRedraw() wakes a sleeping view.
// view.free() removes DOM listeners and terminates the dedicated worker.
```

Construct the component inside the worker with `xrack::web::offscreen`. The
worker owns the Rust state, clock, canvas context, and WebGPU or WebGL device.
It uses its own animation callbacks. The WebGPU host allows at most two frames
per canvas waiting on the GPU queue. When the queue is full it retries on the
next refresh using the latest state. A private message port carries input,
resize and accessibility updates. The page owns DOM focus and the IME. Set
`captureWheel` when the worker should own scroll events. Browser defaults must
be decided before an asynchronous worker response arrives.

The game page uses `WebAssembly.compileStreaming` once. Both workers receive
the same compiled module through structured cloning. Only a single Wasm request
is needed. Each canvas can render concurrently. Each worker has separate Wasm
memory and GPU resources, so budget for the extra instances. This path needs neither
shared Wasm memory nor cross-origin isolation. A canvas can transfer only
once. Use a fresh HTML canvas after releasing a worker or switching host modes.
The example uses the main thread for synchronous clipboard events. Worker text
input supports paste, with browser-dependent IME behavior.

## Browser boundary and deployment

The host turns the visible items of a completed frame into an accessibility
tree with shared control roles, labels, values and supported actions. The
browser routes activation and editing back through the same captured XRack
targets. Password contents are omitted. Validate complex widgets with the
assistive technology used by your audience. This is a canvas host, with
neither a DOM layout engine for XRack controls nor a native window manager.

Serve the entire output folder including `snippets/`, with an
`application/wasm` MIME type. Use HTTPS outside localhost. Configure gzip or
Brotli on the server and keep the JS module and Wasm from the same build.
The native MLIR interpreter, native dialogs and OS plug-ins are outside this
browser path. The full scene example exercises WebGPU. Use WebGL 2 for 2D.

The Python preview server above serves uncompressed files. To prepare the
WebGPU-only module for a static host that serves precompressed resources, use
the same Brotli quality as the measurement script.

```sh
node - examples/web/pkg-2d/xrack_web_example_bg.wasm <<'JS'
const fs = require("node:fs");
const {brotliCompressSync, constants} = require("node:zlib");
const path = process.argv[2];
fs.writeFileSync(path + ".br", brotliCompressSync(fs.readFileSync(path), {
    params: {[constants.BROTLI_PARAM_QUALITY]: 11},
}));
JS
```

Keep the original URL ending in `.wasm`. For clients accepting Brotli, serve
the `.wasm.br` file with `Content-Type: application/wasm`, `Content-Encoding: br`
and `Vary: Accept-Encoding`. Serve the original file to other clients. Regenerate
the sidecar whenever you replace the module. Browser performance entries report
the compressed payload in `encodedBodySize` and its expanded size in
`decodedBodySize`.

## Reproduce the checks

```sh
rustup target add wasm32-unknown-unknown
cargo check --locked -p xrack --features game --target wasm32-unknown-unknown
bash examples/web/build.sh all
npm install --prefix .tools/web-tests --cache .tools/npm-cache --no-save --ignore-scripts playwright-core@1.62.1 typescript@5.9.3
export NODE_PATH="$PWD/.tools/web-tests/node_modules"
.tools/web-tests/node_modules/.bin/tsc --noEmit --strict --target es2022 --module esnext \
    --moduleResolution bundler --lib es2022,dom,esnext.disposable examples/web/tests/contracts.ts
for mode in 2d 2d-gl full; do node examples/web/test.cjs "$mode"; done
bash examples/web/build.sh contract
node tests/web/test.cjs
node examples/web/measure.cjs
```

The [standalone SDK consumer](../../tests/web) compiles its public interface
directly from .xr. It checks all eleven portable scalar types, signal lifetime,
globals, nested values, read-only fields, stale actions and password redaction.

The tests create a loopback server and launch headless Chrome. Set `XRACK_CHROME`
to an alternate executable. Only on isolated CI runners without a GPU,
`XRACK_SOFTWARE_GPU=1` opts into software adapters. Hardware runs additionally
play and restart the game on the main thread and in a worker, and sample worker
submissions during a short intentional main-thread stall.

The measurement script reports the Wasm byte count, gzip, Brotli, generated
JS size, artifact hash and repeated timings for a single 320 × 180 AOT counter.
Each sample uses a fresh browser context. The local server supplies the Brotli-compressed Wasm and the runner
verifies Chrome’s encoded response size. The first measurement ends
at WebGPU queue completion. The update measurement waits for two animation
callbacks and queue completion. Neither measures the monitor's display time.
Use `XRACK_WEB_ROUNDS=0` to collect sizes only.
