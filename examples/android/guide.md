# Pocket Tasks · Android

[Pocket Tasks](../ios/touch.xr) shares the `touch_ui` target and task model with iOS. The Kotlin `XRackActivity` bridge handles Android integration, including IME input, accessibility and native dialogs. Rust enters through `android_main`. The `run_android` host handles window, input and configuration events through `android-activity` and draws with wgpu and Vulkan.

## Build and launch

Bazel downloads and verifies SDK Platform 36, Build Tools 36.0.0, Platform Tools 37.0.0 and NDK r28c (`28.2.13676358`) through `hermetic_android_toolchains`. The APK targets API 36 and requires API 26 or later. See `MODULE.bazel` for pinned versions and `.bazelrc` for `ACCEPTED_ANDROID_*_LICENSE_VERSION`. Builds and device tests use the Bazel repository and disk caches. They do not read `ANDROID_HOME`, `ANDROID_SDK_ROOT` or `ANDROID_NDK_HOME`.

The download rules in `bazel/android_downloads.cfg` prefer regional Google mirrors for the SDK platform, build tools and NDK. The official upstream URLs remain available as fallbacks. All downloads use the same pinned archive checksums.

On Android 15 and later, `XRackActivity` reads system bar and display cutout insets from `WindowInsets` and combines them with the software keyboard bounds. On Android 16, apps targeting API 36 route the system back callback through XRack overlays and navigation. At the launch page, another back gesture moves the task to the background. Check edge-to-edge layout, keyboard avoidance and system back on an Android 16 device.

`rules_rust` will download the Rust standard library of `aarch64-linux-android`. `rules_android_ndk` provides the linker and Android sysroot, so there is no need to execute `rustup target add`. The actual device requires support for ARM64 and Vulkan.

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false //examples/android:app
apk="$(cd bazel-bin/examples/android && pwd -P)/app.apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- install -r "$apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- shell am start -n dev.xrack.android_demo/dev.xrack.platform.XRackActivity
```

`bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- devices` lists devices using the downloaded ADB. When connecting multiple devices, add `-s <serial>` after `--`. ADB commands use the host platform, without adding `--config=android`. The device reconnects to an already running Android 34 arm64 simulator. Building APKs does not rely on the simulator or AVD.

## Google Play distribution

`//examples/android:app_bundle` generates an unsigned arm64 Android App Bundle using the same set of application source code, Manifest, and resources. `//examples/android:app_package_check` simultaneously builds the debug APK and AAB, and checks the alignment of ELF segments in 64-bit dynamic libraries, the ZIP alignment of uncompressed dynamic libraries within the APK, and the `PAGE_ALIGNMENT_16K` settings of the AAB. [Android 16 KB Compatibility Guidelines](https://developer.android.com/guide/practices/page-sizes)

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/android:app_package_check
cat bazel-bin/examples/android/app_package_check.txt
bundle="$(cd bazel-bin/examples/android && pwd -P)/app_bundle_unsigned.aab"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:bundletool -- \
  validate --bundle="$bundle"
```

In standalone projects created using scaffolding, daily debugging can be performed using `--config=android` or `--config=android-x86_64`. Before delivery, run the following commands to build and check the APK and AAB that contain both ABIs.

```sh
bazel build --config=android-universal //:android_app_universal_check
cat bazel-bin/android_app_universal_check.txt
```

The check will be performed by verifying each module individually for the native libraries. The main library of the application must be located in the base module, and the ELF architecture in the `arm64-v8a` and `x86_64` directories must also match. The counters in the repository correspond to `//examples/counter:android_counter_universal_check`. For more details, see [Independent application delivery checks](../../docs/mobile.md#check-a-standalone-app-before-distribution).

Use `//bazel:bundletool`'s `build-apks` and `install-apks` commands to verify the AAB-derived installation package on the device. The target will pass in the AAPT2 and ADB downloaded by Bazel. The installation verification uses a debug signature. When integrating your own Play application, set `applicationId`, the version number of the Manifest, and the upload key. Sign the AAB with `jarsigner`, and then submit it to the test track of the Play Console. [Bundletool Local Verification](https://developer.android.com/tools/bundletool) · [Google Play app signature](https://developer.android.com/studio/publish/app-signing)

## Emulator tests

The entry activity of Pocket Tasks uses `singleTop`. You can cold start it or open the notes page from the background using the following command. Then, replace the URL with `xrack-pocket://tasks` to return to the task page in the original instance. Any changes to the application status will be written to the `Pocket Tasks state` log.

```sh
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- \
  -s emulator-5570 shell am start -W -a android.intent.action.VIEW -d 'xrack-pocket://notes'
```

`//examples/android:application_events_ui_test` uses the same APK to check whether there are any issues during cold start and when the application is running. It also ensures that the original process is retained when the application returns to the foreground.

Connect the Android 34 arm64 simulator on macOS, and run the full device regression from the root directory of the repository. Replace the device number with the actual number in the device list.

```sh
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //examples/android:device_suite -- \
  --serial emulator-5570
```

The command reads the required APK from Bazel targets, verifies and copies the output after a build, and then runs the tests serially on the same device. After each test is completed, the test application involved in that test is stopped. The system popups that might block subsequent tests are cleared. The run directory is located at `.tools/android/device-suite-*`. The `results.json` section records the SHA-256 hash of the APK and the results of each test. `build.jsonl` and `tests-*.jsonl` store the Bazel build events.

A test name can be added at the end of the command to identify the optional target, for example, `loader_ui_test keyboard_ui_test`. Using `--list`, you can view the optional targets and their APK parameters. When adding a new device target, use `android_device_test` to specify the main APK and any additional APKs required.

On Apple Silicon, if the Android 34 simulator in SwiftShader mode experiences an input timeout when waiting for a frame in Vulkan, you can use `-gpu host` to start the same AVD. Check the simulator startup log to see if Apple GPU and MoltenVK are selected. Keep Vulkan enabled, and compare the results using the same APK.

Pocket Tasks' basic tests can also be run independently. The test targets for each device are located and verified using macOS Vision, with ADB provided by Bazel runfiles.

```sh
apk="$(cd bazel-bin/examples/android && pwd -P)/app.apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false \
  --test_env=DEVELOPER_DIR \
  --test_arg=--serial=emulator-5570 --test_arg="--apk=$apk" \
  //examples/android:simulator_ui_test
```

Test coverage includes sliding, completing tasks by long pressing the menu, reopening tasks, switching between landscape and portrait modes, summoning the keyboard and adding new tasks, numeric backspace and Enter keys for submission. There is also multi-line remarks with read-only protection and cross-page retention. The clipboard test involves long pressing the menu to copy from the read-only remarks, pasting it into the task input field, cutting it, and then pasting it again. If there is a failure, `last-screen.png` can be checked in Bazel's test output directory. The host-side `bazel test //examples/ios:touch_parity_test` can be used to verify the AOT and interpreter behaviors of the shared interface.

