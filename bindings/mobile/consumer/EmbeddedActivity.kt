package dev.xrack.sdk.consumer

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.view.WindowInsets
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import dev.xrack.platform.XRackSdk
import dev.xrack.platform.XRackNetworkMonitor
import dev.xrack.platform.XRackOpenedDocuments
import dev.xrack.platform.XRackSystemBarContent
import dev.xrack.platform.XRackSystemBars
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackHapticFeedback
import dev.xrack.platform.XRackValue
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch

class EmbeddedActivity : Activity() {
    private val restoredProperties = arrayOf("draft", "save-count", "orders", "route-path")
    private val restorationKey = "dev.xrack.consumer.screen-state"
    private var restoration = false
    private var workspace: String? = null
    private var xrack: XRackSurfaceView? = null
    private var removeSystemBack: (() -> Unit)? = null
    private var networkMonitor: XRackNetworkMonitor? = null
    private var networkUpdates: Job? = null
    private var documentPanel: XRackSurfaceView? = null
    private var documentImport: Job? = null

    @Suppress("DEPRECATION")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val localization = intent.getBooleanExtra("xrack-locales", false)
        val sound = intent.getBooleanExtra("xrack-sound-effect", false)
        val video = intent.getBooleanExtra("xrack-media-player", false)
        val module = when {
            video -> prepareMediaFixture("video", "sync.mp4")
            sound -> prepareMediaFixture("sound", "click.wav")
            localization -> XRackSdk.prepareBundledUi(this)
            else -> File(cacheDir, "consumer.mlir").also { file ->
                assets.open("consumer.mlir").use { source ->
                    file.outputStream().use { output -> source.copyTo(output) }
                }
            }
        }
        val view = XRackSurfaceView(this)
        xrack = view
        val haptics = intent.getBooleanExtra("xrack-haptics", false)
        val network = intent.getBooleanExtra("xrack-network", false)
        val documents = intent.getBooleanExtra("xrack-documents", false)
        val systemBars = intent.getBooleanExtra("xrack-system-bars", false)
        val appearance = intent.getBooleanExtra("xrack-appearance", false)
        val keyboard = intent.getBooleanExtra("xrack-keyboard", false)
        val gestures = intent.getBooleanExtra("xrack-gestures", false)
        val geometry = intent.getBooleanExtra("xrack-geometry", false)
        val textMenuOnly = intent.getBooleanExtra("xrack-edit-menu", false)
        val navigation = intent.getBooleanExtra("xrack-back", false)
        restoration = intent.getBooleanExtra("xrack-restore", false)
        workspace = intent.getStringExtra("xrack-window")?.takeIf { it == "A" || it == "B" }
        if ((navigation || restoration) && Build.VERSION.SDK_INT >= 33) {
            view.onBackAvailabilityChanged = { enabled ->
                if (enabled && removeSystemBack == null) {
                    removeSystemBack = SystemBack.install(this) {
                        if (!view.handleBack()) finishAfterTransition()
                    }
                } else if (!enabled) {
                    removeSystemBack?.invoke()
                    removeSystemBack = null
                }
            }
        }
        val padded = !geometry || intent.getBooleanExtra("xrack-geometry-padded", false)
        if (geometry) {
            if (Build.VERSION.SDK_INT >= 30) window.setDecorFitsSystemWindows(false)
            window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING)
        }
        val saved = if (restoration || workspace != null) savedInstanceState?.getByteArray(restorationKey) else null
        view.open(module, when {
            video -> "MobileVideo"
            sound -> "SoundDemo"
            localization -> "LocalizedConsumer"
            documents -> "DocumentConsumer"
            systemBars -> "SystemBarsConsumer"
            network -> "NetworkConsumer"
            haptics -> "HapticConsumer"
            appearance -> "AppearanceConsumer"
            keyboard -> "HardwareKeyboardConsumer"
            workspace != null -> "WorkspaceConsumer"
            restoration -> "RestorationConsumer"
            navigation -> "BackConsumer"
            geometry -> "GeometryConsumer"
            gestures -> "GestureConsumer"
            textMenuOnly -> "TextMenuConsumer"
            else -> "Consumer"
        }, restoring = saved)
        if (sound || video) {
            setContentView(view)
            return
        }
        if (systemBars) {
            XRackSystemBars(content = XRackSystemBarContent.Dark).applyTo(window)
            view.on("system-bars") { arguments ->
                val dark = (arguments[0] as XRackValue.Bool).value
                val immersive = (arguments[1] as XRackValue.Bool).value
                XRackSystemBars(!immersive, !immersive,
                    if (dark) XRackSystemBarContent.Light else XRackSystemBarContent.Dark
                ).applyTo(window)
                null
            }
            setContentView(view)
            return
        }
        if (documents) {
            documentPanel = view
            setContentView(view)
            receiveDocuments(view, intent)
            return
        }
        if (network) {
            showNetwork(view)
            return
        }
        if (localization) {
            view.on("use-english") { setLocale("en-US"); null }
            view.on("follow-system") { setLocale(null); null }
            setContentView(view)
            return
        }
        if (haptics) {
            check(!view.performHapticFeedback(XRackHapticFeedback.Selection))
            view.on("feedback") { inputs ->
                val code = (inputs.single() as XRackValue.Int).value
                val effect = XRackHapticFeedback.entries.getOrNull(code.toInt())
                val accepted = effect != null && performHapticFeedback(effect)
                val result = if (accepted) "requested" else "unavailable"
                setValue("feedback-status", XRackValue.String("Feedback $result: $code"))
                null
            }
            setContentView(view)
            return
        }
        if (appearance) {
            setContentView(view)
            return
        }
        if (keyboard) {
            view.showSoftInputOnFocus = false
            setContentView(view)
            return
        }
        workspace?.let { name ->
            view.setValue("workspace", XRackValue.String(name))
            showWorkspace(view, name)
            return
        }
        if (restoration) {
            if (saved != null) view.invoke("restore-navigation")
            showRestoration(view, saved != null)
            return
        }
        val status = TextView(this).apply { text = "Native Android host" }
        view.onRenderError = { error -> status.text = "XRack renderer: ${error.message}" }
        val report = Button(this).apply {
            text = "Read XRack count"
            setOnClickListener { status.text = "XRack count: ${view.getInt("count")}" }
        }
        val reset = Button(this).apply {
            text = "Set XRack count to 10"
            setOnClickListener {
                view.setInt("count", 10L)
                status.text = "XRack count set to 10"
            }
        }
        val resize = Button(this).apply {
            text = "Resize XRack view"
            setOnClickListener {
                view.layoutParams = LinearLayout.LayoutParams(-1, (240 * resources.displayMetrics.density).toInt())
                status.text = "XRack resized"
            }
        }
        val compose = Button(this).apply {
            text = "Probe XRack input method"
            setAllCaps(false)
            setOnClickListener {
                status.text = try {
                    check(view.requestFocus()) { "restore XRack view focus" }
                    val input = checkNotNull(view.onCreateInputConnection(EditorInfo()))
                    try {
                        // The system IME can already have marked part of the initial value.
                        check(input.finishComposingText()) { "finish initial composition" }
                        val edits = view.getInt("text-edits")
                        check(input.setSelection(1, 4)) { "setSelection" }
                        check(input.getSelectedText(0).toString() == "b🚀") { "UTF-16 selection" }
                        check(input.setComposingText("ni", 1)) { "first preedit" }
                        check(input.setComposingText("nihao", 1)) { "second preedit" }
                        check(view.getInt("text-edits") == edits) { "preedit published a callback" }
                        check(input.commitText("你好", 1)) { "commitText" }
                        check(input.getTextBeforeCursor(8, 0).toString() == "a你好") { "caret before suffix" }
                        check(input.getTextAfterCursor(8, 0).toString() == "cd") { "retained suffix" }
                        check(view.getInt("text-edits") == edits + 1L) { "expected one edited callback" }
                        "XRack input method passed"
                    } finally {
                        input.closeConnection()
                    }
                } catch (error: IllegalStateException) {
                    "XRack input method failed: ${error.message}"
                }
            }
        }
        val bridge = Button(this).apply {
            text = "Probe XRack host bridge"
            setAllCaps(false)
            setOnClickListener {
                status.text = try {
                    view.setValue("query", XRackValue.String("订单🚀"))
                    view.setValue("requests-enabled", XRackValue.Bool(true))
                    view.setValue("level", XRackValue.Float(37.5))
                    view.on("resolve") { inputs ->
                        check(inputs == listOf(getValue("query"), getValue("requests-enabled"),
                            getValue("count"), getValue("level"))) { "typed input or reentrant read" }
                        setValue("host-note", XRackValue.String("Native Kotlin"))
                        XRackValue.String("Host confirmed 订单🚀")
                    }
                    check(view.invoke("send", view.getValue("query"), view.getValue("requests-enabled"),
                        view.getValue("count"), view.getValue("level")) == XRackValue.String("Host confirmed 订单🚀"))
                    check(view.getValue("host-note") == XRackValue.String("Native Kotlin"))
                    val rejected = runCatching { view.invoke("send", XRackValue.Int(1)) }
                    check(rejected.isFailure) { "accepted a callback with the wrong signature" }
                    verifyModel(view)
                    "XRack host bridge passed"
                } catch (error: IllegalStateException) {
                    "XRack host bridge failed: ${error.message}"
                }
            }
        }
        setContentView(LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            if (padded) {
                val inset = if (geometry) 0 else (16 * resources.displayMetrics.density).toInt()
                setPadding(inset, inset, inset, inset)
                setOnApplyWindowInsetsListener { layout, insets ->
                    if (Build.VERSION.SDK_INT >= 30) {
                        val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
                        layout.setPadding(inset + bars.left, inset + bars.top, inset + bars.right, inset + bars.bottom)
                    } else {
                        layout.setPadding(
                            inset + insets.systemWindowInsetLeft,
                            inset + insets.systemWindowInsetTop,
                            inset + insets.systemWindowInsetRight,
                            inset + insets.systemWindowInsetBottom,
                        )
                    }
                    insets
                }
            }
            if (!geometry) addView(status)
            if (!gestures && !geometry && !textMenuOnly && !navigation) {
                addView(compose)
                addView(bridge)
            }
            addView(view, LinearLayout.LayoutParams(-1, 0, 1f))
            if (!gestures && !geometry && !textMenuOnly && !navigation) {
                addView(report)
                addView(reset)
                addView(resize)
            }
        })
    }

    private fun showWorkspace(view: XRackSurfaceView, name: String) {
        // The XRack view consumes the keyboard insets in its own pane.
        val probe = intent.getBooleanExtra("xrack-window-probe", false)
        view.showSoftInputOnFocus = !probe
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING or
            if (probe) WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_HIDDEN else 0)
        val label = TextView(this).apply { text = "Workspace $name" }
        val connectionStatus = TextView(this)
        var previousConnection: InputConnection? = null
        val enterDraft = Button(this).apply {
            setAllCaps(false)
            text = "Commit $name draft"
            setOnClickListener {
                val stale = previousConnection
                val connection = view.onCreateInputConnection(EditorInfo())
                connectionStatus.text = when {
                    stale != null && stale.commitText("stale", 1) -> "$name accepted a stale editor"
                    connection == null -> "$name has no active editor"
                    !connection.commitText(if (name == "A") "alpha" else "beta", 1) -> "$name rejected draft input"
                    stale == null -> "$name draft committed"
                    else -> "$name previous editor retired"
                }
                previousConnection = connection
            }
        }
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setOnApplyWindowInsetsListener { layout, insets ->
                if (Build.VERSION.SDK_INT >= 30) {
                    val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
                    layout.setPadding(bars.left, bars.top, bars.right, bars.bottom)
                }
                insets
            }
            addView(label)
            addView(enterDraft)
            addView(connectionStatus)
        }
        if (name == "A") {
            root.addView(Button(this).apply {
                setAllCaps(false)
                text = "Open window B"
                setOnClickListener {
                    val peer = Intent(this@EmbeddedActivity, EmbeddedActivity::class.java)
                        .setData(Uri.parse("xrack-consumer://workspace/B"))
                        .putExtra("xrack-window", "B")
                        .putExtra("xrack-window-probe", probe)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NEW_DOCUMENT or Intent.FLAG_ACTIVITY_MULTIPLE_TASK)
                    if (Build.VERSION.SDK_INT >= 32) peer.addFlags(Intent.FLAG_ACTIVITY_LAUNCH_ADJACENT)
                    startActivity(peer)
                }
            })
        }
        root.addView(view, LinearLayout.LayoutParams(-1, 0, 1f))
        setContentView(root)
        root.requestApplyInsets()
    }

    private fun showRestoration(view: XRackSurfaceView, restored: Boolean) {
        val status = TextView(this).apply {
            text = if (restored) "Android activity restored" else "Fresh Android activity"
        }
        val recreateActivity = Button(this).apply {
            setAllCaps(false)
            text = "Recreate Android activity"
            setOnClickListener { recreate() }
        }
        setContentView(LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setOnApplyWindowInsetsListener { layout, insets ->
                if (Build.VERSION.SDK_INT >= 30) {
                    val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
                    layout.setPadding(bars.left, bars.top, bars.right, bars.bottom)
                }
                insets
            }
            addView(status)
            addView(recreateActivity)
            addView(view, LinearLayout.LayoutParams(-1, 0, 1f))
        })
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        xrack?.let { view ->
            if (workspace != null) {
                outState.putByteArray(restorationKey, view.saveState("draft", "count"))
            } else if (restoration) {
                outState.putByteArray(restorationKey, view.saveState(*restoredProperties))
            }
        }
    }

    private fun verifyModel(view: XRackSurfaceView) {
        val snapshot = view.getValue("orders") as XRackValue.List
        val first = snapshot.values.first() as XRackValue.Record
        check(snapshot.elementType == "MobileOrder" && first.type == "MobileOrder")
        check(first.fields["tags"] == XRackValue.List("string", listOf(XRackValue.String("待发"))))
        check(first.fields["identifiers"] == XRackValue.List("int", listOf(XRackValue.Int(3), XRackValue.Int(7))))
        view.on("choose") { args -> (args.single() as XRackValue.List).values.first() }
        check(view.invoke("choose", snapshot) == first)
        val model = view.recordModel("orders")
        view.setValue("orders", snapshot)
        val second = model.row(1)
        val updated = second.copy(fields = second.fields + ("title" to XRackValue.String("第二")))
        val added = first.copy(fields = first.fields + ("title" to XRackValue.String("第三🚀")))
        model.replace(1, updated)
        model.append(added)
        model.move(2, 0)
        model.remove(1)
        check(model.count() == 2 && model.row(0) == added && model.row(1) == updated)
        val invalid = added.copy(fields = mapOf("title" to XRackValue.String("Invalid")))
        check(runCatching { model.replace(0, invalid) }.isFailure)
        check(runCatching { view.recordModel("order-view").move(0, 1) }.isFailure)
        check(model.row(0) == added && snapshot.values.first() == first)
    }

    @Deprecated("Android uses OnBackInvokedDispatcher starting in API 33")
    @Suppress("DEPRECATION")
    override fun onBackPressed() {
        if (xrack?.handleBack() != true) super.onBackPressed()
    }

    private object SystemBack {
        fun install(activity: Activity, handleBack: () -> Unit): () -> Unit {
            val dispatcher = activity.onBackInvokedDispatcher
            val callback = OnBackInvokedCallback { handleBack() }
            dispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, callback)
            return { dispatcher.unregisterOnBackInvokedCallback(callback) }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        documentPanel?.let { panel ->
            setIntent(intent)
            receiveDocuments(panel, intent)
        }
    }

    private fun receiveDocuments(view: XRackSurfaceView, intent: Intent) {
        documentImport?.cancel()
        documentImport = MainScope().launch {
            try {
                val text = XRackOpenedDocuments.copyFromIntent(this@EmbeddedActivity, intent, 4096L).use { batch ->
                    batch.files.joinToString(" | ") { it.readText().trim() }
                }
                view.setValue("document-status", XRackValue.String("Documents received"))
                view.setValue("contents", XRackValue.String(text))
                view.setInt("deliveries", view.getInt("deliveries") + 1L)
            } catch (canceled: CancellationException) {
                throw canceled
            } catch (failure: Exception) {
                view.setValue("document-status", XRackValue.String("Could not open documents: ${failure.message}"))
            }
        }
    }

    private fun prepareMediaFixture(name: String, asset: String): File {
        val directory = File(cacheDir, name)
        for (relative in listOf("ui.mlir", "XRackResources.bundle/$asset")) {
            val output = File(directory, relative)
            output.parentFile?.mkdirs()
            assets.open("$name/$relative").use { source ->
                output.outputStream().use { source.copyTo(it) }
            }
        }
        return File(directory, "ui.mlir")
    }

    private fun showNetwork(view: XRackSurfaceView) {
        val monitor = XRackNetworkMonitor(this)
        networkMonitor = monitor
        networkUpdates = MainScope().launch {
            monitor.status.collect { status ->
                view.setValue("network-status", XRackValue.String(status.availability.name))
                val metered = when (status.metered) {
                    true -> "Yes"
                    false -> "No"
                    null -> "Unknown"
                }
                view.setValue("metered", XRackValue.String(metered))
                view.setInt("samples", view.getInt("samples") + 1)
            }
        }
        view.on("stop-monitoring") {
            stopNetwork()
            setValue("monitoring", XRackValue.Bool(false))
            null
        }
        setContentView(view)
    }

    private fun stopNetwork() {
        networkUpdates?.cancel()
        networkUpdates = null
        networkMonitor?.close()
        networkMonitor = null
    }

    override fun onDestroy() {
        documentImport?.cancel()
        stopNetwork()
        removeSystemBack?.invoke()
        removeSystemBack = null
        xrack?.onBackAvailabilityChanged = null
        xrack?.close()
        xrack = null
        super.onDestroy()
    }
}
