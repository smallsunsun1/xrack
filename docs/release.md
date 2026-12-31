# Releases and CI

[Back to the project README](../README.md)

## XRack 0.17.0

- **2D animation and effects.** In XRack Atelier, [assemble and replay a stage](stage2d.md) with timed skills, joint attachments and per-actor colors. [Tidelight](game-art-effects.md) shows how to connect authored effects to a playable scene on desktop and WebGPU.
- **Text and input.** [Draft](../examples/document-editor/README.md) demonstrates formatted editing with tables and inline images. The [input checks](testing/document-input.md) cover composition, selection and accessible text ranges across native hosts.
- **Rendering.** Follow a frame through the [render dependency graph](architecture.md#render-dependency-graphs). Use the [frame graph tools](../mlir/docs/FrameGraph.md) to inspect resource lifetimes, review queue dependencies and export a trace for Perfetto.
- **Developer tools.** [Focused CI runs](../tools/ci/README.md#choose-a-run) let maintainers repeat a single platform's runtime, lint or packaging checks. Release candidates still run the complete verification workflow on one commit.

## 0.16.0 release notes

- **Controls and input.** [Tables](models.md#tables) can freeze rows and validate edits. Tree delegates can move items between parents. [Native editors](custom-items.md#preparation-ime-and-accessibility) report the committed document revision and selection so a late IME commit can be rejected after the document changes.
- **Rendering.** MLIR records which scene updates depend on a changed property. The renderer can reuse prepared rows, text geometry and retained subtrees. Use [frame profiling](testing/profiling.md) to inspect the work performed for a particular scene.
- **Desktop 3D.** Set `fixed-texture-size` with two explicit [viewport dimensions](controls.md#sceneview3d) to request a UHD texture even in a small window. Windows games can [warm up pipelines and stream assets](engine-production.md#preparing-a-native-windows-title) before play. The optional [DLSS bundle](../crates/xrack-renderer-wgpu/native/ngx/README.md) targets Vulkan on Windows x64.
- **Games.** Open a [Cargo game](cargo-game.md) in Studio, share [game kits](game-kits.md) across levels or run [Emberwatch](../examples/emberwatch/README.md) on desktop, mobile or web.
- **Development.** [Regression suites](../tests/README.md) group fixtures and rules by feature. The [benchmark index](../benchmarks/README.md) lists standalone comparison programs, GPU requirements and new Bazel labels.
- **Release checks.** The mobile publication workflow reuses verified Android and iOS archives from a passing preflight for the tagged commit.

See [Upgrading from 0.15](migration/0.15-to-0.16.md) for native control changes, package alignment and renamed performance targets.

## 0.15.0 release notes

- **Interaction and motion.** Repeated items retain motion across inserts, removals and moves. [Range selection](models.md#rangegesturehandler) supports overlapping items, cancellation and upward activation. [Animation sequences](controls.md#animationsequence-and-springcurve) combine named tracks on one frame clock.
- **Compiler.** Split a large application into [AOT compilation units](development.md#modular-aot-for-a-single-root), separate value changes from implementation changes and reuse an [incremental compilation session](development.md#incremental-aot-sessions). The ordinary single-component path remains available.
- **Studio.** The [standalone editor](../crates/xrack-game-editor/README.md) shares a [template catalog](../templates/README.md) with the CLI and VS Code. The [connected workflow](../examples/ironwood/WORKFLOW.md) runs gameplay in an independent host. The editor crate is a source-checkout tool and has `publish = false`.
- **Rendering.** The renderer can reuse pipelines and stream large worlds. [XR, XRG and XRS](../mlir/README.md) cover UI, render graph and shader operations. [Ray tracing](ray-tracing.md) is opt-in and experimental.

See [Upgrading from 0.14](migration/0.14-to-0.15.md) for version alignment, changed paths and a local smoke test.

## 0.14.0 release notes

- [Pure Rust UI](cargo.md#write-a-native-view-entirely-in-rust) adds typed builders, state selections, property bindings and independently mounted subtrees. Generated SDK widgets use the same one-way setter and two-way link conventions.
- The compiler and runtime share property effects and update plans. The runtime checks actual changes before reusing geometry. Large Cargo applications can generate separate [AOT groups](cargo.md#split-large-aot-outputs).
- [Game development](game-development.md) adds optional ECS and game crates, a standalone map editor, deterministic simulation and Ironwood multiplayer. Native gameplay services run through both AOT and the interpreter.
- The host SDKs cover more system services and typed events. [Mobile validation](testing/mobile.md) covers embedding, application state and platform integration.

**Upgrading from 0.13.** Rebuild generated sources, migrate two imports and review callback and signal declarations. See the [0.13 to 0.14 migration guide](migration/0.13-to-0.14.md).

## 0.13.0 release notes

[0.13.0](https://github.com/smallsunsun1/xrack/releases/tag/v0.13.0) expanded the Android and iOS SDKs, game authoring and mobile services. The release includes C++ packages for five desktop hosts and archives for Android and iOS.

## 0.12.0 release notes

- **Rendering and Canvas.** The desktop renderer uses XRack's wgpu backend. Canvas supports 2D drawing and pixel readback. This release improves viewport scaling, clipping, texture sampling, and updates when Canvas shares a texture with a 3D scene.
- **3D scenes and editing.** Added viewport picking, marquee selection, transform handles, planar dragging, and surface measurements. Preview selection and edit history were also improved.
- **Editor.** The language server ranks suggestions by binding type and completes units, relative import paths, component snippets, and names in repeaters. Bazel packages and verifies the VS Code extension.
- **SDK and distribution.** Added C and C++ SDK archives. Bazel builds and install-tests the Python wheel. Both distributions resolve bundled standard `.xr` modules.

## 0.11.0 release notes

- **Layout and custom controls.** Opposing anchors determine the effective size, and the compiler and editor flag statically redundant dimensions. A factory can register independent Rust instances of `CustomItem`.
- **Scenes and interaction.** The runtime separates mounted control state from scene snapshots. The prepared frame pairs scene nodes with layout nodes so layout, hit testing, and drawing share geometry.
- **3D and media.** `SceneView3D` adds local levels of detail, texture capture, debugging statistics, and more options for materials, particles, and collision queries. Standalone Cargo examples cover MP4 and live HLS.
- **Developer tools.** The interpreter and Rust AOT can run the same declarative UI tests. VS Code preview supports source breakpoints. Completion can offer local suggestions while indexing the workspace.

## 0.10.0 release notes

XRack 0.10.0 reduces rendering work in complex interfaces, expands the interactive 3D viewport, and specifies property initialization, binding, and write semantics at compile time.

- **Rendering performance.** Improved glyph shaping caches, glyph atlas uploads, and batched sampling to reduce work during table scrolling and rich-text updates. Layer compositing and partial redraw also improved. Benchmarks cover wide tables, streaming Markdown, and animation.
- **3D scenes.** `SceneView3D` expands materials, shadows, particles, instancing, render captures, and geometry queries. `MeshLoader3D` can load local models in the background, and picking results can drive ordinary 2D controls. 3D physics adds rigid bodies, joints, collision queries, and character control. Use **3D Stats** in VS Code to inspect render passes per viewport.
- **.xr language.** `:` initializes once, `<-` establishes a reactive binding, and `<->` links writable storage. The compiler rejects illegal writes across components and in callbacks. This release adds block-level view `if / else` and `for`, value-producing `if` expressions, inline callback implementations with signatures, and optional `let` type annotations.
- **Documentation and editor.** GitHub Pages adds an introduction to 3D, examples, and the viewport method reference. The language server, formatter, and VS Code highlighting support the new syntax. Hovering on a read-only `MeshLoader3D` output shows its type.

When migrating from 0.9.0, change declarations that used `:` to follow an upstream value to `<-`. Keep `:` for one-time initialization. Use `<->` when two properties share writable state and both ends allow the required writes. [Property semantics and examples](language.md#property-initialization-and-binding)

[Performance benchmarks](testing/README.md) · [3D scene guide](scene3d.md) · [.xr language reference](language.md) · [Cargo integration](cargo.md)

## 0.9.0 release notes

This release focuses on rendering complex interfaces. XRack reuses more layout and draw results when you scroll large tables, append rich text, or play animations.

- **Windows and layers.** Tracks damage in windows and redraws affected regions where possible. Reuses cached layers and batches common operations such as rounded corners, shadows, and alpha compositing.
- **Tables and lists.** Reuses row layouts, cell glyph positions, and glyph textures when the visible range changes during scrolling.
- **Rich text.** Retains laid-out paragraphs, processes appended Markdown incrementally, and draws the visible region. Agent Workbench uses this path for streaming conversations, command output, and file links.
- **3D.** Added the wgpu-backed `SceneView3D` with glTF, programmable materials and post-processing, shadows, picking, GPU instancing, particles, and trails. A 3D viewport can sit inside a 2D interface and reuse its rendered texture.
- **Benchmarks.** Added wide-table, long rich-text, vector-path, and transparent-card animation benchmarks. Reports break out scene preparation, submission, GPU wait, and total time.

[Run the benchmarks](testing/README.md) · [3D example](../examples/puzzle3d/README.md) · [Agent Workbench](../examples/agent-workbench/README.md)

## 0.8.0 release notes

- `.xr` callbacks support `if`, `for`, and record updates with shared AOT and interpreter semantics.
- Android uses Rust's `android-activity` host. Bazel builds a fixed set of APKs and runs device regressions for navigation, controls, input methods, accessibility, and native file operations.
- iOS expands UIKit editing, hardware keyboard and pointer input, drag and drop, and accessibility, including the system Button Shapes setting. An ARM64 device target verifies compilation and linking. Signed installation and on-device interaction remained to be verified.
- Record, replay, and save async interactions as UI regressions. Live debugging associates each request with a hot-reload generation, property writes, and window updates. The animation timeline shows sampled frames, layout coordinates, and timings.
- The optional media feature adds FFmpeg-based desktop audio recording, input device discovery, and a recording example.

## Prepare release packages

`python3 tools/release/package_xrackc.py` builds `xrackc` and the native MLIR static libraries for the current host with Bazel. It writes archives and SHA-256 files to `.tools/dist/`. On Linux and macOS it strips non-runtime symbols and checks that the archived executable starts. Archives also contain generated Rust bindings, ANTLR parser sources, and licenses. The Cargo staging templates live in `bundles/compiler` and `bundles/mlir`.

When staging a compiler package for macOS or Linux ARM64, use the ARM64 filter in XZ Utils 5.4 or later. Cargo extracts the original executable from the archive.

Each of the five compiler crates depends on a matching, version-pinned `-tail` crate. The build helper reads both parts as a single compressed stream. The primary package also carries the UI modules and license notices. The Windows main package budget includes the existing MLIR tail. CI checks the size of each final `.crate`.

### Check a candidate before tagging

1. Freeze the intended changes. Run `python3 tools/release/version.py set 0.17.0` when changing versions. This updates package manifests, templates, examples and lockfiles, including the separate Emberwatch workspace. Review both Cargo and Bazel locks for unrelated upgrades.
2. Run the checks below with Python 3.11 or later. The package command shares `BOOTSTRAP_CRATES` with CI and the publisher, including `xrack-core`, `xrack-macros`, `xrack-ecs` and `xrack-game`. It compiles the archived sources. Use `--allow-dirty` only for a local rehearsal. Use `--no-verify` only for archive inventory.
3. Once the intended commit is on main, start [Release candidate checks](../.github/workflows/release-preflight.yml) with `gh workflow run release-preflight.yml --ref main`. Check the commit in the run title. This read-only workflow pins that commit and starts full desktop CI, Python wheels and both mobile SDKs in parallel. Later main pushes only run [quick checks](../tools/ci/README.md#choose-a-run) and cannot supersede this run.
4. Wait for the complete candidate to pass. If a job never got a runner or failed for an infrastructure reason, retry the failed jobs in that run with `gh run rerun RUN_ID --failed`. A code fix requires a fresh candidate. Stable tag workflows require one successful candidate for the exact commit with all 23 release artifacts present and unexpired. Tag that verified commit explicitly, even if main has advanced.
5. Check mobile consumer results and the [device matrix](testing/mobile.md). Confirm the registry token can create new crate names. Tag only the verified commit. After publication, verify Gradle and SwiftPM consumers against the public registries.

```sh
python3 tools/release/version.py check --tag v0.17.0
python3 tools/release/package_vscode.py check-tag v0.17.0
python3 tools/release/version.py package
python3 -m unittest discover -s tools/ci
bazel test //tools:publish_crates_test //tests/mobile:package_sdk_test
```

The Cargo desktop host uses upstream AccessKit. Bazel includes the macOS tri-state accessibility patch.

Bazel and Cargo build `xrack-painter` and `xrack-renderer-wgpu` from the workspace. Applications can import drawing primitives from `xrack::renderer::painter`. When publishing a tag from before the renderer migration, use the release tools preserved for those tags.

Run [Release XRack](../.github/workflows/release-crates.yml) manually with the workspace version to check the runtime packages. To publish a release, push a tag matching the workspace version on an already merged `main` commit. The workflow uses each platform's CI artifacts and creates the compiler, MLIR, and parser packages from five Bazel archives. It publishes the runtime and syntax foundations, drawing core and renderer, packages containing Bazel artifacts, and then upper-level crates such as `xrack-interpreter`, `xrack`, and `xrack-build`. GitHub Releases contains the archives and checksums.

Configure the `CARGO_REGISTRY_TOKEN` secret in the GitHub `crates-io` environment and allow deployment from release tags. For a first release, the token must permit publishing new crates. If an upload stops partway through, rerun the same workflow. It verifies published versions and their source commits. Keep the workspace version, internal crate dependencies, host package versions, Bazel target versions, and Cargo consumer examples in sync.

When release tooling has changed since an existing stable tag, run **Release XRack** on `main`, enter the version, and select **Publish an existing release tag from main**. The `crates-io` environment must allow deployments from `main`. The job reads the tagged source, reuses artifacts from its successful candidate run (or the original main workflows for legacy tags), then verifies and publishes Cargo packages and GitHub archives with the current packaging tools. The candidate checks compiler and MLIR crate sizes on each platform.

## VS Code Marketplace

Run `bazel build --config=vsix //crates/xrack-lsp:vsix` from the repository root. The output is `bazel-bin/tools/xrack-<version>-<platform>.vsix`. Bazel uses `aspect_rules_js` to resolve dependencies from the pnpm lockfile. Packaging and publishing call the generated `vsce_binary` using the Bazel Node.js and npm toolchain. Bazel also provides the native binaries, fallback SDK, and licenses. CI runs `//tools:vscode_js_test` and `//tools:vscode_vsix_test` to verify the extension and its packaged binaries.

Stable Marketplace and Cargo releases use the same `vX.Y.Z` tag. Update the Cargo workspace and `crates/xrack-lsp/vscode/package.json` together and verify that Release candidate checks passed on the target commit. The workflow reuses the five platform VSIX packages from the candidate and publishes through the `vscode-marketplace` environment and the Marketplace's GitHub OIDC trust policy. [Release XRack](../.github/workflows/release-crates.yml) · [Marketplace](https://marketplace.visualstudio.com/items?itemName=SunJiahe.xrack)

If the Marketplace environment permits only version tags, rerun the original tag workflow after completing the Cargo release. The workflow verifies the published crate provenance and skips duplicate uploads. If `main` is allowed to deploy, run **Release XRack** on `main`, enter the stable version, and select **Publish the verified VSIX packages for an existing stable Cargo release**. This reuses CI artifacts from the tagged commit and verifies that the Cargo release succeeded. The `vscode-marketplace` environment must allow deployments from `main` for this action.

## PyPI

Run `bazel build //bindings/python:wheel` to produce wheels under `bazel-bin/bindings/python/dist/`. Bazel repairs Linux wheels with pinned auditwheel and patchelf versions. CI uses `//bindings/python:wheel_test` to install and test the final wheel in an isolated directory.

Before pushing `vX.Y.Z`, check that **Release candidate checks** verified all five wheels for the target commit. A stable tag triggers the [Python wheels](../.github/workflows/python.yml) publication job. It reuses the five platform wheels from that commit, verifies their versions and platforms, and uploads through Trusted Publishing in the `pypi` environment.

To resume a stable PyPI release, manually run **Python wheels** on `main` and pass the original tag as `release-tag`. The publication job uses the tagged commit and its wheels verified by the candidate workflow.

## C++ SDK

Compiler jobs for macOS ARM64, Linux x64 and ARM64, and Windows MSVC x64 and ARM64 run `python tools/release/package_cpp_sdk.py build`. They write
C++ SDK archives and SHA-256 files to `.tools/cpp-dist/`. The SDK contains
`xrackc`, `xrack-lsp`, the interpreter's shared library, headers, CMake configuration, generators, bundled `.xr` modules, and consumer examples.
Windows archives also include DLL import libraries. Packaging unpacks the SDK outside the repository, builds the host bindings and a `Canvas2D` consumer with CMake, runs tests, and checks incremental rebuilds after editing an SDK module.

The stable release job downloads SDK archives from CI for the same verified commit, checks each platform's version, source commit, contents, and checksum,
and uploads them to the existing GitHub Release. See the [C++ bindings guide](../bindings/cpp/README.md) for downstream use.

## GitHub Actions

Full [CI](../.github/workflows/ci.yml) tests Cargo desktop dependencies and the Bazel compiler on macOS arm64, Linux x64 and arm64, and Windows x64 and arm64. Each platform runs AOT and interpreter examples outside the checkout with staged release artifacts and uploads archives and checksums. The Linux x64 job also uploads Cargo-verified runtime packages. Use `//tests:gpu_test` for local hardware GPU tests.

Windows Cargo jobs verify a pinned [DirectX Shader Compiler archive](https://github.com/microsoft/DirectXShaderCompiler/releases/tag/v1.10.2611) and select the runner's native DLLs for wgpu. The test harness runs one case at a time to avoid contention between WARP devices. The depth and shadow comparison logs each camera angle and rendering path before readback. These settings apply only to the CI job.

Both x64 and ARM64 Windows runners use [Microsoft WARP 1.0.23](https://www.nuget.org/packages/Microsoft.Direct3D.WARP/1.0.23) for depth comparison, live mesh eviction, stationary path tracing and the clearcoat, glass and MSAA material tests. The workflow verifies the archive checksum and stages the native driver for the runner architecture in a temporary directory. Each test loads it in a separate process before creating its first graphics instance. The system driver and published packages stay unchanged.

The stationary scene runs at 64 × 36 on software D3D12 adapters and 320 × 180 on hardware. Each of four ray-traced frames must differ from the raster image in more than 100 color channels. A separate native triangle test checks a hit and a miss across four submissions using the same acceleration structures.

The compiler jobs upload an archive and checksums for each host. Five
separate Cargo consumer jobs download the matching archives from that same
run. They check package sizes, run the interpreter, and build the standalone
Rust, desktop and media examples on fresh runners. This keeps cold LLVM
builds and Cargo verification within separate job time limits. All five
consumer jobs must pass for the main workflow to succeed.

Compiler jobs use `setup-bazel` to cache Bazelisk, downloaded dependencies, and build outputs. Caches are isolated by OS and architecture. Download cache keys track Bazel, `MODULE.bazel`, and `Cargo.lock`. Build cache keys also track Bazel build rules. Windows jobs use the repository's Actions variables for the two Microsoft license acknowledgments.
