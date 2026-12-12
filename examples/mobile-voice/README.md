# Mobile voice input and voice notes

Click **Start microphone** and grant permission to see the PCM frame count and peak input level. **Stop microphone** and leaving the foreground both stop capture. PCM is held in memory to calculate levels.

```sh
bazel build --config=android --config=mobile-media --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-voice:android_app
apk="$(cd bazel-bin/examples/mobile-voice && pwd -P)/android_app.apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- install -r "$apk"
```

```sh
bazel run --config=ios-sim --config=mobile-media --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-voice:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

`VoiceCapture` uses the current system input route and returns mono 48 kHz `f32` PCM. Each `recv().await` returns 10 ms of audio. Check `VoiceFrame::sequence` for dropped frames. [Voice API](../../docs/desktop.md#移动端语音输入)

`//examples/mobile-voice:parity_test` compares buttons, state, and levels in AOT and the interpreter. Audio tests with a virtual device do not open the microphone. Use `//crates/xrack-media:mobile_voice_test` on the host, `//crates/xrack-media:voice_input_ios_test` on an iOS simulator, or `//crates/xrack-media:voice_input_android_probe` built with `--config=android` on Android.

After starting the microphone, click **Start local loopback** to play the captured audio. Loopback starts off the UI thread. **Playing PCM** confirms that the output device consumed samples. Stopping or backgrounding ends capture and playback. Use headphones when testing on a device.

Scroll to **Voice note** and tap **Record note**. Tap **Stop recording** or leave the foreground to finish the WAV file. **Play note** streams the completed WAV using `MediaPlayer`, and **Export WAV** opens the system file picker. The example records up to five minutes at 48 kHz, mono, 16-bit PCM. File playback uses `--config=mobile-media`. Microphone capture and WAV export are also available with `--config=mobile-voice`. [Rust recording API](../../docs/desktop.md#record-voice-notes-on-mobile) · [Kotlin and Swift APIs](../../docs/mobile-sdk.md#record-voice-notes)

```sh
bazel test --config=ios-sim --config=mobile-media \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone Duo" \
  --@rules_apple//apple/build_settings:ios_simulator_version=27.2 \
  //examples/mobile-voice:ios_note_ui_test
```

The Android SDK UI suite accepts `--voice-capture` for foreground and background recording, playback, and WAV export. Pass `--voice-note-standalone-apk` with the path to the example APK to check the same flow in the Rust host.
