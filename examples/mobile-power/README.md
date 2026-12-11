# Power policy and thermal pressure

The example displays the operating system's power-saving mode and thermal tier. The Rust host uses `Desktop::watch_power()` and updates the two properties of [the shared XRack component](power.xr) from a UI-thread task. **Stop monitoring** drops the native observation while leaving the last readings visible.

```sh
bazel run --config=android //examples/mobile-power:android_app
bazel run --config=ios-sim //examples/mobile-power:ios_app
```

On a dedicated Android emulator with API 29 or newer, run `//examples/mobile-power:android_power_ui_test` with the emulator serial and APK path as `--serial` and `--apk` test arguments. The test uses system power and thermal overrides, verifies updates and cancellation, then resets the overrides. The iOS simulator test verifies that the app reads the system state and stops observing. Use an iPhone to check transitions under real thermal load and when toggling Low Power Mode.

The same states are available to Kotlin and Swift through [XRackPowerMonitor](../../docs/mobile-sdk.md#power-and-thermal-status).
