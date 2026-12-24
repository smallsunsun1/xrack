# Native code editor

This workspace uses a separate Rust widget package, an XR application and a single registration list. The application inherits the renamed dependency `editor_kit` from `[workspace.dependencies]` and imports its UI from `code-editor.xr`. The widget owns composition, a text document, a gutter and a visible grid of glyphs. The application supplies header and overlay slots. F2 changes a record containing an enum. F3 toggles a line bookmark through a two-way integer model.

```sh
bazel run --config=fast-ui //examples/code-editor:code-editor
bazel test --config=fast-ui //examples/code-editor:editor_test
```

For Cargo, run from the checkout root.

```sh
bazel build --config=fast-ui //crates/xrack-compiler:xrackc
export XRACKC="$PWD/bazel-bin/crates/xrack-compiler/xrackc"
export CARGO_TARGET_DIR="$PWD/.tools/cargo-build/code-editor"
cargo test --workspace --manifest-path examples/code-editor/Cargo.toml
cargo run --manifest-path examples/code-editor/Cargo.toml
```

The executable accepts `--snapshot output.png`. Select a range, type with an IME, try arrow keys with Shift, and use the platform shortcuts for undo and redo. The [integration tests](src/tests.rs) exercise the generated component and the actual interpreter. Compare the [provider](provider/src/lib.rs) and [public interface](provider/ui/code-editor.xr). A Cargo build regenerates the latter in its own output directory. The checked copy supplies the Bazel sandbox and development tools.

This example illustrates a fixed-cell source editor. Syntax colors use a simple per-line rule. It has no full language parser, proportional-font layout or bidi editing. The internal model shares unmodified lines. Publishing a changed `text` string still copies the full buffer. For richly formatted prose, see [Draft](../document-editor/README.md).
