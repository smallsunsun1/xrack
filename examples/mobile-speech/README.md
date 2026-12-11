# Read aloud on Android and iOS

Enter text and a BCP 47 voice language such as `en-US` or `zh-CN`. **Read aloud** starts the device's speech engine. **Stop** interrupts playback. The status shows when playback finishes or stops, or why the engine could not speak. Leave the language field empty to use the system default.

```sh
bazel run --config=android //examples/mobile-speech:android_app
bazel run --config=ios-sim //examples/mobile-speech:ios_app
bazel test //examples/mobile-speech:parity_test
```

The Rust host awaits `Desktop::speak_text(&text, options)` and uses `Desktop::stop_speech()` to interrupt the active request. Replacing or stopping a request returns `SpeechOutcome::Stopped`. Dropping a pending Rust future cancels its own utterance. The standalone host stops speech when the application goes to the background.

The app uses the device's installed speech engine and voices. A plain Android emulator may lack an engine. The manual `android_test_speech_engine` APK is only a test fixture that plays deterministic tones through Android's speech service. It is built separately from the app and the mobile SDK. The iOS simulator can run `//examples/mobile-speech:ios_ui_test` with a system English voice installed.

Run the Android regression with an emulator and the Bazel-built test engine and demo APKs. Pass only the test engine APK to exercise the Kotlin SDK independently.

```sh
bazel test //examples/mobile-speech:android_ui_test \
  --test_arg=--serial=emulator-5570 \
  --test_arg=--engine-apk=/absolute/path/to/android_test_speech_engine.apk \
  --test_arg=--app-apk=/absolute/path/to/android_app.apk
```
