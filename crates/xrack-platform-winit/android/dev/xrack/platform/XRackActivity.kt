package dev.xrack.platform

import android.Manifest
import android.app.NativeActivity
import android.app.PendingIntent
import android.content.ActivityNotFoundException
import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.Context
import android.content.DialogInterface
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.MediaStore
import android.provider.Settings
import android.util.LongSparseArray
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.widget.FrameLayout
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import java.util.ArrayDeque
import java.io.File

open class XRackActivity : NativeActivity(), LifecycleOwner {
    companion object {
        private const val PICK_FILES = 24171
        private const val REQUEST_PERMISSION = 24172
        private const val TAKE_PHOTO = 24173
        private const val CAMERA_GRANTS =
            Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        private var shareBridgeReady = false

        @JvmStatic
        private external fun shareSelected(result: Intent)
    }

    private val lifecycleRegistry = LifecycleRegistry(this)
    override val lifecycle: Lifecycle get() = lifecycleRegistry

    private var pending = 0L
    private var pickingDocuments = false
    private var requestingPermission = false
    private var cancelAuthentication: (() -> Unit)? = null
    private val location = XRackLocation(this)
    private var cameraOutput: Uri? = null
    private var shareCallback: PendingIntent? = null
    private var textInput: XRackTextInput? = null
    private var accessibility: XRackAccessibility? = null
    private var systemToken = 0L
    private var appearance: XRackAppearanceObserver? = null
    private var lastAppearance: XRackSystemAppearance? = null
    private var removeBackCallback: (() -> Unit)? = null
    private var applicationToken = 0L
    private var addedScreenAwakeFlag = false
    private var systemBars: XRackSystemBars? = null
    private val pendingApplicationIntents = ArrayDeque<Intent>()
    private var acceptsDocuments = false
    private val webViews = LongSparseArray<XRackWebView>()
    private var fileDropToken = 0L
    private var fileDrop: XRackFileDrop? = null
    private var fileDropView: View? = null

    external fun webViewEvent(token: Long, kind: Int, message: String)
    private external fun openUrl(token: Long, url: String): Boolean
    private external fun openDocuments(token: Long, intent: Intent): Boolean
    private external fun fileDropCanStart(token: Long): Boolean
    private external fun fileDropOffer(token: Long, sequence: Long, x: Float, y: Float, drop: Boolean): Boolean
    private external fun fileDropLeave(token: Long, sequence: Long)
    private external fun fileDropFinish(
        token: Long, sequence: Long, copies: XRackOpenedDocuments?, paths: Array<String>, error: String?,
    ): Boolean
    private external fun publishXrackNetwork(token: Long, availability: Int, metered: Int)
    external fun editText(
        token: Long, epoch: Long, serial: Long, kind: Int, value: String, preedit: String,
        start: Int, end: Int, anchorStart: Int, anchorEnd: Int,
    )
    external fun windowInsets(token: Long, imeTop: Int, left: Int, top: Int, right: Int, bottom: Int)
    private external fun systemBack(token: Long)
    private external fun systemAppearance(
        token: Long, textScale: Float, dark: Boolean, rightToLeft: Boolean,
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
        receiveApplicationIntent(intent)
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
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_PAUSE)
        super.onPause()
    }

    override fun onStop() {
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_STOP)
        super.onStop()
    }

    override fun onDestroy() {
        removeFileDrops()
        removeSystemEvents()
        location.cancelAll("The Android activity is closing.")
        while (webViews.size() != 0) {
            val token = webViews.keyAt(0)
            removeWebView(token)
            webViewEvent(token, 3, "")
        }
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
                val child = XRackWebView(this, token, origin)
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
        type: Int, action: Int, active: Boolean,
    ) {
        runOnUiThread {
            if (!isDestroyed) ensureTextInput().sync(token, epoch, serial, value, start, end, type, action, active)
        }
    }

    private fun mountSystemEvents(token: Long) {
        runOnUiThread {
            if (isDestroyed || token < systemToken) return@runOnUiThread
            systemToken = token
            ensureTextInput().watchInsets(token)
            if (appearance == null) {
                appearance = XRackAppearanceObserver(window.decorView, ::publishAppearance).also { it.attach() }
            }
            lastAppearance = null
            publishAppearance()
            if (Build.VERSION.SDK_INT >= 36 && applicationInfo.targetSdkVersion >= 36 && removeBackCallback == null) {
                removeBackCallback = PredictiveBack.register(this)
            }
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
        removeBackCallback?.invoke()
        removeBackCallback = null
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
        val next = appearance?.sample() ?: return
        if (next == lastAppearance) return
        lastAppearance = next
        systemAppearance(token, next.textScale, next.dark, next.rightToLeft,
            next.increasedContrast, next.boldText, next.reduceMotion)
    }

    private object PredictiveBack {
        fun register(activity: XRackActivity): () -> Unit {
            val dispatcher = activity.onBackInvokedDispatcher
            val callback = OnBackInvokedCallback { activity.systemBack(activity.systemToken) }
            dispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, callback)
            return { dispatcher.unregisterOnBackInvokedCallback(callback) }
        }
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

    private fun launchExternalTarget(token: Long, url: String?) {
        startDialog(token) {
            val target = if (url == null) {
                Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null))
            } else {
                Intent(Intent.ACTION_VIEW, Uri.parse(url)).addCategory(Intent.CATEGORY_BROWSABLE)
            }
            try {
                startActivity(target)
                complete(token, 2, "")
            } catch (_: ActivityNotFoundException) {
                complete(token, 0, "")
            }
        }
    }

    @Suppress("DEPRECATION")
    private fun showDocumentPicker(token: Long, intent: Intent) {
        startDialog(token) {
            pickingDocuments = true
            startActivityForResult(intent, PICK_FILES)
        }
    }

    @Suppress("DEPRECATION")
    private fun showPhotoPicker(token: Long, limit: Int) {
        startDialog(token) {
            pickingDocuments = true
            XRackPhotoPicker.launch(this, PICK_FILES, limit)
        }
    }

    @Suppress("DEPRECATION")
    private fun showCamera(token: Long, directory: String) {
        startDialog(token) {
            val output = XRackCameraProvider.output(this, directory)
            cameraOutput = output
            val camera = Intent(MediaStore.ACTION_IMAGE_CAPTURE).putExtra(MediaStore.EXTRA_OUTPUT, output)
                .addFlags(CAMERA_GRANTS)
            camera.clipData = ClipData.newRawUri("photo", output)
            try { startActivityForResult(camera, TAKE_PHOTO) }
            catch (_: ActivityNotFoundException) { complete(token, -1, "No system camera app is available.") }
        }
    }

    @Suppress("DEPRECATION")
    private fun runtimePermissionStatus(permission: String): Int {
        val notifications = permission == "android.permission.POST_NOTIFICATIONS"
        if (notifications && Build.VERSION.SDK_INT < 33) return if (XRackNotifications.enabled(this)) 1 else 2
        val declared = packageManager.getPackageInfo(packageName, PackageManager.GET_PERMISSIONS).requestedPermissions
        if (declared == null || permission !in declared) return -1
        if (checkSelfPermission(permission) != PackageManager.PERMISSION_GRANTED) return 0
        return if (notifications && !XRackNotifications.enabled(this)) 2 else 1
    }

    private fun scheduleLocalNotification(id: String, title: String, body: String, route: String, delay: Long) {
        XRackNotifications.schedule(this, id, title, body, route, delay)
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
        cameraOutput?.let { revokeUriPermission(it, CAMERA_GRANTS) }
        cameraOutput = null
        shareCallback?.cancel()
        shareCallback = null
        return true
    }
}
