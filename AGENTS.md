# XRack development conventions

These conventions apply throughout the repository. Start with `git status --short` and preserve changes from other tasks.

## Backward compatibility

- XRack has no backward compatibility requirement. This applies across the entire repository, including public APIs, ABI, the `.xr` language, tools, protocols, project files and saved data. Make breaking changes directly when they improve the current design.
- Unless the user explicitly requests compatibility for a specific task, do not add or retain deprecated aliases, legacy re-exports, compatibility wrappers, dual readers or writers, fallback paths or migrations solely to support older versions. Remove superseded paths in the area being changed.
- Update affected in-repository callers, examples, tests, tooling and documentation together. Validate the current behavior and report unsupported inputs clearly.
- For generated artifacts, shader packages and performance caches, use one current format. Invalidate stale entries and regenerate them from their sources or new measurements. Keep hardware capability checks and correctness validation.

## Workflow

- Preset control styles and theme packs are out of scope. Do not propose, plan or implement them. Let applications own their visual design through custom control content, styling properties and accessible interaction states.
- A general-purpose UI Designer for XRack is out of scope. Do not propose, plan or implement one. Maintain the existing source editor, LSP, live preview and domain-specific tooling within their respective scopes.

| Change | Repository skill |
| --- | --- |
| Components, controls or observable UI behavior | [xrack-component-parity](.agents/skills/xrack-component-parity/SKILL.md) |
| `.xr` syntax, types, built-in functions and values, or public control APIs | [xrack-language-lsp](.agents/skills/xrack-language-lsp/SKILL.md) |
| Frame time, dropped frames or performance comparisons between execution backends | [xrack-frame-profiler](.agents/skills/xrack-frame-profiler/SKILL.md) |

- Implement each component feature in both the interpreter and Rust AOT. Share runtime semantics. Use one `.xr` fixture to compare properties, event order and interaction results. A preview using AOT fallback does not verify the interpreter.
- Update the `.xr` language server and affected VS Code highlighting alongside syntax or public API changes. Prefer shared definitions for types, built-in signatures and name resolution. Use both development skills for changes to a control's language interface.
- Preserve lazy binding evaluation, short-circuiting, the order of reads and writes in callbacks and repeated row identity. Test observable behavior and relevant failure cases.

## Game logic and visual editing

- Use XRack DSL (`.xr`) for general-purpose game scripts. Reuse the existing types, variables, functions, control flow, bindings and signal semantics. Complex or performance-sensitive systems may run in a Rust host or ECS.
- The visual logic editor edits `.xr`. Every node must map to an existing DSL construct and use the same semantic checks, compiler, interpreter and Rust AOT paths. A well-defined subset is acceptable. Keep layout and debug metadata separate. Do not introduce a second general-purpose scripting language, instruction set or executor.
- Material graphs, behavior trees, animation state machines and render graphs may retain domain-specific data structures and execution. Keep them scoped to their domains.

### Game and game-editor ownership

- Put behavior shared by native games, headless tests, Studio Play and exported players in `crates/xrack-game`. This includes gameplay components and their lifecycle, command validation and execution, fixed-step rules, physics and navigation, combat, animation and cinematic sampling, save migration and replay semantics. Register shared component types, dependencies, runtime state and observations once. A saved field name or a Studio consumer does not make a runtime rule editor-owned.
- Keep document edits, undo, selection, inspector and panel state, asset import and cooking, script compilation and debugging, preview controls and device or file adapters in `crates/xrack-game-editor`. Resolve UI or device input to typed commands at this boundary. A host can decide when to step and how to display results. Game rules and the ordering of a committed step belong to the core.
- Dependencies go from `xrack-game-editor` to `xrack-game`. Keep shared gameplay usable without the `studio` feature, compiler, interpreter, window or editor process. Pass explicit data or a narrow callback for host-specific operations. Keep Studio protocol bridges behind their existing feature gates. When moving shared types, update consumers to import them from their new owner.
- For a mixed change, put the rule and its headless regression in `xrack-game` first. Test the consuming adapter in `xrack-game-editor` or `examples/game-editor`. Verify the same scenario on Rust AOT and the interpreter when scripts or observable behavior are affected. Run `//examples/game-editor:watchtower_test` for changes to scene execution, saves, commands or replay.

## Code entry points

