# Mobile autofill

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
