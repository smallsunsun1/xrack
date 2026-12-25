# Draft

Draft is a standalone desktop editor built from one `TextArea`, a `RichDocument` and a separate Rust control package. Run these commands from the XRack checkout.

```sh
bazel run --config=fast-ui //examples/document-editor:document-editor
bazel test --config=fast-ui //examples/document-editor:editor_test
```

To use Cargo, build the compiler from the same checkout. The example uses local path dependencies.

```sh
bazel build --config=fast-ui //crates/xrack-compiler:xrackc
export XRACKC="$PWD/bazel-bin/crates/xrack-compiler/xrackc"
export CARGO_TARGET_DIR="$PWD/.tools/cargo-build/document-editor"
cargo test --manifest-path examples/document-editor/Cargo.toml --workspace
cargo run --manifest-path examples/document-editor/Cargo.toml
```

## Try it

1. Select text across a paragraph break. Toggle **Bold** and **Italic** independently, then undo just the italic formatting.
   Use **Code** for monospace text. **Color…** applies a foreground color across the selection, and **Auto color** removes only that color. Canceling the picker restores the original anchor and caret. If the draft changes while the picker is open, the editor discards the old range.
2. Find `kite`, replace all occurrences and undo once. The original formatting should return with the words.
3. Click the word counter. Its Rust instance switches to a grapheme count and signals the host.
4. Open a UTF-8 text or Markdown file. Save as `.xrdoc`, reopen it and check the formatting and links. Markdown input is parsed into the editor's supported styles. Saving requires a new `.xrdoc` path for an imported document.

Use Command on macOS or Control elsewhere with B, I, U, F, Z, Shift+Z, O or S. The app also accepts an input path on the command line. To export the initial view without opening a window, pass `--snapshot /absolute/path/draft.png` followed by an optional input file.

## How it works

- [editor.xr](editor.xr) binds the editable string and the style ranges to one multiline input. [main.rs](src/main.rs) translates selection offsets, handles commands and compares with the last saved document.
- [storage.rs](src/storage.rs) validates ranges on open and atomically replaces the destination on save. `.xrdoc` is a versioned example JSON format. It preserves text, styles and links. It omits history, cursor state and image blocks.
- [word-meter](word-meter/src/lib.rs) exports a typed Rust control. Its [build script](word-meter/build.rs) generates the interface. The [import map](xrack-imports.json) lets LSP and Bazel use a checked copy before Cargo runs. A test compares that copy to `WordMeter::DECLARATION`. The private `MeterStyle` stays in Rust. A tint update reuses existing drawing commands, while changing the count or bar geometry rebuilds them.
- [CodeEditor](src/derive_example.rs) is a separate test of the derive syntax. Its activation handler changes a string and emits a pair of coordinates. The editor window itself uses `TextArea`.
- [Parity tests](src/parity.rs) load the same UI through MLIR and Rust AOT, then check independent state and event order.

See [Rust control packages](../../docs/custom-items.md) and [rich document editing](../../docs/desktop.md#edit-rich-documents).
