# Tidelight

Carry the scattered embers back to a lighthouse across three side-scrolling
crossings. The desktop and WebGPU players share the same maps, combat,
animation, effects, fixed clock and [XRack UI](tidelight.xr).

## Play

Run these commands from the XRack repository root.

~~~sh
bazel run //examples/tidelight:tidelight
bazel run //examples/tidelight:tidelight -- --locale zh-CN --demo
bazel run //examples/tidelight:tidelight -- --play --chapter 2 --jade --indirect
~~~

Choose **Set sail** or press Space. **Watch a run** plays through each
crossing and advances after a short pause. Move or use an ability to take
over. On a touchscreen, hold a direction and use another finger to jump.
On a tall screen, the touch controls sit below the playfield. Release
one finger while moving to keep the other control pressed.

| Input | Action |
| --- | --- |
| A and D or left and right | Move and face a direction |
| W, Up or Space | Jump, then press again in the air. Hold for height |
| S or Down | Drop through an upper platform |
| J | Swing the sword. Time a swing to reflect red projectiles. The third strike is heavy |
| K | Dash with brief protection. The bar under the control shows recovery |
| L | Cast a tide bolt using 45 energy |
| E | Swap helmet, clothing and accessories |
| R | Return to the last lit lantern |
| P or Escape | Pause or resume. Restart a crossing from the pause panel |
| F, G and M | Toggle diagnostics, indirect lighting and audio |

With F active, choose **Freeze FX** to pin the recent event history.
Use **Previous** and **Next** to walk the captured frames. **Live FX**
resumes inspection of new frames. The game keeps running while data is
pinned. The art and water counters keep showing live gameplay data.

The counter shows collected embers and the number available in this
crossing. Its color changes when you have enough. The three gates need
7, 9 and 6 embers respectively. Look above the route for a compass seal.
The second bridge loses support underfoot. Defeat the Warden to unlock
the last gate. A lit lantern restores health. Falling into the water costs
one heart and returns the pilot to the last checkpoint. Replaying a
crossing restores the score, clock and collectibles banked on entry.

## Rehearse the bridge

Run the [authored scene](content/bridge.xrstage) in the desktop player
or open it in [Atelier](../../docs/stage2d.md). Two pilots share the
same skill with different sockets, colors and launch times. Their impact
triggers a separate destruction sequence. P pauses, R restarts and the
step buttons move one tick. Switch between live simulation and a recorded
take in the player.

~~~sh
bazel run //examples/tidelight:tidelight -- --stage --locale zh-CN
bazel run //examples/tidelight:tidelight -- --stage --tier mobile-cpu --check
~~~

For another stage, pass an absolute path after `--stage`. Add `--take`
with a matching external recording. In the normal game, the F panel
lets you select an emitter and jump to its most recent event. Footsteps
and lantern motes share regional players across the current view.
Gameplay contacts remain on the fixed clock.

## Inspect an effect graph

Open [Prism](authoring/Prism.xrvfx) in Atelier. Its color and diameter
come from different results of one subgraph. The group samples an eight-cell
color grid and calls a pure four-argument WGSL function. Change the grid
in **Node groups → Data interface** and publish it at a tick. **Presets**
also lists the three recipes in [Wavebank](authoring/Wavebank.xrvfxlib).
The example files are test inputs outside the shipped content tree.

~~~sh
bazel run //crates/xrack-game-editor:xrack-atelier -- --source "$PWD/examples/tidelight/authoring/Prism.xrvfx" --tick 56 --set work=groups --set work-do=data --edit
~~~

## Follow a frame

* [Game rules](game.rs) integrate motion, contacts, buffered jumps,
  pickups, projectiles, timed attacks, bridge damage and respawn at 60 Hz.
  [Guided inputs](auto.rs) go through the same control structure.
* [Host](host.rs) binds the UI signals and keeps the shared render stage
  alive. [Harbor](harbor.rs) routes game messages through spatial channels,
  uses one camera for art and effects, advances the rigid fragments
  and applies the shallow-water reaction. Render feedback never awards points.
* [Painting](paint.rs) composes the terrain, layered pilot, sword socket,
  spring-driven scarf, parallax, lamps, water, enemies and telegraphs.
  The effect graph links the external ember library before compilation.
