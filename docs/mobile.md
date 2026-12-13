# Build mobile apps with XRack

Existing Kotlin and Swift apps can use the [XRack mobile SDK](mobile-sdk.md). This guide covers building standalone apps for both platforms from the same Rust and `.xr` sources.

## Create a standalone app

Run the generator in the XRack checkout. The output is a separate Bazel project with a Rust entry point, a `.xr` file and a local copy of the launcher artwork.

```sh
python3 tools/mobile/new_mobile_app.py ../my-xrack-app \
  --name "Pocket Notes" --app-id com.example.notes \
  --version 1.0.0 --build-number 1 \
  --icon bazel/mobile/launcher.svg --icon-background '#1C1C40'
cd ../my-xrack-app
bazel build --config=android //:android_app //:android_app_bundle
apk="$(cd bazel-bin && pwd -P)/android_app.apk"
bazel run @xrack//bazel:adb -- install -r "$apk"
bazel run @xrack//bazel:adb -- shell am start -W -n com.example.notes/dev.xrack.platform.XRackActivity
```

On macOS with Xcode, run the same project on an installed iOS simulator.

```sh
bazel run --config=ios-sim //:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

The generator accepts just a directory if you want the defaults. Use `--media` to start with the [mobile video example](../examples/video/MOBILE.md) and a local MP4. You can also enable `--config=mobile-media` later. Use `--config=android-x86_64` when targeting an x86_64 Android emulator. Bazel supplies the Android SDK, NDK, JDK and LLVM toolchain.

The generated [MODULE.bazel](../tools/mobile/templates/MODULE.bazel.in) refers to the XRack checkout with `local_path_override`. Update that path if you move the checkout. Declare app-specific Rust dependencies in the generated module using a distinct crate repository name, such as `app_crates`, and add the labels to `xr_mobile_application`'s `deps`.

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

Use the generated Manifest to allow connection to `xr_mobile_application` in `android_permissions = ["android.permission.INTERNET"]`. Use custom Manifest applications to declare the corresponding `<uses-permission>` in XML.

If permissions, deep links, rebooting receivers or themes are required, enter your own `android_manifest` and keep the following metadata in `XRackActivity`. `android_resources` Receives icons and themes, etc. Android resources. `android_apk_options` and `android_bundle_options` can set the parameters for the bottom Bazel rule, respectively. [Synchronising folder](../examples/mobile-notifications/AndroidManifest.xml)

```xml
<meta-data android:name="android.app.lib_name" android:value="${xrackNativeLibrary}" />
```

## iOS

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/counter:ios_counter \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

The default package supports iPhone and iPad with iOS 18.2 or later. The rule supplies XRack's UIKit scene configuration, a launch screen, and all four iPad interface orientations for multitasking. Use `ios_infoplists` to supply app settings such as permission descriptions and URL schemes. Include a launch screen and all four iPad orientations in a custom plist when you want your app to participate in Split View. Use `ios_options` for icons, entitlements, or a provisioning profile. [Notification example configuration](../examples/mobile-notifications/BUILD.bazel) · [Apple orientation requirements for multitasking](https://developer.apple.com/documentation/uikit/uiviewcontroller/supportedinterfaceorientations)

Standalone iOS windows use the UIKit rendering view's safe-area insets in logical points. Layout and input follow changes to those insets, including changes made by the host view controller while the window keeps the same size. Reserve application-specific margins with the usual `.xr` padding properties. [UIKit safe-area insets](https://developer.apple.com/documentation/uikit/uiview/safeareainsets)

For a physical device, build with `--config=ios-device`. Provide a provisioning profile through `ios_options` and configure Xcode with a signing identity matching the app’s bundle ID. [Device signing with rules_apple](https://github.com/bazelbuild/rules_apple/blob/main/doc/tutorials/ios-app.md)

The call `Desktop::credential_store()` application can be set `ios_keychain = True` in `xr_mobile_application`. When the signature setting is not provided, the rules provide the application identity of the simulator Keychain according to the Bundle ID. An identity is provided by the application signature configuration after entering `entitlements` or `provisioning_profile`. [Evidentiary Configuration](../examples/mobile-credentials/BUILD.bazel) · [Apple Keychain Access Group](https://developer.apple.com/documentation/security/sharing-access-to-keychain-items-among-a-collection-of-apps)

When supplying a custom Android manifest or iOS plist, set its version fields in that file. The shared `version` and `build_number` fields apply to the generated metadata.

<a name="界面语言"></a>

## App language

Independent Rust applies the application language preferences provided by the default use system. Fluent language packages are negotiated in preference order, and the number format uses the regional rules for the preferred language. Use `MyApp::new_with_locale(desktop.locale_context()?)` to read translations when components are initialised. Select the language in application `Desktop::set_locale` and use `Desktop::follow_system_locale` to restore the system preference. Android can update the language in the current Activity if the list is processed `locale|layoutDirection`. Available `android_locale_config = "@xml/app_locales"` for the default Android Manifest to register an application language and make XML available by `android_resources`. iOS selects the language according to the system and the language preferred by the application of the declaration. [Example of moving language](../examples/mobile-localization/README.md)

## Input methods and accessibility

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
| Save and restore the offline draft and export copies with the private cache hold | [Example of offline notes](../examples/mobile-notebook/README.md) |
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
| Import project directories and relative path resources from `.xr` `FileDialog` | [Android Directory Import](../examples/android/guide.zh-CN.md#声明式目录导入) · [iOS Directory Import](../examples/ios/guide.zh-CN.md#声明式目录导入) |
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
