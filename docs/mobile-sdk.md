# XRack mobile SDK

For SDK contributors, see the [native hosts](../platforms/README.md), [Rust bindings](../bindings/README.md), [package layout](../bindings/sdk/README.md) and [consumer tests](../tests/mobile/README.md).

The mobile SDK ships a prebuilt XRack interpreter and native host. Gradle and Xcode can download the `xrackc` version that matches your SDK and compile `.xr` as part of the app build. Replace `X.Y.Z` below with a version published to your dependency source.

## Native view plugins

[Local checks, frame timing and physical-device checklist](testing/mobile.md) · [Optional Firebase Messaging adapter](../bindings/sdk/android/firebase/README.md)

Native plugins retain their original size during rectangular scrolling and clip both drawing and touches to the visible region. A covered or disabled anchor, an unsupported rotation or scale, or a cut through a rounded corner suspends the overlay. Mount a single native control or WebView on each anchor.

Use a named rectangle as an anchor. Register a factory with `XRackNativeViews` and mount it on `XRackSurfaceView` or `XRackView`. Each mount owns a separate view. The [Order Desk example](../examples/mobile-extensions/README.md) covers native buttons, repeated visits with independent drafts, push payloads, background tasks, bounded frame profiling and optional device integrations.

## Android

When cross-compiling the native ARM64 consumer on Windows, use
`bazel build --config=android-windows //tests/mobile:consumer`. This
configuration includes `--config=android`, keeps MSVC options on the Windows
host tools and passes the C++20 option accepted by NDK Clang. It uses a
separate output suffix so desktop and Android artifacts can coexist. Keep
the same configuration when locating `bazel-bin`.

