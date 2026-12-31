# Android and iOS validation

Use these checks for the embedded SDK, standalone applications and [Order Desk](../../examples/mobile-extensions/README.md). Local checks use synthetic orders, dedicated simulators and separate application directories. They require no cloud accounts, push credentials or payments.

## Local verification

The autosave conflict test uses a 60-second coalescing interval to keep one change pending when the app enters the background. Wait for **Updating preferences**, go to the home screen and return to the app. Allow up to 30 seconds for the conflict to appear, including process scheduling and automation overhead. The application default remains 300 ms.

| Scenario | Entry point | Expected result |
| --- | --- | --- |
| Editing and keyboard predictions | [Input and accessibility checks](document-input.md#mobile-candidate-and-prediction-checks), `//tests/mobile:embedded_parity_test` | Move the caret inside a mark, reject stale sessions, preserve the opposite selection endpoint and verify the updated menu. |
| [Android IME in a separate process](document-input.md#cross-process-android-input) | `embedded_android_ui_test` with `--embedded-prediction` or `--standalone-prediction` | Check the actual color glyph, mixed preedit, UTF-16 caret motion, the marker in the focused field and one commit in docked and floating modes. |
| [Android Pinyin with Fcitx5](document-input.md#android-pinyin-with-fcitx5) | `//tests/mobile:android_pinyin_test` with two test applications on a dedicated emulator | Select candidates by name, switch fields before committing, then insert and delete a suggested emoji. |
| Touch selection and native paste | [Android selection handles and paste](document-input.md#android-selection-handles-and-paste) with the accessibility probe APK, iOS `testSelectionHandleDragUpdatesTheNativeMenuAndClipboard` | Hold the first word and expand the selection with the trailing handle. The reopened menu cuts the entire string. Check both paste destinations on Android. |
| Compose and SwiftUI two-way binding | `//tests/mobile:composition_host_parity_test`, Android `embedded_android_ui_test --test_arg=--compose-bindings`, iOS `make_ios_consumer.py --swiftui-bindings` | Increment once on each side. Both show 2 and the derived value is 4. Both can toggle the shared favorite. Reverting a native write in the same turn leaves both at 2. Replacing the component restores its defaults. |
| Async subscriptions | Android `embedded_android_ui_test --test_arg=--record-models`, iOS `RecordModelsUITests` | Cancel one of two independent subscriptions. The other continues and keeps only the latest pending value. The Stream label combines window rows and a global count. Replacing the model shows Fresh row and 2 saved. Reopening or disposing of the page ends the old subscription. |
| Property observers | `//crates/xrack-runtime:property_test`, `//bindings:parity_test` and the Android and iOS order models | Show the first row initially. Equal content causes no notification. A batch of insert, move, edit and delete operations sends one notification. Observation survives replacement. Disconnecting or reopening invalidates pending deliveries. |
| Host access to globals | `//bindings:parity_test`, `//tests/mobile:embedded_parity_test`, Android `embedded_android_ui_test --test_arg=--record-models`, iOS `make_ios_consumer.py --record-models` | Window and global properties with the same name are independent. Restore dark mode, a leap day, time and orders. Select **Pin order** and check the callback, signal, row keys and theme. A stale Android handle cannot write to a new instance. |
| Shared state and themes | `//tests/mobile:live_types_test`, `//tools:mobile_live_test` | Pages in one window share a theme. Another window is independent. Reload keeps explicit values, callbacks and signal subscriptions and reevaluates untouched defaults. Incompatible globals or nested types leave the previous UI running. |
| Live reload | `//tools:mobile_live_test`, `//tools:mobile_live_device_test`, `//tests/mobile:live_types_test` | Adding a property or exported component preserves input. Changing write permissions leaves the previous UI active. Restart into the last accepted version. Removing the new property still allows future reloads. |
| Route parameters and repeated visits | `//examples/mobile-quick-actions:link_test`, `//examples/mobile-extensions:parity_test` | Each visit retains its own draft, even for the same order. Back restores the preceding draft. Unchanged data reuses the scene. |
| System back and restoration | [StackView](../controls.md#stackview-navigation), [session example](../../examples/mobile-session/README.md) | Cancellation skips exit validation, rejection preserves the stack and acceptance removes one instance. Restore the route and parameters before processing launch links. |
| Autosave conflicts | [Preferences](../mobile-sdk.md#protect-autosave-across-editors), Android `embedded_android_ui_test --test_arg=--state-store`, iOS `testApplicationStateStoreSurvivesColdLaunchAndClearsSelectedPreferences` | Open the same revision in two editors and save from the other editor first. The local draft survives backgrounding. **Use device** performs no write. **Keep mine** rechecks the reviewed revision. Cold launch restores the chosen value. |
| Multiple order drafts | [Order example](../../examples/mobile-quick-actions/README.md#test-both-installed-versions), `//tools:mobile_link_device_test` | Live reload preserves the process. For both builds, terminate the background process and return to the same task or scene. Verify a new PID, 573 on order 57, 812 on return to order 81 and exactly two link deliveries. |
| Native views | `//tools:mobile_extension_device_test` | Enter two drafts. The native control follows its anchor. Touches outside its clip reach the underlying XRack button. Disabling or releasing the view stops interception. |
| Android messages | Same device test and [Firebase adapter](../../bindings/sdk/android/firebase/README.md) | Replaying a message ID opens no duplicate order. Foreground JobScheduler events are consumable immediately. |
| Apple messages and tasks | Same device test with `--check-services` | Simulate foreground notifications for different orders and duplicate IDs. Check token rotation and failure. Background expiration, failure and success each complete once. |
| Performance | [Frame sampling](#frame-sampling) | After warm-up each action produces a submitted frame. Exclusive stages sum to the total display callback time. |

### Frame sampling

Follow the [build instructions](../../examples/mobile-extensions/README.md). Keep the UI, OS version, device model and orientation fixed. Stop heavy builds and place `base.apk`, `base.ipa`, `fast.apk` and `fast.ipa` in one directory. Set `serial` and `udid` for a dedicated ARM64 Android emulator and iOS simulator. The test reinstalls the sample and stops its previous process.

```sh
d="$PWD/.tools/order-benchmark"
for pair in base:1 fast:1 fast:2 base:2 base:3 fast:3; do
  version=${pair%:*}
  n=${pair#*:}
  bazel run //tools:order_profile -- --serial "$serial" --package "$d/$version.apk" --out "$d/$version-android-$n.csv"
  bazel run //tools:order_profile -- --udid "$udid" --package "$d/$version.ipa" --out "$d/$version-ios-$n.csv"
done
bazel run //tools:order_profile -- --compare "$d" --rounds 3 --out "$d/report.html"
```

Each run alternates `open-order("57")` and `pop-visit()` via SDK `invoke` for 72 steps. Wait for the first frame separately, discard the first eight steps, then check the stack depth (2 or 1) and collect one new submission per operation for 64 samples. Reinstalling may preserve system shader caches. Record first launch separately from steady interaction.

On the host thread, set `view.frameProfiler = XRackFrameProfiler()`. Use `summary()`, `csv()` and `reset()` to inspect, export and restart sampling. Assign `null` or `nil` to stop. CSV output excludes text input and route parameters.

| Column | Measured interval |
| --- | --- |
| `action_ns` | Synchronous application callback, outside the display callback |
| `total_ns` | Wall time for one host display callback |
| `scene_ns` | Animation, bindings, events and scene updates excluding layout |
| `layout_ns` | Preparation, cache lookup, text measurement and geometry refresh, including repeated passes |
| `acquire_ns` | Swapchain texture acquisition |
| `paint_ns` | Draw and resource preparation excluding final encoding and submission |
| `encode_ns` | Final canvas encoding and atlas and scene command assembly |
| `submit_ns`, `present_ns` | Synchronous calls to submit wgpu work and request presentation |
| `bridge_ns`, `host_ns` | Remaining native bridge work and host work outside Rust calls |

P95 uses nearest rank. Percentiles from different stages cannot be added. The report excludes input waiting for the next display callback. Use Android FrameTimeline or Instruments on hardware to distinguish GPU execution, VSync and composition.

### Lists, continuous animation and drags

Use the same Order Desk packages with the three Motion roots, Bazel-provided ADB on Android and the device test's idb tools on iOS. Capture reinstalls the app and terminates its previous process.

| Scene | Input | Check |
| --- | --- | --- |
| `MotionList` | Swipe up twice over 10,000 order rows, each 76 logical pixels high, with text, rounded corners, identifiers and progress bars. | Check scroll callbacks. In AOT and interpreter tests, scroll far away and back to verify visible rows and instance counts. |
| `MotionCards` | Start a 3.6-second horizontal animation on 18 cards together. | Verify multiple frames and intermediate positions in both backends. |
| `MotionDrag` | Drag a playhead back and forth across 18 timeline rows. | Check touch moves, submitted frames and the playhead coordinates in both backends. |

```sh
bazel test //examples/mobile-extensions:parity_test //tools:order_profile_test
bazel test //tests:gpu_test --test_arg=moving_card_groups
for pair in base:1 fast:1 fast:2 base:2 base:3 fast:3; do
  version=${pair%:*}
  n=${pair#*:}
  bazel run //tools:motion_profile -- --serial "$serial" --package "$d/$version.apk" \
    --out "$d/android-$version-$n"
  bazel run //tools:motion_profile -- --udid "$udid" --package "$d/$version.ipa" \
    --idb-python "$idb_python" --idb-companion "$idb_companion" \
    --idb-site-packages "$idb_site_packages" --out "$d/ios-$version-$n"
done
```

Use `--scene MotionDrag` to isolate one workload. Wait 450 ms after the first frame, then record for five seconds. The CSV includes all completed callbacks. Filter for `submitted=1` and discard the first eight submitted frames. The companion `.count` file records responses. Compare frame counts, response counts, P50 and P95 together because delivery and frame coalescing depend on the host scheduler. Simulator submission counts do not establish device frame rates.

## Physical device checklist

Use test accounts, identifiers, devices and backends. Keep device tokens, private keys and real user payloads out of the repository and reports.

### Android

- [ ] Test a release-signed APK on Android 8, 13, 14 and later. Cover keyboard input, system back, process recreation, split screen, occlusion and rotation.
- [ ] Register the app's messaging service in a Firebase test project. Verify registration, updates, sign-out and reauthentication. Distinguish installation IDs from legacy registration tokens.
- [ ] Send data and notification messages in the foreground and background. Test cold starts, denied permissions, duplicates, reordering, expiry and inaccessible orders.
- [ ] Reconnect after a network outage. Check constraints, stops, rescheduling, retry backoff and cancellation. Reboot to verify persistent jobs when enabled.
- [ ] Capture Perfetto traces for scrolling and navigation at 60 and 120 Hz. Correlate scheduling, CPU, GPU and SurfaceFlinger events.

### iOS

- [ ] Use a test profile with Push Notifications and the required Background Modes. Check the app ID, signing environment and APNs topic.
- [ ] Register after an explicit notification opt-in. Test consent, denial, renewed authorization, errors, token changes and backend unbinding.
- [ ] Test foreground alerts, background alerts, taps and silent updates. Check `UNUserNotificationCenterDelegate`, cold-start `connectionOptions` and background callbacks. Verify the receiving page and log missed deliveries.
- [ ] Register refresh tasks with the app's own `BGTaskSchedulerPermittedIdentifiers` and enable Background Fetch. Check expiration, network failure, completion and rescheduling.
- [ ] On iPhone and iPad, test back gesture cancellation and completion, focus, rotation, VoiceOver, memory warnings and backgrounding. Use Instruments for cold launch, Metal execution and presentation.

[Apple remote notifications](https://developer.apple.com/documentation/usernotifications/registering-your-app-with-apns) · [Apple background tasks](https://developer.apple.com/documentation/backgroundtasks/using-background-tasks-to-update-your-app) · [Firebase delivery](https://firebase.google.com/docs/cloud-messaging/android/receive-messages) · [Android jobs](https://developer.android.com/reference/android/app/job/JobService)
