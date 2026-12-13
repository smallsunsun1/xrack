# Refresh on return

The page reads `Window.application-state` and marks itself for a refresh when its host goes into the background. The `application-state-changed` handler consumes the pending refresh on return to the foreground. Temporary loss of input, such as when an Android dialog opens, leaves the refresh count unchanged.

## Run work only while active

The same page subscribes to the system power policy on each activation. It displays how often the monitor started and stopped. An Android dialog pauses this subscription even though the page stays visible. Returning from Home starts a new monitor that reads the latest policy. **Stop power watch** permanently unregisters the task for this window. The page continues to count foreground refreshes.

| Action | Watch starts | Watch stops | Page refreshes |
| --- | ---: | ---: | ---: |
| First activation | 1 | 0 | 0 |
| Home, then return | 2 | 1 | 1 |
| Stop power watch | 2 | 2 | 1 |
| Home, then return again | 2 | 2 | 2 |

In the [standalone app](app.rs), the window owns the registration. The factory captures a weak component reference and creates a fresh monitor on every activation. Dropping the future releases the monitor. A completed future waits for the next activation. Leaving the foreground does not cancel independently spawned tasks or external I/O, so tie their cancellation handles to the lifetime of the future.

```rust
let page = ApplicationLifecycleConsumer::new();
let owner = page.as_weak();
let window = desktop.open(page)?;
let weak = owner.clone();
let desktop = desktop.clone();
let watch = window.repeat_while_active(move || {
    let desktop = desktop.clone();
    let weak = weak.clone();
    async move {
        let Ok(mut monitor) = desktop.watch_power() else { return };
        while let Some(status) = monitor.next().await {
            let Some(mut page) = weak.upgrade() else { break };
            let mode = if status.low_power_mode { "Saving" } else { "Normal" };
            page.set_power_status(mode.into());
        }
    }
})?;
// Keep the handle if the user can opt out before the window closes.
let mut page = owner.upgrade().ok_or("Window closed")?;
page.on_stop_watching(move || watch.abort());
```

See [foreground jobs in Kotlin and Swift](../../docs/mobile-sdk.md#run-work-only-while-active) for native hosts.

## Run and test

```sh
bazel build --config=android //examples/mobile-lifecycle:android_app
bazel run --config=ios-sim //examples/mobile-lifecycle:simulator \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

Open the app, go to the home screen, and reopen it. **Page refreshes** increases once. The same page is mounted in the Kotlin and Swift SDK fixtures, where the native lifecycle observer appears alongside the state reported to `.xr`.

`//examples/mobile-lifecycle:parity_test` verifies generated Rust, direct interpretation, and reloading. The Android device target accepts the built APK and emulator serial with `--test_arg=--apk` and `--test_arg=--serial`. Use a dedicated emulator because the test changes the battery saver policy while the app is in the background and resets the simulated battery afterward. On iOS, install the standalone app before running `ConsumerUITests.testStandalonePageRefreshesAfterReturningFromBackground`. [Window lifecycle API](../../docs/language.md#application-lifecycle)