* [Loading](assets.rs) validates named pages and installs map regions.
  The deliberately short levels fit in memory together. For larger maps see
  [regional streaming and lighting](../../docs/game-art-effects.md#stream-the-world-and-its-lighting).

## Verify and package

~~~sh
bazel test //examples/tidelight:tidelight_test
bazel test //examples/tidelight:tidelight_gpu_test
bazel run //examples/tidelight:tidelight -- --check
bazel run //examples/tidelight:tidelight -- --chapter 3 --ticks 395 --indirect --snapshot "$PWD/warden.png"
~~~

The current guided route finishes in 1,763 simulation steps with 48 embers,
3 seals, 8 enemies defeated and 5 breaks. The manual GPU test uses one
renderer for the entire campaign. It checks outfit changes, retained layers,
pause, chapter resets, the particle playhead and the final score.

Build an installable release on x86-64 Windows. Choose a fresh destination.

~~~sh
bazel build //examples/tidelight:windows_release
python tools/release/game_bundle.py install bazel-bin/examples/tidelight/windows_release.xrpkg installed-tidelight --target windows-x86_64
python tools/release/game_bundle.py verify installed-tidelight --release bazel-bin/examples/tidelight/windows_release.xrpkg
installed-tidelight/Tidelight.exe --check
~~~

Keep `tide-content` beside the executable. The [Bazel target](BUILD.bazel)
lists content under `data` and the [release recipe](release.json) collects
the external files. The web staging script reads that same file extension
list. Its loopback server only serves the named pages in the staged catalog
alongside the application files. Include the map's `.xrlight` files when
shipping a baked section. Changing a painting or sound can update the data
without recompiling or relinking the game. A change to a content-addressed
page requires its new name and updated references. The [art notes](ART.md)
link to each original PNG. All nine short sound effects are external WAV files.

## Launch on WebGPU

Use the repository's [Web SDK setup](../../bindings/web/studio/README.md)
for a matching wasm-bindgen CLI, an installed `wasm32-unknown-unknown`
standard library and [browser test tools](../web/README.md#reproduce-the-checks).
The independent Cargo manifest builds only the browser adapter. Supply an
external TrueType font with the glyphs required by the selected language
and its license. Set `FONT` and `FONT_LICENSE` to those paths.

~~~sh
bazel build --config=fast-ui //crates/xrack-compiler:xrackc
export XRACKC="$(bazel info --config=fast-ui bazel-bin)/crates/xrack-compiler/xrackc"
export CARGO_TARGET_DIR="$PWD/.tools/cargo-build/tidelight"
out="$PWD/.tools/tidelight-web"
cargo build --locked --manifest-path examples/tidelight/Cargo.toml --lib --release --target wasm32-unknown-unknown
.tools/wasm-sdk/bin/wasm-bindgen --target web --out-dir "$out" "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/tidelight.wasm"
node examples/tidelight/stage.cjs "$out" "$FONT" "$FONT_LICENSE" en-US
NODE_PATH="$PWD/.tools/web-tests/node_modules" node tests/web/tidelight.cjs "$out"
node "$out/serve.cjs"
~~~

Open the loopback URL printed by the local server in a WebGPU browser.
Use `--en` to switch a Chinese build to English. Select
`zh-CN` in the staging command for Simplified Chinese. In a Windows shell,
use the corresponding executable paths with their `.exe` suffixes.
The browser needs HTTPS or localhost, `application/wasm` for the module,
and the generated `snippets` directory. After changing content, rerun
the staging step. It refuses to ship a page found verbatim inside the module.
[Browser verification](../../tests/web/tidelight.cjs) drives touch, keyboard,
resize, pause, takeover and all three crossings without a game-state setter.

## Quality settings and stage playback

The same three profiles apply to the full campaign and independent scenes.
Use `--tier desktop`, `--tier mobile-compute` or `--tier mobile-cpu`. The F
panel shows the requested tier, live backend and limits. The desktop and
mobile compute requests can fall back to host simulation on a device
without the required compute features. A CPU profile still uses the GPU for
drawing. The external [effect class](content/skill.xrfxtype) controls slots,
listener count, light count and emission density. Interactive cases preserve
the gameplay event stream.

The hit example reads three fields. The incoming weapon position affects
origin and initial velocity. The contact normal sets the direction. The
surface identifier selects spray, wood, stone or brass appearance. The
[direction](content/impact/direction/sparks.xrvfxlib) and
[surface](content/impact/surface/sparks.xrvfxlib) modules intentionally share
a base filename. Keep their directories when publishing.
Open `--stage materials.xrstage` to see four instances of the same skill
on stone, a water gap, a wooden pier and brass. The first impact fires at
step 6. Inspect step 7 for the material readings and step 17 for the trails.
The water gap deliberately exercises the off-surface fallback.

The web staging command accepts an optional content root after the language.
It reads the extension list from the release recipe and recursively indexes
portable relative paths. Both the native Bazel bundle and web host retain
subdirectories. The browser loads the chosen graph, its referenced files
and the spatial pages used by the authored camera paths. It prefetches
the finite shot before playback. The native reader can request pages on
individual steps.

~~~sh
node examples/tidelight/stage.cjs "$out" "$FONT" "$FONT_LICENSE" zh-CN "$CONTENT"
node "$out/serve.cjs" --stage bridge.xrstage --tier mobile-compute
~~~

Use a query such as `?stage=bridge.xrstage&tier=mobile-cpu` on the local
site. Include `&take=bridge.xrtake` to open a matching recording from the
content root. The stage and take names are relative paths in the published
catalog. Leaving out the stage opens the three-crossing game.

## Find a missing effect

Press **F** during a crossing. Each row in the scene list names an instance,
emitter and subscribed channel. The slot counts show assigned and requested
capacity. Click the filter buttons to cycle through asset, instance, view,
event and emitter names. Combine filters or clear them together. Use the
page buttons to inspect regional listeners. Select a row to observe that
emitter and **Last event** to pin the most recent delivery in history.

The inspector distinguishes the target tick, GPU submission and readback.
Freezing the table keeps the combat simulation running. Click **Live FX**
to resume tracking the current frame or **F** to stop observing.
