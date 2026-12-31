# Document input and accessibility checks

[UI testing](README.md) · [Draft](../../examples/document-editor/README.md) · [Mobile validation](mobile.md)

Use the same text, section boundaries and expected selections for the model, renderer and system adapter. Record the OS build, locale, input method and version, display scale, fonts, screen reader, device model and XRack revision with a result. A host test cannot establish how a physical keyboard, candidate popup or screen reader behaves.

## Automated coverage

Run these groups from the repository root. The GPU target needs an adapter and system fonts.

```sh
bazel test --config=fast-ui //crates/xrack-runtime:property_test \
  //crates/xrack-layout:layout_test //crates/xrack-platform-winit:async_test \
  //examples/document-editor:editor_test //examples/code-editor:editor_test \
  //tests:control_states_test //tests/mobile:embedded_parity_test \
  //tests/mobile:composition_host_parity_test

bazel test --config=fast-ui //tests:gpu_test \
  --test_arg=text_view_matches_the_painted_caret \
  --test_arg=styled_ime_uses_the_same_mixed_script \
  --test_arg=ime_anchor_respects_the_visible_part \
  --test_arg=styled_editor_uses_the_same_glyph \
  --test_arg=preview_composition_paints \
  --test_arg=selectable_styled_text_keeps_link \
  --test_arg=styled_text_shapes_bidi
```

- [Model and import](../../crates/xrack-runtime/src/input/document/editor_tests.rs) cover grapheme boundaries, style and link inheritance, section identity, image edits, invalid markup and undo. [File tests](../../examples/document-editor/src/storage.rs) verify portable copies, limits and invalid input.
- [Editor identity](../../crates/xrack-layout/src/tests/editor_identity.rs) and [cell editing](../../tests/ui/controls/batch_cells.rs) cover pending input after changing documents, selection or row identity. The [two execution backends](../../examples/document-editor/src/parity.rs) must agree even when both documents have the same text.
- [GPU checks](../../tests/rendering/gpu/gpu_control_states.rs) compare mixed-script preedit against its formatted equivalent and check the anchor in a clipped editor. The committed text and undo stack must stay unchanged until a commit.
- [Desktop accessibility](../../crates/xrack-platform-winit/src/accessibility_text.rs) exposes committed text with grapheme-aligned runs. Test the operating system provider as well as the internal tree. Different platforms expose different subsets of character attributes.

## Comparing with Qt Quick

See [rich text compatibility and interoperability](rich-text.md) for the sample matrix, clipboard scope and follow-up criteria.

