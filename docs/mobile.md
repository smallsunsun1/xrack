# Build mobile apps with XRack

Existing Kotlin and Swift apps can use the [XRack mobile SDK](mobile-sdk.md). This guide covers building standalone apps for both platforms from the same Rust and `.xr` sources.

## Create a standalone app

Run the generator in the XRack checkout. It creates a separate Bazel project with a Rust entry point, a `.xr` file, launcher artwork and a `main.xrtest` regression scenario.

```sh
bazel run //tools:new_mobile_app -- ../my-xrack-app \
  --template profile --name "Pocket ID" --app-id com.example.profile \
  --version 1.0.0 --build-number 1 \
  --icon bazel/mobile/launcher.svg --icon-background '#1C1C40'
cd ../my-xrack-app
bazel test //:app_test
bazel run //:android
```

On macOS with Xcode, use the same project to launch an installed iOS simulator.

```sh
bazel run //:ios -- --list
bazel run //:ios -- --device "iPhone 16 Pro" --runtime 18.2
```

The generator accepts just a directory for the default counter. Choose a starting point with `--template`.

| Template | Included behavior | What the generated test checks |
| --- | --- | --- |
| `counter` | Tap counter, reset and system colors | Rotate without losing state and keep both buttons accessible |
| `game` | Switchyard with editable stages, a 2D map, a 3D view and keyboard, touch or gamepad input | Mobile safe areas, rotation, movement, blocked tiles, pickups, level progression and restart |
| `profile` | Edit a local display name, save and retry, confirm discarding changes | Keyboard and safe areas, rotation, foreground return, navigation guards and unsaved text |
| `permissions` | Check camera and microphone access, request access on tap and open Settings | Initial labels, touch targets, status checks and foreground return |
| `media` | [Mobile video player](../examples/video/MOBILE.md) with a local MP4 | Enter a URL, simulate the keyboard and switch sources |

The older `--media` option selects `--template media`. Use `--config=android-x86_64` for an x86_64 emulator. Bazel supplies the Android SDK, NDK, JDK and LLVM toolchain.

### Export a game to a standalone mobile project

Use a trusted, self-contained XRack game with an exported Window and a version 1 `.xrtest` scenario. The generator uses the compiler to discover dependencies, validates the staged copy with restricted inputs and runs the scenario with the interpreter. It publishes the new directory only after all steps pass. The project uses the existing Android and iOS hosts and Rust AOT build rules.

```sh
# Start from the two-level Switchyard game in this checkout.
bazel run //tools:new_mobile_app -- ../PocketGame --template game \
  --name Switchyard --app-id dev.example.switchyard

# Alternatively, package your own entry point and test.
bazel run //tools:new_mobile_app -- ../MyGame --game /path/to/game.xrtest \
  --name "My Game" --app-id dev.example.mygame
```

The scenario directory is the project boundary. Set `source` to a relative `.xr` path and `component` to the exported entry name. Place your imported modules, stage files and other referenced resources inside that directory. Use portable file and directory names. XRack standard modules come from the current checkout. The export includes the compiler's input set under `game/`, a relocated `main.xrtest`, a standard mobile launcher, and a `game-inputs.json` snapshot with file digests and the interpreter result. It does not copy unrelated source trees, saved games or native executables. After adding files update the source or asset lists in BUILD.bazel, or regenerate into a new directory. The workspace uses a local checkout as described below.

```sh
cd ../PocketGame
bazel test //:app_test
bazel build --config=ios-sim //:ios_app
bazel build --config=android //:android_app
bazel build --config=android-universal //:android_app_universal_check
```

For an in-tree test use [the mobile game example](../examples/mobile-game/README.md). The interactive controls keep their state on rotation. A small phone prioritizes the 2D board and controls. A tall phone stacks the two views and a wide screen lays them out side by side. Both views share one game clock, route state and collection logic.

