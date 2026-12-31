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
  --frames 48 --warmup 16 --runs 6 --output .tools/rich-frames
python benchmarks/ui/rich_edit_compare.py \
  --xrack bazel-bin/benchmarks/ui_text_benchmark \
  --cases mixed_tail:2048 styled:1536 grid:256 wrap:512 float:96 \
  --frames 48 --warmup 16 --runs 4 --output .tools/rich-large
```

The `mixed_tail` scenario scrolls to the bottom and inserts text just after the `Log ` prefix in the last paragraph. Ordinary mixed text uses the first paragraph. Table scenarios edit the first cell. To run the separate comparison under background load, use all 15 cases in one call, omit `--before`, and run four rotations. Log whole-device GPU utilization independently during each batch. The Python controller samples CPU and available memory.

Choose a fresh output folder each time. A previous executable built with the same frame harness can be supplied with `--before`. Keep the two build directories independent and finish linking each binary before using it. The driver rejects identical binaries, records input and binary SHA-256 values, and checks for a common Direct3D 12 adapter on Windows. The comparison rotates process order across runs. To replay an interrupted round in a fresh folder, set `--first-run` to its zero-based index and `--runs 1`. This preserves the engine order. Keep the entire paired round, including all non-warm-up frames, when evaluating a replay. Each process loads a fresh editor and renders to an 800 × 480 texture. The driver records machine-wide CPU utilization and available RAM in `host.csv` alongside the per-process memory observations. The sampler runs in the controller process. The driver verifies that the first key modified the intended position and checks the restored text after a whole number of 16-key cycles. One cycle inserts eight characters and removes eight. The grid case types inside a cell. The tail case scrolls to the last paragraph and edits there. The nested case edits the first inner grid. Use `--current-only` for workloads that the prior binary cannot read.

The picture sample reuses a known 1 × 1 RGBA pixel at a 24 × 18 display size. The float sample uses the same pixel at 88 × 48 and alternates sides in successive paragraphs. XRack pre-registers its pixels. Qt resolves a data URL with the corresponding PNG. The benchmark counts the image color in each of the four readbacks and fails if an image is missing. The initial load times include different resource lookup paths and cannot measure the relative speed of PNG decoding.

The timer starts at the editor operation and ends after the GPU fence. Screenshots come from the timed texture outside the interval. The measured costs include the engine's own text layout, drawing, command submission and GPU wait. Phase boundaries differ between engines. Compare wall time and inspect phase breakdowns within each engine. OS event delivery, IME latency, presentation and monitor refresh are outside the measurement. The Qt worker uses Python to invoke QML and the scene graph. Private process memory includes driver and host allocations. Compare changes from the primed editor. Font fallback, line heights and the number of visible rows can differ.

### Automated performance checks

Use two captures on the same host, with the same driver, font configuration and workload order. Use a fresh output directory for each. This example uses psutil and only the XRack worker. Add PySide6 for image checks or a Qt comparison. Keep the baseline and its manifest together.

```sh
bazel test //benchmarks:rich_edit_guard_test
for build in reference candidate; do
  python benchmarks/ui/rich_edit_compare.py --xrack ".tools/$build/ui_text_benchmark" \
    --xrack-only --gpu-passes --runs 3 --frames 48 --warmup 16 \
    --cases mixed_tail:2048 styled:1536 grid:256 wrap:512 --output ".tools/$build/profile" || exit 1
done
python benchmarks/ui/rich_edit_guard.py .tools/candidate/profile/samples.json \
  --baseline .tools/reference/profile/samples.json --require-gpu --frame-budget-ms 16.67 \
  --report .tools/comparison.json
```

On a shared workstation, interleave the reference and candidate with `--before`. Both executables must have the instrumented harness. Use a multiple of the worker count for balanced rotations. A paired run checks the same thresholds on both workers in the same capture. Compare the submission and wait breakdown with the pass timestamps when a wall-time regression appears.

```sh
python benchmarks/ui/rich_edit_compare.py --xrack .tools/candidate/ui_text_benchmark \
  --before .tools/reference/ui_text_benchmark --xrack-only --gpu-passes --compare-ink \
  --cases mixed_tail:2048 styled:1536 grid:256 wrap:512 --runs 9 --output .tools/paired
