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

The December 31, 2026 comparison used XRack `059905c6`, the main branch at `1ef25750` and Qt Quick 6.12.1 on Windows 11, a Core i7-14700KF and an RTX 4080. Both XRack builds used the same optimized Bazel configuration. All workers used Direct3D 12. Each rotation ran the old and new engines with default allocation hints, the new engine with Draft's compact allocation hint, and Qt Quick. The Qt worker uses PySide6, a rich `TextEdit` inside a clipped `Flickable` and `QQuickRenderControl`. The offscreen target is 800 × 480 pixels with Segoe UI at 16 logical pixels. The measurement includes Python call overhead for Qt. All workers checked the adapter, normalized content, first keystroke and final text. Each engine uses its own text metrics, line breaks and rendering pipeline. Changing width on every frame stresses full reflow. These numbers do not predict an idle document or a different Qt view.

The table uses the current engine's default hint. The first 16 frames of each operation warmed the worker and the next 48 were measured. Each statistic pools measured frames from 8 rotations per ordinary case and 4 per larger case. Values show **median / P95 in milliseconds** through GPU completion. OS event delivery, prediction, presentation and monitor refresh are outside the timer.

| Workload | XRack input | Qt input | XRack scroll | Qt scroll | XRack resize | Qt resize |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| English, 128 | 0.43 / 0.51 | 0.73 / 1.48 | 0.23 / 0.31 | 0.62 / 0.82 | 0.37 / 0.44 | 3.81 / 4.00 |
| Mixed scripts, 48 | 0.62 / 0.71 | 1.78 / 2.01 | 0.29 / 0.36 | 0.21 / 0.26 | 0.53 / 0.69 | 4.79 / 5.53 |
| Mixed scripts, 512 | 0.67 / 0.77 | 1.12 / 1.29 | 0.32 / 0.39 | 0.61 / 1.69 | 0.59 / 0.87 | 17.98 / 20.95 |
| Mixed scripts at end, 512 | 0.68 / 0.78 | 0.97 / 1.15 | 0.31 / 0.39 | 0.55 / 1.00 | 0.57 / 0.84 | 17.85 / 19.32 |
| Styled runs and links, 512 | 0.52 / 0.61 | 0.83 / 1.46 | 0.39 / 0.54 | 0.58 / 1.58 | 0.45 / 0.55 | 14.71 / 16.10 |
| Inline pictures, 256 | 0.60 / 0.70 | 13.08 / 13.68 | 0.49 / 0.61 | 0.98 / 1.39 | 0.49 / 0.59 | 25.69 / 27.39 |
| Table rows, 48 | 0.65 / 0.74 | 5.13 / 5.42 | 0.30 / 0.36 | 0.11 / 0.16 | 0.48 / 0.55 | 5.12 / 5.43 |
| Wrapped paragraphs, 256 | 0.53 / 1.01 | 0.83 / 3.82 | 0.27 / 0.45 | 0.18 / 1.99 | 0.83 / 1.59 | 14.57 / 17.39 |
| Nested table rows, 24 | 0.58 / 0.64 | 3.83 / 4.08 | 0.30 / 0.40 | 0.12 / 0.17 | 0.43 / 0.49 | 3.82 / 4.19 |
| Floated pictures, 32 | 0.61 / 0.86 | 2.49 / 3.27 | 0.37 / 0.76 | 0.20 / 0.29 | 1.89 / 2.33 | 6.63 / 7.78 |
| Mixed scripts at end, 2,048 | 0.76 / 0.91 | 1.11 / 1.34 | 0.32 / 0.38 | 0.61 / 1.76 | 0.72 / 1.37 | 66.84 / 72.39 |
| Styled runs and links, 1,536 | 0.62 / 0.76 | 1.23 / 1.57 | 0.42 / 0.51 | 0.61 / 1.67 | 0.60 / 0.72 | 92.03 / 99.89 |
| Table rows, 256 | 1.37 / 1.62 | 16.08 / 16.86 | 0.30 / 0.42 | 0.11 / 0.16 | 0.74 / 0.84 | 16.43 / 18.39 |
| Wrapped paragraphs, 512 | 0.54 / 0.66 | 0.87 / 1.05 | 0.24 / 0.33 | 0.17 / 1.93 | 1.04 / 1.38 | 27.93 / 28.48 |
| Floated pictures, 96 | 0.64 / 0.82 | 6.90 / 7.37 | 0.33 / 0.43 | 0.37 / 0.43 | 4.68 / 5.64 | 20.28 / 21.53 |

### Additional load

