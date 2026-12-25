# Measuring frame pacing in a standalone mobile app

The standalone window loads the same `FramePacingConsumer` as the SDK verification app. Click **Start frame sample** to count `FrameAnimation` callbacks over one second. These callbacks run before drawing. Fling the scroll area to see it keep moving after release and report its final position. Click **Finish capture** to close the window and write frame reports.

```sh
bazel build --config=android //examples/mobile-frame-pacing:android_app
apk="$(bazel info --config=android bazel-bin)/examples/mobile-frame-pacing/android_app.apk"
bazel run //bazel:adb -- install -r "$apk"
bazel run //bazel:adb -- shell am start -n dev.xrack.mobile_frame_pacing/dev.xrack.platform.XRackActivity
```

Run the example or the automated callback test on iOS.

```sh
bazel run --config=ios-sim //examples/mobile-frame-pacing:ios_app
bazel test --config=ios-sim //examples/mobile-frame-pacing:ios_frame_pacing_test
```


## Try an animation frame-rate limit

Take one sample at the display cadence. Tap **Cap at 15 FPS** and take a second sample. Background and reactivate the app, then take another sample to check the preference survived. Tap **Use display rate** to restore the display cadence. The tests run the same sequence in standalone windows and SDK views.

The limit applies to automatic continuous animation work. Explicit updates, layout, timers, and media can still request a frame. Callback counts depend on the display refresh rate and work per frame.

## Read the frame reports

On Android, the app writes reports to `xrack-frame-profile` in its external files directory. Pull the report from the device.

```sh
bazel run //bazel:adb -- pull /sdcard/Android/data/dev.xrack.mobile_frame_pacing/files/xrack-frame-profile .tools/mobile-frame-profile
```

On iOS, reports are under `Documents/xrack-frame-profile` inside the app container. Find the container with `xcrun simctl get_app_container <device-uuid> dev.xrack.mobile-frame-pacing data`.

Window reports record submitted frames. The animation counter also includes callbacks that advance the clock without changing the frame. See [frame profiling](../../docs/benchmarks/README.md#headless-planner-benchmark) for how to inspect layout, texture acquisition, and drawing times.
