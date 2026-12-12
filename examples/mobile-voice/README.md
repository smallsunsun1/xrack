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

After starting the microphone, tap **Start local loopback** to play the captured audio. Loopback starts off the UI thread. **Playing PCM** confirms that the output device consumed samples. Tap **Stop local loopback** to turn off playback and keep the microphone running. **Stop microphone** or backgrounding ends both streams. Use headphones when testing on a device.

If an interruption or an output disconnect ends playback, the example shows **Playback interrupted** and enables **Start local loopback** again. When the microphone stays available, **Receiving PCM** remains visible. Restarting creates a new playback worker and sends only new audio. The Android focus request and the iOS session observer work with `--config=mobile-voice` alone. See [voice playback results](../../docs/mobile-sdk.md#play-voice-frames) for how a client should handle each frame.

Scroll to **Voice note** and tap **Record note**. Tap **Stop recording** or leave the foreground to finish the WAV file. **Play note** streams the completed WAV using `MediaPlayer`, and **Export WAV** opens the system file picker. The example records up to five minutes at 48 kHz, mono, 16-bit PCM. File playback uses `--config=mobile-media`. Microphone capture and WAV export are also available with `--config=mobile-voice`. [Rust recording API](../../docs/desktop.md#record-voice-notes-on-mobile) · [Kotlin and Swift APIs](../../docs/mobile-sdk.md#record-voice-notes)

```sh
bazel test --config=ios-sim --config=mobile-media \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone Duo" \
  --@rules_apple//apple/build_settings:ios_simulator_version=27.2 \
  //examples/mobile-voice:ios_note_ui_test
```

### Test PCM interruption and restart

On a dedicated Android emulator, use the SDK consumer's virtual audio mode. Substitute your emulator serial in the last command.

```sh
bazel build --config=android --config=mobile-sdk --config=mobile-voice \
  --repo_env=CARGO_BAZEL_ISOLATED=false //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false \
  //bindings/mobile/consumer:embedded_android_ui_test \
  --test_arg=--serial=emulator-5596 --test_arg="--apk=$apk" --test_arg=--voice-pcm
```

This test delivers the unplug notification to the registered receiver, requests competing audio focus, restarts playback, and checks the background transition. For the iOS SDK, generate a consumer with `bindings/mobile/verification/make_ios_consumer.py --voice-capture` and run `VoiceCaptureUITests.testVoiceOutputStopsOnInterruptionAndDisconnectUntilExplicitRestart` on a simulator with microphone permission granted to the test app. Both tests use virtual PCM devices.

For foreground and background recording, playback, and WAV export, build with `--config=mobile-media` and run the Android SDK UI suite with `--voice-capture`. Pass `--voice-note-standalone-apk` with the path to the example APK to check the same flow in the Rust host.
