package dev.xrack.platform

import android.Manifest
import android.app.NativeActivity
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.DialogInterface
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.util.LongSparseArray
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.view.autofill.AutofillManager
import android.widget.FrameLayout
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import androidx.lifecycle.lifecycleScope
import java.util.ArrayDeque
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.launch

open class XRackActivity : NativeActivity(), LifecycleOwner {
    companion object {
        private const val PICK_FILES = 24171
        private const val REQUEST_PERMISSION = 24172
        private const val TAKE_PHOTO = 24173
        private var shareBridgeReady = false

        @JvmStatic
        private external fun shareSelected(result: Intent)
    }

    private val lifecycleRegistry = LifecycleRegistry(this)
    override val lifecycle: Lifecycle get() = lifecycleRegistry

    private val motionSensors by lazy { XRackMotionSensors(this, lifecycle) }
    private var contactPicker: Pair<Long, Job>? = null
    private var barcodeScanner: Pair<Long, Job>? = null
    private var dateTimePicker: Pair<Long, Job>? = null
    private var pending = 0L
    private var pickingDocuments = false
    private var requestingPermission = false
    private var cancelAuthentication: (() -> Unit)? = null
    private val location = XRackLocation(this) { token, fix, error ->
        finishXrackLocation(token, fix?.latitude ?: 0.0, fix?.longitude ?: 0.0,
            fix?.accuracy?.toDouble() ?: 0.0, fix?.time ?: 0, error)
    }
    private val speech = lazy { XRackSpeechSynthesizer(this) }
    private var cameraOutput: Uri? = null
    private var shareCallback: PendingIntent? = null
    private var textInput: XRackTextInput? = null
    private var screenPrivacy: XRackScreenPrivacyRequest? = null
    private var accessibility: XRackAccessibility? = null
    private var systemToken = 0L
    private var appearance: XRackAppearanceObserver? = null
    private var lastAppearance: XRackSystemAppearance? = null
    private var systemBack: XRackSystemBack? = null
    private var systemBackMode = 0
    private var applicationToken = 0L
    private var addedScreenAwakeFlag = false
    private var systemBars: XRackSystemBars? = null
    private val orientations = XRackScreenOrientationController(this)
    private val pendingApplicationIntents = ArrayDeque<Intent>()
    private var acceptsDocuments = false
    private val webViews = LongSparseArray<XRackWebView>()
    private val fileDrags = LongSparseArray<XRackFileDragView>()
    private var fileDropToken = 0L
    private var fileDrop: XRackFileDrop? = null
    private var fileDropView: View? = null

    external fun webViewEvent(token: Long, kind: Int, message: String)
    private external fun fileDragPrepared(token: Long, error: String?)
    private external fun trimXrackRenderCaches(token: Long)
    private external fun openUrl(token: Long, url: String): Boolean
    private external fun openDocuments(token: Long, intent: Intent): Boolean
    private external fun fileDropCanStart(token: Long): Boolean
    private external fun fileDropOffer(token: Long, sequence: Long, x: Float, y: Float, drop: Boolean): Boolean
    private external fun fileDropLeave(token: Long, sequence: Long)
    private external fun fileDropFinish(
        token: Long, sequence: Long, copies: XRackOpenedDocuments?, paths: Array<String>, error: String?,
    ): Boolean
    private external fun publishXrackNetwork(token: Long, availability: Int, metered: Int)
    private external fun publishXrackPower(token: Long, lowPowerMode: Boolean, thermalState: Int)
    private external fun publishXrackMotion(token: Long, time: Double, x: Double, y: Double, z: Double)
    private external fun finishXrackContact(token: Long, name: String?, value: String?, error: String?)
    private external fun finishXrackBarcode(token: Long, format: String?, text: String?, error: String?)
    private external fun finishXrackDateTime(token: Long, value: Int, error: String?)
    private external fun finishXrackSpeech(token: Long, completed: Boolean, error: String?)
    private external fun finishXrackMotion(token: Long, error: String?)
    external fun editText(
        token: Long, epoch: Long, serial: Long, kind: Int, value: String, preedit: String,
        start: Int, end: Int, anchorStart: Int, anchorEnd: Int,
    )
    external fun autofillText(token: Long, ids: IntArray, values: Array<String>)
    external fun windowInsets(token: Long, imeTop: Int, left: Int, top: Int, right: Int, bottom: Int)
    private external fun systemBackGesture(token: Long, phase: Int, progress: Float)
    private external fun systemAppearance(
        token: Long, textScale: Float, fontSizes: FloatArray?, dark: Boolean, rightToLeft: Boolean,
        increasedContrast: Boolean, boldText: Boolean, reduceMotion: Boolean,
    )
    external fun accessibilityEnabled(token: Long, enabled: Boolean)
    external fun accessibilityAction(token: Long, node: Int, action: Int, text: String?, progress: Float): Boolean
    external fun accessibilitySetSelection(token: Long, node: Int, text: String, anchor: Int, focus: Int): Boolean
    external fun accessibilityTraverseText(
        token: Long, node: Int, text: String, anchor: Int, focus: Int, granularity: Int,
        forward: Boolean, extend: Boolean,
    ): Boolean
    private external fun finishDialog(token: Long, result: Int, payload: String)
    private external fun finishDocumentPicker(token: Long, result: Int, data: Intent?)
    private external fun launchMessage(
        token: Long, title: String, text: String, listener: MessageListener, yesLabel: Int, noLabel: Int,
    ): Boolean
    private external fun finishMessage(token: Long, button: Int)
    private external fun launchShare(token: Long, target: Intent): Boolean
    private external fun shareFocusChanged(token: Long, hasFocus: Boolean): Boolean
    external fun finishXrackLocation(
        token: Long, latitude: Double, longitude: Double, accuracy: Double,
        measuredAtMillis: Long, error: String?,
    )

