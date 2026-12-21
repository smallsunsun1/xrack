# Pocket Tasks

[Pocket Tasks](touch.xr) shares task data and UI with the Android example. In portrait it stacks the task list and editor. In landscape it uses a two-column layout. On macOS, `xrackc` generates Rust. Bazel cross-compiles the static library with `rules_rust` and packages the app with `rules_apple`. UIKit handles windows and input. XRack renders with wgpu and Metal.

The accessibility tree exposes each visible task’s title, location and status. Activate a pending task to complete it, or a completed task to reopen it. A scroll action on a visible task advances its list and exposes newly visible rows.

Long pressing a task row will open the context menu. Tap **Mark complete** to complete the task, or click **Reopen task** in the completed tasks list to reopen it. The status of the task remains unchanged after releasing the button. The action only becomes effective after selecting a menu item. A short press can still switch the status of the task. Swiping on the task row will scroll through the list.

Swipe left to reveal the **Complete** for task rows. Completed tasks will be revealed with **Reopen**. The swipe itself retains the task status, and the button must be clicked to submit. You can also swipe right to hide the operation area at the end of the row, or use the accessibility feature represented by **Show actions**.

In **XRack Controls**, use `--swipe-actions` to open **Document actions**. After focusing on **Review document**, you can expand to either side using the VoiceOver operation list. Then, browse the **Pin** or **Archive** next to that line. The second line only provides actions for the right side.

Use `--menu-paging` to open **Menu paging**. In the VoiceOver operation of the **Review commands** button, open the menu, and you can find **Apply review** by paging through the current menu items. After returning to the homepage and opening **Archive filters**, you can page through the sub-menus independently. The target for return is `//examples/ios:simulator_menu_accessibility_test`.

In the **Paging interval** dropdown list of the same example, the item in the middle of the page is disabled. When VoiceOver is enabled, you can scroll past this item to the last page, where **Annual** becomes active. This scroll operation will send the current position to UIKit, while keeping the original **Daily** active. This same regression target also applies to the dropdown list scrolling, boundary conditions, and the option status after reopening.

After connecting the external keyboard, you can use Tab / Shift+Tab to move the focus, and press Enter or Space to activate the button. On the task bar or within a row of buttons, press the left arrow key to expand the operation area, and the right arrow key or Escape to collapse it. Expanding and collapsing the area itself does not complete any tasks. The text box supports using the arrow keys to move the cursor, Shift to expand the selection area, and Command+A to select all items. In iOS `Primary`, Command keys are used for IME shortcuts. When the IME is in character selection mode, the text and candidate selections are handled by UIKit.

When the task is completed or re-opened, the progress bar transitions to the new value over 800 milliseconds. In iOS, by going to "Settings → Accessibility → Dynamic Effects" and enabling **Weaken the dynamic effects**, the progress bar will directly display the new value. Once it is disabled, the animation will resume for subsequent operations. The application also reads the settings again when it returns to the foreground.

You can adjust the font size in iOS settings > Accessibility > Display and Text Size > Larger Font, and then return to the app to check the changes. The text rendering and input selection will use the font size scaled by the system. The simulator can also switch between `xcrun simctl ui <UDID> content_size extra-extra-extra-large` and `large` to restore the default category.

The "Bold Text" on the same settings page will switch the font weight used by the control. You can compare examples in **Appearance settings** interface with English and Simplified Chinese, and ensure that the draft text entered when returning to the application is still retained.

Click **Notes** in the upper right corner to enter the inspection notes. You can enter multiple lines of text using the keyboard, manually input categories, or select from the drop-down list. The notes can still be viewed after switching to **Read-only**. You can return to **Tasks**, or rotate the device, and the notes will remain intact.

In the notes section, you can long-press on a word to select text. Alternatively, you can keep your finger pressed and drag to expand the selection area. After releasing the button, you can still drag the handles at both ends of the selection area. You can also copy, cut, paste, or select all items from the edit menu. The selection can still be adjusted and copied even when the item is read-only.

Use `--selection-scroll` to activate **XRack Controls**. Long press the first line of text, then drag it to the bottom of the editing area and hold it there. The selection will extend as the text scrolls. Stop at the last line to see **End of notes selected**. You can also scroll to the edges by dragging the handle of the selected area. `//examples/ios:simulator_pointer_drag_test` overrides the default behavior of dragging and releasing the selection.

When UIKit moves the cursor directly or changes the selection, XRack will synchronize the update of the selection binding and drawing. Only when the selection is changed, `edited` will not be triggered. Use `--native-selection` to start XRack Controls, and click **Focus line** and **Focus notes** respectively. You can observe the cursor, selected text, and number of edits in single-line and multi-line examples. The host converts the UTF-16 position of UIKit to the UTF-8 byte offset for example display. When the selected text is entered, the candidate word is displayed in the original selection. The candidate word can be updated repeatedly, and only after confirmation will it replace the original text and increase the edit count. When typing a group of characters, click **Replace line** or **Replace notes**. The application will write the new value and end the current group of characters, with the input box remaining focused.

When UIKit requests to undo or redo the current input field, it uses the same text history as the XRack editing menu. There is an independent history for single-line and multi-line input. Focusing changes the status of undo requests, and these commands are paused during character grouping. UIKit's word selection, selecting all items, cutting, copying, and pasting also use the same editing state. These commands are paused during character grouping, and cutting and copying are not allowed for password fields. The availability of paste depends only on the type of clipboard, and the content is read only when pasting.

After copying text from other applications, you can select **Paste** in the remarks or task input fields. When the iOS permission dialog appears, clicking "Allow to paste" will replace the original selection. Clicking "Deny" will keep the original text intact.

Use `--clipboard-authorization` to activate XRack Controls. You can test the cross-application paste feature separately. Copy text from one application and paste it into another application. Return to the example by clicking **Select emoji** and **Paste into selection**. After consent, the original selection will be replaced. Click **Undo edit** to restore the original text. If you refuse, both the original text and the selected area will remain intact.