| Area | Source |
| --- | --- |
| Grammar, AST and built-ins | `grammar/Xrack.g4`, `crates/xrack-parser/src/antlr.rs`, `crates/xrack-syntax/src/{ast.rs,builtins/mod.rs}` |
| Type checking, HIR and compiler CLI | `crates/xrack-ir/src/semantic/mod.rs`, `crates/xrack-ir/src/debug_hir.rs`, `crates/xrack-compiler/src/{lib,main}.rs` |
| MLIR lowering and verification | `crates/xrack-mlir/src/lowering.rs`, `mlir/include/xrack/Dialect/XR/IR/Xrack.td`, `mlir/lib/Dialect/XR/IR/XrackDialect.cc` |
| MLIR optimization | `mlir/include/xrack/Dialect/XR/Transforms/Passes.td`, `mlir/lib/Pass/XrackPipeline.cc`, `mlir/lib/Dialect/XR/Transforms/VisualCache.cc`, `mlir/lib/Dialect/XR/Transforms/ScenePlan.cc` |
| Rust AOT and interpreter | `crates/xrack-codegen/src/lib.rs`, `crates/xrack-interpreter/src/{load,evaluate}/mod.rs` |
| State, layout, drawing and native hosting | `xrack-runtime`, `xrack-layout`, `xrack-renderer-wgpu`, `xrack-platform-winit` |
| Native platforms, bindings and SDKs | [Platform hosts](platforms/README.md), [bindings and shared C ABI](bindings/README.md), [SDK assembly and releases](bindings/sdk/README.md), [consumer projects](tests/mobile/README.md) |
| Language server, preview and MLIR LSP | `crates/xrack-lsp/`, `crates/xrack-preview/`, `mlir/tools/xrack-mlir-lsp-server/Document.cc`, `.vscode/` |

## Build and code conventions

