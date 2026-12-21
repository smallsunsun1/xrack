# XRack Notebook

Click **Keep screen awake** while reading and **Allow screen sleep** to release the request. The app keeps the display awake while active and restores the system's sleep policy when it goes into the background or closes.

## Try recovery

1. Enter `123` and wait for **Recovery copy saved**. Quit and reopen the app. It shows **Unsaved edits recovered** and the editor still contains `123`.
2. Tap **Save draft** and wait for **Draft saved**. This replaces the saved document. Clearing the editor and saving writes an empty document.
3. Append `4`, wait for the backup, and reopen the app. Tap **Discard edits**. The editor returns to `123`, including on the next launch.

The editor keeps the saved text separate from unsaved changes. A recovery copy includes both versions. If the app exits after saving the document but before deleting the backup, the next launch ignores the outdated copy. If the saved document cannot be read, the editor stays read-only until **Retry loading** succeeds.

The [background writer](../../docs/desktop.md#recovering-edits-across-cold-launches) groups changes over a 300 ms interval and serializes the latest pending edit on a worker. Leaving the foreground requests an immediate write. If the process exits before the app confirms the backup, the newest edits can be lost.

Rotate the phone and bring up the keyboard. The layout follows `Window.content-width` and `Window.content-height`. It keeps a single editor, moves the actions into one row on wide screens, and hides the heading when vertical space is tight.

**Export copy** hands the current text to the system file dialog as `note.txt`. Android lets you change the filename. iOS lets you choose the destination directory. Export and cancellation both preserve the draft and its save state. The sample uses `spawn_local` to wait for a worker to write the export, then uses an `.xr` `FileDialog` with `mode: save-file` for the picker and its result callback. [Notebook UI](notebook.xr) · [FileDialog export settings](../../docs/controls.md#native-dialogs)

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

## Tests

`bazel test //examples/mobile-notebook:notebook_test` covers interrupted saves, empty and malformed backups, cache eviction and the same editing callbacks in Rust AOT and the MLIR interpreter.

For native checks, build the APK or simulator IPA above and save its absolute path before switching to the host configuration. Use a dedicated emulator or simulator without an existing Notebook installation. Both tests enter text through the native input system, terminate the process, and check the recovered text and the results of saving and discarding. The iOS test also checks recovery from an unreadable document using the [iOS input driver](../ios/guide.md).

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test --nocache_test_results //examples/mobile-notebook:android_notebook_test \
  --test_arg=--serial="$serial" --test_arg=--apk="$apk"

bazel test --nocache_test_results //examples/mobile-notebook:ios_notebook_test \
  --test_arg=--udid="$udid" --test_arg=--ipa="$ipa" \
  --test_arg=--idb-python="$idb_python" --test_arg=--idb-companion="$idb_companion"
```

Set `serial` or `udid` to the test device identifier. For iOS, use absolute paths to the Python interpreter with fb-idb installed and to the companion executable. For a separate fb-idb installation, add `--test_arg=--idb-site-packages=/absolute/path/to/site-packages`.
