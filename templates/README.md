# XRack project templates

Run these commands from an XRack checkout. Pick a new destination for each project.

```sh
bazel run //:xrack -- templates
bazel run //:xrack -- new ../MyWindow
bazel run //:xrack -- new ../MyGame --template game-3d
bazel run //:studio -- new ../Arena.xrgame --template arena
bazel run //:studio -- --project ../Arena.xrgame
```

After `bazel build //:xrack`, the standalone executable is
`$(bazel info bazel-bin)/templates/xrack`. It embeds the catalog and its files.
Use `templates --json` on either launcher to see IDs, descriptions, aliases,
project kinds and entry points. Relative paths for `new` use the calling directory.
An existing destination, including an empty directory, is left untouched.

| Project | Template | What to open |
| --- | --- | --- |
| Single window | `basic` (default for `new`) | `main.xr` |
| Desktop counter | `rust` (alias `desktop`), `native`, `python` | `ui/counter.xr` for Rust with DSL or Python, `src/main.rs` for pure Rust |
| Game with a Cargo host | `switchyard` | `ui/switchyard.xr` and `switchyard.xrtest` |
| Preview game | `lane-shift` (alias `game-2d`), `orbit-yard` (alias `game-3d`), and other preview entries | The named `.xr` and its `.xrtest` |
| Studio scene | `empty`, `patrol`, `arena`, [`field-kit`](field-kit/README.md) | The project directory with `scenes.json` and `assets.json` |
| In-tree mobile package | `mobile` | [Build and test instructions](mobile/README.md) |

For a separate mobile workspace with custom app IDs, permissions or media, use
[the mobile generator](../docs/mobile.md). Its inputs live in [mobile](mobile/).
[studio-mobile](studio-mobile/) supplies the native player export scaffold.

## Editors

In VS Code choose **XRack: Create Project…**, pick a template and destination.
The extension opens the entry file and starts Live Preview for `.xr` entries.
The older game command remains available and defaults to Switchyard for callers
that supply a folder and omit a template. An installed VSIX includes its own files.

In Studio open **File** and select a starter in the project center.
Creating a scene switches to it after the usual unsaved changes prompt.
Creating a source project shows its entry path and keeps the active scene open.
The legacy `--new` flag keeps the launcher's original default scene. An embedded
host can register native scene factories that override built-in IDs.

## Maintain a starter

1. Edit [catalog.json](catalog.json). Each `files` key is a destination within
   a new project and its value is a repository-relative source. The `entry`
   must be one of these keys. Use `replace` only for literal text substitutions
   in `.xr` and `.xrtest` files. Reuse example assets directly.
2. Declare inputs in [BUILD.bazel](BUILD.bazel). The packer checks IDs, aliases,
   paths, entry files and test scenario references, and stores shared bytes once.
   Both native launchers, the packaged extension and the website archives consume
   this bundle. The extension running from source can also read the manifest directly.
3. Run the focused checks.

```sh
bazel test //templates:templates_test //templates:project_parity_test \
  //crates/xrack-game-editor:project_starters_test \
  //crates/xrack-game-editor:project_starters_live_test \
  //crates/xrack-lsp/vscode:game_project_test //tools:new_mobile_app_test
bazel test --config=vsix //tools:vscode_vsix_test
bazel build //site:pages
```