For saved Studio projects, use [Studio mobile player export](game-readiness.md#studio-mobile-player). It embeds the verified content and links trusted Rust modules from the selected distribution. Connected games with an external host still need a mobile entry point from that host. Simulator IPAs run only on a simulator. Follow the device signing instructions below for iPhone or iPad builds.

### Declare mobile capabilities

Choose `--template permissions` to start with a working request flow. It displays authorization status without capturing audio or video. Use a dedicated test device when experimenting with system permissions.

```sh
bazel run //tools:new_mobile_app -- ../access-demo --template permissions \
  --app-id com.example.access --name "Access Demo"
cd ../access-demo
bazel test //:app_test
bazel run //:android
# On a Mac with the simulator runtime installed
bazel run //:ios -- --device "iPhone 16 Pro" --runtime 18.2
```

In a generated project, edit `capabilities.bzl`. Both the Rust AOT and Live UI targets receive `capabilities = CAPABILITIES`. In an existing project, pass the dictionary directly to `xr_mobile_application` or `xr_mobile_live_application`. Changes to packaging require a rebuild and reinstall. The Live app has its own identifier and its own permission grants.

```python
CAPABILITIES = {
    "camera": {
        "en": "Scan the QR code on your ticket.",
        "zh-Hans": "扫描您票面上的二维码。",
    },
    "microphone": "Record a voice note when you tap Record.",
}
```

Use a nonempty explanation of how your app uses each service. A string supplies the fallback. A locale dictionary must include the development region (`en` by default). XRack writes fallback strings to `Info.plist` and emits [localized InfoPlist.strings files](https://developer.apple.com/library/archive/documentation/General/Reference/InfoPlistKeyReference/Articles/AboutInformationPropertyListFiles.html) when translations are present. Untranslated keys use their fallback. Android supplies its own permission dialog wording.

| Capability | Android declaration | iOS declaration |
| --- | --- | --- |
| `camera` | `CAMERA` for in-app capture or barcode scanning | `NSCameraUsageDescription` |
| `system-camera` | Delegate capture to the system camera app | `NSCameraUsageDescription` |
| `microphone` | `RECORD_AUDIO` | `NSMicrophoneUsageDescription` |
| `system-video-audio` | Let the system camera app handle audio | `NSMicrophoneUsageDescription` |
| `location` | Foreground `ACCESS_COARSE_LOCATION` | When-in-use description and reduced accuracy by default |
| `precise-location` | Foreground coarse and fine location | `NSLocationWhenInUseUsageDescription` |
| `photos-add` | `WRITE_EXTERNAL_STORAGE` through API 28 only | `NSPhotoLibraryAddUsageDescription` |
| `device-authentication` | `USE_BIOMETRIC` | `NSFaceIDUsageDescription` |
| `motion` | No additional permission | `NSMotionUsageDescription` |
| `internet`, `network-state` | `INTERNET`, `ACCESS_NETWORK_STATE` respectively | No additional usage string |
| `notifications` | `POST_NOTIFICATIONS` | No additional usage string |
| `restore-notifications` | `RECEIVE_BOOT_COMPLETED` and a private boot receiver | No additional usage string |
| `session-state` | No additional permission | `NSUserActivityTypes` includes `dev.xrack.session-state` |

Use `True` for the switches in the last four rows and omit unused keys. Enable `notifications` before adding `restore-notifications`. For video capture through the system camera, combine `system-camera` and `system-video-audio`. If the app also accesses a device directly, use the corresponding `camera` or `microphone` key with an explanation covering both uses. Choose one location setting and handle approximate fixes even when precise access is requested. [Android camera intents](https://developer.android.com/media/camera/camera-intents) · [Android location access](https://developer.android.com/training/location/permissions)

Camera, microphone and location hardware are declared [optional on Android](https://developer.android.com/guide/topics/manifest/uses-feature-element). Handle unavailable devices and denied access in application code. Declaring a capability never opens a prompt. Request permission from a user action and use `window.observe_permission(...)` to refresh when the user returns from Settings. See the [Rust example](../examples/mobile-permissions/app.rs) and [device tests](../examples/mobile-permissions/README.md).

### Restore open pages and drafts

Add `capabilities = {"session-state": True}` to the AOT and Live targets. This configures the UIKit scene activity. Android already provides a saved-state channel. If a custom iOS plist declares its own activity types, include `dev.xrack.session-state` there and omit the capability to avoid competing declarations.

Register `desktop.on_session_state(save, restore)` in setup, before opening the window. The closures run on the UI thread. Capture weak component handles. Return `Ok(Some(bytes))` for a small versioned snapshot or `Ok(None)` to skip the save. The runtime accepts at most 64 KiB. Keep documents and durable drafts in application storage. The OS may start the app without a snapshot.

Both generated Rust hosts expose `page.stack_snapshot("navigation")` and `page.navigate_stack("navigation", action)` for a named `StackView`. Read the route IDs and arguments from one snapshot. After validating the saved data, pass the path and arguments together to `StackNavigation::ResetToWithArguments(&routes, &args)`. Restoration precedes delivery of a new launch link. A missing stack returns `None` on read and `false` for a command. Navigation also returns `false` for an unchanged path or a refused command.

The [Orders session](../examples/mobile-quick-actions/session.rs) pairs each order ID with its draft. It retains a covered editor during a Live update and restores both editors after process recreation. See the [device test](../examples/mobile-quick-actions/README.md#test-both-installed-versions) and the [archive example](../examples/mobile-session/README.md) for restoring scroll position.

### Open a page from a link

Declare routes once in *BUILD.bazel*. Put the map at the top level and pass `deep_links = ROUTES` to both `xr_mobile_application` and `xr_mobile_live_application`.

```python
ROUTES = {
    "Inbox": "dev.example.shop://inbox",
    "Order": "dev.example.shop://orders/{id}",
}
```

Bazel registers the schemes with iOS and adds a separate Android intent filter for each destination. The two rules generate independent Rust crates named `app_links`. For an app named `app`, a host test can depend on `:app_links`. The Live target suffixes each private scheme with `.live`, so you can install both apps and test either one. Rebuild and reinstall after changing routes.

```rust
// In setup, after creating the page and before returning to the event loop.
let weak = page.as_weak();
desktop.on_open_url(move |url| {
    let (Some(link), Some(mut page)) = (app_links::parse(url), weak.upgrade()) else {
        return;
    };
    match link.route {
        app_links::Route::Inbox => page.invoke_visit(String::new(), "All orders".into()),
        app_links::Route::Order { id } => {
            let Ok(number) = id.parse::<std::num::NonZeroU64>() else { return };
            page.invoke_visit(number.to_string(), format!("Order {number}"));
        }
    }
})?;
```

The [Orders example](../examples/mobile-quick-actions/README.md) defines `visit(id, title)` in the UI. It passes the validated ID to `navigation.push("order", id)` or `navigation.replace("order", id)`. Each page reads its own [navigation argument](controls.md#page-arguments). The delivery count changes only after the guard accepts the order.

Use `app_links::Route::Order { id: "42".into() }.url(&[("note", "quick review")])` to produce an encoded link for a shortcut. The example also reads `link.query.get("note")`. A cold launch, an already running app and a launcher shortcut use the same callback. If session restoration is enabled, the startup handler runs after restoration.

- Use a lowercase scheme and host, a Rust variant name and whole path segments such as `{id}`. The generator rejects ambiguous patterns. Declare query parameters in application code and keep them out of the pattern.
- The matcher checks the exact scheme, host and path shape. Path captures are UTF-8 strings. It decodes escapes once, preserves `+` in paths and treats `+` in queries as a space. Invalid escapes, invalid UTF-8, path separators inside captures, dot segments, fragments and duplicate query keys return `None`.
- An OS registration may match a wider range of links. Always handle an unmatched link, validate application values and check that the current user can access the requested data. For sign-in, give the original callback URL to [BrowserAuthorization](../examples/mobile-browser-auth/README.md) to verify the redirect and state.
- `deep_links` needs the generated Android manifest. A custom `ios_infoplists` can supply other keys. Keep `CFBundleURLTypes` in a single source.

#### HTTPS links and website files

For the distribution build, declare HTTPS destinations and the public signing identifiers of the apps you intend to associate with the site. Use private schemes with the same route names for Live. See the [two-domain test fixture](../examples/mobile-quick-actions/BUILD.bazel).

```python
# Arguments to xr_mobile_application(name = "app", ...)
deep_links = {
    "Inbox": "https://shop.example.org/inbox",
    "Order": "https://shop.example.org/orders/{id}",
},
link_associations = {
    "android_sha256": [APP_SIGNING_CERT_SHA256],
    "ios_app_id_prefix": APP_ID_PREFIX,
},
```

Supply either or both platform identifiers. Set `APP_SIGNING_CERT_SHA256` to the colon-separated fingerprint of the certificate that signs the installed app. When using Play App Signing, use the app signing certificate. Set `APP_ID_PREFIX` to the ten-character prefix of the signed Apple application identifier. Build `bazel build //:app_link_associations` and inspect `bazel-bin/app_link_associations/<host>/.well-known/`.

1. Review and merge the generated entries with any associations already served by each domain. Serve `assetlinks.json` and `apple-app-site-association` as JSON over HTTPS at the corresponding paths. [Android website associations](https://developer.android.com/training/app-links/configure-assetlinks) · [Apple app IDs and URL components](https://developer.apple.com/documentation/bundleresources/applinks/details-swift.dictionary)
2. Android receives `autoVerify` filters for both web schemes. The generated parser accepts only the declared HTTPS origin. [Android App Links](https://developer.android.com/training/app-links/add-applinks)
3. Enable Associated Domains in the iOS provisioning profile. XRack generates the device entitlement for each declared domain. When you supply your own `ios_options["entitlements"]`, include those `applinks:<host>` entries in that file. [Apple associated domains](https://developer.apple.com/documentation/xcode/supporting-associated-domains)
4. Verify the signed apps on devices against the deployed sites. Generating these files performs no upload or domain verification.

### Run on a device and update on save

Run these commands in the generated project. The runners execute on the host, select the build configuration and install the package reported by that specific Bazel invocation. Keep the project's Bazel launcher on PATH. Android uses the [pinned SDK's ADB](https://developer.android.com/tools/adb) and AAPT2. iOS uses Xcode's simulator tools.

```sh
bazel run //:android -- --list
bazel run //:android -- --device emulator-5554 --watch --screenshot .tools/android.png
bazel run //:ios -- --device "iPhone 16 Pro" --runtime 18.2 --watch --screenshot .tools/ios.png
```

- **Android** accepts a serial from the list. With one online emulator or USB device, omit `--device`. The runner selects arm64 or x86_64 from the device's supported ABI order, reads the launcher activity from the signed APK and installs over the previous build. If signatures conflict, it reports the installation failure and leaves the installed data alone.
- **iOS Simulator** accepts a UDID or an exact name, with optional `--runtime`. The runner prefers a single booted simulator and can boot a uniquely selected one. When multiple devices match, specify the UDID. Add `--headless` to keep the simulator window closed. The runner verifies the installed executable against the built IPA, even if successive builds have identical sizes and timestamps.
- **Watch** merges consecutive saves, rebuilds the target and restarts the app after successful changes. A compiler error leaves the previous app running. A change during compilation supersedes that build. If the resulting package is unchanged, the watcher skips installation. Saved files persist across updates. Unsaved, in-memory state needs [session restoration](../examples/mobile-session/README.md). Ctrl+C stops the watcher.
- **Inputs** default to the app target's package directory and descendants. For shared source or asset directories outside that package, repeat `--watch-path ../shared` as needed. Relaunch the runner after changing the runner itself. Bazel outputs, the generated tool cache, editor metadata and the configured screenshot are ignored.
- **First frame** on Android and iOS Simulator means the host has submitted a surface frame for this launch. The observed time includes launch and polling overhead. The optional PNG captures the device display after a short settling delay. It can include the status bar, keyboard and overlays. Use UI assertions to check application-specific loading states or animations.

In a generated workspace, open **Terminal → Run Task** in VS Code. Select **XRack Android** or **XRack iOS** and the **List devices**, **Run**, **Watch** or **Live UI** task. Leave the device prompt empty for automatic selection. Both watch modes send compiler file and line diagnostics to the Problems panel.

For a checkout example, pass its exact application label to the shared runner. In an existing external project, prefix the launcher label with `@xrack`. Build flags for the nested app build go after the separator as `--bazel-arg=...`.

```sh
bazel run //bazel:run_android -- //examples/counter:android_counter --watch
bazel run //bazel:run_ios -- //examples/counter:ios_counter --device "$udid" --headless
```

For an iPhone or iPad, configure a signing identity in Xcode and use a matching development provisioning profile. The physical-device runner uses `devicectl` to install and launch the signed build. First-frame confirmation and screenshots in the Apple runner are simulator features.

```sh
bazel run //:ios -- --physical --list
bazel run //:ios -- --physical --device "$device" \
  --bazel-arg=--//:provisioning_profile=//:MyApp.mobileprovision
```

### Live UI on Android and iOS Simulator

Generate a profile project with the command above. In that project, start one of these commands. You can run both in separate terminals.

```sh
bazel run //:android -- --live --device emulator-5554
bazel run //:ios -- --live --device "iPhone 16 Pro" --runtime 18.2
```

Open **Edit profile**, type a draft and leave the keyboard up. In `main.xr`, change the Save button's text to `"Apply"` and save. Continue typing and press **Apply**. The existing Rust callback saves the complete draft. To see error recovery, refer to an unknown property, save, then fix the property. The old form stays available throughout. Ctrl+C stops watching.

| Mode | What runs | When you save |
| --- | --- | --- |
| Default | Rust AOT | Run the command again to rebuild and install |
| `--watch` | Rust AOT | Rebuild, reinstall and restart when the package changes |
| `--live` | Compiled Rust host and an interpreted window | Rebuild the UI bundle on the workstation and apply compatible changes inside the running app. Host or build-file changes trigger an app build. |

The live app uses a separate identifier ending in `.live`, with its own private data. The first build links the interpreter and target-native MLIR. Subsequent UI saves only request the host's `//:app_live_bundle` Bazel target. Declare imported files and assets under the entry directory in `_UI_SOURCES` and `_UI_ASSETS` in `BUILD.bazel`. The AOT build, UI test and live bundle share these declarations.

Runtime bundles keep source locations relative to the bundle root, including imported files and their original line and column numbers. Rebuilding identical inputs in a fresh staging directory produces the same archive, so the runner can skip sending it and leave the running UI untouched. Standalone `xrackc --emit mlir` keeps the original source paths.

The runner transfers a compiled module and declared resources through Android's debuggable app sandbox or the iOS Simulator app container. The app accepts a complete generation on its UI thread and acknowledges it after validation and rendering the candidate scene. This acknowledgement measures application acceptance. It does not measure display presentation. No network listener or device-side `xrackc` is needed.

Live updates retain Rust callbacks, explicitly assigned writable public root properties, compatible named navigation paths and focus on an unambiguous named text editor. Bind drafts to a writable root property for preservation. A deleted route falls back to the new initial page. Repeated editors, uncommitted IME text, arbitrary private state and pointer captures have no continuity guarantee. A failed update leaves the current UI active.

#### Share state across pages

The [profile template](../templates/mobile/profile.xr.in) defines an exported `ProfileTheme` global. The summary and editor use the same palette. The window follows the system theme by default. A Rust host can override the scheme through the same accessor in AOT and Live builds.

```rust
let mut theme = page.global_ProfileTheme();
theme.set_scheme(xrack_runtime::ColorScheme::Dark);
// Follow the device again.
theme.set_scheme(xrack_runtime::ColorScheme::System);
```

Keep the generated global handle or use `theme.as_weak()` in an asynchronous callback. Live resolves that handle against the most recently accepted UI. Explicit values, callback registrations and signal connections survive compatible edits. Changing a color formula updates both pages. Untouched properties pick up new defaults. Each window gets a separate set of globals.

Closing a window releases its watcher. A strong global handle can still access its sibling globals. Use [session restoration](#restore-open-pages-and-drafts) for data that must survive process termination.

#### Which edits can reload in place?

The generated Rust host checks the component it opened and every exported global accessible through its Rust API. The same check runs when restarting from the last accepted bundle.

AOT and Live expose the same Rust types for built-in values such as `LayoutDirection`, `ColorScheme`, `KeyboardCapitalization`, `InputPurpose`, `ReturnKey` and `Image`. For example, `out property <LayoutDirection> system-direction <- System.layout-direction();` produces `get_system_direction()` in both modes. The [type fixture](../tests/mobile/fixtures/live_types.xr) and [Rust tests](../tests/mobile/live_types_test.rs) exercise property setters, records, callbacks, signals, local images and appearance changes after reload.

| Edit | Result |
| --- | --- |
| Add an input, output or in-out property | The UI can use it immediately. Rebuild before calling its new Rust accessors. |
| Remove or retype a property added since the last host build | The new declaration determines its state. Compatible explicit values on other properties survive. |
| Edit another exported component | The open component keeps running if its own contract still matches. |
| Add a global | The UI can use it immediately. Rebuild for its Rust accessor. |
| Remove a compiled global or break its public interface | Live keeps the previous generation and reports the incompatible global or member. |
| Change a resettable property to a one-time initializer with `:` | Rebuild the host. Both AOT and Live omit `reset_*` for one-time initializers. |
| Remove or retype a compiled property, change host write access, or change a reachable record or enum | The update is rejected. The diagnostic identifies the member or type. |
| Add, remove or change a callback, function or signal in the open component | Rebuild the host, including any Rust handlers that need updating. |

For example, while the profile editor is open, add `in property <string> save-title: "Apply";` to `App` and bind the Save button with `text <- root.save-title;`. Save, then continue typing. You can remove the new property and restore the button label in the same edit. Restarting a cached Live app keeps the last accepted UI code. Recovering input after a process restart still needs [session restoration](#restore-open-pages-and-drafts) or [durable storage](desktop.md#recovering-edits-across-cold-launches).

Live mode currently targets one root component per process. A live app needs the runner to populate its cache on first use or after cache eviction. Use the default AOT targets for distribution and physical iOS devices. The live target produces no release App Bundle.

To run the checked-in fixture from XRack, use the same runner with the explicit development target.

```sh
bazel run //bazel:run_android -- //tools:android_profile_live --live --device "$serial"
bazel run //bazel:run_ios -- //tools:ios_profile_live --live --device "$udid" --headless
```

The fixture watches `templates/mobile/profile.xr.in`. For an existing project, see the [generated BUILD file](../templates/mobile/BUILD.bazel.in) and the [Rust entry point](../templates/mobile/profile.rs.in) for the development-only initialization and shared Rust callbacks.

For regression testing, use a dedicated emulator or simulator. These checks install the development package, reject an incompatible interface, change the active form twice, continue typing and check the original callback with the same process ID. They also change and delete the test profile from outside the editor, check both conflict actions and read back the final file. Finally they reject a breaking change, restart the app from its accepted bundle, verify a new process ID and remove the extra property without another restart. Use the [Simulator input driver](../examples/ios/guide.md) for the iOS test.

```sh
bazel test //tools:profile_flow_test //tools:mobile_live_test //bazel:mobile_runner_test

bazel build --config=android //tools:android_profile_live
apk="$(cd bazel-bin && pwd -P)/tools/android_profile_live.apk"
bazel test --nocache_test_results //tools:mobile_live_device_test \
  --test_arg="--package=$apk" --test_arg="--serial=$serial"

bazel build --config=ios-sim //tools:ios_profile_live
ipa="$(cd bazel-bin && pwd -P)/tools/ios_profile_live.ipa"
bazel test --nocache_test_results //tools:mobile_live_device_test \
  --test_arg="--package=$ipa" --test_arg="--udid=$udid" \
  --test_arg="--idb-python=$idb_python" --test_arg="--idb-companion=$idb_companion"
```

### Local tool cache

The Bazel generator builds the host compiler in the XRack checkout and copies it to the ignored `.xrack-tools/xrackc`. Both `app_ui` and `app_test` use it. A clean checkout without this file builds the compiler from source. To skip copying the compiler, run `python3 tools/mobile/new_mobile_app.py ../my-xrack-app --template profile` instead. The Python entry point also accepts `--compiler /path/to/xrackc`. After switching hosts or upgrading XRack, replace the local binary with one from the matching checkout or remove it to restore source builds.

The same ignored directory holds the portable audio declarations generated by Bazel and a copy of `audio_device.h`. The [mobile audio repository](../bazel/mobile_audio.bzl) watches both files and checks the header against XRack. If the cached files are missing or the header changes, the app runs `rules_rust_bindgen` with the configured LLVM toolchain. The media template still builds its separate video dependencies.

For live builds, the [MLIR binding cache](../bazel/mobile_mlir.bzl) reuses the generated Rust C declarations only when the C API header, binding rule and pinned LLVM version still match. A missing or stale cache restores the normal Bazel bindgen path. The target's native libraries are always built for its own architecture.

In the profile app, open **Edit profile**, type a name and turn the phone sideways with the keyboard visible. **Back** should offer to keep editing or discard the changes. After **Save**, wait for **Profile saved**, then relaunch to check local storage. The UI tests exercise the component in isolation. Reading and writing the file happens in the Rust host and requires a running app. See [mobile UI tests](testing/README.md#mobile-window-scenarios).

If another editor changes the saved name during an edit, the template keeps the local draft and shows the current device value. **Use device** adopts the displayed value without writing. **Keep mine** saves only if that displayed version still matches. A second change prompts again. If the other editor deleted the profile, the same actions let the user accept the deletion or recreate the name. See [conditional saves](desktop.md#recovering-edits-across-cold-launches) and [Kotlin and Swift examples](mobile-sdk.md#resolve-concurrent-edits).

### Exercise a generated form

Build the profile packages in the generated project and record their absolute paths before switching to the XRack checkout.

```sh
bazel build --config=android //:android_app
apk="$(cd bazel-bin && pwd -P)/android_app.apk"
bazel build --config=ios-sim //:ios_app
ipa="$(cd bazel-bin && pwd -P)/ios_app.ipa"
```

To test an actual generated profile build, use a dedicated emulator or simulator with no existing installation. Run these targets from the XRack checkout using absolute artifact paths. Pass the same app ID used at generation time for Android. The iOS test uses the [Simulator input driver](../examples/ios/guide.md) with fb-idb.

```sh
bazel test --nocache_test_results //tools:android_profile_test \
  --test_arg=--apk="$apk" --test_arg=--serial="$serial" \
  --test_arg=--app-id=com.example.profile
bazel test --nocache_test_results //tools:ios_profile_test \
  --test_arg=--ipa="$ipa" --test_arg=--udid="$udid" \
  --test_arg=--idb-python="$idb_python" --test_arg=--idb-companion="$idb_companion"
```

The generated [MODULE.bazel](../templates/mobile/MODULE.bazel.in) refers to the XRack checkout with `local_path_override`. Update that path if you move the checkout. Declare app-specific Rust dependencies in the generated module using a distinct crate repository name, such as `app_crates`, and add the labels to `xr_mobile_application`'s `deps`.

### Check a standalone app before distribution

Run these commands in the generated project. The Android check builds the APK and unsigned App Bundle together. The iOS check links an arm64 executable against the iPhoneOS SDK without requiring a provisioning profile.

```sh
bazel build --config=android-universal //:android_app_universal_check
cat bazel-bin/android_app_universal_check.txt
bazel build --config=ios-device-check //:ios_app_device_binary
```

| Configuration | Target in a generated project | Use |
| --- | --- | --- |
| `android` | `//:android_app` | Fast development builds for arm64 |
| `android-x86_64` | `//:android_app` | x86_64 emulator |
| `android-universal` | `//:android_app` or `//:android_app_bundle` | Both 64-bit Android architectures in one APK or AAB |
| `ios-sim` | `//:ios_app` | Install and run in Simulator |
| `ios-device-check` | `//:ios_app_device_binary` | Verify the device entry point and linked dependencies on macOS |
| `ios-device` | `//:ios_app` | Create a device package using the app's signing settings |

The Android check requires the app's native library in the base module and both architectures for each packaged 64-bit library. It checks the ELF machine type, [16 KB segment and package alignment](https://developer.android.com/guide/practices/page-sizes) and the AAB's alignment setting. For a smaller download, distribute the [Android App Bundle](https://developer.android.com/guide/app-bundle) so Google Play can select the device's libraries.

The iOS check uses the same Rust application and native startup code as the bundle. It leaves signing, provisioning, app resources and installation to the `ios_app` target. When changing the deployment target, also pass the matching `--ios_minimum_os` value to the device check. The scaffold defaults to 18.2.

For a signed build from a generated project, place your own provisioning profile next to `BUILD.bazel` and select it on the command line. Use a profile and signing identity that match your bundle ID. The generated `.gitignore` excludes profiles, certificate exports and Android keystores. [Apple development profiles](https://developer.apple.com/help/account/provisioning-profiles/create-a-development-provisioning-profile/) · [Device builds with rules_apple](https://github.com/bazelbuild/rules_apple/blob/main/doc/tutorials/ios-app.md)

```sh
bazel build --config=ios-device \
  --//:provisioning_profile=//:MyApp.mobileprovision //:ios_app
```

The macro derives these targets from the application's `name`. For example, the in-repository counter uses `//examples/counter:android_counter_universal_check` and `//examples/counter:ios_counter_device_binary`.

### App identity and launcher icons

The shared `--app-id` accepts dot-separated alphanumeric segments starting with a letter, such as `com.example.notes`. You can edit `android_application_id` and `ios_bundle_id` independently in the generated `BUILD.bazel`. The display name, version and build number are app settings. They are independent of the XRack SDK version.

| Generator option | Android | iOS |
| --- | --- | --- |
| `--name` | Application label | `CFBundleDisplayName` |
| `--app-id` | Application ID | Bundle ID |
| `--version` | `versionName` | `CFBundleShortVersionString` |
| `--build-number` | `versionCode` | `CFBundleVersion` |

Supply a PNG or self-contained SVG foreground with a transparent margin. The generator copies the source as `app-icon.svg` or `app-icon.png`. Edit that file and rebuild to change the icon. In an existing application, set `app_icon` to the source label and optionally set `app_icon_background` to a solid `#RRGGBB` color. The rule defaults to white. Omitting both fields leaves the existing native icon configuration alone.

- **Android** uses the same adaptive launcher resource for APK and AAB. Bazel fits the foreground into the central 66 dp of a 108 dp layer and writes the background separately. Keep important details near the center so different launcher masks have room. If you supply `android_manifest`, set `android:icon="@mipmap/xrack_launcher"` on its `<application>` element. [Android adaptive icons](https://developer.android.com/develop/ui/views/launch/icon_design_adaptive)
- **iOS** composites the artwork onto the background and passes a 1024 × 1024 RGB image in an asset catalog to Xcode for iPhone and iPad. To use a custom catalog with additional appearances, pass `ios_options = {"app_icons": glob(["Brand.xcassets/AppIcon.appiconset/**"])}`. The native catalog takes precedence on iOS. [Apple app icon configuration](https://developer.apple.com/documentation/xcode/configuring-your-app-icon)

## Bazel rule usage

`xr_ui_library` compiles the interface. `xr_mobile_application` packages the same Rust entry point as an Android APK, Android App Bundle and iOS app. The following example runs inside the [XRack repository](../examples/counter/BUILD.bazel). For a separate project, use `@xrack//bazel:` in the load statements and a local path for the artwork.

By default Bazel builds `xrackc` from source. To use a matching prebuilt compiler for your build host, place it in the application package, add `exports_files(["xrackc"])` and set `compiler = ":xrackc"` on `xr_ui_library`.

```python
load("//bazel:mobile_app.bzl", "xr_mobile_application")
load("//bazel:xrack.bzl", "xr_ui_library")

xr_ui_library(
    name = "counter_ui",
    src = "counter.xr",
)

xr_mobile_application(
    name = "counter",
    src = "mobile.rs",
    android_application_id = "dev.xrack.counter",
    app_icon = "//bazel:mobile/launcher.svg",
    app_icon_background = "#1C1C40",
    display_name = "XRack Counter",
    ios_bundle_id = "dev.xrack.counter",
    deps = [":counter_ui"],
)
```

```rust
use counter_ui::Counter;
use xrack_platform_winit::Desktop;

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    desktop.open(Counter::new())?;
    Ok(())
}
```

`setup` opens a window and connects application callbacks. Pass additional Rust modules as `srcs`, compile-time inputs as `compile_data` and Rust libraries as `deps`. Declare imported `.xr` files and image resources on `xr_ui_library` using `sources` and `assets`.

Use `Desktop::set_app_shortcuts` to add actions to the launcher icon and receive their routes through `Desktop::on_open_url`. The Orders example runs on Android and iOS with the same Rust and `.xr` sources. [Orders app shortcuts](../examples/mobile-quick-actions/README.md)

Use `DesktopWindow::edit_calendar_event` to open a prefilled appointment or all-day event in the system calendar editor. The calendar example uses the same `.xr` page in the standalone app and the Kotlin and Swift SDK consumers. [Calendar example](../examples/mobile-calendar/README.md)

## Android

The Android configuration targets arm64-v8a by default. The generated manifest sets the minimum API to 26 and the target API to 36.

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/counter:android_counter //examples/counter:android_counter_bundle

apk="$(cd bazel-bin/examples/counter && pwd -P)/android_counter.apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- \
  -s emulator-5570 install -r "$apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- \
  -s emulator-5570 shell am start -W -n dev.xrack.counter/dev.xrack.platform.XRackActivity
```

Replace the emulator serial with the one shown by `bazel run //bazel:adb -- devices`. For release packaging, `android_counter_bundle` produces `android_counter_bundle_unsigned.aab`. Use `bazel run //bazel:bundletool` to generate and install split APKs. [Package and verify Android builds](../examples/android/README.md) · [Android app signing](https://developer.android.com/studio/publish/app-signing)

Default Manifest declaration to start Activity and configuration changes and fill out the generated primary bank `android.app.lib_name`. Independent Rust applies the theme, font size, bold text, layout direction, contrast and animation preferences when running. Custom Manifest is reserved for application `android:supportsRtl="true"`, in Activity `android:configChanges` Retain `uiMode|fontScale|fontWeightAdjustment|locale|layoutDirection`, so that these settings can be updated in the same Activity. [Example of system appearance](../examples/mobile-appearance/README.md)

The [capability declarations](#declare-mobile-capabilities) cover common services. Add other Android permissions to `android_permissions` when using the generated manifest.

If you supply `android_manifest` for custom intent filters or themes, declare Android permissions and receivers there. The rule rejects a second source of Android permissions. Keep the following metadata in `XRackActivity`. Use `android_resources` for additional resources and `android_apk_options` or `android_bundle_options` for the underlying packaging rules.

```xml
<meta-data android:name="android.app.lib_name" android:value="${xrackNativeLibrary}" />
```

## iOS

The generated Info.plist sets [`CFBundleDevelopmentRegion`](https://developer.apple.com/documentation/bundleresources/information-property-list/cfbundledevelopmentregion) to `en`. Use `ios_development_region = "zh-Hans"` in `xr_mobile_application` for a Simplified Chinese fallback. With custom `ios_infoplists`, set the key in the app's plist instead.

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/counter:ios_counter \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

The default package supports iPhone and iPad with iOS 18.2 or later. The rule supplies XRack's UIKit scene configuration, a launch screen, and all four iPad interface orientations for multitasking. Use [capabilities](#declare-mobile-capabilities) for permission descriptions and [deep_links](#open-a-page-from-a-link) for URL schemes. Supply extra app settings through `ios_infoplists`. Include a launch screen and all four iPad orientations in a custom plist when you want your app to participate in Split View. Use `ios_options` for icons, entitlements, or a provisioning profile. [Notification example configuration](../examples/mobile-notifications/BUILD.bazel) · [Apple orientation requirements for multitasking](https://developer.apple.com/documentation/uikit/uiviewcontroller/supportedinterfaceorientations)

Standalone iOS windows use the UIKit rendering view's safe-area insets in logical points. Layout and input follow changes to those insets, including changes made by the host view controller while the window keeps the same size. Reserve application-specific margins with the usual `.xr` padding properties. [UIKit safe-area insets](https://developer.apple.com/documentation/uikit/uiview/safeareainsets)

For a physical device, build with `--config=ios-device`. Provide a provisioning profile through `ios_options` and configure Xcode with a signing identity matching the app’s bundle ID. [Device signing with rules_apple](https://github.com/bazelbuild/rules_apple/blob/main/doc/tutorials/ios-app.md)

The call `Desktop::credential_store()` application can be set `ios_keychain = True` in `xr_mobile_application`. When the signature setting is not provided, the rules provide the application identity of the simulator Keychain according to the Bundle ID. An identity is provided by the application signature configuration after entering `entitlements` or `provisioning_profile`. [Evidentiary Configuration](../examples/mobile-credentials/BUILD.bazel) · [Apple Keychain Access Group](https://developer.apple.com/documentation/security/sharing-access-to-keychain-items-among-a-collection-of-apps)

When supplying a custom Android manifest or iOS plist, set its version fields in that file. The shared `version` and `build_number` fields apply to the generated metadata.

<a name="界面语言"></a>

## App language

Independent Rust applies the application language preferences provided by the default use system. Fluent language packages are negotiated in preference order, and the number format uses the regional rules for the preferred language. Use `MyApp::new_with_locale(desktop.locale_context()?)` to read translations when components are initialised. Select the language in application `Desktop::set_locale` and use `Desktop::follow_system_locale` to restore the system preference. Android can update the language in the current Activity if the list is processed `locale|layoutDirection`. Available `android_locale_config = "@xml/app_locales"` for the default Android Manifest to register an application language and make XML available by `android_resources`. iOS selects the language according to the system and the language preferred by the application of the declaration. [Example of moving language](../examples/mobile-localization/README.md)

## Input methods and accessibility

On a single-line editor, select a [return key](controls.md#mobile-keyboard-actions) independently of the input layout. Use `return-key: send;` to keep typing after submitting a message or `return-key: previous;` to move backward in the form. The [keyboard demo](../examples/mobile-autofill/README.md#keyboard-actions) runs the same component in standalone apps and the native SDKs. Use [`submit-editor`](testing/README.md#mobile-window-scenarios) to check validation and focus on a host machine.

In a standalone Android or iOS window, an accessibility click that moves input focus to a control commits the editor's marked text before the click handler runs. The edit goes through the editor's validation and `edited` callback. XRack checks the clicked control again after the edit, since the callback may have disabled or replaced it. A button with `focus-on-click: false` can act while composition continues. See the [embedded SDK input guide](mobile-sdk.md#input-methods-in-embedded-views) for the SDK fixtures.

On Android 11 and later, the standalone viewport follows the system's animated keyboard insets. Android reports the keyboard in window coordinates, and XRack intersects it with the current drawable extent before adjusting the content area. [Android IME animation](https://developer.android.com/develop/ui/views/layout/sw-keyboard#synchronize-animation)

Standalone iOS windows sample the displayed UIKit keyboard layout guide on display refreshes during keyboard transitions. Callbacks registered with `Desktop::open_with_viewport` receive the available content size as it changes, including the final viewport after the transition. [UIKit keyboard layout guide](https://developer.apple.com/documentation/uikit/adjusting-your-layout-with-keyboard-layout-guide)

Bind to the root `Window` geometry properties in `.xr` to adapt content without a Rust viewport callback. `content-height` follows the prepared viewport. `safe-area-bottom` reports the system inset, and `keyboard-visible` and the four `keyboard-*` lengths report the keyboard's overlap in view coordinates. [Window geometry reference](language.md#window-geometry) · [Mobile geometry example](../examples/mobile-window-geometry/README.md)

The Android device suite checks this behavior in the standalone controls app. It uses XRack's test keyboard to send marked text and Android's accessibility API to switch a setting and apply the draft. Run the test on a dedicated emulator.

```sh
bazel run //examples/android:device_suite -- --serial emulator-5570 ime_accessibility_ui_test
```

## Adaptive list and detail

Use `AdaptiveListDetail` when a page needs one pane on a narrow phone window and a list plus detail on a larger window. Bind its viewport to the width available in the current scene. Rotating or resizing the view applies the new layout to the mounted panes. The same `.xr` component works in a standalone Rust app or an embedded Kotlin or Swift host. [Component API](controls.md#adaptive-list-and-detail) · [Mobile example](../examples/mobile-adaptive/README.md)

## Animation scheduling in standalone windows

Standalone Android and iOS windows advance continuous animation and draw on display refresh callbacks. While an animation is waiting to start, or when the scene and view size are unchanged, a callback can advance the animation clock without submitting a frame. A system redraw or a visual change submits a new frame. Ordinary timers still wake at their deadlines. Backgrounding pauses pending refreshes. Returning to the foreground resets the frame animation time base. Inertial scrolling, overscroll bounce, page swipes, and picker snapping also use elapsed time at display refresh. The [frame sampling example](../examples/mobile-frame-pacing/README.md) shows the pre-draw callbacks and inertial scrolling after release.

In a standalone Rust app, call `window.set_animation_frame_rate(30)?` to limit continuous animation refreshes, or pass zero to follow the display. A `Desktop::watch_power()` subscription can change the preference when power-saving mode or thermal pressure changes. The host still honors input, geometry, media, and ordinary timer deadlines. Rendering remains synchronized to available display ticks.

## Form contact selection

Android and iOS apps can use the system picker to fill a phone number or email field from the user's selected contact property. The same form works in a standalone Rust app and in the embedded Kotlin and Swift SDKs. [Contact picker example](../examples/mobile-contacts/README.md)

## Select a date or time

Call `DesktopWindow::pick_date` or `DesktopWindow::pick_time` from `spawn_local` to open a platform picker in a standalone Android or iOS app. Both calls take an initial value and an inclusive range of XRack `Date` or `Time` values. On confirmation, write the returned value to a component property. Keep the existing property when the picker returns `None` on cancellation. The time picker edits hours and minutes and preserves the initial seconds. [Appointment example](../examples/mobile-schedule/README.md)

## Edit an original document

Call `window.open_document(["txt"], true).await?` to let the user select a writable file. A `MobileDocument` can read a byte-limited snapshot, replace the original, and create a bookmark. Run those blocking file operations on a worker. Save the bookmark bytes and access mode in private app storage, and call `desktop.restore_document(bookmark, true).await?` after relaunch. Android apps can release the grant through `desktop.release_document_access` when forgetting a file. [Document editor example](../examples/mobile-document-editor/README.md)

## Memory pressure on mobile

When independent applications receive a memory cutback from Android or a memory warning from iOS, recreateable rendering caches, including graphic texture, reused layers, font masks and temporary drawing targets. These caches are also recovered when you enter the background. Component properties, business data and current editing are not reset for this recovery, and the next mapping will recreate resources as needed. The application process is saved by [Apply Session Restore](../examples/mobile-session/README.md) at the end of the system. [Android memory logbacks](https://developer.android.com/reference/android/content/ComponentCallbacks2) · [UIKit Memory Warning](https://developer.apple.com/documentation/uikit/responding-to-memory-warnings)

## Integrate platform services

The [document preview example](../examples/mobile-document-preview/README.md) shows how to open a local PDF with Quick Look on iOS or a compatible viewer on Android from a standalone app or embedded SDK host.

The [PDF printing example](../examples/mobile-print-pdf/README.md) opens the native print panel for a two-page document from either a standalone Rust app or an embedded Kotlin or Swift host. [Standalone API](desktop.md#print-pdfs-on-android-and-ios) · [SDK API](mobile-sdk.md#print-a-local-pdf)

The [Offline downloads example](../examples/mobile-downloads/README.md) continues transfers in the background and restores saved download IDs after relaunch in standalone Rust, Kotlin and Swift hosts. [Standalone download API](desktop.md#mobile-background-downloads) · [SDK download API](mobile-sdk.md#background-downloads)

The [Browser sign-in example](../examples/mobile-browser-auth/README.md) opens a provider in the system browser and validates the app link response with fresh state and PKCE. Standalone and embedded apps share the authorization logic. [Standalone API](desktop.md#mobile-browser-authorization) · [SDK API](mobile-sdk.md#browser-authorization)

Use back in interface when opening the system panel or requesting authorization `spawn_local` Wait. `DesktopWindow` The walk-through interface. When the system panel is closed, you can update the interface status in the same task.

| Apply scene | Android and iOS usage |
| --- | --- |
| Restore application sessions and navigation positions rebuilt by the system | [Session Restoration Example](../examples/mobile-session/README.md) |
| Run a subscription while active, cancel it on focus loss, and resume it after returning from Home | [Window lifecycle](../examples/mobile-lifecycle/README.md) · [Kotlin and Swift](mobile-sdk.md#run-work-only-while-active) |
| Recover unsaved edits after a cold launch, save or discard changes, and export a temporary copy | [Notebook](../examples/mobile-notebook/README.md) · [Background writes](desktop.md#recovering-edits-across-cold-launches) |
| Save refreshing tokens and clear local documents when exiting login | [Move End Certificate Storage](desktop.md#mobile-credential-storage) |
| Automatically fill login information, contacts and receiving addresses | [Auto-fill examples of moving-ends](../examples/mobile-autofill/) |
| Open sensitive pages and get the system to verify the device owner. | [Example of Device Authentication](../examples/mobile-authentication/README.md) |
| Photos, multiple selections from photo albums, preservation of photographs | [Example of camera and album](../examples/mobile-camera/README.md) |
| Scan QR codes and barcodes using a camera or an image | [Mobile barcode example](../examples/mobile-barcodes/README.md) |
| Pick or record a video, play it, and save it to the system library | [Mobile video example](../examples/mobile-video-picker/README.md) |
| Load network photos with placeholders, failure state, and retry | [Network photo example](../examples/mobile-remote-image/README.md) |
| Receive documents from the system Open Method | [Example of document received](../examples/mobile-documents/README.md) |
| Drag files into or out of apps in split-screen mode | [System file drag and drop](../examples/mobile-file-drop/README.md) |
| Read files, remember directories, export or share files | [File & Sharing Interface](desktop.md#ios-files-and-photos) |
| Import project directories and relative path resources from `.xr` `FileDialog` | [Android Directory Import](../examples/android/guide.md#declarative-directory-imports) · [iOS Directory Import](../examples/ios/guide.md#declarative-directory-imports) |
| Play clicks, confirmations and beeps | [Move SoundEffect Example](../examples/sound_effect/MOBILE.md) |
| Play local videos and HTTPS HLS, pause and drag progress | [Move MediaPlayer Example](../examples/video/MOBILE.md) |
| Request microphone access, access voice input | [Mobile voice input](desktop.md#mobile-voice-input) · [Example of competence](../examples/mobile-permissions/README.md) |
| Record, replay, and export a WAV voice note | [Voice notes example](../examples/mobile-voice/README.md) |
| Read text aloud with the system voice and stop playback | [Read-aloud example](../examples/mobile-speech/README.md) |
| Open system settings for browsers, other applications or current applications | [External links and setting interfaces](desktop.md#open-external-links-and-settings) |
| Request screen screens when entering the playpage, restore system rotation policy when exiting | [Example of screen orientation](../examples/mobile-orientation/README.md) |
| Toggle system column diagrams to indicate dark and immersion patterns | [Examples of system columns](../examples/mobile-system-bars/README.md) |
| Show the offline status and adjust the sync strategy to traffic-based hours | [Example of network status](../examples/mobile-network/README.md) |
| Keep screen bright during navigation, reading or playing | [Screen Lighting Interface](desktop.md#keep-the-display-awake-on-mobile) |
| Adapt app work to power-saving mode and thermal pressure | [Mobile power example](../examples/mobile-power/README.md) |
| Read acceleration and angular velocity during foreground use | [Rust motion example](../examples/mobile-motion/) |
| Read current coordinates on arrival and keep track of positions on the map page | [foreground single and continuous positioning](desktop.md#mobile-location) |
| Save status on back-to-back switch, open specified page from link | [Apply Events](desktop.md#mobile-app-events) |
| Schedule local alarms, click notifications jump | [Examples of local notifications](../examples/mobile-notifications/README.md) |
| Request system touchback when selecting changes, confirmations or errors | [Example of tactile feedback](../examples/mobile-feedback/README.md) |
