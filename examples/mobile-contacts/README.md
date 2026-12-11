# Pick a phone number or email address

The form uses XRack's mobile contact picker. Choose **Pick phone number** or **Pick email address**, then select the contact property in the system interface. The form displays the selected value and the contact's display name. Canceling retains the previous value.

```sh
bazel run --config=android //examples/mobile-contacts:android_app
bazel run --config=ios-sim //examples/mobile-contacts:ios_app
```

The Android UI test uses a separate seeder APK on a dedicated emulator. The seeder gets its own Contacts permissions. The test initializes the system Contacts app before opening either XRack app. The test runs the same XRack form in the standalone APK and in the Kotlin SDK consumer.

For the Swift SDK example, generate a SwiftPM consumer with a locally built SDK.

```sh
python3 bindings/mobile/verification/make_ios_consumer.py \
  --contact-picker --local-package /path/to/XRackMobile --version 0.13.0 \
  --out /tmp/xrack-contact-picker
```

Open `XRackConsumer.xcodeproj` and run the app. The UI tests create a synthetic contact using the simulator's Contacts app, then exercise property selection and cancellation in the SDK consumer. To run the standalone UI test in the same suite, install the standalone XRack Contacts app on that simulator first.