After VoiceOver is enabled, when **Paste destination** enters the editing mode, you can select options such as "Select All", "Copy", "Cut", "Paste", "Undo", or "Redo" from the "Actions" menu. The available actions may change depending on the current section and editing history. `//examples/ios:simulator_native_actions_test` uses UIKit to validate these actions, including selections with emojis and password input restrictions.

Use `--edit-menu-escape` to launch **XRack Controls**. Select and hold the draft text to open the editing menu. Press Escape or slide the cursor from the starting edge of the screen to hide the menu. The text, selection, and dialog boxes will remain visible. HID returns to using `controls_simulator.ipa` and `--test_arg=--edit-menu-escape`. The accessibility features of UIKit are handled by `//examples/ios:simulator_edit_menu_escape_test`.

In the same example, click **Select draft** and **Move draft** simultaneously. Then, hold down the button to open the menu. The draft field will shift to the right later, and the native menu will move along with the selection. The return of the dedicated UIKit feature will also cause changes in the layout after the menu opens, followed by the closing sequence.

The two native tests each have their own Clipboard Fixture installed in the new simulator, and users are prompted to choose whether to allow or deny the permission through the system authorization window.

```sh
bazel test --config=ios-sim --local_test_jobs=1 --test_timeout=360 \
  //examples/ios:simulator_clipboard_allow_test \
  //examples/ios:simulator_clipboard_deny_test
```

On the notes page, click **Import** to select `.txt` and `.md` with the UTF-8 encoding from the "Files" section. After selection, a system prompt will display the number of files. Click **Yes** to merge the selected files and replace the current notes. Click **No** or **Cancel** to keep the original notes. In the example, a maximum of 64 KiB is read. If the reading fails, the original notes will still be retained. The example also allows access to the user's own "Documents" directory, enabling the use of **On My iPhone** from "Files" to provide local test files.

Click **Folder** to enter a directory from Files, and then click **Open**. For example, merge the UTF-8 files in the first level of the directory, namely `.txt` and `.md`, based on the file name order. The total size of the merged files cannot exceed 64 KiB. The changes will only take effect after all files have been successfully read. If the editor cancels the operation, leaves the directory empty, encounters a read failure, or the notes are modified during the reading process, the editor will retain the current content.

After writing the notes, click **Share** to share the current text with the iOS sharing panel. Click **Save to Files** to save the UTF-8 text as `inspection-notes.txt`. For example, you can keep the temporary source file in the Files panel, and then clean it up automatically. Both saving and canceling will retain the content in the editor.

Click **Readings** to enter the number of samples, pressure, and temperature offsets. The three items are entered using a keyboard with integers, a keyboard for decimals, and a keyboard that can accept negative numbers. The pressure field is displayed as decimals separated by commas, and the English dot notation on the keyboard can also be used normally. After entering the draft, simply click the step arrow or use the up and down keys on the external keyboard to submit the value after the draft step. Click **Done** or switch to another item to submit the input directly. The values that have been submitted are displayed at the bottom of the form.

The **Readings** below shows the **Code**, **Reading**, and **Find** in a single-line form. The number must have at least two digits, and the value must be between 1 and 10. The **Done** on the numeric keyboard, the system search key, and the external keyboard's Return share the same submission rule. After a successful submission, the corresponding keyboard can be folded up. If the verification fails, you can continue editing. The results are displayed below. The **New task** on the task page can also be added by using the soft keyboard.

At **Readings** and **Contact details**, you can try the keyboard for email, phone number, and website. The **Next** of the email keyboard submits the current value and moves to the phone field. After filling in the phone field with at least three characters, the **Next** of the toolbar will move to the website keyboard. The website keyboard provides `/`, submits with **Done**, and then the keyboard is dismissed. Phone numbers with country code and separators can be retained as they are.

The phone field can also be submitted using **Previous field**, and then the result can be sent to the email. When only a single number is entered, the toolbar will retain the focus on the phone and the draft status. The **Next field** on the email toolbar can be used to return to the phone field. The forward button for the URL field is not available at the end of the form.

When entering contact information, the keyboard can be rotated to landscape mode. The pop-up layer tightens the internal margins when the available height decreases. The form scrolls within `ScrollView`, and **Next** will bring the target fields to the top of the keyboard. After retracting the keyboard, you can continue to check the filled fields or close the form.

**Readings** can scroll. When editing **Reading** and the interface is rotated to landscape mode, the input field will automatically scroll to the top of the Done toolbar, preserving the original input and focus. When the keyboard takes up space, the date, time, and submission results can still be scrolled to access.

In **Readings**, after opening the soft keyboard, dragging the form will hide the keyboard and **Done** toolbar, while the draft and field focus are retained. Clicking **Reading** again allows continued input. The example shows that `dismiss-keyboard-on-drag` is enabled in the form's `ScrollView`.

On the iPad, you can also click the "Hide Keyboard" button of the system. Both the phone and multi-line notes will retain the current draft and editing focus. The keyboard will remain hidden when the screen is rotated. Clicking the field again will allow continued editing. When running the HID test using the iPad simulator, adding `--test_arg=--keyboard-dismissal` can verify these two paths.

On the iPad, edit the **Find**. Drag the floating keyboard back to its original position in the input field, and the form will temporarily remove the content. After dragging the keyboard away, the input field will return to its original position. The following HID test can be run using the iPad mini (A17 Pro) simulator. Combine `--test_arg=--floating-keyboard` to verify this scenario.

Tap the current date or time in **Readings** to schedule an inspection. The calendar allows leap days and disables weekends. The time picker has wheels for hours, minutes, seconds and AM/PM. Confirm a time between 08:00 and 18:00. With Reduce Motion enabled, a released wheel snaps to the nearest row. During deceleration, Tab to **Save time** and press Return or Space to accept the visible row. Select **Cancel** or press Escape to keep the previous value. In landscape, action buttons move beside the calendar when space permits.

## Build and run

Run from the repository root on an Apple Silicon Mac. Install a compatible Xcode and an iOS 18.2 or later simulator runtime. Bazel discovers Xcode through `host_xcodes`. If you have several installations, choose one with `xcode-select`.

