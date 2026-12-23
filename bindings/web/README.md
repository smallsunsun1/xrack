# JavaScript and TypeScript bindings

Build an ahead-of-time component with a typed JS API. This uses the same
[public interface](../../crates/xrack-mlir/src/interface.rs) as Python, C++,
Swift and Kotlin. The compiler emits Rust adapters that call generated
accessors. wasm-bindgen generates the JS module and the matching TypeScript
declarations. No LLVM or MLIR library runs in Chrome.

For standalone Studio games, follow the [WebAssembly player guide](studio/README.md).
It uses the existing project HUD, actor sources and the native release viewport.

## Add a component

Use a Rust `cdylib` with `xrack`, `wasm-bindgen` and `wasm-bindgen-futures`.
Add `xrack-build` as a build dependency. See the
[example manifest](../../examples/web/Cargo.toml) and use the same release
for the runtime and the compiler. The source example uses the repository
compiler selected by `XRACKC`. The packaged build helper also supports its
bundled compiler.

In `build.rs`, compile the UI and its public web interface.

```rust
fn main() -> std::io::Result<()> {
    xrack_build::compile_web("ui/app.xr")
}
```

In `src/lib.rs`, include the generated code.

```rust
xrack::include_web_modules!();
```

Build for `wasm32-unknown-unknown` and run the matching wasm-bindgen CLI with
`--target web` on the resulting Wasm file. Use a static HTTP server for the
whole output folder. See the [build script](../../examples/web/build.sh) for the
exact steps. For a separate build system, `xrackc --emit web-bindings ui/app.xr`
prints the adapter source. Compile it next to the Rust AOT output from the same
UI. The browser path uses AOT and cannot be combined with `live-reload`.

To expose a second independent UI, call
`xrack_build::compile_web_group("other.xr", "other")` and include
`xrack::include_web_modules!("other");` in a separate Rust module. Rust groups
share one JS namespace, so export distinct names. [Beacon Relay](../../examples/web/relay.html)
uses this path alongside the host probe.

## Use the generated class

This snippet uses [HostProbe](../host_probe.xr), which is compiled by the
full playground. [Try it in Chrome](../../examples/web/README.md) and inspect
[the page](../../examples/web/sdk.html) or the [type checks](../../examples/web/tests/contracts.ts).

```ts
import init, { HostProbe, demo_font, type SearchRow } from "./xrack_web_example.js";

await init();
const canvas = document.querySelector("canvas")!;
const app = await HostProbe.mount(canvas, demo_font(), "auto");

const requests = new AbortController();
app.onSearch(async (query: string) => {
    try {
        const url = "/search?q=" + encodeURIComponent(query);
        const response = await fetch(url, {signal: requests.signal});
        if (!response.ok) throw new Error("Search failed");
        const rows: SearchRow[] = await response.json();
        if (!requests.signal.aborted) app.rows = rows;
    } catch (error) {
        if (!requests.signal.aborted) throw error;
    }
});
const selection = app.onSelected((row, index) => {
    app.state = {tag: "Ready", values: [row.place]};
    console.log(index, app.state);
});
app.onEcho(row => row);
app.search("Lake");

// Call this when removing the view.
function dispose() {
    requests.abort();
    selection.disconnect();
    selection.free();
    app.free();
}
```

For text, either pass font bytes as the second argument to `mount` or import
a font in your `.xr` file, as in the [standalone consumer](../../tests/web/component.xr).
With an imported font, use `Sample.mount(canvas)`. Choose fonts covering the
characters your application needs. The browser build cannot enumerate local
system fonts.

Keep the view and signal subscriptions alive while using them. Cancel outstanding
requests before freeing a view. Setters and public calls wake the renderer.
Derived properties are read-only. Host callback exceptions propagate to a
synchronous JS caller. An exception originating in an input callback or a
rejected notification promise is reported to the console.

### Type conventions

| XRack declaration | JavaScript value |
| --- | --- |
| `int` | Signed 64-bit `bigint`, for example `42n`. An out-of-range integer or a number is rejected. |
| `float`, `length` | Finite number. Lengths use logical pixels. |
| `color` | Unsigned RGBA number in `0xRRGGBBAA` order |
| `bool`, `string` | Boolean or string |
| `point2d`, `point3d` | Plain object with numeric coordinates |
| `Date`, `Time` | Civil fields such as `{year, month, day}` and `{hour, minute, second}` |
| `ColorScheme` | `"system"`, `"light"` or `"dark"` |
| Record, list | A typed object or an array. Reads return snapshots. Write a new value to publish changes. |
| Enum | Tagged union. Unit variants use `{tag}`, tuple variants add `values`, and named variants add `fields`. |

Member and field names use camel case. For example, `auto-search` becomes
`autoSearch`. Exported global members gain the global name as a prefix.
Generated methods distinguish public functions, callback handlers and signals.
Callbacks with a result must return synchronously. A notification can return a
promise. Do not rely on ordering between concurrently pending promises.

The [shared scalar table](../host/types.json) supplies the TypeScript types.
Unsupported public types and conflicting names fail at binding generation.
Invalid records or lists are rejected before the setter runs. Test host code
with `tsc --strict` to catch invalid assignments before deployment.

## Browser services for Rust

Use [xrack::web::services](../../crates/xrack/src/web/services.rs) from a Rust
app. The [sample](../../examples/web/src/api.rs) calls these operations through
ordinary Rust functions. Functions exported by the example such as
`demo_font` and `load_bytes` belong to the example.

| Need | API | Behavior |
| --- | --- | --- |
| Cooperative work | `spawn_local`, `sleep` | An async task runs on its current event loop. Dropping a pending timer cancels it. |
| Network | `fetch(url, max_bytes)`, `post(url, content_type, bytes, max_bytes)` | Return response bytes. Network errors, non-2xx responses and oversized bodies fail. Dropping a request aborts the fetch. Browser origin policy applies. |
| User files | `open_file(accept, max_bytes)`, `save_file(name, media_type, bytes)` | Call from a window user gesture. Selection cancellation returns `None`. The browser owns paths and the download destination. |
| Small preferences | `LocalStorage::{get,set,remove}` | String values in the current origin's window storage |
| Persistent data | `Store::new(name)` with async `get`, `set` and `remove` | IndexedDB byte arrays. Writes resolve at transaction completion. Available in both the document and workers. |

Handle missing data and storage or permission failures. A call from another
Rust task can request a frame with `WebApp::request_redraw()`. The JS bindings
already request one after mutations.

## What crosses the WebAssembly boundary

A standalone numerical Rust export can use WebAssembly integers or floats
without importing browser functions. XRack needs a browser surface, input,
timing, accessibility and resource loading. The [browser adapter](../../crates/xrack/src/web/host.js)
translates those events. [wasm-bindgen](https://wasm-bindgen.github.io/wasm-bindgen/)
connects imports and exports. [js-sys](https://docs.rs/js-sys/latest/js_sys/)
represents ECMAScript objects such as arrays and promises. [web-sys](https://docs.rs/web-sys/latest/web_sys/)
provides Web APIs such as the canvas and file types.

Keep frequently changing state in Rust. A worker owns its scene and renderer.
The host transfers input and changed accessibility information across the
worker port. It never sends the frame's full scene graph or a bitmap back to JS
for replay. See the [worker guide](../../examples/web/README.md#render-on-a-worker)
for ownership and teardown.
