# Network photo

This standalone Android and iOS example loads an image URL entered in the app and displays its loading, success, or error state. **Retry** repeats a failed request. **Clear** removes the current source. A successfully decoded photo stays visible while another URL is loading.

```sh
bazel run --config=android //examples/mobile-remote-image:android_app
bazel run --config=ios-sim //examples/mobile-remote-image:ios_app
bazel test //examples/mobile-remote-image:parity_test
```

For an Android emulator or iOS simulator, you can serve a directory of test images with `python3 -m http.server 8765 --bind 127.0.0.1 --directory /path/to/images`. Enter `http://10.0.2.2:8765/photo.png` on an Android emulator or `http://127.0.0.1:8765/photo.png` in the iOS simulator. A missing image exercises the error and retry path. The Android example declares the Internet permission.

With that server running and `photo.png` in its document root, the iOS UI test verifies the HTTP error state, successful display, and clearing the source.

```sh
bazel test --config=ios-sim //examples/mobile-remote-image:ios_ui_test \
  '--@rules_apple//apple/build_settings:ios_simulator_device=iPhone 16 Pro' \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2 \
  --test_env=NETWORK_PHOTO_TEST_PORT=8765
```

The Android cache test starts its own loopback HTTP server. It checks the GET counts for cached and `no-store` images, then sends the activity to the background and confirms it can reload without restarting the process. Use a dedicated Android emulator.

```sh
bazel test //examples/mobile-remote-image:android_cache_ui_test \
  --test_arg=--apk=/absolute/path/to/android_app.apk \
  --test_arg=--serial=emulator-5570
```
