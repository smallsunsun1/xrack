# XRack development tools

Run the commands below from the repository root. Use Python 3.11 or newer for the release scripts.

| Directory | Purpose | Entry point |
| --- | --- | --- |
| [ci](ci/) | Audit test coverage and host types, check dependency boundaries and collect build measurements | [CI guide](ci/README.md) |
| [dev](dev/) | Scaffold a control, builtin, game system or MLIR pass and select local tests | [Contributor guide](../CONTRIBUTING.md) |
| [editor](editor/) | Generate clangd and Android Java editor configuration | [Editor setup](../docs/editor.md) |
| [example_assets](example_assets/) | Package and verify downloadable example resources | [Pack guide](example_assets/README.md) |
| [mobile](mobile/) | Generate a standalone application from the [templates](../templates/mobile/) | [Mobile setup](../docs/mobile.md) |
| [profiling](profiling/) | Turn frame CSV captures into HTML and Perfetto reports | [Frame profiling](../docs/testing/README.md) |
| [release](release/) | Build compiler archives, SDKs and VSIX packages, test Cargo consumers and publish releases | [Release guide](../docs/release.md) |
| [licenses](licenses/) | Supply missing upstream notices for distributed packages | [License inventory](licenses/README.md) |
| [vsce](vsce/) | Pin the VS Code packaging CLI and its Node dependencies | [Bazel target](vsce/BUILD.bazel) |

The game editor runtime and IPC now live in [xrack-game-editor](../crates/xrack-game-editor/README.md).

## Checks

```sh
bazel test //tools:new_mobile_app_test //tools:publish_crates_test //tools:vscode_js_test
bazel test --config=vsix //tools:vscode_vsix_test
```

The release planning test mocks registry and publication calls. The VSIX test builds and runs the extension's native tools on the current host. Neither test publishes artifacts.

Keep the public labels in [BUILD.bazel](BUILD.bazel) stable. The VSIX build, smoke test and publisher share the archive validator. Only the build needs the Cargo notice collector. The compiler and C++ SDK share [native packaging helpers](release/native_packaging.py).

Release workflows can check out an earlier source tag and newer publication tools in the same job. Resolve each checkout's script directory independently. Older tags keep their scripts directly under `tools/`.
