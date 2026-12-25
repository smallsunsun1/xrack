# Emberwatch

A short third-person action RPG. The keeper asks you to clear two patrols, then defeat the Ash Warden. The scene uses original skinned glTF characters, a procedural arena, animated lights and a follow camera. No asset download is required.

## Checkpoint upgrades

A version 2 checkpoint stores campaign progress separately from seals, with a content revision and stable IDs for owned items. The original seven-integer format is still accepted using its original reward and price rules. Loading never rewrites a save. The next successful save writes version 2 to the existing file or browser storage key. Unknown versions, unmapped items and invalid balances leave the active run intact. Keep the historical item IDs in the migration when renumbering items in `kit.json`.

## Play

From the XRack checkout run the desktop launcher.

```sh
bazel run --config=fast-ui //examples/emberwatch:play
```

Choose **Take the oath**. Move with **W A S D**, strike with **J**, dodge with **K** and activate Flare with **L**. On a touch screen, move with the left stick and use **Hit**, **Roll** and **Fire** on the right. Each control captures its own contact. A short tap is queued until the next tick. Hold a button to repeat when ready. Three consecutive hits stagger a sentinel. The warning diamond marks the same Manhattan-distance boundary as the damage check. It turns red for the last three ticks of the windup. Dodge during impact to avoid damage. Flare temporarily boosts damage.

By default a patrol drops a seal, a healing tonic and eight gold. At camp, forge the Sunsteel blade for eight gold or pay four to heal. In combat **Bag** freezes the clock and lets you drink a tonic or switch weapons. Save between encounters. Desktop saves live under `~/.emberwatch/checkpoint.json`. Chrome uses local storage for the site origin. The repository’s iOS and Android hosts use [the same atomic save writer](saves.rs) in the application data directory.

[game.xr](game.xr) owns the entire simulation and scene. [Rules.xr](Rules.xr) is shared with the standalone [Warden actor](Warden.xr). The game uses a single Window with two arena configurations and fixed 30 Hz gameplay. The built-in `GameCampaign` tracks the scout, sentinel and Warden encounters. Each patrol advances once even if its seal reward doubles or is absent. The Window and the Studio actor share [one resource catalog](kit.json). Change warden.health there and rebuild to change the boss in both. The Window runs at 30 Hz and Studio at 50 Hz. Durations are converted at the fixed-step boundary. The [installation guide](../../docs/game-kits.md) shows how to bind a second actor without reinstalling the package. It can be built with `xrack-studio build-kit --source examples/emberwatch --output /tmp/warden-kit`.

## Reuse the Warden in Studio

The Studio kit has two combat slots. Cleave uses the `Finish` clip and 13 samples from `BladeGrip` on `warden.glb`. The attack moves along the extracted Pelvis trajectory and checks a swept blade against the target during frames 3 through 6. A confirmed hit lets [Warden.xr](Warden.xr) queue Bash through frame 9. The target staggers for 160 ms on health loss. See the [attack track guide](../../docs/game-kits.md#connect-a-melee-attack-to-an-animation) for timing and units. Cleave has priority at melee range. Bash launches a homing projectile, grants a shield and a temporary attack bonus, then deals area damage, knockback and a short burn on impact. The Studio actor follows walkable terrain around obstacles. The two attacks have independent cooldowns. The script [Warden.xr](Warden.xr) reacts to the ECS events for target changes and skill releases. Follow the [two-guard example](../../docs/game-kits.md#give-an-enemy-skills-and-a-territory) to inspect both slots in a running scene.

The standalone Window keeps its original 30 Hz encounter rules and uses the primary attack. Its read-only `enemy` property exposes the entire typed resource, including the ability list and behavior, to an AOT or interpreter host.

## Character animation

The [rig builder](rig.py) generates [the ranger](ranger.glb) and [the Warden](warden.glb). Run `python3 examples/emberwatch/rig.py` to regenerate both with the Python standard library. Each mesh uses a rigid weight per vertex, joint-local pivots and inverse bind matrices. The nine clips cover idle, locomotion, three strikes, hit reaction, evade, windup and spellcasting.

The simulation advances at 30 ticks per second. Strikes sample the contact pose on the damage tick. Gait advances on movement and the bag freezes all pose clocks. A sword or hammer attaches to `BladeGrip`, a spell to `WardFocus` and the Warden's crest to `Crown`. The parent model provides each animated joint transform. Damage text, the enemy health bar and warning colors remain available when reduced motion disables impact sparks and camera recoil.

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

The last target requires a GPU. It compares nine AOT and interpreter frames and checks the world position of the blade socket through a stationary attack. The gameplay test includes a cold restore into a fresh component and rejection of invalid checkpoints.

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

Open the local site in Chrome with WebGPU enabled. The browser test plays to victory across a page reload. It also verifies independent finger release, touch cancellation and pause across orientation changes at device scale 2.

The Cargo desktop binary uses the same generated component. The manifest points to this checkout. Use `cargo run --locked --manifest-path examples/emberwatch/Cargo.toml --bin emberwatch` with XRACKC and a Cargo target directory set as above.

## Run the native mobile hosts

```sh
bazel build --config=fast-ui --config=ios-sim //examples/emberwatch:ios_app
bazel build --config=fast-ui --config=android //examples/emberwatch:android_app
```

The heads-up display follows the logical viewport size. Camp commands form two rows below 542 logical pixels. A short display uses a single-line warning. Compact views select a 512-pixel shadow map and omit multisampling. The same session survives layout changes.

## Export a mobile project

```sh
bazel run //tools:new_mobile_app -- ../EmberwatchMobile \
  --game "$PWD/examples/emberwatch/game.xrtest" --name Emberwatch --app-id dev.xrack.emberwatch
```

The export runs the bundled scenario in an isolated resource tree. Follow the [device build guide](../../docs/mobile.md#export-a-game-to-a-standalone-mobile-project) for signing and deployment. This generator uses a generic host with an in-memory checkpoint. To persist it across launches, use the in-tree host above or port [mobile.rs](mobile.rs) and [saves.rs](saves.rs).
