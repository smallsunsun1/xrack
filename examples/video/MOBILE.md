# MediaPlayer on mobile

[MobileVideo](mobile.xr) plays the bundled H.264/AAC MP4 with `MediaPlayer`. Drag the seek slider while paused or adjust the slider bound to `volume`. Backgrounding pauses playback. Choose **Play video** to resume from the same position.

Choose **HTTPS sample** for Apple’s [Bip Bop HLS stream](https://developer.apple.com/streaming/examples/) or enter your own **Media URL**. Live streams show the seekable window and **Go live**. HTTPS verifies the host name and certificate chain through Security.framework on iOS and the default TrustManager on Android. Android network playback requires `android.permission.INTERNET`.

Build from the repository root with `--config=mobile-media`. Bazel links FFmpeg decoders and miniaudio output into the app or embedded SDK. The standalone app reads the MP4 from its cache. The embedded example loads it from `XRackResources.bundle` beside `ui.mlir`.

## Android

```sh
bazel build --config=android --config=mobile-sdk --config=mobile-media \
  --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/video:android_video //tests/mobile:android_sdk_consumer
apk="$(cd bazel-bin/examples/video && pwd -P)/android_video.apk"
sdk_apk="$(cd bazel-bin/tests/mobile && pwd -P)/android_sdk_consumer.apk"
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/video:android_mobile_video_test --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk" --test_arg="--embedded-apk=$sdk_apk"
```

Start `dev.xrack.mobile_video/dev.xrack.platform.XRackActivity` after installation. To launch the SDK example, pass `--ez xrack-media-player true` when starting `dev.xrack.sdk.consumer/.EmbeddedActivity`.

Add `--test_arg=--https` to the device test to cover HTTPS HLS in both hosts.

## iOS

```sh
bazel run --config=ios-sim --config=mobile-sdk --config=mobile-media \
  --repo_env=CARGO_BAZEL_ISOLATED=false //examples/video:ios_video \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

Build `//bindings/sdk:XRackMobileCore` with `--config=mobile-media`. Follow the [mobile SDK guide](../../docs/mobile-sdk.md) to create a local Swift package, generate the external project and install the standalone sample on the same simulator.

```sh
python3 tests/mobile/ios/make_ios_consumer.py --media-player \
  --out /tmp/xrack-video-consumer --local-package /path/to/XRackMobile --version X.Y.Z
```

Run `MediaPlayerUITests` in the `XRackConsumer` scheme for both hosts. For manual SDK testing, pass `--media-player` at launch.

## Audio focus and interruptions

Build the Android focus probe and pass `--test_arg=--focus-apk=/absolute/path/focus_probe.apk` to `android_mobile_video_test`. The probe requests focus via a background broadcast while the player stays in the foreground. Verify that losing focus pauses playback and the next user action resumes it.

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/video:focus_probe
```

The iOS consumer can simulate `AVAudioSession` interruption notifications with `--audio-interruption`. Run `MediaPlayerUITests/testAudioInterruptionPausesEmbeddedPlayer` to verify pause and manual resume.

Add `--test_arg=--audio-route` to `android_mobile_video_test` on a dedicated emulator. Disconnecting headphones should pause both hosts until the user chooses **Play video**. On iOS, `MediaPlayerUITests/testRemovingAnAudioOutputPausesEmbeddedPlayer` verifies that removing an output pauses playback while adding a device or retaining an output keeps it running.

If the emulator image does not report wired headphones to AudioService, pass `--test_arg=--audio-route-fixture` to exercise the same SDK receiver and check pause and manual resume.

## Live playback, DVR and quality switching

On a Mac, run the live generator with FFmpeg built with `libx264`. It serves 120 kbps and 480 kbps variants and updates the replay window every second.

```sh
python3 examples/video/live_server.py
bazel run //bazel:adb -- -s emulator-5570 reverse tcp:8785 tcp:8785
```

Use the ADB mapping above on Android. The iOS simulator connects directly. Choose **Local live** and **Go live**. Check the bitrate, delay and seek window. Drag back in time and choose **Go live** to return to the live edge. Allow one segment of movement while the playlist advances.

After playback reaches 480 kbps, choose **Simulate weak network** to cap buffer input at 180 kbps. Confirm the player drops to 120 kbps. Choose **Restore network** and watch it upgrade as the buffer recovers. Use `--test_arg=--live` on Android and `MediaLiveUITests` on iOS to verify both changes, seeking and return to live.

## Verify certificate rejection

Create a local test certificate with the correct `127.0.0.1` SAN and serve a playable HLS stream. Leave the self-signed certificate untrusted on the test device.

```sh
test_tls_dir="$(mktemp -d)"
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=127.0.0.1 \
  -addext subjectAltName=IP:127.0.0.1 -keyout "$test_tls_dir/key.pem" \
  -out "$test_tls_dir/cert.pem"
python3 examples/video/tls_test_server.py \
  --cert "$test_tls_dir/cert.pem" --key "$test_tls_dir/key.pem"
```

Run `MediaHttpsUITests` on the iOS simulator to cover trusted HLS and certificate rejection. On Android, map the port with `bazel run //bazel:adb -- -s emulator-5570 reverse tcp:9447 tcp:9447`. Add `--test_arg=--untrusted-url=https://127.0.0.1:9447/untrusted.m3u8` to the device test. Confirm the server logs a rejected TLS handshake.
