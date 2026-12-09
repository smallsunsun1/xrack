# XRack Notebook

Click **Keep screen awake** while reading and **Allow screen sleep** to release the request. The app keeps the display awake while active and restores the system's sleep policy when it goes into the background or closes.

Enter a note and click **Save draft**. After **Draft saved** appears, quit and reopen the app to restore the draft from private app storage. Clear the editor and save again to clear the stored draft.

**Export copy** hands the current text to the system file dialog as `note.txt`. Android lets you change the filename. iOS lets you choose the destination directory. Export and cancellation both preserve the draft and its save state. The sample uses `spawn_local` to wait for a worker to write the export, then uses an `.xr` `FileDialog` with `mode: save-file` for the picker and its result callback. [Notebook UI](notebook.xr) · [FileDialog export settings](../../docs/controls.md#原生对话框)

`Desktop::application_data_dir()` stores the draft. `Desktop::application_cache_dir()` stages each export in a unique temporary directory, which is released after the dialog closes. The next export recreates the directory if the cache was cleared. [Mobile development](../../docs/mobile.md)

## Android

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-notebook:android_notebook
apk="$(cd bazel-bin/examples/mobile-notebook && pwd -P)/android_notebook.apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- install -r "$apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- shell am start -W \
  -n dev.xrack.mobile_notebook/dev.xrack.platform.XRackActivity
```

## iOS

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-notebook:ios_notebook \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

`bazel test //examples/mobile-notebook:notebook_test` checks that clearing the cache does not lose the stored draft, and compares edit, save, and export behavior across Rust AOT and the MLIR interpreter.
