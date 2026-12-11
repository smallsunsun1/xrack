# Pick a video from the system library

**Choose video** opens Android's Photo Picker or the iOS Photos picker in video mode. After selection the app loads a private copy in `MediaPlayer`. Play, pause, or drag the position slider.

```sh
bazel run --config=android --config=mobile-media //examples/mobile-video-picker:android_app
bazel run --config=ios-sim --config=mobile-media //examples/mobile-video-picker:ios_app
```

Rust uses `DesktopWindow::select_videos(1)`. Use `select_videos_with_byte_limit` to override the default 256 MiB total. Android and Swift SDKs expose `XRackPhotoPicker.pickVideos`. Keep the returned selection alive while the player is using its files. The picker restricts access to the files selected by the user.

The iOS UI test seeds a fresh simulator with the repository's short audio/video fixture. To test with a dedicated Android emulator, build the app and the mobile SDK consumer APK. The consumer seeds a test video using MediaStore.

```sh
bazel test //examples/mobile-video-picker:android_ui_test \
  --test_arg=--serial=emulator-5570 \
  --test_arg=--app-apk=/absolute/path/to/android_app.apk \
  --test_arg=--sdk-apk=/absolute/path/to/android_sdk_consumer.apk
```

The Android test runs the same flow through the Kotlin SDK and checks the copy limit. Generate the corresponding Swift SDK consumer with `make_ios_consumer.py --video-picker` and run `VideoPickerUITests` after importing the fixture on its simulator.
