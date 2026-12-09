# Cargo live reload and read-only attach

This standalone project uses the async search example's Rust callbacks, Tokio tasks, and `run(ui)` entry point.

```sh
cargo run --features live-ui
```

Open the Cargo project's root in VS Code and run **XRack: Attach to Running App**. **XRack Running App** shows public properties. Trigger a search to watch `query`, `loading`, and `results`. The inspector shows the row count and first 12 rows. Saving `ui/async.xr` reloads the interface in the same window.

Use **XRack: Sync Editor to Running App** to send unsaved `.xr` buffers to the original window. The app uses the entry file and known imports from memory. A compilation error keeps the last valid UI and shows diagnostics. Closing the panel restores disk-backed updates. Regular **Attach to Running App** only reads state.

In **Component tree**, select `query-field` to see `text` and suggestions, or `results-view` for `current-index`, `row-height`, and `row-count`. The root shows `query`, `loading`, and `results`. **Go to Definition** opens the running version's declaration. You can also open the type declaration of a custom component. The tree includes rendered elements and reports row counts for virtual lists.

Select a node in the sync panel to highlight it in the native window. Use **Pick in Window** or Option-click on macOS to select a control in the tree. A pick inspects the control. A regular click still runs the app's handler.

Rebuild after changing a public property type or callback signature. Run `cargo run` or `cargo build --release` for the default AOT build. Attach and editor sync use a local Unix socket. This example has been verified on macOS.

Local verification uses the Cargo SDK and compiler built from this repository. For a published release, use XRack crates that expose these features and a matching VS Code extension.
