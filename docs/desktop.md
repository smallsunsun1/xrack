# Desktop hosting and asynchronous work

[Back to the project README](../README.md)

Window events, component state and drawing belong to the UI thread. Use [asynchronous Rust](#asynchronous-rust) for application work and [frame profiling](testing/profiling.md#frame-profiling) to measure input, callback, submission and presentation separately. For Android and iOS, see the [standalone app guide](mobile.md) or [embedding SDK](mobile-sdk.md).
## Embed in an existing host

The host owns the window and event loop. With wgpu, use `EmbeddedView::new` to render a generated component or interpreter instance into a texture on the host device. Hosts that use another graphics API can read an RGBA8 bitmap through `offscreen_view`. The C and C++ SDKs expose this path through `xrack_view_*` and `xrack::EmbeddedView`.

Make calls on the component's UI thread. Supply the physical size and scale factor when resizing, then send mouse and wheel positions in local logical pixels. Forward keyboard, focus and IME events. Use the IME caret bounds to position the candidate window.

Request a redraw after input, component updates or a viewport change. Schedule timer and animation work using `next_frame_delay`. Rust hosts can read clipboard requests and incremental AccessKit tree updates. The embedding application connects those updates to platform accessibility services and forwards actions back to XRack.

```sh
bazel run //examples/native-modules:native_modules -- --embedded-check
```

The macOS C++ sample places a native label and an XRack subview in one AppKit window. Build the CMake `run_embedded` target against an installed SDK to try it.

### Choose the graphics allocation policy

A desktop with many text controls can request smaller graphics allocation blocks. Configure this before the first window creates the shared device. The default `GpuMemoryHint::Performance` keeps the normal renderer policy for games and other applications. `Compact` requests wgpu's memory-usage hint. The backend decides the allocation size. The hint does not impose a hard limit or lower image quality.

```rust
xrack::run_desktop(move |desktop| {
    desktop.set_gpu_memory_hint(xrack::GpuMemoryHint::Compact)?;
    desktop.open(editor)?;
    Ok(())
})
```

The [document editor](../examples/document-editor/README.md) uses this policy for its native windows. Offscreen hosts can set `GpuSelection.memory_hint` before calling `RenderDevice::request_with_selection`. Measure representative work on the target adapter. Frequent creation of large resources can favor the default allocation policy.

## Edit rich documents

Named HTML targets are stored separately from clickable ranges. Call `styled.anchor_position("dock")` to resolve the link `#dock` to a UTF-8 byte offset. The first matching name wins. Read all occurrences with `anchors()` or replace them with `with_anchors`. Use ordered grapheme boundaries and nonempty names without whitespace or control characters. Inserting text at a target moves the target with the original text. Removing its text removes the target. HTML export escapes names and preserves a target inside a link without nesting another link.

### Resolve images with the host's asset policy

Use `DocumentImport` to separate markup validation, resource authorization and decoding. HTML and Markdown use the same API. An inline image belongs to a paragraph. A block image gets a document ID. The pending import does not open files or contact a server.

```rust
use std::collections::HashMap;
use xrack::{DocumentError, DocumentImages, DocumentImport, DocumentMarkup, ImageAsset, StyledText};

fn read_note(source: &str, loaded: &HashMap<String, ImageAsset>) -> Result<StyledText, DocumentError> {
    let note = DocumentImport::parse(source, DocumentMarkup::Html, DocumentImages::Inline)?;
    let resources = note.plan(|request| {
        request.same_origin_https("https://assets.example/manual/page.html")
    })?;
    resources.styled_text(|key| loaded.get(key).cloned().ok_or_else(|| "Missing note image".into()))
}
```

Inspect `images()` for occurrences in reading order, including alternate text and dimensions. The policy supplied to `plan` can instead return a typed asset ID, a validated local path or an embedded image key. It runs for each occurrence before any loader is invoked. `keys()` returns the unique keys in first-use order. For asynchronous hosts, prefetch those keys and finish with `document` or `styled_text` once all assets are available. A rejected load leaves the current document untouched. `same_origin_https` only resolves keys. The host owns redirect policy, path restrictions and byte limits.

`StyledText::to_markup_with_images` uses export names chosen by the application. It supports relative names, asset identifiers, HTTPS references and embedded PNGs. Markdown can use ordinary image syntax when re-import preserves the document. Resized, floating and other rich pictures can use a generated HTML block instead. The clipboard has a separate, local-only import path.

Use `RichDocument::selection_mark` and `selection_color` to inspect the current selection. Both return a `SelectionAttribute` inside a `Result`. `Empty` means the range contains no text, `Mixed` means the attribute varies, and `Uniform(value)` means all selected text shares the value. `Uniform(None)` for color indicates inherited text color.

```rust
use xrack::{Color, DocumentError, RichDocument};

fn tint(doc: &mut RichDocument) -> Result<(), DocumentError> {
    doc.set_text_color(Some(Color(0x1953adff)))
}
```

Use `set_text_color(None)` to restore inherited color without clearing bold, italic, monospace or link ranges. Each change is one undo step, including selections spanning paragraphs. Applying the same color again leaves undo and redo history intact.

`DocumentModel` exposes revisioned paragraph changes and checked UTF-8 replacements. `RichDocument` retains formatting and image blocks. `TextDocument` is a plain-text model with a byte-length index and shared paragraph storage. Within-line edits update one paragraph and logarithmically many counters. Line-count changes rebuild the index. `changes_since` returns `None` when the caller needs a full resync after history expiry. The [CodeEditor example](../examples/code-editor/README.md) draws visible lines. String properties and OS text snapshots still require flattening a changed document.


[Draft](../examples/document-editor/README.md) edits formatted paragraphs in one `TextArea`. The two-way `styled-content` binding supplies both the text and its annotations. `styled-edited(value)` passes the rich value to `RichDocument::sync_styled_section`, including when only formatting changed. Selection and caret offsets use UTF-8 bytes. `RichDocument::sync_text` accepts plain drafts. `select_offsets` and `selection_offsets` translate between editor offsets and document positions. Use `toggle_mark` for independent emphasis, `find_next` for literal search and `replace_all` for a single undoable operation.

```sh
bazel run --config=fast-ui //examples/document-editor:document-editor
```

A paragraph has a stable ID. Both endpoints of a selection must be grapheme boundaries. `RichDocument::styled_text` joins adjacent text blocks with LF separators and retains their annotations, including inline images. A separate image block requires the section API. `StyledText::text` returns the editing string and `plain_text_with_alternatives` supplies a human-readable copy.

Use `RichDocument::sections()` to walk text sections and pictures in reading order. Each text section joins adjacent paragraphs and keeps the ID of its first paragraph. Use `select_section` with that ID and two UTF-8 offsets. Publish a replacement with `sync_styled_section` or a plain edit with `sync_section`. Use `section_selection` to restore a reversed or collapsed selection. A picture occupies its own block without a dummy character in the text. `insert_image_at_selection`, `set_image_alt` and `remove_image` are undoable. `find_in_sections` and `replace_all_in_sections` skip pictures, preserve their identity, and never match text across a picture. One undo reverts a whole replacement operation.

`RichDocument::from_blocks` loads blocks with fresh IDs and no history. `RichDocument::from_markdown_with_images` and `RichDocument::from_html_with_images` create separate image blocks. For pictures that move with the surrounding text, use `StyledText::from_markdown_with_inline_images` or `StyledText::from_html_with_inline_images`. These take a host resolver, check the markup before resolving and retain the returned assets. The host controls which sources to allow and how much to decode. Use `InlineImage::with_float(Some(FloatSide::Right))` to place an image against a physical edge. `TableFormat::float` works with the table's measured width. `ParagraphFormat::NoWrap(true)` keeps a paragraph on one visual line between hard breaks. `ParagraphFormat::PageBreaks` and `TableFormat::page_breaks` preserve the requested page boundaries for interchange. The [Draft file adapter](../examples/document-editor/src/storage.rs) accepts local pictures beneath the document directory and self-contained PNG data.

Use `InlineImage::new` and `StyledText::from_inline_image` for a typed application asset. The display box uses logical pixels. By default it sits on the line baseline. `with_alignment` selects top, middle or bottom alignment within a line. HTML can specify width and height in pixels. A single dimension preserves the source aspect ratio. With neither dimension specified, the source's intrinsic size applies. The description must be single-line text of at most 4096 UTF-8 bytes. An image occupies one U+FFFC grapheme. A literal U+FFFC without an image record never gains an asset.

Use `StyledText::with_format` for character styles and `with_link` to edit only a destination. The corresponding document operations include `RichDocument::set_selection_link` and `format_paragraphs`. Paragraph attributes include base direction, alignment, margins, first-line indentation, line height, background, quotation depth, rule, heading and list data. Empty lines and soft wraps remain distinct. Inline styles include numeric weight, letter and word spacing, OpenType features and variation coordinates. `StyledText::table` creates a rectangular grid. `table_at` returns one entry per anchor in the innermost grid. `table_cell_at` includes the whole anchor range, `paragraph_style_at` returns the individual paragraph style, `adjacent_cell` returns a selection range and `edit_table` returns the changed document and the exact replacement and selection ranges. The cells cover a complete rectangle. A merged cell has one position in reading order and can cover several grid slots. Its content uses U+2028 for explicit line breaks and U+2029 for internal paragraph boundaries. Inserting a formatted grid in a cell nests it up to eight levels. Table edits validate coverage before committing.

`StyledText::spans` splits content at style, link and image boundaries. `with_preedit` projects transient input onto the document without writing to its history. Glyphs of different sizes share a baseline, and caret, hit testing, scrolling, selection and native input-method anchors follow the measured row heights. Desktop AccessKit text runs carry character ranges, font and script metadata, links, list state, table coordinates, row and column spans and inline image descriptions. Native adapters and assistive technologies can expose different subsets. See [input and accessibility checks](testing/document-input.md).

For a smaller host example, run `bazel run //examples/native-modules:native_modules`.

<a name="应用内-webview"></a>

## In-app WebView

Place the original page view on the famous `.xr` rectangle through Rust `DesktopWindow::attach_web_view(WebViewOptions { … })`. The anchor uses a fully visible, non-variable rectangle. The host updates the boundary with the layout and hides the corresponding view when the XRack menu or the ball layer is opened. Holds a handle to keep the mount and releases the handle to remove the view. Releases the original view when a moving-end window is up, and then reloads the last-specified URL when restored.

| Platform | Primary engines and environmental requirements |
| --- | --- |
| macOS | System WebKit, mounted in AppKit Content View |
| iOS | System WebKit, mounted in the UIKit content view. Application needs to be linked through the Bazel Link Rust Static Library `WebKit.framework` |
| Windows | Microsoft Edge WebView2 Runtime. Place SDK files `WebView2Loader.dll` of the corresponding architecture next to the application executable |
| Linux | X11 Sessions, GTK 3 and WebKitGTK 4.1, also compatible with 4.0 for running time symbols used. The existing winit Wayland window does not support this subview mounted |
| Android | Android Systems WebView, through `XRackActivity` mounted on the Java UI thread. Networking application declared in your own website `android.permission.INTERNET` |

MacOS, iOS and Linux use temporary web-based data storage. Windows and Android use the WebView data directories that they apply.

Rust can load HTTP or HTTPS addresses with `navigate`. When enabled `enable_messages`, the message is restricted by the first URL 's parent document. The web page is called on the Apple platform `window.webkit.messageHandlers.xrack.postMessage(text)`, on Windows `window.chrome.webview.postMessage(text)` and on Linux and Android `window.xrackPostMessage(text)`. Android sends an `xrack-ready` event after sending messages. Rust reads strings `take_message` and can also send events `xrack` to the web page `post_message`.

Desktop runs the following commands. Message checks use a local web page, covering the Unicode message round-trip and frame restrictions, and can also execute the same layout with an interpreter `--interpret`.

```sh
bazel run //examples/native-modules:native_modules -- --web https://example.org/
bazel run //examples/native-modules:native_modules -- --web-check
```

The iOS and the Android examples are loaded on the same page and are reproduced in the same `.xr` layout.

```sh
bazel build --config=ios-sim //examples/native-modules:webview_simulator
bazel build --config=android //examples/native-modules:webview_apk
```

## Asynchronous Rust

- `xrack::invoke_from_event_loop(move || { … })` Can be delivered from any thread once `Send + 'static` in a closed package. Desktop event loops at UI threads to execute it. The delivery is a successful entry, and the queue is full or the event cycle is closed with the error returned.
- `ui.as_weak().upgrade_in_event_loop(move |ui| { … })` is suitable for updating the specified component. Weak handles can be sent background and the component itself remains at the UI thread. If the component has been destroyed at the time of execution, the closed package skips.
- `xrack::spawn_local(async move { … })` Rotate Future at UI Line, supports capture `Rc` et al. `!Send` status. You can call in the UI loop, in the drop-off of the event cycle or in another local task. The returned `LocalTask<T>` can wait or use `abort()` to cancel, discarding the handle will keep the task running. The local task to be started from the window will be cancelled when the window closes.

Register the `on_*` callback of the component and start the interface with the normal `run(ui)` or `Desktop::open(ui)`. `bazel run //examples/async_demo:async_demo` Run a background search using multi-wire Tokio Runtime, and use `spawn_local` to wait for Tokio `JoinHandle`. Upon completion of the request, UI Future check the request ID and update the results list, candidate and single-line data. You can also call the weak handle `upgrade_in_event_loop` directly after the result is obtained from the background. The network request is driven by the applied Tokio runtime.

## Formatted clipboard output

The default clipboard representation is plain text. Opt in on an individual `TextArea`, `TextEdit` or selectable `StyledText` with `copy-with-formatting: true`. A desktop host offers the selected plain text and HTML through the same clipboard request. If the optional format fails, it retries the plain representation. The browser's main-thread adapter writes the HTML only after the clipboard event accepts `text/plain`. Android and iOS adapters can publish both flavors in one clipboard item. Host ABI 2 adds an owned `html` handle alongside `text` and a `wants_html` flag for reads. Drop each non-null handle once and supply empty HTML bytes to `xrack_view_finish_clipboard` when unavailable.

A Rust host can call `take_clipboard_request_with_html()` on an `EmbeddedView` or `PreviewScene`. It returns `Option<(ClipboardRequest, Option<String>)>`. Take each request once. The existing `take_clipboard_request()` consumes the same request and discards the optional HTML. A missing `request.text` means a read. For a write, offer the plain text and any HTML together. Acknowledge the original request ID through `finish_clipboard`. A failed or superseded cut cannot remove the selection.

### Formatted paste

Set `paste-with-formatting: true` on a [two-way styled editor](controls.md#editing-a-styled-value) to read optional HTML. On desktop, the clipboard worker parses the fragment. The main-thread Web adapter reads data from the user's paste event. A Rust host can query `wants_formatted_paste(id)` and supply `finish_clipboard_with_html(id, success, plain, html.as_deref())`. Use `finish_clipboard(id, success, plain)` for plain text.

`StyledText::from_clipboard_html` requires matching visible text after line-ending normalization. Inside a verified table cell only, an LF in the plain flavor can represent U+2028 or U+2029. Positions always refer to the rich string. A nonbreaking space can match a plain space. Tabs remain significant. Both representations must fit the 1 MiB parsing limit. Unsupported markup, non-portable links, images and mismatches fall back to the plain alternative. There is no automatic image or URL loading. Plain pastes into styled editors inherit the surviving style to the left of the insertion point, or the base style at paragraph start. An explicit typing override takes precedence. A paste at a link endpoint does not extend its destination. A missing or empty plain representation cannot delete the selection. A Qt HTML selection can start or end directly at a table without that edge's fragment marker. XRack inspects the structural wrappers and uses the plain clipboard to distinguish a continuation after the table from an explicit new paragraph. The host rechecks the target, row, document revision, content, selection, caret and composition before editing. Formatting, text and links are committed together and restored by one undo.

A Rust application that recognizes image keys may explicitly call `StyledText::from_clipboard_html_with_inline_images(plain, html, &assets)` with a `HashMap<String, ImageAsset>`. Each `src` must match an existing key. The plain flavor must contain one U+FFFC at each corresponding offset. At most 128 pictures are accepted. A missing key, malformed markup or mismatched text rejects the fragment. The built-in clipboard accepts only self-contained PNG payloads, with a 1 MiB HTML limit, 128 pictures, at most 4096 pixels per side, and 4,194,304 decoded pixels across one paste. Use `StyledText::clipboard_text(range)` to produce the corresponding plain text. It substitutes nonempty descriptions and keeps one U+FFFC for each unlabelled image. When a PNG cannot fit, its position or label and the surrounding formatting remain in the paired text if the fragment still fits. The receiver requires each picture to match a description or an object character. Unsupported data falls back to plain text. No URL or file is opened. The Android writer uses plain text if the combined payload exceeds its clipboard budget.

`StyledText::to_html()` exports a complete fragment. `html_fragment(range)` rejects offsets outside the string or inside a grapheme. Output includes foreground and background RGB colors, font settings, script position, block formatting, ordered and task lists, rectangular tables and eligible destinations. A partial table selection exports its text and marks. `StyledText::to_markdown()` writes Markdown with a safe HTML block for formatting that requires it. Both string exporters substitute escaped image descriptions. For portable copies with inline pictures use `xrack::assets::rich_clipboard::html` and `xrack::assets::rich_clipboard::paste`. URLs with embedded credentials, private actions and file paths are excluded as destinations. No renderer or copy operation opens a link.

## Text geometry in an embedded host

Built-in windows, the embedded preview and the headless driver publish [text queries](controls.md#text-measurements-and-queries) from the prepared frame. A custom host using `LayoutObservers` directly should call `sync_frame` and then `sync_text(frame, input, measurer)`. Refresh after caret placement, composition or text scrolling even when the component reuses its previous layout. Reuse the renderer's text measurer to preserve font fallback and visual line breaks.

The control reports local logical coordinates. The native IME instead needs the visible caret in window coordinates. Apply the host transform and clipping once. A popup may use `cursor-rectangle` to follow the marked cursor. Use `position-to-rectangle(offset)` to follow a committed byte offset through a transient replacement.

## Desktop voice input

When the `media` feature is enabled, the desktop Rust application can access the microphone and voice output `xrack::voice`. Bazel used `--config=media`. Collects the callintogen FFmpeg `libavdevice`, each frame providing 48 kHz mono-channel PCM for 10 ms. Apply a connection to the call transfer and send it to the play Queue upon receipt of the frame.

```rust
use xrack::voice::{VoiceCapture, VoicePlayback};

let microphone = VoiceCapture::start(None)?;
let playback = VoicePlayback::open()?;
let remote_audio = playback.sender();
```

`VoiceCapture::start` The device will be opened at the working line. The staggered task can be taken using `recv().await` frames, received `Ok(None)` when the device is stopped, and received an error when opening the device or collecting failed. While waiting for the frame, Tokio can continue to handle the network I/O. Synchronization is available `try_frame()` or used in the background `wait_frame(timeout)`. Use `status()` to see the state of the device. `VoiceFrame::sequence` This can be used to identify a backlog of frames that have been discarded. Call `stop()` when you stop calling, or release the collecting handle. If you have to confirm that the last collection has been withdrawn before restarting the device, you can wait in the background `wait_stopped(timeout)`. Keep `VoicePlayback` alive, hand the cloned `remote_audio` over to the wrapping circuit, and call `push(&frame)` for play. Keeps a maximum of 12 frames each for the collection and play queue.

MacOS uses AVFundation `None` to select the default microphone for the system, with a visible name using the device name or serial number. Windows uses DirectShow, automatically selects the audio input available and can also pass on the audio device name. Linux uses ALSA to support, for example, `default` or `hw:0,0`. MacOS application `Info.plist` needs `NSMicrophoneUsageDescription` and audio input is also required to enable App Sandbox. [Apple microphone permissions](https://developer.apple.com/documentation/bundleresources/information-property-list/nsmicrophoneusagedescription)

Telephone connections, messaging, code decodement and echo elimination can be placed in a separate business layer. Update the static and electro-equitable display of data through the weak handle of the component, and PCM transmits it background.

Use [Desktop Voice Example](../examples/voice/main.rs) to check this microphone. Default capture 3 seconds, only for terminal output frames, drop frames and peak level. Available `--device` Selecting devices, adjusting the duration with `--seconds`. Put the headphone on and add it `--monitor` to the local output device.

```sh
bazel run --config=media //examples/voice:voice
```

<a name="移动端语音输入"></a>

## Mobile voice input

Build Android and iOS apps with `--config=mobile-voice` to enable `xrack::voice`. Call `window.start_voice_capture().await` from a user action to request microphone permission in the current window. Declare `RECORD_AUDIO` in the Android manifest or add `NSMicrophoneUsageDescription` to the iOS `Info.plist`. Each `recv().await` produces a `VoiceFrame` of 480 mono `f32` samples at 48 kHz. Check its sequence number for gaps. Stop the capture when your app enters the background.

Start output with `VoicePlaybackWorker::start()` and send live frames with `push(&frame)`. `VoicePlaybackWrite::Opening` means the device is still starting. `Accepted` means the worker queued the frame. `Stopped` is terminal, including after an audio interruption, loss of Android audio focus or an output disconnect. Drop the old worker and open a new one on explicit restart. Send fresh frames to the new worker. The bounded queue holds 120 ms of audio and discards stale samples on interruption. `played_samples()` reports the number of mono samples consumed while active. The [voice example](../examples/mobile-voice/README.md) keeps capturing when only the playback route changes.

### Record voice notes on mobile

Call `DesktopWindow::start_voice_recording(destination, max_seconds).await` from a user action. XRack requests microphone permission and writes mono 48 kHz, 16-bit PCM WAV to a new local file. Call `stop()` on a user action or when the app enters the background. Then `wait().await` returns the published file and its duration. The worker fills gaps between captured frames with silence to preserve the timeline. If an unfinished recorder is dropped before a stop request, its temporary file is removed. The destination must be absolute and its parent must already exist. [Voice notes example](../examples/mobile-voice/README.md)

<a name="移动端拍照"></a>

## Capture photos on mobile

Android and iOS App can be called `window.capture_photo().await` from user operations such as clicks. Confirms that the camera will return `Ok(Some(CapturedPhoto))`, returns `Ok(None)` when cancelled, has insufficient permissions, the camera is not available, or returns an error when the output fails. `CapturedPhoto::path()` points to JPEG in the application private directory, keeping `CapturedPhoto` until the file is read, shared or exported. When it is released, the provisional documents are cleaned up. [Take photos and save examples](../examples/mobile-camera/README.md)

Android gives the camera application to the system and grants access to the temporarily exported URI by this shot. XRack will handle this permission first if it is already in the Manifest declaration `CAMERA`. iOS uses the UIKit camera interface to request authorization when the camera is available and to request configuration `NSCameraUsageDescription` in Info.plist. [Android Camera](https://developer.android.com/guide/components/intents-common#Camera) · [UIKit Camera Interface](https://developer.apple.com/documentation/uikit/uiimagepickercontroller)

### Record video on mobile

Call `DesktopWindow::record_video().await` from a user action to open the system camera and record a movie with audio. A successful recording returns `Some(CapturedVideo)`. Dismissing the camera returns `None`. Keep `CapturedVideo` alive while using its private `path()` with `MediaPlayer`, file sharing, or the photo library. The default camera duration and file size limits are 60 seconds and 256 MiB. Use `record_video_with_limits(max_seconds, max_bytes)` to configure them. Android forwards duration to the camera app and XRack enforces the returned file size. iOS requires both `NSCameraUsageDescription` and `NSMicrophoneUsageDescription`. [Mobile video example](../examples/mobile-video-picker/README.md) · [Android capture intent](https://developer.android.com/reference/android/provider/MediaStore#ACTION_VIDEO_CAPTURE) · [UIKit camera](https://developer.apple.com/documentation/uikit/uiimagepickercontroller)

<a name="保存到系统相册"></a>

### Save to the system photo library

`DesktopWindow::save_photo_to_library(path).await` saves a local image. `DesktopWindow::save_video_to_library(path).await` saves a local movie. Keep the file or its owning `CapturedPhoto`, `PhotoSelection`, or `VideoSelection` alive until the request completes. Android 10 and later publish through MediaStore. On Android 8 and 9, declare `WRITE_EXTERNAL_STORAGE` with `maxSdkVersion="28"`. XRack requests that permission when saving. iOS uses add-only Photos access and requires `NSPhotoLibraryAddUsageDescription` in the app's Info.plist. The call returns an error if access is denied or the system fails to save the file. [Android shared media](https://developer.android.com/training/data-storage/shared/media) · [iOS add-only authorization](https://developer.apple.com/documentation/avfoundation/requesting-authorization-to-capture-and-save-media) · [Video library example](../examples/mobile-video-picker/README.md)

<a name="移动端应用事件"></a>

## Mobile app events

Rust host for Android and iOS can use `Desktop::application_state()` query application status and receive subsequent changes in the start-up closed package `on_application_state_changed`. `Active` indicates that the application is receiving input from the foreground, `Inactive` includes still visible but temporarily out of input status, `Background` means that it has left the foreground. Apply to suspend animated rounds of inquiry, restore refreshing or save drafts for these states. Relays to UI thread execution, and the time available to run after entering the background is determined by the operating system.

<a name="移动端系统栏"></a>

### Mobile system bars

Independent Android and iOS applications can `window.set_system_bars(MobileSystemBars { ... })` set the visibility of the system bar and the darkness of the icon text. Sets to bind to the current XRack window, which will be reused when the surface is rebuilt. The content continues to use the security zone provided by the system. When Android hides the status bar or the navigation bar, you can temporarily display it through edge gestures. The iOS navigation bar option for the UIKit Home indicator automatically hides preferences, and the status bar is independently controlled. [Examples of system columns](../examples/mobile-system-bars/README.md) · [Android immersion mode](https://developer.android.com/develop/ui/views/layout/immersive) · [UIKit controller system bar](https://developer.apple.com/documentation/uikit/uiviewcontroller#Managing-the-status-bar)

<a name="移动端会话恢复"></a>

### Mobile session restoration

In a standalone Rust app, register `desktop.on_session_state(save, restore)?` during startup. Both callbacks run on the UI thread. Return `Ok(Some(bytes))` with up to 64 KiB of state, or `Ok(None)` to skip the snapshot. In the restore callback, validate the version and fields before updating the component. Save a draft and the matching `StackView.route-path` and `StackView.route-arguments` lists. This lets Back return to the same page with the same record or filter. [Page arguments](controls.md#page-arguments)

Android stores the snapshot in the Activity's saved state. iOS uses the UIKit scene's `NSUserActivity`. Declare `dev.xrack.session-state` in `NSUserActivityTypes` in your iOS `Info.plist`. Returning to a live process keeps the existing component. XRack applies a system snapshot once during startup. Store durable business data separately in application storage. [Session example](../examples/mobile-session/README.md) · [Android saved state](https://developer.android.com/topic/libraries/architecture/saving-states) · [UIKit scene restoration](https://developer.apple.com/documentation/uikit/uiscenesession/staterestorationactivity)

When an app registers session restoration, launch URLs and document requests wait until XRack has restored the snapshot or the platform has finished startup without one. A link handler can then read the restored data and select the requested page.

### Recovering edits across cold launches

On Android and iOS, `desktop.application_state_store()?` opens a private directory for snapshots that should survive a fresh launch. The synchronous `load`, `save` and `remove` methods take a key of 1 to 96 UTF-8 bytes. Perform these operations off the UI thread. Use one shared `ApplicationStateWriter` per frequently updated key to order writes and removals.

When two editors can change the same record, keep the bytes loaded when editing began. Pass them to `compare_exchange_async` on save. This runs the comparison and conditional update off the UI thread. A worker can also call `compare_exchange(key, expected.as_deref(), replacement.as_deref())` directly.

```rust
let key = "profile/name";
let base = store.load_async(key).await?;
// Keep base alongside the draft for the entire edit.
let next = draft.as_bytes().to_vec();
if store.compare_exchange_async(key, base, Some(next.clone())).await? {
    // Remember Some(next) as the base for another edit.
} else {
    let latest = store.load_async(key).await?;
    // Keep the draft and show latest. Retry only against the value reviewed.
}
```

`None` as the expected value requires a missing key. `None` as the replacement requests deletion. An empty byte vector is present. Matching bytes return `true`, including a no-op. Different bytes return `false` and leave storage intact. I/O failures return an error. Comparing bytes cannot detect a change followed by a return to the same value. Include a revision in the payload if that distinction matters.

All participating editors must check the value they loaded. A plain `save`, `remove` or `writer` still commits unconditionally and can replace a later edit. The store coordinates commits through a stable lock file in its private directory. Direct filesystem writes bypass this coordination. See the [profile template](../templates/mobile/profile.rs.in) for a complete conflict flow.

#### Autosave with more than one editor

Create a guarded writer for each editor from the same bytes used to populate its form. An absent key and an empty file are distinct. Keep the writer for the entire editing session. Stage the change inside the edit handler, before scheduling the task that awaits its receipt.

```rust
use std::time::Duration;
use xrack::{StateWriteConflict, StateWriteOutcome};

let key = "draft-v1";
let initial = store.load_async(key).await?;
// Initialize the editor from initial before passing it to the writer.
let writer = store.guarded_writer(key, initial, Duration::from_millis(300))?;
let receipt = writer.stage(Some(draft.into_bytes()));
match receipt.await {
    Ok(StateWriteOutcome::Applied) => { /* Update the saved indicator. */ }
    Ok(StateWriteOutcome::Superseded) => { /* A newer edit is queued. */ }
    Err(error) if StateWriteConflict::is(&error) => {
        let latest = store.load_async(key).await?;
        // Keep the local draft and show latest for review.
        // Start a fresh guarded writer against the reviewed bytes.
    }
    Err(error) => return Err(error),
}
```

The worker advances its expected value only after publication. A conflict retires that writer. Pending edits and future stages report a conflict even if the file changes back. Cancellation of a receipt does not cancel a write. Encoding and filesystem errors leave the previous baseline in place for a retry. To keep local changes after a conflict, submit them to a fresh guarded writer using the bytes the user just reviewed. Another concurrent change will prompt again. To use the saved version, replace the form contents without writing.

#### Batch writes with a single owner

```rust
let writer = store.writer("draft-v1", std::time::Duration::from_millis(300))?;
let pending = writer.stage(Some(draft.into_bytes()));
// When leaving the foreground, skip the rest of the batching interval.
writer.request_flush();
match pending.await? {
    xrack::StateWriteOutcome::Applied => println!("Draft backup complete"),
    xrack::StateWriteOutcome::Superseded => {} // A newer edit is pending.
}
```

Calling `stage` queues the change immediately. Dropping the future stops observing its result. The worker finishes the current operation and keeps only the newest pending change. The interval starts at the first pending edit, so continuous typing cannot keep delaying it. Use `stage_with` to serialize owned data on the worker. An encoder that gets replaced before it starts never runs.

Use `stage(None)` on the same writer to remove the backup. `Some(Vec::new())` saves an empty snapshot. A second writer or a direct store operation on that key can race with queued changes. Both `request_flush()` and dropping the writer are nonblocking. Only `Applied` confirms completion. A process terminated sooner can lose pending edits. [Notebook lifecycle and recovery](../examples/mobile-notebook/README.md)

<a name="移动端网络状态"></a>

### Mobile network state

`desktop.watch_network()?` Subscription to the default network path currently applied. Read the latest state `current()` or circulate `next().await` in the `spawn_local` job. The initial state may be `Unknown` followed by system reporting `Available` or `Unavailable`. More than one update in a short period of time will be consolidated into the state of the art. Release `NetworkWatch` will stop primary observation.

`metered` represents the billing properties of Android or the expensive path tips for iOS, and `constrained` represents the low data mode in iOS. Returns `None` when no valid value is available. Android applied to the Manifest declaration `android.permission.ACCESS_NETWORK_STATE`. Connectivity of operational services remains based on actual requests. [Example of network status](../examples/mobile-network/README.md) · [Android default network](https://developer.android.com/develop/connectivity/network-ops/reading-network-state) · [Apple Network.framework](https://developer.apple.com/documentation/network/nwpathmonitor)

### Mobile background downloads

Get a `MobileDownloads` handle from `desktop.downloads()?`. In a UI task, call `enqueue(url, title).await` and persist the returned identifier with your application's state. Call `status(&id).await` after relaunch to resume observation. The snapshot includes the download state, bytes received, the total if available, and the app-owned path after completion. `remove(&id).await` cancels an active transfer or deletes its completed file.

Android runs the transfer in `DownloadManager` and requires the `INTERNET` permission. iOS uses a background URL session and processes completion through the standalone app delegate. An explicit iOS force quit from the app switcher cancels the system's active background transfers. [Offline downloads example](../examples/mobile-downloads/README.md) · [DownloadManager](https://developer.android.com/reference/android/app/DownloadManager) · [Background URL sessions](https://developer.apple.com/documentation/foundation/urlsessionconfiguration/background(withidentifier:))

<a name="移动端屏幕常亮"></a>

### Keep the display awake on mobile

Navigator, reading and play-related scenes can be used `window.keep_screen_awake()?` to apply for frequent screen brightness. Save returned `ScreenAwakeGuard` during task. Releases the handle or closes the window release the corresponding request. Re-apply the request that remains valid when you return to the foreground with the restoration of the existing static behaviour when you lose the foreground active. Multiple requests manage their own life cycle. [Examples of two platform notes](../examples/mobile-notebook/README.md) · [Android screens are always bright](https://developer.android.com/develop/background-work/background-tasks/awake/screen-on) · [iOS Free Timer](https://developer.apple.com/documentation/uikit/uiapplication/isidletimerdisabled)

### Mobile app directories

`Desktop::application_data_dir()` returns the private Durable Directory for application. Android uses applied internal data directories, iOS uses sandboxes `Library/Application Support`. Apply to create the required subdirectories and files in the workspace. Pocket Tasks uses it to save the directory references granted by the File Selector. [Apple Application Support](https://developer.apple.com/documentation/foundation/url/applicationsupportdirectory) · [Android Application Exclusive Storage](https://developer.android.com/training/data-storage/app-specific)

`Desktop::application_cache_dir()` Returns an application cache directory that can be cleaned up by the system. Android uses `Context.getCacheDir()`, iOS uses `Library/Caches`. Creates the required subdirectories in the workspace and processes missing files while reading the cache. The offline note example saves the original in a durable directory and prepares a copy of it with a cache directory. [Example of offline notes](../examples/mobile-notebook/README.md) · [Android Cache Directory](https://developer.android.com/reference/android/content/Context#getCacheDir()) · [Apple Caches](https://developer.apple.com/documentation/foundation/filemanager/searchpathdirectory/cachesdirectory)

<a name="移动端凭据存储"></a>

### Mobile credential storage

Get `desktop.credential_store()?` through `MobileCredentialStore`. Yes. `spawn_local` Waiting on mission. `write(name, bytes)`, `read(name)` or `remove(name)`, the system storage operation is performed on a work-line basis. Writing an entry with the same name replaces an old value. Read the missing entry back `Ok(None)` and read the empty bytes value `Ok(Some(vec![]))` that is already available. You can delete the proof of the session when you withdraw from login, even if the entry has been cleared. [Example of two-end certificate storage](../examples/mobile-credentials/README.md)

iOS uses the applied Keychain entry, which is readable when the device is unlocked and is limited to the current device. Android is held by Android Keystore with AES keys, and a private `no_backup` directory only keeps AES-GCM encrypted records. Allows you to save a fraction of data, such as refreshing tokens, and access to content memory is still given to the application by the original byte. [Apple Keychain Accessible Level](https://developer.apple.com/documentation/security/ksecattraccessiblewhenunlockedthisdeviceonly) · [Android Keystore](https://developer.android.com/reference/android/security/keystore/KeyGenParameterSpec) · [Android Backup Exclusion Directory](https://developer.android.com/reference/android/content/Context#getNoBackupFilesDir())

## Mobile camera and microphone permissions

Use `window.permission_status(MobilePermission::Microphone).await` to read the current status. Use `MobilePermission::Camera` for camera access. When a user selects a feature that needs access, call `window.request_permission(permission).await` from a `spawn_local` task. Start capture only after receiving `PermissionStatus::Granted`. A status query can return `Denied` on Android and `Undetermined` or `Restricted` on iOS. [Android runtime permissions](https://developer.android.com/training/permissions/requesting) · [Apple media authorization](https://developer.apple.com/documentation/avfoundation/avauthorizationstatus)

Create an observation with `window.observe_permission(permission)?` and await `updates.next()` in a UI task. The observer checks the permission when the window becomes active and after a request. It reports changes without opening a system prompt. This lets your UI reflect permission changes made in Settings. Dropping the observation or closing the window stops delivery.

For a standalone project, declare [mobile capabilities](mobile.md#declare-mobile-capabilities) in the Bazel build. The `camera` and `microphone` entries generate Android's `CAMERA` and `RECORD_AUDIO` permissions and Apple's `NSCameraUsageDescription` and `NSMicrophoneUsageDescription`. An embedded SDK host declares access in its own manifest or Info.plist. [Permission example](../examples/mobile-permissions/README.md)

## Receive links on Android and iOS

Register `Desktop::on_open_url` during setup. It delivers both launch URLs and links opened while the app is running. A standalone Bazel application can [declare routes once](mobile.md#open-a-page-from-a-link) and match them in Rust with `app_links::parse`. The [Orders example](../examples/mobile-quick-actions/README.md) shows a custom scheme with an order ID, a decoded query parameter and an inbox route.

For a custom Android manifest, add `VIEW`, `DEFAULT` and `BROWSABLE` to the activity's intent filters. With `singleTop`, a new link to the activity at the top of the stack arrives through `onNewIntent`. On iOS, register custom schemes under `CFBundleURLTypes`. HTTPS links also require website association. [Android deep links](https://developer.android.com/training/app-links/create-deeplinks) · [Apple custom URL schemes](https://developer.apple.com/documentation/xcode/defining-a-custom-url-scheme-for-your-app)

### App icon shortcuts

Call `desktop.set_app_shortcuts(&actions).await?` from a UI task to replace the app's dynamic shortcuts. Each `AppShortcut` has a unique `id`, a `title`, an absolute app-link `route`, and an optional `subtitle`. Pass an empty slice to clear the dynamic shortcuts. Register `desktop.on_open_url` in setup to handle routes both when an action launches the app and when an existing window receives it. [Orders example](../examples/mobile-quick-actions/README.md) · [Embedded SDK APIs](mobile-sdk.md#app-icon-shortcuts)

### Mobile browser authorization

`xrack::platform::oauth::BrowserAuthorization::begin` prepares an OAuth authorization-code request and generates its state and PKCE S256 challenge. Open `authorization_url()` using `window.open_external_url` and pass links from `desktop.on_open_url` to `receive`. An exact redirect with the matching state yields a code and its verifier once, or the provider's denial. Exchange the code at your configured token endpoint. Use a distinct redirect URI for each issuer when the app connects to multiple providers. [Browser sign-in example](../examples/mobile-browser-auth/README.md) · [SDK APIs](mobile-sdk.md#browser-authorization) · [OAuth for native apps](https://datatracker.ietf.org/doc/html/rfc8252) · [OAuth security guidance](https://datatracker.ietf.org/doc/html/rfc9700)

<a name="移动端接收文档"></a>

### Receive documents on mobile

Receives documents opened by the system by `desktop.on_open_documents(max_total_bytes, handler)?` in a start-up closed package. XRack uses system authorization to copy up to 32 documents per batch and shares a byte cap. UI Thread Callback `OpenedDocuments` or Import Error. Use `paths()` to read the local cache path and keep the object alive until the operation is read or archived. The release will clear the provisional copy. The same filename is saved in a different directory.

Android applies the type `VIEW`, `SEND`, `SEND_MULTIPLE` and mime that is registered in Manifest, with the sender providing `content://` access permission. iOS applies the Info. list statement `CFBundleDocumentTypes` and configures the custom document type as required. XRack's scene agent receives a file URL that is started and running. [Example of document received](../examples/mobile-documents/README.md) · [Android Intent](https://developer.android.com/reference/android/content/Intent/) · [iOS Document Open](https://developer.apple.com/documentation/UIKit/synchronizing-documents-in-the-icloud-environment)

<a name="打开外部链接和应用设置"></a>

### Open external links and settings

After a user click, you can use `DesktopWindow::open_external_url(url).await` to request the system to open an absolute link. Web pages, mail, telephones and custom protocols are sent to system registration applications. `Ok(true)` indicates that the system accepts the request, and `Ok(false)` indicates that the system cannot open the target. Inputs for operations can validate protocols and objectives by scene. Documents can be handed over to other applications through a system-sharing interface. [Android, open the link.](https://developer.android.com/training/package-visibility/use-cases#open-urls) · [iOS Open Link](https://developer.apple.com/documentation/uikit/uiapplication/open(_:options:completionhandler:))

Opens the system settings for the current application with `DesktopWindow::open_app_settings().await`. Users can re-grant cameras or microphones there, and apply a call `permission_status` to the foreground to read again. [Examples of dual platform privileges and settings](../examples/mobile-permissions/README.md) · [iOS Application Settings](https://developer.apple.com/documentation/uikit/uiapplication/opensettingsurlstring)

<a name="移动端定位"></a>

Android SEND intents can provide text along with files. Read `OpenedDocuments::shared_text()` inside the existing `on_open_documents` handler. Use the same byte budget for the text and paths.

A standalone iOS Rust app can open `IosShareInbox::new(app_group)` to read batches written by the Swift Share Extension product. List batches with `pending()` on app activation and acknowledge each ID after import. The extension and app need the same App Group entitlement. [Share inbox example](../examples/mobile-documents/README.md#ios-share-extension)

### Android share inbox

Open `desktop.share_inbox()` and register `desktop.on_open_documents_inbox(limit, handler)` during setup. The import worker saves the full batch before the handler receives a `ReceivedShare` on the UI thread. Read `pending()` after a cold launch and use `acknowledge(id)` after copying the content into the application's own records. Register the Android share or document-open intent filters in the application manifest. Use the inbox's filesystem methods off the UI thread when importing content. [Android sample](../examples/mobile-share-inbox/README.md)

### Mobile location

Call `window.request_permission(MobilePermission::Location).await` first in the user operation. Once approved, use `window.current_location().await` to get `LocationFix` once applied to the foreground active, which contains longitude, horizontal precision (m) and systematic measurement time. XRack cancels the waiting position when applying the loss of active status, window closure or caller release of Future. The application can determine whether or not to accept the result based on precision. [Examples of dual platform positioning](../examples/mobile-location/README.md) · [Android's location authorization](https://developer.android.com/develop/sensors-and-location/location/permissions/runtime) · [iOS Single Positioning](https://developer.apple.com/documentation/corelocation/cllocationmanager/requestlocation())

Android applies the required declaration `ACCESS_COARSE_LOCATION`. The simultaneous declaration `ACCESS_FINE_LOCATION` will be requested together and the user will be able to select the approximate location on the supported system. iOS applications are required to be in the Info. list declaration `NSLocationWhenInUseUsageDescription` and the system provides location according to the precision selected by the user. [iOS End-of-Use Authorization](https://developer.apple.com/documentation/corelocation/cllocationmanager/requestwheninuseauthorization())

Use `location_authorization().await` to query the current level of authorization, or `observe_location_authorization()` to observe the authorization of changes after the window is activated. Both distinguish `Approximate` and `Precise` and read only authorization and precision settings. [Android Position Precision Switch](https://developer.android.com/develop/sensors-and-location/location/testing)

Maps, motiones, etc. require continuous updates can be called `window.watch_location(5.0)?` to request a mobile distance of approximately 5 m to position. Use the updated rhythm of the system when entering `0.0`. Holds returned `LocationUpdates` to recycle calls `next_fix().await` in an UI job to update the interface. This interface retains the most up-to-date position when consumption is below the system's rate of return.

Release `LocationUpdates` when tracking is stopped. The loss of the front-office active application also closes the subscription and can be reinstated as required by business. The system service failed, the authorization was revoked or the subscription ended, `next_fix()` returned the error. [Android continues to locate](https://developer.android.com/reference/android/location/LocationManager#requestLocationUpdates(java.lang.String,long,float,android.location.LocationListener)) · [iOS Continuous positioning](https://developer.apple.com/documentation/corelocation/cllocationmanager/startupdatinglocation())

<a name="移动端本地通知"></a>

### Mobile power and thermal status

Use `desktop.watch_power()` on Android and iOS, then await `watch.next()` from a `spawn_local` task. The first value is the current system state. Later reads deliver changes to power-saving mode or thermal pressure. The OS can report thermal pressure as unknown, including on Android 26–28. Drop the watch to release the platform subscriptions.

Power-saving mode is separate from thermal pressure. An app can reduce animation work in power-saving mode and react to `ThermalState::Serious` or `ThermalState::Critical` even while charging. [Mobile power example](../examples/mobile-power/README.md)

Use `window.set_animation_frame_rate(30)?` to request a lower cadence for continuous animations when your policy requires it. Pass zero to restore display-driven animation. User input and ordinary timers can request additional draws. [Frame pacing example](../examples/mobile-frame-pacing/README.md)

### Mobile motion sensors

On Android and iOS, subscribe with `desktop.watch_motion(MotionSensor::Accelerometer, Duration::from_millis(20))` or select `MotionSensor::Gyroscope`. A missing sensor returns an error when the subscription opens. The app can await `updates.next_sample()` in `spawn_local` to update the component on the UI thread.

Samples include a monotonic timestamp and three device-axis values. Acceleration includes gravity and is measured in m/s². Angular velocity is measured in rad/s. XRack pauses sampling when the app leaves the foreground and resumes when it becomes active. Drop `MotionUpdates` to release the listener. [Motion example](../examples/mobile-motion/README.md)

### Mobile local notifications

On Android or iOS, use `window.request_permission(MobilePermission::Notifications).await` to process a user to initiate a notification. After getting `PermissionStatus::Granted`, hand `LocalNotification` over `window.schedule_local_notification(reminder).await`. `delay` = 0:00 for immediate service. Apply to arrange multiple IDs. An appointment with the same ID will replace the alarm to be delivered, and the call `window.cancel_local_notification(id).await` will cancel the pending alarm and remove the displayed identical ID notification.

Notifications can be carried `route`, clicked and handed over to application by `Desktop::on_open_url` thread at UI. Apply a path-based string to locate the business content. Android Application Required Statement `POST_NOTIFICATIONS`, Android 13 and later may request authorization from the application. The query system informed the switch on an earlier Android. The system uses **Reminders** notification channels, which delay triggers the non-precise movement of Android. iOS application requests authorization through `UserNotifications` and XRack host will register as a notification agent before start-up. If the host already has a native agent, the host handles the notice and clicks. [Android Notification Permission](https://developer.android.com/develop/ui/views/notifications/notification-permission) · [iOS Notification Agent](https://developer.apple.com/documentation/usernotifications/unusernotificationcenterdelegate) · [Runable Example](../examples/mobile-notifications/README.md)

XRack routes a new notification tap after session restoration when the application starts. On iOS, the scene connection and notification center can report the same delivery, and XRack dispatches it once. On Android, recreating an existing task preserves its session without reopening its original launch route. [UIKit scene notification response](https://developer.apple.com/documentation/uikit/uiscene/connectionoptions/notificationresponse) · [Android Activity.onNewIntent](https://developer.android.com/reference/android/app/Activity#onNewIntent(android.content.Intent))

`notification_settings().await` Reads the current notification settings, `observe_notification_settings()` refreshs after the window has been activated, authorized or successfully scheduled. Android returns the state of the application switch and alarm channel, iOS returns the authorization level and the alarm, sound, angle setting. Open the system settings with `open_notification_settings().await`. Android Application Notices are open and reach the alarm channel when it exists. [Android Channel Settings](https://developer.android.com/reference/android/provider/Settings#ACTION_CHANNEL_NOTIFICATION_SETTINGS) · [Apple Notification Settings](https://developer.apple.com/documentation/usernotifications/unnotificationsettings)

On Android, enable both `notifications` and `restore-notifications` to restore scheduled reminders after reboot. XRack registers the private receiver and requests `RECEIVE_BOOT_COMPLETED` in the generated manifest. After unlock, the receiver reads the latest pending reminder for each ID from app storage. It schedules future reminders again and queues overdue reminders for delivery. [Example](../examples/mobile-notifications/BUILD.bazel) · [Android alarm scheduling](https://developer.android.com/develop/background-work/services/alarms#boot)

Use `window.schedule_local_notification_with_actions(notification, actions).await?` to attach buttons. Each `LocalNotificationAction` supplies a title and a route. Selecting the button opens the app and delivers its route through `Desktop::on_open_url`, including when the app starts cold. The notification's main tap continues to use `LocalNotification::route`. [Mobile reminders example](../examples/mobile-notifications/README.md)

## Multiple windows

`Window` Can bind `no-frame: true;` to hide the system title bar. `WindowMoveArea` can wrap the custom title bar, drag 4 logical pixels and start system movement, and the buttons and other interactive controls inside still process the respective input. Settings `enabled: false;` Only drags through windows in the region. The window sign is suspended when you open a menu, drop-down box or dialogue box.

A borderless window can be used `resize-border-width: 8px;` to enable zoom in the hit zone on four sides and four corners. The area avoids interactive controls, `resizable: false;` closes the zoom. The length of windows `min-width`, `min-height`, `max-width` and `max-height` will pass to the desktop host. Windows and Linux scale the edge of the system using winit, macOS updates the window border and keeps the side edges through AppKit. Run `bazel run //examples/layout:layout -- --frameless` experienceable.

Callback can be called `root.minimize()`, `root.maximize()`, `root.restore()`, `root.toggle-maximized()`, `root.set-full-screen(bool)` and `root.toggle-full-screen()`. `restore()` Request to restore normal windows. The window `window-active`, `minimized`, `maximized` and `full-screen` are read-only responsive states, sampled from the original window by the host. `minimized-known` indicates whether the current backend can report minimisation, for example, the value on Wayland is `false`. The host will wait for exit confirmation when the same switch request is sorted in the order in which it was sent and needs to be maximized after exit from the full screen. Custom titlebars can be used to update text with these attributes and barrier-free names.

`xrack_platform_winit::run_desktop` Runs multiple top layer components in the same winit event cycle. By `Desktop::open` creating a new window on startup or in any UI return of a window. `DesktopWindow::close` Closes the specified window. The event loop exits when all windows are closed, all tray icons are hidden or removed.

Handle `close-requested() => { … }` on the top-level `Window`. Return true to close or false to keep the window open. Title-bar close, `DesktopWindow::close()` and `root.close()` all use this handler. A DSL close request runs after the current callback. For unsaved changes, decline the first request, open a `MessageDialog`, clear the dirty flag on confirmation and request closure again. Try `bazel run //examples/form:form -- --close-guard`.

Declares a named `SecondaryWindow` under root `Window` with an example of a component that inherits `Window`. `visible <-> root.show-inspector;` Syncs the display status with the parent component, `show()`, `hide()` control display, `close()` submits the request for the closing of the sub-window. The sub-window will be closed and will be closed `visible` Write back `false`. Hides releases the original window and preserves the example of the sub-component, which continues to be edited when re-shows. When the parent window exits, the host releases the support window that it has. Run `bazel run //examples/counter:counter -- --secondary` experience.

Each window maintains its own focus, editing status, timer, primary dialogue box and local tasks. Following a change in the shared responsive model, the host refreshs the invalid window during the same cycle and consolidates the awakening time of the windows. Compatible surface reuse GPU device. Run `bazel run //examples/counter:counter -- --windows` to verify stand-alone count, shared status, step update, dynamic window opening and closing.

### iPad pointer input

On iPadOS, UIKits the mouse and touchpads up to `HoverHandler`, and the wheel and two-finger scroll with XRack `WheelHandler` and the viewport scroll path. Right mouse button, touchboard minor click and Control-click open `ContextMenuArea`. Finger can also press open menus or slide lists long enough. [Pointer example](../examples/ios/guide.md#mouse-and-trackpad-on-ipad)

<a name="ios-文件与相册"></a>

### iOS files and photos

iOS, the original dialogue `.xr` of the same XRack window queues with Files, albums and sharing panels initiated by Rust. Cancel Rust's request during queue will skip the corresponding panel. When the panel has been opened, cancel Rust's request will close it and UIKit will be closed before the next display. File export does not write to the destination directory when canceling before you start copying. Started document reproduction and photo import processing background.

The iOS host closes the system panel that it has opened when the component of the `.xr` dialogue leaves the active scene. The results of the request would be discarded, and the remaining valid requests would continue in line.

`DesktopWindow::select_color(initial, show_alpha).await` Queue to open the iOS system colour panel and return the final `Color` when the user closes the panel. Returns the initial alpha value when the transparency control is hidden. Palette output is converted to the 8-bit sRGB RGBA used by XRack. Channels beyond the sRGB range are cut. Discard Future will cancel the request.

`DesktopWindow::select_color_with_preview(initial, show_alpha, on_preview).await` The color of the editor will also be returned. Next-to-back quick updates may be merged and reversed by a task waiting for Future. You can update the temporary colour block in `spawn_local` and submit the final colour after Future returns.

`DesktopWindow::select_directory().await` Opens Files and returns the authorized `IosDirectory` and returns `Ok(None)` when cancelled. Reads a directory or file in a workspace `directory.with_read_access(relative_path, callback)` with empty paths to list a directory. The visit was released at the end of the recall.

`directory.bookmark_data()` You can generate system bookmarks that are stored in private storage by application. Reverts the directory using `IosDirectory::from_bookmark(&bytes)` on the work line after the next startup and then coordinates the reading. Bookmarks are invalid, directories are not available or the user returns an error when the authorization is revoked. Apply to open the Files request selection again.

### Android directory access

If the system directory selector returns `AndroidDirectory`, it can be called by the working line `persist_read_access()` to retain the permission to read the directory. Saves the return value for the application of a private directory and restores the directory with `AndroidDirectory::from_persisted_uri(&android_app, &saved)` when it is restarted. Android will check to save the read authorization. The user can reopen the selection when the authorization is revoked, the directory is removed or the document provider is not available. Apply `release_persisted_read_access()` to release old authorizations when replacing a memory directory. [Android Storage Access Framework](https://developer.android.com/training/data-storage/shared/documents-files#persist-permissions)

### Writable directories for standalone Rust apps

Select to save directories for both ends `DesktopWindow::select_writable_directory().await`. Catalogue operations and bookmarks are restored on the work-line. New files are subject to error by the same name item and data are maintained. [Example of directory notes](../examples/mobile-directory/README.md)

- Android saves read and write permissions with `persist_write_access()`, restarts with `AndroidDirectory::from_persisted_writable_uri(&android_app, &saved)`. `create_directory("exports")` returns the subdirectories, which can then be called `create_file("note.txt", "text/plain", bytes)`. Use `release_persisted_access()` to remove the read-and-write permission for the root directory, and after moving the directory, you can also call with the saved URI `AndroidDirectory::release_persisted_uri()`.
- iOS saves bookmarks with `bookmark_data()`, restarts and calls `IosDirectory::from_writable_bookmark(&saved)`. `create_directory("exports")` Callable after `create_file("exports/note.txt", bytes)`. Each operation is opened during the Files coordination visit.

### Read barcodes from photos

Call `desktop.decode_image_barcodes(path).await?` with a local image. For a newly captured photo or a photo from the picker, keep its owning result alive until decoding completes. The decoder runs on a worker and returns distinct pairs of format and text. A valid image with no textual codes returns an empty list. [Barcode photo example](../examples/mobile-barcodes/README.md)

### Android and iOS contact picker

Use `window.select_contact(ContactField::Phone).await?` to open the system picker during a user action. `ContactField::Email` requests an email address instead. The result contains the contact's display name and the selected value. Cancellation returns `Ok(None)`. [Contact picker example](../examples/mobile-contacts/README.md)

### Android and iOS album selection

`DesktopWindow::select_photos(limit).await` Open system photo selection, `limit` must be greater than zero. Returns `PhotoSelection` on success and returns `Ok(None)` on cancellation. `selection.paths()` Provides a private copy of the image application in the order in which the system returns. Keep `PhotoSelection` alive while reading, sharing or saving these files. [Example of photo and image taken](../examples/mobile-camera/README.md)

Android gives priority to the system Photo Picker and does not require access to the entire album. When the device lacks Photo Picker, use the System File Selector, which displays only pictures. When the file selector returns more than `limit`, XRack will report errors and allow application to retip the selection. [Android Photo Picker](https://developer.android.com/training/data-storage/shared/photo-picker)

iOS, `IosPhotoSelection` is the same type of current name. `selection.thumbnail(index, maximum_edge)` The results can be returned to the UI thread using the ImageIO decoding preview in the back-stage thread. The `into_image()` that calls the thumbnail is given the `Image` attribute to the image that can be written `.xr`. The iOS applications built by Bazel should be linked `PhotosUI` and `ImageIO`. [Example of Pocket Tasks Albums](../examples/ios/guide.md#pick-an-image-from-photos)

### Android and iOS share files

`DesktopWindow::share_file(path).await` and `DesktopWindow::share_files(paths).await` hand over one or more existing absolute path files to the System Sharing Panel. The caller needs to keep the source file until the end. iOS returns `Ok(true)` after system activity has been completed, Android returns `Ok(true)` after the user selects the recipient application. Returns `Ok(false)` when closing the shared panel.

Android uses the application cache copy and temporary read-only `content://` authorization. When the application still has cache space and the system authorization is valid, the receiving application can read copies after the selection has been closed. XRack has a shared copy that can be read for up to one day and is cleared of expired copies when new sharing is prepared. Bazel applies `//platforms/android:activity` to merge the corresponding provider declaration.

Both platforms can send notes and summaries to the same sharing panel using the Pocket Tasks **Notes → Share files**.

### Android and iOS batch export files

`DesktopWindow::export_files(paths).await` Enables the user to specify a target directory through the System File Selector and to copy a local file in the background. The path list must be non-empty, and all paths must point to the absolute path file that already exists. The caller needs to keep the source file until the end. Returns all copies after writing `Ok(true)` and returns `Ok(false)` when deselecting the directory. When a document of the same name is encountered, a copy adds a number suffix. If the file provider fails to write midway, `Err` contains the error information, the previously successfully saved file will remain in the selected directory.

Pocket Tasks of both platforms can export original notes and abstracts from **Notes → Export bundle**. Waits for the result in `spawn_local` to update the interface status. Android uses the directory given by the system. URI writes, iOS uses the coordinated access provided by Files.

### Add an event to the system calendar

Call `DesktopWindow::edit_calendar_event(draft).await` from a UI task on Android or iOS. Create the draft with `CalendarEvent::timed(title, start, end)` using Unix milliseconds, or with `CalendarEvent::all_day(title, start, end_exclusive)` using Gregorian `xrack_runtime::Date` values. For a single all-day event, use the next date as the exclusive end. Set `location` and `notes` if available.

On Android, `Opened` confirms that Android accepted the request to launch a calendar app, and `Unavailable` means no app handles the request. The calendar app owns the save or cancel interaction. On iOS, `Saved` and `Canceled` report the result returned by the system editor. Both platforms let the user review and change the draft without granting XRack calendar access. [Calendar example](../examples/mobile-calendar/README.md) · [Android Calendar intents](https://developer.android.com/identity/providers/calendar-provider#intents) · [Apple EventKit access](https://developer.apple.com/documentation/eventkit/accessing-the-event-store)

### Preview local documents on Android and iOS

Call `window.preview_file(path).await` from a UI task with an existing local file. iOS opens Quick Look and completes when the preview closes. Android hands a read-only `content://` snapshot to the viewer registered for the file type and completes when the launch is accepted. A false result means a compatible preview is unavailable. [Document preview sample](../examples/mobile-document-preview/README.md) · [Quick Look](https://developer.apple.com/documentation/QuickLook/QLPreviewController) · [Android file viewing](https://developer.android.com/training/package-visibility/use-cases)

### Print PDFs on Android and iOS

Call `window.print_pdf(path, title).await` in a UI task to open the system print panel for an existing local PDF. The system displays the preview and page selection. The future returns `Ok(true)` when the system accepts the document for printing or, on Android, saves it as a PDF. It returns `Ok(false)` when the user dismisses the panel. [Two-page sample](../examples/mobile-print-pdf/README.md) · [Android PrintManager](https://developer.android.com/reference/android/print/PrintManager) · [UIKit Printing](https://developer.apple.com/documentation/uikit/uiprintinteractioncontroller)

### System Tray

The Linux, MacOS and Windows desktop hosts can register `Desktop::register_tray` to inherit `SystemTrayIcon` top layer components. The tray application can run independently or open the window from the menu. `icon` Receives PNG or SVG images, `title` and `tooltip` to support responsive binding. `visible: false` Hides icons, parts and local tasks remain, `DesktopTray::close()` releases it. The desktop event loop exits when the last window and tray are closed.

The tray can declare a static `Menu`, menu content supports submenu, partition line, dynamic visibility, tick status and sharing `Action`. On macOS, `icon-template` enable the AppKit template icon, with an icon with a menu to open the original menu and a pure icon to process `clicked()`. On Windows, the left button activates the trigger `clicked()`, the right key or keyboard menu opens the primary menu, the empty `tooltip` uses `title`, and the Exceller re-registers the icon after restarting.

Linux needs a panel or desktop extension to support the protocol using Status NotifierItem and DBusMenu on the D-Bus session. Panel requests to activate the trigger `clicked()`, and the menu is presented by the panel. applies to re-register icons when the panel is activated or restarted later. D-Bus returns to the UI line through the Event Queue. The old panel cache menu command will expire after the menu has been updated.

Tray callback can `spawn_local` schedule UI thread tasks. Run `bazel run //examples/tray:tray`, open **XRack** menu in the system tray. Linux is available `dbus-run-session -- bazel run //crates/xrack-platform-winit:async_test -- status_notifier_round_trip --ignored` to run protocol tests in a stand-alone session.
