# Rich text in XRack and Qt Quick

These checks cover chat, notes, editable forms and help pages. They compare document meaning, text positions and rendered results separately.

## Choosing a text surface

- Use [`StyledText`](../controls.md#text-measurements-and-queries) for formatted display, selection and links.
- Use [a writable styled editor](../controls.md#editing-a-styled-value) for interactive notes. Bind one `styled-text` property to `TextEdit` or `TextArea`. Commands operate on the live selection. Typing, formatting, duplication, table changes and paste share one history.
- Use [`RichDocument`](../desktop.md#edit-rich-documents) when an application owns the document, search, file operations and standalone image blocks. The [Draft example](../../examples/document-editor/README.md) exercises both ownership models.

Qt Quick exposes [TextEdit](https://doc.qt.io/qt-6/qml-qtquick-textedit.html), [TextArea](https://doc.qt.io/qt-6/qml-qtquick-controls-textarea.html), [TextSelection](https://doc.qt.io/qt-6/qml-qtquick-textselection.html) and [TextDocument](https://doc.qt.io/qt-6/qml-qtquick-textdocument.html). The selection and document APIs are technology previews in Qt 6.12. Use the [Qt HTML subset](https://doc.qt.io/qt-6/richtext-html-subset.html) when choosing test inputs.

| Operation | XRack behavior | Check |
| --- | --- | --- |
| Font and color | Per-run family, size, numeric weight, feature tags, variation axes, word and letter spacing, baseline, marks, foreground and highlight | Read uniform, mixed and inherited selection states. Move the caret after setting a typing style. |
| Paragraph formatting | Heading levels 1–6, quotes, dividers, justified lines, base direction, margins, indentation, background and line height | Mix scripts and sizes. Check line heights, bidi order, selection and native input-method anchors together. |
| Links and duplication | Edit or remove a destination on the selection or the word at the caret. Duplicate the formatted selection immediately after it. | Reverse the selection before duplicating. Undo should restore its direction. Editing a link fragment preserves both outer portions. |
| Lists | Bullets, circles, squares, decimal, alphabetic and Roman numbering, and tasks with eight nesting levels | Copy the second item of a list starting at four. Enter continues numbering. Deleting its first item keeps the start. Toggling a task must not shift the text. |
| Images | One U+FFFC grapheme refers to an application-owned image and description | Measure the object and test activation inside its link. A plain copy substitutes the description. An approved rich copy can also carry PNG data. Duplicating the range keeps the image. |
| Tables | Nested grids, multiple paragraphs per cell, wrapping, merged cells, row and column operations, vertical alignment and preferred widths | Compare anchors, text, spans and shared first-line baselines, including inline pictures. Tab skips covered slots. Check hit testing on every wrapped line. |
| Preedit | The transient replacement inherits its typing style | Change focus, row or document while composing. No late event may modify the replacement document. |
| Files | One current Draft schema with a block sequence and a shared PNG array | Remove the source pictures and reopen a copy. Check a malformed row, missing asset index and unsupported version. |

## Running the automated comparison

The [exchange driver](../../benchmarks/ui/rich_text_exchange.py) checks the [authored corpus](../../benchmarks/ui/rich_text_cases.json) against a Qt Quick `TextEdit`. Install PySide6 Essentials and psutil in a separate Python environment. The drivers use the manual benchmark binary. On Windows use the `.exe` suffix.

```sh
bazel build --config=fast-ui //benchmarks:ui_text_benchmark
python benchmarks/ui/rich_text_exchange.py \
  --xrack bazel-bin/benchmarks/ui_text_benchmark \
  --output .tools/rich-exchange --check --check-properties
python benchmarks/ui/rich_edit_compare.py \
  --xrack bazel-bin/benchmarks/ui_text_benchmark \
  --cases latin:128 mixed:48 mixed:512 mixed_tail:512 styled:512 picture:256 grid:48 wrap:256 \
  --current-only nested:24 \
  --frames 48 --warmup 16 --runs 3 --output .tools/rich-frames
```

Choose a fresh output folder each time. A previous executable built with the same frame harness can be supplied with `--before`. Keep the two build directories independent and finish linking each binary before using it. The driver rejects identical binaries, records input and binary SHA-256 values, and checks for a common Direct3D 12 adapter on Windows. The comparison rotates process order across runs. To replay an interrupted round in a fresh folder, set `--first-run` to its zero-based index and `--runs 1`. This preserves the engine order. Keep the entire paired round, including all non-warm-up frames, when evaluating a replay. Each process loads a fresh editor and renders to an 800 × 480 texture. The driver verifies that the first key modified the intended position and checks the restored text after a whole number of 16-key cycles. One cycle inserts eight characters and removes eight. The grid case types inside a cell. The tail case scrolls to the last paragraph and edits there. The nested case edits the first inner grid. Use `--current-only` for workloads that the prior binary cannot read.

The picture sample reuses a known 1 × 1 RGBA pixel at a 24 × 18 display size. XRack pre-registers its pixels. Qt resolves a data URL with the corresponding PNG. The benchmark counts the image color in each of the four readbacks and fails if an image is missing. The initial load times include different resource lookup paths and cannot measure the relative speed of PNG decoding.

The timer starts at the editor operation and ends after the GPU fence. Screenshots come from the timed texture outside the interval. The measured costs include the engine's own text layout, drawing, command submission and GPU wait. Phase boundaries differ between engines. Compare wall time and inspect phase breakdowns within each engine. OS event delivery, IME latency, presentation and monitor refresh are outside the measurement. The Qt worker uses Python to invoke QML and the scene graph. Private process memory includes driver and host allocations. Compare changes from the primed editor. Font fallback, line heights and the number of visible rows can differ.

## Inspecting results

Use a private Qt Quick 6.12.1 offscreen platform. Set `QT_QPA_PLATFORM=offscreen` before constructing the application and verify the active platform. Set the QML editor format explicitly to `RichText` or `MarkdownText`. In XRack, use `Strings.from-html` or `Strings.from-markdown`. Supply image assets separately. Whole-document parsing and clipboard import have different trust boundaries.

1. Inspect the original Qt document, recording visible text, character formats, link destinations, heading level, alignment flags, list style, depth, ordinal, check state and table coordinates.
2. Call `selectAll()` and `copy()` in Qt. Read both plain text and HTML from that private clipboard. Paste that pair back into a fresh document in the same Qt editor as a control.
3. Pass the pair to `StyledText::from_clipboard_html`. Insert the result into an empty `StyledText` with `with_fragment`. Verify the editing bytes after CRLF normalization. For a known image, separately exercise `from_clipboard_html_with_inline_images` using a preloaded name-to-asset map.
4. Read the XRack HTML export in Qt. Compare the same fields with both Qt documents. Normalize adjacent runs of identical attributes, excluding newline characters. Check UTF-8 and UTF-16 offsets in their respective coordinate systems.
5. For Qt selection operations, try a forward and reversed word, a whole line with and without its newline, an empty caret and a partial link. Verify the new selection, subsequent typing and undo. In XRack, assert both generated and interpreted results from the same source.

### Initial Windows clipboard sample

The 26 inputs included five basic marks, inline and standalone links, RGB foreground and highlight, font size and family, superscript and subscript, headings, alignment, hard breaks, preserved whitespace, multilingual combinations, ordered and task lists, HTML and Markdown tables, and an inline picture.

| Criterion | Result |
| --- | --- |
| Default bounded HTML import | 25 of 26 accepted. The image source was unresolved. |
| Explicit preloaded image map | 26 of 26 accepted. The picture between A and B was a 58 × 36 object with the description Hills. An empty map rejected it. |
| Matching visible text on Qt readback | All 25 default imports matched. |
| Matching measured character and block attributes on Qt readback | 23 of 25 matched the original Qt document. Markdown link underlining and a vertical alignment flag on Markdown table cells changed. Both changes also appeared when Qt read its own clipboard HTML directly. |
| Structure checks | Both 2 × 2 grids retained all four cell coordinates. The ordered list showed 4 and 5. Both task check states survived. |

A matching readback demonstrates the measured properties for these inputs. It cannot establish identical rasterization, complete format coverage or native screen reader behavior. The clipboard can place an opening paragraph or list tag outside its fragment marker. Use both MIME representations when evaluating this case.

For pointer checks, hover, click, drag across a link, move away and back before releasing, scroll the editor and replace the document while the button is down. Only a stationary click on the original link should activate it. For font fallback, compare a Latin family with a CJK fallback, synthetic slant and a real italic face. Check that a font change invalidates cached geometry and reverting it restores the original pixels.

### Focused import checks

Run the same input through Qt Quick TextEdit, the Draft file importer with inline images and a dynamic `Strings.from-html` or `Strings.from-markdown` binding. These paths have different resource policies. Use a known local PNG and verify the embedded bytes separately from any exported description.

| Input | Expected observation |
| --- | --- |
| Two adjacent nonempty paragraph elements | Two blocks and one LF. Use `<p style="-qt-paragraph-type:empty"><br></p>` for an explicit empty block. An unstyled empty paragraph followed directly by a paragraph collapses. |
| A Markdown reply with bold, a nested quote, a rule and a link | Both marks and the link survive. A break has an empty editable line. A quoted caret reports its depth. |
| A paragraph with left and right margins, a negative indent and percentage line height | The first line can use the leading margin. Wrapped lines retain the margins. An RTL paragraph mirrors the indent. |
| Two cells merged across the first row and a wrapped second row | Tab visits each anchor once. After editing the width, links, selection, keyboard navigation and the IME cursor follow the new line boxes. |
| A font supporting kerning and a variable weight axis | Disable kerning on AV, change the weight axis, then restore each value. Check advances before and after a cache hit. Put an icon face before the variable font and compare both atlas quads and large outlines against the variable font alone. |
| A malformed grid or a stylesheet with a URL | Strict import fails without calling an image resolver. A mismatched clipboard payload cannot grant access to an asset. |

### Windows exchange results with Qt Quick 6.12.1

The expanded run uses 100 authored inputs, including the 40 original examples. Each of five checks passed 100 times. They cover strict XRack import, normalized plain text, paired Qt clipboard input, Qt paste of XRack HTML and structural equality after an XRack HTML round trip. The driver supplies one known local pixel for named images. It normalizes table and paragraph separators and nonbreaking spaces for the text comparison.

Attribute checks use the actual Qt document before and after paste. Compare the saved `peer.json`, `comparison.json` and `exchange.json` for the original property arrays, the two paste paths and the emitted HTML. The driver records per-character properties separately from block and grid data. The default `--check` tests the five content checks. Adding `--check-properties` fails if any additional sample or field differs from the documented observations in the corpus.

| Readback property | Matches | Observation |
| --- | ---: | --- |
| Table positions, spans and borders | 22 / 22 | Includes nested tables, shared edges and per-side styles. |
| Table dimensions and cell properties | 20 / 22 | The two Markdown grids have no column width entries. After HTML paste both paths have one automatic width per column. |
| Font family, size, letter and word spacing | 100 / 100 | Relative size keywords are retained when available. |
| Indentation, line height and paragraph margins | 100 / 100 | Includes explicit zero spacing, lists, code and nested quotes. |
| Paragraph alignment, heading and list data | 99 / 100 | XRack retains an explicit right alignment in a Markdown delimiter row. |
| Character marks, color, baseline, case and kerning | 99 / 100 | XRack recognizes the `strike` element. Qt did not apply it on this input. |
| Destinations on linked text | 10 / 11 | A single-quoted URL with an ampersand entity produced a literal entity in Qt. XRack decodes it. |
| Declared image size and vertical alignment | 2 / 3 | XRack exports explicit CSS dimensions as image attributes. Qt did not read the dimensions from the original CSS. |

All ten attribute groups matched on 95 of the 100 inputs. A sample can differ in more than one group. The two automatic-width observations are also present when Qt pastes its own HTML. This comparison excludes arbitrary HTML, font rasterization, screen-reader speech and native clipboard policies.

## Regression tests

```sh
bazel test --config=fast-ui //crates/xrack-runtime:property_test //crates/xrack-layout:layout_test \
  //tests:control_states_test //crates/xrack-platform-winit:async_test \
  //tests:compiler_test //crates/xrack-lsp:xrack_lsp_test //examples/document-editor:editor_test
bazel test --config=fast-ui //tests:gpu_test --test_arg=formatted_ --test_arg=typography_ \
  --test_arg=paragraph_ --test_arg=structured_lists_ --test_arg=inline_image_ --test_arg=rich_table_ --test_arg=opentype_ \
  --test_arg=label_justification --test_arg=clipped_long_styled_text
cargo test --locked -p xrack-painter --lib -- opentype_
```

On Windows the painter tests also use Segoe UI Variable and Segoe MDL2 Assets when present. Other hosts run the platform-independent shaping cache checks.

The [control fixture](../../tests/ui/controls/control_states.xr) tests generated and interpreted execution together. The [GPU cases](../../tests/rendering/gpu/gpu_control_states.rs) compare retained and clean draws, link regions, caret and IME geometry. Native provider checks are in [document input and accessibility](document-input.md). Automated clipboard tests use private data and leave the desktop clipboard alone.

## Boundaries

- CSS uses local element, class, ID and attribute rules with descendant, child and sibling combinators. Selector chains have at most eight terms. Pseudo-classes, external resources, floating frames and paginated printing are outside this editor.
- Each cell owns its own flow of paragraphs and inner tables. Each grid is limited to 64 columns and 4096 slots. Nesting stops at eight grids. A wide image or minimum column width can cause horizontal overflow. The editor has no page layout engine.
- The HTML and Markdown parsers accept a bounded subset. The clipboard reads paired plain text and local formatting. It can decode size-limited PNG data. Arbitrary URLs, file names and unrecognized references never initiate an image load.
- AccessKit exposes text runs, descriptions and row or column indices. Speech, touch handles and IME candidate placement still need real platform, screen reader and keyboard combinations.