python benchmarks/ui/rich_edit_guard.py .tools/paired/samples.json --paired \
  --require-gpu --frame-budget-ms 16.67 --report .tools/paired-comparison.json
```

Run a second comparison without `--gpu-passes` and `--require-gpu` for ordinary wall time. Query collection adds work. The [guard](../../benchmarks/ui/rich_edit_guard.py) can also validate a single capture without `--baseline`. It checks the recorded plan against the actual sample order, frame serials, operation counts, warm-up, input hashes, initial layout, adapter and process counters. Keep at least three rotations for a decision. A failed check returns 1 for a regression or 2 for an incomplete or mismatched capture. A report path must be new.

- Wall time ends at the fence. Host time sums the change, scene preparation and submission wall times. CPU consumption uses the process user and system clocks between checkpoints, amortized over all operations including warm-up. It includes readback, formatting the result and barrier work. Timer granularity can make one phase noisy.
- The GPU columns come from completed UI render pass timestamps matched by frame serial. Busy time sums the passes. Span includes gaps. Fence waits remain separate. Unsupported devices have no GPU metrics. `--require-gpu` rejects them. In a supported capture all frames need a timestamp.
- Memory reports the largest of five process samples and growth above the primed editor. Windows uses private bytes where available, other systems can use RSS. Short-lived allocations between samples can escape this check.
- For frame times, compute median and P95 within a rotation after warm-up, then take the median of each statistic across rotations. Keep single-load CPU readings for investigation. The optional `--frame-budget-ms` check takes the median of the slowest measured frame per rotation for each of edit, scroll and resize. This catches repeated stalls even when only one frame in 48 exceeds budget. It works without a baseline. The default relative gate fails increases exceeding both 20% and the absolute tolerance of 0.15 ms, 0.5 ms of process CPU or 8 MiB. Tune with `--percent`, `--floor-ms`, `--cpu-ms` and `--floor-mib` after repeated runs on the target host.
- To isolate scroll replay, add `--compare-ink` to both runs. The second worker uses the same executable with replay disabled. The driver compares all four final textures byte for byte and records the number of captured and replayed rows plus retained bytes. Use the GPU tests below for frame-by-frame pixel checks at different scales.

To reproduce the native editor's allocation policy, run the following checks. They compare two workers from one executable. XRack requests the performance hint in the ordinary worker and the compact hint in the second worker. Both must confirm the requested mode, render identical textures and report the same geometry. The guard checks CPU, GPU, private memory and repeated frame stalls.

```sh
python benchmarks/ui/rich_edit_compare.py --xrack .tools/current/ui_text_benchmark \
  --xrack-only --compare-memory --gpu-passes --cases mixed_tail:2048 styled:1536 grid:256 wrap:512 \
  --runs 8 --output .tools/allocation
python benchmarks/ui/rich_edit_guard.py .tools/allocation/samples.json --compact \
  --require-gpu --frame-budget-ms 16.67 --report .tools/allocation-guard.json
