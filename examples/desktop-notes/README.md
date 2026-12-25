# XRack Notes

This standalone Cargo app opens, edits, and saves UTF-8 text or Markdown source. The interface is written in `.xr`, and `xrack-build` generates Rust at build time. Open, Save, and Save As use native file dialogs. The app confirms before switching documents or closing a window with unsaved edits.

## Build and run

Use matching releases of `xrack`, `xrack-build`, and the development dependency `xrack-testing`. The build script fetches the precompiled `xrackc` for the host platform.

```sh
cd examples/desktop-notes
export CARGO_TARGET_DIR=../../.tools/cargo-build
cargo test --release
cargo run --release
```

On macOS use Command+O, Command+S, and Shift+Command+S for Open, Save, and Save As. On Windows and Linux use the equivalent Ctrl shortcuts. You can pass a document as the first command-line argument.

To test unpublished changes, run the script from the repository root with a prebuilt compiler archive. It stages the SDK and app in a temporary directory, runs Cargo tests, and builds a release executable.

```sh
export CARGO_TARGET_DIR="$PWD/.tools/cargo-build"
python3 tools/release/test_cargo_consumer.py .tools/dist aarch64-apple-darwin --desktop-notes
```

Replace the triple with the host platform for your compiler archive. You can also verify DSL generation in the framework repository.

```sh
bazel build //examples/desktop-notes:notes_ui
```

## Local macOS app bundle

Run the following from the repository root. The script creates an ad hoc signed `.app` for local testing. Use a new output directory.

```sh
sh tools/release/bundle-macos-app.sh \
  .tools/cargo-build/release/xrack-desktop-notes \
  ".tools/desktop-notes/XRack Notes.app" dev.xrack.notes 0.16.0
open ".tools/desktop-notes/XRack Notes.app"
```

## What the tests cover

- `cargo test` drives the component through edits, saves, reopen, failed saves, dialog cancellation, and close confirmation. It also checks what happens when a new edit arrives during a save. Tests use temporary files.
- Tokio blocking workers handle file reads and writes. `spawn_local` returns results to the UI thread. A save writes a temporary file in the same directory before replacing the target.
- To verify the native window, open a temporary `.md` file, edit it, use Save As, and try closing and reopening. Check the saved contents on disk.
