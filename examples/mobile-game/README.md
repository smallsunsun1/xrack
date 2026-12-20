# Mobile game example

This Android and iOS AOT player shares its [.xr entry and two editable maps](../../templates/switchyard/ui) with the desktop game starter. Use the arrows to collect the two cells before entering each exit. Touch **Next level** to open the second level. The same map drives the 2D board and 3D viewport.

## Verify the game

```sh
bazel test --config=fast-ui //examples/mobile-game:parity_test \
  //site:game_starter_aot_test //site:switchyard_stage_edit_test \
  //tools:new_mobile_app_test //crates/xrack-renderer-wgpu:texture_budget_test
```

The parity test drives both generated Rust and the MLIR interpreter. It changes the size of an existing window, checks touch targets and panel positions, collects energy, changes levels and restarts. The renderer test requests a device with 15 inter-stage locations to catch mesh varying errors before simulator deployment.

## Package and launch

```sh
bazel build --config=ios-sim //examples/mobile-game:ios_app
bazel run //bazel:run_ios -- //examples/mobile-game:ios_app --device "$udid" --headless
bazel build --config=android //examples/mobile-game:android_app
bazel run //bazel:run_android -- //examples/mobile-game:android_app
```

To start a separate application with your own identity, use [the mobile guide](../../docs/mobile.md#export-a-game-to-a-standalone-mobile-project). Device distribution requires platform signing and testing on the target hardware.
