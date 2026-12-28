# Pick, record, and save mobile video

**Choose video** opens the system library in video mode. **Record video** opens the system camera. Either action loads an app-private file in `MediaPlayer`. Play, pause, or drag the position slider. **Save copy** publishes the current video to the system library. Canceling selection or recording keeps the previous video.

```sh
bazel run --config=android --config=mobile-media //examples/mobile-video-picker:android_app
bazel run --config=ios-sim --config=mobile-media //examples/mobile-video-picker:ios_app
```

Rust uses `DesktopWindow::select_videos(1)`. The default no longer imposes a 256 MiB quota. Use `select_videos_with_byte_limit` to cap the total size of the copies. Android and Swift SDKs expose `XRackPhotoPicker.pickVideos`. Keep the returned selection alive while the player is using its files. The picker restricts access to the files selected by the user.

To record, call Rust `DesktopWindow::record_video()` or Kotlin and Swift `XRackCamera.recordVideo`. Keep the returned capture alive while using its file. The default recording limit is 60 seconds and the app accepts files up to 256 MiB. iOS requires `NSCameraUsageDescription` and `NSMicrophoneUsageDescription` and a device with a camera. Android delegates camera and audio capture to the installed system camera app.

To export a local video, call Rust `save_video_to_library`, Kotlin `XRackPhotoLibrary.saveVideo(context, file)`, or Swift `try await XRackPhotoLibrary.saveVideo(file)`. Keep the source file available until the save completes. The iOS app declares `NSPhotoLibraryAddUsageDescription` for add-only access. Android 9 and earlier require legacy storage-write permission.

The iOS UI test seeds a fresh simulator with a portrait HEVC Main 10 movie with HLG color and AAC audio. It checks playback, seeking, saving with add-only Photos access, and playback of the reopened video. It also checks that a simulator without a video camera shows an error and leaves the media picker usable.

```sh
bazel test --config=ios-sim --config=mobile-media \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone Duo" \
  --@rules_apple//apple/build_settings:ios_simulator_version=27.2 \
  //examples/mobile-video-picker:ios_ui_test
```

Set the simulator name and version to a pair installed in Xcode.

Build the ARM64 device executable without signing to check native linking.

```sh
bazel build --config=ios-device-check --config=mobile-media \
  //examples/mobile-video-picker:ios_app_device_binary
```

On Android, build the app and mobile SDK consumer APK. Run the test against both APKs on a dedicated emulator. The consumer seeds the same HEVC movie using MediaStore, and the test leaves the saved copies in the library.

```sh
bazel build --config=android --config=mobile-sdk --config=mobile-media \
  //examples/mobile-video-picker:android_app //tests/mobile:android_sdk_consumer

bazel test //examples/mobile-video-picker:android_ui_test \
  --test_arg=--serial=emulator-5570 \
  --test_arg=--app-apk=/absolute/path/to/android_app.apk \
  --test_arg=--sdk-apk=/absolute/path/to/android_sdk_consumer.apk
```

The Android test runs the same flow through the Kotlin SDK and checks the copy limit. Generate the corresponding Swift SDK consumer with `make_ios_consumer.py --video-picker` and run `VideoPickerUITests` after importing the fixture on its simulator.

For the Android recording regression, enable the back camera on the emulator, use the AOSP Camera2 app, and add `--test_arg=--record`. The test records a clip in each host, cancels a second recording, plays the retained clip with audio, and saves it.
