# Local reminders on mobile

The page shows the current notification settings. Android shows the app notification switch and reminder channel separately. iOS shows the sound setting. After **Open reminder settings**, the page refreshes when you return to the app.

Click **Enable notifications** and grant permission. **Show now** requests an immediate notification. Pick 8, 30, or 90 seconds with **Reminder delay**, then click **Schedule reminder**. Return to the home screen and wait. Tap **Water the plants** to open the example and see **Opened plant reminder**. **Cancel reminder** cancels a pending reminder or removes a displayed one.

Expand **Water the plants** to try **Care instructions** or **Watering log**. The app shows the selected route even after a cold start. The example schedules these buttons with `schedule_local_notification_with_actions`. Android's reboot regression selects **Watering log** after the notification is restored.

## Android

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-notifications:android_app
apk="$(cd bazel-bin/examples/mobile-notifications && pwd -P)/android_app.apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- install -r "$apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- shell am start -W \
  -n dev.xrack.mobile_notifications/dev.xrack.platform.XRackActivity
```

The OS schedules reminders inexactly. It can deliver them after the app backgrounds or the process exits. This sample enables restore on reboot. After restart and unlock, future reminders are registered again and overdue reminders are delivered as soon as practical. On Android 15 or later, reopening a force-stopped app also triggers restore. [Android alarm scheduling](https://developer.android.com/develop/background-work/services/alarms#boot) · [Android stopped state](https://developer.android.com/about/versions/15/behavior-changes-all#stopped-state)

Run the regression on a dedicated emulator. It first reopens a task after process death to verify that its old launch route is consumed once. It then reboots the emulator to check rescheduled reminders, cancellation before reboot, and opening a reminder that came due during restart.

```sh
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false \
  --test_arg=--serial=emulator-5570 --test_arg="--apk=$apk" \
  //examples/mobile-notifications:android_reboot_ui_test
```

## iOS

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-notifications:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

Notification permissions, Focus, and banner settings determine how reminders appear. [Apple local notifications](https://developer.apple.com/documentation/usernotifications/scheduling-a-notification-locally-from-your-app)

The `ios_notification_settings_test` target also taps a scheduled reminder after terminating the app, then taps a second delivery with the same notification ID while the process is alive. Each tap advances the route count once.

`bazel test //examples/mobile-notifications:parity_test` compares AOT and interpreter behavior for delay selection, callback arguments, disabled state during operations, and the message after opening a reminder. [Rust API](../../docs/desktop.md#mobile-local-notifications)
