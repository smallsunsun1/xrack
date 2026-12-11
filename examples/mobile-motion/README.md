# Motion sensing on Android and iOS

This example uses the same `MotionConsumer` component as the Kotlin and Swift SDK consumers. The Rust AOT app starts the accelerometer and gyroscope when you tap **Start motion**. It displays acceleration in m/s² and angular velocity in rad/s, along the device axes.

```sh
bazel run --config=android //examples/mobile-motion:android_app
bazel run --config=ios-sim //examples/mobile-motion:ios_app
```

The Android emulator can supply both readings. Run these commands with the app in the foreground and motion monitoring enabled.

```sh
bazel run //bazel:adb -- emu sensor set acceleration 1.2:2.3:9.4
bazel run //bazel:adb -- emu sensor set gyroscope 0.4:-0.7:1.2
```

The iOS simulator reports the sensors as unavailable. Use an iPhone for live measurements, and include `NSMotionUsageDescription` in the app's Info.plist. Run the simulator regression with `bazel test --config=ios-sim //examples/mobile-motion:ios_motion_ui_test`.

Use `desktop.watch_motion(MotionSensor::Accelerometer, Duration::from_millis(20))` to obtain a `MotionUpdates` subscription. Await `next_sample()` from `spawn_local` to update a component on the UI thread. Each subscription keeps the newest pending reading, so slow consumers can skip samples. Measurement stops when the app leaves the foreground and resumes when it becomes active. Dropping the subscription unregisters it. The requested period is a sampling hint and may be adjusted by the OS.
