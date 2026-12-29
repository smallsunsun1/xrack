# Draft

Draft is a desktop editor with a single undo history for text, formatting and pictures. Ordinary paragraphs, inline pictures and table cells share a text surface. Inserting a standalone picture adds a scrollable preview in reading order. Choose **Edit** next to a section to work on it in the left editor.

Run from an XRack checkout.

```sh
bazel run --config=fast-ui //examples/document-editor:document-editor
bazel test --config=fast-ui //examples/document-editor:editor_test
```

To open an example with a local image, use the absolute path so the Bazel launch directory does not affect file lookup.

```sh
bazel run --config=fast-ui //examples/document-editor:document-editor -- \
  --locale zh-CN "$PWD/examples/document-editor/field-notes.xrdoc"
```

Pass `--locale en-US` or `--locale zh-CN` for a specific interface language. Add `--snapshot /absolute/path/draft.png` before the optional input path to render the initial view and exit.

Pass `--inline-images` with a Markdown or HTML path to keep pictures in the text flow and preserve editable lists. The default file importer places pictures in standalone blocks. Both paths accept rectangular tables.

Use `--export-xrdoc` to import a file without opening a window. This command requires a new destination and refuses to overwrite an existing file.

```sh
bazel run --config=fast-ui //examples/document-editor:document-editor -- \
  --export-xrdoc "$PWD/notes.xrdoc" "$PWD/notes.md"
```

For Cargo, build the compiler from the same checkout. The example uses local path dependencies. Use the Bazel build for the [native provider checks](../../docs/testing/document-input.md), which depend on the workspace's AccessKit patches.

```sh
bazel build --config=fast-ui //crates/xrack-compiler:xrackc
export XRACKC="$PWD/bazel-bin/crates/xrack-compiler/xrackc"
export CARGO_TARGET_DIR="$PWD/.tools/cargo-build/document-editor"
cargo test --manifest-path examples/document-editor/Cargo.toml --workspace
cargo run --manifest-path examples/document-editor/Cargo.toml
```

## Rich notes

```sh
bazel run --config=fast-ui //examples/document-editor:document-editor -- --rich-demo --locale en-US
bazel run --config=fast-ui //examples/document-editor:document-editor -- --rich-demo --locale zh-CN
```

Select several words and toggle Bold, Italic or Underline. Use Ctrl+B, Ctrl+I or Ctrl+U on Windows and Linux, or Command+B, Command+I or Command+U on macOS. Try the same actions with only a caret, then type. Select a link and change its color or clear its marks. Its destination stays attached. Highlight the selection and use **No highlight** to remove only the background.

- Pick a local font and a size. Select a digit in a formula and try **Superscript** and **Subscript**. Try **Heading 1**, **Heading 2**, alignment and **Space after** across several paragraphs.
- Choose **Lists** to number or indent the selection, make a task list or toggle a task. Enter continues a list and Enter on an empty item ends it. **Paragraphs** brings back the paragraph toolbar.
- Choose **Links** or press Ctrl+K (Command+K on macOS). Enter a fragment such as `#bridge`, an HTTP or HTTPS destination, or a mailto URL and choose **Apply**. **Remove link** preserves the words. Try Ctrl+D or Command+D to duplicate a formatted selection.
- Click the sunrise illustration to insert it at the caret. A picture is one selectable object. Duplicating the selection retains its asset, while external copy uses its description.
- Choose **Table** and **Insert 2 × 2**. Type in the first cell and use Tab or Shift+Tab to move between cells. Add a row or column, toggle header styling, then undo the changes. Wide single-line cells can scroll horizontally. Choose **Done** to return to paragraph tools.

