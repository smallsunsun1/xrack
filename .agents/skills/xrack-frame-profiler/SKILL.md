---
name: xrack-frame-profiler
description: Use XRack frame and interaction reports to investigate dropped frames, scroll stalls, layout or binding costs and compare Rust AOT with the MLIR interpreter.
---

# Profile an XRack frame

Identify the operation to reproduce during cold launch, scrolling, data updates or animation. Choose the endpoint to measure, such as CPU submission, GPU completion or window presentation. Use the requested application and backend by default. See [frame profiling](../../../docs/testing/profiling.md#frame-profiling) for capture and report commands.

- Set `XRACK_FRAME_PROFILE_DIR` to an absolute path and close the native window normally to write `window-*.csv`. Close soon after reproduction because the frame history is bounded. Set the frame budget and Metal presentation sampling with `FrameProfileOptions`. Record the target, backend, platform and GPU.
- For a 10,000-row comparison, run `scrolling_table_with_model_updates` in `//benchmarks:ui_frame_benchmark`. Scroll and edit a visible row every frame. Use the same `.xr` on both paths. Record the warm-up and run order. If results diverge, alternate the order over multiple runs on an idle machine.
- Open the slowest frame and a nearby ordinary frame with `tools/profiling/ui_frame_report.py`. Compare UI preparation, surface acquisition, command recording and submission, then offscreen GPU waits. Inspect binding evaluations, cache hits, layout work, reuse and instantiated rows. Row counts measure work and can include the same row more than once per window frame.
- Treat `work_us` as the sum of measured stages. Native `input_to_submit_us` starts at the latest recorded input and ends at submission. Offscreen `gpu_wait_us` includes polling and synchronization. Use Metal Attach presentation feedback on macOS or `frame_presented` events to report presentation. Preserve missing timestamps and label observed boundaries for isolated stalls.
- With the existing `xrack::diagnostics` subscriber enabled, join `window_update` and `profile_frame_submitted` with exported frames on `window_id` and `frame`. In Attach targets with request tracing, inspect the update span's `requests` for work combined in a frame.
- For button actions, match the frame and action ID in the companion `.actions.csv`. Follow `click` and `result` to the declaration and handler. Distinguish repeated rows using row keys and instance IDs. Separate callback execution time from later frame stages.
- For async operations, inspect the action timeline or import `--perfetto` output into Perfetto. Use the background and writeback intervals in `.timeline.csv` to attribute waits. Verify the actual presented frame before reporting input-to-screen latency. Without presentation feedback, report only measured stages.
- Report a specific slow frame, an adjacent normal frame, the largest cost and a testable next hypothesis. If changing code, compare the same input, viewport and rendering endpoint before and after the fix. Check observable UI behavior.