With the iOS 27 SDK, include `//platforms/ios:host/SceneInfo.plist` in `ios_application.infoplists`. The file declares the application scene. XRack attaches its UIKit window when the scene connects and uses scene-local coordinates and activation notifications. For a custom Xcode project, merge `UIApplicationSceneManifest` into Info.plist.

The XRack scene delegate forwards foreground and background events and incoming links. Pocket Tasks registers the `xrack-pocket` scheme in Info.plist. After installation, run `xcrun simctl openurl <UDID> 'xrack-pocket://notes'` to open Notes on cold launch or in a running app. Use `xrack-pocket://tasks` to return to Tasks. iOS may ask for confirmation the first time a custom link opens. The `//examples/ios:simulator_application_ui_test` target exercises normal launch and deep links.

```sh
bazel run --config=ios-sim //examples/ios:simulator \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

For interactive operation, the matching simulator will be reused preferentially. When a fixed device is required, use `xcrun simctl list devices available` to find the UDID, and then add `--run_env=BAZEL_APPLE_DEVICE_UDID=<UDID>` to `bazel run`. If only the application needs to be opened and the terminal should return to its original state, add `--run_env=BAZEL_SIMCTL_LAUNCH_FLAGS=`. By default, the application log will continue to be displayed in the terminal.

In Xcode 27's Device Hub, if it remains on another device, the simulator UDID that can be printed via the terminal after the application starts can be used to open the corresponding window.

```sh
open "devices://device/open?id=<UDID>"
```

The device and version can be modified according to the `xcrun simctl list devices available` result on this machine. The application package can be built separately using `bazel build --config=ios-sim //examples/ios:simulator`. The actual path of `simulator.ipa` can be viewed using `bazel cquery --config=ios-sim --output=files //examples/ios:simulator`. The unpacked `Payload/PocketTasks.app` can be installed using `xcrun simctl install`, and then launched using `xcrun simctl launch <UDID> dev.xrack.ios-demo`.

### Physical iPhones and iPads

On Apple Silicon Macs, `--config=ios-device` uses the `aarch64-apple-ios` target from `rules_rust` and the `rules_apple` selected in the Xcode iPhoneOS SDK. The application targets use the same source code and the same minimum system version. With `--config=ios-device-check`, three real-machine executables can be built before configuring the development certificate, to verify compilation and linking.

```sh
bazel build --config=ios-device-check //examples/ios:device_binaries
bazel cquery --config=ios-device-check --output=files //examples/ios:device_binaries
```

