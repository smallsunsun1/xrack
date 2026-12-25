# Static WebAssembly releases for Studio

Build a browser version of an existing standalone Studio project. Cargo assembles the Web SDK. Bazel builds the native compiler and the Studio launcher. The release contains a static site. Once served, the browser owns its simulation, input, UI, sound and local saves.

## Build the Field Kit

Run the commands from a trusted XRack checkout on macOS or Linux. Use the repository's Rust toolchain and Node.js for the example checks.

```sh
bazel build --config=fast-ui //:studio //crates/xrack-compiler:xrackc
rustup target add wasm32-unknown-unknown
version="$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/"/, "", $3); print $3; exit }' Cargo.lock)"
CARGO_TARGET_DIR="$PWD/.tools/cargo-build/wasm-sdk" \
  cargo install --locked --root "$PWD/.tools/wasm-sdk" --version "$version" wasm-bindgen-cli
studio="$(bazel info bazel-bin)/crates/xrack-game-editor/xrack-studio"
work="$(mktemp -d)"
"$studio" new "$work/Field.xrgame" --template field-kit
"$studio" preflight --target web --project "$work/Field.xrgame" --ticks 60
"$studio" preflight --target web --project "$work/Field.xrgame" --ticks 60 \
  --web-sdk "$PWD" --export "$work/site"
python3 -m http.server 8080 --bind 127.0.0.1 --directory "$work/site"
```

If the matching CLI is already installed under `.tools/wasm-sdk` or on the search path, skip the installation. The first SDK build compiles the WebGPU and layout dependencies. Further builds reuse the target directory under `.tools/cargo-build/studio-web`. Studio reserves that output until packaging finishes. Run one release at a time per SDK checkout. Compiler and trace paths are remapped for the browser. Choose a fresh output path for each release.

Visit [the launch page](http://127.0.0.1:8080/) in a browser with WebGPU. The Field Kit supports `?scene=board` to start in the board scene. Use the on-screen controls or WASD. Click or touch the page to activate Web Audio. The player restores the last saved scene from browser storage. Games use the page directory under the current origin by default. Set a distinct `save_id` in `play.json` to keep saves stable when moving between directories on that origin.

If the browser disallows local storage, runs out of space or encounters an incompatible checkpoint, the player keeps new saves for the affected scene in memory until the tab reloads. It leaves the incompatible checkpoint in storage. After saving, check `globalThis.xrackGame.durable()` before promising persistence. The release test exercises these cases on startup and when entering another scene.

Use HTTPS or localhost and serve `.wasm` as `application/wasm`. Keep the generated `snippets` tree alongside the JS module and font license. A native build server is unnecessary at runtime.

## Validate the actual package

The dry run resolves the project, cooks and reinstalls the content, runs checkpoint checks on each scene, then generates typed Rust adapters and packed resources. For publication, supply a trusted SDK checkout and `--export`. Studio builds the Wasm module, runs wasm-bindgen, verifies its header and publishes a fresh directory. The build host executes toolchain binaries from the SDK. A project cannot select its own compiler.

Use [the existing Chrome test setup](../../../examples/web/README.md#reproduce-the-checks). With Chrome and `playwright-core` installed, the test starts its own local HTTP server and browser, then checks touch, keyboard, pause, sound, upgrades, travel and reload.

```sh
NODE_PATH="$PWD/.tools/web-tests/node_modules" \
  node tests/web/studio.cjs "$work/site" "$work/screens"
```

To check actor storage across an actual browser reload, copy the game and replace its gate with the [stateful test component](../../../examples/game-editor/samples/stateful.xr).

```sh
cp -R "$work/Field.xrgame" "$work/State.xrgame"
cp examples/game-editor/samples/stateful.xr "$work/State.xrgame/scripts/gate.xr"
"$studio" preflight --target web --project "$work/State.xrgame" --ticks 260 \
  --web-sdk "$PWD" --export "$work/state-site"
NODE_PATH="$PWD/.tools/web-tests/node_modules" \
  node tests/web/studio.cjs "$work/state-site" "$work/state-screens" --stateful
```

The additional assertions compare public and private actor values against the fixed clock, check angle wrapping and output clamping, and ensure the inspector input stays outside the mutable state snapshot.

## What runs in the browser

- The Rust player shares [fixed-step simulation](../../../crates/xrack-game-editor/src/simulation/mod.rs), ECS, character controllers, the scene audio mixer and [viewport and input code](../../../crates/xrack-game-editor/player/display.rs) with native builds.
- The compiler emits ordinary AOT components for the viewport, each distinct actor and the optional GameHud. The generated adapters connect typed ports and restore stored scalar properties. Loading a scene only resolves actors compiled into that release.
- `globalThis.xrackGame` exposes the mounted player's level, tick, position, navigation, keyboard, pause and save methods. UI actions flow through the XRack component tree. Browser JavaScript handles the canvas lifecycle and audio device.
- Source-only preflight supports a full standalone project. Custom native modules require a separately integrated host. Connected `game.json` projects, previously split native streaming archives and incremental native bundle updates are rejected. The current release embeds up to 256 MiB of compiled inputs. The browser may impose tighter limits on GPU memory, local storage and audio playback.
- Test the actual browser and target devices. A successful native preflight alone does not establish browser frame rate, GPU feature coverage or mobile store acceptance.

## Motion snapshots on browser transports

The generated JavaScript module exports `MotionChannel` alongside the player. Construct a channel after a trusted host has assigned the stream ID and authorized replication IDs. Use a fresh channel on reconnect. Send each packet as one binary message over a host-managed WebSocket or RTCDataChannel. Validate authorization on the server independently.

```js
const motion = new MotionChannel(5n, new BigUint64Array([8n]));
motion.offer(8n, 12n, new Float32Array([3, 4, 5]), new Float32Array(3), 1);
if (socket.readyState === WebSocket.OPEN && socket.bufferedAmount < 65536) {
    const packet = motion.drain();
    if (packet.length) socket.send(packet);
}
socket.binaryType = "arraybuffer";
socket.onmessage = ({ data }) => {
    motion.receive(new Uint8Array(data), 10n, 14n);
    const position = motion.sample(8n, 12n, 0, 0);
};
```

Tick windows in this example are fixed for illustration. A game should track the current reliable baseline. Release the channel with `motion.free()`. This API handles motion only. The host supplies transport, authentication, reliable gameplay messages and interpolation timing. For deterministic impairment tests, the Rust `network::simulation::SimulatedLink` accepts the same packets with tick-based latency, jitter, loss and queue limits.
