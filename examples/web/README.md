# XRack on the Web

This experimental host mounts an XRack component into an existing HTML canvas.
The page runs the [Cargo starter counter](../../templates/rust/ui/counter.xr)
and a [pure Rust view](src/lib.rs) side by side. Each canvas has its own state,
input routing and lifetime. XRack draws the controls and handles layout in Wasm.

On WebGPU there is also a [procedural 3D ring](scene.xr). Its HTML slider
calls `RingView::rotate`, sets the typed `angle` property on the compiled
component, and asks the host to redraw. The WebGL 2 example runs the two
2D interfaces only.

## Run the example

Use the repository Rust toolchain, rustup, Bazel and a recent Chrome. From the
repository root, run the following commands on macOS or Linux.

```sh
bash examples/web/build.sh
python3 -m http.server 8080 --bind 127.0.0.1 --directory examples/web/pkg
```

Open [localhost](http://127.0.0.1:8080/). Increment the counter, type into the
Rust field, and resize the window. Use the links below the canvases to force
WebGPU or WebGL 2. Automatic selection checks for a WebGPU adapter before
creating the surface. If the adapter is unavailable it selects WebGL 2.
A device error after surface creation is reported to the caller.

The script installs the Wasm target when missing and builds a matching
wasm-bindgen CLI under `.tools/wasm-sdk` if the current CLI does not match the
repository lock. Set `XRACKC` to an absolute path to an existing native
compiler from this checkout to skip the Bazel build. The native compiler runs
in [build.rs](build.rs) before the Wasm link. Only the resulting code and
assets are needed in the browser.

## Embed your own view

Create a Cargo library with `crate-type = ["cdylib"]`. The [manifest](Cargo.toml)
shows the dependencies. A pure Rust application can omit the build script and
`xrack-build`. A declarative application can pass the generated component
instance directly to `mount`. Keep the returned handle for the lifetime of
the canvas.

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
// Call app.request_redraw() after external changes to shared Rust state.
// When removing the component, call app.free().
```

- Set explicit CSS width and height. Use a wrapper for borders and padding.
  Device pixel ratio changes, scrolling, translation and positive axis-aligned
  scaling are handled by the host. Rotation and skew require additional mapping.
- Fonts must come from the application. Supply face bytes and collection indices
  in `Options` or import the font in the .xr file. The demo embeds [Hack](Hack-Regular.txt).
  Add fonts with the desired glyph coverage before shipping localized content.
- The host schedules animation frames and timer wakeups. Call `request_redraw`
  after changing state from an asynchronous task or another host callback.
- Serve the entire `pkg` folder including `snippets/` and use `application/wasm`
  for Wasm files. Use HTTPS outside localhost and enable compression on your server.
- This path targets `wasm32-unknown-unknown` with a browser DOM. The desktop
  event loop, live MLIR interpreter, OS dialogs, native plug-ins and full
  DOM accessibility are outside its scope. Browser IME, touch keyboards,
  clipboard permissions and GPU limits vary by device.

## Reproduce the checks

```sh
rustup target add wasm32-unknown-unknown
cargo check --locked -p xrack --target wasm32-unknown-unknown
cargo check --locked -p xrack --features game --target wasm32-unknown-unknown
bash examples/web/build.sh
npm install --prefix .tools/web-tests --no-save --ignore-scripts playwright-core@1.62.1
NODE_PATH="$PWD/.tools/web-tests/node_modules" node examples/web/test.cjs
```

The test starts a temporary loopback HTTP server and launches headless Chrome.
Set `XRACK_CHROME` to select a specific browser executable. On an isolated CI
runner with no GPU, `XRACK_SOFTWARE_GPU=1` enables Chrome's software adapters.
The browser checks cover control state and pixels, keyboard and touch input,
Unicode and IME commits, wheel propagation, canvas resizing, scaled hit testing,
duplicate mounts, cleanup, and automatic fallback with WebGPU hidden. The
WebGPU check also rotates the ring and compares the two screenshots. The game
feature check covers compilation only.