| Workload | XRack input | Qt input | XRack scroll | Qt scroll | XRack resize | Qt resize |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Mixed scripts at end, 10,000 | 1.81 / 2.32 | 1.91 / 2.45 | 0.35 / 0.44 | 0.70 / 1.30 | 1.77 / 6.48 | 721.71 / 811.51 |
| Styled runs and links, 4,096 | 1.17 / 1.52 | 1.88 / 2.12 | 0.42 / 0.51 | 0.66 / 1.55 | 0.94 / 1.18 | 107.94 / 136.26 |
| Table rows, 1,024 | 8.14 / 8.50 | 65.44 / 75.08 | 0.30 / 0.38 | 0.48 / 0.88 | 1.90 / 2.26 | 68.73 / 152.91 |
| Wrapped paragraphs, 1,024 | 0.58 / 0.71 | 1.02 / 1.26 | 0.26 / 0.36 | 0.17 / 2.05 | 1.68 / 2.25 | 55.14 / 57.78 |

Across 15 ordinary cases XRack had lower medians than Qt Quick in all 15 input and resize cases and in 8 of the scroll cases. The compact configuration gave the same counts. In the seven remaining ordinary cases the largest median scroll disadvantage was 0.190 ms for the default and 0.198 ms for the compact hint. The four larger documents are separate. Repeated log rows provide more opportunities for reuse than unrelated paragraphs. The editor still copies text buffers and may have to move link and paragraph positions.

| XRack configuration | Ordinary frames above 16.67 ms | Largest ordinary frame | Larger cases above 16.67 ms | Largest frame in larger cases |
| --- | ---: | ---: | ---: | ---: |
| Previous default | 17 / 17,280 | 59.90 ms (mixed_tail:2048, width) | 68 / 2,304 | 308.06 ms (mixed_tail:10000, width) |
| Default | 0 / 17,280 | 14.05 ms (wrap:512, edit) | 0 / 2,304 | 8.77 ms (grid:1024, edit) |
| Compact | 0 / 17,280 | 6.47 ms (float:96, width) | 0 / 2,304 | 15.13 ms (mixed_tail:10000, width) |

The ordinary run kept 120 of 138 complete rotations and the larger run kept 16 of 25. The filter evaluated the entire rotation plus one second on each side. It rejected whole-device GPU use of at least 50%, host CPU use of at least 80%, available memory below 1 GiB or fewer than two readings per source. A gap of three seconds or more also triggered a repeat. The first qualifying rotation was kept regardless of timing. These runs include 69,600 and 9,280 non-warm-up frames across four workers including initial loads. The harness compared 1,088 XRack texture pairs across versions or allocation hints after load, editing, scrolling and resizing. All matched, including geometry. These are XRack regression checks. The comparison with Qt allows each engine to draw its own glyphs.

Build the two binaries in separate worktrees and keep the output folders separate for each run. The following commands reproduce the workload mix. Record device utilization separately when screening host load.

```sh
for set in regular large; do
  if [ "$set" = regular ]; then
    runs=8
    cases="latin:128 mixed:48 mixed:512 mixed_tail:512 styled:512 picture:256 grid:48 wrap:256 nested:24 float:32 mixed_tail:2048 styled:1536 grid:256 wrap:512 float:96"
  else
    runs=4
    cases="mixed_tail:10000 styled:4096 grid:1024 wrap:1024"
  fi
  python benchmarks/ui/rich_edit_compare.py --xrack .tools/current/ui_text_benchmark \
    --before .tools/original/ui_text_benchmark --compare-memory --runs "$runs" --frames 48 --warmup 16 \
    --cases $cases --output ".tools/rich-$set"
done
```

### CPU and memory

For each worker, sample private committed memory at five barriers. Record the largest reading and its increase over the primed worker. Driver allocations, fonts and platform differences affect these measurements. Short-lived peaks between samples can be missed. Process CPU includes warm-up, readback and synchronization and is divided by the total operation count. The table takes the median within each case and then the median across the 15 ordinary cases.

| Worker | Private bytes (MiB) | Increase (MiB) | Process CPU per operation (ms) |
| --- | ---: | ---: | ---: |
| Previous default | 472.5 | 4.1 | 1.214 |
| Default | 472.6 | 4.3 | 0.850 |
| Compact | 233.5 | 4.5 | 0.810 |
| Qt Quick | 170.8 | 10.6 | 7.124 |

The desktop check also launched the two versions of Draft 6 times each, alternating order on a private desktop. The same 128-paragraph Markdown file opened in a 920 × 700 client area. Median private memory from two to four seconds after window creation was 414.5 MiB on the previous build and 242.4 MiB on the updated build. Only the two modes of a single benchmark binary isolate the allocation setting.

### Frame peaks and GPU time

A separate timestamp run interleaved the default, compact and replay-disabled workers with an earlier instrumented build (`25cc75f2`). The following table compares the two default workers. It uses the median across 8 rotations of each within-rotation statistic. A single stall in 48 frames may not affect P95.

