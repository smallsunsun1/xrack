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
| Images | One U+FFFC grapheme refers to an application-owned image and description | Measure the object and test activation inside its link. Copy uses the description or keeps U+FFFC for an unlabelled image. An approved rich copy can also carry PNG data. Select the picture alone, paste, undo and redo. Duplicating the range keeps the image. |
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
  --current-only nested:24 float:32 \
  --frames 48 --warmup 16 --runs 3 --output .tools/rich-frames
```

Choose a fresh output folder each time. A previous executable built with the same frame harness can be supplied with `--before`. Keep the two build directories independent and finish linking each binary before using it. The driver rejects identical binaries, records input and binary SHA-256 values, and checks for a common Direct3D 12 adapter on Windows. The comparison rotates process order across runs. To replay an interrupted round in a fresh folder, set `--first-run` to its zero-based index and `--runs 1`. This preserves the engine order. Keep the entire paired round, including all non-warm-up frames, when evaluating a replay. Each process loads a fresh editor and renders to an 800 × 480 texture. The driver verifies that the first key modified the intended position and checks the restored text after a whole number of 16-key cycles. One cycle inserts eight characters and removes eight. The grid case types inside a cell. The tail case scrolls to the last paragraph and edits there. The nested case edits the first inner grid. Use `--current-only` for workloads that the prior binary cannot read.

The picture sample reuses a known 1 × 1 RGBA pixel at a 24 × 18 display size. The float sample uses the same pixel at 88 × 48 and alternates sides in successive paragraphs. XRack pre-registers its pixels. Qt resolves a data URL with the corresponding PNG. The benchmark counts the image color in each of the four readbacks and fails if an image is missing. The initial load times include different resource lookup paths and cannot measure the relative speed of PNG decoding.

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

The expanded run uses 112 authored inputs, including the 40 original examples. Each of five checks passed 112 times. They cover strict XRack import, normalized plain text, paired Qt clipboard input, Qt paste of XRack HTML and structural equality after an XRack HTML round trip. The driver supplies one known local pixel for named images. It normalizes table and paragraph separators and nonbreaking spaces for the text comparison.

Attribute checks use the actual Qt document before and after paste. Compare the saved `peer.json`, `comparison.json` and `exchange.json` for the original property arrays, the two paste paths and the emitted HTML. The driver records per-character properties separately from block and grid data. The default `--check` tests the five content checks. Adding `--check-properties` fails if any additional sample or field differs from the documented observations in the corpus.

| Readback property | Matches | Observation |
| --- | ---: | --- |
| Table positions, spans and borders | 26 / 26 | Includes nested tables, shared edges and per-side styles. |
| Table dimensions and cell properties | 24 / 26 | The two Markdown grids have no column width entries. After HTML paste both paths have one automatic width per column. |
| Floating frames, nonbreaking blocks and page break hints | 16 / 16 | Frame position and side, nonbreaking lines and page break flags. Qt's self-paste differed on seven inputs. |
| Font family, size, letter and word spacing | 112 / 112 | Relative size keywords are retained when available. |
| Indentation, line height and paragraph margins | 112 / 112 | Includes explicit zero spacing, lists, code and nested quotes. |
| Paragraph alignment, heading and list data | 111 / 112 | XRack retains an explicit right alignment in a Markdown delimiter row. |
| Character marks, color, baseline, case and kerning | 111 / 112 | XRack recognizes the `strike` element. Qt did not apply it on this input. |
| Destinations on linked text | 11 / 12 | A single-quoted URL with an ampersand entity produced a literal entity in Qt. XRack decodes it. |
| Declared image size and vertical alignment | 8 / 9 | XRack exports explicit CSS dimensions as image attributes. Qt did not read the dimensions from the original CSS. |

All eleven attribute groups matched on 107 of the 112 inputs. A sample can differ in more than one group. The two automatic-width observations are also present when Qt pastes its own HTML. This comparison excludes arbitrary HTML, font rasterization, screen-reader speech and native clipboard policies.

## Windows frame results

The 2026-12-30 run compared XRack `93f4914b`, the earlier `a2dfe712` tree and Qt Quick 6.12.1 on the same Windows 11 machine with an i7-14700KF, 32 GiB RAM and an RTX 4080 (driver 580.88). Both XRack binaries used Rust 1.99.1 at optimization level 3, separate build directories and the same frame harness. The old binary omitted the separate exchange test and could not load nested tables or floats. The Qt worker used PySide6 6.12.1 to drive a QML TextEdit with QQuickRenderControl. Python calls are included in Qt times. The 800 × 480 offscreen viewport used Segoe UI at 16 logical pixels.

Each cell gives **median / P95 in milliseconds**. Each of the ten workloads ran six times. Each worker performed 16 warm-up and 48 measured frames for each operation. A separate five-workload stress run used the same frame counts, four process rotations and only the current two engines.

| Workload | Old XRack edit | XRack edit | Qt edit | XRack scroll | Qt scroll | XRack resize | Qt resize |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| English, 128 paragraphs | 8.52 / 9.02 | 0.46 / 1.30 | 0.71 / 1.52 | 0.34 / 0.60 | 0.61 / 1.40 | 0.37 / 0.67 | 3.68 / 4.53 |
| Mixed scripts, 48 paragraphs | 4.53 / 5.49 | 0.59 / 0.86 | 1.62 / 2.62 | 0.48 / 0.76 | 0.20 / 1.25 | 0.50 / 1.30 | 4.64 / 5.83 |
| Mixed scripts, 512 paragraphs | 59.90 / 65.34 | 0.72 / 1.70 | 0.99 / 1.92 | 0.51 / 1.36 | 0.76 / 1.55 | 0.61 / 1.93 | 18.00 / 20.39 |
| Mixed scripts, caret at end, 512 paragraphs | 60.65 / 72.28 | 0.73 / 1.71 | 0.92 / 1.88 | 0.53 / 1.53 | 0.77 / 1.68 | 0.68 / 2.10 | 18.13 / 20.86 |
| Links and font sizes, 512 paragraphs | 50.63 / 51.71 | 0.66 / 1.58 | 0.80 / 1.48 | 0.37 / 0.82 | 0.57 / 1.38 | 0.45 / 0.72 | 14.07 / 14.92 |
| Inline image per paragraph, 256 paragraphs | 25.43 / 26.20 | 0.58 / 0.65 | 11.52 / 12.50 | 0.44 / 0.53 | 0.64 / 0.79 | 0.47 / 0.58 | 24.26 / 25.41 |
| Table, 48 rows | 1.66 / 2.03 | 0.83 / 1.03 | 5.29 / 6.82 | 0.60 / 0.73 | 0.11 / 0.20 | 0.74 / 0.90 | 5.16 / 7.58 |
| Long wrapped paragraphs, 256 paragraphs | 134.69 / 290.72 | 0.66 / 5.16 | 1.56 / 3.25 | 0.47 / 1.08 | 0.45 / 6.39 | 12.43 / 25.63 | 25.24 / 43.57 |
| Nested tables, 24 rows | — | 1.53 / 6.18 | 7.78 / 16.29 | 0.87 / 4.37 | 0.20 / 4.61 | 1.33 / 5.33 | 6.99 / 13.89 |
| Floating pictures, 32 paragraphs | — | 1.20 / 2.24 | 3.04 / 5.37 | 0.80 / 1.83 | 0.25 / 0.45 | 3.83 / 5.25 | 7.86 / 16.99 |

### Larger documents

| Workload | XRack edit | Qt edit | XRack scroll | Qt scroll | XRack resize | Qt resize |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Mixed scripts, caret at end, 2048 paragraphs | 1.14 / 1.53 | 1.09 / 1.44 | 0.53 / 0.65 | 0.68 / 1.69 | 0.87 / 3.56 | 67.01 / 77.32 |
| Links and font sizes, 1536 paragraphs | 1.56 / 1.95 | 1.08 / 1.31 | 0.40 / 0.49 | 0.60 / 1.46 | 0.65 / 0.81 | 40.48 / 43.48 |
| Table, 256 rows | 1.55 / 1.74 | 15.94 / 16.68 | 0.57 / 0.68 | 0.10 / 0.16 | 1.24 / 1.39 | 16.22 / 16.93 |
| Long wrapped paragraphs, 512 paragraphs | 0.65 / 0.76 | 0.86 / 0.97 | 0.39 / 0.49 | 0.16 / 1.78 | 17.78 / 36.05 | 28.00 / 29.51 |
| Floating pictures, 96 paragraphs | 0.64 / 0.74 | 7.12 / 8.71 | 0.42 / 0.58 | 0.40 / 0.53 | 5.42 / 6.00 | 20.52 / 21.53 |

NVIDIA driver utilization was sampled about once a second. The comparison repeated a whole round across engines if a sample reached 50% within its time window plus one second on each side, if fewer than two readings were available or if consecutive readings were three or more seconds apart. The first qualifying round for each workload and rotation was used. Timing values were never a rejection criterion. The main test kept 60 rounds from 61 attempts, with 6% median GPU utilization in the retained windows. The stress test kept 20 of 20 rounds, with 2% median utilization. All 29,952 measured frames from the accepted workers are included. Other activity and power management can still affect individual frames.

The median XRack edit took less than 1 ms in eight of ten workloads. Two of 2,880 XRack edit frames exceeded 16.67 ms, both in nested tables. All 2,880 scroll frames fit that budget. The most expensive edit took 17.95 ms. Continuous resizing exceeded that budget on 70 frames. These figures do not include operating system keyboard delivery, candidate selection or display presentation.

Table scrolling took 0.60 ms in XRack and 0.11 ms in Qt Quick at the median. With 2,048 mixed paragraphs the P95 resize time was 3.56 ms in XRack and 77.32 ms in Qt Quick. With 512 long wrapping paragraphs the corresponding times were 36.05 and 29.51 ms. The median increase in private committed memory from after warm-up to the end of that latter workload was 21.94 MiB in the XRack process and 7.74 MiB in the Qt process. These figures include renderer and driver allocations.

### What the cache reuses

Typing within one paragraph can shift later UTF-8 offsets without changing their glyphs. A weak reference identifies the immediately preceding document. Structural edits, normalization outside the edit and unrelated documents fall back to exact comparisons. Unchanged lines can reuse shaped advances and intrinsic font metrics. Current paragraph gaps, table insets and vertical alignment are still applied to the new positions. The editor defers detailed caret geometry and only visits visible link ranges when preparing a frame. Width probes and bidi ordering share the painter's word shaper. The editor can request horizontal advances without generating positioned ink rectangles. The scalar width cache follows the run cache's size and font invalidation. If advancing glyph offsets exactly match every Unicode scalar boundary, the cached line can omit the individual indices. A ligature, a combining cluster or a different visual ordering retains an explicit mapping. Each unindented paragraph can retain up to eight intervals of viewport widths that made the same wrapping decisions. Equality belongs to the fitting side of a boundary. A cached alternate line can keep its glyph advances and byte offsets without reserving a caret map. An edit that changes the source, style or font context invalidates the corresponding entries.

A floating picture can shorten lines in subsequent paragraphs. Independently cached paragraphs must start and end with no active exclusions. A taller picture, a new placement or a different available width causes reflow. Table cells have separate exclusion ranges. Tests exercise oversize pictures, both physical sides, mixed paragraphs, scrolling an anchor offscreen, clickable links and nested tables.

## Regression tests

```sh
bazel test --config=fast-ui //crates/xrack-runtime:property_test //crates/xrack-layout:layout_test \
  //tests:control_states_test //crates/xrack-platform-winit:async_test \
  //tests:compiler_test //crates/xrack-lsp:xrack_lsp_test //examples/document-editor:editor_test