The [rich notes scratchpad](../../examples/document-editor/README.md#rich-notes) also exercises two-way editing. Try a reverse selection across an image and a link, change its font size and script, duplicate it and undo twice. Repeat across a list and in a table cell. An explicit RTL paragraph containing mixed Arabic, Latin text and digits should keep the caret, native input anchor and link bounds on the same visible glyphs. In a task list, changing the check should leave the text and link bounds stationary.

Use the same font, logical size, padding, wrap mode and text on both sides. Compare the text at each caret stop and the visual line containing it. Font fallback, shaping and line heights can vary between renderers. The [XRack text controls](../controls.md#text-measurements-and-queries) use the following conventions.

| Qt Quick reference | XRack equivalent | What to check |
| --- | --- | --- |
| [TextInput](https://doc.qt.io/qt-6/qml-qtquick-textinput.html) | `TextInput`, `LineEdit`, `SearchField`, editable `ComboBox` | Compare `display-text`, `preedit-text`, selection, overwrite and cursor placement. XRack redacts password observations even during visual reveal. |
| [TextEdit](https://doc.qt.io/qt-6/qml-qtquick-textedit.html) and [TextArea](https://doc.qt.io/qt-6/qml-qtquick-controls-textarea.html) | `TextEdit` and `TextArea` | Exercise wrapping, content extents, local hit testing, undo and redo. `get-formatted-text` returns a typed range with styles and links. Inspect `Strings.plain-text` and the clipped runs separately. |
| [Text](https://doc.qt.io/qt-6/qml-qtquick-text.html) | `Text`, `Label` and `StyledText` | Compare elision and explicit line limits. Use `StyledText` for markup, selection, link hits and hover notifications. |
| [Accessible](https://doc.qt.io/qt-6/qml-qtquick-accessible.html) | `accessible-labelled-by`, `accessible-ignored`, `accessible-name` | Check the name exposed to the OS after changing the label. Verify two instances of the same component use different labels. |

Convert UTF-16 positions to UTF-8 byte offsets using the same committed string. Include an emoji sequence, a combining accent and a right-to-left run. XRack rounds down to a grapheme boundary. During composition compare displayed text and committed content independently. A replacement remains provisional until commit.

## Live preview and text queries

Run `bazel run --config=fast-ui //examples/document-editor:document-editor -- --text-demo --locale zh-CN`. Repeat with `en-US`. The UI is defined in [editor.xr](../../examples/document-editor/editor.xr).

1. Select a word in the source. Start Pinyin and inspect the replacement, preview and candidate anchor before committing. Cancel and confirm the original selection is intact.
2. Start another composition, switch drafts, then switch back. Check both drafts, including the case where both source strings are identical. No late event from the first draft may change the second.
3. Try a long wrapped draft with Arabic, Chinese, a combining accent and a joined emoji. Resize the window and scroll. Check the caret, candidate anchor and selection handles at both display scales. Allow the native IME to place its popup on either side of the anchor.
4. Point at each link and move to the other link, padding, an overlapping control and outside the window. Activation should only display the destination. Check that copying a selection omits markup and link addresses.
5. Inspect the input's label relationship in the system tree. It should name the visible source caption. A decorative or hidden label must not leave a dangling relation after a refresh.

The shared `TextSurfaceDemo` fixture compares interpreted and generated component state. The GPU probe checks local cursor bounds against the renderer's native anchor after scrolling. Both use synthetic text events. Record actual IME, screen reader and device results separately.

## Windows provider checks

Use a Windows desktop with a configured input method. Check inline text, an indented quotation and a multiline table cell after a merged header. Verify that the candidate exclusion height follows the line containing the marked text in each window. The opt-in [IME test](../../crates/xrack-platform-winit/src/tests/windows_ime.rs) creates two windows on one thread. It submits measured rectangles and reads the composition and candidate forms back from the Windows input context. It checks the scale conversion and window ownership. The test supplies the marked strings itself. Actual candidate selection, prediction and keyboard layout switching need the interactive checks below.

```powershell
bazel test --config=fast-ui //crates/xrack-platform-winit:async_test --test_arg=--ignored --test_arg=windows_ime_rectangles --test_arg=--show-output --test_arg=--test-threads=1 --test_output=all --nocache_test_results
```

Use a Windows host with an IMM input method supporting programmatic composition to verify the native message path. Run the [private desktop launcher](../../examples/document-editor/check-imm.py) with the built test executable.

```powershell
bazel build --config=fast-ui //crates/xrack-platform-winit:async_test
$bin = bazel info --config=fast-ui bazel-bin
python examples/document-editor/check-imm.py "$bin/crates/xrack-platform-winit/async_test.exe"
```

The [composition probe](../../crates/xrack-platform-winit/src/tests/windows_composition.rs) mounts a real rendered window. It creates its own Windows input context, supplies a non-client activation notification on the isolated desktop, and uses IMM functions to set, cancel and complete marked strings. Native window messages pass through winit and XRack's normal editing handler. A supplementary character stays selected through cancellation. Replacing the document with identical content and a new revision must reject the earlier result. The final candidate must inherit bold formatting, produce one edit and undo in one step. This check supplies the marked words and the final Chinese string. It never changes the user's keyboard layout, sends global keystrokes or tests how a particular Pinyin dictionary selects a candidate.

A frame update must leave the window's current input context attached. Repeatedly enabling IME on Windows can restore the default context and interrupt input. An empty result received while cancelling closes the mark. It must never reach a custom editor as an instruction to replace its selection with empty text.

For a separate UI Automation probe use PowerShell 7.3 or newer. Run the build and the query with the same Bazel configuration.

```powershell
bazel build --config=fast-ui //examples/document-editor:document-editor
$bin = bazel info --config=fast-ui bazel-bin
& ./examples/document-editor/check-windows.ps1 -Executable "$bin/examples/document-editor/document-editor.exe"
& ./examples/document-editor/check-windows.ps1 -Executable "$bin/examples/document-editor/document-editor.exe" -Locale zh-CN
& ./examples/document-editor/check-windows.ps1 -Executable "$bin/examples/document-editor/document-editor.exe" -TextDemo
& ./examples/document-editor/check-windows.ps1 -Executable "$bin/examples/document-editor/document-editor.exe" -TextDemo -Locale zh-CN
& ./examples/document-editor/check-windows.ps1 -Executable "$bin/examples/document-editor/document-editor.exe" -RichEditor
& ./examples/document-editor/check-windows.ps1 -Executable "$bin/examples/document-editor/document-editor.exe" -RichEditor -Locale zh-CN
& ./examples/document-editor/check-windows.ps1 -Executable "$bin/examples/document-editor/document-editor.exe" -RichDemo
& ./examples/document-editor/check-windows.ps1 -Executable "$bin/examples/document-editor/document-editor.exe" -RichDemo -Locale zh-CN
```

With `-TextDemo`, the probe reads the accessible name of the source editor and the plain text of the preview. It invokes the HTML button through UI Automation and waits for the HTML link to replace the Markdown links. It does not inject keystrokes.

With `-RichEditor`, the probe creates a temporary linked paragraph, invokes its exposed link, selects a mixed-format range and verifies both Bold and Undo through the native text pattern.

With `-RichDemo` the probe checks the accessible position of an indented quote, the numeric weight of a selected title, cell merge, split and undo. It selects part of the title through UI Automation, toggles bold, inserts an excerpt and exercises undo and redo. It compares the text range geometry after a size change, inline picture insertion, list indentation and return to ordinary text. It inserts a 2 × 2 grid into the first cell of another grid. The check finds the alignment button by its changing accessible name, cycles through top, middle and bottom alignment, then undoes the three commands and the inner grid. It merges and splits the outer cells, adds a row and column, removes the table and verifies the original document through undo. It leaves the system clipboard unchanged. This verifies the Windows provider. Use a screen reader separately to check actual speech and navigation, especially for picture descriptions, task state, table coordinates and mixed-direction lines.

The [probe](../../examples/document-editor/check-windows.ps1) uses a temporary document and restricts window discovery to the process it starts. It checks editable and read-only text patterns, bold and italic ranges, format-unit navigation, mixed scripts, a named image and a working counter toggle. It does not send global keystrokes or change system accessibility settings.

### NVDA on a private desktop

Use a signed portable NVDA distribution with scratchpad support and a local SAPI voice. The test refuses to run if NVDA is already open. It creates an inactive Win32 desktop, a temporary NVDA profile and an editor with fixed sample content. It requests speech only for this editor's process and checks the editor name, role, first line, Bold button and synthesized WAV data. The file-only test synthesizer starts from the silent profile. The files are removed after the check. NVDA's own keyboard navigation, user-specific voices and pronunciation need a separate listening test.

```powershell
$bin = bazel info --config=fast-ui bazel-bin
foreach ($locale in 'en-US','zh-CN') {
  python examples/document-editor/check-nvda.py "$bin/examples/document-editor/document-editor.exe" --nvda "$env:NVDA_PORTABLE/nvda.exe" --locale $locale
  if ($LASTEXITCODE) { exit $LASTEXITCODE }
}
```

## macOS provider, Pinyin and VoiceOver

Run the [macOS probe](../../examples/document-editor/check-macos.swift) in a dedicated interactive test login with Accessibility permission. It inspects the application process it launches, places an accessibility selection over the heading and checks UTF-16 text and screen bounds. Use `--zh` for Chinese UI. For `--pinyin`, select Simplified Chinese Pinyin with the default spelling and candidate order before launch. The probe sends key events only to the new process, requires the committed value to remain intact until Space and checks a single insertion of 你好. Synthetic events can fail to reach a system IME. Repeat the interactive test with a physical keyboard.

For `--voiceover`, start VoiceOver with cursor tracking, selection announcements and AppleScript control enabled in the test account. The probe checks a new spoken phrase for the selected heading while Draft is frontmost. It never activates VoiceOver, changes keyboard settings or saves phrase history. This checks a speech event. Listen separately for pronunciation.

```sh
bazel build --config=fast-ui //examples/document-editor:document-editor
app="$(bazel info --config=fast-ui bazel-bin)/examples/document-editor/document-editor"
swift examples/document-editor/check-macos.swift "$app"
swift examples/document-editor/check-macos.swift "$app" --zh --pinyin --voiceover
```

## Linux provider checks

Build with Bazel. The [AT-SPI probe](../../examples/document-editor/check-linux.py) needs a working display and Vulkan adapter, D-Bus, PyGObject, Python D-Bus bindings and the AT-SPI 2.0 introspection data. Use an Xvfb display with a software Vulkan adapter on a machine without a graphical session. The probe creates a separate session bus, enables the accessibility provider there and inspects only the editor process it launched.

```sh
bazel build --config=fast-ui //examples/document-editor:document-editor
app="$(bazel info --config=fast-ui bazel-bin)/examples/document-editor/document-editor"
python3 examples/document-editor/check-linux.py "$app"
python3 examples/document-editor/check-linux.py "$app" --locale zh-CN
```

Add `--private-display --rich-notes` to run the check on a temporary authenticated Xvfb display and verify the rich toolbar using AT-SPI. The probe inserts a second 2 × 2 grid into the first one, changes the inner cell's alignment and undoes each edit. It then merges and splits two outer cells and restores the source text. It looks up the editor in the child process only.

Both the editable area and read-only preview must expose `06:20` in bold at character offsets `0..5` and `wind` in italics at `6..10`. The provider must expose the image description. Activating the counter through AT-SPI must change the pressed state and the localized description.

### Orca on X11

Use Orca with debug speech logging, Speech Dispatcher, the eSpeak NG module, ALSA's file and null plugins, Xvfb, xauth and xdotool. The probe uses a separate D-Bus session, home, X authority and speech socket. It sends audio to a temporary file. It verifies the actual Orca utterances for focus, two different lines and a selection change, checks the selected AT-SPI range and verifies new non-silent PCM. It does not listen to the user's desktop. The editor changes locale while Orca keeps English role names. On distributions with different module paths, set `XRACK_SPEECHD_MODULES` and `XRACK_SPEECHD_ESPEAK` to the module directory and the eSpeak NG configuration file.

```sh
python3 examples/document-editor/check-linux.py "$app" --orca --rich-notes
python3 examples/document-editor/check-linux.py "$app" --orca --rich-notes --locale zh-CN
```

### X11 with Fcitx 5 Pinyin

The optional `--pinyin` mode starts its own authenticated Xvfb display, a separate D-Bus session, a temporary input method profile and two editor processes. Install Xvfb, xauth, xdotool, Fcitx 5 with its XIM and classic UI modules, the Pinyin engine, Chinese dictionary and language model, a UTF-8 locale and fonts for the test text. A software Vulkan adapter can render the app on Xvfb. The test requires the standard Pinyin choices for `nihao` and `zhongguo`. Supply the inventory sample with `--records` to run the table case.

```sh
bazel build --config=fast-ui //examples/document-editor:document-editor //examples/table:records
bin="$(bazel info --config=fast-ui bazel-bin)"
python3 examples/document-editor/check-linux.py "$bin/examples/document-editor/document-editor" \
  --pinyin --records "$bin/examples/table/records"
```

The test types into its own windows and inspects the actual X11 candidate popup. It checks Latin, Chinese, joined emoji and right-to-left positions against AT-SPI text bounds, checks screen coordinates after a window move, cancels input and switches fields and windows mid-composition. A committed Chinese candidate must inherit bold formatting and undo in one step. Both test rows have the same owner name. Only the second selected row may receive the committed edit.

An XIM server may keep preedit in its popup and omit marked-text events. XRack resets that input context when the editing target changes. The X11 backend sends a spot at the bottom of the caret because the window system drops its height. Backends with rectangle support keep the original caret rectangle.

### X11 with IBus Intelligent Pinyin

Run the same mixed document, window and table scenarios with `--ibus-pinyin`. The probe needs IBus with its XIM bridge, GTK panel, the `libpinyin` engine, `ibus-memconf` and `xprop`. Use the X11 utilities and binaries from the Fcitx check. The following command includes Ubuntu's location for the in-memory configuration service.

```sh
for locale in en-US zh-CN; do
  PATH="/usr/libexec:$PATH" python3 examples/document-editor/check-linux.py \
    "$bin/examples/document-editor/document-editor" --locale "$locale" \
    --ibus-pinyin --records "$bin/examples/table/records"
done
```

The script starts its own X server, private bus, IBus socket and settings service. It changes the Pinyin engine only in that session. With an inline preedit, the committed document stays unchanged and the candidate follows the end of the displayed mark. After Escape the committed character bounds and caret must be available again. The probe repeats the conversion, commits it and compares both popup positions with the final Chinese glyph. It also types four successive phrases at 10, 35 and 65 ms key delays and undoes each conversion separately.

The [X11 patch for winit 0.30.13](../../bazel/winit_ibus_preedit.patch) tracks the window that began the IBus preedit. Some XIM sessions consume an Escape press without ending the mark and keep emitting drawing updates after a commit without announcing a new start. When IBus consumes a plain Escape press, the matching window clears its mark and disregards queued drawing updates until the next non-modifier key. Waiting for the release can leave the old mark visible. The bridge sends the updated cursor position before sleeping and keeps the input context open to preserve queued keys. Xlib can buffer an XIM response without another socket notification. After activity in this preedit, winit rechecks its queue for up to four 32 ms waits. A mark left idle does not require continuous polling. The patch applies to X11 with `XMODIFIERS=@im=ibus`. The Bazel dependency applies it automatically. For a standalone Cargo check, apply it to a private copy of winit and use a path override as with AccessKit below.

### Wayland with Fcitx 5 Pinyin

Install the same private X server and Pinyin dependencies, Sway with its X11 backend and `swaymsg`, plus Fcitx's Wayland and Wayland input method modules. The compositor runs inside Xvfb with a private runtime directory, a software renderer and XWayland disabled. Only the outer display receives test keystrokes. Draft and the input method connect to the nested Wayland socket with no X display.

```sh
python3 examples/document-editor/check-linux.py "$bin/examples/document-editor/document-editor" \
  --wayland-pinyin --records "$bin/examples/table/records"
```

The probe checks the focused XDG surface and compares text-input-v3 cursor rectangles against AT-SPI character extents in window coordinates. It reads the protocol log only for the synthetic document and table processes. The temporary directory holds these logs until the run exits. The test covers cancellation, a single styled commit and undo, switching windows and switching between identical owner cells.

Reproduce the focus case by typing `zhong` in the body, clicking the search field and typing `nihao` followed by Space. Do not press Escape before switching. The search field must contain only `你好` and the body must stay unchanged. On a shared Wayland surface XRack disables and enables the native input context when switching directly between editing targets. This clears the pending mark before the first key in the new field. The compositor controls the final popup position.

The canonical Bazel build applies a small [AccessKit consumer patch](../../bazel/accesskit_consumer_text_formats.patch) so format navigation stops at changes in italic style and link destination. A stock Cargo build using `accesskit_consumer` 0.39.2 can report correct attributes for individual characters but extend the range across adjacent text. For an equivalent Cargo check, apply the patch with `patch -p1` to a private copy of that dependency and pass a Cargo [path override](https://doc.rust-lang.org/cargo/reference/overriding-dependencies.html#paths-overrides) to the build. Keep the registry cache intact.

## Mobile candidate and prediction checks

Run the [mobile device checks](mobile.md) for the SDK consumer. The Android input probe requests an initial insertion marker and continuous updates, moves the prediction cursor past a surrogate pair inside a batch, commits once and rejects input after close. The keyboard form changes the input type while the keyboard owns a mark and verifies that the retired connection cannot request geometry. On iOS, run `ConsumerUITests.testPredictionFollowsUTF16CaretWithoutMovingMarkedResponder` and `testSelectionHandleDragUpdatesTheNativeMenuAndClipboard`. The prediction probe checks the local caret and marked-range rectangle against the host while moving the insertion point in both directions. The backing view must stay put throughout the composition.

Both Android hosts publish the prepared, clipped caret in physical pixels with a view-to-screen matrix. Requests for unsupported character or line boxes return false. The marker uses the bottom of the clipped caret as its baseline. Sensitive fields omit initial surrounding text and composing strings in cursor updates. The Swift and native UIKit responders project insertion queries from the drawing coordinates into the responder's local coordinates.

### Android selection handles and paste

Use a dedicated emulator in portrait with the soft keyboard enabled. The Android SDK consumer includes the `TextMenuConsumer` screen. The standalone document example edits a plain UTF-8 file. The test accepts only an emulator serial and replaces the emulator clipboard with synthetic text. The following example uses an ARM64 image and a Unix shell.

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //tests/mobile:android_sdk_consumer //examples/android:accessibility_probe
out="$(bazel info --config=android --config=mobile-sdk bazel-bin)"
for mode in edit-menu accessibility-ime; do
  bazel test //tests/mobile:embedded_android_ui_test --test_output=all \
    --test_arg=--serial=emulator-5570 \
    --test_arg="--apk=$out/tests/mobile/android_sdk_consumer.apk" \
    --test_arg="--probe-apk=$out/examples/android/accessibility_probe.apk" \
    --test_arg="--$mode"
done
```

Use `--config=android-x86_64` for an x86-64 image. On Windows include the host tool settings from `--config=android-windows` before the ABI selection in the build and output path commands. Run the test in the host configuration. Both the test and the host command `bazel run //bazel:adb -- devices` use the pinned ADB.

The first menu probe cuts one word, checks the pasted result, sends both plain text and HTML through the Android clipboard, reads the rich destination through the SDK and checks that the password toolbar has no copy or cut action. The second holds the first word in **Menu source**, locates the rendered trailing handle inside the accessible field bounds, drags it past the last word and waits for the floating toolbar to reopen. Cutting must empty the entire source. Pasting into **Paste destination** and **Rich paste destination** must put `alpha beta` in each. The screenshot stays in memory. Host-side tests check the handle color, link and bold text in both the generated and interpreted screens.

### Cross-process Android input

The [test keyboard](../../examples/android/testing/dev/xrack/share_test/CursorProbeInputMethodService.java) runs in a separate Android process. It only handles commands in the SDK and keyboard scroll fixtures. Use a dedicated emulator with the software keyboard enabled. Each run installs an IME, switches to it and restores the previous keyboard in the cleanup path. The [accessibility probe](../../examples/android/testing/dev/xrack/accessibility_test/ControlsProbe.java) reads the coordinates received by the keyboard and compares them with the current input field. It checks both a rich embedded field and a standalone input.

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //tests/mobile:android_sdk_consumer //tests/mobile:android_keyboard_scroll \
  //examples/android:share_receiver //examples/android:accessibility_probe
out="$(bazel info --config=android --config=mobile-sdk bazel-bin)"
for mode in embedded standalone; do
  app=android_sdk_consumer
  if [ "$mode" = standalone ]; then app=android_keyboard_scroll; fi
  bazel test //tests/mobile:embedded_android_ui_test --test_output=all \
    --test_arg=--serial=emulator-5570 --test_arg="--apk=$out/tests/mobile/$app.apk" \
    --test_arg="--probe-apk=$out/examples/android/accessibility_probe.apk" \
    --test_arg="--keyboard-apk=$out/examples/android/share_receiver.apk" \
    --test_arg="--$mode-prediction"
done
```

**Watch** subscribes to the insertion marker. **Mark** sends `拼🚀音` as preedit. **Float** moves the IME panel up and to the right, leaving only the panel touchable. **Predict** moves the caret after the emoji and before the final character. The IME must observe a caret between the initial and final positions with the original composing range. **Dock** and **Commit** restore the keyboard and replace the mark with `你好🚀`. The embedded test also sends an edit through a retired connection after switching fields. The newly focused field must receive just one commit from the current keyboard. The fixture moves the prediction caret using a fixed string. Test each shipping keyboard separately.

The AOSP test also reads rendered pixels. It looks for the rocket's warm colors between the two ideographs in the preedit and after the two ideographs in the commit. Measuring advances alone would miss an invisible emoji. The blue composition underline must not count as glyph ink. Use an AOSP image with color emoji. If Android recognizes a physical keyboard, enable **Show on-screen keyboard** in the emulator before running these cases. An input connection can be active while the system still hides the IME window.

### Android Pinyin with Fcitx5

The [Pinyin test](../../tests/mobile/android/pinyin_test.py) taps real keys, candidate words and Backspace. It reads the keyboard and the focused app separately with `uiautomator dump --windows`. This requires a dedicated emulator that can dump all windows. Use only test data on it. The test installs and restarts two XRack applications. It leaves the chosen input method and its settings alone.

The verified configuration used Android 16 in English, [Fcitx5 for Android 0.1.3](https://github.com/fcitx5-android/fcitx5-android/releases/tag/0.1.3), the default QWERTY layout, the Pinyin engine, emoji candidates and a visible software keyboard. In Fcitx5, add **Pinyin** to **Input Methods** and select it with the globe key. Keep the default behavior that shows the pending spelling above the candidate row. An external dictionary, a changed layout or a different input method may change the available candidates. The test never downloads or enables a keyboard.

Build the SDK consumer and keyboard scroll APKs for the emulator ABI, using the same configuration for `bazel info`. For the x86_64 system image on a Linux host, run the following commands with the serial of the dedicated emulator.

```sh
bazel build --config=android --config=android-x86_64 --config=mobile-sdk \
  --repo_env=CARGO_BAZEL_ISOLATED=false \
  //tests/mobile:android_sdk_consumer //tests/mobile:android_keyboard_scroll
out="$(bazel info --config=android --config=android-x86_64 --config=mobile-sdk bazel-bin)"
bazel test //tests/mobile:android_pinyin_test --nocache_test_results --test_output=all \
  --test_env=PYTHONUTF8=1 --test_arg=--serial=emulator-5570 \
  --test_arg="--embedded-apk=$out/tests/mobile/android_sdk_consumer.apk" \
  --test_arg="--standalone-apk=$out/tests/mobile/android_keyboard_scroll.apk"
```

Selecting **你好** commits it to the rich editor. Type `zhongguo` and switch to the plain field before choosing **中国**. The pending spelling must disappear. The rich value stays **你好** and the plain value stays empty. The next two choices produce **北京👋** in the plain field. Backspace removes the hand in one step. The standalone editor appends **中国** to the existing draft. The keyboard controls its own candidate strip. The separate test keyboard above checks the coordinates reported by the application.

### Mobile keyboard and reader checks

On Android, hold a word until the floating action mode appears. Moving beyond touch slop or cancelling the gesture before the timeout should not open a menu. Send a second action after dismissal, then replace the selection from inside an action callback. A delayed click must not execute twice or dismiss a newer menu. A protected editor must offer neither Copy nor Cut. Sending an unavailable command should leave the valid session intact.

These probes issue editing operations directly. For a device run, record the OS and keyboard versions, scale, keyboard mode and active screen reader. Enable prediction, replace a selected emoji with a suggestion, rotate the device during composition, then switch fields before accepting a candidate. Repeat while the keyboard floats over the insertion point. Move both selection endpoints and the collapsed handle. Check the loupe against the underlying styled text, re-open the menu and paste once. With TalkBack or VoiceOver, listen to focus, the current line and a selection change, then focus a password field and confirm no raw content is announced. Repeat with the keyboard dismissed and check that a stale callback leaves the next field untouched.

## Verification record

The December 2026 runs used synthetic text on isolated desktops and a dedicated virtual device. Each test of a native reader checks what the provider publishes and whether the reader produces output. Evaluating speech quality requires listening with a user’s preferred voice. See the [Qt Quick comparison](rich-text.md) for formatting and rendering measurements.

| Environment | Observed results | Further checks |
| --- | --- | --- |
| Windows 11 build 26100, 100% scale | UI Automation completed four scenarios in each of English and Simplified Chinese. NVDA 2026.3.3 produced three non-silent outputs per locale. Two hidden windows exposed 27 expected candidate rectangles. Three private IMM runs exercised preedit, cancellation, stale revision rejection, a styled commit and undo. | The test supplied the activation notification and conversion result. Verify Microsoft Pinyin conversion, candidate choice and focus across monitors at different scale factors. |
| Ubuntu 24.04 in WSL, Xvfb, Fcitx 5.1.7 and Orca 46.1 | In both locales, AT-SPI exposed formatted ranges and nested tables. Orca announced focus, line navigation and selection. Pinyin switched fields, windows and identical table rows, then committed and undid a styled edit. | Additional keyboards, physical displays and listening tests. |
| Xvfb with IBus 1.5.29 and Intelligent Pinyin 1.15.7 | Six runs checked the candidate against 54 committed glyph positions. It was one pixel to the right and level with the bottom of the glyph. Escape restored the caret and removed the mark in 156 successive trials across English, Chinese, an emoji sequence and Arabic. | Other fonts, display scales, IBus panels and compositions with multiple segments. |
| Sway 1.9, Wayland text-input-v3 and Fcitx Pinyin 5.1.3 | Both locale runs checked cancellation, a single styled commit, undo and switching fields, windows and equal rows. Protocol rectangles agreed with accessible character positions. | Inspect the popup drawn by each compositor. |
| Android 16 AOSP, API 36, x86_64 | Both hosts received composing text and sent cursor updates to a separate input method in docked and floating modes. The virtual device ran ten test commands. They checked emoji pixels, selection, the native toolbar, paste, private fields, accessibility events, keyboard occlusion, focus and restoring documents across restarts. A separate screen capture showed the loupe while dragging the selection handle. | Physical touch, OEM configurations, TalkBack, rotation and split screen. The Android test keyboard sends a fixed prediction. |
| Android 16 with Fcitx5 for Android 0.1.3 | Three runs at 360, 420 and 360 dpi checked 13 states each. The keyboard offered 你好 and 中国. The embedded editor committed 你好 once, dropped a pending conversion on switching fields and accepted 北京 and 👋 in the new field. Backspace deleted the emoji in one step. The standalone editor appended 中国. | Other third-party keyboards, their language models and floating candidate displays. |
| Apple platforms | The Rust check for the iOS simulator produced metadata. Swift 6.4.4 parsed the changed files and the macOS test program. | Build and link with Xcode. Exercise system prediction, window focus, physical touch, a floating tablet keyboard and VoiceOver. |

In the IBus runs the script sent four conversions per burst with 10, 35 and 65 ms between keys, for a total of 72 conversions and 72 individual undos. Another 24 bursts at 10 ms completed without an extra window event to wake the editor. The script waits for the expected committed text and character bounds after an edit. An unexpected edit or a timeout fails the check.

Android API 26, 28, 30, 33, 34, 36 and 37 also ran eleven JVM tests each with Robolectric 4.18. These checks cover the Kotlin connections and cursor updates. The virtual device exercises the actual system service, Rust renderer and JNI. Both ARM64 APKs passed signature, DEX and native entry-point verification. The device runs used separate x86_64 builds.

## Interactive acceptance

Start with a picture between two text sections. In both, include `ABC 中文 👩‍💻 العربية é`. Apply bold to the first word and monospace to a second occurrence. Repeat the tests once with a collapsed caret and once with a reversed selection. For table cells, use two rows with identical text and different stable keys.

| Scenario | Procedure | Pass condition |
| --- | --- | --- |
| Composition and history | Start a Chinese phrase inside the styled selection. Change candidates, cancel, then repeat and commit. | Preedit keeps the surrounding style. Cancel leaves the document unchanged. Commit inserts once, and one undo restores text and formatting. |
| Focus and ownership | While composing, switch fields, windows and rows. Replace the document with an identical one and deliver the earlier clipboard response. | The receiving field stays unchanged. An inactive window cannot reposition the active candidate popup. The new document cannot undo into the previous one. |
| Caret and direction | Move across Chinese, Arabic, the emoji sequence and the combining accent. Wrap, resize, scroll and switch display scale. | The input method follows the visible insertion point. No selection splits a grapheme. The committed text matches the displayed order logically. |
| Word prediction | Accept a prediction, correct it, dismiss the keyboard, reopen it and change editor during composition. | Each edit is applied once to the owning section. Suggestions, marked text and selection do not carry over to a replacement. |
| Screen reader | Navigate the editor, preview, image, description dialog and counter. Change the description, cancel a second change, then remove and undo the picture. | Read-only and editable text are distinguished. The description follows the picture. The named switch reports its state. The reader can return to the editor. Passwords never expose the original text. |

Use the desktop sample for desktop checks and the [mobile test apps](../../tests/mobile/README.md) for keyboard integration. Run the relevant scenarios separately on each platform.

| Platform | Suggested combinations |
| --- | --- |
| Windows | Microsoft Pinyin, Narrator or NVDA, two windows and displays at different scale factors |
| macOS | Pinyin, ABC and Arabic input, VoiceOver, a Retina and an external display |
| Linux | IBus or Fcitx5 with a Chinese input method, Orca, a Wayland session and an X11 session |
| Android | System keyboard and a third-party keyboard, floating and docked modes, TalkBack, rotation and split screen |
| iOS and iPadOS | System and third-party keyboards, prediction, a floating iPad keyboard, VoiceOver and hardware keyboard focus |

Report each run as passed, failed or untested. Include a minimal document and the exact switch or commit sequence with a failure. Keep personal text and screenshots out of shared fixtures.