| Workload | Resize P95 before → after (ms) | Slowest measured resize before → after (ms) |
| --- | ---: | ---: |
| Mixed scripts at end, 2,048 | 2.04 → 1.39 | 44.11 → 2.02 |
| Styled runs and links, 1,536 | 0.74 → 0.70 | 0.78 → 0.76 |
| Table rows, 256 | 1.23 → 0.79 | 1.27 → 0.88 |
| Wrapped paragraphs, 512 | 9.01 → 1.27 | 23.94 → 1.43 |

On the 256-row table, measured median UI GPU busy time during scroll changed from 0.097 to 0.024 ms. Disabling command replay on the same executable also gave 0.024 ms. This comparison isolates replay and shows that other changes contributed to the lower GPU time. The 384 texture pairs in the instrumented runs all matched.

At 505 pixels many mixed paragraphs crossed a wrap boundary together. At 530 pixels a wrap occurred before standalone punctuation. Ten thousand paragraphs also exposed reflow after the alternate-line budget filled. The cache compares proven advances and word boundaries, reuses measured rows within the pass, borrows styles for comparisons and retains hard line ranges only when the document remains the same and no table sets an inner width.

In a previous integrated trial (`24860111`), one 256-paragraph frame included a 27.99 ms GPU wait. Two 48-row table input P95 alerts did not recur over sixteen matched rotations. Two 1,024-row resize frames exceeded budget in the four-rotation comparison and two more in the twelve-rotation instrumented comparison. The slowest lasted 41.55 ms with 0.023 ms in measured UI passes. Reusing exact hard-line measurements in column layout reduced the 1,024-row resize median from 6.168 to 1.895 ms and its P95 from 6.667 to 2.337 ms. These are medians of twelve per-rotation statistics.

Earlier separate captures triggered two table timing alerts and six alerts in each of the ordinary and stress comparisons. The same guard thresholds reported no relative regression or recurring stall when interleaving the original instrumented workers for nine rotations, then the follow-up pair for twelve. A separate ten-thousand-paragraph development run crossed 16.67 ms twice in two captures at 505 pixels. A twelve-rotation recheck of five workloads after reusing hard boundaries reduced the median of the slowest resize in that document from 14.21 to 9.37 ms. The maximum fell from 17.27 to 14.92 ms. The following table reports the final integrated runs.

| Guard comparison | Rotations per case | Metric alerts | Repeated stalls |
| --- | ---: | ---: | ---: |
| Cell widths vs `24860111` | 12 | 0 | 0 |
| Cell widths, compact vs default | 12 | 0 | 0 |
| Ordinary compact vs default | 8 | 0 | 0 |
| Large compact vs default | 4 | 4 | 0 |
| GPU capture, compact vs default | 8 | 0 | 0 |
| GPU capture vs `25cc75f2` | 8 | 0 | 0 |
| Eight instrumented cases vs `73718b8f` | 12 | 0 | 0 |
| Mixed 10,000, compact vs default | 24 | 0 | 0 |
| Mixed 10,000 with timestamps, compact vs default | 12 | 0 | 0 |

The four relative alerts in the large set all came from the 10,000-paragraph mixed-script document. Keeping the binary and limits fixed, two follow-ups alternated only its two memory settings. Neither triggered the guard. The entries below show default → compact in milliseconds, using the median across rotations. The first observation remains in the comparison. The reruns cannot establish the cause of those outliers.

| Workers in rotation | Rotations | Input P95 | Host input P95 | Scroll P95 | Resize median |
| --- | ---: | ---: | ---: | ---: | ---: |
| Four including Qt | 4 | 2.246 → 2.787 | 2.162 → 2.680 | 0.416 → 0.609 | 1.753 → 2.363 |
| Two XRack settings | 24 | 2.197 → 2.163 | 2.064 → 2.060 | 0.424 → 0.418 | 1.583 → 1.561 |
| Two XRack settings with GPU timestamps | 12 | 2.191 → 2.172 | 2.091 → 2.089 | 0.436 → 0.429 | 1.464 → 1.515 |

To repeat the two follow-ups, use the same frame counts, set `--xrack-only --compare-memory --cases mixed_tail:10000`, omit `--before` and choose separate output folders. Set `--runs 24` for the first and `--runs 12 --gpu-passes` for the second. Neither follow-up had a measured operation above 16.67 ms across 5,184 frames per setting.

## Earlier Windows frame results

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
- AccessKit exposes text runs, descriptions and row or column indices. [Screen reader and input checks](document-input.md) cover Orca, NVDA, Windows composition messages, IBus on X11 and Fcitx on X11 and Wayland. Complete the interactive matrix for each target keyboard, operating system, speech engine and display scale.