The SDK supports Android API 26 and later. The published AAR includes `arm64-v8a` and `x86_64`, and Android selects the appropriate library for the device or emulator. Set `compileSdk = 36` or later. Kotlin projects need a compiler that can read Kotlin 2.4 metadata. Keep `mavenCentral()` and `google()` in `settings.gradle.kts`. To use the Android SDK archive locally, unzip it and register its `maven/` directory as a Maven repository. [Android ABIs](https://developer.android.com/ndk/guides/abis) · [Publishing an Android AAR](https://developer.android.com/build/publish-library)

```kotlin
// app/build.gradle.kts
val xrackVersion = providers.gradleProperty("xrackVersion").get()
val xrack = "io.github.smallsunsun1:xrack-mobile:$xrackVersion"
val xrackBuild = configurations.detachedConfiguration(
    dependencies.create("$xrack:gradle@gradle")
)
apply(from = xrackBuild.singleFile)

dependencies {
    implementation(xrack)
}
```

Set `xrackVersion=X.Y.Z` in `gradle.properties` and put the entry file at `src/main/xr/main.xr` in the app module. Gradle verifies the matching compiler archive and bundles `xrack/ui.mlir`, the interface, and the resource directory in the APK. Set `xrackEntry` to select another entry in the same source tree. `prepareBundledUi` copies those files to private app storage for a standalone Activity or `XRackSurfaceView.open`. You can copy large resources off the main thread on first launch, then return to the main thread to open the component.

```kotlin
val module = XRackSdk.prepareBundledUi(this)
startActivity(XRackSdk.createIntent(this, module, "App"))
```

The [standalone Kotlin and Gradle example](../tests/mobile/android/gradle) resolves the published AAR and build script, then embeds `XRackSurfaceView` in an Activity. Copy the contents of the [shared UI example](../tests/mobile/fixtures/sdk_ui) to the project's `src/main/xr/`. The example uses `import { Canvas } from "xrack/ui/canvas.xr";` to load a standard module from the compiler package. Gradle installs the compiler and modules together and recompiles `.xr` when they change.

### Embed XRack in an Android view

Add `XRackSurfaceView` to a native layout, or host it in a Compose `AndroidView`. It presents directly to an Android `Surface`. Call `open` and property APIs on the main thread. Call `close()` when the Activity or Compose view is permanently destroyed. When Android recreates the Surface, the component retains its properties and application state.

```kotlin
val view = XRackSurfaceView(context)
view.open(module, "Consumer")
view.setInt("count", 10L)
val count = view.getInt("count")
```

The `EmbeddedActivity` in `//tests/mobile:android_sdk_consumer` puts an XRack layout and native buttons in the same screen. The host can read and write public properties and handle callbacks from `.xr` clicks.

On an Android emulator, `//tests/mobile:embedded_android_ui_test` checks clicks, view resizing, and returning to the foreground. Pass `--test_arg=--apk=<absolute-path-to-apk>` and `--test_arg=--serial=<emulator-serial>`. When the standalone Gradle sample runs edge to edge, it applies system bar and cutout insets to its native root layout so the host buttons stay clickable. [Android edge-to-edge layout](https://developer.android.com/develop/ui/views/layout/edge-to-edge)

## iOS

The SDK supports iOS 18.2 and later and includes ARM64 binaries for devices and simulators. In Xcode 16.3 (Swift 6.1) or later, choose **Add Package Dependencies**, enter the published SwiftPM repository, and select a version. SwiftPM downloads the static iOS library and the Apple Silicon host `xrackc` using their checksums. Add `UI/main.xr` to your Swift package's UI target and link its library product into the app.

```swift
// Dependencies and target in Package.swift. Replace the repository URL, name, and version.
dependencies: [.package(url: "https://github.com/OWNER/xrack-swift.git", exact: "X.Y.Z")],
targets: [.target(
    name: "AppUI",
    dependencies: [.product(name: "XRackMobile", package: "xrack-swift")],
    exclude: ["UI"],
    plugins: [.plugin(name: "XRackCompile", package: "xrack-swift")]
)]
```

`XRackCompile` adds `ui.mlir`, `ui.json`, and `XRackResources.bundle` to the target's resource bundle. Fetch the two file URLs with `Bundle.module`. The runtime uses the same bundle to load images and other assets. `XRackView` is a UIKit view, and `XRackContent` embeds it in SwiftUI. Both present directly through a `CAMetalLayer` sized to the view and its pixel density. They pause or resume drawing and input with the owning `UIWindowScene` and release the surface when removed from a window.

```swift
import XRackMobile

let component = try XRackComponent(module: moduleURL, interface: interfaceURL, exportedName: "Consumer")
let view = XRackView(component: component)
try component.setInt("count", to: 10)
```

Native hosts can also use the C ABI. Unzip the iOS SDK archive and select **Add Local Package**. The included `XRackCompile` plugin uses the bundled `xrackc` and standard `xrack/ui` modules to compile `.xr` offline. [Standalone Xcode example](../tests/mobile/ios/make_ios_consumer.py) · [Public C ABI](../bindings/c/include/xrack/host.h) · [Apple binary package distribution](https://developer.apple.com/documentation/xcode/distributing-binary-frameworks-as-swift-packages)

### App resources

Keep images, fonts, translations, and local media opened by relative path in the UI source tree. Packaging preserves resource subdirectories. Imported `.xr` files can refer to resources in that tree relative to the file that declares them. Put only files meant to ship with the app in the UI tree. The scan skips `.xr` source files, hidden files, and symbolic links. Build-time references outside the tree are rejected. The host remains responsible for absolute paths and network media URLs it supplies at runtime.

A custom build can run `xrackc UI/main.xr --emit runtime-bundle --bundle-root UI -o build/xrack-ui`. Ship the resulting `ui.mlir`, `ui.json`, and `XRackResources.bundle` together in the app.

The standalone Xcode example's `XRackConsumer` scheme includes XCUITests for semantic activation, touch callbacks, resizing, and reading state from the same component after remounting.

## Embed XRack in Compose and SwiftUI

In a Compose project, set `xrackCompose=true` and declare the app's `androidx.compose.ui:ui` dependency. XRack's Gradle script compiles `dev.xrack.platform.compose.XRackContent` from the matching SDK source package with the app. [AndroidView lifecycle](https://developer.android.com/reference/kotlin/androidx/compose/ui/viewinterop/AndroidView.composable)

```kotlin
XRackContent(
    identity = module to "CompositionHost",
    onMount = { view ->
        view.open(module, "CompositionHost")
        null
    },
    onUpdate = { view ->
        val label = XRackValue.String(title)
        if (view.getValue("host-label") != label) view.setValue("host-label", label)
    },
)
```

Compose recomposition preserves the view and component state for the same `identity`. Use `onUpdate` to synchronize host state with XRack. When `identity` changes or the view leaves the composition, the adapter invokes the cleanup returned by `onMount` and closes the native view. The internal `FrameLayout` can hold anchored WebViews and file drag regions.

In a `LazyColumn`, pass `options = XRackContentOptions(sizeToContent = true, allowParentScrollInterception = true)`. The card measures its content on the axes Compose leaves flexible. Dragging a passive XRack item scrolls the Compose list, and an XRack viewport scrolls its own content before sending its remaining distance to the list. Use a stable list key and component identity for each item. The [standalone Compose consumer](../tests/mobile/android/compose) uses the published SDK coordinates and exercises sizing and nested scrolling. [AndroidView in lazy lists](https://developer.android.com/develop/ui/compose/migrate/interoperability-apis/views-in-compose#androidview_in_lazy_lists)

For a host layout that should keep its controls clear of the system bars and the software keyboard, apply `Modifier.safeDrawingPadding()` to the surrounding Compose layout. If the view still overlaps the keyboard, XRack insets the remaining overlap. [Compose window insets](https://developer.android.com/develop/ui/compose/system/insets-ui)

SwiftUI's `XRackContent` passes the UIKit view to `onMount`. When the `XRackComponent` changes or leaves the view tree, the adapter runs that mount's cleanup function. [UIKit view lifecycle in SwiftUI](https://developer.apple.com/documentation/swiftui/uiviewrepresentable)

```swift
XRackContent(component, onMount: { view in
    guard let web = try? view.attachWebView(anchor: "preview", url: pageURL) else {
        return nil
    }
    return { web.close() }
})
```

[Shared lifecycle example](../tests/mobile/fixtures/composition_host.xr)

The same example includes a form with a bottom-anchored Save button. Resize the host while the keyboard is open to try how the form retains the focused editor and keeps the button above the keyboard.

For an embedded form or card that should take up the size of its content, enable `view.sizeToContent` on `XRackSurfaceView` and use Android's `wrap_content` for the axes the component should size. In UIKit, set `XRackView.sizeToContent = true` to expose its ideal intrinsic size, or pass a size limit to `sizeThatFits(_:)` to measure under that limit. In SwiftUI, use `XRackContent(component, sizeToContent: true)` to measure against the layout's proposal. XRack honors window size preferences and measures wrapped text at the resulting width. A change to the measured size requests a new host layout. [Android measure specifications](https://developer.android.com/reference/android/view/View.MeasureSpec) · [SwiftUI size proposals](https://developer.apple.com/documentation/swiftui/uiviewrepresentable/sizethatfits(_:uiview:context:))

### Bind a Compose or SwiftUI control

The [shared card](../tests/mobile/android/compose/src/main/xr/main.xr) exposes a writable `count`, a read-only `doubled` value and a global `Favorites.starred` flag. The compiler generates `bindCount()`, `bindDoubled()` and `globalFavorites().bindStarred()`. Only writable properties have a write API. Use an observation or an async sequence for side effects.

**Compose** requires `xrackCompose=true`, a nonempty `xrackKotlinPackage`, the Compose plugin and Compose UI. Mount the generated component once in `XRackContent` and pass it to the composable that displays the native controls. Import `androidx.compose.runtime.getValue`, `androidx.compose.runtime.setValue` and `dev.xrack.platform.compose.rememberXRackState`.

```kotlin
@Composable
fun Counter(ui: XRackUI.BindingCard) {
    var count by rememberXRackState(ui.bindCount())
    val doubled by rememberXRackState(ui.bindDoubled())
    var starred by rememberXRackState(ui.globalFavorites().bindStarred())
    Column {
        Button(onClick = { count++ }) { Text("Count $count") }
        Text("Double $doubled")
        Switch(checked = starred, onCheckedChange = { starred = it })
    }
}
```

The generated Kotlin handles are stable within a component. Compose subscribes while the state is in the composition and disconnects on disposal. When replacing the component, pass the new generated object to the controls. An old handle cannot edit the replacement. See the [standalone Compose app](../tests/mobile/android/compose/src/main/kotlin/dev/xrack/compose/consumer/MainActivity.kt) for mounting and cleanup using only Foundation controls.

**SwiftUI** uses `XRackProperty<T>` for read-only values and `XRackMutableProperty<T>` for writable values. Both are observable objects. Create them once with the owning model and pass them to the view.

```swift
@MainActor
struct Counter: View {
    @ObservedObject var count: XRackMutableProperty<Int64>
    @ObservedObject var doubled: XRackProperty<Int64>
    @ObservedObject var starred: XRackMutableProperty<Bool>

    var body: some View {
        VStack {
            Stepper("Count \(count.value)", value: count.binding)
            Text("Double \(doubled.value)")
            Toggle("Favorite", isOn: starred.binding)
        }
    }
}

// Run once when constructing the screen, outside body.
let counter = try Counter(count: ui.bindCount(), doubled: ui.bindDoubled(),
                          starred: ui.globalFavorites().bindStarred())
```

An edit writes through to XRack immediately. A later update in the same turn reconciles the displayed value even if the XRack property returned to its previous value. SwiftUI writes report failures in `lastError`. Use `try property.write(value)` to handle a failure directly. Release the binding objects when their screen is no longer needed. See the [SwiftUI app](../tests/mobile/ios/consumer/SwiftUIBindingsApp.swift) for component replacement.

## Properties and host callbacks

The Swift and Kotlin SDKs use `XRackValue` for `bool`, `int`, `float`, `string`, named records, and lists. Lists preserve their element type, including empty lists of integers, strings, and named records. Register `on` for a callback declared in `.xr` to pass action arguments to the host. The host can also call that callback with `invoke` and read its return value.

```xr
export component SearchPanel inherits Window {
    in-out property <string> query: "XRack";
    in-out property <string> result: "";
    callback search(string) -> string;

    VerticalLayout {
        Button { text: "Search"; clicked => { root.result = root.search(root.query); } }
        Label { text <- root.result; }
    }
}
```

```kotlin
view.setValue("query", XRackValue.String("XRack"))
view.on("search") { arguments ->
    val query = (arguments.single() as XRackValue.String).value
    XRackValue.String("Selected $query")
}
val result = view.invoke("search", XRackValue.String("XRack"))
```

```swift
try component.set("query", to: .string("XRack"))
try component.on("search") { _, arguments in
    guard case .string(let query)? = arguments.first else { return .string("") }
    return .string("Selected \(query)")
}
let result = try component.invoke("search", [.string("XRack")])
```

Use property and callback APIs on the UI thread. Registering the same callback name replaces its handler. Android releases handlers on `close()`. Swift releases them with the component, which can be accessed through the callback arguments. For asynchronous work such as a network request, declare a callback without a return value, use a Kotlin coroutine or Swift `Task`, and return to the main thread to update properties.

### Connect a signal

Fixed functions generate an `invoke…` method. Callbacks also have an `on…` installer. Signals expose a `connect…` method and can have multiple independent listeners. For example, `signal projected(position: point3d);` generates the following calls.

```kotlin
val connection = ui.connectProjected { point -> println(point.z) }
ui.invokeProjectSample(XRackPoint2D(20.25, -3.5))
connection.close()
```

```swift
let connection = try ui.connectProjected { point in print(point.z) }
try ui.invokeProjectSample(XRackPoint2D(x: 20.25, y: -3.5))
connection.disconnect()
```

Keep the Swift connection alive while listening. Android retains listeners until the connection is closed or the view closes. Both APIs run on the UI thread. Values of type `XRackPoint2D` use logical pixels and `XRackPoint3D` uses world units. See the [shared fixture](../tests/mobile/fixtures/visual_values.xr).

### Observe a property

Use a property observation to keep a native label, toolbar or list in sync with XRack state. Use a signal when each occurrence matters, including repeated events with the same payload. Both return an `XRackConnection`.

The [order example](../tests/mobile/fixtures/record_models.xr) exports a derived property called `order-view` and the global `OrderBook.saved`. The generated observers use the same types as their getters.

```kotlin
// Keep both connections in the Activity and close them in onDestroy.
val orders = ui.observeOrderView { rows ->
    title = "Orders (${rows.size})"
}
val saved = ui.globalOrderBook().observeSaved(emitInitial = false) { rows ->
    ui.setPinStatus(rows.firstOrNull()?.title ?: "Empty")
}
```

```swift
// Keep both connections as properties of the scene or controller.
orders = try ui.observeOrderView { [weak self] rows in
    self?.title = "Orders (\(rows.count))"
}
saved = try ui.globalOrderBook().observeSaved(emitInitial: false) { [weak ui] rows in
    try ui?.setPinStatus(rows.first?.title ?? "Empty")
}
```

- Registration reads the current value on the UI thread. By default it also calls the handler immediately. With `emitInitial` set to `false`, the initial value is only the comparison baseline.
- Later changes schedule a read on the next turn of the main event loop. Multiple writes before that read produce one final value. Equal values, including equal list contents, produce no callback. An observer follows the dependencies of the current binding branch and requires no frame polling.
- Record-list observations return a snapshot. Use a live model for individual edits and stable row keys. A callback may write another property. A write to an observed dependency schedules a later turn. Avoid feedback loops.
- Call `disconnect()` to cancel pending delivery. Kotlin also supports `close()` and disconnects all subscriptions when the view closes or opens another component. Swift disconnects when the connection is released. Capture the UI weakly in long-lived callbacks.
- Registration errors are synchronous. Later read or handler errors disconnect the affected observer and call `onObservationError` on the owning view or component. With no error hook, the SDK logs the error.

For dynamic access use `view.observe("OrderBook.saved")` or `try component.observe("OrderBook.saved")` with an `XRackValue` handler. The [Android activity](../tests/mobile/android/consumer/RecordModelsActivity.kt) and [iOS scene](../tests/mobile/ios/consumer/RecordModelsApp.swift) exercise both the window and its shared model.

### Collect changes with Kotlin Flow and Swift concurrency

Use `watchOrderView()` when work belongs to a coroutine or a Swift task. The generated method exposes the same typed list as `getOrderView()`. `ui.globalOrderBook().watchSavedCount()` observes a shared property. Both read through the property tracker used by `observe…`.

Create the Kotlin flow on the UI thread. A collector can run on any dispatcher. The SDK registers and removes native observations on the main Looper. In an AndroidX Activity, collect while the page is visible.

```kotlin
val orders = ui.watchOrderView()
lifecycleScope.launch {
    repeatOnLifecycle(Lifecycle.State.STARTED) {
        orders.collect { rows -> title = "Orders (${rows.size})" }
    }
}
```

An Activity using a plain `MainScope` should cancel the scope in `onDestroy()`. Closing or reopening the view completes subscriptions on the retired component. A flow obtained before replacement cannot observe the replacement. Reacquire the generated UI object and its flows after opening another component.

Swift returns an `XRackPropertyChanges<Element>` asynchronous sequence. Create it on the main actor, keep the task handle and cancel it when the controller leaves the scene.

```swift
let orders = ui.watchOrderView()
orderTask = Task { @MainActor [weak self] in
    do {
        for try await rows in orders {
            self?.title = "Orders (\(rows.count))"
        }
    } catch {
        self?.title = error.localizedDescription
    }
}
```

Each collection or iteration takes its own initial snapshot on first use. Pass `emitInitial = false` in Kotlin or `emitInitial: false` in Swift to wait for the first change. Registration and decoding failures are delivered to the affected consumer. A slow consumer retains at most the latest pending snapshot. Use a signal for events where every occurrence matters.

Dynamic bindings use `view.watch("OrderBook.saved")` or `component.watch("OrderBook.saved")`. The [Android](../tests/mobile/android/consumer/RecordModelsActivity.kt) and [Swift](../tests/mobile/ios/consumer/RecordModelsApp.swift) examples update one label from both the window's order list and the global saved count.

### Generate typed Kotlin and Swift interfaces

When typed bindings are enabled, the compiler generates `XRackUI` from the same `.xr` source. Each exported component gets a type. Properties have getters, writable properties also have setters, and callbacks have `on` and `invoke` methods. Public records, enums, and lists retain their concrete types. The generator supports booleans, integers, floats, strings, colors, lengths, 2D and 3D points, dates, times, `ColorScheme`, records, user-defined enums, and lists supported by the SDK. Generation reports unsupported public types. Use the SDK and compiler from the same release.

Set `xrackKotlinPackage=dev.example.ui` in the Android Gradle properties. The script registers `XRackUI.kt` for that build variant and bundles the UI module and assets in the APK. Pass the `XRackSurfaceView` and prepared MLIR module to the generated component. [Generated sources in Android variants](https://developer.android.com/reference/tools/gradle-api/8.13/com/android/build/api/variant/SourceDirectories)

```kotlin
val ui = XRackUI.HostProbe(view, XRackSdk.prepareBundledUi(this))
ui.setRows(listOf(XRackUI.SearchRow("Shanghai", XRackUI.Place("CN", listOf("office")), 1.0)))
val count: Long = ui.getCount()
ui.onSearch { query -> updateSearch(query) }
```

For Swift, create an empty `UI/.xrack-swift-bindings` file in the target using `XRackCompile`. The generated `XRackUI.swift` is compiled with the target. Pass the generated component's `component` to `XRackContent` or `XRackView` to embed it.

```swift
let ui = try XRackUI.HostProbe(module: moduleURL, interface: interfaceURL)
try ui.setState(.ready(value0: .init(name: "Shanghai", tags: ["office"])))
let state = try ui.getState()
try ui.onSearch { query in updateSearch(query) }
```

Other build systems can run `xrackc --emit kotlin --kotlin-package dev.example.ui main.xr -o XRackUI.kt` or `xrackc --emit swift main.xr -o XRackUI.swift` directly. Use `--emit runtime-bundle --mobile-bindings kotlin` or `swift` to generate typed bindings, MLIR, and bundled assets in one step. [Public interface used in these examples](../bindings/host_probe.xr)

### Access an exported global

Each top-level component owns a tree of objects. Its pages and native host share the same globals. Opening a second component creates independent state. A generated global has no standalone window constructor.

```xr
export global Preferences {
    in-out property <ColorScheme> scheme: ColorScheme.system;
    in-out property <string> display-name: "Guest";
    signal renamed(name: string);
    callback rename(name: string);
    rename(name) => {
        root.display-name = name;
        root.renamed.emit(name);
    }
}

export component Profile inherits Window {
    color-scheme <- Preferences.scheme;
    Label { text <- Preferences.display-name; }
}
```

In Kotlin, keep the connection for the desired subscription lifetime. Opening a replacement component in the same view invalidates earlier global and model handles.

```kotlin
val module = XRackSdk.prepareBundledUi(this)
val ui = XRackUI.Profile(view, module)
val preferences = ui.globalPreferences()
val connection = preferences.connectRenamed { name -> println(name) }
preferences.setScheme(XRackColorScheme.DARK)
preferences.invokeRename("Mei")
val snapshot = view.saveState("Preferences.scheme", "Preferences.display-name")
connection.disconnect()
val restored = XRackUI.Profile(view, module, restoring = snapshot)
```

In Swift, access the global on the main actor. Capture the UI weakly when its callbacks refer back to it.

```swift
let ui = try XRackUI.Profile(module: moduleURL, interface: interfaceURL)
let preferences = ui.globalPreferences()
let connection = try preferences.connectRenamed { name in print(name) }
try preferences.setScheme(.dark)
try preferences.invokeRename("Mei")
let snapshot = try ui.component.saveState(["Preferences.scheme", "Preferences.display-name"])
connection.disconnect()
let restored = try XRackUI.Profile(module: moduleURL, interface: interfaceURL, restoring: snapshot)
```

Use `view.global("Preferences")` or `ui.component.global("Preferences")` for dynamic access. The first member operation validates the global. Qualified paths such as `Preferences.display-name` select writable properties in a snapshot. Private declarations and names of other windows are inaccessible. The [order example](../tests/mobile/fixtures/record_models.xr) also uses `modelSaved()` to move rows without losing their keys. See the [Kotlin activity](../tests/mobile/android/consumer/RecordModelsActivity.kt) and [Swift scene](../tests/mobile/ios/consumer/RecordModelsApp.swift).

| XRack | Kotlin | Swift |
| --- | --- | --- |
| `ColorScheme` | `XRackColorScheme.SYSTEM`, `.LIGHT`, `.DARK` | `XRackColorScheme.system`, `.light`, `.dark` |
| `Date` | `java.time.LocalDate` | `DateComponents` with year, month and day |
| `[Date]` | `List<LocalDate>` | `[DateComponents]` |
| `Time` | `java.time.LocalTime` at whole-second precision | `DateComponents` with hour, minute and second |

### Colors and lengths

When exporting `color` and `length` properties, the host interface generated is used `XRackColor` and `XRackLength` respectively. Length uses logical pixels to keep decimals. Colour is the `0xRRGGBBAA` sRGB value, the last byte is opacity. Kotlin can use Swift `XRackColor(red:green:blue:alpha:)` directly through the colour format `XRackColor.fromArgb(argb)` and `toArgb()` to connect Android.

Colours and lengths can also be used as callback parameters, return values or record fields. `Color` / `Length` or Swift `.color` / `.length` when using the parent `XRackValue` interface. You can save these values when the open writable property `saveState` is called, and you can save the colour channel and length precision when you restore. [Example of a theme value round trip](../tests/mobile/fixtures/visual_values.xr)

### Update record lists incrementally

List values in properties and callbacks are snapshots. To edit `.xr`'s `in-out property <[Order]> orders`, use `recordModel("orders")` to get the live model, then insert, replace, remove, or move rows. Replacement and movement preserve the affected row's identity and the identities of other retained rows. Indexes are zero-based, and a move takes the row's new position. Public read-only properties support model reads. Writes validate property access and record field types.

The resulting Kotlin and Swift interfaces provide the public record list `modelOrders()` as a typed access method. The returned model directly accepts the generated `Order` type, the same type of conversion used and the same properties used when reading and writing the line, and the same type of conversion with the return call. The read-only list model provides count, line reading and key search.

```kotlin
val orders = ui.modelOrders()
val key = orders.key(selectedIndex)
// After the request finishes, find and update the originally selected row on the UI thread.
val row = orders.row(key)
if (row != null) orders.replace(key, row.copy(title = newTitle))
```

```swift
let orders = try ui.modelOrders()
let key = try orders.key(at: selectedIndex)
if let row = try orders.row(for: key) {
    try orders.replace(key, with: .init(title: newTitle, accent: row.accent))
}
```

Row keys follow the lines in the same model and remain stable when the line values are inserted, moved or replaced. After deleting the line or binding a new list of properties, the old key search returns empty and the old key replaces or deletes returns `false`. Row keys survive the run-time model and apply the persistent ID in the business data to restart the connection record. [Examples of typed lists and row status](../tests/mobile/fixtures/record_models.xr)

Swift model object associated to create it `XRackComponent`. On Android, get the model object of the current component after each time `XRackSurfaceView.open()`.

```kotlin
val orders = view.recordModel("orders")
val first = orders.row(0)
orders.replace(0, first.copy(fields = first.fields + ("title" to XRackValue.String("Processed"))))
```

```swift
let orders = try component.recordModel("orders")
if case .record(let type, var fields) = try orders.row(at: 0) {
    fields["title"] = .string("Processed")
    try orders.replace(at: 0, with: .record(type: type, fields: fields))
}
```

### Interface Language

Kotlin and Swift SDK create components to read the application 's language preference. When the system language changes, the still-mounted Android view updates the translation during the configuration change, and the UIKit view rereads the language preference when the context is activated. Apply that you can also restore the following system using the specified language of Kotlin `view.setLocale("fr-CA")` or Swift `try component.setLocale("fr-CA")`, into `null` or `nil`. Lists the language package `CFBundleLocalizations` on iOS, and Android applies the language `android:localeConfig` that can be used to set up a statement to support the system. [Example of moving language](../examples/mobile-localization/README.md) · [Android Application Language](https://developer.android.com/guide/topics/resources/app-languages) · [iOS Language Selection](https://developer.apple.com/library/archive/qa/qa1828/_index.html)

<a name="网络状态"></a>

### Network Status

Android uses `XRackNetworkMonitor(context)` to observe the default network, which `status` is `StateFlow<XRackNetworkStatus>`. Collect status within UI life cycle, cancel collection co-ordinated and call `close()` at the end. Declaration of consumption application `android.permission.ACCESS_NETWORK_STATE`.

Swift starts observation with `XRackNetworkMonitor()` and receives updates through `for await status in monitor.updates` in `Task`. Keeps the viewer until after the subscription, the call `cancel()` will stop observing and end the stream. Both ends can write the status to the same group `.xr` attribute. [Example of network status](../examples/mobile-network/README.md)

### Background downloads

Use `XRackDownloads` for HTTP or HTTPS files that should continue downloading while a view or app is in the background. Save the returned ID with the item that requested the download. Read `status` after relaunch to recover progress or a completed file. `receivedBytes` works with an unknown `totalBytes`, and `file` is available after completion. `remove` cancels an active request or removes its managed file. Copy a completed file into your own durable storage if it should outlive the system's download entry.

In Kotlin, construct `XRackDownloads(context)`, call `enqueue(uri)`, and query `status(id)` from a coroutine. The app must declare `android.permission.INTERNET`. Android's `DownloadManager` owns the transfer and reports its native failure reason, including HTTP status codes. [Android DownloadManager](https://developer.android.com/reference/android/app/DownloadManager)

In Swift, use `XRackDownloads.shared.enqueue(url)` and `try await XRackDownloads.shared.status(id)`. Forward `application(_:handleEventsForBackgroundURLSession:completionHandler:)` to `handleBackgroundEvents(for:completionHandler:)`. The method returns `false` for identifiers owned by another service. The system can deliver background session events after resuming or relaunching the app. A user force-quit cancels background transfers on iOS. [Apple background URL sessions](https://developer.apple.com/documentation/foundation/downloading-files-in-the-background)

The [Offline downloads example](../examples/mobile-downloads/README.md) shows a shared `.xr` progress page with Kotlin and Swift hosts. Its local HTTP server is for simulator testing.

### Back and forth switch

An embedded `.xr` page can read `Window.application-state` and use `application-state-changed(state)` without passing a status property from Kotlin or Swift. XRack connects it to the Activity or scene that hosts the view. Use the native observer when host logic needs the same lifecycle. [Shared page](../examples/mobile-lifecycle/README.md) · [Window lifecycle API](language.md#application-lifecycle)

Kotlin and Swift hosts can use `XRackApplicationLifecycle` to observe the life cycle of the system on their page. The active state is suitable to refresh the page, suspend the rotation when the interaction is temporarily lost and save the draft when you enter the background. Subscriptions provide up-to-date status, with a possible consolidation of a continuous short switch. The time available for implementation upon entering the background is determined by the system. [A life-cycle portal for independent Rust applications](desktop.md#mobile-app-events)

Create `XRackApplicationLifecycle(activity)` in Android main thread. Its `state` is `StateFlow<XRackApplicationState>` which is readable `state.value` or collected in UI co-operation. The current Activity is still visible, but enters `Inactive` when the focus of the window is lost in the breakscreen, dialogue, etc. Enter `Background` when Activity stops, and automatically disables the system on destruction. Call `close()` at early end of observation and cancel the collection process. [Android Activity Life Cycle](https://developer.android.com/reference/android/app/Application.ActivityLifecycleCallbacks)

Creates `XRackApplicationLifecycle(scene:)` with the current window `UIWindowScene` on the Swift mainline, reads `state` simultaneously, or updates the business status with `for await state in lifecycle.updates` in the task. Each scene is reported `.active`, `.inactive` and `.background`. Keeps the viewer until the end of the task, calls `cancel()` or the scene is disconnected, and the update stream ends. [UIKit scene life cycle](https://developer.apple.com/documentation/uikit/managing-your-app-s-life-cycle)

Both ends share the same.xr example. Android validates the dialogue box through `embedded_android_ui_test --test_arg=--application-lifecycle`, returns to the desktop and reactivates. iOS `make_ios_consumer.py --application-lifecycle` Generate projects and run `ApplicationLifecycleUITests`. [Example of shared life cycle](../examples/mobile-lifecycle/application_lifecycle.xr)

### Run work only while active

Use `repeatWhileActive` for polling, sensor subscriptions and other work tied to an interactive screen. Each registration starts once when active, including late registration. Losing activity cancels the current run. Reactivation waits for cleanup to finish and starts a fresh run. An operation that returns normally waits for the next activation. Multiple registrations can coexist with the regular lifecycle events.

In Kotlin, launch the suspending call in a scope owned by the screen. Cancel the returned job to stop one subscription, or close the lifecycle when the activity is destroyed.

```kotlin
val watch = scope.launch {
    lifecycle.repeatWhileActive {
        XRackPowerMonitor(activity).use { monitor ->
            monitor.status.collect { status -> updatePowerPolicy(status) }
        }
    }
}
// When the user opts out:
watch.cancel()
```

In Swift, call the method on the main actor. The observer keeps the registration until you cancel it or the scene disconnects.

```swift
let watch = lifecycle.repeatWhileActive { [weak self] in
    let monitor = XRackPowerMonitor()
    defer { monitor.cancel() }
    for await status in monitor.updates {
        guard !Task.isCancelled else { return }
        self?.updatePowerPolicy(status)
    }
}
// When the user opts out:
watch.cancel()
```

Keep operations cancellation-aware. A blocking call or an independently spawned task can outlive deactivation. Check for cancellation after noninterruptible work before updating the UI. For standalone Rust apps use [DesktopWindow::repeat_while_active](../examples/mobile-lifecycle/README.md#run-work-only-while-active).

### Certificate Storage

`XRackCredentialStore` is suitable for saving binary data such as refreshing tokens. Read and write are done in the line of work. Writes the same name entry overwhelms the original value and removes the missing entry successfully. Reads the return `null` or `nil` to indicate that the entry is missing, and empty bytes remain saved data. The host can write the login status to the.xr component, leaving the token itself in the business code.

The Kotlin construction function accepts an application or an Activity `Context`. SDK and the independent Rust applications reuse Android Keystore backend, the key is kept by the system and encrypted records are kept in the application of the private `no_backup` directory. [Android Keystore](https://developer.android.com/privacy-and-security/keystore)

```kotlin
val credentials = XRackCredentialStore(activity)
credentials.write("refresh-token", tokenBytes)
val restoredToken = credentials.read("refresh-token")
// On sign-out, call credentials.remove("refresh-token").
```

Swift has access to the certificate through the host's Keychain application. The entry is read only when the device is unlocked and bound to the current device. Applys the range of access using your own signature and default Keychain. Validation works are individually configured for the emulator to apply identity. [Apple Keychain Accessible Level](https://developer.apple.com/documentation/security/ksecattraccessiblewhenunlockedthisdeviceonly)

```swift
let credentials = XRackCredentialStore()
try await credentials.write("refresh-token", value: tokenData)
let restoredToken = try await credentials.read("refresh-token")
// On sign-out, call try await credentials.remove("refresh-token").
```

Android uses `--ez xrack-credentials true` to start embedding examples and can also run `embedded_android_ui_test` and upload `--test_arg=--credentials`. iOS uses `make_ios_consumer.py --credentials` to generate signature configuration and test projects and then run `CredentialStoreUITests`. Both ends use the same documented illustrative interface. [Common.xr example](../examples/mobile-credentials/credentials.xr)

<a name="设备认证"></a>

### Device authentication

After a user click to unlock or confirm sensitive operations, the Kotlin co-ordinate can be called `XRackDeviceAuthentication.authenticate(activity, "Unlock private notes")`, the Swift main thread `Task` can be called `try await XRackDeviceAuthentication.authenticate(reason: "Unlock private notes")`. Both ends return pass, cancel or are not available. It is only through the implementation of operations requiring secondary validation. Cancels the host's task and closes the corresponding system request.

Android applies the declaration `android.permission.USE_BIOMETRIC`. Supported systems use strong biometrics or system lock screens, and API 26 to 29 use system lock screens. Enable iOS application of Face ID to write in Info.plist `NSFaceIDUsageDescription`. The authentication returns only the result of the operation, and the application determines when to re-lock the page within your own life cycle. To protect the information in storage, the corresponding encryption and certificate storage mechanisms continue to be used. [Example of Device Authentication](../examples/mobile-authentication/README.md) · [Android BiometricPrompt](https://developer.android.com/reference/android/hardware/biometrics/BiometricPrompt.Builder) · [Apple LocalAuthentication](https://developer.apple.com/documentation/localauthentication/lacontext)

### foreground position.

Embedded hosts can `XRackLocationClient` read the current position once, or subscribe to continuous updates for map pages. Positioning results include longitude, horizontal precision (m) and measurement time. Updates continuously buffer against the latest results. Releases the system listening on call or subscription and ends when the host returns to the background.

The Kotlin construction function accepts Activity and its AndroidX `Lifecycle`. Apply in your own Manifest declaration `ACCESS_COARSE_LOCATION`, redeclare `ACCESS_FINE_LOCATION` when precise location is required, and request permission from the host. After the user selects the approximate location, `authorization()` returns `APPROXIMATE`, using the same set of interfaces. [Android Positioning Permissions](https://developer.android.com/develop/sensors-and-location/location/permissions/runtime)

```kotlin
val location = XRackLocationClient(this, lifecycle)
// Call from a coroutine after the host confirms authorization.
val fix = location.current()
location.updates(minimumDistanceMeters = 10f).collect { position ->
    updateMap(position.latitude, position.longitude)
}
```

Swift provides `NSLocationWhenInUseUsageDescription` in Info. list and constructs the client with the current window `UIWindowScene`. The SwiftUI or UIKit pages can use `requestAuthorization()` permissions to use them after a user clicks. Returns `.approximate` when the system selects its 'general position '. [Apple Core Location](https://developer.apple.com/documentation/corelocation/cllocationmanager)

Kotlin's `observeAuthorization()` returns the authorized Flow, and the host re-examines when it returns to the foreground. Swift 's same name interface returns to the scene observer and also receives a change of authority from CoreLocation. (b) Distinguishing the general and precise location of the two; The observation authorization does not itself trigger positioning. You can cancel the Kotlin collection task when you leave the page, or call the viewer `cancel()` in Swift. [CoreLocation Change of Mandate](https://developer.apple.com/documentation/corelocation/cllocationmanagerdelegate/locationmanagerdidchangeauthorization%28_%3A%29)

```swift
let location = XRackLocationClient(scene: windowScene)
let access = try await location.requestAuthorization()
if access == .precise || access == .approximate {
    let fix = try await location.current()
    for try await position in try location.updates(minimumDistanceMeters: 10) {
        updateMap(position.latitude, position.longitude)
    }
}
```

Android can use `--ez xrack-location true` to start an example of SDK, and can also pass `//examples/mobile-location:android_location_ui_test` SDK consumption APK to `--test_arg=--embedded`. iOS Generates Xcode projects with `make_ios_consumer.py --location`. Use examples of interfaces and equipment reused for stand-alone applications. [Example of location](../examples/mobile-location/README.md)

### Power and thermal status

Kotlin apps can collect `XRackPowerMonitor(context).status`, a `StateFlow<XRackPowerStatus>`. Call `close()` when finished. Swift apps can read `XRackPowerMonitor().status` on the main actor or collect `updates` while retaining the monitor. Call `cancel()` to stop observing and close the stream.

Both hosts expose a power-saving flag and an optional thermal tier. Android 26–28 report no thermal tier. On Android 29 and later, light and moderate pressure map to Fair, severe pressure maps to Serious, and critical through shutdown map to Critical. [Android PowerManager](https://developer.android.com/reference/android/os/PowerManager) · [Apple thermal state](https://developer.apple.com/documentation/foundation/processinfo/thermalstate-swift.property)

### Motion sensors

`XRackMotionSensors` exposes the accelerometer and gyroscope to Kotlin and Swift hosts. Acceleration includes gravity and is reported in m/s². Angular velocity is reported in radians per second. Samples use device axes and monotonic timestamps in seconds since boot. Check availability on the current device before presenting a sensor control. [Android sensor coordinates and units](https://developer.android.com/reference/android/hardware/SensorEvent) · [Core Motion accelerometer data](https://developer.apple.com/documentation/coremotion/getting-raw-accelerometer-events)

On Android, collect `XRackMotionSensors(context, lifecycle).samples(XRackMotionSensor.ACCELEROMETER)`. Collection registers the listener while the lifecycle is resumed. Pausing or cancelling unregisters it. Sampling defaults to 20 ms, with a 5 ms minimum for the permission-free Android rate. [Android sampling and lifecycle](https://developer.android.com/develop/sensors-and-location/sensors/sensors_overview)

On iOS, add `NSMotionUsageDescription` to the app's Info.plist. Call `try XRackMotionSensors.shared.observe(.accelerometer, in: scene)` and consume the returned observation's `updates`. Retain the observation while collecting. The scene suspends sampling when inactive and resumes on activation. Cancel the observation or its collecting task to end the subscription. [Core Motion manager](https://developer.apple.com/documentation/coremotion/cmmotionmanager) · [Motion usage description](https://developer.apple.com/documentation/bundleresources/information-property-list/nsmotionusagedescription)

The SDK's `MotionConsumer` fixture uses `--ez xrack-motion true` on Android and `--motion` on iOS. The Android emulator test accepts `--test_arg=--motion` and injects both motion sensors using the emulator console. The iOS simulator test verifies the unavailable-sensor path.

Rust AOT apps can use `Desktop::watch_motion` with the same units and device axes. See the [Rust mobile motion example](../examples/mobile-motion/) for the complete app and simulator commands.

### Organisation

Embedded applications can send local alarms to the system schedule. The same ID will replace the reminder that is still waiting. Removes the alarm already displayed in the system notification centre to be sent at the time of cancellation. After a user click notification, the host takes an ID and an optional business path and decides which page to open.

Android 13 and beyond, apply its Manifest declaration `POST_NOTIFICATIONS` and request permission from the interface. Use `XRackLocalNotifications.isEnabled(activity)` to check applications and alarm channels for switches. A reminder is arranged during the coordination process that the delay is in milliseconds and the system is delivered according to an inaccurate alarm policy. [Android Notification Permission](https://developer.android.com/develop/ui/views/notifications/notification-permission) · [Android Alarm Schedule](https://developer.android.com/reference/android/app/AlarmManager)

Kotlin 's `XRackLocalNotifications.observeSettings(activity)` returns the application notification general switch and alarm channel status, respectively. Channels may not be created, activated or closed. Apply an open notification and when the alarm channel exists `openSettings(activity)` opens the channel settings directly, otherwise the notification settings for the application are opened. Swift's `observeSettings(in:)` returns authorization, alarm, sound and agular setting that can be used to open the notification setting for this application `openSettings()`. Reactivate and refresh the status of both ends on the corresponding page. [Android Channel Settings](https://developer.android.com/reference/android/provider/Settings#ACTION_CHANNEL_NOTIFICATION_SETTINGS) · [Apple Notification Settings](https://developer.apple.com/documentation/usernotifications/unnotificationsettings)

```kotlin
XRackLocalNotifications.schedule(activity, XRackLocalNotifications.Request(
    id = "field-trip", title = "Trip reminder", body = "Review today’s itinerary",
    route = "itinerary/42", delayMillis = 60_000,
))
// Call XRackLocalNotifications.cancel(activity, "field-trip") to withdraw the reminder.
```

Call `XRackLocalNotifications.activation(intent)` in `onCreate` and `onNewIntent` to read the selected notification's ID and route. Validate the route before navigating. For restoration after reboot, declare `android.permission.RECEIVE_BOOT_COMPLETED` and add an `android.intent.action.BOOT_COMPLETED` filter to the SDK's non-exported `dev.xrack.platform.XRackNotifications` receiver in your host manifest. [Standalone Bazel equivalent](../examples/mobile-notifications/BUILD.bazel)

For an Android document task, pass the task's original `Intent.data` to `schedule(activity, request, documentUri)`. Use a stable absolute URI for each document and a document root Activity declared with `android:documentLaunchMode="intoExisting"`. XRack preserves the URI with the scheduled reminder. Android matches the Activity and URI, clears any activities above the matching document root, or creates the document task if it is gone. Handle a fresh launch Intent in `onCreate` and subsequent taps in `onNewIntent`. The SDK consumer test `--test_arg=--local-notification-documents` opens two tasks rooted at the same Activity and verifies that delayed reminders return to the correct task, including after process death. [Android document tasks](https://developer.android.com/guide/components/activities/recents)

iOS uses `authorizationStatus()` search permissions, and `requestAuthorization()` requests permissions. The delay unit is the second. The host sets its own `UNUserNotificationCenterDelegate` on application startup, calls `XRackLocalNotifications.activation(from: response)` in `didReceive` and determines how the foreground is displayed by `willPresent`. You can also process cold startup from `UIScene.ConnectionOptions.notificationResponse` when using the UIKit scene. [Apple local announcement](https://developer.apple.com/documentation/usernotifications/scheduling-a-notification-locally-from-your-app) · [Notification Agent](https://developer.apple.com/documentation/usernotifications/unusernotificationcenterdelegate)

For a UIKit app with multiple windows, keep one `XRackLocalNotifications.ActivationQueue` on the main actor. Pass the scene's `session.persistentIdentifier` to `enqueue(_:forScene:)` when a response provides `targetScene` or arrives in the scene's connection options. Once the component is mounted, use `take(forScene:)` to consume its taps. The queue matches duplicate responses from both paths, preserves newly delivered reminders that reuse the same notification ID, and keeps up to 32 pending taps and 32 recent deliveries. Pass `includingUntargeted: true` after the host selects a destination for a response with no scene. [Notification response target scene](https://developer.apple.com/documentation/usernotifications/unnotificationresponse/targetscene)

Set `Request.targetContentIdentifier` and a matching `UISceneActivationConditions` preference to help UIKit select the right window. When a route requires a particular open session, resolve `Activation.targetContentIdentifier` against the app's sessions and request activation of that session if UIKit chose a different scene. The iPad SwiftPM example uses the scheduling window's session identifier, opens a second window before tapping the notification, and checks that an ordinary new window starts without a previous tap. [UIKit scene activation conditions](https://developer.apple.com/documentation/uikit/uisceneactivationconditions)

```swift
if try await XRackLocalNotifications.requestAuthorization() {
    try await XRackLocalNotifications.schedule(.init(
        id: "field-trip", title: "Trip reminder", body: "Review today’s itinerary",
        route: "itinerary/42", delay: 60
    ))
}
// Call XRackLocalNotifications.cancel(id: "field-trip") to withdraw the reminder.
```

Android initiates the validation project with `--ez xrack-reminders true`, or runs `embedded_android_ui_test` and uploads `--test_arg=--local-notifications`. iOS `make_ios_consumer.py --local-notifications` Generate items and run `LocalNotificationsUITests`. [Common.xr example](../tests/mobile/fixtures/local_notifications.xr)

### Notification actions

Use `XRackLocalNotifications.scheduleWithActions(activity, request, actions)` on Kotlin and `XRackLocalNotifications.schedule(request, actions: actions)` on Swift. Each action has a title and its own route. When the user chooses one, the system brings the app forward and the existing activation handler receives that route and the reminder's ID. Tapping the notification itself still uses the request's route.

For UIKit, implement `userNotificationCenter(_:didReceive:withCompletionHandler:)`. Process the response and invoke its completion inside `Task { @MainActor in … }`. UIKit uses that completion to update the scene when a foreground action starts the app.

Notifications accept up to three actions. The OS decides which buttons to show in a compact view. Expand the notification to see the available actions. For Android document tasks, pass the original document URI to `scheduleWithActions`. iOS preserves the requested scene identifier in the activation. Use reusable button titles so iOS can reuse the corresponding registered category. [Android notification actions](https://developer.android.com/develop/ui/views/notifications/build-notification#Actions) · [iOS notification categories](https://developer.apple.com/documentation/usernotifications/unnotificationcategory)

### External links and deep chains

`XRackAppLinks` You can open browsers from user operations, other applications registered in the system, or host's own system settings. Android's `openExternalUrl(activity, url)` and Swift's `try await openExternalURL(url)` return system to accept requests. Relative address and `file:`, `content:`, `intent:` protocols are rejected. Android and Swift hosts open the settings with `openAppSettings(activity)` and `await openAppSettings()`, respectively. [Android System Link](https://developer.android.com/training/package-visibility/use-cases#open-urls) · [Swift System Link](https://developer.apple.com/documentation/uikit/uiapplication/open(_:options:completionhandler:))

Android registers Manifest `VIEW`, `DEFAULT`, `BROWSABLE` and applied supported protocols or domain names in host Activity. Pass `onCreate` to `XRackAppLinks.incomingUrl(intent)` the Intent received by `onNewIntent`. Single window applies configuration `singleTop` so that the top of the stack receives the new link. [Android Deep Chain Configuration](https://developer.android.com/guide/navigation/design/deep-link)

The UIKit host can use `XRackAppLinks.incomingURLs(from: options)` to read access to the connection scene, process it by the same name `openURLContexts` and use `incomingURL(from: activity)` to read Universal Link in `scene(_:continue:)`. SwiftUI can hand over the URL `incomingURL(url)` that the system has entered to `onOpenURL`. Custom protocols are registered `CFBundleURLTypes` and HTTPS access requires configuration of system domain association. Routes are still subject to validation by the applicable protocol, domain name and path. [UIKit scene connection](https://developer.apple.com/documentation/uikit/uiscene/connectionoptions) · [iOS Universal Links Configuration](https://developer.apple.com/documentation/xcode/supporting-universal-links-in-your-app)

The SDK example opens the order with a deep chain and displays the search parameters after decoded. Android passed SDK AAPK to `embedded_android_ui_test` and attached `--test_arg=--app-links`. iOS `make_ios_consumer.py --app-links` Generate projects and run `AppLinksUITests`. [Common.xr example](../examples/mobile-quick-actions/app_links.xr)

### App icon shortcuts

Android hosts call the suspending `XRackAppShortcuts.replace(context, launcher, actions)` from a coroutine. Pass the `ComponentName` of the app's launcher activity. Read the shortcut's `ACTION_VIEW` route with `XRackAppLinks.incomingUrl(intent)` in `onCreate` and `onNewIntent`. A `false` result means the platform has throttled the update. [Android ShortcutManager](https://developer.android.com/reference/android/content/pm/ShortcutManager)

Swift hosts call `try XRackAppShortcuts.replace(actions)` on the main actor. `XRackAppLinks.incomingURLs(from: connectionOptions)` includes a launch shortcut. In `windowScene(_:performActionFor:completionHandler:)`, use `XRackAppShortcuts.route(from:)` and complete with the result of routing. [UIKit Home Screen quick actions](https://developer.apple.com/documentation/uikit/add-home-screen-quick-actions)

Each `XRackAppShortcut` has a unique ID, title, absolute app-link route and optional subtitle. Each call replaces the dynamic shortcuts for the entire app. Pass an empty list to remove them. Route only the destinations the app accepts, using the same handler as your external links. [Orders example and tests](../examples/mobile-quick-actions/README.md)

### Browser authorization

Create an `XRackBrowserAuthorization` with your provider's HTTPS authorization endpoint, public client ID, registered redirect URI and scopes. Open its URL using `XRackAppLinks` and forward app links to `receive`. Each request uses fresh state and a PKCE S256 challenge. On a matching response, copy the code and verifier into the application's token request to the configured provider. For multiple providers, use a distinct registered redirect for each issuer.

Keep the pending authorization in the host while the browser is open. Android uses `close()` and Swift uses `cancel()` to abandon a transaction. A host process restart requires a fresh sign-in. Use Android App Links and iOS Universal Links when the provider and app use a verified HTTPS redirect. [Sample and device tests](../examples/mobile-browser-auth/README.md) · [OAuth for native apps](https://datatracker.ietf.org/doc/html/rfc8252) · [OAuth security guidance](https://datatracker.ietf.org/doc/html/rfc9700)

### Embedded Web

`XRackSurfaceView.attachWebView(anchor, url, enableMessages = true)` and `XRackView.attachWebView(anchor:url:enableMessages:)` can place the original page on the.xr's famous rectangle. Android uses SurfaceView as a direct subview `FrameLayout` and SDK adds the web page to the same container. iOS directly hangs to the UIKit view. The anchor uses a fully visible, non-variable rectangle. The web page is temporarily hidden when the shell layer appears, the window enters the background and releases the original page and returns to the foreground for the last specified URL loading.

Threads can be used to navigate, receive and send text and close pages. The page calls when sending messages to Android `window.xrackPostMessage(text)` and to iOS `window.webkit.messageHandlers.xrack.postMessage(text)`. Android master document can be sent after `xrack-ready` event. Host reads by `takeMessage()`, `postMessage()` triggers `xrack` events on the web page. When the message is enabled, the transmission is limited to the first URL of the same source document. The upper limit for single text is 64 KiB and the maximum number of queues to be retained is 32. [WebView API for independent applications](desktop.md#in-app-webview) · [Common UI Example](../tests/mobile/fixtures/web_view.xr)

The AAPK test `embedded_android_ui_test --test_arg=--web-view` starts local web service. iOS uses `make_ios_consumer.py --web-view` to generate projects, start `python3 -m http.server 37831 --bind 127.0.0.1 --directory tests/mobile/fixtures/web_view` the test web page, run `WebViewUITests`.

<a name="移动端系统栏"></a>

### Mobile system bars

On Android, call `XRackSystemBars(...).applyTo(window)` on the main thread. In UIKit, use `XRackViewController(component:systemBars:)` as the window’s root controller and update its `systemBars` property. In an existing container controller, the parent determines which child controls the appearance of the bars. [System bars example](../examples/mobile-system-bars/README.md)

<a name="接收外部文档"></a>

### Receive external documents

Host continues to receive events through its own Activity or scene agency. Kotlin will `onCreate` or `onNewIntent` receive Intent into `XRackOpenedDocuments.copyFromIntent(context, intent, maxTotalBytes)`, read `files` in the co-ordinated process and release the batch by `use` or `close()`.

Swift transports the file URL `try await XRackOpenedDocuments.copy(from: urls, maxTotalBytes: limit)` received by the scene agent. Cold startup `UIScene.ConnectionOptions.urlContexts`, running `scene(_:openURLContexts:)`. SDK coordinates reading at work and returns batches with cache files until the object is released. Each end handles the upper limit by batch and cleans the provisional copy if it fails. [Example of document received](../examples/mobile-documents/README.md)

Android `XRackOpenedDocuments.sharedText` contains the plain text or link accompanying a share. A pure text share has an empty `files` array. Declare the applicable SEND intent filters in the host manifest. The same byte budget covers UTF-8 text and copied files. [Android share intents](https://developer.android.com/training/sharing/receive)

### Android share inbox

Construct `XRackShareInbox(context)` in a share receiver Activity. In `onCreate` and `onNewIntent`, use `XRackShareInbox.accepts(intent)` to identify a share or document-open intent. Await `inbox.accept(intent, maxTotalBytes)` while the incoming URI grants are available. The inbox applies one byte limit to text and attachments and publishes the whole delivery at once. [Android temporary file grants](https://developer.android.com/training/secure-file-sharing/share-file)

Read `inbox.pending()` after launch or when returning to the foreground. Each item contains a stable ID, optional text and private files in their original order. Call `inbox.acknowledge(item.id)` after importing or discarding it. A complete delivery survives Activity and process recreation. [Android sample](../examples/mobile-share-inbox/README.md)

### Receive shares through an iOS Share Extension

Link the Swift package's **XRackShareInbox** product into the containing app and its Share Extension. Enable the same App Group on both targets. The extension passes its `NSExtensionItem` values to `try await inbox.accept(items, maxTotalBytes: limit)` while its item providers are in scope, then completes the extension request. The extension copies files by stream and publishes the batch atomically once copied. [Apple App Groups](https://developer.apple.com/documentation/xcode/configuring-app-groups) · [Apple Share Extensions](https://developer.apple.com/library/archive/documentation/General/Conceptual/ExtensibilityPG/Share.html)

When the app opens or returns to the foreground, read `inbox.pending()`. Each delivery includes optional plain text and its full set of private file URLs. Call `inbox.acknowledge(delivery.id)` after saving any content the app needs. Use one import coordinator when several windows can activate. The Rust SDK reads the same inbox with `IosShareInbox::new(app_group)`. [Share inbox example](../examples/mobile-documents/README.md#ios-share-extension)

### Select and Save Files

After a user click, Kotlin can call `XRackDocumentPicker.pickFiles(activity, mimeTypes = listOf("text/plain"), limit = 1)`, Swift corresponds `try await XRackDocumentPicker.pickFiles(from: controller, contentTypes: [.plainText], limit: 1)`. The system file interface allows the selection of local or document provider files. Optional 1 to 32 copies at a time, with the default limit of 64 MiB for reproduction. SDK copys files in the order in which the system returns and returns `null` or `nil` when cancelled. Please retain the batch object during the reading. [Android Document Selection](https://developer.android.com/guide/components/intents-common#OpenFile) · [UIKit File Selector](https://developer.apple.com/documentation/uikit/uidocumentpickerviewcontroller)

To save a file calling Kotlin `XRackDocumentPicker.exportFile(activity, file)` or Swift `try await XRackDocumentPicker.exportFile(url, from: controller)`. SDK first creates a private snapshot, then the user selects the location to save in the system file interface. Save returned returned `true`, cancelled by the user `false`. Android uses the system to save the file name as an interface, iOS exports a copy through the system file selector.

Android's `EmbeddedActivity` can be started with `--ez xrack-document-picker true`. Returns the example run `embedded_android_ui_test` and enter `--test_arg=--document-picker`. iOS `make_ios_consumer.py --document-picker` Generate projects and run `DocumentPickerUITests`. Tests open the document through the system file interface, cancel, save a copy and read the exported file back. [Common `.xr` Example](../tests/mobile/fixtures/document_picker.xr)

### Preview a local document

Kotlin hosts call `XRackDocumentPreview.open(activity, file)` to launch an Android viewer from the focused Activity. UIKit hosts call `try await XRackDocumentPreview.preview(fileURL, from: controller)` to show Quick Look. Both present a read-only copy, so edits made by a receiving app do not replace the original. A false result means a compatible preview is unavailable. iOS releases its copy after dismissal. Android keeps the granted copy in its share cache while the viewer may still need to open it. [Example and test instructions](../examples/mobile-document-preview/README.md)

### Print a local PDF

Kotlin hosts call the suspending `XRackPdfPrinting.print(activity, file, title)`. UIKit hosts call `try await XRackPdfPrinting.print(fileURL, named: title, from: controller)` from a visible view controller. Both open the native print panel and preserve the PDF's original content. The result distinguishes acceptance by the system from user cancellation. Android's **Save as PDF** destination can write a selected range through the system file picker. [Sample and simulator tests](../examples/mobile-print-pdf/README.md)

### Remember directory selected by the user

Kotlin uses `XRackDocumentPicker.pickDirectory(activity)` to open the System Directory Selector and to retain the read authorization to save the returned directory `bookmark` to the application of private data. Restor with `XRackDocumentDirectory.restore(context, bookmark)` next startup. If the user forgets the directory, use `releaseReadAccess()` to release the system authorization, the original handle will also expire. If the directory has been removed, you can release the old authorization directly with `XRackDocumentDirectory.releaseReadAccess(context, bookmark)`. [Android Endurance Directory Authorization](https://developer.android.com/training/data-storage/shared/documents-files#persist-permissions)

Swift corresponds `try await XRackDocumentPicker.pickDirectory(from: controller)`, obtains a saved `Data` via `try await directory.bookmarkData()` and resumes next time with `try await XRackDocumentDirectory.restore(bookmark)`. SDK opens security scope during reading, closes after closing. Applies discarding directories and bookmarks while forgetting directories. If the bookmark is invalidated or the permission is revoked, the user may be given a new choice. [Apple Files Directory Access](https://developer.apple.com/documentation/uikit/providing-access-to-directories)

Both ends can list the current directory `entries()` or continue to call the directory entry `entries()`. The `read(maxBytes:)` of the file entry returns the bytes of the size limit. Android validates with `embedded_android_ui_test --test_arg=--directory-access`. iOS uses `make_ios_consumer.py --directory-access` to generate projects and to run `DirectoryAccessUITests` after the test emulator has been installed with an independent Files source. [Common.xr example](../examples/mobile-directory/directory.xr) · [iOS Test File Source](../tests/mobile/ios/ui_tests/seed_directory_fixture.py)

Select and restore the directory to `writable: true` and save access mode with bookmarks when saving the report or draft to the directory. Both ends can create files and subdirectories in authorized directories or subdirectories. The same name is used to make mistakes, and the content is retained. Android used `releaseAccess()` also to revoke the read and write authorization. [Android Document Provider Writes](https://developer.android.com/reference/android/provider/DocumentsContract.Document#FLAG_DIR_SUPPORTS_CREATE) · [Apple Files Directory Access](https://developer.apple.com/documentation/uikit/providing-access-to-directories)

```kotlin
val folder = XRackDocumentDirectory.restore(context, bookmark, writable = true)
val reports = folder.createDirectory("reports")
reports.createFile("draft.txt", "text/plain", "Draft report".encodeToByteArray())
```

```swift
let folder = try await XRackDocumentDirectory.restore(bookmark, writable: true)
let reports = try await folder.createDirectory(named: "reports")
try await reports.createFile(named: "draft.txt", contents: Data("Draft report".utf8))
```

### Edit an original document

Use `XRackDocumentPicker.openDocument` to open a single file in its provider. Pick with `writable: true` for an editor. The handle can read a byte-limited snapshot and replace the original. Cancellation returns `null` or `nil`.

```kotlin
val document = XRackDocumentPicker.openDocument(activity, listOf("text/plain"), writable = true)
if (document != null) {
    val original = document.read(maxBytes = 1024 * 1024)
    // Store document.bookmark and the access mode with your private app state.
    document.replace(editedBytes)
}
```

```swift
if let document = try await XRackDocumentPicker.openDocument(
    from: controller, contentTypes: [.plainText], writable: true
) {
    let original = try await document.read(maxBytes: 1024 * 1024)
    let bookmark = try await document.bookmarkData()
    try await document.replace(with: editedData)
}
```

To reopen the document, pass the saved bookmark and access mode to `XRackOpenDocument.restore`. On Android, `releaseAccess` removes the saved provider grant. On iOS, discard the saved bookmark when forgetting the file. The SDK releases the security scope after each coordinated operation. A stale bookmark or revoked grant requires selecting the document again. [Android Storage Access Framework](https://developer.android.com/training/data-storage/shared/documents-files#persist-permissions) · [UIKit document picker](https://developer.apple.com/documentation/uikit/uidocumentpickerviewcontroller) · [Document editor example](../examples/mobile-document-editor/README.md)

### Select a contact field

Kotlin apps can call `XRackContactPicker.pick(activity, XRackContactPicker.Field.Phone)`. Swift apps call `try await XRackContactPicker.pick(.phone, from: controller)`. Both APIs also support email and return the display name with the chosen value. Cancellation returns null or nil, so the form can retain its previous value.

Android reads the selected row using the system picker's temporary URI grant. iOS receives the selected property through ContactsUI. The picker limits the app's access to the user's selection. [Android contact intents](https://developer.android.com/guide/components/intents-common#Contacts) · [iOS contact picker](https://developer.apple.com/documentation/contactsui/cncontactpickerviewcontroller)

### Select a date or time

The Kotlin and Swift `XRackDateTimePicker` APIs open native controls. Call them from a user action with a focused Android `Activity` or a visible UIKit view controller. Supply the initial value and optional inclusive minimum and maximum. Confirmation returns the selected calendar fields, and cancellation returns `null` or `nil`. Time selection edits hours and minutes and keeps the initial seconds. [Android pickers](https://developer.android.com/develop/ui/views/components/pickers) · [UIKit date picker](https://developer.apple.com/documentation/uikit/uidatepicker)

```kotlin
val initial = (surface.getValue("selected-date") as XRackValue.Date).value
XRackDateTimePicker.pickDate(activity, initial)?.let { date ->
    surface.setValue("selected-date", XRackValue.Date(date))
}
```

```swift
if case .date(let initial) = try component.value("selected-date"),
   let date = try await XRackDateTimePicker.pickDate(from: controller, initial: initial) {
    try component.set("selected-date", to: .date(date))
}
```

Kotlin `XRackValue.Date` and `XRackValue.Time` hold `LocalDate` and `LocalTime`. Swift `.date` and `.time` hold `DateComponents`. These types carry Gregorian date fields or a time of day without a time zone. The SDK accepts whole seconds. Include the property names in `saveState` to restore these values after the system recreates the app. See the [appointment example](../examples/mobile-schedule/README.md) for callbacks, range checks, and SDK tests.

### Add an event to the system calendar

Create an `XRackCalendarEvent` draft with a title, a time range and optional location and notes. In Kotlin, `timed` takes `Instant` values and `allDay` takes `LocalDate` values. In Swift, `timed` takes `Date` values and `allDay` takes Gregorian `DateComponents`. The end of an all-day range is exclusive.

```kotlin
val date = LocalDate.of(2030, 6, 15)
val draft = XRackCalendarEvent.allDay(
    "Field day", date, date.plusDays(1), location = "Studio 2"
)
val opened = XRackCalendar.editEvent(activity, draft)
```

```swift
let draft = try XRackCalendarEvent.allDay(
    title: "Field day",
    start: DateComponents(year: 2030, month: 6, day: 15),
    endExclusive: DateComponents(year: 2030, month: 6, day: 16),
    location: "Studio 2"
)
let outcome = try await XRackCalendar.editEvent(draft, from: controller)
```

Call the Android API on the main thread with a focused activity. It returns whether Android opened a compatible calendar app. Call the Swift API with a visible, idle presenter. It waits for `.saved` or `.canceled`, and canceling the Swift task dismisses the editor. The platform editor handles contact with the user's calendar. XRack does not request calendar permissions. [Calendar example](../examples/mobile-calendar/README.md) · [Android Calendar intents](https://developer.android.com/identity/providers/calendar-provider#intents) · [Apple EventKit access](https://developer.apple.com/documentation/eventkit/accessing-the-event-store)

### Scan barcodes

Use `XRackBarcodeReader.scan(activity)` in Kotlin or `try await XRackBarcodeReader.scan(from: presenter)` in Swift to open the live scanner and return the first code. The result includes the format and text. Canceling returns `null` or `nil`. On Android, declare and grant CAMERA before calling the scanner. On iOS, supply `NSCameraUsageDescription` in Info.plist. [Mobile barcode example](../examples/mobile-barcodes/README.md)

Kotlin apps can call `XRackBarcodeReader.decodeImage(file)`. Swift apps call `try await XRackBarcodeReader.decodeImage(from: url)`. These APIs read local photos on a worker and return distinct pairs of format and text. Use the file supplied by the camera or photo picker while its result is retained. [Barcode photo example](../examples/mobile-barcodes/README.md)

The shared formats are QR, Code 39, Code 93, Code 128, EAN-8, EAN-13, UPC-E, Aztec, Data Matrix, and PDF417. UPC-A is returned as the equivalent zero-prefixed EAN-13. Android uses ZXing core, which the Maven SDK declares as a dependency. iOS uses Vision. [ZXing core](https://central.sonatype.com/artifact/com.google.zxing/core) · [Apple Vision barcode detection](https://developer.apple.com/documentation/vision/vndetectbarcodesrequest)

### Photo and Media Permissions

Embedded applications can open the system camera using Kotlin `XRackCamera.capturePhoto(activity)` or Swift `try await XRackCamera.capturePhoto(from: controller)`. Returns `null` or `nil` when the user cancels, and returns the user holding the private JPEG application when the shot is successful. Keep the object while reading or sharing the file, Kotlin calls `close()` after the end, Swift clears the file when the object is released. To keep photographs permanently, copies can be made to the directory of operations prior to release. Both ends can be used `maxBytes` to limit the size of the accepted file. [Android Camera](https://developer.android.com/guide/components/intents-common#CapturePhoto) · [UIKit Camera Source](https://developer.apple.com/documentation/uikit/uiimagepickercontroller/issourcetypeavailable(_:))

Android uses the system camera Activity, XRack only grants a temporary output to URI for the current shooting. When the application is declared `CAMERA`, the host obtains authorization first. Kotlin uses `XRackMediaPermissions.status(context, permission)` to query the camera or microphone state, host `permission.manifestPermission` to initiate the running time authorization and re-examine the query in the return of the result. [Android Runtime Permissions](https://developer.android.com/training/permissions/requesting)

iOS host `NSCameraUsageDescription` or `NSMicrophoneUsageDescription` is provided in Info.plist. When cameras are available, the camera interface requests authorization from the system. The host can also call `try XRackMediaPermissions.status(.microphone)` or `try await XRackMediaPermissions.request(.microphone)` separately. When no camera is available, the camera returns the distinguishable `XRackCamera.Error.unavailable`. [AVFoundation Media Authorization](https://developer.apple.com/documentation/avfoundation/avcapturedevice/authorizationstatus(for:))

Observation of authorized state with Kotlin `XRackMediaPermissions.observe(activity, permission)` or Swift `XRackMediaPermissions.observe(_:in:)`. They will query the system when it is active or when the scene is activated. They will be suitable for updating buttons and tips after the user returns from the application settings. The observation process is read-only. Android can cancel the collection program, Swift should keep the viewer and call `cancel()` when leaving the page. The application process may end when the system withdraws its authority, and the status of the authorization at that time will be read at the next launch. [Android Permission Life Cycle](https://developer.android.com/training/permissions/requesting) · [UIKit scene activated](https://developer.apple.com/documentation/uikit/uiscene/didactivatenotification)

Android used `embedded_android_ui_test` `--test_arg=--camera` to run filming, cancellation and file release examples. iOS uses `make_ios_consumer.py --camera` to generate Xcode consumer projects and run them `CameraUITests`. [Common.xr example](../tests/mobile/fixtures/camera.xr)

### Read text aloud

Create an `XRackSpeechSynthesizer(context)` in Kotlin or `XRackSpeechSynthesizer()` on Swift's main actor. Await `speak(text, language, rate)` in Kotlin or `try await speaker.speak(text, language: language, rate: rate)` in Swift. Use a BCP 47 language tag for voice selection or leave it unset for the system default. A rate of `1` uses the system's normal speed.

The result reports completed or stopped playback. Calling `stop()` or starting a replacement utterance ends the active request. Canceling the awaiting coroutine or Swift task stops only the associated utterance. Android callers close their synthesizer when the host is destroyed. Speaking does not require microphone permission. The device's installed engine determines which voices are available. [Read-aloud example](../examples/mobile-speech/README.md)

### Microphone Audio Frame

Kotlin, Swift and Rust use the same 48 kHz mono PCM format. Each `XRackVoiceFrame` contains 480 `Float` samples, or 10 ms of audio. A gap in sequence numbers indicates dropped input. When a reader falls behind, capture drops older frames to bound latency. [Rust voice input](desktop.md#mobile-voice-input)

On Android, declare and request `RECORD_AUDIO` in the host. Once the activity has focus, call `XRackVoiceCapture.start(activity)` and read frames with `nextFrame()` in a coroutine. Call `close()` on the main thread when done. [Android microphone access](https://developer.android.com/training/permissions/requesting)

On iOS, add `NSMicrophoneUsageDescription` to the app's `Info.plist`. After `XRackMediaPermissions.request(.microphone)` grants access, call `try XRackVoiceCapture.start(in: scene)` in an active scene and read frames with `try await capture.nextFrame()`. Call `stop()` when done. [Apple microphone usage description](https://developer.apple.com/documentation/bundleresources/information-property-list/nsmicrophoneusagedescription)

The SDK stops capture when its activity or window scene enters the background. The reader returns `null` in Kotlin or `nil` in Swift when the stream ends. Returning to the foreground leaves capture stopped. Start a new session from the foreground when the user wants to record again.

### Record voice notes

After obtaining microphone permission, call `XRackVoiceRecorder.start(activity, destination, maxSeconds)` in Kotlin or `XRackVoiceRecorder.start(in: scene, to: destination, maxSeconds: seconds)` in Swift. Pass a new local file path. The recorder writes 48 kHz, mono, 16-bit PCM WAV and stops when the activity or scene leaves the foreground. Call `stop()` to finish from a button and await `awaitRecording()` before playing or exporting the file. `status()` returns the sample count and indicates whether the file is ready. [Voice notes example](../examples/mobile-voice/README.md)

### Play voice frames

Use `XRackVoicePlayback.start(activity)` in Kotlin or `try XRackVoicePlayback.start(in: scene)` in Swift. Output alone requires no microphone permission. Call `enqueue(frame)` from a transport task. The worker opens the device asynchronously and keeps up to 12 frames of audio, dropping the oldest samples when full. `playedSamples()` counts the mono samples consumed by the device, excluding silence added during underruns.

| Kotlin result | Swift result | What the application should do |
| --- | --- | --- |
| `Opening` | `.opening` | The device is starting. Offer the next fresh frame when it arrives. |
| `Accepted` | `.accepted` | The queue accepted this frame. Continue feeding live audio. |
| `Stopped` | `.stopped` | Stop feeding this handle. Close it and create a new one to resume. |

An Android audio focus loss, an iOS audio interruption or removal of the current output invalidates the playback queue. XRack discards pending audio. Regaining focus or reconnecting a headset leaves the old handle stopped. Create a new playback handle after the user chooses to resume. A route notification that leaves the current output connected preserves playback. Device startup errors are reported by the playback API.

Call `close()` on Android or `stop()` on iOS to release playback. The SDK also stops output in the background. Capture and playback have separate lifetimes. Stopping output does not request a microphone stop. The OS can interrupt capture independently. The application supplies transport, decoding and any network jitter buffer.

The [voice example](../examples/mobile-voice/README.md) feeds the captured frames to **Start local loopback**. Use headphones for live testing. The SDK tests use virtual input and output devices.

### Selected from System Albums

Use Kotlin `XRackPhotoPicker.pickImages(activity, limit = 2)` in user callback, or Swift `try await XRackPhotoPicker.pickImages(from: controller, limit: 2)`. Only the images selected by the user are received by calling the system album at both ends. Android uses the Photo File Selector when the System Photo Picker is not available. iOS maintains the current format as a matter of priority with respect to the assets supported. [Android Photo Picker](https://developer.android.com/training/data-storage/shared/photo-picker) · [Apple Example](https://developer.apple.com/documentation/PhotoKit/selecting-photos-and-videos-in-ios)

The default value `maxTotalBytes` for optional 1 to 32 cards at a time is 64 MiB. SDK is copied in the order in which the system returns to the application private directory, and the system that supports orderly selection retains the user-point order. Returns `null` or `nil` when user cancels. _Other Organiser Please retain the selected object during the reading, Android releases a copy `close()` and Swift clears it when the selected object is released.

The SDK validation project of both ends loads the same `.xr`. Android is available `EmbeddedActivity` `--ez xrack-photo-picker true` Start, or run on a dedicated simulator `//tests/mobile:embedded_android_ui_test`, in addition to the normal APK and simulator parameters `--test_arg=--photo-picker`. iOS generates project using `make_ios_consumer.py` `--photo-picker` options. Before running `PhotoPickerUITests`, import images of 48x48 and 64x48 pixels in order with `xcrun simctl addmedia` to test simulators to ensure that they are the two recently added. [Examples of shared images](../tests/mobile/fixtures/photo_picker.xr)

### Select and play a video

Call `XRackPhotoPicker.pickVideos(activity, limit, maxTotalBytes)` from Kotlin or `try await XRackPhotoPicker.pickVideos(from: controller, limit: limit, maxTotalBytes: budget)` from Swift. The picker shows videos and returns private copies in selection order. Omit the byte budget for large local videos or set an explicit aggregate quota. App-local copies need enough free storage. Keep the selection alive while passing its path to `MediaPlayer.source`. Android falls back to the system file picker filtered to video when the Photo Picker is unavailable. [Video library example](../examples/mobile-video-picker/README.md) · [Android Photo Picker](https://developer.android.com/training/data-storage/shared/photo-picker)

### Save a video to the system album

Call `XRackPhotoLibrary.saveVideo(context, file)` in Kotlin or `try await XRackPhotoLibrary.saveVideo(file)` in Swift. Kotlin returns the published content URI from the Movies collection. On Android 8 and 9, grant `WRITE_EXTERNAL_STORAGE` before calling it. Swift returns the Photos asset's local identifier and requires `NSPhotoLibraryAddUsageDescription` in the app's Info.plist. Keep the source file alive until the call completes. The standalone Rust host exposes `DesktopWindow::save_video_to_library`. [Android shared media storage](https://developer.android.com/training/data-storage/shared/media) · [Apple Photos video assets](https://developer.apple.com/documentation/photos/phassetchangerequest/creationrequestforassetfromvideo%28atfileurl%3A%29) · [Video library example](../examples/mobile-video-picker/README.md)

### Record a video with the system camera

Call `XRackCamera.recordVideo(activity, maxSeconds, maxBytes)` in Kotlin or `try await XRackCamera.recordVideo(from: controller, maxSeconds: seconds, maxBytes: bytes)` in Swift. Canceling returns `null` or `nil`. Keep the returned `XRackCapturedVideo` alive while using its `file`. In Kotlin, call `close()` once the file is no longer needed. A Swift app declares camera and microphone usage descriptions in Info.plist. An Android app that declares `CAMERA` must obtain that permission before opening the system camera. [Mobile video example](../examples/mobile-video-picker/README.md)

### Save pictures to the system album

After a user click, Kotlin can save a local image `XRackPhotoLibrary.saveImage(context, file)` or you can import a name `displayName`. Method returns the copy of the album `content://` URI. Android 10 and above is written through MediaStore `Pictures` and is published only after writing, so you can read a copy of your writing directly. Android 8 to 9 requires host declaration and request `WRITE_EXTERNAL_STORAGE` and proposes to set the right `maxSdkVersion` to 28. [Android shared media storage](https://developer.android.com/training/data-storage/shared/media)

Swift corresponds `try await XRackPhotoLibrary.saveImage(fileURL)` to the local identifier for the Photos resource. Apply Info. list only to add `NSPhotoLibraryAddUsageDescription`. The first save triggers the system authorization, and the user returns the error when he/she refuses. To allow users to select an existing picture, the system photo selector can continue to be used. [Apple Add Photo Permissions](https://developer.apple.com/documentation/avfoundation/requesting-authorization-to-capture-and-save-media)

Save the source file before saving it. Both ends of SDK can save a picture taken by JPEG, a picture obtained from another process, or an application generated by PNG. Validation example saves the resulting picture in the system album, removes the source file and then reads back a copy. Android returns `embedded_android_ui_test --test_arg=--photo-library`, iOS uses `make_ios_consumer.py --photo-library` to generate consumer projects. [Common.xr example](../tests/mobile/fixtures/photo_library.xr)

### System Sharing

After a user click, Kotlin can call `XRackShareSheet.shareText(activity, text)` or `shareFiles(activity, files)`. Swift corresponds to `try await XRackShareSheet.shareText(text, from: controller)` and `shareFiles(urls, from: controller)`. iPad will use the `anchor` view location popup in the current window, leaving the host view at its center as the anchor. [Android Sharesheet](https://developer.android.com/training/sharing/send) · [UIKit sharing layers](https://developer.apple.com/documentation/uikit/uiactivityviewcontroller)

Android returns `true` when the system report user selects the target or performs the sharing panel action, iOS returns `true` when the selected operation is completed. Close shared panel returns `false`. File sharing receives 1 to 32 files once, `maxTotalBytes` defaults 64 MiB. The system received private copies, and the Android target obtained a copy via the temporary read-only URI, which can be read by the recipient after the panel is closed. Android's temporary cache is valid for one day, iOS releases a copy after the system's operation.

Android's authentication project can be started `--ez xrack-share-sheet true` or `--test_arg=--share-sheet` and `--test_arg=--share-receiver-apk=<receiver-apk>` can be used `embedded_android_ui_test`. iOS generates items using `make_ios_consumer.py` `--share-sheet` options, running `ShareSheetUITests` in the iPad emulator. [Examples of shared sharing](../tests/mobile/fixtures/share_sheet.xr)

<a name="xr-系统对话框"></a>

### `.xr` System dialogue

`XRackSurfaceView` and `XRackView` can directly present `MessageDialog` and `FileDialog` in `.xr`. Call `dialog.open()` in button callback, the request in the same view is displayed in the call order. The system results return to the component that initiated the request, entering the callback `finished`, `accepted`, `exported`, `canceled` or `failed`. [Dialog Syntax:](controls.md#native-dialogs)

Both ends support opening single files, opening multiple files, importing individual directories and batch importing directories. `accepted(paths)` Provides a locally accessible path for application. A copy of the directory keeps the subdirectories and releases them with embedded components. Select a directory on a case-by-case basis when the Android batch is imported, confirmed by point **Import selected folders**.

When exporting a file, set `mode: save-file` to bind `export-source` to a local file already written. The host takes a snapshot before displaying the panel and triggers `exported()` after the system has been saved. The export `XRackDocumentPicker.exportFile` initiated on the parent page can also be used for Kotlin or Swift. [Android File & Directory Selector](https://developer.android.com/training/data-storage/shared/documents-files)

Start with `--ez xrack-native-dialogs true` in the Android consumption example and `--native-dialogs` in the iOS example. **Queue confirmations** will show two system confirmation boxes in order, **Choose document** and **Choose directories** will return the selection to the interface, **Export report** will save a copy of the report. [Common `.xr` Example](../examples/mobile-shared/consumer.xr)

<a name="页面状态恢复"></a>

## Restore page state

`saveState` captures the selected public writable properties by value, including records and lists. Restoration validates the component and the saved schema, creates a new instance and applies the values before mounting the host view. Keep large data in your application storage.

Version 2 snapshots include the types reachable from the selected properties. If an enum changes declaration order, restoration matches variants by name and payload, including enums nested in records and lists. A renamed variant or changed field type makes the snapshot incompatible, even for an empty list. Only the current snapshot format is accepted. On failure, discard the snapshot and start with the component defaults.

Android can be used `Bundle` to transmit small page status when it is reconstructed. Puts the selection, draft or database record ID in the snapshot, and keeps the applied data layer responsible for the sustainability of large data. [Android Page Status](https://developer.android.com/topic/libraries/architecture/views/saving-states-views)

```kotlin
val stateKey = "com.example.app.editor"
view.open(module, "Editor", restoring = savedInstanceState?.getByteArray(stateKey))

// Save in Activity.onSaveInstanceState.
outState.putByteArray(stateKey, view.saveState("draft", "route-path", "route-arguments", "history-y"))
```

iOS configures `Info.plist` `UIWindowSceneDelegate` and announces `NSUserActivityTypes` the type of activity to resume. The scene can be updated `scene.userActivity` if it fails, in `stateRestorationActivity(for:)` hand it over to UIKit. Reconnect the scene to retrieve the snapshot from `sceneSession.stateRestorationActivity`. [UIKit scene recovery](https://developer.apple.com/documentation/uikit/uiscenedelegate/staterestorationactivity%28for%3A%29)

```swift
let stateKey = "com.example.app.editor"
let saved = sceneSession.stateRestorationActivity?.userInfo?[stateKey] as? Data
let component = try XRackComponent(module: moduleURL, interface: interfaceURL,
                                   exportedName: "Editor", restoring: saved)

// Update the scene's state restoration activity in sceneWillResignActive.
let activity = NSUserActivity(activityType: stateKey)
activity.addUserInfoEntries(from: [stateKey: try component.saveState(["draft", "route-path", "route-arguments", "history-y"])])
activity.requiredUserInfoKeys = [stateKey]
scene.userActivity = activity
```

Save the committed `StackView.route-path` and `route-arguments` in writable component properties alongside the draft. After restoring the properties, invoke `restore-navigation` before mounting the view. An empty argument list in this sample identifies a legacy snapshot. A missing path, a different root, a removed page, a duplicate page and argument pair or a mismatched argument count leaves the initial stack intact. Read back the committed values so the next snapshot contains the actual stack. [Page arguments](controls.md#page-arguments)

```xrack
in-out property <[string]> route-path: navigation.route-path;
in-out property <[string]> route-arguments: [];
in-out property <length> history-y: 0px;
callback restore-navigation() => {
    if Model.at(root.route-path, 0, "") == Model.at(navigation.route-path, 0, "") {
        if Model.count(root.route-arguments) == 0 {
            navigation.reset-to(root.route-path);
        } else {
            navigation.reset-to(root.route-path, root.route-arguments);
        }
    }
    root.route-path = navigation.route-path;
    root.route-arguments = navigation.route-arguments;
}
navigation := StackView {
    changed(page, depth) => {
        root.route-path = navigation.route-path;
        root.route-arguments = navigation.route-arguments;
    }
    home := StackPage {}
    history := StackPage {
        ListView {
            anchor-fill: parent;
            row-height: 34px;
            content-y <-> root.history-y;
            for row in 1000 : Label { text <- "Order " + (row + 1); }
        }
    }
    details := StackPage {}
}
```

The SDK's `RestorationConsumer` example restores the draft, orders, page stack and archive scroll position. Run the Android host test with `--test_arg=--restoration`, or run `testSavedSceneRestoresDraftAndStackInANewProcess` in the generated iOS `XRackConsumer` project. Both tests restart the app on Details, return to History, check the vertical position of Order 41, then return Home, clear the draft and restart again. [Session restoration](../examples/mobile-session/README.md)

When a link opens the host, apply the saved values and restore navigation before dispatching the route. In Android's `RestorationActivity` example, restore in `onCreate` before handling the initial Intent, and handle new links in `onNewIntent`. In the UIKit example, hold the route while waiting for scene restoration and dispatch it once the snapshot has been applied or the scene becomes active without one. Both examples use `xrack-sdk-restore://home` to read the recovered draft and select Home even if Details was the saved page. The Android `--restoration` test includes this case. Generate the SwiftPM consumer with `make_ios_consumer.py --restoration-links` and run `RestorationLinksUITests` to exercise the corresponding UIKit flow. [Android Activity.onNewIntent](https://developer.android.com/reference/android/app/Activity#onNewIntent(android.content.Intent)) · [UIKit scene restoration callback](https://developer.apple.com/documentation/uikit/uiscenedelegate/scene%28_%3Arestoreinteractionstatewith%3A%29)

### Persist preferences across cold launches

Use `XRackStateStore` for snapshots that must survive an app restart independently of Activity or scene restoration. Capture selected properties on the UI thread with `saveState`. Then await the store's atomic write. Load with the same key before mounting a new component. A missing key returns `null` or `nil`, and removing a key lets the component start with its defaults. Keys can contain 1 to 96 UTF-8 bytes. Android stores snapshots in private app files and iOS uses Application Support. [Android app-specific storage](https://developer.android.com/training/data-storage/app-specific) · [Apple Application Support directory](https://developer.apple.com/documentation/foundation/url/applicationsupportdirectory)

```kotlin
val store = XRackStateStore(context)
val key = "app.preferences"
view.open(module, "Preferences", restoring = store.load(key))

// From a UI-thread coroutine, when the user commits the preferences.
store.save(key, view.saveState("theme-choice", "font-size"))
```

```swift
let store = XRackStateStore()
let key = "app.preferences"
let saved = try await store.load(key)
let component = try XRackComponent(module: moduleURL, interface: interfaceURL,
                                   exportedName: "Preferences", restoring: saved)
let snapshot = try component.saveState(["theme-choice", "font-size"])
try await store.save(snapshot, for: key)
```

Rust mobile hosts use `Desktop::application_state_store()` with their own snapshot bytes. The SDK fixture is `StoredSettingsConsumer`. Its Android `--state-store` test and iOS `testApplicationStateStoreSurvivesColdLaunchAndClearsSelectedPreferences` verify replacement, cold launch, and removal.

### Resolve concurrent edits

Keep the exact bytes returned by `load` when opening a record. When the user saves, use that value as the expected snapshot. The same call can create a record, update it or delete it. The comparison runs off the UI thread. A mismatch returns `false` and preserves the other editor's version. Storage errors throw.

```kotlin
// Capture base when opening the editor, before the user makes changes.
val base = store.load(key)
view.open(module, "Preferences", restoring = base)
// In the save action, keep the local draft until the result is known.
val next = view.saveState("theme-choice", "font-size")
if (!store.compareExchange(key, expected = base, replacement = next)) {
    val latest = store.load(key)
    // Show latest alongside next. On confirmation, retry against latest.
}
```

```swift
let base = try await store.load(key)
let component = try XRackComponent(module: moduleURL, interface: interfaceURL,
                                   exportedName: "Preferences", restoring: base)
// In the save action
let next = try component.saveState(["theme-choice", "font-size"])
if try await !store.compareExchange(key, expected: base, replacement: next) {
    let latest = try await store.load(key)
    // Show latest alongside next. On confirmation, retry against latest.
}
```

After success, use the saved bytes as the next baseline. A missing value is `null` in Kotlin and `nil` in Swift. Use it for the expected value to create only when absent, or for the replacement to delete only the matching version. Empty data remains a distinct stored value. Comparisons use exact bytes, so include a revision if two identical payloads must be distinguished. Every editor of the record should use conditional updates. An ordinary `writer` or unconditional save can still overwrite an earlier change.

### Protect autosave across editors

Use `guardedWriter` when two views or scenes may edit the same key. Each editor starts with the exact bytes it loaded. A matching write becomes the expected value for the next edit, even when its receipt is no longer observed. A missing initial record uses `null` or `nil`. An empty byte array represents an existing record.

```kotlin
val base = store.load(key)
view.open(module, "Preferences", restoring = base)
val writer = store.guardedWriter(key, expected = base, intervalMillis = 300)
// In the edit handler, on the UI thread
val receipt = writer.stage(view.saveState("theme-choice", "font-size"))
scope.launch {
    try {
        if (receipt.await() == XRackStateWriteOutcome.APPLIED) {
            // Confirm the save if this edit is still current.
        }
    } catch (conflict: XRackStateWriteConflictException) {
        // Preserve the draft and load the saved version for review.
    } catch (failure: java.io.IOException) {
        // A storage error can be retried with the same writer.
    }
}
```

```swift
let base = try await store.load(key)
let component = try XRackComponent(module: moduleURL, interface: interfaceURL,
                                   exportedName: "Preferences", restoring: base)
let writer = try store.guardedWriter(key, expected: base, intervalMillis: 300)
// In the edit handler, on the main actor
let receipt = try writer.stage(component.saveState(["theme-choice", "font-size"]))
Task {
    do {
        if try await receipt.value == .applied {
            // Confirm the save if this edit is still current.
        }
    } catch is XRackStateWriteConflict {
        // Preserve the draft and load the saved version for review.
    } catch {
        // Check for cancellation before presenting a storage error.
    }
}
```

A conflict stops that writer, including any pending deletion. Close it and load the current value. Show the saved and local versions together. Create a fresh guarded writer against the version the user reviewed. **Use device** applies that version to the editor without a write. **Keep mine** submits the local snapshot to the fresh writer. Neither flushing nor closing a conflicted writer can overwrite a later edit. The [shared settings screen](../examples/mobile-shared/consumer.xr), [Kotlin activity](../tests/mobile/android/consumer/EmbeddedActivity.kt) and [Swift scene](../tests/mobile/ios/consumer/ConsumerApp.swift) exercise both choices.

### Batch frequent edits

Create one writer per key and reuse it across edits. Capture the component on the UI thread and call `stage` directly in the callback. It copies the bytes before returning. Start the coroutine or task **after** staging so scheduling cannot reorder the writes.

```kotlin
val writer = store.writer(key, intervalMillis = 300)
// In the edit callback, with a scope owned by the screen.
val receipt = writer.stage(view.saveState("theme-choice", "font-size"))
scope.launch {
    try {
        if (receipt.await() == XRackStateWriteOutcome.APPLIED) {
            // This snapshot reached storage.
        }
    } catch (failure: java.io.IOException) {
        // Keep the draft available for retry.
    }
}
```

```swift
// Create and use the writer on the main actor.
let writer = try store.writer(key, intervalMillis: 300)
// In the edit callback.
let receipt = try writer.stage(component.saveState(["theme-choice", "font-size"]))
Task {
    do {
        if try await receipt.value == .applied {
            // This snapshot reached storage.
        }
    } catch {
        // Keep the draft available for retry.
    }
}
```

The default interval is 300 ms from the first pending change. While a write is in progress, the queue retains only the latest pending change. A replaced receipt resolves to `SUPERSEDED` or `.superseded`. An in-flight write can still succeed after a newer edit arrives. Cancel the previous observer or compare revisions before updating a shared status label. Cancelling observation leaves the write queued.

Call `writer.stage(null)` in Kotlin or `try writer.stage(nil)` in Swift to queue deletion. Empty bytes save an empty file. Direct store calls and separate writers on the same key are outside this ordering. During `onPause` or `sceneWillResignActive`, call `writer.requestFlush()` (with `try` in Swift). Call `writer.close()` at teardown. Both return immediately. A process terminated before confirmation may lose pending work.

The [Kotlin host](../tests/mobile/android/consumer/EmbeddedActivity.kt) and [Swift host](../tests/mobile/ios/consumer/ConsumerApp.swift) use **Save then forget** to exercise a write followed by deletion in the same UI callback. The next cold launch shows the defaults. [Rust background writer](desktop.md#recovering-edits-across-cold-launches)

<a name="屏幕方向"></a>

## Screen orientation

Android host keeps one for each Activity `XRackScreenOrientationController(this)`. Call `set(XRackScreenOrientation.LANDSCAPE)` when entering a page that requires a screen, and use `SYSTEM` when leaving to restore the Activity policy before the first request. Directions affect the entire Activity, and XRack, Compose and other original views in the same window will be reset together. If the host lets the system recreate Activity when it rotates, the page and direction request shall be restored by the host in the application state. [Android Configuration Change](https://developer.android.com/guide/topics/resources/runtime-changes)

iOS host `XRackViewController` as the root control of the window can be called after mount `controller.setScreenOrientation(.landscape)`. Use `.portrait` to request a vertical screen, and use `.system` to restore the control 's default rotation policy. You can import `onError` UIKit's refusal. The permitted direction is determined by the applicable `Info.plist` or host commissioning and the current scene. When using nudity `XRackView` or `XRackContent`, the direction is determined by the primary host controller of the window. [UIKit orientation policy](https://developer.apple.com/documentation/uikit/uiviewcontroller/supportedinterfaceorientations)

The large and iPad screens of Android 16 are likely to continue to provide window sizes according to the system policy. The business page should always be adapted to XRack ' s actual view. [Android Auto-adaptation Window](https://developer.android.com/about/versions/16/behavior-changes-16#adaptive-layouts) · [UIKit request scene size](https://developer.apple.com/documentation/uikit/uiwindowscene/requestgeometryupdate(_:errorhandler:))

## Frame scheduling for embedded views

Android `XRackSurfaceView` uses `Choreographer`, iOS `XRackView` uses `CADisplayLink`. Continuous action requests next screen refreshing. Regular time events wait for their own deadline before entering the drawing queue. Multiple updates are combined into one drawing at the earliest request. Only animated clocks advance and the images are followed, and the host returns the already submitted images. Visible requests for drawing, view changes and animation-induced image changes will be submitted to the frame. The number of frames submitted by the current component can be read by `XRackView.submittedFrameCount` or `XRackSurfaceView.submittedFrameCount`. Applies the frame to be drawn when entering the background or hiding the XRack view. `FrameAnimation` The length of stay in the background does not count as an animated clock at zero intervals in the initial frame of the resume. Inertial scrolls, bounces, page flips, and selected wheel adsorption also follow frame sampling. [Android frame callback](https://developer.android.com/reference/android/view/Choreographer) · [UIKit display links](https://developer.apple.com/documentation/quartzcore/cadisplaylink)

Set `XRackSurfaceView.animationFrameRate` or `XRackView.animationFrameRate` to cap continuous animation refreshes. Use zero to follow the display. Both setters apply on the UI thread and recompute the next refresh for an active view. In Compose and SwiftUI, set the preference on the embedded view in the mount or update callback. Input and ordinary timer work still use their own deadlines.

## Reclaim render caches

Android's `XRackSurfaceView` saves clipbacks in the receiving system during the mount. iOS `XRackView` recovers the rendering cache when the memory warning is received or when you enter the background. These caches are also released when embedded view is unloaded to map the surface, and at both ends the resources required for reconstruction from the existing assembly state will be re-established from the next frame. The host code is [Page Status Restore](#restore-page-state) used to process the process of system reconstruction.

## Multiple windows and split-screen mode

Each Android Activity or iPadOS `UIWindowScene` can hold its own XRack component. Gives the document or workspace identifier to the host and saves the status by window. XRack continues to layout and draw by the size of its respective window. Android's input connection lapses with the focus of the window, and the first touch gesture of the split screen window will be delivered after the focus is returned. iOS' keyboard and edit menus are switched with the key window of the scene. Android defaults to open the keyboard when the editor focuses; The host can also set `showSoftInputOnFocus = false` to control the keyboard display, while keeping the input connection.

- **Android** Example open working area A with `--es xrack-window A`. Point **Open window B** opens another Activity with a document task, and the system displays both when supporting the partition. Run `accessibility_probe` `embedded-windows` Add input parameters to A when using examples `--ez xrack-window-probe true`, the test is submitted by a genuine input connection and the host controls the display of the disk keyboard. [Android multi-window](https://developer.android.com/develop/ui/views/layout/support-multi-window-mode)
- **iPadOS** Example started with `--windows`. Point **Show window B** Creates a second original scene, which is then replaced by a button between the two open scenes. Example `UISceneSession.userInfo` to find the existing scene and to save the respective drafts and count with the scene activity. [UIKit Multiple Window](https://developer.apple.com/documentation/uikit/supporting-multiple-windows-on-ipad)

Use `AdaptiveListDetail` for a list and editor that need to share one view. Bind its `viewport-width` to the space available within the current window. The same `.xr` file can switch between one pane and two panes as the embedded view resizes, keeping the selected route and editor state. [Field Reports example](../examples/mobile-adaptive/README.md)

## Accessibility in embedded views

`XRackSurfaceView` and `XRackView` use the same scene and layout for rendering and accessibility. They expose virtual nodes on Android and UIKit accessibility elements on iOS. Use `accessible-name` in `.xr` to label controls for screen readers. Accessibility focus, button activation, text edits, range adjustments, and scroll actions use the same component state as touch and keyboard input.

You can set the status text `accessible-live: polite;` or `accessible-live: assertive;`. Android maps priority to the live region of the virtual node of the system and uses it to send text change events. iOS By AccessKit to UIKit. The normal state `polite` of sync completion is suitable for the state of emergency `assertive`. The updated text does not need to move the focus, and the empty state does not generate new broadcast content. [Example of status alert for the same.xr](../tests/mobile/fixtures/live_status.xr)

Android's `//examples/android:accessibility_probe` activates the virtual button directly through the system accessibility interface and sets the slider progress in `embedded-sdk` settings. Real-time area regression `embedded_android_ui_test --test_arg=--live-status` with the same probe APK passed to the example `--test_arg=--probe-apk=<absolute-path-to-apk>`. The iOS `XRackConsumer` UI test activates the XRack button with UIKit accessibility elements and verifies that the control is still operational after remounting and remounting.

## Native scrolling parents

For an Android layout with XRack content inside a native `ScrollView`, set `view.allowParentScrollInterception = true` before handling touch. A short tap on an XRack button or text field still works. If the parent turns a drag into a scroll, Android cancels the XRack touch so the drag cannot activate the control. A drag that starts in a scrollable XRack viewport scrolls the XRack content first. At the edge, XRack passes the remaining distance to a parent that accepts Android nested scrolling, in the same touch sequence. Lifting the finger at that edge can also pass the fling to the parent. Sliders, scrollbars, and custom gestures keep their own contacts. Keep the default `false` for a view that should handle all of its touch sequences. [Android touch interception](https://developer.android.com/develop/ui/views/touch-and-input/gestures/viewgroup) · [Android nested scrolling callback](https://developer.android.com/reference/android/widget/ScrollView#onNestedScroll(android.view.View,int,int,int,int))

A UIKit `UIScrollView` can scroll an embedded `XRackView` with its standard touch cancellation behavior. Use `XRackScrollView` as the nearest scroll view ancestor of an `XRackView` when an inner XRack viewport should scroll first. Lay out its children with the usual UIKit content and frame layout guides. A drag that reaches the inner edge passes its remaining distance to the UIKit parent before the finger lifts. A release at that edge continues in the parent at its `decelerationRate`. Another touch stops the movement. A drag starting on passive content still follows UIKit's own scrolling and tap cancellation. [UIKit touch cancellation](https://developer.apple.com/documentation/uikit/uiscrollview/touchesshouldcancel(in:)) · [UIKit deceleration rate](https://developer.apple.com/documentation/uikit/uiscrollview/decelerationrate-swift.property)

The shared `KeyboardScrollConsumer` fixture exercises the Android outer scroll view, inner XRack viewport, taps and keyboard with `embedded_android_ui_test --test_arg=--parent-scroll`. In the SwiftPM consumer, `ConsumerUITests.testUIKitParentScrollsAfterXRackViewportReachesItsEdge` covers drag handoff and `ConsumerUITests.testUIKitParentReceivesFlingWhenXRackReachesEdgeAfterRelease` covers post-release handoff.

On both hosts, a fling that reaches the XRack viewport's edge after release passes the remaining frame distance and velocity to the parent. This lets the inner viewport use the part of the fling that fits within its range before the parent takes over.

The embedded views estimate scroll velocity from the original touch samples. If the UI thread delivers several moves together, the time spent dragging and any pause before release still count. Android uses [MotionEvent.eventTime](https://developer.android.com/reference/android/view/MotionEvent#getEventTime()) and UIKit uses [UITouch.timestamp](https://developer.apple.com/documentation/uikit/uitouch/timestamp). Custom hosts can pass a monotonic sample time to Rust's `EmbeddedView::touch_at` or the age in seconds to `xrack_view_touch_sample`. The latter can also return the parent velocity at release.

For a SwiftUI page that mixes XRack and native views, use `XRackScrollContainer` around the page content. It hosts the SwiftUI views inside an `XRackScrollView`, so a nested `XRackContent` can share drag distance and fling velocity with the parent. Use `sizeToContent: true` for cards that should grow with their content. The container scrolls vertically by default and also accepts horizontal or both axes. It forwards the parent's locale, layout direction, text size, and color scheme. Apply custom SwiftUI environment modifiers to the views inside the content closure.

## Input methods in embedded views

When a `LineEdit` or `TextEdit` gains focus, `XRackSurfaceView` and `XRackView` connect it to the system keyboard. The keyboard type follows `input-type`. The editor displays the IME's marked text during composition. When a tap or accessibility activation moves input focus away from the editor, XRack commits the displayed composition through the editor's validation and `edited` callback before dispatching the action. A button with `focus-on-click: false` can be used while composition continues.

Use [`return-key`](controls.md#mobile-keyboard-actions) to select Go, Search, Send, Previous, Next or Done in a single-line editor. Both SDKs use the same focus and validation rules as standalone apps. Run the [keyboard actions fixture](../examples/mobile-autofill/README.md#keyboard-actions) with `--ez xrack-keyboard-actions true` in the Android consumer or `--keyboard-actions` in the Swift consumer.

The Android and iOS SDK fixtures cover UTF-16 selection, marked text, and callback order. For the accessibility and IME regression on Android, run `//tests/mobile:embedded_android_ui_test` with `--test_arg=--accessibility-ime`, the consumer APK, the probe APK from `//examples/android:accessibility_probe`, and the emulator serial. On iOS, run `ConsumerUITests.testEmbeddedAccessibilityActivationCommitsMarkedTextBeforeClick` in the generated consumer project.

Set `dismiss-keyboard-on-drag: true;` on a scrolling viewport to reclaim space while reading. The native host hides the software keyboard while keeping the scene's editor focused. A draft update can arrive while the keyboard is hidden, and tapping the field opens it again. The shared `KeyboardScrollConsumer` fixture runs on Android with `--test_arg=--keyboard-scroll` or `--test_arg=--keyboard-scroll-standalone-apk=<apk>`. The SwiftPM consumer runs `ConsumerUITests.testEmbeddedScrollDismissesKeyboardAndKeepsEditorFocused`.

On Android, a surface recreated during rotation keeps a dismissed keyboard closed when it restores the editor. Tap the focused field to open the keyboard again. [Rotation and editing example](../examples/mobile-adaptive/README.md)

When an Android input method subscribes to cursor updates, both hosts publish the visible caret and its transformation to the screen. A pending mark can move independently of the committed selection. The host suppresses surrounding-text hints and composing strings in these updates for password and one-time-code inputs. UIKit can query the caret and marked range without relocating the hidden input view during a composition. See [mobile prediction and candidate checks](testing/document-input.md#mobile-candidate-and-prediction-checks).

On Android 12 (API 31) and later, the standalone app and the embedded surface both use Android's color glyph rasterizer. The JNI attachment gives the embedded renderer its Java VM. The renderer retains a font reference for drawing without holding the activity. The [separate keyboard check](testing/document-input.md#cross-process-android-input) verifies the emoji in the composed and committed text on an AOSP image.

### Hardware Keyboard

Hardware keys follow focus in the native window. Use the arrow keys to move the caret, Tab and Shift+Tab to switch controls and Space to activate a focused button. In `.xr` shortcuts, `Primary` corresponds to Ctrl on Android and Command on iOS and iPadOS.

An Android IME can consume a hardware key before it reaches the embedded view. When XRack receives a key during composition it commits the mark and runs validation and the `edited` callback. Only a key for the same active session can affect the editor.

Start `HardwareKeyboardConsumer` with `--ez xrack-keyboard true` on Android or `--keyboard` in the iOS `XRackConsumer` scheme. Enter `12`, move left and type `3`. Expect `Draft: [132]`. Press Ctrl+A or Command+A and type `4` to replace the selection. Tab and Space increment `Confirmed`. Press `Primary+Shift+K` to increment `Shortcut`, then Shift+Tab to return to the editor. The Android `embedded-keyboard` probe runs the same scenario.

### Long Press Edit Menu

Tap an editor to place the caret. Drag its single handle to move the insertion point. Hold on text to select a word or inside an existing selection to keep it. Dragging either endpoint fixes the other endpoint. At the edge of a multiline editor the view scrolls until the finger lifts. The menu then reflects the updated selection. A cancelled contact does not open a menu.

The host completes a cut only after the clipboard write succeeds. Password fields block copy and cut. Android uses its system editing menu. iOS uses the UIKit toolbar for a dragged selection and the system edit menu at the caret. The magnifier redraws the editor under the finger and excludes other views. Use `cursor-width`, `selection-handle-radius`, `selection-handle-color` and `selection-magnification` on the editor. A magnification of 1 hides the lens.

Open the shared [TextMenuConsumer](../examples/mobile-shared/consumer.xr) with `--ez xrack-edit-menu true` on Android or `--edit-menu` in the iOS `XRackConsumer` scheme. Check the plain source and destination, the protected editor and the formatted destination.

### Formatted text in embedded editors

Bind `styled-content` two ways on a `TextArea` or `TextEdit`. Enable `copy-with-formatting` for HTML output and `paste-with-formatting` for input. The plain text and HTML belong to the same item. Android uses [ClipData](https://developer.android.com/reference/android/content/ClipData) and UIKit uses [UIPasteboard](https://developer.apple.com/documentation/uikit/uipasteboard/items). The host checks the editor and document revision again on completion. A paste whose HTML disagrees with its plain text uses the plain representation. Embedded PNG data is subject to the [clipboard limits](desktop.md#formatted-paste).

The C host ABI is version 2. For a write, release both non-null value handles in `xrack_clipboard_request` after reading them. For a read, retrieve HTML only if `wants_html` is set. Pass both byte ranges to `xrack_view_finish_clipboard`, using an empty HTML range if unavailable. The request ID is single-use.

### Picture Clipboard

Kotlin can call `XRackImageClipboard.copy(activity, file)` and `XRackImageClipboard.paste(activity)` in the back of the foreground `Activity`. Copy will temporarily save the picture to the application cache and then distribute the read-only URI by Android clipboard. Paste back `XRackOpenedDocuments`, keep it until the canvas is loaded and call `close()` after use. [Android Clipboard Content URI](https://developer.android.com/develop/ui/views/touch-and-input/copy-paste)

Swift can use `try await XRackImageClipboard.copy(file)` to copy local pictures. When pasting, hand UIKit `UIPasteControl` or SwiftUI `PasteButton` to the applied `NSItemProvider` to `try await XRackImageClipboard.paste(from: providers)`. The two-end default limit for single pictures is 64 MiB, which can be adjusted by `maxBytes`. Paste to pass the private file path `load-image-sized` to Canvas. [Apple UIPasteControl](https://developer.apple.com/documentation/uikit/uipastecontrol) · [Examples of shared clipboard](../tests/mobile/fixtures/image_clipboard.xr)

Android returns to use `embedded_android_ui_test --test_arg=--image-clipboard` and flows `--share-receiver-apk` to specify an APK that is read across applications. iOS generates projects with `make_ios_consumer.py --image-clipboard`, installs a second application copy on the test simulator after construction `seed_image_clipboard_source.py` and reruns `ImageClipboardUITests`. [iOS Test Photo Source](../tests/mobile/ios/ui_tests/seed_image_clipboard_source.py)

### Safe areas and keyboard avoidance

Embedded view converts the system bar, screen gap, and the area where the keyboard intersects to its own logical pixels. `.xr` content `Window` will be configured within the local security zone. If SwiftUI, UIKit or Android hosts have reserved space, XRack only handles parts that still cover embedded views.

The embedded `.xr` window exposes those [view-local geometry values](language.md#window-geometry) as read-only properties. If the native host has already moved the embedded view above the keyboard, `keyboard-visible` is false for that view and its layout uses the available content size supplied by the host.

A docked keyboard reduces the available content area. A `ScrollView` can scroll the focused editor into view. For a floating iOS keyboard, consider the overlap with the editor instead of removing a full-width strip from the view.

On Android 11 and later, XRack uses the system's animated keyboard insets during show and hide transitions. Embedded UIKit views sample the displayed keyboard layout guide during the transition. Both paths convert the occlusion into the XRack view's coordinates, so the viewport only accounts for the portion of the keyboard that still overlaps it. [Android IME animation](https://developer.android.com/develop/ui/views/layout/sw-keyboard#synchronize-animation) · [UIKit keyboard layout guide](https://developer.apple.com/documentation/uikit/adjusting-your-layout-with-keyboard-layout-guide)

The `GeometryConsumer` example displays geometry changes using top and bottom anchors. On Android, launch `EmbeddedActivity` with `--ez xrack-geometry true`. Add `--ez xrack-geometry-padded true` to compare native padding with XRack-managed insets.

Use `--test_arg=--keyboard-geometry` with the Android system keyboard to compare XRack-owned avoidance with a native host that has already adjusted its bottom edge. The iOS `ConsumerUITests.testNativeHostKeyboardInsetsAreNotAppliedTwice` applies the same simulated screen-space keyboard frame to both host layouts.

## System back in embedded pages

Call `XRackSurfaceView.handleBack()` in Kotlin or `XRackView.handleBack()` in Swift. XRack first checks the edit menu and popups, then tries to return to the previous page in the active `StackView`. A popup with `close-on-escape: false` or a page guard that rejects navigation consumes the request. When the stack is at its root and no other control handles Back, the method returns `false` so the native host can handle it.

On Android 13 and later, call `view.installSystemBack(activity) { activity.finishAfterTransition() }`. XRack registers a callback when a Back target is available. On Android 14 and later, the active `StackView` uses predictive Back progress to reveal the preceding page from the touched edge. Controls outside the stack stay in place. Canceling restores the current page. Committing checks the original target and runs the page guard. Disabling animations keeps the gesture available. [Android BackAnimationCallback](https://developer.android.com/reference/android/window/OnBackAnimationCallback) · [Device example](../examples/mobile-back/README.md)

AndroidX `ComponentActivity` hosts can connect `canHandleBack` and `onBackAvailabilityChanged` to their own dispatcher. Enable the callback while XRack can consume Back and let the host handle navigation at the root. [AndroidX custom Back navigation](https://developer.android.com/guide/navigation/navigation-custom-back)

```kotlin
import androidx.activity.OnBackPressedCallback

val xrackBack = object : OnBackPressedCallback(view.canHandleBack) {
    override fun handleOnBackPressed() {
        if (view.handleBack()) return
        // The scene may already be back at its root when the system dispatches the event.
        isEnabled = false
        onBackPressedDispatcher.onBackPressed()
    }
}
onBackPressedDispatcher.addCallback(this, xrackBack)
view.onBackAvailabilityChanged = { xrackBack.isEnabled = it }
```

On iOS, connect the navigation bar's Back button to `handleBack()`. UIKit also forwards VoiceOver Escape to XRack through `accessibilityPerformEscape()`. Enable interactive navigation with `xrackView.edgeBackEnabled = true` in UIKit or `XRackContent(component, edgeBackEnabled: true)` in SwiftUI. The leading-edge swipe reveals the preceding page. Canceling preserves the current page and editor. Committing checks the page guard. XRack asks the enclosing `UINavigationController` to wait for XRack's recognizer to decline the gesture, so UIKit can take over at the root. [UIKit gesture priority](https://developer.apple.com/documentation/uikit/uigesturerecognizer/require%28tofail%3A%29)

```swift
if !xrackView.handleBack() {
    navigationController?.popViewController(animated: true)
}
```

Android consumption example supports `--ez xrack-back true`, iOS `XRackConsumer` uses `--back` test navigation buttons and `--edge-back` tests edge gestures. Both use the same `BackConsumer` to verify the priority of the popup, the off-site guard and the return of the root page to the host.

## System appearance and accessibility preferences

Embedded views are redrawn after the host configuration changes. `.xr` When a window is declared `color-scheme: system;`, the default colour follows the dark light of the host. The undeclared interface `layout-direction` uses the direction of the Android application language or the UIKit host view, and the local packagings can still indicate the direction. Android host should declare `android:supportsRtl="true"` in the application of Manifest, allowing native view to switch direction with language.

The system font size of iOS for Dynamic Type and Android influence both text measurement and drawing. Android 14, XRack uses the sp conversion of the system to zoom in by word, and small words and titles become larger by their respective proportions. Early Android version scaled by scale, etc. iOS supports the enhancement of contrasts, bold text, switch labels, button shapes and colourless distinction settings. Android 12 supports system bold text, and Android 14 starts reading system contrast. When the system closes the animation or allows the reduced dynamic effect, the declared attribute animation and `StackView` transition directly to the final state. [Android font scaling](https://developer.android.com/about/versions/14/features#non-linear-font-scaling)

Custom components can bind to `System.color-scheme()`, `System.layout-direction()`, `System.increased-contrast()`, and `System.reduce-motion()`. The SDK supplies the preferences of the containing native view. UIKit style and layout overrides are reflected in that view's bindings. A window with a fixed `color-scheme` can still consult the host preference when choosing an app-specific palette. [Reactive system preferences](language.md#system-appearance)

Android's `--ez xrack-appearance true` and iOS' `--appearance` will open the same `AppearanceConsumer`. Independent Rust applications can also run this component, using primary settings to verify the same layout and animation. The theme, font size and animation preferences can be changed through system settings. You can check the difference between the direction of succession and the visible from left to right, and the point **Change width** can observe animations. The iOS example **Change host traits** allows you to switch the theme, font size and direction of the view within the application. [Independent application of examples and Android return commands](../examples/mobile-appearance/README.md)

On Android 13 or more test simulators, you can use `bazel run //bazel:adb -- -s <emulator-serial> shell cmd locale set-app-locales dev.xrack.sdk.consumer --locales ar` to cut to Arabic and then omit `--locales ar` to restore the system language. [Android Apply Language Settings](https://developer.android.com/guide/topics/resources/app-languages)

<a name="嵌入视图的文件拖放"></a>

## File drag and drop in embedded views

To drag files out of XRack, assign an ID to a dedicated region such as `file-drag-handle := TouchArea { ... }`. On Android, embed `XRackSurfaceView` directly in a `FrameLayout` so the system gesture surface can follow the region. Call `view.attachFileDrag("file-drag-handle", files)` in Kotlin and use `awaitReady()` to wait for the copies. In Swift, call `try await view.attachFileDrag(anchor: "file-drag-handle", files: urls)`. Press and hold the region, then drag to a system destination to deliver copies. Keep the returned handle to manage the region and call `close()` to detach it. A hidden, disabled, or popup-covered region cannot start a new drag. [Shared example](../examples/mobile-file-drop/README.md) · [Android drag permissions](https://developer.android.com/develop/ui/views/touch-and-input/drag-drop/enable-drag-drop) · [UIKit item provider](https://developer.apple.com/documentation/foundation/nsitemprovider)

With Compose, call `attachFileDrag` in `XRackContent.onMount` after opening the component. Use the cleanup function to cancel any coroutine waiting for preparation. With SwiftUI, start a `Task` in `XRackContent.onMount` and cancel it in the cleanup function. SwiftUI teardown closes the drag regions registered on that view, and a pending copy from an earlier mount cannot attach to a replacement component. [SwiftUI fixture](../tests/mobile/ios/consumer/ConsumerApp.swift)

Declare `DropArea { accept-files: true; }` in an `XRackSurfaceView` or `XRackView` to receive system file drops. Android grants temporary `content://` read access through the drag event. On iOS, `UIDropInteraction` obtains copies from the item providers. Use `file-extensions` to filter drops and `position-changed` and `exited` for drag feedback. [Android multi-window drag and drop](https://developer.android.com/develop/ui/views/touch-and-input/drag-drop/multi-window) · [UIKit drop destinations](https://developer.apple.com/documentation/uikit/making-a-view-into-a-drop-destination)

Each batch may contain up to 32 files and has a shared 64 MiB copy limit. After copying, XRack checks the drop target and extensions again. It supplies the paths to private copies in source order through `files-entered` and `files-dropped`. Handle `files-failed` for copy errors. Copies are removed when the embedded view closes. Move any file you want to keep into the application's storage from a callback.

Two sets of SDK examples load the same `FileDropConsumer`. Android starts `--ez xrack-file-drop true` with `EmbeddedActivity`, drags **Drag two documents** to **Drop text files**. You can also run `//tests/mobile:embedded_android_ui_test` and upload `--test_arg=--file-drop`. iOS uses `make_ios_consumer.py --file-drop` to generate SDK test items, run `FileDropUITests`. Checks the sequence and content of the file and rejects the goal of a hybrid extension and the end of the copying period. [Common.xr example](../examples/mobile-file-drop/file_drop.xr)

## Multi-touch in embedded views

Android's `XRackSurfaceView` and iOS' `XRackView` will give the contact points to XRack, follow `.xr` `ScaleRotateGestureHandler` and `TouchArea.multi-touch`. Double-finger scaling and rotation can bind to interface content. After hand gestures took over the contact, the follow-up incident was consumed by hand gesture processors until hand lifts. When the system removes touch, embedding the surface or the window loses focus, XRack cancels the gestures that are being processed and releases the contact point.

The SDK consumption example `GestureConsumer` provides handprint boards, touch count and click probes. Android installation `android_sdk_consumer` AAPK opens with `bazel run //bazel:adb -- shell am start -n dev.xrack.sdk.consumer/.EmbeddedActivity --ez xrack-gestures true`. The iOS `XRackConsumer` scheme opens the same `.xr` interface with the `--gestures` start-up parameter.

<a name="系统触觉反馈"></a>

## System haptics

Apply to clearly select feedback in UI echoes. Kotlin `view.performHapticFeedback(XRackHapticFeedback.Selection)`, Swift `view.performHapticFeedback(.selection)`. Support was also given to light, medium and heavy shocks, as well as success, warning and false feedback. Embedded view must be attached to the currently receiving focus window. Android is used `View.performHapticFeedback` by the system application user touch settings. The return value for iOS indicates whether the request was handed over to UIKit and the actual feedback is determined by the system and hardware. [Android Touchback API](https://developer.android.com/develop/ui/views/haptics/haptics-apis) · [UIKit Feedback Generator](https://developer.apple.com/documentation/uikit/uifeedbackgenerator)

An Android consumption example is used `--ez xrack-haptics true`, iOS is used `--haptics`, both load the same `HapticConsumer`. The interface displays the number of requests and the host's reception status. Independent Rust applies `DesktopWindow::perform_haptic_feedback` to request the same feedback. [Example of tactile feedback](../examples/mobile-feedback/README.md)

## Keep the display awake

On pages that read, navigate or other that need to be displayed continuously, Kotlin uses `view.keepScreenAwake()` to obtain a request for release on the main thread `close()`. Multiple requests may be retained simultaneously. View leaves the window or the window loses focus, suspends the light, and requests that remain valid after they are re-showed will continue. Close the component with `XRackSurfaceView.close()` will release all requests from this view. [Android screens are always bright](https://developer.android.com/develop/background-work/background-tasks/awake/screen-on)

UIKit takes requests `view.keepScreenAwake()` and calls `cancel()` at the end of the job or when the page leaves. The request for release will also be withdrawn. SDK only applies the light when the view is visible and the scene is active, and the last valid request fails to restore the host ' s original freetime timer settings. SwiftUI can use `XRackContent(component, keepsScreenAwake: reading)` to follow the page status. [iOS Free Timer](https://developer.apple.com/documentation/uikit/uiapplication/isidletimerdisabled)

The Android device returns `embedded_android_ui_test --test_arg=--screen-awake`, iOS uses `make_ios_consumer.py --screen-awake` to generate UIKit and SwiftUI test projects. Use examples to cover multiple requests, unmount views, switch back and forth, and restore the host to its original state.

<a name="屏幕隐私"></a>

## Screen privacy

Android host can call `XRackScreenPrivacy.protect(window)` in front of the display sensitive page. It sets the `FLAG_SECURE` of Android for the specified window. The previous security tag of the window is restored when the last XRack request is closed. Embeds the `Window` that will be introduced in the dialogue. The system handles the contents of protected windows in screens, videos, screens and task previews. [Android Window Security Tag](https://developer.android.com/security/fraud-prevention/activities)

iOS host can be called `try view.setScreenPrivacyEnabled(true)`. XRack covers this `XRackView` with opacity and temporarily conceals the accessibility content when the view's scene is dead or the UIKit report screen is recorded, mirrored. The scene resumes and removes the mask after the capture. The ordinary screenshot and systematic capture of images prior to the arrival of the notice went beyond the protection of the mechanism. [Apple Task Switcher Snapshot](https://developer.apple.com/library/archive/qa/qa1838/_index.html) [UIKit capture status](https://developer.apple.com/documentation/uikit/uitraitcollection/scenecapturestate)

Rust uses `DesktopWindow::set_screen_privacy_enabled` the same system mechanism independently. [Example of moving screen privacy](../examples/mobile-screen-privacy/)

## Build and publish

### Build both SDKs locally

On macOS, build the Android runtime, its Kotlin consumer and the iOS XCFramework with Bazel. The release packager also includes the compiler in the Swift package.

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //bindings/sdk:android_sdk_universal //tests/mobile:android_sdk_consumer
android_aar="$(realpath bazel-bin/bindings/sdk/xrack-mobile-universal.aar)"
bazel build --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //bindings/sdk:XRackMobileCore //crates/xrack-compiler:xrackc
framework="$(bazel cquery --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false --output=files \
  //bindings/sdk:XRackMobileCore | grep '\.zip$')"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bindings/sdk:package_sdk -- release \
  --version 0.16.0 --android-aar "$android_aar" --ios-framework "$(realpath "$framework")" \
  --android-sources "$PWD/platforms/android" \
  --apple-compiler "$(realpath bazel-bin/crates/xrack-compiler/xrackc)" \
  --license "$PWD/LICENSE-APACHE" --license "$PWD/LICENSE-MIT" --out "$PWD/.tools/mobile-sdk-release"
```

For local development, use `//bindings/sdk:android_sdk` with `--config=android` for arm64 or `--config=android-x86_64` for x86_64. In optimized builds, Bazel runs the Android toolchain's strip tool on a copy of each runtime before assembling the AAR. Keep the original `//bindings/mobile:xrack_mobile_runtime` output for each ABI if you need to symbolize native crash reports.

To play videos, add `--config=mobile-media` when building both the AAR and XCFramework. [Mobile MediaPlayer example](../examples/video/MOBILE.md)

### Verify integration from local release packages

Use separate projects outside the repository. Both projects compile [the same UI](../tests/mobile/fixtures/sdk_ui) using the compiler supplied for their SDK version. The sample app's version number is independent of the SDK version.

#### Android

Copy [the Gradle consumer](../tests/mobile/android/gradle) to an empty directory and copy the contents of [the shared fixture](../tests/mobile/fixtures/sdk_ui) into its `src/main/xr/`. Run the following commands there with Gradle 8.14.9 and JDK 21. Set `version` to the SDK version under test.

```sh
version=0.16.0
gradle -PxrackVersion="$version" assembleDebug assembleRelease bundleRelease
```

For an unpublished SDK, also pass `-PxrackMavenRepository=/absolute/path/to/extracted/maven` and `-PxrackCompilerReleaseBase=http://127.0.0.1:8080`. The compiler server must provide the matching `v<version>/xrackc-<version>-<host>.tar.gz` and `.sha256` files. The downloader accepts HTTPS and loopback HTTP.

The Release build enables code and resource shrinking. For Kotlin 2.4, use [R8 9.1.29 or later](https://developer.android.com/build/kotlin-support). Both sample projects pin R8 in `settings.gradle` because their Android Gradle plugin bundles an older version. The AAR carries the consumer rules. The release workflow uses `package_sdk.py verify-android` to check the final APK's touch, accessibility and audio JNI method signatures with the Android build tools' `dexdump`.

To install a Release APK on a dedicated emulator, run `gradle -PxrackVersion="$version" -PxrackTestSigning=true assembleRelease`. This option uses the debug key only for local tests. From the XRack checkout, run the following command with your emulator serial and the absolute path to the signed sample APK.

```sh
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false \
  //tests/mobile:embedded_android_ui_test \
  --test_arg=--serial=emulator-5596 --test_arg="--apk=$apk" \
  --test_arg=--gradle-consumer --test_arg=--voice-pcm
```

The test checks both native ABIs and bundled resources. It queues, reads back and removes a counter snapshot through the minified Kotlin SDK, updates the counter from XRack, reads it from Kotlin and sends silent PCM frames to the audio output without requesting microphone permission. For [the Compose sample](../tests/mobile/android/compose), use its own `src/main/xr` and replace the final two flags with `--test_arg=--compose-list`. That test checks remeasurement, nested drags and flings.

#### iOS

Extract the Swift package, set `sdk` to its directory and `device` to an available iPhone simulator UDID. From the XRack checkout, generate a project and run its Release tests.

```sh
work="$(mktemp -d)"
python3 tests/mobile/ios/make_ios_consumer.py \
  --version 0.16.0 --packaged-sdk --local-package "$sdk" --out "$work/app"
cd "$work/app"
xcodebuild -project XRackConsumer.xcodeproj -scheme XRackConsumer \
  -configuration Release -destination "id=$device" -skipPackagePluginValidation \
  -parallel-testing-enabled NO -only-testing:XRackConsumerUITests/PackagedSDKUITests test
xcodebuild -project XRackConsumer.xcodeproj -scheme XRackConsumer \
  -destination 'generic/platform=iOS' -archivePath "$work/Consumer.xcarchive" \
  -skipPackagePluginValidation CODE_SIGNING_ALLOWED=NO archive
```

The tests exercise Swift state updates and silent audio output. The archive command verifies the arm64 device build without signing. To distribute your app, use its own bundle ID, signing identity, team and version.

### Release verification

The [mobile SDK workflow](../.github/workflows/release-mobile-sdk.yml) uses the same version tag as Cargo and VS Code. After publishing, the Gradle consumer builds debug and minified release packages and checks 16 KB alignment. The SwiftPM consumer archives the device app and runs the counter interaction on a simulator. Replaying the Maven upload of an older tag retains the original debug check.

### Reusing preflight SDKs

Run [Release candidate checks](../.github/workflows/release-preflight.yml) on main before tagging. A tag must match the workspace version and point to a commit on main. The tag job checks successful preflights for that exact commit. Its summary links each platform to the source run or reports a fresh build. When both archives are available, the release skips both native builds. A missing or expired SDK triggers just that platform's build and consumer check. Without a matching run both platforms build as usual.

The release verifies the five versioned archives against their SHA-256 files before publishing. A lookup error, failed download or checksum mismatch stops publication. Retry after resolving the error. Maven Central and SwiftPM use the published files for the tag. Their downstream consumer tests still run. Manually dispatching the mobile workflow without a Maven tag forces both SDK builds without publishing. Supplying a Maven tag on main replays only the existing Android release.

The mobile publishing workflow uses two GitHub Actions environments. The [candidate workflow](../.github/workflows/release-preflight.yml) runs only the shared SDK build and consumer checks and needs no publishing secrets.

- `maven-central` The environment uses Sonatype Central Portal `io.github.smallsunsun1`, configuration `XRACK_MAVEN_USERNAME`, `XRACK_MAVEN_TOKEN`, `XRACK_MAVEN_SIGNING_KEY` and `XRACK_MAVEN_SIGNING_PASSPHRASE`. The signing key uses the imported ASCII-armored GPG private key to publish its public key for Central authentication. [Central Publish API](https://central.sonatype.org/publish/publish-portal-api/)
- `swift-package` The environment is open [SwiftPM Distribution Repository](https://github.com/smallsunsun1/xrack-swift). Set the repository variable `XRACK_SWIFT_PACKAGE_REPOSITORY` to `smallsunsun1/xrack-swift` in the main repository. Add an SSH deploy key to the distribution warehouse to allow writing, and save private key in `swift-package` Environmental `XRACK_SWIFT_PACKAGE_DEPLOY_KEY`. Permission to this key is limited to the distribution warehouse. Distribution of a list of Swift source files, plugins and versions in the repository, with binary files left in GitHub Release in the XRack main repository. [GitHub deploy key](https://docs.github.com/en/authentication/connecting-to-github-with-ssh/managing-deploy-keys)