```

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

### Windows and Linux exchange results with Qt Quick 6.12.1

The same corpus ran on Windows 11 and Ubuntu 24.04 in WSL. Both used Qt's private offscreen clipboard. After decoding JSON the peer observations, XRack conversions and field-by-field comparison records matched across systems. The native Draft application also reopened a multilingual file with two named targets, two links, a table and two placements of one image after the source image was removed. For that fixture, a save, an HTML export and reimport, and a Markdown export and reimport produced identical version 6 document bytes on both systems.

The 158 authored inputs include 121 HTML and 37 Markdown examples. All seven content checks passed on each input. They cover strict import, normalized text, the Qt clipboard pair, Qt paste of XRack HTML, structural equality through both XRack export formats and normalized text after the full Qt → XRack → Qt clipboard path. The driver supplies one known local pixel for approved image references. Text comparisons normalize paragraph, line and table separators and nonbreaking spaces.

The table compares Qt's source document with what Qt reads from XRack's HTML. The `--check-properties` option checks the exact paths and values of the observations recorded in `qt_changes`. A new difference in the same field fails too. The saved `peer.json`, `comparison.json` and `exchange.json` include the per-character and structural observations, both paste paths and emitted markup.

| Readback property | Matches | Observation |
| --- | ---: | --- |
| Table positions, spans and borders | 29 / 29 | Includes inner tables, shared edges and per-side styles. |
| Table dimensions and cell properties | 26 / 29 | Three Markdown grids gain automatic widths on both HTML paste paths. |
| Floating frames, nonbreaking blocks and page break hints | 19 / 19 | Includes side, position and page break flags. |
| Family, size, letter and word spacing | 158 / 158 | Includes explicit monospace inside Qt clipboard preformatted blocks. |
| Indentation, line height and paragraph margins | 158 / 158 | Includes explicit zero spacing, lists, code and nested quotes. |
| Paragraph alignment, heading and list data | 157 / 158 | XRack retains the right alignment requested by a Markdown delimiter row. |
| Character marks, color, baseline, case and kerning | 154 / 158 | Differences involve `strike`, a bold escaped entity and the weight or link color of two picture placeholders. |
| Link destinations | 20 / 22 | Qt keeps an ampersand entity in a single-quoted URL. Its Markdown reader omits a link on an image. |
| Named targets | 1 / 1 | A target following a paragraph separator keeps its offset. |
| Declared image size and vertical alignment | 19 / 20 | XRack emits explicit CSS dimensions as HTML attributes. Qt ignored the source CSS dimensions. |

All twelve groups matched on 149 inputs. A sample can differ in multiple groups. The reverse test separately pastes Qt's clipboard into XRack, re-exports it and reads it in Qt. All properties matched the original Qt document in 138 inputs. The remaining field values also occurred when Qt pasted its own clipboard directly. The guard rejects a field outside both observations. A clipboard can lose information before XRack sees it. For example, Qt's own paste changed margins on 83 inputs. These measurements cover the fixed corpus, with no claim about arbitrary HTML, rasterization or native clipboard policies.

## Windows frame results

The December 30–31, 2026 run (UTC+8) compared XRack `b3192863`, the earlier `a2dfe712` tree and Qt Quick 6.12.1 on the same Windows 11 machine with an i7-14700KF, 32 GiB RAM and an RTX 4080 (driver 580.88). Both XRack binaries used Rust 1.99.1 at optimization level 3, separate build directories and the same frame harness. The old binary omitted the separate exchange test and could not load nested tables or floats. The Qt worker used PySide6 6.12.1 to drive a QML TextEdit with QQuickRenderControl. Python calls are included in Qt times. The 800 × 480 offscreen viewport used Segoe UI at 16 logical pixels.

Each cell gives **median / P95 in milliseconds**. Each of the ten workloads ran six times. Each worker performed 16 warm-up and 48 measured frames for input, scrolling and resizing, plus one document load. A separate five-workload stress run used the same frame counts, four process rotations and only the current two engines.

| Workload | Old XRack edit | XRack edit | Qt edit | XRack scroll | Qt scroll | XRack resize | Qt resize |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| English, 128 paragraphs | 8.83 / 14.95 | 0.47 / 0.72 | 0.75 / 1.72 | 0.37 / 0.64 | 0.62 / 1.75 | 0.39 / 0.63 | 3.87 / 6.59 |
| Mixed scripts, 48 paragraphs | 4.75 / 8.47 | 0.62 / 0.99 | 1.63 / 2.15 | 0.51 / 0.90 | 0.20 / 0.47 | 0.54 / 0.98 | 4.60 / 10.21 |
| Mixed scripts, 512 paragraphs | 60.57 / 70.96 | 0.72 / 0.88 | 1.04 / 1.90 | 0.50 / 0.73 | 0.76 / 1.58 | 0.59 / 3.44 | 18.07 / 24.66 |
| Mixed scripts, caret in the last paragraph, 512 paragraphs | 61.04 / 70.19 | 0.72 / 1.01 | 0.89 / 1.32 | 0.51 / 0.82 | 0.60 / 0.90 | 0.60 / 1.24 | 17.84 / 19.40 |
| Links and font sizes, 512 paragraphs | 51.35 / 56.43 | 0.73 / 1.41 | 0.81 / 1.40 | 0.42 / 0.76 | 0.57 / 1.56 | 0.49 / 0.86 | 14.50 / 25.60 |
| Inline image per paragraph, 256 paragraphs | 25.98 / 43.95 | 0.59 / 0.73 | 12.44 / 13.53 | 0.47 / 0.66 | 0.73 / 1.13 | 0.51 / 0.64 | 25.30 / 27.30 |
| Table, 48 rows | 1.59 / 1.83 | 0.77 / 1.26 | 4.93 / 5.35 | 0.56 / 0.66 | 0.09 / 0.16 | 0.67 / 0.80 | 4.91 / 5.44 |
| Long wrapped paragraphs, 256 paragraphs | 115.04 / 160.77 | 0.56 / 0.69 | 0.80 / 1.15 | 0.37 / 0.51 | 0.17 / 1.76 | 1.41 / 4.15 | 14.67 / 17.35 |
| Nested tables, 24 rows | — | 0.76 / 1.36 | 4.14 / 8.09 | 0.52 / 0.96 | 0.12 / 0.32 | 0.67 / 1.18 | 4.06 / 7.30 |
| Floating pictures, 32 paragraphs | — | 0.59 / 0.99 | 2.40 / 3.35 | 0.45 / 0.80 | 0.18 / 0.45 | 1.95 / 2.49 | 6.70 / 7.44 |

### Larger documents

| Workload | XRack edit | Qt edit | XRack scroll | Qt scroll | XRack resize | Qt resize |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Mixed scripts, caret in the last paragraph, 2048 paragraphs | 1.49 / 1.97 | 1.08 / 1.60 | 0.55 / 0.88 | 0.67 / 1.52 | 0.85 / 1.85 | 69.47 / 89.16 |
| Links and font sizes, 1536 paragraphs | 1.73 / 2.29 | 1.13 / 1.78 | 0.42 / 0.74 | 0.63 / 1.91 | 0.71 / 1.31 | 42.29 / 49.09 |
| Table, 256 rows | 1.44 / 1.97 | 16.07 / 20.55 | 0.59 / 1.06 | 0.10 / 0.20 | 1.10 / 1.37 | 16.61 / 28.86 |
| Long wrapped paragraphs, 512 paragraphs | 0.67 / 0.91 | 0.86 / 1.50 | 0.40 / 0.71 | 0.19 / 2.14 | 2.00 / 9.52 | 30.28 / 45.66 |
| Floating pictures, 96 paragraphs | 0.63 / 0.75 | 6.79 / 7.25 | 0.43 / 0.60 | 0.37 / 0.54 | 4.69 / 5.75 | 20.10 / 21.36 |

NVIDIA driver utilization was sampled about once a second. Host CPU and available physical memory were sampled every half second. A trial includes all engines in one rotation. The comparison repeated a trial if GPU utilization reached 50%, CPU utilization reached 80%, or free memory fell below 1 GiB within its window plus one second on either side. Fewer than two readings from either monitor or a gap of three or more seconds also triggered a repeat. The first qualifying round for each workload and rotation was used. Timing values were never a rejection criterion. The main test kept 60 rounds from 133 attempts, with 7% median GPU utilization in the retained windows. The stress test kept 20 of 29 rounds, with 4% median utilization. Median CPU utilization was 19.9% and 23.6% in the two sets. All 29,952 measured frames from the accepted workers are included. Other activity and power management can still affect individual frames.

Across the ten common workloads, the median XRack edit took less than 1 ms in every case. All 8,640 XRack input, scroll and resize frames in these groups finished within 16.67 ms. The slowest edit took 9.62 ms and the slowest resize took 16.58 ms. Timing excludes operating system keyboard delivery, input method candidate selection and display presentation.

The five larger workloads had eight XRack resize frames over 16.67 ms out of 960. Four occurred with 2,048 mixed paragraphs and four with 512 long wrapping paragraphs. The longest took 46.41 ms. Input and scrolling stayed within this frame budget. XRack had lower median input latency in 13 of the 15 workloads and lower median resize time in all 15. Qt Quick had lower median scroll time in eight.

The load check describes only the selected groups. On one attempt with 128 English paragraphs, a scroll frame took 106.53 ms including 105.95 ms waiting for GPU completion. The whole-machine GPU reading reached 100% during that group, so the entire rotation was repeated. Keeping the raw measurements makes these stalls visible.

Table scrolling took 0.56 ms in XRack and 0.09 ms in Qt Quick at the median. With 2,048 mixed paragraphs the P95 resize time was 1.85 ms in XRack and 89.16 ms in Qt Quick. With 512 long wrapping paragraphs the corresponding times were 9.52 and 45.66 ms. The median increase in private committed memory from after warm-up to the end of that latter workload was 10.20 MiB in the XRack process and 7.46 MiB in the Qt process. These figures include renderer and driver allocations.

### What the cache reuses

Typing within one paragraph can shift later UTF-8 offsets without changing their glyphs. A weak reference identifies the immediately preceding document. Structural edits, normalization outside the edit and unrelated documents fall back to exact comparisons. Unchanged lines can reuse shaped advances and intrinsic font metrics. Current paragraph gaps, table insets and vertical alignment are still applied to the new positions. The editor defers detailed caret geometry and only visits visible link ranges when preparing a frame.

Inside an unformatted gap, both new joins must be proven grapheme boundaries. Ordinary edits can share the same immutable style runs through successive keystrokes, including Chinese, Arabic and emoji input. One index and one signed byte offset identify the shifted suffix. Editing a different gap or asking for the complete contiguous run array may materialize the offsets. The editor never has to walk a chain of prior versions. Links and paragraph offsets are updated separately. A cluster spanning either join, an ambiguous Unicode boundary, styled boundary, image, named target or table can require the full builder.

Grouped undo can reuse the style shift only when it also holds against the **start** of the group. History accounts for changed target names as well as styles, links and inline images. Replacing one target with another is undoable even if the visible text is identical. Layout can patch a single paragraph when the new lines have the same count and intrinsic metrics. Previously presented geometry stays valid for hit testing and input events.

When the document and shaping context stay the same, intrinsic column sizing can reuse the exact unwrapped width of each complete cell line. The lookup checks the byte range and marker gutter against the editor's bounded measurement cache. The current viewport still determines column constraints, padding, wrapping, spans and table placement. A changed font context, an edited document or a missing measurement uses the painter again. The 96-row test checks that widening can reuse all 384 measurements, then compares the results with a new layout after editing, resizing and eviction.

During scrolling the renderer keeps eligible glyph quads, fills and table strokes for the viewport and nearby rows. This per-text-system cache holds at most 384 rows and 2 MiB of recorded geometry. It rejects a different atlas, an expired texture, incompatible transforms or a move across the original clip edge. A fractional device-pixel move, a selection or active preedit uses regular painting. Ordinary axis-aligned rectangular borders with disjoint edges can use a single stroke pass.

Width probes and bidi ordering share the painter's word shaper. The editor can request horizontal advances without generating positioned ink rectangles. The scalar width cache follows the run cache's size and font invalidation. If advancing glyph offsets exactly match every Unicode scalar boundary, the cached line can omit the individual indices. Ligatures, combined glyphs and reordered text keep their explicit offsets whenever the one-to-one mapping fails.

Each unindented paragraph can retain up to eight intervals of viewport widths that made the same wrapping decisions. Equality belongs to the fitting side of a boundary. A cached alternate line can keep its glyph advances and byte offsets without reserving a caret map. An edit that changes the source, style or font context invalidates the corresponding entries.

For word wrapping, the painter can also retain glyph advances across widths even when a paragraph has never had that set of breaks. It shapes the paragraph once and sums the advances per Unicode word and per style span in the original floating-point order. Eligible breaks include span edges, word boundaries next to a space and a Unicode word boundary before a standalone ASCII punctuation mark followed by a space or the end of the span. A break inside a word still requires a separate measurement.

This optimization applies to a single left-to-right line of source text with 128 to 4,096 UTF-8 bytes and one glyph per scalar. Explicit right-to-left text, controls, images, case transforms and nonsequential glyph clusters use the regular path. Cached words share a 6 MiB budget with saved alternate lines and break intervals. The editor and graphics driver have other allocations in addition to this budget.

During one resize, a repeated row can also share a newly discovered break interval. At most 64 candidate rows are indexed. The editor compares the measured advances, run boundaries, styles and text. Substitutions must be complete space-delimited ASCII words with matching letter and digit classes inside the proven range. For a wrapped paragraph, the changed words must fit in both measured first lines or the full word maps and the new cut points must match. Even when the retained interval budget is exhausted, the current pass can reuse exact rows at the same width. Other rows reflow independently. The interval cache carries no reference to a previous document.

A floating picture can shorten lines in subsequent paragraphs. Independently cached paragraphs must start and end with no active exclusions. A taller picture, a new placement or a different available width causes reflow. Table cells have separate exclusion ranges. Tests exercise oversize pictures, both physical sides, mixed paragraphs, scrolling an anchor offscreen, clickable links and nested tables.

### Render and input checks

The Windows readback check compared `93f4914b` with `b3192863`. Each of the 112 exchange samples was rendered with the same short editable prefix. All 448 pairs of readbacks matched byte for byte across load, edit, scroll and resize. Both versions also returned identical text before and after the first input. A separate comparison with `31abdee6` covered all 15 workloads twice, including the long wrapping paragraphs. It matched 120 pairs of images and 60 pairs of text files. These comparisons check for regressions between XRack builds. The Qt comparison uses each engine's font metrics.

A CPU comparison used Segoe UI regular, bold and italic with fractional metrics. The word cache and a fresh layout produced the same geometry for 2,814 layouts across 21 document versions, including edits inside a paragraph and changes to earlier offsets. Automated tests also check positions one representable width above and below a line break.

The Windows renderer keeps a wgpu device handle alive until the native DX12 compute queue, command lists and fences have been released. A teardown test deliberately drops the public render device before its independent compute lane. Retaining a separate instance would mask this failure. The lifetime and nested-layer checks passed on DX12 and Vulkan.

Windows UI Automation and Linux AT-SPI checks passed in English and Simplified Chinese. The Windows input test used two hidden windows and supplied 27 marked-text positions to the native IME. The test read the composition and candidate forms back at 100% display scale. The Linux check used Fcitx5 Pinyin on an isolated X11 display in Ubuntu under WSL. It exercised composition while changing focus, windows and table rows. See [the input test instructions](document-input.md) for the platform-specific checks that remain manual.

### Under sustained GPU load

On December 31, 2026 (UTC+8), another application was using the RTX 4080. A separate run compared XRack `b3192863` with Qt Quick 6.12.1 under that load. The GPU utilization median was 98% across 219 readings. Of those, 208 were at least 90%. CPU utilization had a median of 18% and a peak of 54%. These are whole-machine readings and include the benchmark itself.

All 15 workloads ran four times in alternating engine order. Each operation used 16 warm-up and 48 measured frames. All 17,280 measured frames were retained. Each cell shows median / P95 wall time in milliseconds. The engines ran in different time windows, so differences between sessions also reflect changes in background activity.

| Document | Operation | XRack | Qt Quick |
| --- | --- | ---: | ---: |
| Mixed scripts, 512 paragraphs | Input | 1.35 / 1.85 | 1.67 / 2.13 |
| Mixed scripts, caret near the end of 2,048 paragraphs | Input | 1.98 / 2.64 | 1.73 / 2.42 |
| Styled text, 1,536 paragraphs | Input | 2.23 / 2.87 | 1.76 / 2.43 |
| Table with 48 rows | Scroll | 1.26 / 1.56 | 1.16 / 1.42 |
| 512 long wrapping paragraphs | Resize | 2.51 / 9.24 | 28.58 / 29.42 |

XRack had the lower median input time for 13 of the 15 workloads. The table includes both cases where Qt Quick had lower input latency. For scrolling, the largest median disadvantage for XRack was 0.10 ms. All 2,880 XRack input frames and all 2,880 scroll frames finished within 16.67 ms. Eight XRack resize frames exceeded that budget.

## Regression tests

```sh
bazel test --config=fast-ui //crates/xrack-runtime:property_test //crates/xrack-layout:layout_test \
  //tests:control_states_test //crates/xrack-platform-winit:async_test \
  //tests:compiler_test //crates/xrack-lsp:xrack_lsp_test //examples/document-editor:editor_test