Independent projects using `xr_mobile_application` can directly build `ios_<name>_device_binary`. Run `bazel build --config=ios-device-check //:ios_app_device_binary` in the root directory of the newly generated project to verify the native entry and dependency links using the iPhoneOS SDK. This target only produces executable files. To package a installable application, please use `//:ios_app` with a signed configuration. For more details, see [Independent application delivery checks](../../docs/mobile.md#check-a-standalone-app-before-distribution).

When installing on the device, first configure the Apple Development signature on the local machine. The Bundle IDs that need to be overwritten for the target device and `.mobileprovision` should be placed in `examples/ios/`. The description files in this directory have been ignored by Git. The Bundle ID for Pocket Tasks is `dev.xrack.ios-demo`, while XRack Controls and XRack Split correspond to `dev.xrack.ios-controls` and `dev.xrack.ios-split` respectively. Use `xcrun devicectl list devices` to check the device identifier, and enable developer mode on the device. [Rules_apple – Real device tutorial](https://github.com/bazelbuild/rules_apple/blob/main/doc/tutorials/ios-app.md) · [Instructions for Apple Developer Mode](https://developer.apple.com/documentation/xcode/enabling-developer-mode-on-a-device)

```sh
bazel run --config=ios-device \
  --//examples/ios:provisioning_profile=//examples/ios:pocket-tasks.mobileprovision \
  --@rules_apple//apple/build_settings:ios_device="<UDID>" \
  //examples/ios:simulator
```

It is also possible to use the same `--config=ios-device` and `provisioning_profile` parameters to execute `bazel build`, thereby generating a signature suitable for the specified device, `.ipa`. Use `bazel cquery --config=ios-device --output=files //examples/ios:simulator` along with the same description file parameters to identify the output. `device_binaries` is suitable for verifying iPhoneOS executable files on build machines without certificates. For development and distribution through the App Store, use corresponding certificates and description files. To publish your application, you need to configure the Bundle ID, application icon, and version information. [Rules_apple – Actual device packaging](https://github.com/bazelbuild/rules_apple/blob/main/doc/tutorials/ios-app.md)

## Tests

```sh
bazel test //examples/ios:touch_parity_test
bazel test --config=ios-sim //examples/ios:simulator_ui_test \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

The first item uses the same `.xr` to test AOT and MLIR interpreters, covering task operations, multi-line notes, editable categories, keyboard navigation for buttons within lines, as well as drafts for dates and time. The second item tests soft keyboards driven by XCUITest, external keyboards, long-press menus, and slideable operation areas. It also checks accessibility elements such as leap years and the exclusion of weekends, horizontal editing of readings, and saving after dragging the time wheel.

For native XCTest, `rules_apple` creates a temporary simulator for each execution, and it is cleaned up after the test is completed. The test app is installed from this build, and the interface and input status also start from the new device. The temporary device uses an English software keyboard to verify multi-line comment input. The simulator model and runtime are still selected through the above Bazel settings. When running keyboard tests only with `--test_filter`, it is possible to add `--test_env=XRACK_XCTEST_PHOTOS=0` to skip the album sample import.

There is another test target for the actual HID button. First, build the IPA for the simulator, and then run it with the host configuration. Testing requires installing fb-idb that supports `ui key --command` and `idb_companion`, and explicitly specifying the test device. It will not operate the applications currently focused on the desktop. Replace the following paths with the actual product and tool paths:

```sh
bazel test //examples/ios:simulator_hardware_keyboard_test \
  --test_arg=--ipa=/absolute/path/to/simulator.ipa \
  --test_arg=--udid=SIMULATOR-UDID \
  --test_arg=--idb-python=/absolute/path/to/python3 \
  --test_arg=--idb-companion=/absolute/path/to/idb_companion
```

If the fb-idb is installed in a separate directory, `--test_arg=--idb-site-packages=/absolute/path/to/site-packages` can be added. Test the installation and verify the executable files in the IPA. Verify tasks such as cursor movement, Command+A, Tab followed by Enter to add tasks, and Escape to collapse the operation area. Also, verify form validation, keyboard collapse, and multi-line line breaks. The search test on the reading page was successful with UIKit accessibility for positioning and clearing buttons. Verify the clearing, undo, and continue editing functions. The test also included completing a task in landscape mode, returning to the application by pressing Home, and checking the process, list, and number of tasks. When Xcode 27.2 was used with iOS 18.2, the hardware key injection and UIKit log callbacks in XCTest affected these two types of tests, so they were executed independently. After the test, the initial state of the example was restored, and the screenshots and accessibility information were saved in the test output.

In the iPhone 16 Pro simulator, it can be verified that contact forms work independently with `--test_arg=--landscape-contact-form`. Test by rotating the screen to landscape mode, and run the form using both hardware click and actual touch. Verify the touch paths by clicking on **Next** on the system keyboard, **Next** on the toolbar, and **Done** on the system keyboard. Also, check whether the focus is retained when the phone number is too short. Both paths should ensure that all three fields are fully visible, the draft state is retained, and the keyboard is dismissed after submission.

### External keyboard function keys

Use `--function-keys` to launch **XRack Controls**. Focus on **Inspection commands**, press F2 to observe the refresh and release counts. After focusing on **Command draft**, F2 and Command+F12 can still be used to execute commands. Use Shift+F10 or the Application key on the keyboard to open the context menu of **Inspection commands**, and then use the direction keys and Enter to invoke **Open runbook**.

When running the above HID regression, replace the IPA path with `controls_simulator.ipa`, and add `--test_arg=--function-keys`.

## Current mobile support

### Split view on iPad

**XRack Split** uses the layout of [Example of a fixed sidebar on the desktop](../split/split.xr). The separator line has a width of 8 points, and the touch target has a width of 44 points. It supports dragging, step-by-step input with an external keyboard, switching layout directions, and saving and restoring dimensions. The movable separator lines will also provide adjustment options and current dimensions in the UIKit accessibility tree.

```sh
bazel run --config=ios-sim //examples/ios:split_simulator \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPad mini (A17 Pro)" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

The same HID test target can be used to verify this application. Replace `--ipa` with `split_simulator.ipa`, select the iPad mini simulator, and add `--test_arg=--split-demo`.

### Mobile controls

**XRack Controls** reuse [Android Control Example](../android/controls.xr). The two handles of the range slider are initially both set to 50. Drag the left handle to adjust the lower limit, and drag the right handle to adjust the upper limit. Each handle provides adjustable accessibility elements for UIKit.

```sh
bazel run --config=ios-sim //examples/ios:controls_simulator \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

In the **Open wheels** panel, the curve card selector **Route cards** provides an adjustable element for UIKit. The current value is the name of the selected card. You can drag to switch cards, and you can also check the disable and mirror options to see their effects on the control.

When using HID test verification, replace `--ipa` with `controls_simulator.ipa`. Use `--test_arg=--range-demo` to verify the dual handle slider, or use `--test_arg=--path-view-demo` to verify the curve card selector.

### Scrollbars

After constructing and installing the **XRack Controls**, you can use startup parameters to open both interfaces of the same [Example of the scroll bar interface](../list/list.xr).

```sh
xcrun simctl launch --terminate-running-process <UDID> dev.xrack.ios-controls --scroll-bars
xcrun simctl launch --terminate-running-process <UDID> dev.xrack.ios-controls --standalone-scroll
```

The first interface connects the horizontal and vertical scroll bars to the same accessible canvas. The second interface uses separate proportion values to move the content. By dragging the slider or pressing the direction keys after focusing, you can see that the interface and the UIKit accessibility values are updated synchronously. HID tests use the same IPA and `--test_arg=--scroll-bar-demo` to verify both interfaces.

### System appearance

Use `--button-shapes` to launch a transparent button example. In iOS, switch to **Button Shapes** under "Accessibility → Display and Text Size". After returning to the application, you can compare the button's outline. The hit area and disabled state follow the original control logic. HID is used again with `--test_arg=--button-shapes`, and the simulator's original settings are restored.

Use `--selection-marks` to start the selection example. Switch to **Differentiate Without Color** on the same settings page, return to the application, and check the underline of the current tab, the checkmark in the dropdown list, and the keyboard highlight outline. HID will use `controls_simulator.ipa` and `--test_arg=--selection-marks` again. Verify the setting switch, option hit areas, and keyboard selection, and restore the simulator's original settings.

After starting **XRack Controls** with `--appearance`, you can switch to **System**, **Light**, and **Dark**. The System mode follows the UIKit appearance. When switching to the system's dark mode, the default control and opened dialog boxes use the current palette, while the input fields retain their draft state.

```sh
xcrun simctl launch --terminate-running-process <UDID> dev.xrack.ios-controls --appearance
xcrun simctl ui <UDID> appearance dark
xcrun simctl ui <UDID> increase_contrast enabled
```

Use the last command to compare the input border and focus indication after enabling "enhanced contrast". The explicitly set color scheme can be used for comparison. Replace the parameter with `disabled` to revert to the normal contrast setting.

In "Settings → Accessibility → Display and Text Size", enable the "Enable/Disable Tab" option. Then return to the example. **Inspection reminders** allows you to switch the status, while **Required reminders** is the disabled state by default. The default track will indicate that it is enabled by a vertical line, and that it is disabled by a circular icon.

Use `--native-actions` to launch the example, and hold down **Review options**. When the menu expands, execute `xcrun simctl ui <UDID> content_size accessibility-extra-extra-extra-large`. You can see that the font size, line height, and the number of visible items all change together. The long menu is scrollable, and the enlarged **Record review** will still be submitted. Reset the font size to `large` to return to the regular size.

When running the simulator on the iPhone 16 Pro with HID regression, replacing `--ipa` with `controls_simulator.ipa` and adding `--test_arg=--menu-dynamic-type` can automatically verify that the menu opens correctly with changes in font size, as well as selecting the last item after scrolling horizontally to the end. After the test, the original system font size should be restored.

In **Review options**, selecting **Inspect popup choices** allows you to experience dropdowns and search suggestions with larger font sizes. HID returns to using the same IPA and `--test_arg=--choice-dynamic-type`, which cover the options for increasing font size, scrolling to the end, and opening the soft keyboard to browse, select, and submit search suggestions.

In **Review options**, select **Manage tabs**. After opening it, increase the system font size to the maximum. This allows you to see the tab bar and the close button as the font size changes. HID returns to using `controls_simulator.ipa` and `--test_arg=--tab-dynamic-type`, covering the current page, keyboard switching to the overflow tab, and touch to close.

After starting with `--native-actions`, the system font size can be adjusted to the maximum, allowing for the observation of the **Review options** button with a fixed height. HID returns to using the same IPA and `--test_arg=--button-dynamic-type`, capturing the button image and performing an action by long pressing the **Record review**.

The **Inspection instruments** table from the same example can be used with `--test_arg=--table-dynamic-type` for larger font sizes. It captures the header and cells with a fixed height, and then verifies sorting, reading entire values, and submitting edits.

Use `--compact-rows` to launch **Inspection rows**, and you can view a standard list with fixed heights, segmented titles, and a hierarchy tree. HID returns using the same IPA and `--test_arg=--row-dynamic-type`, covering selections under maximum font size, as well as expansion, editing, and collapsing functions.

In **Review options → Adjust instrument values**, **Sample transfer** is displayed in stages: partially completed, in progress, and completed, in sequence with **Sensor gain**. UIKit displays the progress percentage according to the system's regional format. When the progress is unknown, the element's name is retained, and the old percentage is cleared.

Use `--compact-toggles` to launch **Inspection toggles**, and you can see checkboxes with a fixed height, switches, and Arabic radio groups that scroll from right to left. When the font size is larger, the control height is adjusted accordingly, and the parts that exceed the width are represented by ellipses. UIKit still provides the full names. HID is used again with `controls_simulator.ipa` and `--test_arg=--toggle-dynamic-type`, to verify touch selection, keyboard switching, and disabled states.

Use `--modal-titles` to launch a title example. A narrow dialog box will arrange the title in two lines when space allows. A shorter drawer will limit the font size of the title, leaving space for action buttons and ending with ellipsis when necessary. UIKit provides complete titles and separate action buttons. HID is back to using `controls_simulator.ipa` and `--test_arg=--modal-title-dynamic-type`.

Use `--group-titles` to view the expanded panel of large font sizes and RTL selectable groups. When space allows, titles can be displayed in two lines, both of which belong to the same clickable title area. UIKit retains the full title, and child controls will still update with the expanded or selected state. HID returns to using `--test_arg=--group-title-dynamic-type`.

Enter the query in the **Inspect popup choices** of the iPad mini. Drag the floating keyboard to the suggested list. The pop-up will move outside the keyboard, but you can still touch and select the suggestions and submit them. After moving the keyboard away, the pop-up that was not closed will return to its original position. HID is now using `controls_simulator.ipa` and `--test_arg=--floating-keyboard-choices`.

In **Pocket Tasks → Open readings**, open the date or time selector, and then increase the system font size. In HID, we are returning to using `simulator.ipa` with Pocket Tasks, and adding `--test_arg=--picker-dynamic-type`. Verify that the calendar can still display leap days even when the font size is increased, and also verify that it works correctly when scrolling horizontally with the mouse wheel at the maximum system font size.

Windows without a specified `layout-direction` will follow the layout direction set by UIKit. When the direction changes, the horizontal layout, sliders, and accessibility positions use the same new layout. Using `--system-direction` to launch **XRack Controls** can help you understand the operations described in the system's documentation and the explicitly set sequence of actions from left to right.

### Pull to refresh

Use `--pull-to-refresh` to launch **XRack Controls**, and open the **Inspection feed** example that shares the same interface as the desktop. Scroll down from the top of the list, then release the button. The example simulates asynchronous loading with a timer, and the number of completed refreshes will increase after the prompt disappears. You can also use the **Refresh** button, or focus a row in VoiceOver and select **Refresh** from the action list. The native feature returns to the target `simulator_refresh_accessibility_test`, and you can continue to refresh from other rows after the operation is completed.

After VoiceOver is enabled, the status text during the start and completion of the refresh process will be displayed with a lower priority. The count displayed when the example is first opened will remain silent. The example uses `accessible-live` to set the priority of `Label`.

```sh
xcrun simctl launch --terminate-running-process <UDID> dev.xrack.ios-controls --pull-to-refresh
```

### Reorder a list by touch

Use `--reorder-list` to launch **Pocket Tasks** and open **Inspection order**. Tap a row to mark and select it, and scroll quickly through the list. Hold a row and drag it to another row. Release the button to adjust the order of models using `Model.move`. The selected items and markers follow the original record. The up and down buttons at the end of a row can also move that row, and provide a full description of the operation to VoiceOver.

When VoiceOver paginates, the original line where the focus follows is still visible. After the original line is scrolled out, the page scrolls forward to continue reading from the first line of the new viewport, and when scrolling forward, it continues reading from the last line. `//examples/ios:simulator_list_scroll_test` checks the virtual line update and selection status through the UIKit scroll callback.

Drag **Pump pressure** to the bottom of the list and hold it. The list will scroll to show subsequent entries such as **Cooling fan**. Hovering over the edge will not trigger any changes to the model. Release the mouse when you reach the last row, and the previously marked **Pump pressure** will be moved to the end of the list. The example demonstrates how to enable edge scrolling using `drag-auto-scroll`.

```sh
xcrun simctl launch --terminate-running-process <UDID> dev.xrack.ios-demo --reorder-list
```

### Pick an image from Photos

Use `--choose-photos` to launch **Pocket Tasks**, and click **Choose photos**. At most, four images can be selected at a time. Swipe left or right to preview or use the page number control. Photos are displayed in the order they are selected. Click **Save original** to save the current original image. When multiple images are selected, use **Save all** to copy the entire batch of original images to Files. The previous image will only be replaced after the import is complete. When canceling, the current preview and page number will be retained. The simulator test will add PNG and HEIC samples to the temporary album. The preview is generated by ImageIO.

When saving, navigate to the target directory in "Files" and click "**Open**" to confirm. When saving repeatedly, a copy with the same name will have a numerical suffix. Click "**Share originals**" to transfer the current batch of original images to the system's sharing panel. After closing the panel, you can continue browsing the current page.

```sh
xcrun simctl launch --terminate-running-process <UDID> dev.xrack.ios-demo --choose-photos
```

### Reload the notes directory

Click **Folder** in **Notes**, and select a directory that contains `.txt` or `.md`. After successful reading, Pocket Tasks will remember this directory in its private storage. When the app is restarted, you can click on **Reload last folder** to retrieve the latest content in the directory. If the bookmark expires or the authorization is revoked, you can click on **Folder** to choose again.

When using the trial directory and sharing panel, you can add `--initial-note "Pump inspected"` at the end of the `xcrun simctl launch` command to pre-fill the notes.

Click **Export bundle** and select a directory in "Files". Then, use `DesktopWindow::export_files` to export `inspection-notes.txt` and `inspection-summary.txt` at once. Existing files with the same name will be retained, and each copy will be numbered with a suffix.

Clicking **Share files** will use `DesktopWindow::share_files` to send these two files to the iOS sharing panel.

### Queue system panels

Use `--native-panels` to launch Pocket Tasks, and click **Open panel queue**. After `.xr` and `MessageDialog` are opened, Rust will simultaneously request access to the Files directory selector, the system album, and the sharing panel. Close the panels in order, and the page will display the results of each request.

Click **Open timed panels** to observe the behavior of Rust when it stops waiting. The files export and sharing panels open in sequence, and each panel closes automatically after it has been used. The final confirmation box indicates that the queue can still process new `.xr` dialogs.

Click **Open page notice** or **Open page Files** to enter the inspection page, then click **Show inspection dialog**. After the page is removed, the system panel will automatically close, and a window-level message box will appear.

### System color picker

To start Pocket Tasks using `--native-colors`, click on **Edit marker color**. The color of the inspection mark can be adjusted using the available system meshes, spectra, or sliders. The temporary color blocks and **Preview** color values will be updated during the editing process. After closing the color panel, the final colors can be submitted. Uncheck **Edit opacity** to adjust the RGB values and retain the original transparency.

### Mouse and trackpad on iPad

Use `--ipad-pointer` to launch Pocket Tasks. Moving the pointer to **Inspect sensor** will show a hover feedback. Right-clicking, Control-clicking, or long-pressing the button will open the menu. Selecting **Open sensor log** will display the **Sensor log opens** count. A regular click will only update the **Inspections** count. Moving the pointer to **Inspection log**, and using the scroll wheel or two-finger scrolling can browse the inspection records. The list also supports finger dragging.

By holding down the Command key on **Inspection log** and scrolling, you can switch the font size of the record while maintaining the scroll position. When releasing the Command key, the scroll continues to browse the record. `//examples/ios:simulator_pointer_scroll_test` will bring the modifier keys and the standard scroll sample into the UIKit bridge. `//examples/ios:simulator_pointer_test` covers the simulator's mouse scrolling, right-clicking, Control-clicking, and touch operations.

By turning on XRack Controls for **Open gestures**, you can use the trackpad on **Gesture canvas** to pinch or rotate. These two actions can be combined. The operation will be retained if held, and canceled when the focus is lost. This panel can also be controlled directly with two fingers on the touchscreen, while still being able to tap **Tap pad** with one finger.

Use `--pointer-styles` to activate XRack Controls. Move the cursor to **Inspection name** to see the native text cursor. Move to the two-column handles to see the horizontal or vertical arrow. Move to the **Align sensor** area to see the crosshairs. When the cursor moves to the regular button, the system cursor will be restored. You can drag the mouse button to adjust the columns or select text. Double-click on a text to select a word, and triple-click to select the paragraph. A single-line input box will select the entire line. Click **Click or tap here** to see which input comes from the mouse or touchscreen.

### Context menus and table row actions

Use `--native-actions` to open **Inspection instruments**. When focusing on the **Instrument** or **Location** header, you can move columns left or right from the VoiceOver operation list. The active actions for the **Instrument** header are still used for sorting.

After selecting **Resize table headers**, the width of the **Instrument** header can be adjusted using accessibility. The height of the row headers can also be adjusted. After sorting, the adjusted row height will be retained for the original record.

**Inspection queue** shows the context menu and movable table rows. Long-press **Review options** or use the **Show context menu** on VoiceOver to open the menu. When VoiceOver is enabled, the focus of a row header can be moved up or down in the "Actions" rotor. Click **Instrument** to switch between ascending and descending order, and click **Clear sort** to restore the original order and re-enable manual scrolling. When VoiceOver is enabled, the column header will read out the current order and prompt for the next step. **Location** allows cell editing in columns. Click the cell or select **Edit cell** in accessibility operations to modify the draft using the UIKit keyboard. You can submit with **Save edit**, or cancel the action with **Cancel edit** or the system's accessibility options. The **Inspection hierarchy** below can be expanded by clicking the triangle, or operated using **Expand** and **Collapse** on VoiceOver. After expansion, you can edit the notes for child nodes.

In the **Review options** menu, select **Manage tabs** to try out the tab closing feature. When closing **Results**, keep **Draft** open. After closing the current **Draft**, return to the fixed **Pinned** page. The **Browse narrow tabs** in the same menu will open a narrow tab bar. You can initiate accessibility scrolling by sliding the tab or using the close button, allowing you to browse the subsequent tabs. Focus on **Draft**, and in the VoiceOver operation list, select **Move tab right** to verify that the tab automatically scrolls when it moves to the overflow area, while the current page remains **Overview**.

In the same menu, **Inspect cards** demonstrates `SwipeView`. When scrolling horizontally on **Card summary** or **Card notes**, it will switch to the next available card. Vertical scrolling allows you to browse the content of the first card. Use **Mirror cards** to switch the direction of horizontal scrolling.

**Read service log** demonstrates nested scrolling. When the focus is on the shift text, horizontal accessibility allows scrolling horizontally to view the shift details, and vertical scrolling allows viewing the entire record. First, switch to **Night shift** horizontally, then scroll vertically to **Parts replaced**. Click the system status bar to return to **Shift notes**. The shift area remains at **Night shift**.

**Report page controls**: Demonstrates synchronization between `PageIndicator` and report pages. UIKit reads the current page and total number of pages. When adjustment is enabled, it can navigate to the previous or next page. This example draws page points from right to left, and accessibility features adjust according to the logical page order. The page number can still be read after **Lock page changes**.

The main title of **Inspection queue**, as well as **Shift notes** and **Parts replaced** visible in **Read service log**, are denoted using the `accessible-heading-level` hierarchy. When VoiceOver is enabled, you can navigate through the chapters by pressing the "Title" arrow. Scrolling through the log will update the currently visible titles.

**Disclosure controls** demonstration supports foldable titles and checkable groups. When **Advanced options** is expanded, **Network details** can be executed. Switching between **Optional settings** can enable or disable **Test settings**.

**Open tools drawer**: Open **Inspection tools** at the bottom. It can also be opened by swiping up from the top of the Home bar, or closed by sliding down from the upper edge on the inside of the drawer.

```sh
xcrun simctl launch --terminate-running-process <UDID> dev.xrack.ios-controls --native-actions
```

The XCTest in the host directly executes UIKit custom actions, such as verifying menu callbacks, row movement, identity recording, invalidation of old actions, and reading column sorting data and next-step prompts. Running HID tests with this application package and adding `--test_arg=--native-actions-demo` can also help analyze the column headers, cell and row movement directions in system-level snapshots.

```sh
bazel test --config=ios-sim //examples/ios:simulator_native_actions_test \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

### Accessibility dismissal

In **XRack Controls**'s **Review options**, select **Open tools drawer** to view the bottom drawer. When closed, drag from above the Home indicator bar to see the panel preview. When opened, drag downward from the handle, and the controls within the panel will move accordingly. The state returns to its original position after a short drag and release. HID reverts to using `controls_simulator.ipa` and `--test_arg=--drawer-preview`, which capture the screen and accessibility positions before the finger is released.

The application receives `accessibilityPerformEscape` from UIKit, which is used for VoiceOver to cancel the pop-up layer. The host tests the activation of dialog boxes and drop-down boxes using UIKit, and then calls the cancel action from the accessibility container. It checks the cancel callback, the closing of the dialog box, and the option values.

```sh
bazel test --config=ios-sim //examples/ios:simulator_accessibility_escape_test \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

### Login and one-time codes

Use `--native-actions` to launch **XRack Controls**. Long press **Review options** and select **Sign-in fields**. You can use the system keyboard to enter the account email, current password, new password, and verification code. Keep the email field in the account field, and use the numeric keyboard for the verification code field. Next, switch to the next item in sequence. The default input method for the general note field is restored.

`simulator_native_actions_test` checks the content type of the UIKit input fields, the password mask, and the keyboard. It also verifies the input field and focus switching. The system's password and verification codes are recommended to be configured by the device and the application.

### File drag and drop

Install **XRack Controls** on the iPad. Use `--file-drop` to open files shared with macOS and demonstrate drag-and-drop operations. In iPadOS 18, you can select "Split Screen" by clicking on the "⋯" icon at the top of the XRack window when the interface is in landscape mode. Then, select "Files". Drag a PNG or JPEG file into the image area, or drag a TXT or Markdown file into the document area. Both areas will scale with the split screen width. The matching areas will be highlighted, and after releasing the mouse, you can see the number of files transferred and the file paths listed in the original order.

```sh
xcrun simctl launch --terminate-running-process <UDID> dev.xrack.ios-controls --file-drop
bazel test --config=ios-sim //examples/ios:simulator_file_drop_test \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPad mini (A17 Pro)" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

The native test involves submitting a file URL through UIKit's delegate mechanism and handling asynchronous file operations. It checks for type matching, order, content, failure prompts, and successful retries. The file is copied to the temporary directory in the app sandbox, and the path is available until the window closes.

In the iPadOS 18.2 simulator, Markdown files dragged from "Files" sometimes only provide displayable metadata. If the system file provider returns a readback error, an example shows the reason via `files-failed(reason)`, and the last received batch is retained. A prompt will appear to clear after the next batch is successfully received. Markdown can also be imported via the system file selector in Pocket Tasks on **Notes → Import**.

### Text drag and drop

On the iPad, open **XRack Controls** and another app that supports dragging text. Use `--text-drop` as an example. Drag the selected text to **Drop title** or **Drop notes**. The text will be inserted at the cursor position, and the entire drag and drop operation can be undone. Multiple pieces of text are connected by line breaks. Read-only fields and disabled fields will refuse drag and drop. Continuing to edit during the waiting period will also make previous drag and drop operations ineffective.

```sh
xcrun simctl launch --terminate-running-process <UDID> dev.xrack.ios-controls --text-drop
bazel test --config=ios-sim //examples/ios:simulator_text_drop_test \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPad mini (A17 Pro)" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

Use `--text-drag` to launch **XRack Controls**, click **Select sample**, long-press the highlighted content and drag it to another app in the split-screen. The system will copy the selected plain text. Release the mouse button after long-pressing to open the edit menu. Single-line, multi-line, and read-only input fields can be used as sources. Password fields and IME groups cannot be dragged out. `//examples/ios:simulator_text_drag_test` will actually read the content returned by the UIKit data provider.

### Long-press hints

Use `--touch-tooltip` to activate **XRack Controls**. Tap **Inspect sensor** to increase the number of inspections. Long pressing will display a reading prompt. When you release the button, the number of inspections will remain unchanged. Scroll the record by dragging the mouse up before the prompt disappears. The prompt will close after another touch or after the prompt timeout.

After starting with `--native-actions`, the plain-text prompts of **Review options** will also be provided to VoiceOver. When **Record review** is selected, and then **Review options** is focused, the updated instructions can be read. **Clear sort** uses the `accessible-description` that is declared by the control itself.

### Declarative directory imports

Use `--folder-dialog` to launch **Pocket Tasks**. Click **Import one folder**, open **Pump notes** in Files, and confirm. The example will read the contents of `reports/summary.txt` in the import directory. Click **Import folders** to select a directory and continue adding more. After confirming in the confirmation panel, click on **Import selected folders**. The example will then read the contents of the entire directory. **Cancel** will cancel this batch of imports.

In `FileDialog`, both `select-folder` and `select-folders` copy the selected directory to the temporary directory of the application, and then return it to the local path via `accepted`. When it's necessary to read/write or save data locally, Rust's `DesktopWindow::select_directory()` and `IosDirectory` can be used.

### Dynamic loading and back navigation

Use `--native-actions` in **XRack Controls**, select **Test accessible navigation** from **Review options**. After activating **Record pressure**, point **Load flow tool** will switch to the traffic tool. UIKit will expose the new tool. Once it is uninstalled, the original operations will no longer work.

Enter the details page using **Open inspection detail**. VoiceOver's system return action will attempt to return to the summary page. **Lock return** can prevent leaving. The pop-up window opened using **Open review overlay** will be prioritized for returning, and can be closed using **Dismiss review overlay** during locking. `//examples/ios:simulator_native_actions_test` calls the accessibility interface of UIKit to handle these behaviors.

On the details page, you can also slide your finger inward from the starting edge of the screen. When dragging, the current page follows the movement of the finger. After a short swipe, the page will reset. After completing the gesture, press VoiceOver to return to the same rules: first handle the pop-up layer, and then execute the page-reset operation. The HID return in the iPhone 16 Pro simulator uses `controls_simulator.ipa` and `--test_arg=--edge-back`, covering short swipes, locking, closing the pop-up layer first, and returning to the root page.

Launch with `--native-actions` and select **Adjust instrument values** from **Review options**. Use VoiceOver to adjust sensor gain, record range, decimal offset and minutes. **Fixed sample count** reads the fixed value. Native XCTest uses the UIKit increment and decrement interfaces to check bounds, independent handles, decimal values and minute wraparound.

### Keyboard input accessories

Use `--keyboard-layout` to launch **XRack Controls**, which can directly open the keyboard settings form. After the soft keyboard pops up, switch to landscape mode. Use **Next field** to switch to the notes section. The text will scroll to display the current field, and **Save drafts** remains available. When the space is short and wide enough, the operation area can be moved to the side of the text. `//examples/ios:simulator_pointer_drag_test` includes this landscape mode return feature.

In the landscape mode of the iPhone SE simulator, when the keyboard only shows the input toolbar, you can drag the same form. The **Next field** remains available, allowing you to continue using the external keyboard for input and saving data.

Use `--native-actions` to launch **XRack Controls**, and open **Configure keyboard assistance** from **Review options**. The title input field automatically capitalizes the first letter of each word. You can switch to all capitals using **Use identifier keyboard**, and turn off autocorrect and spell checking. The keyboard will switch between modes after submission.

In **Review note**, you can use Return to wrap the text. After entering at least two characters, you can use **Previous field** on the keyboard toolbar to return to the title, or use **Next field** to go to the access code section. The access code field hides the navigation toolbar, while **Done** and the password keyboard strategy remain intact.

After enabling VoiceOver, you can focus on **Review note** and double-click to edit it. If you fold the keyboard and double-click again, the original draft will be retained. The native call back uses the same UIKit activation method as the VoiceOver double-click.

Open **Write long note** from **Review options** to experience long captions. When the keyboard is docked, typing or moving the cursor will scroll the outer form as needed, keeping the current line above the keyboard. You can scroll the form manually to view other sections, and the next edit will bring back the current line.

On the iPad mini, you can switch the keyboard to a floating mode. Drag it to the cursor over the long notes. The form will make space for the current line, and the keyboard will return to its original position after being moved away. When the English QWERTY keyboard runs HID again, replace `--ipa` with `controls_simulator.ipa`, and add `--test_arg=--floating-keyboard-long-note`.

### UIKit host support

- The iOS simulator can currently run Rust AOT applications. The host reuses the winit window, touch, and lifecycle from UIKit, and renders through Metal. Applications can read the available logical dimensions through `xrack::platform::run_with_viewport`, and adjust their layout based on security zones, rotation, and the position of the keyboard.
- The margin of the system security area and the application settings are calculated separately. In iOS, Core Text is also used to generate the Simplified Chinese font for the system window titlebar, allowing the same layout and selection logic to be applied to notes, task lists, and menus. There is no need to package any system fonts in this example.
- The label and editor use the Core Text drawing system for Apple Color Emoji. By using `--emoji` to launch **XRack Controls**, users can test the input fields and various colored Emojis. `simulator_emoji_test` allows checking individual Emojis, skin tone combinations, and national flags through the actual Metal interface.
- `TextInput`, `LineEdit`, `SearchField`, editable `ComboBox`, `TextEdit`, and `TextArea` use the UIKit text system. XRack displays pre-edited content, receives submitted content and selections, and converts UTF-16 positions to UTF-8 positions used in the runtime. The dock keyboard shrinks the content area, while the floating keyboard retains a full-width content area.
- In **Notes**, long-pressing a text will open the UIKit editing menu. You can cut the selected text and undo it. Even after checking the options in **Read-only**, you can still select and copy the text. The editing menu and the soft keyboard can be displayed simultaneously.
- The external keyboard integrates into the shared input logic through UIKit's press, release, and cancel events. The editor retains the native text input and IME features. Navigation, focus, and Command shortcuts use the control semantics of XRack. The modifier key status is cleared when switching to the background.
- `FileDialog` imports one or more files or directories. `MessageDialog` uses native UIKit alerts. Both use the same per-window dialog queue. The Rust host can use `DesktopWindow` to select and read a directory, present the share sheet or export an existing file to Files. Physical device signing and end-to-end VoiceOver verification remain outstanding. Interpreter tests run on the host.
- [Android Example](../android/README.md) uses the same `.xr` and task model, and runs through NativeActivity and Vulkan on the arm64 simulator. The integration of system input and file panels is still in the future.