    override fun onCreate(savedInstanceState: Bundle?) {
        // Android can retain the original launch Intent when rebuilding the task.
        // A new open request for that task is delivered separately in onNewIntent.
        if (savedInstanceState == null) receiveApplicationIntent(intent)
        super.onCreate(savedInstanceState)
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_CREATE)
    }

    override fun onStart() {
        super.onStart()
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_START)
    }

    override fun onResume() {
        super.onResume()
        location.setForeground(true)
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_RESUME)
        // singleTop can pause and resume for onNewIntent without changing
        // window focus. The current stack may still have the same Back mode.
        reconcileSystemBack()
        publishAppearance()
        systemBars?.applyTo(window)
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        publishAppearance()
        systemBars?.applyTo(window)
    }

    override fun onPause() {
        location.setForeground(false)
        systemBack?.suspendBack()
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_PAUSE)
        super.onPause()
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (applicationToken != 0L && shouldTrimRenderCaches(level)) {
            trimXrackRenderCaches(applicationToken)
        }
    }

    override fun onStop() {
        if (speech.isInitialized()) speech.value.stop()
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_STOP)
        super.onStop()
    }

    override fun onDestroy() {
        if (speech.isInitialized()) speech.value.close()
        screenPrivacy?.close()
        screenPrivacy = null
        removeFileDrops()
        removeSystemEvents()
        location.cancelAll("The Android activity is closing.")
        while (webViews.size() != 0) {
            val token = webViews.keyAt(0)
            removeWebView(token)
            webViewEvent(token, 3, "")
        }
        for (index in 0 until fileDrags.size()) fileDrags.valueAt(index).dispose()
        fileDrags.clear()
        complete(pending, -1, "The Android activity was closed.")
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_DESTROY)
        super.onDestroy()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        receiveApplicationIntent(intent)
    }

    private fun receiveApplicationIntent(intent: Intent?) {
        if (intent == null) return
        if (intent.action != Intent.ACTION_VIEW && !XRackOpenedDocuments.accepts(intent)) return
        if (applicationToken != 0L && deliverApplicationIntent(intent)) return
        if (pendingApplicationIntents.size == 32) pendingApplicationIntents.removeFirst()
        pendingApplicationIntents.addLast(intent)
    }

    private fun deliverApplicationIntent(intent: Intent): Boolean {
        if (acceptsDocuments && XRackOpenedDocuments.accepts(intent)) {
            return openDocuments(applicationToken, intent)
        }
        if (intent.action == Intent.ACTION_VIEW) {
            val url = intent.dataString ?: return true
            return openUrl(applicationToken, url)
        }
        return true
    }

    private fun copyXrackOpenedDocuments(intent: Intent, directory: String, maxTotalBytes: Long): Array<String> =
        XRackOpenedDocuments.copyInto(this, intent, java.io.File(directory), maxTotalBytes)
            .map { it.absolutePath }.toTypedArray()

    private fun copyXrackOpenedContent(intent: Intent, directory: String, maxTotalBytes: Long): Array<String?> {
        val content = XRackOpenedDocuments.copySharedInto(this, intent, File(directory), maxTotalBytes)
        return (listOf(content.text) + content.files.map { it.absolutePath }).toTypedArray()
    }

    private fun saveXrackOpenedContent(intent: Intent, maxTotalBytes: Long): String =
        XRackShareInbox(this).acceptOnWorker(intent, maxTotalBytes)

    private fun enqueueXrackDownload(url: String, title: String?): Long =
        XRackDownloads(this).enqueueOnWorker(android.net.Uri.parse(url), title)

    private fun removeXrackDownload(id: Long): Boolean = XRackDownloads(this).removeOnWorker(id)

    private fun queryXrackDownload(id: Long, fields: LongArray): String? {
        val status = XRackDownloads(this).statusOnWorker(id) ?: return null
        fields[0] = when (status.state) {
            XRackDownloadState.Queued -> 1L
            XRackDownloadState.Running -> 2L
            XRackDownloadState.Completed -> 3L
            XRackDownloadState.Failed -> 4L
        }
        fields[1] = status.receivedBytes
        fields[2] = status.totalBytes ?: -1L
        fields[3] = status.errorCode?.toLong() ?: 0L
        return status.file?.absolutePath
    }

    private fun replaceXrackAppShortcuts(fields: Array<String?>): Boolean {
        require(fields.size % 4 == 0) { "Invalid shortcut fields." }
        val actions = fields.asList().chunked(4).map { (id, title, route, subtitle) ->
            XRackAppShortcut(requireNotNull(id), requireNotNull(title), requireNotNull(route), subtitle)
        }
        return XRackAppShortcuts.replaceOnWorker(this, componentName, actions)
    }

    private fun copyXrackFolders(locations: Array<String>, directory: String): Array<String> =
        XRackDocumentDirectory.copyAuthorizedFolders(this, locations, File(directory))

    private fun xrackPreferredLocaleTags(): String = preferredLocaleTags(this)

    private fun startXrackNetworkWatch(token: Long): XRackNetworkMonitor =
        XRackNetworkMonitor(this) { status ->
            val metered = when (status.metered) {
                true -> 1
                false -> 0
                null -> -1
            }
            publishXrackNetwork(token, status.availability.code, metered)
        }

    private fun startXrackPowerWatch(token: Long): XRackPowerMonitor =
        XRackPowerMonitor(this) { status ->
            publishXrackPower(token, status.lowPowerMode, status.thermalState?.code ?: -1)
        }

    private fun startXrackMotionWatch(token: Long, kind: Int, intervalMillis: Int): XRackMotionMonitor? {
        val sensor = when (kind) {
            0 -> XRackMotionSensor.ACCELEROMETER
            1 -> XRackMotionSensor.GYROSCOPE
            else -> return null
        }
        if (!motionSensors.isAvailable(sensor)) return null
        val job = lifecycleScope.launch {
            motionSensors.samples(sensor, intervalMillis)
                .catch { error -> finishXrackMotion(token, error.message ?: "Motion sensing failed.") }
                .collect { sample ->
                    if (lifecycle.currentState == Lifecycle.State.RESUMED) {
                        publishXrackMotion(token, sample.timestampSeconds, sample.x, sample.y, sample.z)
                    }
                }
        }
        job.invokeOnCompletion { finishXrackMotion(token, null) }
        return XRackMotionMonitor(job)
    }

    private fun mountApplicationEvents(token: Long, documents: Boolean) {
        runOnUiThread {
            if (isDestroyed) return@runOnUiThread
            applicationToken = token
            acceptsDocuments = documents
            while (pendingApplicationIntents.isNotEmpty() && deliverApplicationIntent(pendingApplicationIntents.first)) {
                pendingApplicationIntents.removeFirst()
            }
        }
    }

    private fun unmountApplicationEvents(token: Long) {
        runOnUiThread {
            if (applicationToken == token) {
                applicationToken = 0
                acceptsDocuments = false
            }
        }
    }

    // Called once by the renderer. Only an explicit development launch requests
    // an acknowledgement. Never log arbitrary intent contents.
    private fun xrackFrameSubmitted() {
        runOnUiThread {
            val token = intent?.getStringExtra("dev.xrack.launchToken") ?: return@runOnUiThread
            if (token.length == 32 && token.all { it in 'a'..'f' || it in '0'..'9' }) {
                android.util.Log.i("XRackFrame", token)
            }
        }
    }

    private fun setXrackScreenOrientation(value: Int) {
        val orientation = XRackScreenOrientation.entries.getOrNull(value) ?: return
        runOnUiThread {
            if (!isDestroyed) orientations.set(orientation)
        }
    }

    private fun setXrackSystemBars(statusVisible: Boolean, navigationVisible: Boolean, style: Int) {
        val content = XRackSystemBarContent.entries.getOrNull(style) ?: return
        runOnUiThread {
            if (isDestroyed) return@runOnUiThread
            val options = XRackSystemBars(statusVisible, navigationVisible, content)
            systemBars = options
            options.applyTo(window)
        }
    }

    private fun setXrackScreenAwake(awake: Boolean) {
        runOnUiThread {
            if (isDestroyed) return@runOnUiThread
            val flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
            if (awake) {
                if (window.attributes.flags and flag == 0) {
                    window.addFlags(flag)
                    addedScreenAwakeFlag = true
                }
            } else if (addedScreenAwakeFlag) {
                window.clearFlags(flag)
                addedScreenAwakeFlag = false
            }
        }
    }

    private fun setXrackScreenPrivacy(enabled: Boolean) {
        runOnUiThread {
            if (isDestroyed) return@runOnUiThread
            if (enabled) {
                if (screenPrivacy == null) screenPrivacy = XRackScreenPrivacy.protect(window)
            } else {
                screenPrivacy?.close()
                screenPrivacy = null
            }
        }
    }

    private fun performXrackHapticFeedback(code: Int) {
        val feedback = XRackHapticFeedback.entries.firstOrNull { it.code == code } ?: return
        runOnUiThread {
            if (!isFinishing && !isDestroyed) XRackHaptics.perform(window.decorView, feedback)
        }
    }

    private fun mountWebView(token: Long, url: String, origin: String) {
        runOnUiThread {
            if (isFinishing || isDestroyed) {
                webViewEvent(token, 1, "The Android activity is closing")
                return@runOnUiThread
            }
            try {
                val child = XRackWebView(this, origin) { text ->
                    webViewEvent(token, 2, text)
                }
                webViews.put(token, child)
                addContentView(child, FrameLayout.LayoutParams(1, 1))
                child.loadUrl(url)
                webViewEvent(token, 0, "")
            } catch (error: RuntimeException) {
                removeWebView(token)
                webViewEvent(token, 1, error.toString())
            }
        }
    }

    private fun navigateWebView(token: Long, url: String) {
        runOnUiThread { webViews[token]?.loadUrl(url) }
    }

    private fun evaluateWebView(token: Long, script: String) {
        runOnUiThread { webViews[token]?.evaluateJavascript(script, null) }
    }

    private fun placeWebView(token: Long, x: Int, y: Int, width: Int, height: Int, visible: Boolean) {
        runOnUiThread { webViews[token]?.place(x, y, width, height, visible) }
    }

    private fun unmountWebView(token: Long) {
        runOnUiThread { removeWebView(token) }
    }

    private fun removeWebView(token: Long) {
        val child = webViews[token] ?: return
        webViews.remove(token)
        child.dispose()
    }

    private fun mountFileDrag(token: Long, paths: Array<String>, maxTotalBytes: Long) {
        runOnUiThread {
            if (isFinishing || isDestroyed) {
                fileDragPrepared(token, "The Android activity is closing.")
                return@runOnUiThread
            }
            try {
                val child = XRackFileDragView(this, paths, maxTotalBytes) { error -> fileDragPrepared(token, error) }
                fileDrags.put(token, child)
                addContentView(child, FrameLayout.LayoutParams(1, 1))
            } catch (failure: RuntimeException) {
                removeFileDrag(token)
                fileDragPrepared(token, failure.message ?: "Cannot mount the file drag region.")
            }
        }
    }

    private fun placeFileDrag(token: Long, x: Int, y: Int, width: Int, height: Int, visible: Boolean) {
        runOnUiThread { fileDrags[token]?.place(x, y, width, height, visible) }
    }

    private fun beginFileDrag(token: Long) { runOnUiThread { fileDrags[token]?.startFileDrag() } }

    private fun unmountFileDrag(token: Long) { runOnUiThread { removeFileDrag(token) } }

    private fun removeFileDrag(token: Long) {
        val child = fileDrags[token] ?: return
        fileDrags.remove(token)
        child.dispose()
    }

    private fun mountAccessibility(token: Long) {
        runOnUiThread {
            if (isDestroyed) return@runOnUiThread
            removeAccessibilityView()
            val view = XRackAccessibility(this, token)
            accessibility = view
            addContentView(view, FrameLayout.LayoutParams(-1, -1))
        }
    }

    private fun updateAccessibility(token: Long, focus: Int, nodes: IntArray, ranges: FloatArray, strings: Array<String?>) {
        runOnUiThread { accessibility?.takeIf { it.token == token }?.publish(focus, nodes, ranges, strings) }
    }

    private fun publishAccessibilityTraversal(
        token: Long, node: Int, start: Int, end: Int, granularity: Int, forward: Boolean,
    ) {
        runOnUiThread {
            accessibility?.takeIf { it.token == token }?.publishTraversal(node, start, end, granularity, forward)
        }
    }

    private fun unmountAccessibility(token: Long) {
        runOnUiThread { if (accessibility?.token == token) removeAccessibilityView() }
    }

    private fun removeAccessibilityView() {
        val view = accessibility ?: return
        (view.parent as? ViewGroup)?.removeView(view)
        accessibility = null
    }

    private fun ensureTextInput(): XRackTextInput {
        val existing = textInput
        if (existing != null) return existing
        return XRackTextInput(this).also { view ->
            textInput = view
            addContentView(view, FrameLayout.LayoutParams(1, 1))
        }
    }

    private fun syncTextInput(
        token: Long, epoch: Long, serial: Long, value: String, start: Int, end: Int,
        type: Int, action: Int, assistance: Int, sensitive: Boolean, active: Boolean, reopenKeyboard: Boolean,
    ) {
        runOnUiThread {
            if (!isDestroyed) ensureTextInput().sync(
                token, epoch, serial, value, start, end, type, action, assistance, sensitive, active, reopenKeyboard,
            )
        }
    }

    private fun placeTextCursor(token: Long, epoch: Long, serial: Long, x: Float, y: Float, height: Float) {
        runOnUiThread {
            if (token == systemToken && !isDestroyed) textInput?.placeCursor(token, epoch, serial, x, y, height)
        }
    }

    private fun autofillEnabled(): Boolean =
        getSystemService(AutofillManager::class.java)?.isEnabled == true

    private fun dismissKeyboardForScroll(token: Long) {
        runOnUiThread {
            if (token == systemToken && !isDestroyed) textInput?.dismissKeyboardForScroll()
        }
    }

    private fun syncAutofill(token: Long, fields: Array<XRackAutofillField>) {
        runOnUiThread {
            if (token == systemToken && !isDestroyed) textInput?.syncAutofill(fields)
        }
    }

    private fun mountSystemEvents(token: Long): Boolean {
        // The native input queue can receive the same Back as the window
        // dispatcher. Tell the event loop which one owns navigation.
        val usesSystemBack = Build.VERSION.SDK_INT >= 33 && applicationInfo.targetSdkVersion >= 33
        runOnUiThread {
            if (isDestroyed || token < systemToken) return@runOnUiThread
            systemToken = token
            ensureTextInput().watchInsets(token)
            if (appearance == null) {
                appearance = XRackAppearanceObserver(window.decorView, ::publishAppearance).also { it.attach() }
            }
            lastAppearance = null
            publishAppearance()
            if (usesSystemBack && systemBack == null) {
                systemBack = XRackSystemBack(this) { phase, progress ->
                    systemBackGesture(systemToken, phase, progress)
                }
                reconcileSystemBack()
            }
        }
        return usesSystemBack
    }

    private fun syncSystemBack(token: Long, mode: Int) {
        runOnUiThread {
            if (token == systemToken && !isDestroyed) {
                systemBackMode = mode
                reconcileSystemBack()
            }
        }
    }

    private fun reconcileSystemBack(focused: Boolean = hasWindowFocus()) {
        if (focused && lifecycle.currentState == Lifecycle.State.RESUMED) {
            systemBack?.update(systemBackMode)
        } else {
            systemBack?.suspendBack()
        }
    }

    private fun finishSystemBack(token: Long) {
        runOnUiThread {
            if (isFinishing || isDestroyed || token != systemToken) return@runOnUiThread
            val launch = intent
            if (isTaskRoot && launch?.action == Intent.ACTION_MAIN &&
                launch.hasCategory(Intent.CATEGORY_LAUNCHER) && moveTaskToBack(false)
            ) return@runOnUiThread
            finishAfterTransition()
        }
    }

    private fun unmountSystemEvents(token: Long) {
        runOnUiThread { if (systemToken == token) removeSystemEvents() }
    }

    private fun removeSystemEvents() {
        systemToken = 0
        textInput?.watchInsets(0)
        appearance?.detach()
        appearance = null
        lastAppearance = null
        systemBack?.close()
        systemBack = null
        systemBackMode = 0
    }

    private fun mountFileDrops(token: Long) {
        runOnUiThread {
            if (isFinishing || isDestroyed || token < fileDropToken) return@runOnUiThread
            val content = findViewById<ViewGroup>(android.R.id.content) ?: return@runOnUiThread
            // NativeActivity installs its surface view as the first child. Drag coordinates are view-local.
            val surface = content.getChildAt(0) ?: content
            removeFileDrops()
            fileDropToken = token
            val listener = XRackFileDrop(
                this,
                canStart = { fileDropCanStart(token) },
                offer = { sequence, x, y, drop -> fileDropOffer(token, sequence, x, y, drop) },
                leave = { sequence -> fileDropLeave(token, sequence) },
                finish = { sequence, copies, error ->
                    val paths = copies?.files?.map(File::getAbsolutePath)?.toTypedArray() ?: emptyArray()
                    fileDropToken == token && fileDropFinish(token, sequence, copies, paths, error)
                },
            )
            fileDrop = listener
            fileDropView = surface
            surface.setOnDragListener { _, event -> listener.onDrag(event) }
        }
    }

    private fun unmountFileDrops(token: Long) {
        runOnUiThread { if (fileDropToken == token) removeFileDrops() }
    }

    private fun removeFileDrops() {
        fileDropView?.setOnDragListener(null)
        fileDropView = null
        fileDrop?.detach()
        fileDrop = null
        fileDropToken = 0L
    }

    private fun publishAppearance() {
        val token = systemToken
        if (token == 0L) return
        val observer = appearance ?: return
        val next = observer.sample()
        if (next == lastAppearance) return
        lastAppearance = next
        systemAppearance(token, next.textScale, observer.sampleFontSizes(), next.dark, next.rightToLeft,
            next.increasedContrast, next.boldText, next.reduceMotion)
    }

    private fun startDialog(token: Long, launch: () -> Unit) {
        runOnUiThread {
            if (isFinishing || isDestroyed || pending != 0L) {
                finishDialog(token, -1, "The Android activity cannot open another dialog.")
                return@runOnUiThread
            }
            pending = token
            try { launch() } catch (error: RuntimeException) { complete(token, -1, error.toString()) }
        }
    }

    private fun launchExternalTarget(token: Long, url: String?, notificationSettings: Boolean) {
        startDialog(token) {
            val opened = when {
                notificationSettings -> XRackLocalNotifications.openSettings(this)
                url == null -> XRackAppLinks.launch(this, XRackAppLinks.settingsIntent(this))
                else -> XRackAppLinks.launch(this, XRackAppLinks.externalIntent(Uri.parse(url)))
            }
            complete(token, if (opened) 2 else 0, "")
        }
    }

    @Suppress("DEPRECATION")
    private fun showDocumentPicker(token: Long, intent: Intent) {
        startDialog(token) {
            pickingDocuments = true
            startActivityForResult(intent, PICK_FILES)
        }
    }

    private fun createDirectoryItem(location: String, name: String, mimeType: String, data: ByteArray?): String =
        XRackDocumentDirectory.createAuthorizedItem(this, location, name, mimeType, data)

    private fun checkPersistedDirectory(location: String, writable: Boolean) {
        XRackDocumentDirectory.checkPersistedDirectory(this, location, writable)
    }

    private fun describeOpenDocument(location: String, writable: Boolean, persisted: Boolean): String =
        XRackOpenDocument.open(this, location, writable, persisted).name

    private fun readOpenDocument(location: String, maxBytes: Int): ByteArray =
        XRackOpenDocument.open(this, location, writable = false, persisted = false).readBytes(maxBytes)

    private fun replaceOpenDocument(location: String, contents: ByteArray) =
        XRackOpenDocument.open(this, location, writable = true, persisted = false).replaceBytes(contents)

    private fun retainOpenDocument(location: String, writable: Boolean) =
        XRackOpenDocument.retain(this, location, writable)

    private fun forgetOpenDocument(location: String) = XRackOpenDocument.forget(this, location)

    private fun showXrackContactPicker(token: Long, field: Int) {
        runOnUiThread {
            if (isFinishing || isDestroyed || contactPicker != null) {
                finishXrackContact(token, null, null, "The contact picker requires an idle Activity.")
                return@runOnUiThread
            }
            val kind = when (field) {
                0 -> XRackContactPicker.Field.Phone
                1 -> XRackContactPicker.Field.Email
                else -> {
                    finishXrackContact(token, null, null, "The requested contact field is invalid.")
                    return@runOnUiThread
                }
            }
            val job = lifecycleScope.launch(start = CoroutineStart.LAZY) {
                try {
                    val selection = XRackContactPicker.pick(this@XRackActivity, kind)
                    finishXrackContact(token, selection?.name, selection?.value, null)
                } catch (error: CancellationException) {
                    finishXrackContact(token, null, null, null)
                    throw error
                } catch (error: Exception) {
                    finishXrackContact(token, null, null, error.message ?: "Android could not pick a contact.")
                } finally {
                    if (contactPicker?.first == token) contactPicker = null
                }
            }
            contactPicker = token to job
            job.start()
        }
    }

    private fun cancelXrackContactPicker(token: Long) {
        runOnUiThread {
            val current = contactPicker ?: return@runOnUiThread
            if (current.first == token) {
                contactPicker = null
                current.second.cancel()
            }
        }
    }

    @Suppress("DEPRECATION")
    private fun showPhotoPicker(token: Long, limit: Int, videos: Boolean) {
        startDialog(token) {
            pickingDocuments = true
            XRackPhotoPicker.launch(this, PICK_FILES, limit, if (videos) "video/*" else "image/*")
        }
    }

    private fun copyXrackDocumentStream(input: java.io.InputStream, path: String, budget: Long): Long =
        File(path).outputStream().use { output ->
            copyWithinBudget(input, output, budget, "The media selection exceeds the requested byte limit.")
        }

    private fun showCamera(token: Long, directory: String, maxSeconds: Int, maxBytes: Long) {
        startDialog(token) {
            if (maxSeconds > 0) {
                lifecycleScope.launch {
                    try {
                        val output = XRackCamera.recordVideoToDirectory(this@XRackActivity, directory, maxSeconds, maxBytes)
                        complete(token, if (output != null) 2 else 0, "")
                    } catch (failure: CancellationException) {
                        complete(token, 0, "")
                        throw failure
                    } catch (failure: Exception) {
                        complete(token, -1, failure.message ?: "Android could not record a video.")
                    }
                }
                return@startDialog
            }
            val output = XRackCameraProvider.output(this, directory)
            cameraOutput = output
            if (!XRackCameraProvider.launch(this, TAKE_PHOTO, output)) {
                complete(token, -1, "No system camera app is available.")
            }
        }
    }

    private fun startXrackSpeech(token: Long, text: String, language: String, rate: Float) {
        runOnUiThread {
            if (!lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) {
                finishXrackSpeech(token, false, "The Android activity is in the background.")
            } else {
                speech.value.start(token, text, language.ifEmpty { null }, rate) { result ->
                    finishXrackSpeech(
                        token,
                        result.getOrNull() == XRackSpeechSynthesizer.Outcome.Completed,
                        result.exceptionOrNull()?.message,
                    )
                }
            }
        }
    }

    private fun stopXrackSpeech(token: Long) {
        runOnUiThread {
            if (speech.isInitialized()) speech.value.stop(token)
        }
    }

    private fun decodeXrackBarcodes(path: String): Array<String> =
        XRackBarcodeReader.readImage(File(path)).flatMap { listOf(it.format.value, it.text) }.toTypedArray()

    private fun showXrackBarcodeScanner(token: Long) {
        runOnUiThread {
            if (isFinishing || isDestroyed || pending != 0L || barcodeScanner != null) {
                finishXrackBarcode(token, null, null, "The barcode scanner requires an idle Activity.")
                return@runOnUiThread
            }
            val job = lifecycleScope.launch(start = CoroutineStart.LAZY) {
                try {
                    val code = XRackBarcodeReader.scan(this@XRackActivity)
                    finishXrackBarcode(token, code?.format?.value, code?.text, null)
                } catch (error: CancellationException) {
                    finishXrackBarcode(token, null, null, null)
                    throw error
                } catch (error: Exception) {
                    finishXrackBarcode(token, null, null, error.message ?: "Android could not scan a barcode.")
                } finally {
                    if (barcodeScanner?.first == token) barcodeScanner = null
                }
            }
            barcodeScanner = token to job
            job.start()
        }
    }

    private fun cancelXrackBarcodeScanner(token: Long) {
        runOnUiThread {
            val current = barcodeScanner ?: return@runOnUiThread
            if (current.first == token) current.second.cancel()
        }
    }

    private fun showXrackDateTimePicker(token: Long, mode: Int, initial: Int, minimum: Int, maximum: Int) {
        runOnUiThread {
            if (isFinishing || isDestroyed || pending != 0L || dateTimePicker != null) {
                finishXrackDateTime(token, -1, "The date and time picker requires an idle Activity.")
                return@runOnUiThread
            }
            val job = lifecycleScope.launch(start = CoroutineStart.LAZY) {
                try {
                    val value = XRackDateTimePicker.pick(this@XRackActivity, mode, initial, minimum, maximum)
                    finishXrackDateTime(token, value ?: -1, null)
                } catch (error: CancellationException) {
                    finishXrackDateTime(token, -1, null)
                    throw error
                } catch (error: Exception) {
                    finishXrackDateTime(token, -1, error.message ?: "Android could not open the picker.")
                } finally {
                    if (dateTimePicker?.first == token) dateTimePicker = null
                }
            }
            dateTimePicker = token to job
            job.start()
        }
    }

    private fun cancelXrackDateTimePicker(token: Long) {
        runOnUiThread {
            val current = dateTimePicker ?: return@runOnUiThread
            if (current.first == token) current.second.cancel()
        }
    }

    private fun saveMediaToLibrary(token: Long, path: String, video: Boolean) {
        startDialog(token) {
            lifecycleScope.launch {
                try {
                    val file = File(path)
                    if (video) {
                        XRackPhotoLibrary.saveVideo(this@XRackActivity, file)
                    } else {
                        XRackPhotoLibrary.saveImage(this@XRackActivity, file)
                    }
                    complete(token, 2, "")
                } catch (failure: CancellationException) {
                    complete(token, 0, "")
                    throw failure
                } catch (failure: Exception) {
                    complete(token, -1, failure.message ?: "Android could not save the media file.")
                }
            }
        }
    }

    private fun printXrackPdf(token: Long, path: String, title: String) {
        startDialog(token) {
            lifecycleScope.launch {
                try {
                    val accepted = XRackPdfPrinting.print(this@XRackActivity, File(path), title)
                    complete(token, if (accepted) 2 else 0, "")
                } catch (error: CancellationException) {
                    complete(token, 0, "")
                    throw error
                } catch (error: Exception) {
                    complete(token, -1, error.message ?: "Android could not print the PDF.")
                }
            }
        }
    }

    private fun previewXrackFile(token: Long, target: Intent) {
        startDialog(token) {
            val opened = XRackDocumentPreview.openPrepared(this, target)
            complete(token, if (opened) 2 else 0, "")
        }
    }

    private fun editXrackCalendarEvent(
        token: Long, title: String, location: String, notes: String,
        start: Long, end: Long, allDay: Boolean,
    ) {
        startDialog(token) {
            val draft = XRackCalendarEvent(title, location, notes, start, end, allDay)
            val opened = XRackCalendar.editEvent(this, draft)
            complete(token, if (opened) 2 else 0, "")
        }
    }

    private fun runtimePermissionStatus(permission: String): Int {
        val notifications = permission == "android.permission.POST_NOTIFICATIONS"
        if (notifications && Build.VERSION.SDK_INT < 33) return if (XRackNotifications.enabled(this)) 1 else 2
        if (!XRackMediaPermissions.isDeclared(this, permission)) return -1
        if (checkSelfPermission(permission) != PackageManager.PERMISSION_GRANTED) return 0
        return if (notifications && !XRackNotifications.enabled(this)) 2 else 1
    }

    private fun scheduleLocalNotification(id: String, title: String, body: String, route: String, delay: Long) {
        XRackNotifications.schedule(this, id, title, body, route, delay)
    }

    private fun scheduleLocalNotificationWithActions(
        id: String, title: String, body: String, route: String, delay: Long, actionFields: Array<String>,
    ) {
        require(actionFields.size % 2 == 0) { "Notification actions require title and route pairs." }
        val actions = actionFields.asList().chunked(2) { (title, route) ->
            XRackLocalNotifications.Action(title, route)
        }
        XRackNotifications.scheduleWithActions(
            this, XRackLocalNotifications.Request(id, title, body, route, delay), actions,
        )
    }

    private fun readNotificationSettings(): Int {
        val settings = XRackLocalNotifications.settings(this)
        val channel = when (settings.reminderChannel) {
            XRackLocalNotifications.ReminderChannel.NOT_CREATED -> 0
            XRackLocalNotifications.ReminderChannel.ENABLED -> 1
            XRackLocalNotifications.ReminderChannel.BLOCKED -> 2
        }
        return (channel shl 1) or if (settings.appEnabled) 1 else 0
    }

    private fun cancelLocalNotification(id: String) {
        XRackNotifications.cancel(this, id)
    }

    private fun showPermissionDialog(token: Long, permission: String) {
        startDialog(token) {
            val permissions = try {
                if (permission == Manifest.permission.ACCESS_COARSE_LOCATION &&
                    runtimePermissionStatus(Manifest.permission.ACCESS_FINE_LOCATION) >= 0
                ) arrayOf(permission, Manifest.permission.ACCESS_FINE_LOCATION) else arrayOf(permission)
            } catch (error: PackageManager.NameNotFoundException) {
                throw IllegalStateException(error)
            }
            requestingPermission = true
            requestPermissions(permissions, REQUEST_PERMISSION)
        }
    }

    private fun showDeviceAuthentication(token: Long, reason: String) {
        startDialog(token) {
            val cancel = XRackDeviceAuthentication.start(this, reason) { result ->
                result.fold({ outcome ->
                    val status = when (outcome) {
                        XRackDeviceAuthentication.Outcome.Authenticated -> 2
                        XRackDeviceAuthentication.Outcome.Canceled -> 0
                        XRackDeviceAuthentication.Outcome.Unavailable -> 3
                    }
                    complete(token, status, "")
                }, { error -> complete(token, -1, error.message ?: error.toString()) })
            }
            if (pending == token) cancelAuthentication = cancel
        }
    }

    private fun cancelDeviceAuthentication(token: Long) {
        runOnUiThread {
            if (pending == token) cancelAuthentication?.invoke()
        }
    }

    override fun onRequestPermissionsResult(request: Int, permissions: Array<out String>, grants: IntArray) {
        super.onRequestPermissionsResult(request, permissions, grants)
        if (request != REQUEST_PERMISSION || !requestingPermission) return
        if (grants.isEmpty() || permissions.size != grants.size) {
            complete(pending, -1, "The Android permission request was interrupted.")
        } else {
            complete(pending, if (grants.any { it == PackageManager.PERMISSION_GRANTED }) 2 else 3, "")
        }
    }

    private fun requestXrackLocation(token: Long, continuous: Boolean, distance: Float) {
        runOnUiThread { location.request(token, continuous, distance) }
    }

    private fun cancelXrackLocation(token: Long) {
        runOnUiThread { location.cancel(token) }
    }

    private fun accessXrackCredentials(operation: Int, name: String, value: ByteArray?): ByteArray? =
        XRackCredentials.access(applicationContext, operation, name, value)

    private fun prepareFileShare(paths: Array<String>): Intent = XRackShareProvider.prepare(this, paths)

    private fun discardFileShare(target: Intent) {
        XRackShareProvider.discard(this, target)
    }

    private fun showShareDialog(token: Long, target: Intent) {
        startDialog(token) {
            if (!launchShare(token, target)) complete(token, -1, "The Android share request was closed.")
        }
    }

    private fun showMessageDialog(token: Long, title: String, text: String) {
        startDialog(token) {
            if (!launchMessage(token, title, text, MessageListener(token), R.string.xrack_dialog_yes, R.string.xrack_dialog_no)) {
                complete(token, -1, "The Android message request was closed.")
            }
        }
    }

    private fun showFolderBatchDialog(token: Long, count: Int) {
        startDialog(token) {
            if (!launchMessage(
                    token, getString(R.string.xrack_folder_batch_title), getString(R.string.xrack_folder_batch_count, count),
                    MessageListener(token), R.string.xrack_folder_batch_import, R.string.xrack_folder_batch_add,
                )) {
                complete(token, -1, "The Android folder import request was closed.")
            }
        }
    }

    private fun startShareChooser(chooser: Intent, callback: PendingIntent) {
        shareBridgeReady = true
        shareCallback = callback
        startActivity(chooser)
    }

    class ShareResultReceiver : BroadcastReceiver() {
        override fun onReceive(context: Context, result: Intent) {
            // A pending broadcast can start a fresh process before JNI registration.
            if (shareBridgeReady) shareSelected(result)
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) {
            publishAppearance()
            systemBars?.applyTo(window)
        }
        reconcileSystemBack(hasFocus)
        if (shareCallback != null && shareFocusChanged(pending, hasFocus)) complete(pending, 0, "")
    }

    private inner class MessageListener(private val token: Long) :
        DialogInterface.OnClickListener, DialogInterface.OnCancelListener {
        override fun onClick(dialog: DialogInterface, which: Int) {
            if (releaseDialog(token)) finishMessage(token, which)
        }
        override fun onCancel(dialog: DialogInterface) = onClick(dialog, 0)
    }

    @Suppress("DEPRECATION")
    override fun onActivityResult(request: Int, result: Int, data: Intent?) {
        super.onActivityResult(request, result, data)
        if (request == PICK_FILES && pickingDocuments) {
            val token = pending
            pending = 0
            pickingDocuments = false
            finishDocumentPicker(token, result, data)
        } else if (request == TAKE_PHOTO && cameraOutput != null) {
            complete(pending, if (result == RESULT_OK) 2 else 0, "")
        }
    }

    private fun complete(token: Long, result: Int, payload: String) {
        if (releaseDialog(token)) finishDialog(token, result, payload)
    }

    private fun releaseDialog(token: Long): Boolean {
        if (pending != token || token == 0L) return false
        pending = 0
        pickingDocuments = false
        requestingPermission = false
        val cancelAuthentication = cancelAuthentication
        this.cancelAuthentication = null
        cancelAuthentication?.invoke()
        cameraOutput?.let { revokeUriPermission(it, XRackCameraProvider.GRANTS) }
        cameraOutput = null
        shareCallback?.cancel()
        shareCallback = null
        return true
    }
}