bazel test --config=fast-ui //tests:gpu_test --test_arg=formatted_ --test_arg=typography_ \
  --test_arg=paragraph_ --test_arg=structured_lists_ --test_arg=inline_image_ --test_arg=floating_images_ --test_arg=rich_table_ --test_arg=opentype_ \
  --test_arg=label_justification --test_arg=clipped_long_styled_text
bazel test --config=fast-ui //crates/xrack-painter:painter_test
bazel test --config=fast-ui //crates/xrack-renderer-wgpu:texture_budget_test --test_arg=word_cache_matches_editor_shaping_with_real_fonts
bazel test --config=fast-ui //tests:gpu_test --test_arg=compute_lane_outlives --test_arg=cached_layers_flatten
```

On Windows the painter tests also use Segoe UI Variable and Segoe MDL2 Assets when present. Other hosts run the platform-independent shaping cache checks.

The [control fixture](../../tests/ui/controls/control_states.xr) tests generated and interpreted execution together. The [GPU cases](../../tests/rendering/gpu/gpu_control_states.rs) compare retained and clean draws, link regions, caret and IME geometry. Native provider checks are in [document input and accessibility](document-input.md). Automated clipboard tests use private data and leave the desktop clipboard alone.

## Boundaries

- CSS uses local element, class, ID and attribute rules with descendant, child and sibling combinators. Selector chains have at most eight terms. Pictures and tables can float to either side. Each table begins below earlier floats in that text frame. The viewport has no page boundaries. Page break metadata survives export.
- Pseudo-classes, automatic external resource loads, CSS background pictures and paginated printing are outside this editor. A separate Qt Quick 6.12.1 D3D12 test on this host counted 5,400 target-color pixels for a 90 × 60 image, but none for a paragraph, table cell or body background using the same PNG. Both local files and data URLs were tried. This observation is specific to that rendering path.
- Each cell owns its own flow of paragraphs and inner tables. Each grid is limited to 64 columns and 4096 slots. Nesting stops at eight grids. A wide image or minimum column width can cause horizontal overflow. The editor has no page layout engine.
- The HTML and Markdown parsers accept a bounded subset. The clipboard reads paired plain text and local formatting. It can decode size-limited PNG data. Arbitrary URLs, file names and unrecognized references never initiate an image load.
- AccessKit exposes text runs, descriptions and row or column indices. [Screen reader and input checks](document-input.md) cover Orca, NVDA and X11 Pinyin. Complete the interactive matrix for each target keyboard, operating system, speech engine and display scale.
