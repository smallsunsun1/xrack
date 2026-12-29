# Rich text in XRack and Qt Quick

This comparison is for chat, notes, help pages and editing surfaces. It covers the [XRack text controls](../controls.md#text-measurements-and-queries) and the [Draft example](../../examples/document-editor/README.md). A document editor with page layout is outside the scope of these checks.

## Which layer owns an edit?

Qt Quick exposes [TextEdit](https://doc.qt.io/qt-6/qml-qtquick-textedit.html) and its control variant [TextArea](https://doc.qt.io/qt-6/qml-qtquick-controls-textarea.html). An editor can parse markup, retain the formatted document and operate on the selection. Qt also documents [TextSelection](https://doc.qt.io/qt-6/qml-qtquick-textselection.html) and the file operations on [TextDocument](https://doc.qt.io/qt-6/qml-qtquick-textdocument.html) as technology previews in Qt 6.12.

XRack stores committed input in `text` and renders `styled-content` only when it describes exactly those bytes. The application owns the document. This lets a chat editor, code highlighter or external model replace the styles independently. It also means a standalone `TextArea` cannot automatically carry styles through a paste or serialize a styled file. Draft connects the editor to `RichDocument` for style edits, undo, redo and saving.

| Use case | XRack status | Important boundary |
| --- | --- | --- |
| Inline emphasis and links | Display, selection, hit testing and activation in `StyledText`, `TextEdit` and `TextArea` | Use local logical points including padding. The Qt `TextEdit.linkAt` API uses content coordinates. |
| Formatting toolbar | Five independent three-state reads, including mixed and backward selections | Reads describe explicit marks. The insertion caret follows typing affinity. Apply changes with the document model. |
| Composing text | The projected replacement carries its inline style | The committed selection is authoritative. Editor links are suspended while composing. |
| Copy or cut | Opt-in HTML alongside plain text on desktop, browser main thread and participating Rust hosts | Plain text is the default. Passwords are excluded. The C and native mobile paths still use plain text. |
| Paste | Inserts plain text using the existing identity and revision checks | Importing an HTML string explicitly is a separate operation. A normal paste does not apply clipboard markup. |
| Document structure | Text paragraphs, explicit inline marks and host-resolved image blocks | No inline object occupying a caret stop, structured table, paragraph format model or automatic renumbering of edited lists. |

## Reproducing the comparison

The reference run used Qt Quick 6.12.1 with the offscreen platform and a private clipboard. It did not send keys to the desktop. For each row below set the same input on a QML `TextEdit` with an explicit `RichText` or `MarkdownText` format, and call `Strings.from-html` or `Strings.from-markdown` in XRack. Compare visible text, character formats, link destinations and document structure independently. The [Qt HTML subset](https://doc.qt.io/qt-6/richtext-html-subset.html) is finite. Browser CSS is a separate target.

| Input | Qt Quick observation | XRack observation |
| --- | --- | --- |
| Bold, italic, underline, strike and code | Inline character formats | Inline style runs |
| A link covering bold, plain and italic spans | Same destination across styles | One link range across multiple runs |
| Two different heading levels | Distinct block heading levels | Bold text with paragraph breaks, no heading levels |
| Right-aligned paragraph followed by a left-aligned one | Per-paragraph alignment | Unsupported attribute causes literal fallback |
| Font family and 24 pt size on a span | Font attributes on the run | Literal fallback for unsupported declarations |
| Inline background color | Character background brush | Literal fallback |
| Subscript and superscript | Distinct vertical alignments | Literal fallback |
| Ordered list starting at four | List membership and numbering | Visible 4 and 5 prefixes in the text |
| HTML table with four cells | Four table cells | Literal fallback |
| Image between A and B | Object between the two characters | Literal fallback in the string converter. Document import with a resolver creates a separate image block. |
| Repeated spaces and a line break under `white-space:pre-wrap` | Whitespace preserved | Whitespace preserved |
| Markdown emphasis, strike and an anchor | Styled characters and destination | Style runs and a link |
| Markdown pipe table | A table object | Literal delimiters in a paragraph |
| Markdown task items | List items with check markers | Bullet and checkbox characters in the text |
| CJK, joined emoji, color, entities and a link | Unicode characters and formats | Grapheme-safe ranges, RGB color and link |

For an independent outgoing clipboard check, put `Strings.to-html(value)` and `Strings.plain-text(value)` on the private clipboard as HTML and plain text. Paste into an empty rich Qt editor. Compare with the **XRack visible string**, mapping Qt line and paragraph separators to LF. All 15 exported samples matched on this criterion. Also inspect the actual font marks, RGB color and URLs. A literal fallback can round-trip perfectly while still lacking the original structure.

To check pointer behavior, combine the two Qt editor types, both markup formats and both read-only states. Enable hover on the control. With a linked word surrounded by plain text, move in, click, move out and select part of it. In XRack also move the pointer off and back before releasing, scroll a second link into view and replace the source while the button is down. Verify that only a stationary click on the original document activates a link.

Test font fallback separately from format metadata. With an upright-only family, an italic run should tilt without changing its advance or link bounds. A genuine italic face or an applicable variable font axis must not receive another tilt. For bold CJK text with a Latin primary font, verify that the fallback family supplies a heavier face when available and that returning to regular text restores the original pixels. A style flag alone cannot prove that formatting reached the display.

## Regression tests

```sh
bazel test --config=fast-ui //crates/xrack-runtime:property_test //crates/xrack-layout:layout_test \
  //tests:control_states_test //crates/xrack-platform-winit:async_test \
  //tests:compiler_test //crates/xrack-lsp:xrack_lsp_test //examples/document-editor:editor_test
bazel test --config=fast-ui //tests:gpu_test --test_arg=rich_text_editor_links
```

The tests use one [control fixture](../../tests/ui/controls/control_states.xr) for generated and interpreted execution. Clipboard tests inspect outgoing data and simulate failed or delayed replies. They do not require Qt or replace the user's clipboard. See [system input checks](document-input.md) for real platform probes.

## Recommended next steps

1. **Make rich paste one document edit.** Offer an explicit document-owned paste path. Recheck the focused item, row, document revision, selection and composition after each asynchronous read. Accept a bounded, validated subset, prefer the plain alternative on rejection and perform no network or file access. One undo should restore text, marks, links and selection together.
2. **Expose formatting commands to declarative clients.** Provide one writable owner for the text and runs. A toolbar toggle should preserve unrelated marks and links, support caret typing attributes and share the editor's undo history. A highlighter-owned value must remain read-only to these commands.
3. **Model blocks and typography.** Store heading level, alignment, direction, list identity and indentation separately from characters. Add font family, size, background and vertical position with consistent metrics in layout, hit testing, IME and accessibility. Splitting a list item should create another item and renumber the rest.
4. **Add inline objects before tables.** Give images a stable identity, measured baseline, alt text and a single selectable position. Require an application-supplied resolver. Verify wrapping, deletion, copy, undo, save and screen reader traversal before introducing table cells and cell navigation.