Run `//examples/android:row_swipe_ui_test` with the same APK and parameters to verify that `SwipeDelegate` can be run independently in the task row. The preview shows a horizontal drag first, followed by a rebound when released. A full slide reveals the operation area. Reverse dragging or system return will hide it. When previewing, press Home and release in the background. After returning, the operation area is hidden, while the task and count remain unchanged. Dragging vertically from the exposed **Complete** button will scroll the list, and the original task retains its operation area after scrolling back. Click **Complete** and **Reopen** to check the task's affiliation, adjacent rows, and count. Device screenshots are saved in `swipe-complete.png` and `swipe-reopen.png`.

Running `//examples/android:native_dialog_ui_test` with the same parameters allows for testing the Android system selector and confirmation dialogs separately. The tests cover selecting an `.bin` file that does not match the existing files, as well as selecting an `.txt` or `.md` file at the same time. The results will only include those files that match the selected ones.

### Declarative directory imports

**XRack Folder Import** and the directory import demonstration of iOS Pocket Tasks share `FolderDialogDemo`. Click **Import one folder** to select a directory in the system selector and grant permissions. Click **Import folders** to add directories one by one, and then confirm the entire import with **Import selected folders**. In `.xr` and `accepted(paths)`, each path points to a readable local directory copy, and the relative paths within the directories remain unchanged. [Share the.xr examples](../ios/touch.xr#L105) · [Android directory authorization](https://developer.android.com/training/data-storage/shared/documents-files#grant-access-directory)

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/android:android_folder_dialog
apk="$(cd bazel-bin/examples/android && pwd -P)/android_folder_dialog.apk"
bazel run //bazel:adb -- -s emulator-5570 install -r "$apk"
bazel run //bazel:adb -- -s emulator-5570 shell am start -W \
  -n dev.xrack.folder_dialog/dev.xrack.platform.XRackActivity
```

The device test will involve operating the Android system selector, verifying single-file import, batch import, the option to cancel before confirmation, as well as copying the UTF-8 files and empty directories. When the system selector is used for surface reconstruction, the imported directories can still be accessed.

```sh
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false //examples/android:folder_dialog_ui_test \
  --test_arg=--serial=emulator-5570 --test_arg=--apk="$apk"
```

Android's `FileDialog` supports `open-file` and `open-files`. Rust uses Android's extension name mapping to set MIME filtering and multiple selection options. The Activity starts the selector on the system's main thread and forwards the results. Rust matches the current request, reads the selection results from a single URI in `Intent` or `ClipData`, and then the background task copies the documents to the application's private cache. The callback provides the path that can be read by the available common file API. Temporary files are cleared if the import fails or the request has expired. `MessageDialog` uses the Android system's confirmation dialog. Rust configures the localization button according to `buttons`, and maps the system's button click or cancel events to `StandardButtonKind`. The application can rely on `//platforms/android:activity`, and use `dev.xrack.platform.XRackActivity` in the Manifest.

`DesktopWindow.select_directory()` opens the Android system's directory selector, and returns to `AndroidDirectory`. `entries()` is used to list authorized directories. `AndroidDocument.name()` and `is_directory()` read entry information. `directory()` accesses sub-directories, while `read_to_string(max_bytes)` reads UTF-8 content within the byte limit. The directory content is held by the document provider, and the application should perform I/O operations on the work thread.

After the successful import of **Notes → Folder**, Pocket Tasks will save the directory references returned by `persist_read_access()` in the application's private directory. After ending the process and restarting, **Reload last folder** can read the latest contents of the directory. When the authorization expires, a prompt will appear to select a new directory. The storage system will modify the source file, end and restart the application, and then use **Reload last folder** to verify the updated contents.

`DesktopWindow.export_file(path)`: Opens the system's save panel and copies the existing absolute path files to the document selected by the user. The source files must be retained until the asynchronous call is completed. After the save is completed, return to `true`. If it is canceled, return to `false`. If the operation fails, return to the error page. In the example, "Folder" imports files from the selected directory using `.txt` and `.md`. "Save to Files" is used to export the current notes. The directory and export operations can be performed using the same parameters as in `//examples/android:storage_ui_test`.

After filling in the notes for **Notes**, click on **Export bundle** to select a directory where writing is allowed. Then click on **Use this folder** and confirm the operation. `DesktopWindow::export_files` will copy `inspection-notes.txt` and `inspection-summary.txt` to the same directory. Existing files will be retained during the export process, with copies being numbered. Storage Regression will verify the actual contents of the two files before proceeding with the export.

Pocket Tasks applies a maximum text size of 64 KiB for single-batch notes, including separators between files. Devices import notes with Unicode filenames from the authorized directory, skipping subdirectories ending with `.txt` and non-text files. The exported content is checked byte by byte. Invalid UTF-8 and oversize cases will retain the original notes. If an error occurs, you can continue using the operation button and reimport the just-exported files through the text filter. The oversize interface is stored in `storage-rejected-note.png`.

`DesktopWindow.share_text(text)` opens the system share sheet. Rust prepares the text request and a one-shot result. The Activity launches the sheet on the Android main thread. Rust matches broadcasts to requests. Selecting a destination returns `true`, dismissal returns `false` and launch failure returns an error. The receiving application handles subsequent sending or saving. The sample shows **Share target selected** or **Share canceled** and retains the note.

**Notes → Share files** uses `DesktopWindow::share_files` to share with `inspection-notes.txt` and `inspection-summary.txt`. `//examples/android:share_ui_test` will deliver two copies of the file to separate recipient applications, verifying the file name, content, readability after closing the panel, and read-only permission.

Share and use local testing for the recipient. Alternate between verifying and selecting the same recipient. First, send a note with multiple lines containing Chinese and emojis, then edit the note and initiate a second share. Check whether the recipient receives the updated content. Both times, check the MIME type and the result after returning to the original window. Configure `//examples/android:app` and `//examples/android:share_receiver` using Android, save the actual paths of the two APK files, and then run the following commands.

```sh
apk="$(cd bazel-bin/examples/android && pwd -P)/app.apk"
receiver="$(cd bazel-bin/examples/android && pwd -P)/share_receiver.apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false \
  --test_env=DEVELOPER_DIR \
  --test_arg=--serial=emulator-5570 --test_arg="--apk=$apk" \
  --test_arg="--share-receiver-apk=$receiver" \
  //examples/android:share_ui_test
```

The receiver app is a test fixture and is uninstalled afterwards. `XRackActivity` uses `InputConnection` for IME composition, Unicode commits, selection and deletion by code point. Composition stays outside the bound value. Switching controls cancels uncommitted text and drops acknowledgments from stale input connections. Android UTF-16 offsets are converted to XRack UTF-8 byte offsets.

After the focus of the input field leaves the editor, the Android text input bridge releases the focus of the native view and hides the IME. When the focus returns to a collapsed title or other ordinary controls, hardware Enter and Space keys are handled by the corresponding control.

To use the same XRack Test Keyboard used in the test APK again for the IME, the test target in the above share command can be replaced with `//examples/android:ime_ui_test`. The test involves sending commands and submitting actions through the IME, checking for canceled combinations, old connections, emoji deletion, and form submission. At the end of the test, the original IME is restored, and the test APK is uninstalled.

Run `//examples/android:multiline_ime_ui_test` with the same APK and parameters. Check the multi-line backticks of **Notes**. Test the keyboard by sending Enter key through Android `InputConnection`. Select the cross-line segments in the text containing emoji, and then press the backspace key. The device test checks the text on both sides of the selection area, the position of the cursor after deletion, and the binding values when leaving the note page and returning.

Use `--apk` of Pocket Tasks and `--probe-apk` of the accessibility APK to run `//examples/android:text_accessibility_ui_test`. Test the system's accessibility API for setting and clearing selection areas, checking UTF-16 positions for Chinese, emojis, and line breaks, selection notifications, keyboard backspace, and read-only selection areas. Note that when remarks are converted to read-only, the old editing nodes will also refuse writing. After exiting the remark page and focusing on the task input box, hidden remark nodes will refuse writing, setting selection areas, and moving the cursor. When the IME temporarily marks the text that has been submitted, the system reads the position that matches the cursor drawn by the editor.

The same regression also verifies that the system allows accessibility for cutting, pasting, and read-only copying. This includes the ability to restore multiple-line selections after cutting, as well as copying read-only notes into task input boxes. Running `//examples/android:password_accessibility_ui_test` with the control APK and detection APK confirms that password fields allow pasting, and copying and cutting is not allowed when masks and plaintext are displayed. Additionally, the content from the clipboard can still be pasted into regular input boxes.

Run `//examples/android:text_traversal_accessibility_ui_test` using Pocket Tasks and detection APK. The system's accessibility allows moving text and words forward or backward, as well as expanding or contracting the selection area from the original anchor point. Test the traversal events of combing accents, ZWJ emojis, line breaks, spaces between words, and read-only notes.

On Android 12 and later, the system Canvas can render Noto Color Emoji. XRack shares one text layout for ordinary text, color glyphs and selection. Use `//examples/android:emoji_ui_test` to check colored pixels in the notes editor and the new task label. Outputs are `emoji-notes.png` and `emoji-task-label.png`.

Run `//examples/android:contact_ime_ui_test` with the same APK and parameters. You can then check **Readings → Contact details**. Test the IME's ability to read emails, phone numbers, web addresses in Android `EditorInfo`, as well as the Next/Done actions. Invalid submissions will retain the current focus, while valid submissions will move to the next item or hide the keyboard. Submissions from previous input connections will be discarded. The screenshots are for `contact-telephone-next.png` and `contact-website-done.png`.

In **Readings**, use `//examples/android:numeric_ime_ui_test` to check the keyboard for integers and decimal numbers with signs. Device testing confirms that the Done button retracts the keyboard and writes values within the specified range. The decimal point is converted to the delimiter configured by the control. The step button uses the current draft, and invalid characters are rejected, leaving the draft intact. The screenshots are from `decimal-draft.png` and `numeric-readings.png`.

Device testing generates ADB keyboard events character by character, to avoid the system discarding events injected at the end of the text due to expired timestamps when the simulator rendering is slow. `FileDialog.save-file`, `select-folder`, and `select-folders` of DSL are still pending integration.

## Standalone controls

[controls.xr](controls.xr) is a control test interface for vertical screens. It can be installed independently as XRack Controls. It uses traditional two-way binding and callbacks, overriding the real-time snapping of Sliders, the release snapping of RangeSliders, as well as switches, CheckBoxes, SpinBoxes, DoubleSpinBoxes, ComboBoxes, ProgressIndicators, and Dialogs. Muting will disable the volume slider, and Lock inputs will disable the range, values, and drop-down inputs.

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/android:controls_app
controls_apk="$(cd bazel-bin/examples/android && pwd -P)/controls_app.apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false \
  --test_env=DEVELOPER_DIR \
  --test_arg=--serial=emulator-5570 --test_arg="--apk=$controls_apk" \
  //examples/android:controls_ui_test
```

For device testing, use the touch device with the Android 34 arm64 simulator. Check the values after dragging, the number of clicks, disabled protections, numerical changes, pull-down options, and the confirmation/cancel button for the pop-up layer. The numerical step arrows do not activate the soft keyboard, but you can still use the keyboard to edit the numerical text after clicking on it. When clicking the Background button outside the pop-up layer, close the pop-up layer first, and the background count remains unchanged. After completion, you can view `controls.png` in the test results, and `last-screen.png` when there are failures. When running multiple device tests, use `--local_test_jobs=1` to avoid them operating the same simulator at the same time.

`bazel test //examples/android:controls_parity_test` uses the same `.xr` to verify the properties and interaction results of the Rust AOT and MLIR interpreters. It runs on the macOS host. The Android APK uses AOT. The current device test uses the vertical layout positioning of this example, which does not represent all screen sizes and real-machine IMEs have been verified.

The `XRackActivity` in Android releases the control semantic tree of XRack through the system's `AccessibilityNodeProvider`. It continues to use shared layouts, focus, and action routing, providing the system with information about control names, available states, selected states, and value ranges. When a modal pop-up is opened, only the controls within the current scope are retained in the tree.

After constructing `//examples/android:controls_app` and `//examples/android:accessibility_probe`, running the system with `//examples/android:accessibility_ui_test` restores accessibility. Input `--serial`, the control APK of `--apk`, and the detection APK of `--probe-apk`. Test with `UiAutomation` by directly setting slider values, switching to silent mode, operating popups, writing text, and checking system focus, disabling protection, invalidating background nodes, and updating with `.xr` binding.

The return also allows **Advanced target** to perform expand and collapse actions through Android. When the editor is removed from the accessibility tree, it can still be read as the original draft when it is re-expanded. When grouping is disabled, the system retains the description of the expanded state, and any invalid collapse requests will be rejected.

For the Android system, the back button first processes the current menu, dropdown list, or pop-up layer, and then returns to the previous page of `StackView`. The repeated events caused by pressing or long pressing, along with the release button, only close one layer. The `close-on-escape: false;` for pop-ups can also prevent the system from closing it. The control reset feature will check whether the selected value is retained after closing the dropdown list, and only trigger the callback once when closing the dialog box by long pressing.

**Open wheels** opens the selection panel. Use the vertical `Tumbler` to select an index, and use the curve on `PathView` to select the recorded business value. The device checks whether the non-circular wheel stops at the boundary, whether the circular wheel crosses the start and end points, whether the card image is reversed after sliding, and whether the selected value and callback count remain during the disabled state. The test also checks whether the selection switches to the background before the finger is released. After recovery, it checks whether the previous selection is retained, whether the drag cancel is stored, and then verifies that the next drag operation can be executed normally. The host uses the same panel, and the final device screen is saved as `selection-wheels.png`.

**Open gestures** enables double-touch zooming and rotating. The device test sends two separate touches through the simulator touch. When the second finger is added, the click candidate for **Tap pad** is canceled. releasing one of the fingers will end the gesture and retain the graphical transformation. The other finger, which remains pressed, will not trigger a click when released. When holding the button with two fingers, a cancellation callback is triggered, allowing the transformation to be restored to its initial state. After returning, you can click the button again. The test outputs `gesture-active.png` and `gesture-resumed.png`. The host uses the same declarations and callbacks.

**Open dial**: Turns on the knob panel. The circumferential mode tests absolute positioning within one circle and cross-endpoint cycles. The horizontal and vertical modes test relative dragging. When the device returns, it is confirmed that the touch can still be adjusted if the contact point drags out of the knob. If it is disabled, touch is ignored. When the knob is held and switched to the background, the values that have been written in real time are retained and no release callback is triggered. After the reset, dragging can continue, and the latest value is read during the release callback. Running `//examples/android:dial_ui_test` with the same APK and parameters allows for separate execution, resulting in an output like `dial.png`. The same interaction is also tested by `//examples/android:controls_parity_test`.

In **Open dial**, place **Range** at the midpoint. Use the orange and green handles to adjust the range. When the two handles coincide, move along the slide rail until a threshold is exceeded, then determine which end to drag. The custom handles will first show in the preview. Release the handle, and it will trigger `changed` and `released` in sequence. Holding the handle and releasing it will only trigger `released`. **Mirror range** allows the horizontal track to be arranged in RTL layout. Dragging to the left will increase the value.

Run `//examples/android:range_handles_ui_test` with the same control APK. Test the preview of the color positioning of the sampling handle and the submission position, and switch to the background when held down. After recovery, the old interval and callback counts remain, and the submission can proceed normally. The device screenshots are `range-preview.png`, `range-restored.png`, and `range-rtl.png`. The host execution is performed by `//examples/android:controls_parity_test`.

**Open options** enables the export option panel for `ButtonGroup`, which is not mutually exclusive. The custom indicator for the checkbox shows whether it is unchecked, partially checked, or fully checked. Batch switching will update the disabled Manifest options and the undisplayed Review options. When dragging the Compress switch, the slider moves first, and the summary and callback counts are updated after releasing the button.

Run `//examples/android:export_group_ui_test` with the control APK. The test will involve touching the full selection icon, checking the colors of the three indicators, previewing the drag behavior, and verifying the ternary cycle of the Review function. It is also necessary to ensure that clicking the full selection icon and the member will not change values or trigger callbacks after locking. The device screenshots are for `export-group-switch-preview.png` and `export-group-cleared.png`. `//examples/android:controls_parity_test` uses the same `.xr` as a reference for comparing AOT and the interpreter.

**Open profile**: Opens the connection panel that contains the checkable `GroupBox` and nested `Expander`. You can edit the target address after touching the title. **Fold target**: Folds the advanced options, freeing up space for the content and returning the focus to the title. Press Enter to unfold and continue editing the draft. **Disable delivery**: Disables the outer grouping, preserving the content layout and draft, and returns the focus to the group title. You can re-enable it by pressing Space. It can also be folded using F8 when the IME is collapsed.

Run `//examples/android:connection_profile_ui_test` using the control APK. Check the positions of the screenshots before and after the measurement expansion. Ensure that both focus migrations are folded, and the system keyboard is dismissed when the **Apply target** is held. Confirm that releasing the button will not save any data. The device screenshots are `connection-folded-draft.png`, `connection-disabled-group.png`, and `connection-saved.png`. `//examples/android:controls_parity_test` uses the same `.xr` for comparison with AOT and the interpreter.

In **Open dial**, set the value of **Tags** to zero. Copy `AB1` from **Scanner sample** and paste it after the device number, which will be displayed as `AB-1`. Enter the remaining two digits, and then submit with **Done** on the soft keyboard.

Run `//examples/android:tag_format_ui_test` using the control APK, while using `--test_arg=--keyboard-apk=<share_absolute-path-to-receiver.apk>` to provide the test IME. When performing a combination input, the binding still retains the draft state. After an invalid submission, the Android editing buffer and selection area are restored. The effective **Done** triggers `accepted` and `editing-finished` in sequence. The final screenshot is `tag-format-saved.png`.

**Open holds** opens the button press panel. Tap **Inspect control** to emit press, release and click in order. Hold for six seconds to trigger `press-and-hold` once. Dragging out or backgrounding before the deadline cancels the gesture. The long threshold allows time to switch apps in the simulator. **Repeat step** repeats three times and then disables itself. Release should add no click.

Run `//examples/android:button_holds_ui_test` using the control APK. Test the simulator's touch points by holding them down, and check the callback count, the visible state of `pressed`, and the input interception after disabling it. The device screenshots are `button-held-once.png`, `button-repeat-capped.png`, and `button-holds-complete.png`. The host uses the same `.xr` to test the AOT and interpreter's timing boundaries.

In **Open holds**, select **Open verify** to enable the scroll area's `DelayButton`. Hold the button for about eight seconds before confirming. Once confirmed, you can release the button to reset it. Click **Schedule lock**, then hold down the confirm button. The button will be disabled by the program before the timer ends, and the progress will be cleared.

Run `//examples/android:delay_confirmation_ui_test` using the control APK. Test pixels with empty, partial, and full filling from screenshot samples, and check for premature release, scroll takeover, and zero submissions after program disables. When held down, switch to the background, wait until the scheduled confirmation time passes, then return to check if the progress is cleared and the number of confirmations remains zero. Release the button after a new confirmation will retain the selected state, and resetting will not trigger another callback. The screenshot examples are `delay-filling.png`, `delay-locked.png`, and `delay-confirmed.png`.

In **Open holds** select **Open clicks** to try double clicks and programmatic clicks. **Pair target** records ordinary activations through a shared `Action`. The double-click handler records how many commands it observed. **Program click** clicks synchronously, **Animate twice** calls `animate-click()` twice in a row and **Cancel queued** disables the target before the animated release.

Run `//examples/android:click_routes_ui_test` using the control APK. Test by simulating the original touch events in the simulator. Inject various types of touch events within 450 milliseconds. Check for double-touch events at the same point, excessive displacement, interruptions by different buttons, the order of callbacks, and whether it can be re-enabled after cancellation. The screenshots are for `click-paired.png` and `click-animation-canceled.png`. The host uses the same `.xr` to compare with AOT and the interpreter.

In **Open holds**, select **Open privacy** to test the password input. Enter the example value `moss7`. The field displays five `X` values. **Bound match** indicates that the bidirectional binding has received the original value. **Reveal value** and **Mask value** are switched for display. The regular input box **Clipboard probe** is used to check the system clipboard.

Run `//examples/android:password_panel_ui_test` using the control APK. Test by verifying Ctrl+C and Ctrl+V in a regular input field. Then, try Ctrl+C and Ctrl+X when the password field is masked and displayed explicitly. Ensure that both the password and the test values in the clipboard are preserved. The device screenshot is `password-masked.png`. The host checks the focus and the binding of the original value in both display states.

## Inventory table

After installation, `table_app` will be renamed **XRack Inventory**. `StandardTableView` uses the business key to identify inventory records, and the first column is frozen. You can scroll horizontally or vertically within the cell. Long pressing and dragging allow you to select beyond the frozen boundary. Use Ctrl+C to copy the first two rows and columns, then select Gasket and use Ctrl+V to paste it. The interface checks the four fields of the target record. **Edit pump units** opens the integer cell editor. The soft keyboard submits valid drafts, and invalid drafts remain in the editor.

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/android:table_app //examples/android:share_receiver
apk="$(cd bazel-bin/examples/android && pwd -P)/table_app.apk"
keyboard_apk="$(dirname "$apk")/share_receiver.apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false --nocache_test_results \
  --test_env=DEVELOPER_DIR \
  --test_arg=--serial=emulator-5570 --test_arg="--apk=$apk" \
  --test_arg="--keyboard-apk=$keyboard_apk" //examples/android:table_ui_test
```

The device test uses the IME to trigger native submission, and the original IME is restored after the test is completed. The results include `table-selection.png` and `table-edited.png`. Running `//examples/android:table_parity_test` on the host can be compared with the AOT and interpreter results of the same table.

Use the inventory APK and `accessibility_probe.apk` to run `//examples/android:collections_accessibility_ui_test`, and pass the paths through `--apk` and `--probe-apk`. The system's accessibility features make it possible to display tables, lists, and meshes with specified row and column counts, as well as the position of data items. Test by directly invoking the Android scrolling action, and verify event offsets, frozen columns, virtual node failures, as well as the reading anchor points after list insertion and the position of new rows.

## Directory tree

In **XRack Inventory**, open the check directory by clicking **Open directory**. Expand Workshop and Reports, and select Pump check. When collapsing Workshop, the cursor will move back to the visible ancestor, while keeping the selected business key intact. **Find old notes** displays the name file and its ancestors. **Show all** restores the previous expanded state. **Insert report** inserts a sibling node before the selected record. **Mirror tree** moves the expand button to the right side.

Run `//examples/android:tree_ui_test` using the path of the inventory APK, with `--serial` and `--apk` as parameters. The directory example can be run directly. Test by operating the custom expand button through real touch points, and verify the selected keys and callback count. The final result is saved as `tree-rtl.png`. The host is executed by the same `//examples/android:table_parity_test`.

`//examples/android:collections_accessibility_ui_test` also covers the system's expansion and collapse of directories. It tests the hierarchy collection, notification of expansion status, the failure of the old action after hiding subnodes, the retention of the selected key, and the branches in the filter results do not accept expansion and collapse requests.

## Split view

In **XRack Inventory**, open the nested columns by touching **Open split**. Adjust the width of "Browse" using the outer separator line on the left and right, and adjust the height of "Edit" and "Result" using the inner separator line on the top and bottom. The width of the outer visible separator line is 8 logical pixels, and the touch area for both separator lines is 36 logical pixels. The panel displays the actual width and height of the layout and the axis being adjusted. **Save split** and **Restore split** save and restore the two-layer columns. **Mirror panes** switches the reading direction, and **Lock split** disables dragging.

Run `//examples/android:split_ui_test` using the path of the inventory APK, and input `--serial` and `--apk`. Test dragging from the visible separator line, verify hot spots, vertical axis separation, minimum and maximum dimensions, RTL drag, and save/restore. Press Home when dragging the inner separator line, check that the last adjusted size is retained after returning to the front page, and confirm that the outer separator line can still be dragged. Test the output of `split-restored.png`. The host uses `//examples/android:table_parity_test` to compare with the same touch events and layout results.

## In-app drag and drop

Click **XRack Inventory** and move the cursor to **Open transfer**. Touching **Card A** will only trigger a click. Dragging to **Other bay** will be canceled due to a mismatch in keys. There is a sub-target in **Copy bay** that does not accept this card. The outer layer can still accept it. The source card will be retained after releasing the drag. Dragging to **Archive bay** and releasing will move the card. The panel displays the received string and operation count through the completion callback.

Run `//examples/android:transfer_ui_test` using the existing inventory APK and device parameters. The test will also switch to the background when the card is still in the archive area and has not been released. It is verified that the cancellation triggers only once and retains the original card. After recovery, the movement is completed, and `transfer-archived.png` is output. The AOT and interpreter comparison is performed by `//examples/android:table_parity_test`.

## Canvas scrolling

In **XRack Inventory**, locate **Open canvas**. Click **Inspect tile** to increase the click count. Dragging horizontally from the button will also move both axes of `Flickable`. **Across** and **Down** are custom sliders attached to the same viewport, and they will move in sync with the content. If **Lock pan** is checked, you can still click the button and drag the slider. Pull the two sliders to the end to see **Far corner**. Click **Reset canvas** to return to the origin.

Run `//examples/android:canvas_ui_test` using the inventory APK and device parameters. The test is passed by verifying the button with touch, arbitration of two-axis offsets, writing back of the slider, boundary clipping, and program reset. The output is `canvas-corner.png`. The same canvas is also verified by `//examples/android:table_parity_test` in the AOT and interpreter.

## Pull to refresh

In **XRack Inventory**, move the cursor to **Open refresh** and drag it downward from the list of read columns. Even if the list has only three rows, a request will still be sent after exceeding the threshold. **Deliver result** simulates the return of the loading result, updates the version of the first row, and clears the refresh status.

Run `//examples/android:refresh_ui_test` using the inventory APK and device parameters. Test and verify that the indicator disappears after releasing the short pull, switches to the background when held, and the request count is reset after re-downloading during the loading process. The screenshot shows `refresh-pulled.png`, `refresh-loading.png`, and `refresh-completed.png`. Compare the host's interaction with `//examples/android:table_parity_test` in AOT and the interpreter for the same list.

## Parts grid

In **XRack Inventory**, select **Open catalog**. Click the **Valve** card and select the key `20`, then click **Pin Valve** to save it as a favorite. You can drag the card from the checkbox to move it out of the viewport. **Move Valve** moves the record from index `1` to `10` and presses the key to position it. **Hide Valve** temporarily removes the record from the mesh, and **Show Valve** resumes its display. The panel shows the current business key, display index, and the number of times the user has selected it.

Run `//examples/android:catalog_ui_test` using the inventory APK and device parameters. Verify that the virtual cells are separated from the screen, movable, and filterable. Ensure that the selection status in the card is retained with the records. The test also involves selecting adjacent **Panel**s. Check that the states of the two instances and the mesh selection do not interfere with each other. The results are saved as `catalog-restored.png`. The host is executed by `//examples/android:table_parity_test`.

## Sectioned inspection records

In **XRack Inventory**, move the cursor to **Open log**, and drag the record in the **Intake** group upwards. The title of the current group will remain at the top of the list. When you continue to drag, the title of **Bench** will take its place. **Insert intake** will insert a new record at the beginning of the list, while **Hide bracket** and **Show bracket** will switch the visibility of the previous records. After retaining the scroll anchor point, the current **Seal intake** will not move along with the previous records.

Run `//examples/android:inspection_log_ui_test` using the existing inventory APK and device parameters. Test and verify the top-loading and switching of the custom title, the number of title bars, the reading position, and ensure that the `scrolled()` count remains stable during the program modification model. The products include `log-anchored.png` and `log-bench-pinned.png`. The host comparison is performed by `//examples/android:table_parity_test`.

## Rich text touch input

In **XRack Inventory**, locate **Open bulletin**. Tap on **Procedure** or **Limits** to display the linked target and the number of activations. **Compact text** only shows the first line. **Show full text** restores the full text. Long pressing on the linked text allows you to select the word, open the **Copy** menu, and paste the selected plain text into the input box below.

Use the existing APK and device parameters to run `//examples/android:bulletin_ui_test`. The test will check the link before truncation, ensuring that the hidden links are not activated. Then, copy and paste the two words using the Android clipboard. The results are saved in `bulletin-pasted.png`. The host will be compared with `//examples/android:table_parity_test` for execution.

## Date and time

Run `//examples/android:picker_ui_test` with the Pocket Tasks APK and the basic emulator parameters. Using the shared [touch.xr](../ios/touch.xr), test Back dismissal of the long-press menu, month navigation at both date limits, leap days, disabled weekends, draft cancellation and confirmation, and 12-hour AM/PM validation. Rotate with a pending time draft. Cancelling in landscape must preserve the original value. Saving must keep the original seconds and apply the draft minutes. Return to portrait and check the saved date and time again.

```sh
apk="$(cd bazel-bin/examples/android && pwd -P)/app.apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false --nocache_test_results \
  --test_env=DEVELOPER_DIR \
  --test_arg=--serial=emulator-5570 --test_arg="--apk=$apk" \
  //examples/android:picker_ui_test
```

After the test, the outputs will include `date-picker.png`, `time-picker.png`, `time-picker-landscape.png`, and the final page `pickers.png`. The date and time control is verified against `//examples/ios:touch_parity_test`, including the draft isolation, cancellation, and disabled states in AOT and the interpreter, as well as the narrow-screen/horizontal layout.

In **XRack Navigation → Open menu → Open layouts → Open fields**, you can test the shared `DateField` and `TimeField`. Run `//examples/android:calendar_fields_ui_test` with the navigation APK, and check keyboard input, invalid drafts, Escape to restore, leap day selection, and layer write-back. When the time field hides the seconds, both keyboard submission and layer confirmation retain the original seconds. Device screenshots are `date-field-rejected.png` and `calendar-fields-committed.png`.

## Navigation and touch

[navigation.xr](navigation.xr) uses RadioGroup, TabWidget, SwipeView, PageIndicator, StackView, and Drawer. The TapCounter within the page maintains its own count. After switching tabs, swiping cards, or returning from the preview to the details, it is possible to check whether the local component state is retained. The Quiet single-choice option and Disabled tags are disabled. Lock swipes will simultaneously disable gesture-based tab switching and pagination dots.

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/android:navigation_app
navigation_apk="$(cd bazel-bin/examples/android && pwd -P)/navigation_app.apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false --nocache_test_results \
  --test_env=DEVELOPER_DIR \
  --test_arg=--serial=emulator-5570 --test_arg="--apk=$navigation_apk" \
  //examples/android:navigation_ui_test
```

After installation, the application will be named XRack Navigation. The testing covers options such as single selection and disabling, tab switching, sliding and dot selection, opening drawers by dragging the edge, nested dialog boxes within drawers, system navigation, and switching between different tabs. `navigation.png`, `navigation-drawer.png`, and `navigation-help.png` retain their original rendering results. The current interface is arranged in landscape mode. The `//examples/android:navigation_parity_test` on the host side uses the same `.xr` to compare with AOT and the interpreter.

The system returns to the `StackView` that was in focus first. When the focus is outside the page, such as when a drawer opened by a global button is closed, the only active stack that can be returned to will be restored. Inner stacks are given priority. Hidden, disabled, and offscreen stacks will not be considered as default candidates. If multiple independent active stacks can be returned to at the same time, and the focus does not belong to any of them, the page will remain unchanged. Menus and popups will still be processed before the page stack.

## Dynamic loading

From **Open menu** to **Open tools** in **XRack Navigation**. **Load pressure** and **Load flow** delay mounting their respective tool instances. After entering the readings, click on **Switch on press**. Holding **Record Pressure** will switch to Flow. When releasing the button, the record count of the new tool remains zero. Pressing Enter activates the button to focus on the new instance. **Missing source** demonstrates an error in the source. **Unload tool** clears the mounted instances, and reloading will initialize a new local count.

Run `//examples/android:loader_ui_test` using the navigation APK and device parameters. Test and check the attribution of real touches before and after page switching, the `loaded()` count, focus, and the hit results after unloading. The final image is saved as `loader-remounted.png`. Compare `//examples/android:navigation_parity_test` with AOT and the interpreter, and check the delay construction and cancellation frame by frame on the host.

## Dynamic cards

In **XRack Navigation**, move from **Open menu** to **Open cards**. **Add cards** synchronously mounts North, and delays the mounting of South. After clicking on North, use **North down** to adjust the order. Press Enter to update the count of North. Move North back to the top, then click **Arm removal**. A short press continues the counting, while a long press causes the timer to remove North. When removing, hold down the button, then release it. The South that rises to the top will retain its own count.

Use **Add fresh card** to create a new North at the original location. **Try old handle** attempts to write properties and call callbacks using the invalid handle. The interface displays the default result `-1`. The counts of the two current cards remain unchanged. `//examples/android:dynamic_cards_ui_test` is run using the same navigation APK and device parameters. The final output is saved as `dynamic-cards-remounted.png`. `//examples/android:navigation_parity_test` uses the same scene to compare AOT with the interpreter.

## Model-backed tabs

In **XRack Navigation → Open menu → Open cards → Open tabs**, you can drag document tabs. The local count on the Valve page remains after tab retention. You can cancel the dragging process by pressing Escape. After closing the background Meter tab, you can continue to use the Space key to operate the current page. Pressing Delete after focusing on the Valve tab will close the current page and return to the fixed Pump page.

The `//examples/android:document_tabs_ui_test` is run using the navigation APK and device parameters. The device test case involves dragging the Valve tab, pressing the Home button after returning, checking the title order, current page, and local count, without triggering any rearrangement callbacks. Then, dragging the tab again and releasing it, to verify the title order, the index of `tab-moved`, the closing callback, and the local count of the page. The results include `tabs-during-drag.png`, `tabs-reordered.png`, `tabs-background-closed.png`, and `tabs-current-closed.png`. `//examples/android:navigation_parity_test` is compared with the AOT and interpreter for the same scene.

## Images and GIFs

From **Open menu** to **Open images** in **XRack Navigation**. The left image selects either the top or bottom row from the same PNG set. **Use cover** and **Use contain** switch between filling the entire screen and keeping a proportional margin. The right side shows an embedded GIF. **Pause pulse** is for pausing, **Resume pulse** is for continuing, and **Stop pulse** is for returning to the first frame. After each cycle of playback, the last frame is retained.

Run `//examples/android:images_ui_test` with the navigation APK and the same device parameters. It compares emulator screenshot pixels for letterboxing, center cropping, atlas changes and the first and last GIF frames. It also checks completion counts after pausing and replaying. Outputs include `images-contained.png` and `images-finished.png`. `//examples/android:theme_parity_test` compares asset dimensions, crop settings and playback timing across backends.

## Editable combo boxes and IME

From **Open menu** to **Open choices** in **XRack Navigation**. The editing interface uses a record model, and the interface displays the submitted business values, drafts, and callback counts. After entering `47`, click on **Choices**. The **47 Service** that is highlighted in the layer, with **47 Hold** being the disabled item that is visible.

Run `//examples/android:combo_ime_ui_test` using the navigation IME and the test IME mentioned above. At the same time, input `--apk` and `--keyboard-apk`. The device returns to check `ni` pre-editing, submitting `47`, enabling and disabling options, as well as submitting `你好🚰` through the IME and matching the business values. After the test, restore the system's IME. The screenshots are `choice-ime-popup.png` and `choice-ime-accepted.png`. `//examples/android:navigation_parity_test` compares the draft, completion, and submission behaviors of the two backends.

## Search suggestions

In **XRack Navigation**, enter **Open menu** to access **Open search**. First input `me`, then add `t`. The example shows using a timer to deliver the candidate `met` first, and five seconds later deliver the earlier `me` batch. Hold **Meter kit** to wait for the old batch to arrive, and you can observe the menu collapse and touch cancellation functions. After adding `er`, a new candidate for `meter` will appear.

The `//examples/android:search_results_ui_test` is run using the navigation APK and device parameters. Tests include checking the delayed candidate checks, the submission count after releasing the selection, selecting the **Meter sensor**, using Ctrl+Z to undo the selection, and submitting the query with Enter. The results are `search-result-selected.png` and `search-query-submitted.png`. `//examples/android:navigation_parity_test` uses the same interface as AOT and the interpreter.

## Anchored popups

From **Open menu** to **Open popup** in **XRack Navigation**. Use **Show actions** to open the pop-up layer, and click on **Move anchor** within the pop-up layer to move the anchor point to the lower right. The pop-up layer will follow the anchor point, and if there is not enough space, switch to the upper part. After moving, use **Apply action** to verify the new touch area.

In normal mode, clicking on **Count outside** will close the pop-up and increase the background count. When **Modal popup** is enabled, the same contact will close the pop-up, and the background count remains unchanged. After testing by pressing the Android back button to close the pop-up, pressing Enter confirms that the anchor point has regained focus on the keyboard. Running `//examples/android:popup_window_ui_test` using the same navigation APK and device parameters results in `popup-flipped.png` and `popup-back.png`. The host's `//examples/android:navigation_parity_test` will also be restored to its layout and focus.

The same device target will also execute the desktop windowless pop-up feature. The output `popup-replay-comparison.json` includes a parallel record of AOT on the desktop, the desktop interpreter, and four checkpoints for Android, including the anchoring direction of the pop-up, actions, and the count of closures, as well as the result of reopening with Enter after returning. The Android values are read from the actual device screen, while the desktop values come from the runtime scenario and layout.

## Touch menu bar

In **XRack Navigation**, from **Open menu** to **Open commands**, touch on point **Commands** to open the menu bar and pop up a layer. The touch line height of both the main menu and **View mode** sub-menus is 44 logical pixels. **Compact**, the toolbar buttons, and Ctrl+2 update the selected value and toolbar status through the same command group. **Lock modes** disables the command entry within the group.

Run `//examples/android:command_menu_ui_test` using the navigation APK and device parameters. Test by measuring the line height with a screenshot, using left and right Ctrl keys to trigger different commands, checking the number of calls and order of commands and command groups, and verifying the disabled shortcut keys and menu items after locking. The back button retracts the submenu, main menu, and workbench in sequence. The screenshots are for `touch-menu-submenu.png` and `touch-menu-complete.png`. The host's `//examples/android:navigation_parity_test` is compared with the actions and line height of the two backends.

## Timers and progress

In the navigation example, **Open scan** opens the sampling panel. **Start scan** starts the repeating timer. It pauses after two samples. **Continue scan** resumes until there are four. The horizontal `ProgressIndicator` and circular `Spinner` display the same progress. **Queue report** starts a one-shot timer and `BusyIndicator` spins while waiting. Back closes the panel and cancels scheduling. Reopening retains progress and reschedules a pending report.

Run `//examples/android:scan_ui_test` using the navigation APK. Device testing involves direct sampling and image capture, checking empty tracks, half-completed tracks, full progress, and busy arcs. These elements rotate and disappear after completion without any new inputs. When reporting the queue, press Home in the background to wait for the original timeout period, then return to check that the report is still in queue, the sampling progress is retained, and one delivery is completed in the foreground. `//examples/android:navigation_parity_test` uses the same `.xr`, with a controllable clock to check the precise expiration boundaries of AOT and the interpreter, as well as the scheduling and single callback order after shutdown. Device captures are denoted as `scan-halfway.png`, `scan-report-pending.png`, and `scan-report-complete.png`.

## Focus scopes and key routing

In the navigation example, **Open focus** opens a input panel composed of two nested `FocusScope`s. **Enter fields** focuses on the input box used last time. When the first entry or the memo box is disabled, it will focus on the number box. Tab and Shift+Tab switch between numbers and memos. When pressing X, the outer layer captures first, followed by the inner layer intercepting. The input box retains its original value. When pressing F2, the event is first captured, and then the inner layer bubbles to the outer layer. After the focus leaves the scope, F2 no longer triggers this set of processors.

Run `//examples/android:focus_routes_ui_test` using the navigation APK. Test by sending keys through the Android input distributor, verifying the reverse focus switching with left and right Shift keys, and checking the system keyboard display after hiding and restoring the foreground. Also, test the focus return after disabling the old target. `//examples/android:navigation_parity_test` uses the same `.xr` as a reference for comparing AOT and the interpreter. Device screenshots are `focus-key-route.png` and `focus-disabled-fallback.png`.

## Layout direction and wrapping

In the navigation example, **Open layouts** uses GridLayout, FlowLayout, and FlexboxLayout in the same panel. **Mirror rows** switches to RTL mode, while **Narrow rows** reduces the available width of Flow and Flex. `row-reverse` and `layout-order` adjust the display order of Flex.

Run `//examples/android:layout_workshop_ui_test` with the navigation APK. The device example reads the positions of the rendered buttons, checks the mesh buttons at the same physical point before and after the change, and confirms that the button on the second row can still be clicked when the width is narrow. Also, verify the Flex focus order using Tab and Enter. The host uses the same `.xr` to compare with the AOT and interpreter. The screenshots are `layout-wide-ltr.png` and `layout-wrapped-rtl.png`.

## State transitions

In the navigation example, **Open motion** opens the animation panel. **Deploy tile** uses a state-overlay component to adjust the position, width, and text of the instance. The position and width transition over a period of ten seconds. When expanded, click on **Widen base** to modify the base width, and when collapsed, it returns to the updated width.

Run `//examples/android:motion_ui_test` against the navigation APK. The test measures transition bounds from screenshots, clicks an area covered only during the transition, verifies that the old position stops responding once the animation finishes and checks the restored area. `//examples/android:navigation_parity_test` compares AOT and interpreter execution of `.xr` and verifies position continuity on reversal. Screenshots are `motion-halfway.png`, `motion-returning.png` and `motion-restored.png`.

## Color and font pickers

The Settings page of XRack Navigation provides options for selecting colors and fonts. The color selector supports hexadecimal notation, channel values, and HSV color palettes. After confirmation, the color choices will be applied to the page. The font selector utilizes the Android font library, allowing you to choose between different font families, sizes, weights, and styles.

Run `//examples/android:theme_ui_test` using the path of the navigation APK. The parameters are the same as those used in the navigation device test. The test involves replacing content in the edit menu by long pressing, checking that invalid hexadecimal values cannot be confirmed, updating the color palette through dragging, retaining the original values, and verifying the native window color blocks' pixel values. The font selection is based on Roboto from the real directory, and the font size, weight, and italic style are also adjusted. The test also checks whether the operation buttons remain visible on the keyboard when the IME is displayed, and whether the operation area is visible when the screen is in landscape mode.

The operation buttons for the color and font sliders remain visible. When the content exceeds the space available, scrolling is allowed. For `XRackActivity`, the actual IME area is notified to the native window. For Android 30 and later, IME WindowInsets is used, while for versions 26–29, a visible window rectangle is used for estimation. The relationship between the available window area and the keyboard can be found in [Android IME Documentation](https://developer.android.com/develop/ui/views/touch-and-input/keyboard-input/visibility). The current device compatibility is still limited to Android 34 arm64 simulator. If the IME candidate area only marks existing text, marking can be completed by long pressing. Unsubmitted pre-edits are still retained. The text areas of SpinBox and DoubleSpinBox also support long-pressing to select characters and editing menus, and the arrow area continues to function with step-by-step operation.

`//examples/android:theme_parity_test` compares with AOT and the interpreter's drafts, invalid inputs, rejected old sessions, and integer submissions. It also checks whether the editing fields can be scrolled when in narrow-screen or landscape mode. Device tests output `theme-color.png`, `theme-font.png`, `theme-landscape.png`, and `theme-result.png`.

In **Settings**, setting **Follow system** allows the navigation example to follow the Android system's color scheme. The Manifest of the example declares handling for `uiMode` changes. The Rust host reads the resource configuration of the Activity after receiving the window configuration event, and redraws the window that follows the system's color scheme. Run `//examples/android:system_appearance_ui_test` with the navigation APK. Test switching to the system's dark mode, sample the window background and button colors, check the results of switching back to the fixed light color scheme and re-following the system's settings, and ensure that the count on page **Overview** remains unchanged during the transition. Restore the original night mode at the end of the test. The outputs are `system-theme-dark.png` and `system-theme-light.png`.

## Keyboard shortcuts

The Android platform layer tracks the left and right keys: Ctrl, Shift, Alt, and Meta. The state is cleared when the window is lost focus or suspended. The Edit key will revert to its original function as a named key, and the control characters from Ctrl+A–Z will return to their shortcut identities. The text payload of shortcut events will not be stored in the edit properties. The printable characters produced by AltGr will continue to use the IME mapping.

Android may delay the release of the previous shortcut button event until the next click. The release of the button does not interrupt the ongoing touch gesture, so clicking the button after the shortcut will still trigger normally. The platform host unit tests cover this interleaved sequence, and device testing will also test switching between pages after selecting all the read-only text.

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/android:app //examples/android:navigation_app
apk="$(cd bazel-bin/examples/android && pwd -P)/app.apk"
navigation_apk="$(cd bazel-bin/examples/android && pwd -P)/navigation_app.apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false --nocache_test_results \
  --test_env=DEVELOPER_DIR \
  --test_arg=--serial=emulator-5570 --test_arg="--apk=$apk" \
  --test_arg="--navigation-apk=$navigation_apk" \
  //examples/android:keyboard_ui_test
```

The test involves injecting key combinations through the Android input distributor. It checks the functionality of Ctrl+A/C/X/V, Ctrl+Z, Ctrl+Shift+Z, Ctrl+Y, and Shift+Left Arrow for selecting text. It also verifies that the read-only editor can copy but not cut, paste, or undo text. The test also examines the count of independent `Shortcut { sequence: "Ctrl+K"; … }` hotkeys in the navigation example. The test also demonstrates switching to the desktop when Ctrl is held down, and restoring the window after releasing it. It is checked whether the regular K will continue to trigger the shortcut keys. `keyboard-shortcuts.png` and `keyboard-action.png` save the final state. The AltGr character is still covered by the host tests, and no verification has been done using a physical keyboard to test different keyboard layouts.