- Write identifiers, comments, diagnostics and default copy in English. Use XRack `translations`, Fluent catalogs and `@tr` for localized UI. Put complete messages and arguments in translation entries. Use `<-` for properties that should react to locale changes. Branch on stable identifiers or typed fields. Preserve dedicated Unicode, IME, system language and localization test data. See [source language and translations](docs/development.md#source-language-and-translations).
- Keep shared Rust logic in `bindings/host`, the C ABI in `bindings/c`, and JNI and iOS bridges in `bindings/mobile/{android,ios}`. Mobile build plugins and release entry points belong in `bindings/sdk/`. Put verification apps and test-only assets in `tests/mobile/`. Example UI belongs in the corresponding `examples/` directory, or `examples/mobile-shared/` for shared screens. Tests reuse those screens. Run `bazel test //tests/mobile:package_sdk_test` after changing packaging paths to check the AAR, SwiftPM and C++ header layout.
- Organize native mobile code by responsibility in [platforms/](platforms/README.md). Prefer Rust for shared algorithms and state machines. Kotlin, Swift and Objective-C handle platform APIs, lifecycle and host conversions. When adding Android files, check the dependency boundary between `//platforms/android:native_host` and `//platforms/android:activity`, Maven source paths and SwiftPM file mapping.
- Use Bazel for builds and tests, Rust edition 2024 and C++20. Follow `.bazelversion`, `rust-toolchain.toml`, `Cargo.toml` and `MODULE.bazel`. Check both lockfiles and affected `BUILD.bazel` files during upgrades.
- The pinned `hermetic_android_toolchains` module downloads and verifies the Android SDK, NDK and ADB. Never locate Android build or test tools through `ANDROID_HOME`, `ANDROID_SDK_ROOT`, `ANDROID_NDK_HOME` or hardcoded local paths. Build APKs with `--config=android`. Run host ADB with `bazel run //bazel:adb -- ...`. Device tests declare ADB in Bazel runfiles.
- Use Kotlin and `kt_android_library` for the Android host. Update `bazel/android_maven_install.json` with AndroidX or coroutine changes. Check JVM names, static or instance methods, parameter signatures and nullability after JNI changes. Verify affected interactions on an Android emulator.
- In Rust application and library code, handle failures with `?`, `match` or `let else`. Bazel `--config=lint` and CI reject production `unwrap()` and `expect()`. Test assertions may use them. For a proven invariant, scope `#[expect(clippy::expect_used)]` to the smallest statement or function and explain the invariant with `reason`.
- Add type annotations to Python functions, methods and variables requiring explicit declarations, including bindings, examples, tests and build scripts.
- Bazel generates Python native `.pyi` files from PyO3 metadata and includes them in the wheel. Change interfaces in binding source.
- Format Python through the Aspect rules_lint Ruff target with `bazel run //bindings/python:format -- <files>`.
- Use the Bazel LLVM module for MLIR, TableGen, clang/libclang and SDKs. Both target and execution configurations use `@llvm//toolchain:all`. Check framework and re-export dependencies in `MODULE.bazel` when adding macOS frameworks.
- Edit source definitions for ANTLR, ODS and C API changes. Bazel generates the Rust parser, TableGen output and C bindings. Rust targets depend on `//grammar:xrack_antlr_rust` and `//mlir:xrack_mlir_bindings`. Preserve source locations in diagnostics. Use `clap` derive for CLI arguments and `thiserror` for compiler errors.
- Keep each function at or below 1,000 physical source lines, including its signature, comments and blank lines. Split by responsibility and preserve the order of side effects. Run `bazel run //tools/ci:function_length` for the Rust, C/C++, Python and JavaScript check, including tests and examples.
- Organize handwritten Rust with `mod` and public crate-root APIs. Use `name/mod.rs` for modules with Rust submodules and `name.rs` for leaf modules. Keep crate entry points in place. Do not use `#[path]` or `include!` for handwritten modules. Generated code may use build-system entry points. Keep Bazel `srcs` aligned with modules. Use absolute standard library and runtime paths in generated code to handle DSL declarations that shadow Rust types.
- Expose MLIR to Rust through the C ABI in `mlir/include/xrack-c/Xrack.h`. Operation and SSA references stay within the lifetime of the module owning the context. Compare `--emit mlir-raw` and `--emit mlir`. Use `--emit hir` for frontend output. Declare application `sources` and `assets` through `xr_ui_library`.
- Layout, hit testing, rendering and accessibility consume the same prepared scene. Layout uses logical pixels. Keep component state and rendering on the UI thread. Applications may use Tokio for asynchronous I/O, then await results through `spawn_local` or post them with `invoke_from_event_loop`.
- Preserve the disk cache in `.bazelrc`. Locate outputs with `bazel info bazel-bin`. Use `.tools/cargo-build/` for Cargo dependency management, packaging or static analysis. Avoid a repository-root `target/`. If Bazel reports an isolation mismatch in the module lock, inspect it and use `--repo_env=CARGO_BAZEL_ISOLATED=false` as needed.

## Website

- Build the GitHub Pages site in `site/` with `bazel build //site:pages`. The reference uses built-in control definitions, completion candidates and repository Markdown.
- Update affected properties, callbacks, commands and examples with each control change. Document usage in `docs/controls.md`, `docs/models.md`, `docs/desktop.md` or `docs/language.md`. Update completion candidates and, when affected, the demo in `site/index.html`.
- After control or syntax changes, build `//site:pages`. Verify that the reference search finds the control and that types, callback signatures and examples are correct.

## Verification

Run the targets relevant to your changes. See [development](docs/development.md) for the full suite, formatting and Clippy commands.

| Area | Bazel targets |
| --- | --- |
| Parser, semantics and expressions | `//crates/xrack-parser:parser_test`, `//tests:compiler_test`, `//tests:expressions_test` |
| MLIR optimization and editor | `//tests:mlir_pass_test`, `//tests:mlir_filecheck_test`, `//tests:mlir_lsp_test` |
| Components and execution parity | `//tests:interpreter_parity_test`, `//crates/xrack-interpreter:interpreter_test`, `//tests:ui_interaction_test` |
| Models, binding, layout and images | `//crates/xrack-runtime:property_test`, `//crates/xrack-layout:layout_test`, `//crates/xrack-assets:assets_test` |
| Language server, preview and desktop | `//crates/xrack-lsp:xrack_lsp_test`, `//crates/xrack-preview:preview_test`, `//crates/xrack-platform-winit:async_test` |

Organize [regression tests](tests/README.md) by domain. Keep benchmark drivers, timing loops and comparison code for other frameworks under [benchmarks/](benchmarks/README.md). Shared fixtures in `tests/support/` must run without peer SDKs. Register each test once in `tests/ci_suites.bzl`.

GPU tests are tagged `manual`. Run `bazel test //tests:gpu_test` explicitly with a graphics adapter and system fonts. For handwritten Rust tests and examples managed only by Bazel, use `rustfmt --edition 2024 --config skip_children=true --check` on individual files.

After dependency or build rule changes, run `CARGO_BAZEL_ISOLATED=false bazel run //:rust_project -- //... //tests:gpu_test //tests:scene3d_test` to refresh the Rust Analyzer graph. Regenerate C++ commands with `python3 tools/editor/compile_commands.py` after C++ action changes. See [VS Code and preview](docs/editor.md) and [development](docs/development.md) for editor and static analysis configuration.