bazel test --config=fast-ui //tests:gpu_test --test_arg=formatted_ --test_arg=typography_ \
  --test_arg=paragraph_ --test_arg=structured_lists_ --test_arg=inline_image_ --test_arg=floating_images_ --test_arg=rich_table_ --test_arg=opentype_ \
  --test_arg=label_justification --test_arg=clipped_long_styled_text
bazel test --config=fast-ui //crates/xrack-painter:painter_test
```

On Windows the painter tests also use Segoe UI Variable and Segoe MDL2 Assets when present. Other hosts run the platform-independent shaping cache checks.

The [control fixture](../../tests/ui/controls/control_states.xr) tests generated and interpreted execution together. The [GPU cases](../../tests/rendering/gpu/gpu_control_states.rs) compare retained and clean draws, link regions, caret and IME geometry. Native provider checks are in [document input and accessibility](document-input.md). Automated clipboard tests use private data and leave the desktop clipboard alone.

## Boundaries

- CSS uses local element, class, ID and attribute rules with descendant, child and sibling combinators. Selector chains have at most eight terms. Pictures and tables can float to either side. Each table begins below earlier floats in that text frame. The viewport has no page boundaries. Page break metadata survives export.
- Pseudo-classes, automatic external resource loads, CSS background pictures and paginated printing are outside this editor. A separate Qt Quick 6.12.1 D3D12 test on this host counted 5,400 target-color pixels for a 90 × 60 image, but none for a paragraph, table cell or body background using the same PNG. Both local files and data URLs were tried. This observation is specific to that rendering path.
- Each cell owns its own flow of paragraphs and inner tables. Each grid is limited to 64 columns and 4096 slots. Nesting stops at eight grids. A wide image or minimum column width can cause horizontal overflow. The editor has no page layout engine.
- The HTML and Markdown parsers accept a bounded subset. The clipboard reads paired plain text and local formatting. It can decode size-limited PNG data. Arbitrary URLs, file names and unrecognized references never initiate an image load.
- AccessKit exposes text runs, descriptions and row or column indices. Speech, touch handles and IME candidate placement still need real platform, screen reader and keyboard combinations.
