# Mobile autofill

## Keyboard actions

The [keyboard demo](../../bindings/mobile/consumer/consumer.xr) uses the same `KeyboardActionsConsumer` in a standalone Rust app and in the two native SDKs. The page records the action locally. It never sends data to a server.

| Field | Primary action | Expected result |
| --- | --- | --- |
| Find a conversation | Search on the regular text layout | Show **Search submitted** and close the keyboard |
| Conversation link | Go on the URL layout | Show **Link submitted** and close the keyboard |
| Room number | Previous on the number pad | Focus the link field. UIKit provides Previous on the toolbar. |
| Message | Send | Reject fewer than two characters. Otherwise show the message, clear the field and keep the keyboard up for the next message. |

See [keyboard actions](../../docs/controls.md#mobile-keyboard-actions) for validation, focus and navigation options.

```sh
bazel build --config=android //examples/mobile-autofill:android_actions
apk="$(cd bazel-bin && pwd -P)/examples/mobile-autofill/android_actions.apk"
bazel run //bazel:adb -- install -r "$apk"
bazel run //bazel:adb -- shell am start -n dev.xrack.keyboard_actions/dev.xrack.platform.XRackActivity

bazel run --config=ios-sim //examples/mobile-autofill:ios_actions \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

Use a dedicated Android emulator. The test installs a temporary keyboard to inspect the advertised IME action, presses its Submit button and checks the app's response. It restores the previous keyboard on exit. The macOS host uses Vision to locate controls inside the separate keyboard window.

```sh
bazel build --config=android --config=mobile-sdk \
  //examples/mobile-autofill:android_actions //bindings/mobile/consumer:android_sdk_consumer \
  //examples/android:share_receiver
bin="$(cd bazel-bin && pwd -P)"
bazel test --nocache_test_results //examples/mobile-autofill:android_keyboard_actions_test \
  --test_arg=--serial=emulator-5586 \
  --test_arg="--apk=$bin/examples/mobile-autofill/android_actions.apk" \
  --test_arg="--sdk-apk=$bin/bindings/mobile/consumer/android_sdk_consumer.apk" \
  --test_arg="--keyboard-apk=$bin/examples/android/share_receiver.apk"

bazel test --config=ios-sim //examples/mobile-autofill:ios_keyboard_actions_test \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

The Swift consumer's `testEmbeddedKeyboardSearchGoPreviousAndRepeatedSend` exercises the same actions with the software keyboard. The host-side `//bindings/mobile/consumer:embedded_parity_test` compares Rust AOT and the interpreter, including pending composition, changing an action while focused and rejecting a stale editor session.

## Sign-in and shipping fields

This standalone app uses `mobile_main!` to open the [sign-in form](../../bindings/mobile/consumer/consumer.xr). The declarations identify account, password, and verification code fields. The account uses an email keyboard, the password is masked, and the code accepts digits only.

```sh
bazel build --config=android //examples/mobile-autofill:android_app
bazel run //bazel:adb -- install -r bazel-bin/examples/mobile-autofill/android_app.apk
bazel run //bazel:adb -- shell am start -n dev.xrack.mobile_autofill/dev.xrack.platform.XRackActivity
```

With an autofill service configured, focus the account field and choose a saved entry. XRack fills the fields and runs their `edited` callbacks. Suggestions depend on the service and stored entries.

`//examples/mobile-autofill:android_contact` and `//examples/mobile-autofill:ios_contact` use the same shipping form. Click **Enter shipping details** to focus the recipient field. The form includes name, email, phone, two address lines, city, state or province, district, postal code, and country.

```xr
LineEdit {
    accessible-name: "Postal code";
    input-purpose: postal-code;
}
```

The shipping form uses a text keyboard so postal codes can contain letters. Set `input-type: number` for numeric-only postal codes. Pass `--ez xrack-contact-autofill true` to the embedded Android example or `--contact-autofill` to the Swift consumer. [Input purposes](../../docs/controls.md#文字和输入)

The Android test uses a dedicated emulator with a fixture autofill service. Choose **Fill XRack test form** and check for **Autofill complete**. Replace the serial below with the test emulator's serial.

```sh
bazel build --config=android --config=mobile-sdk \
  //examples/mobile-autofill:android_app //bindings/mobile/consumer:android_sdk_consumer

bazel test //bindings/mobile/consumer:embedded_android_ui_test \
  --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$PWD/bazel-bin/bindings/mobile/consumer/android_sdk_consumer.apk" \
  --test_arg="--autofill-standalone-apk=$PWD/bazel-bin/examples/mobile-autofill/android_app.apk"
```

Pass `--test_arg=--contact-autofill` for the embedded view and `--test_arg=--contact-autofill-standalone-apk=<path-to-android_contact.apk>` for the standalone app. You can pass both. On iOS, `//examples/mobile-autofill:ios_contact_autofill_test` checks the content types received by UIKit.
