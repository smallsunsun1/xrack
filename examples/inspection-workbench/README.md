# Inspection Workbench

This standalone Cargo app demonstrates a data-heavy interface with business rules and a file lifecycle. It generates 10,000 inspection records on first launch. Search for `INSP-00003`, select the row, and open the editor with **Edit selected** (编辑选中项). Click a column header to sort or drag the divider to resize the table and details pane.

- Filter by status and search by ID, equipment, site, or assignee. The table instantiates rows near the viewport. The detail editor follows the record ID, so sorting or filtering keeps you on the same record.
- Edit the assignee, status, and notes. Completing an inspection requires a follow-up note. Applying an edit updates one model row, four summary counts, the recent changes view, and the audit log.
- **Save project** or **Save as** writes a JSON file that can be reopened. File I/O and import validation run on Tokio workers and return to the XRack UI thread. You can keep editing while saving. Revision numbers track which snapshot reached disk.
- Closing the window with a draft or unsaved changes prompts for confirmation. Before opening another project, apply or discard the current draft and save your changes.

[workbench.xr](ui/workbench.xr) defines the layout, bindings, and interactions. [project.rs](src/project.rs) defines and validates the project format. [controller.rs](src/controller.rs) manages model updates and file operations.

## Build and test

Run from the repository root with a prebuilt `xrackc` archive. The script stages the SDK and app in a standalone directory, runs Cargo tests, and builds the release executable.

```sh
export CARGO_TARGET_DIR="$PWD/.tools/cargo-build"
python3 tools/release/test_cargo_consumer.py .tools/dist aarch64-apple-darwin --inspection-workbench
```

With matching versions of `xrack`, `xrack-build`, and `xrack-testing`, run `cargo test --release` and `cargo run --release` in this directory. Set `XRACK_WORKBENCH_SNAPSHOT` to an absolute PNG path to capture an offscreen GPU image with a record selected. The standard tests on Windows, Linux, and macOS run without a graphical desktop.

Use these commands to package on macOS. Choose an output directory that does not exist yet. The bundle is signed for local testing.

```sh
sh tools/release/bundle-macos-app.sh \
  .tools/cargo-build/release/xrack-inspection-workbench \
  ".tools/inspection-workbench/Inspection Workbench.app" dev.xrack.inspections 0.14.0
open ".tools/inspection-workbench/Inspection Workbench.app"
```
