# SoundEffect on mobile

The standalone Rust app and embedded SDK share [SoundDemo](sound_effect.xr). Play the preloaded confirmation sound, then try looping, muting and stopping playback. Bazel links miniaudio for decoding and output on Android and iOS. Preloading converts up to one second of audio in memory. The first play opens the output device. Longer local WAVs stream from a worker, so keep the source file available during playback.

The standalone app embeds the WAV with `include_bytes!` and prepares a readable copy in the application cache. The SDK includes it in the runtime resource bundle when compiling the UI. Keep `XRackResources.bundle` beside `ui.mlir`. On iOS the host chooses the audio session category and route.

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/sound_effect:android_mobile //tests/mobile:android_sdk_consumer
apk="$(cd bazel-bin/examples/sound_effect && pwd -P)/android_mobile.apk"
sdk_apk="$(cd bazel-bin/tests/mobile && pwd -P)/android_sdk_consumer.apk"
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/sound_effect:android_mobile_sound_test --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk" --test_arg="--embedded-apk=$sdk_apk"
```

After installation, start `dev.xrack.mobile_sound/dev.xrack.platform.XRackActivity` or pass `--ez xrack-sound-effect true` to the SDK sample’s `.EmbeddedActivity`. The device test covers looping, explicit stop and stopping on backgrounding.

## iOS

```sh
bazel run --config=ios-sim //examples/sound_effect:ios_mobile \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

Generate an Xcode consumer project with the matching local SDK and install the standalone app on the same simulator.

```sh
python3 tests/mobile/ios/make_ios_consumer.py --sound-effect \
  --out /tmp/xrack-sound-consumer --local-package /path/to/XRackMobile --version X.Y.Z
```

Run `SoundEffectUITests` in the `XRackConsumer` scheme to exercise both hosts. Use `--sound-effect` when launching the consumer manually.

`SoundEffectUITests/testAudioInterruptionStopsLoopingEffect` simulates an iOS audio interruption and its end. Verify the loop stops and resumes only after a new user action.
