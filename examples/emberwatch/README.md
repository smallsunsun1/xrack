# Emberwatch

A short third-person action RPG. The keeper asks you to take two seals from the patrols, then defeat the Ash Warden. The scene uses procedural meshes, moving lights, shadows and an obstacle-limited follow camera. No asset download is required.

## Play

From the XRack checkout run the desktop launcher.

```sh
bazel run --config=fast-ui //examples/emberwatch:play
```

Choose **Take the oath**. Move with **W A S D**, strike with **J**, dodge with **K** and activate Flare with **L**. You can also hold the on-screen controls. Three consecutive hits stagger a sentinel. A yellow windup warns you of an incoming hit. Dodge during impact to avoid damage. Flare temporarily boosts damage.

A patrol drops a seal, a healing tonic and eight gold. At camp, forge the Sunsteel blade for eight gold or pay four to heal. In combat **Bag** freezes the clock and lets you drink a tonic or switch weapons. Save between encounters. Desktop saves live under `~/.emberwatch/checkpoint.json`; the browser uses local storage for the site origin. The generic mobile launcher keeps the sample checkpoint in memory.

[game.xr](game.xr) owns the entire simulation and scene. [Rules.xr](Rules.xr) is shared with the standalone [Warden actor](Warden.xr). The game uses a single Window with two arena configurations and fixed 30 Hz gameplay. The Studio kit is a separate reusable actor and resource sample. It can be built with `xrack-studio build-kit --source examples/emberwatch --output /tmp/warden-kit`.

## Repeat a battle without opening a window

Use a new file for every recording. Replay compares the observed state after each command. The simulation matrix varies input interval, blade and Flare use, and replays each result before emitting CSV.

```sh
bazel build --config=fast-ui //examples/emberwatch:play
play="$(bazel info bazel-bin)/examples/emberwatch/play"
out="$(mktemp -d)"
"$play" --record "$out/watch.json"
"$play" --replay "$out/watch.json"
"$play" --simulate
bazel test --config=fast-ui //examples/emberwatch:playthrough_test
bazel test --config=fast-ui //examples/emberwatch:render_test
```

The last target requires a GPU. It compares AOT and interpreter pixels in the forge, during movement and in the vault. The gameplay test includes a cold restore into a fresh component and rejection of invalid checkpoints.

## Build for Chrome

Run from the repository root. Use the matching wasm-bindgen CLI from the [Web SDK setup](../../bindings/web/studio/README.md).

```sh
bazel build --config=fast-ui //crates/xrack-compiler:xrackc
export XRACKC="$PWD/bazel-bin/crates/xrack-compiler/xrackc"
export CARGO_TARGET_DIR="$PWD/.tools/cargo-build/emberwatch"
cargo build --locked --manifest-path examples/emberwatch/Cargo.toml --lib --release --target wasm32-unknown-unknown
out="$(mktemp -d)"
.tools/wasm-sdk/bin/wasm-bindgen --target web --out-dir "$out" \
  "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/emberwatch.wasm"
cp examples/emberwatch/index.html examples/web/Hack-Regular.txt "$out/"
NODE_PATH="$PWD/.tools/web-tests/node_modules" node tests/web/emberwatch.cjs "$out"
python3 -m http.server 8080 --bind 127.0.0.1 --directory "$out"
```

Open the local site in Chrome with WebGPU enabled. The browser test uses keyboard and pointer input, reloads the page at the first camp and plays to victory.

The Cargo desktop binary uses the same generated component. The manifest points to this checkout. Use `cargo run --locked --manifest-path examples/emberwatch/Cargo.toml --bin emberwatch` with XRACKC and a Cargo target directory set as above.

## Export a mobile project

```sh
bazel run //tools:new_mobile_app -- ../EmberwatchMobile \
  --game "$PWD/examples/emberwatch/game.xrtest" --name Emberwatch --app-id dev.xrack.emberwatch
```

The export runs the bundled scenario in an isolated resource tree. Follow the [device build guide](../../docs/mobile.md#export-a-game-to-a-standalone-mobile-project) for signing and deployment. Use a landscape viewport for this sample.