Use **Insert excerpt** to replace the selection with a styled quotation. Undo once to recover the selection, original text, formatting and links. Copy and paste between two windows to try the [formatted clipboard](../../docs/desktop.md#formatted-paste). This in-memory scratchpad never opens or saves a file.

The main Draft window has separate **Insert image…** and **Inline image…** file actions. Both use the selection captured before the file dialog opened. For an inline picture, Draft preserves its proportions inside a 96 × 64 logical pixel box and takes the initial description from the filename.

`RichPad` in [editor.xr](editor.xr) uses a single `styled-content <-> root.note` binding. Its toolbar and shortcuts call the editor directly. The main Draft window uses a separate `RichDocument` model to manage image blocks and files.

## Live text preview

```sh
bazel run --config=fast-ui //examples/document-editor:document-editor -- --text-demo --locale en-US
bazel run --config=fast-ui //examples/document-editor:document-editor -- --text-demo --locale zh-CN
```

Edit the source on the left. The right side renders the current Markdown or HTML fragment. Switch formats to try the other sample and switch back to recover your own edits. The two drafts live in memory. This mode never opens or saves a document. Add `--snapshot /absolute/path/preview.png` to capture the initial screen.

While an input method is composing, the preview uses the displayed string. The left footer shows marked text. Committing or cancelling ends the preview, and changing formats starts a fresh document revision. Select text in the preview to copy it. Point at a link to inspect its destination or activate it to keep the destination in the footer. No browser opens.

`TextPreview` in [editor.xr](editor.xr) uses `Strings.from-markdown`, `Strings.from-html`, `display-text`, `preedit-text`, `line-count`, `hovered-link` and `accessible-labelled-by`. No Rust callback parses or rewrites a draft. Image resolution and file import are separate features of the main editor.

## Try it

Select the bold phrase and a few plain words in the first paragraph. A minus sign marks a mixed selection. Click Bold to format it uniformly, then Undo to restore the mix. All five toolbar marks follow selection changes independently. At a collapsed caret the toolbar displays the insertion style. Draft still applies formatting commands to explicit selections.

Hover over the bird index link in the main editor. Its destination appears in the footer. A click shows the destination without launching an external application. Drag across a link to select its text. The editor and live preview opt into formatted copying, so a compatible destination can preserve marks and links. Paste into Draft currently inserts the plain representation. See [compatibility notes](../../docs/testing/rich-text.md).

1. Select text across a paragraph break. Toggle **Bold** and **Italic**, then undo once to keep only the bold change. **Code** uses a monospace font. **Color…** changes the foreground and **Auto color** restores the inherited color. Canceling the picker restores the original anchor and caret. A replaced draft invalidates the picker's old selection.
2. With the default sample, find `kite`, replace all matches and undo once. The original formatting should return with the words.
3. Choose **Insert image…** at a caret or selection. The editor splits the paragraph there and puts the caret after the picture. Use **Alt text…** to describe the image, then try **Remove**, **Undo** and **Redo**. These edits share the same history as typing.
4. Search a document with pictures. **Find next** switches to the section containing the next match. **Replace all** edits every text section in one transaction. Matches can span adjacent paragraphs and stop at image boundaries. Descriptions are separate from paragraph text.
5. Click or activate the word counter to switch to a grapheme count. Both counts cover all text sections.
6. Choose **Save as…** and give the copy a `.xrdoc` name. Reopen it from another directory. The pictures, descriptions, formatting and links should still be there.

Use Command on macOS or Control elsewhere with B, I, U, F, Z, Shift+Z, O or S.

## Import and storage

Draft imports UTF-8 text, Markdown (`.md`, `.markdown`) and a subset of HTML (`.html`, `.htm`). Put a PNG next to a document and write `![A blue ridge and a lake](landscape.png)` or `<img src="landscape.png" alt="A blue ridge and a lake" width="72">`. Use a separate paragraph for each block picture, or import with `--inline-images` for pictures surrounded by text.

```sh
bazel run --config=fast-ui //examples/document-editor:document-editor -- \
  --inline-images --export-xrdoc "$PWD/illustrated.xrdoc" "$PWD/notes.md"
```

- Headings retain levels 1–6. Paragraphs support horizontal alignment, explicit left-to-right or right-to-left direction, and top and bottom spacing. HTML supports `sub`, `sup`, emphasis, decorations, code and links. A `span` can specify six-digit RGB foreground and background colors, a local font family and an absolute size in px or pt. The HTML and Markdown importers share the same rectangular table model.
- Each table cell contains one paragraph. The current subset accepts at most 64 columns and 4096 cells. Nested tables and merged cells are unsupported.
- The host loads PNG or JPEG files under the source directory. Use relative paths with forward slashes. Absolute paths, parent traversal, symbolic links, network addresses and data URLs are rejected. The file picker can explicitly select an image from elsewhere.
- Scripts, event handlers, external stylesheets, unknown HTML elements and unsupported style declarations fail the import. A linked image requires the inline importer. The preview displays link destinations without launching them. Failed imports leave the active document intact.
- Imported text is limited to 8 MiB and each imported picture to 16 MiB. A document supports 128 images, at most 4096 pixels per edge and 16,777,216 pixels in total. A description can use up to 4096 UTF-8 bytes. An encoded document can use up to 64 MiB.

[Storage](src/storage.rs) validates the complete document and saves through a temporary file in the destination directory. The example JSON format uses UTF-8 byte offsets. Missing optional style fields inherit their defaults.

Draft reads and writes one document format, version 3. Every document has an ordered `blocks` array. A paragraph holds text, run and link ranges, optional paragraph properties and inline image records. Table coordinates live on the cell paragraphs. Both standalone and inline images reference a shared array of base64-encoded PNG assets. The loader rejects other versions.

The document can be reopened without the original assets. Saving omits the undo stack, caret and source markup. Page layout, floating objects, arbitrary HTML/CSS and exact source round trips are outside this format.

## How it works

- [editor.xr](editor.xr) binds a single `TextArea` to the active text section. [main.rs](src/main.rs) translates offsets to `RichDocument` positions, updates the preview and compares content with the last saved snapshot. The editor changes `document-revision` on replacement to discard pending input even if both strings are identical.
- [The document model](../../crates/xrack-runtime/src/input/document/sections.rs) groups adjacent paragraphs. Standalone image blocks retain their own identity. Each inline picture occupies one U+FFFC object in the editing string. The [markup importer](../../crates/xrack-runtime/src/input/document/markup.rs) delegates image resolution to the application.
- [WordMeter](word-meter/src/lib.rs) exports a typed Rust control with switch semantics. Its [build script](word-meter/build.rs) generates the interface. The [import map](xrack-imports.json) lets the language server and Bazel use a checked copy before Cargo runs. The private `MeterStyle` stays in Rust.
- [CodeEditor](src/derive_example.rs) tests the derive syntax. The [parity tests](src/parity.rs) exercise the same UI through MLIR and Rust AOT, including section controls, composition invalidation and picker state.

See [rich document editing](../../docs/desktop.md#edit-rich-documents), [Rust controls](../../docs/custom-items.md) and [input and accessibility checks](../../docs/testing/document-input.md).
