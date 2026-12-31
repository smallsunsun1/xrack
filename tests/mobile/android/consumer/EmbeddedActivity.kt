package dev.xrack.sdk.consumer

import android.Manifest
import android.app.Activity
import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.MediaStore
import android.text.InputType
import android.view.WindowInsets
import android.view.WindowManager
import android.view.MotionEvent
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import dev.xrack.platform.XRackSdk
import dev.xrack.platform.XRackAppLinks
import dev.xrack.platform.XRackAudioFocus
import dev.xrack.platform.XRackMediaPermissions
import dev.xrack.platform.XRackScreenOrientation
import dev.xrack.platform.XRackScreenOrientationController
import dev.xrack.platform.XRackScreenPrivacy
import dev.xrack.platform.XRackScreenPrivacyRequest
import dev.xrack.platform.XRackShareProvider
import dev.xrack.platform.XRackCredentialStore
import dev.xrack.platform.XRackDeviceAuthentication
import dev.xrack.platform.XRackDocumentPicker
import dev.xrack.platform.XRackLocalNotifications
import dev.xrack.platform.XRackNetworkMonitor
import dev.xrack.platform.XRackOpenedDocuments
import dev.xrack.platform.XRackContactPicker
import dev.xrack.platform.XRackBarcodeReader
import dev.xrack.platform.XRackDateTimePicker
import dev.xrack.platform.XRackCamera
import dev.xrack.platform.XRackCapturedVideo
import dev.xrack.platform.XRackPhotoLibrary
import dev.xrack.platform.XRackPhotoPicker
import dev.xrack.platform.XRackShareSheet
import dev.xrack.platform.XRackSystemBarContent
import dev.xrack.platform.XRackSystemBars
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackStateStore
import dev.xrack.platform.XRackStateWriteOutcome
import dev.xrack.platform.XRackStateWriter
import dev.xrack.platform.XRackStateWriteConflictException
import dev.xrack.platform.XRackHapticFeedback
import dev.xrack.platform.XRackValue
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal fun Activity.showAudioRouteFixture(view: XRackSurfaceView, testFocus: Boolean = false) {
    val disconnect = Button(this).apply {
        setAllCaps(false)
        text = "Simulate audio unplug"
        setOnClickListener {
            // Call the SDK's actual in-process receiver. Android reserves this broadcast for the system.
            val current = XRackAudioFocus::class.java.getDeclaredField("current").apply { isAccessible = true }
            val grant = checkNotNull(current.get(null)) { "No active XRack audio focus grant" }
            val noisy = grant.javaClass.getDeclaredField("noisy").apply { isAccessible = true }
            val receiver = noisy.get(grant) as BroadcastReceiver
            receiver.onReceive(this@showAudioRouteFixture, Intent(AudioManager.ACTION_AUDIO_BECOMING_NOISY))
        }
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
        addView(disconnect)
        if (testFocus) {
            addView(Button(this@showAudioRouteFixture).apply {
                setAllCaps(false)
                text = "Take audio focus"
                setOnClickListener {
                    val manager = checkNotNull(context.getSystemService(AudioManager::class.java))
                    val request = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
                        .setOnAudioFocusChangeListener { }
                        .build()
                    check(manager.requestAudioFocus(request) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED)
                    manager.abandonAudioFocusRequest(request)
                }
            })
        }
        addView(view, LinearLayout.LayoutParams(-1, 0, 1f))
    })
}

open class EmbeddedActivity : Activity() {
    private companion object {
        const val NOTIFICATION_PERMISSION = 617
        const val BARCODE_CAMERA_PERMISSION = 618
    }

    private val restoredProperties = arrayOf("draft", "save-count", "orders", "route-path", "route-arguments", "history-y")
    private val restorationKey = "dev.xrack.consumer.screen-state"
    private val restorationHomeLink = "xrack-sdk-restore://home"
    private var restoration = false
    private var workspace: String? = null
    private var xrack: XRackSurfaceView? = null
    private var networkMonitor: XRackNetworkMonitor? = null
    private var networkUpdates: Job? = null
    private var documentPanel: XRackSurfaceView? = null
    private var barcodeTask: Job? = null
    private var scheduleTask: Job? = null
    private var barcodeCameraPermission: ((Boolean) -> Unit)? = null
    private var contactPickerTask: Job? = null
    private var documentImport: Job? = null
    private var deviceAuthentication: Job? = null
    private val fileDragSources = mutableListOf<Intent>()
    private var mediaPickerTask: Job? = null
    private var selectedMedia: XRackOpenedDocuments? = null
    private var recordedVideo: XRackCapturedVideo? = null
    private var shareTask: Job? = null
    private var fileTask: Job? = null
    private var pickedDocuments: XRackOpenedDocuments? = null
    private var reminderPanel: XRackSurfaceView? = null
    private var reminderTask: Job? = null
    private var reminderSettingsUpdates: Job? = null
    private var credentialTask: Job? = null
    private var locationFixture: LocationFixture? = null
    private var motionFixture: MotionFixture? = null
    private var observedMediaPermission: Job? = null
    private var stateStoreTask: Job? = null
    private var stateWriter: XRackStateWriter? = null

    @Suppress("DEPRECATION")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val localization = intent.getBooleanExtra("xrack-locales", false)
        val fieldLibrary = intent.getBooleanExtra("xrack-field-library", false)
        val sound = intent.getBooleanExtra("xrack-sound-effect", false)
        val video = intent.getBooleanExtra("xrack-media-player", false)
        val authentication = intent.getBooleanExtra("xrack-authentication", false)
        val credentials = intent.getBooleanExtra("xrack-credentials", false)
        val location = intent.getBooleanExtra("xrack-location", false)
        val anchoredFileDrag = intent.getBooleanExtra("xrack-file-drag", false)
        val fileDrop = intent.getBooleanExtra("xrack-file-drop", false) || anchoredFileDrag
        val photoPicker = intent.getBooleanExtra("xrack-photo-picker", false)
        val videoPicker = intent.getBooleanExtra("xrack-video-picker", false)
        val contactPicker = intent.getBooleanExtra("xrack-contact-picker", false)
        val barcodeReader = intent.getBooleanExtra("xrack-barcode-reader", false)
        val nativeSchedule = intent.getBooleanExtra("xrack-native-schedule", false)
        val shareSheet = intent.getBooleanExtra("xrack-share-sheet", false)
        val documentPicker = intent.getBooleanExtra("xrack-document-picker", false)
        val activation = XRackLocalNotifications.activation(intent)
        val reminderDocumentUri = if (this is ReminderDocumentActivity) intent.data else null
        val reminders = this is ReminderDocumentActivity ||
            intent.getBooleanExtra("xrack-reminders", false) || activation != null
        val module = when {
            video -> prepareMediaFixture("video", "sync.mp4")
            sound -> prepareMediaFixture("sound", "click.wav")
            localization -> XRackSdk.prepareBundledUi(this)
            else -> File(cacheDir, when {
                fieldLibrary -> "library.mlir"
                credentials -> "credentials.mlir"
                location -> "location.mlir"
                reminders -> "local-notifications.mlir"
                documentPicker -> "document-picker.mlir"
                shareSheet -> "share-sheet.mlir"
                barcodeReader -> "barcode-reader.mlir"
                nativeSchedule -> "native-schedule.mlir"
                contactPicker -> "contact-picker.mlir"
                photoPicker -> "photo-picker.mlir"
                videoPicker -> "video-picker.mlir"
                fileDrop -> "file-drop.mlir"
                authentication -> "authentication.mlir"
                else -> "consumer.mlir"
            }).also { file ->
                assets.open(file.name).use { source ->
                    file.outputStream().use { output -> source.copyTo(output) }
                }
            }
        }
        val view = XRackSurfaceView(this)
        xrack = view
        if (fieldLibrary) {
            view.open(module, "Library")
            XRackSystemBars(content = XRackSystemBarContent.Dark).applyTo(window)
            setContentView(view)
            return
        }
        if (videoPicker) {
            view.open(module, "LibraryVideo")
            showVideoPicker(view)
            return
        }
        if (barcodeReader) {
            view.open(module, "BarcodeReaderDemo")
            showBarcodeReader(view)
            return
        }
        if (nativeSchedule) {
            view.open(module, "NativeSchedule")
            showNativeSchedule(view)
            return
        }
        if (contactPicker) {
            view.open(module, "ContactPickerDemo")
            showContactPicker(view)
            return
        }
        if (intent.getBooleanExtra("xrack-motion", false)) {
            view.open(module, "MotionConsumer")
            motionFixture = MotionFixture(this, view)
            setContentView(view)
            return
        }
        if (intent.getBooleanExtra("xrack-state-store", false)) {
            showStateStore(view, module)
            return
        }
        val haptics = intent.getBooleanExtra("xrack-haptics", false)
        val network = intent.getBooleanExtra("xrack-network", false)
        val documents = intent.getBooleanExtra("xrack-documents", false)
        val systemBars = intent.getBooleanExtra("xrack-system-bars", false)
        val screenOrientation = this is OrientationActivity
        val appearance = intent.getBooleanExtra("xrack-appearance", false)
        val nativeDialogs = intent.getBooleanExtra("xrack-native-dialogs", false)
        val framePacing = intent.getBooleanExtra("xrack-frame-pacing", false)
        val keyboard = intent.getBooleanExtra("xrack-keyboard", false)
        val keyboardForm = intent.getBooleanExtra("xrack-keyboard-form", false)
        val keyboardActions = intent.getBooleanExtra("xrack-keyboard-actions", false)
        val keyboardScroll = intent.getBooleanExtra("xrack-keyboard-scroll", false)
        val contentSizing = intent.getBooleanExtra("xrack-content-size", false)
        val autofillForm = intent.getBooleanExtra("xrack-autofill-form", false)
        val contactAutofill = intent.getBooleanExtra("xrack-contact-autofill", false)
        val privacyForm = intent.getBooleanExtra("xrack-screen-privacy", false)
        val permissionObservation = intent.getBooleanExtra("xrack-permission-observation", false)
        val gestures = intent.getBooleanExtra("xrack-gestures", false)
        val geometry = intent.getBooleanExtra("xrack-geometry", false)
        val textMenuOnly = intent.getBooleanExtra("xrack-edit-menu", false)
        val navigation = intent.getBooleanExtra("xrack-back", false)
        val opensRestorationHome = XRackAppLinks.incomingUrl(intent)?.toString() == restorationHomeLink
        restoration = this is RestorationActivity || intent.getBooleanExtra("xrack-restore", false)
        workspace = intent.getStringExtra("xrack-window")?.takeIf { it == "A" || it == "B" }
        if ((navigation || restoration) && Build.VERSION.SDK_INT >= 33) {
            view.installSystemBack(this, ::finishAfterTransition)
        }
        val padded = !geometry || intent.getBooleanExtra("xrack-geometry-padded", false)
        val hostHandlesKeyboard = geometry && intent.getBooleanExtra("xrack-geometry-keyboard-host", false)
        if (geometry) {
            if (Build.VERSION.SDK_INT >= 30) window.setDecorFitsSystemWindows(false)
            window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING)
        }
        val saved = if (restoration || workspace != null) savedInstanceState?.getByteArray(restorationKey) else null
        view.open(module, when {
            credentials -> "CredentialsDemo"
            location -> "LocationDemo"
            reminders -> "LocalNotificationsConsumer"
            documentPicker -> "DocumentPickerConsumer"
            shareSheet -> "ShareSheetConsumer"
            photoPicker -> "PhotoPickerConsumer"
            fileDrop -> "FileDropConsumer"
            authentication -> "DeviceLock"
            video -> "MobileVideo"
            sound -> "SoundDemo"
            localization -> "LocalizedConsumer"
            documents -> "DocumentConsumer"
            systemBars -> "SystemBarsConsumer"
            screenOrientation -> "OrientationConsumer"
            network -> "NetworkConsumer"
            haptics -> "HapticConsumer"
            appearance -> "AppearanceConsumer"
            nativeDialogs -> "NativeDialogConsumer"
            framePacing -> "FramePacingConsumer"
            keyboard -> "HardwareKeyboardConsumer"
            keyboardForm -> "KeyboardFormConsumer"
            keyboardActions -> "KeyboardActionsConsumer"
            keyboardScroll -> "KeyboardScrollConsumer"
            contentSizing -> "EmbeddedSizingConsumer"
            autofillForm -> "AutofillConsumer"
            contactAutofill -> "ContactAutofillConsumer"
            privacyForm -> "ScreenPrivacyConsumer"
            permissionObservation -> "PermissionObservationConsumer"
            workspace != null -> "WorkspaceConsumer"
            restoration -> "RestorationConsumer"
            navigation -> "BackConsumer"
            geometry -> "GeometryConsumer"
            gestures -> "GestureConsumer"
            textMenuOnly -> "TextMenuConsumer"
            else -> "Consumer"
        }, restoring = saved)
        if (navigation) view.setInt("page-transition", 240L)
        if (nativeDialogs) {
            val draft = File(cacheDir, "xrack-report-source.txt").apply { writeText("XRack export report 巡检") }
            view.setValue("export-source", XRackValue.String(draft.absolutePath))
            view.on("describe-paths") { values ->
                val paths = (values.single() as XRackValue.List).values.map { (it as XRackValue.String).value }
                XRackValue.String(paths.joinToString(" | ") { path ->
                    val file = File(path)
                    if (file.isDirectory) file.resolve("notes/field-note.txt").readText() else file.readText()
                })
            }
            setContentView(view)
            return
        }
        if (keyboardActions) {
            setContentView(view)
            return
        }
        if (keyboardForm) {
            showKeyboardForm(view)
            return
        }
        if (contentSizing) {
            view.sizeToContent = true
            setContentView(LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                setOnApplyWindowInsetsListener { layout, insets ->
                    if (Build.VERSION.SDK_INT >= 30) {
                        val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
                        layout.setPadding(bars.left, bars.top, bars.right, bars.bottom)
                    }
                    insets
                }
                addView(view, LinearLayout.LayoutParams(-2, -2))
                addView(TextView(context).apply { text = "Native sizing footer" })
            })
            return
        }
        if (keyboardScroll) {
            if (intent.hasExtra("xrack-parent-scroll")) {
                showParentScroll(view, intent.getBooleanExtra("xrack-parent-scroll", false))
            } else {
                setContentView(view)
            }
            return
        }
        if (video && intent.getBooleanExtra("xrack-audio-route-fixture", false)) {
            showAudioRouteFixture(view)
            return
        }
        if (autofillForm || contactAutofill) {
            view.showSoftInputOnFocus = false
            setContentView(view)
            return
        }
        if (privacyForm) {
            showScreenPrivacy(view)
            return
        }
        if (permissionObservation) {
            view.on("open-settings") {
                XRackAppLinks.openAppSettings(this@EmbeddedActivity)
                null
            }
            view.on("request-microphone") {
                requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), 618)
                null
            }
            setContentView(view)
            observedMediaPermission = MainScope().launch {
                XRackMediaPermissions.observe(this@EmbeddedActivity, XRackMediaPermissions.Permission.MICROPHONE)
                    .collect { value ->
                        val label = when (value) {
                            XRackMediaPermissions.Status.DENIED -> "Denied"
                            XRackMediaPermissions.Status.GRANTED -> "Granted"
                            XRackMediaPermissions.Status.NOT_DECLARED -> "Not declared"
                        }
                        view.setValue("microphone-status", XRackValue.String(label))
                    }
            }
            return
        }
        if (location) {
            locationFixture = LocationFixture(this, view)
            setContentView(view)
            return
        }
        if (credentials) {
            showCredentials(view)
            return
        }
        if (reminders) {
            showReminders(view, reminderDocumentUri)
            if (savedInstanceState == null) activation?.let { showReminderActivation(view, it) }
            return
        }
        if (documentPicker) {
            showDocumentPicker(view)
            return
        }
        if (shareSheet) {
            showShareSheet(view)
            return
        }
        if (photoPicker) {
            showPhotoPicker(view)
            return
        }
        if (fileDrop) {
            if (anchoredFileDrag) showAnchoredFileDrag(view) else showFileDrop(view)
            return
        }
        if (authentication) {
            view.on("lock") {
                view.setValue("unlocked", XRackValue.Bool(false))
                view.setValue("status", XRackValue.String("Locked"))
                null
            }
            view.on("verify") {
                if (deviceAuthentication?.isActive != true) {
                    view.setValue("busy", XRackValue.Bool(true))
                    view.setValue("status", XRackValue.String("Waiting for system verification"))
                    deviceAuthentication = MainScope().launch {
                        val status = try {
                            when (XRackDeviceAuthentication.authenticate(this@EmbeddedActivity, "Unlock the private note")) {
                                XRackDeviceAuthentication.Outcome.Authenticated -> {
                                    view.setValue("unlocked", XRackValue.Bool(true))
                                    "Verified"
                                }
                                XRackDeviceAuthentication.Outcome.Canceled -> "Verification canceled"
                                XRackDeviceAuthentication.Outcome.Unavailable -> "Set a device screen lock first"
                            }
                        } catch (error: CancellationException) {
                            throw error
                        } catch (error: RuntimeException) {
                            error.message ?: "Device verification failed"
                        }
                        view.setValue("busy", XRackValue.Bool(false))
                        view.setValue("status", XRackValue.String(status))
                    }
                }
                null
            }
            setContentView(view)
            return
        }
        if (framePacing) {
            view.setValue("frame-rate-control", XRackValue.Bool(true))
            view.on("update-frame-rate") { arguments ->
                (arguments.firstOrNull() as? XRackValue.Int)?.let { animationFrameRate = it.value.toInt() }
                null
            }
            view.setValue("observe-submissions", XRackValue.Bool(true))
            view.on("read-submissions") { XRackValue.Int(submittedFrameCount) }
            setContentView(view)
            return
        }
        if (sound || video) {
            setContentView(view)
            return
        }
        if (screenOrientation) {
            val orientations = XRackScreenOrientationController(this)
            view.on("orientation-policy") { arguments ->
                XRackScreenOrientation.entries.getOrNull((arguments[0] as XRackValue.Int).value.toInt())
                    ?.let(orientations::set)
                null
            }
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
            view.onRenderError = { error -> android.util.Log.e("XRackAppearance", "Cannot render the appearance fixture", error) }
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
            // A recreated Activity retains its original Intent. New links arrive in onNewIntent.
            if (savedInstanceState == null && opensRestorationHome) view.invoke("open-home-from-link")
            return
        }
        val compositionProbe = intent.getBooleanExtra("xrack-accessibility-ime", false)
        // This fixture drives the input connection directly with its own marked text.
        if (compositionProbe) view.showSoftInputOnFocus = false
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
                        val updates = InputConnection.CURSOR_UPDATE_IMMEDIATE or InputConnection.CURSOR_UPDATE_MONITOR
                        check(input.requestCursorUpdates(updates)) { "cursor subscription" }
                        check(!input.requestCursorUpdates(Int.MIN_VALUE)) { "unknown cursor mode" }
                        if (Build.VERSION.SDK_INT >= 33) {
                            check(input.requestCursorUpdates(updates, InputConnection.CURSOR_UPDATE_FILTER_INSERTION_MARKER))
                        }
                        val edits = view.getInt("text-edits")
                        check(input.setSelection(1, 4)) { "setSelection" }
                        check(input.getSelectedText(0).toString() == "b🚀") { "UTF-16 selection" }
                        check(input.beginBatchEdit())
                        check(input.setComposingText("拼🚀音", 1))
                        check(input.getTextBeforeCursor(10, 0).toString() == "a拼🚀音")
                        check(input.setSelection(4, 4)) { "prediction caret after emoji" }
                        check(input.getTextAfterCursor(10, 0).toString() == "音cd")
                        check(input.setComposingText("ni", 1)) { "first preedit" }
                        check(!input.endBatchEdit()) { "outer input batch is still active" }
                        check(input.setComposingText("nihao", 1)) { "second preedit" }
                        check(view.getInt("text-edits") == edits) { "preedit published a callback" }
                        if (compositionProbe) {
                            check(input.setComposingText("候選🚀", 1)) { "stage accessibility preedit" }
                            check(view.getInt("text-edits") == edits) { "preedit published a callback" }
                            view.setValue("requests-enabled", XRackValue.Bool(true))
                            view.on("resolve") {
                                check(getInt("text-edits") == edits + 1L) { "submit should observe one committed edit" }
                                getValue("draft")
                            }
                            "XRack composition pending"
                        } else {
                            check(input.commitText("你好", 1)) { "commitText" }
                            check(input.getTextBeforeCursor(8, 0).toString() == "a你好") { "caret before suffix" }
                            check(input.getTextAfterCursor(8, 0).toString() == "cd") { "retained suffix" }
                            check(view.getInt("text-edits") == edits + 1L) { "expected one edited callback" }
                            "XRack input method passed"
                        }
                    } finally {
                        input.closeConnection()
                        check(!input.requestCursorUpdates(InputConnection.CURSOR_UPDATE_IMMEDIATE))
                        check(!input.commitText("stale", 1)) { "closed input changed the editor" }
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
                        val bottom = if (hostHandlesKeyboard) {
                            maxOf(bars.bottom, insets.getInsets(WindowInsets.Type.ime()).bottom)
                        } else bars.bottom
                        layout.setPadding(inset + bars.left, inset + bars.top, inset + bars.right, inset + bottom)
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
            if (textMenuOnly) addView(clipboardProbe(view, status))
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

    private fun clipboardProbe(view: XRackSurfaceView, status: TextView) = Button(this).apply {
        setAllCaps(false)
        text = "Prepare formatted clipboard"
        var ready = false
        setOnClickListener {
            if (!ready) {
                val clip = ClipData.newHtmlText(
                    "XRack test", "North East", "<b>North</b> <a href=\"#east\">East</a>",
                )
                checkNotNull(getSystemService(ClipboardManager::class.java)).setPrimaryClip(clip)
                ready = true
                text = "Check pasted formatting"
            } else {
                val html = (view.getValue("rich-markup") as XRackValue.String).value
                val preserved = html.contains("<b>North</b>") && html.contains("href=\"#east\"")
                status.text = if (preserved) "Bold and link preserved" else "Missing pasted formatting"
            }
        }
    }

    private fun showScreenPrivacy(view: XRackSurfaceView) {
        var first: XRackScreenPrivacyRequest? = null
        var extra: XRackScreenPrivacyRequest? = null
        val flag = WindowManager.LayoutParams.FLAG_SECURE
        view.on("privacy-changed") { values ->
            if ((values.first() as XRackValue.Bool).value) {
                first = XRackScreenPrivacy.protect(window)
            } else {
                first?.close()
                first = null
            }
            null
        }
        val host = Button(this).apply {
            text = "Secure host window"
            setAllCaps(false)
            setOnClickListener {
                if (window.attributes.flags and flag == 0) {
                    window.addFlags(flag)
                    text = "Clear host window security"
                } else {
                    window.clearFlags(flag)
                    text = "Secure host window"
                }
            }
        }
        val nested = Button(this).apply {
            text = "Add privacy request"
            setAllCaps(false)
            setOnClickListener {
                val request = extra
                if (request == null) {
                    extra = XRackScreenPrivacy.protect(window)
                    text = "Remove privacy request"
                } else {
                    request.close()
                    extra = null
                    text = "Add privacy request"
                }
            }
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
            addView(host)
            addView(nested)
            addView(view, LinearLayout.LayoutParams(-1, 0, 1f))
        })
    }

    private suspend fun verifyWriteQueue(store: XRackStateStore) {
        val key = "verification/write-order"
        val writer = store.writer(key, intervalMillis = 60_000)
        try {
            val first = writer.stage(null)
            val bytes = byteArrayOf(3, 5)
            val latest = writer.stage(bytes)
            bytes.fill(0)
            writer.requestFlush()
            check(first.await() == XRackStateWriteOutcome.SUPERSEDED)
            check(latest.await() == XRackStateWriteOutcome.APPLIED)
            check(store.load(key)?.contentEquals(byteArrayOf(3, 5)) == true)
            val empty = writer.stage(byteArrayOf())
            writer.requestFlush()
            check(empty.await() == XRackStateWriteOutcome.APPLIED)
            check(store.load(key)?.isEmpty() == true)
            val removal = writer.stage(null)
            writer.close()
            check(removal.await() == XRackStateWriteOutcome.APPLIED)
            check(store.load(key) == null)
            check(runCatching { writer.stage(null) }.isFailure)
            val other = XRackStateStore(this)
            val emptyBytes = byteArrayOf()
            val changed = byteArrayOf(0, 42, -1)
            check(store.compareExchange(key, null, emptyBytes))
            check(!other.compareExchange(key, null, changed))
            check(other.compareExchange(key, emptyBytes, changed))
            check(!store.compareExchange(key, emptyBytes, null))
            check(store.load(key)?.contentEquals(changed) == true)
            check(store.compareExchange(key, changed, null))
            check(other.load(key) == null)
            check(runCatching { other.compareExchange("", null, changed) }.isFailure)
            val base = byteArrayOf(7)
            store.save(key, base)
            store.guardedWriter(key, base, 60_000).use { guarded ->
                base.fill(0)
                val obsolete = guarded.stage(null)
                val latest = guarded.stage(emptyBytes)
                guarded.requestFlush()
                check(obsolete.await() == XRackStateWriteOutcome.SUPERSEDED)
                check(latest.await() == XRackStateWriteOutcome.APPLIED)
                val next = guarded.stage(changed)
                guarded.requestFlush()
                check(next.await() == XRackStateWriteOutcome.APPLIED)
                other.remove(key)
                val stale = guarded.stage(byteArrayOf(9))
                guarded.requestFlush()
                check(runCatching { stale.await() }.exceptionOrNull() is XRackStateWriteConflictException)
                other.save(key, changed)
                check(runCatching { guarded.stage(null).await() }.exceptionOrNull() is XRackStateWriteConflictException)
                check(other.load(key)?.contentEquals(changed) == true)
            }
            store.remove(key)
        } finally {
            writer.close()
        }
    }

    private fun showStateStore(view: XRackSurfaceView, module: File) {
        XRackSystemBars().applyTo(window)
        val store = XRackStateStore(this)
        val key = "verification/preferences"
        val loading = TextView(this).apply { text = "Loading preferences" }
        setContentView(loading)
        stateStoreTask = MainScope().launch {
            try {
                if (intent.getBooleanExtra("xrack-state-store-reset", false)) {
                    verifyWriteQueue(store)
                    store.remove(key)
                }
                val state = store.load(key)
                view.open(module, "StoredSettingsConsumer", restoring = state)
                if (state != null) view.setValue("storage-status", XRackValue.String("Preferences restored"))
                // Keep the edit pending well past the lifecycle test's timeout.
                stateWriter = if (intent.getBooleanExtra("xrack-state-store-hold", false)) {
                    store.guardedWriter(key, state, intervalMillis = 60_000)
                } else {
                    store.guardedWriter(key, state)
                }
                // The device test starts a second editor from the same snapshot.
                if (intent.getBooleanExtra("xrack-state-store-peer", false)) {
                    val competing = XRackSurfaceView(this@EmbeddedActivity).use { peer ->
                        peer.open(module, "StoredSettingsConsumer", restoring = state)
                        peer.setInt("item-count", peer.getInt("item-count") + 1)
                        peer.setValue("theme-choice", XRackValue.String("light"))
                        peer.saveState("item-count", "theme-choice")
                    }
                    check(XRackStateStore(this@EmbeddedActivity).compareExchange(key, state, competing))
                }
                suspend fun reviewConflict() {
                    val latest = store.load(key)
                    XRackSurfaceView(this@EmbeddedActivity).use { peer ->
                        peer.open(module, "StoredSettingsConsumer", restoring = latest)
                        view.setValue("saved-count", peer.getValue("item-count"))
                        view.setValue("saved-theme", peer.getValue("theme-choice"))
                    }
                    val next = store.guardedWriter(key, latest)
                    stateWriter?.close()
                    stateWriter = next
                    view.setValue("saved-exists", XRackValue.Bool(latest != null))
                    view.setValue("storage-status", XRackValue.String("Preferences changed elsewhere"))
                    view.setValue("conflict", XRackValue.Bool(true))
                }
                fun queue(snapshot: ByteArray?, success: String) {
                    val writer = stateWriter ?: return
                    stateStoreTask?.cancel()
                    val receipt = writer.stage(snapshot)
                    view.setValue("writing", XRackValue.Bool(true))
                    view.setValue("storage-status", XRackValue.String("Updating preferences"))
                    stateStoreTask = MainScope().launch {
                        try {
                            try {
                                if (receipt.await() == XRackStateWriteOutcome.APPLIED) {
                                    view.setValue("conflict", XRackValue.Bool(false))
                                    view.setValue("storage-status", XRackValue.String(success))
                                }
                            } catch (_: XRackStateWriteConflictException) {
                                reviewConflict()
                            }
                        } catch (error: CancellationException) {
                            throw error
                        } catch (error: Exception) {
                            view.setValue("storage-status", XRackValue.String("Update failed: ${error.message}"))
                        }
                        view.setValue("writing", XRackValue.Bool(false))
                    }
                }
                view.on("save-preferences") {
                    queue(view.saveState("item-count", "theme-choice"), "Preferences saved")
                    null
                }
                view.on("clear-preferences") {
                    queue(null, "Preferences cleared")
                    null
                }
                setContentView(view)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                loading.text = "Load failed: ${error.message}"
            }
        }
    }

    private fun showParentScroll(view: XRackSurfaceView, allowParentScroll: Boolean) {
        view.allowParentScrollInterception = allowParentScroll
        val density = resources.displayMetrics.density
        val status = TextView(this).apply { text = "Native parent at start" }
        val content = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(view, LinearLayout.LayoutParams(-1, (620 * density).toInt()))
            addView(TextView(context).apply { text = "Native footer" },
                LinearLayout.LayoutParams(-1, (540 * density).toInt()))
        }
        val scroll = ScrollView(this).apply {
            addView(content)
            setOnScrollChangeListener { _, _, y, _, previousY ->
                if ((y > 0) != (previousY > 0)) {
                    status.text = if (y > 0) "Native parent moved" else "Native parent at start"
                }
            }
        }
        setContentView(LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(status)
            addView(scroll, LinearLayout.LayoutParams(-1, 0, 1f))
        })
    }

    private fun showKeyboardForm(view: XRackSurfaceView) {
        view.showSoftInputOnFocus = false
        val status = TextView(this)
        val probe = Button(this).apply {
            setAllCaps(false)
            text = "Probe form actions"
            setOnClickListener {
                status.text = try {
                    val nameInfo = EditorInfo()
                    val name = checkNotNull(view.onCreateInputConnection(nameInfo)) { "missing name connection" }
                    try {
                        check(nameInfo.imeOptions and EditorInfo.IME_MASK_ACTION == EditorInfo.IME_ACTION_NEXT)
                        check(nameInfo.inputType and InputType.TYPE_TEXT_FLAG_CAP_WORDS != 0)
                        check(nameInfo.inputType and InputType.TYPE_TEXT_FLAG_AUTO_CORRECT != 0)
                        check(!name.performEditorAction(EditorInfo.IME_ACTION_NEXT)) { "accepted an empty name" }
                        check(view.getValue("submissions") == XRackValue.String("none"))
                        check(name.setComposingText("Me", 1)) { "could not begin preedit" }
                        view.setValue("identifier-mode", XRackValue.Bool(true))
                        check(name.setComposingText("Mei", 1)) { "keyboard settings retired active preedit" }
                        val during = EditorInfo()
                        checkNotNull(view.onCreateInputConnection(during)).closeConnection()
                        check(during.inputType == nameInfo.inputType) { "keyboard settings changed during preedit" }
                        check(name.commitText("Mei", 1)) { "name edit was rejected" }
                        check(!name.commitText("stale", 1)) { "retired name connection wrote again" }
                        check(!name.requestCursorUpdates(InputConnection.CURSOR_UPDATE_MONITOR))
                        val after = EditorInfo()
                        val updated = checkNotNull(view.onCreateInputConnection(after))
                        try {
                            check(after.inputType and InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS != 0)
                            check(after.inputType and InputType.TYPE_TEXT_FLAG_AUTO_CORRECT == 0)
                            check(updated.performEditorAction(EditorInfo.IME_ACTION_NEXT)) { "Next was rejected" }
                        } finally {
                            updated.closeConnection()
                        }
                        check(view.getValue("submissions") == XRackValue.String("Mei"))
                        val phoneInfo = EditorInfo()
                        val phone = checkNotNull(view.onCreateInputConnection(phoneInfo)) { "missing phone connection" }
                        try {
                            check(phoneInfo.imeOptions and EditorInfo.IME_MASK_ACTION == EditorInfo.IME_ACTION_DONE)
                            check(phone.performEditorAction(EditorInfo.IME_ACTION_DONE)) { "Done was rejected" }
                            check(view.getValue("submissions") == XRackValue.String("Mei / 123"))
                            check(view.onCreateInputConnection(EditorInfo()) == null) { "Done retained the editor" }
                        } finally {
                            phone.closeConnection()
                        }
                    } finally {
                        name.closeConnection()
                    }
                    "XRack form actions passed"
                } catch (error: IllegalStateException) {
                    "XRack form actions failed: ${error.message}"
                }
            }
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
            addView(probe)
            addView(status)
            addView(view, LinearLayout.LayoutParams(-1, 0, 1f))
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

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (restoration && XRackAppLinks.incomingUrl(intent)?.toString() == restorationHomeLink) {
            xrack?.invoke("open-home-from-link")
            return
        }
        XRackLocalNotifications.activation(intent)?.let { activation ->
            reminderPanel?.let { view -> showReminderActivation(view, activation) }
            return
        }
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
                    (listOfNotNull(batch.sharedText) + batch.files.map { it.readText().trim() }).joinToString(" | ")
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

    override fun onResume() {
        super.onResume()
        locationFixture?.resume()
        motionFixture?.resume()
    }

    override fun onPause() {
        stateWriter?.requestFlush()
        locationFixture?.pause()
        motionFixture?.pause()
        super.onPause()
    }

    override fun onDestroy() {
        barcodeTask?.cancel()
        scheduleTask?.cancel()
        contactPickerTask?.cancel()
        stateStoreTask?.cancel()
        stateWriter?.close()
        stateWriter = null
        observedMediaPermission?.cancel()
        locationFixture?.close()
        locationFixture = null
        motionFixture?.close()
        motionFixture = null
        credentialTask?.cancel()
        reminderTask?.cancel()
        reminderSettingsUpdates?.cancel()
        reminderPanel = null
        fileTask?.cancel()
        pickedDocuments?.close()
        shareTask?.cancel()
        mediaPickerTask?.cancel()
        selectedMedia?.close()
        recordedVideo?.close()
        fileDragSources.forEach { XRackShareProvider.discard(this, it) }
        deviceAuthentication?.cancel()
        documentImport?.cancel()
        stopNetwork()
        xrack?.onBackAvailabilityChanged = null
        xrack?.close()
        xrack = null
        super.onDestroy()
    }

    @Suppress("DEPRECATION")
    override fun onRequestPermissionsResult(
        requestCode: Int, permissions: Array<out String>, grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == NOTIFICATION_PERMISSION) reminderPanel?.let(::updateReminderAuthorization)
        if (requestCode == LocationFixture.PERMISSION) locationFixture?.reportAuthorization()
        if (requestCode == BARCODE_CAMERA_PERMISSION) {
            val reply = barcodeCameraPermission
            barcodeCameraPermission = null
            reply?.invoke(grantResults.firstOrNull() == android.content.pm.PackageManager.PERMISSION_GRANTED)
        }
    }

    private fun updateReminderAuthorization(view: XRackSurfaceView) {
        val settings = XRackLocalNotifications.settings(this)
        showReminderSettings(view, settings)
        val status = when {
            !settings.appEnabled -> "Permission required"
            !settings.remindersEnabled -> "Reminder channel is blocked"
            else -> "Reminders enabled"
        }
        view.setValue("status", XRackValue.String(status))
    }

    private fun showReminderSettings(view: XRackSurfaceView, settings: XRackLocalNotifications.Settings) {
        val app = if (settings.appEnabled) "Application notifications on" else "Application notifications off"
        val channel = when (settings.reminderChannel) {
            XRackLocalNotifications.ReminderChannel.NOT_CREATED -> "not created"
            XRackLocalNotifications.ReminderChannel.ENABLED -> "enabled"
            XRackLocalNotifications.ReminderChannel.BLOCKED -> "blocked"
        }
        view.setValue("authorized", XRackValue.Bool(settings.remindersEnabled))
        view.setValue("settings-detail", XRackValue.String("$app · Reminder channel $channel"))
    }

    private fun showReminderActivation(view: XRackSurfaceView, activation: XRackLocalNotifications.Activation) {
        view.setValue("activation", XRackValue.String("Opened ${activation.id}: ${activation.route}"))
    }

    private fun showCredentials(view: XRackSurfaceView) {
        val store = XRackCredentialStore(this)
        val name = "sample-session"
        val sample = ByteArray(0)
        val replacement = byteArrayOf(0x79, 0, -2)
        val actions = mapOf<String, suspend () -> String>(
            "save-sample" to {
                store.write(name, sample)
                "Sample saved"
            },
            "replace-sample" to {
                store.write(name, replacement)
                "Replacement saved"
            },
            "read-credential" to {
                val value = store.read(name)
                when {
                    value == null -> "No credential saved"
                    value.contentEquals(sample) -> "Sample credential found"
                    value.contentEquals(replacement) -> "Replacement credential found"
                    else -> "Stored credential differs from the sample"
                }
            },
            "remove-credential" to {
                store.remove(name)
                "Credential removed"
            },
        )
        for ((callback, operation) in actions) {
            view.on(callback) {
                if (credentialTask?.isActive != true) {
                    view.setValue("busy", XRackValue.Bool(true))
                    credentialTask = MainScope().launch {
                        try {
                            view.setValue("status", XRackValue.String(operation()))
                        } catch (error: CancellationException) {
                            throw error
                        } catch (error: Exception) {
                            view.setValue("status", XRackValue.String(error.message ?: "Credential operation failed"))
                        } finally {
                            if (!isDestroyed) view.setValue("busy", XRackValue.Bool(false))
                        }
                    }
                }
                null
            }
        }
        setContentView(view)
    }

    private fun showReminders(view: XRackSurfaceView, documentUri: Uri?) {
        val activity = this
        reminderPanel = view
        updateReminderAuthorization(view)
        reminderSettingsUpdates = MainScope().launch {
            XRackLocalNotifications.observeSettings(activity).collect { showReminderSettings(view, it) }
        }
        view.on("open-notification-settings") {
            XRackLocalNotifications.openSettings(activity)
            null
        }
        view.on("authorize") {
            val settings = XRackLocalNotifications.settings(activity)
            if (Build.VERSION.SDK_INT >= 33 && !settings.appEnabled) {
                activity.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), NOTIFICATION_PERMISSION)
            } else if (!settings.remindersEnabled) {
                XRackLocalNotifications.openSettings(activity)
            }
            null
        }
        fun submit(status: String, operation: suspend () -> Unit) {
            if (reminderTask?.isActive == true) return
            reminderTask = MainScope().launch {
                val result = try {
                    operation()
                    status
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Exception) {
                    error.message ?: "Reminder failed"
                }
                showReminderSettings(view, XRackLocalNotifications.settings(activity))
                view.setValue("status", XRackValue.String(result))
            }
        }
        view.on("schedule-reminder") {
            submit("Reminder scheduled") {
                XRackLocalNotifications.scheduleWithActions(activity, XRackLocalNotifications.Request(
                    "field-trip", "XRack field trip", "Review the itinerary", "itinerary/42", delayMillis = 1_000,
                ), listOf(
                    XRackLocalNotifications.Action("Review details", "itinerary/42/details"),
                    XRackLocalNotifications.Action("Open map", "itinerary/42/map"),
                ), documentUri)
            }
            null
        }
        view.on("schedule-cancelable") {
            submit("Cancelable reminder scheduled") {
                XRackLocalNotifications.schedule(activity, XRackLocalNotifications.Request(
                    "discard", "XRack canceled reminder", "This reminder will be canceled", delayMillis = 60_000,
                ), documentUri)
            }
            null
        }
        view.on("cancel-reminder") {
            submit("Reminder canceled") { XRackLocalNotifications.cancel(activity, "discard") }
            null
        }
        if (documentUri == null) {
            setContentView(view)
        } else {
            setContentView(LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                setOnApplyWindowInsetsListener { layout, insets ->
                    if (Build.VERSION.SDK_INT >= 30) {
                        val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
                        layout.setPadding(bars.left, bars.top, bars.right, bars.bottom)
                    }
                    insets
                }
                addView(TextView(this@EmbeddedActivity).apply {
                    text = "Reminder document ${documentUri.lastPathSegment}"
                })
                addView(view, LinearLayout.LayoutParams(-1, 0, 1f))
            })
        }
    }

    private fun showDocumentPicker(view: XRackSurfaceView) {
        fun status(text: String) { view.setValue("document-status", XRackValue.String(text)) }
        fun runPicker(operation: suspend () -> Unit) {
            if (fileTask?.isActive == true) return
            view.setValue("busy", XRackValue.Bool(true))
            fileTask = MainScope().launch {
                try {
                    operation()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Exception) {
                    status(error.message ?: "Document operation failed")
                } finally {
                    if (!isDestroyed) view.setValue("busy", XRackValue.Bool(false))
                }
            }
        }
        view.on("open-document") {
            runPicker {
                val batch = XRackDocumentPicker.pickFiles(this@EmbeddedActivity, listOf("text/plain"), maxTotalBytes = 16_384)
                if (batch == null) {
                    status("Open canceled")
                } else {
                    var kept = false
                    try {
                        val text = withContext(Dispatchers.IO) { batch.files.single().readText() }
                        view.setValue("contents", XRackValue.String(text))
                        view.setValue("has-document", XRackValue.Bool(true))
                        pickedDocuments?.close()
                        pickedDocuments = batch
                        kept = true
                        status("Document imported")
                    } finally {
                        if (!kept) batch.close()
                    }
                }
            }
            null
        }
        view.on("save-document") {
            val original = pickedDocuments?.files?.singleOrNull() ?: return@on null
            runPicker {
                val snapshot = withContext(Dispatchers.IO) {
                    File(cacheDir, "copy-${original.name}").apply { original.copyTo(this, overwrite = true) }
                }
                try {
                    status(if (XRackDocumentPicker.exportFile(this@EmbeddedActivity, snapshot)) "Document exported" else "Save canceled")
                } finally {
                    snapshot.delete()
                }
            }
            null
        }
        setContentView(view)
    }

    private fun showShareSheet(view: XRackSurfaceView) {
        fun status(text: String) { view.setValue("share-status", XRackValue.String(text)) }
        fun share(budget: Long?) {
            if (shareTask?.isActive == true) return
            view.setValue("busy", XRackValue.Bool(true))
            status("Sharing")
            shareTask = MainScope().launch {
                try {
                    val confirmed = if (budget == null) {
                        XRackShareSheet.shareText(this@EmbeddedActivity, "XRack share note")
                    } else {
                        val files = withContext(Dispatchers.IO) {
                            listOf(File(cacheDir, "report.txt").apply { writeText("Inspection passed") },
                                File(cacheDir, "audit.txt").apply { writeText("Checklist saved") })
                        }
                        XRackShareSheet.shareFiles(this@EmbeddedActivity, files, budget)
                    }
                    status(if (confirmed) "Share confirmed" else "Share canceled")
                } catch (error: CancellationException) {
                    throw error
                } catch (_: Exception) {
                    status("Share failed")
                } finally {
                    if (!isDestroyed) view.setValue("busy", XRackValue.Bool(false))
                }
            }
        }
        view.on("share-text") { share(null); null }
        view.on("share-files") { share(64L * 1024 * 1024); null }
        view.on("share-small-budget") { share(1); null }
        setContentView(view)
    }

    private fun showNativeSchedule(view: XRackSurfaceView) {
        fun pick(date: Boolean) {
            if (scheduleTask?.isActive == true) return
            view.setValue("busy", XRackValue.Bool(true))
            scheduleTask = MainScope().launch {
                try {
                    val accepted = if (date) {
                        val initial = (view.getValue("selected-date") as XRackValue.Date).value
                        val selected = XRackDateTimePicker.pickDate(
                            this@EmbeddedActivity, initial,
                            java.time.LocalDate.of(2028, 2, 27), java.time.LocalDate.of(2028, 3, 2),
                        )
                        if (selected != null) view.setValue("selected-date", XRackValue.Date(selected))
                        selected != null
                    } else {
                        val initial = (view.getValue("selected-time") as XRackValue.Time).value
                        val selected = XRackDateTimePicker.pickTime(
                            this@EmbeddedActivity, initial,
                            java.time.LocalTime.of(14, 0, 45), java.time.LocalTime.of(15, 0, 10),
                        )
                        if (selected != null) view.setValue("selected-time", XRackValue.Time(selected))
                        selected != null
                    }
                    val status = if (!accepted) "Selection canceled" else if (date) "Date selected" else "Time selected"
                    view.setValue("status", XRackValue.String(status))
                } catch (failure: CancellationException) {
                    throw failure
                } catch (failure: Exception) {
                    view.setValue("status", XRackValue.String(failure.message ?: "The picker failed"))
                } finally {
                    if (!isDestroyed) view.setValue("busy", XRackValue.Bool(false))
                }
            }
        }
        view.on("choose-date") { pick(true); null }
        view.on("choose-time") { pick(false); null }
        setContentView(view)
    }

    private fun showBarcodeReader(view: XRackSurfaceView) {
        fun fixture(name: String): File = File(cacheDir, name).also { file ->
            assets.open(name).use { input -> file.outputStream().use { input.copyTo(it) } }
        }
        val sample = fixture("barcode-codes.png")
        val blank = fixture("barcode-blank.png")
        fun status(message: String) = view.setValue("status", XRackValue.String(message))
        fun run(task: suspend () -> List<XRackBarcodeReader.Barcode>?, emptyStatus: String = "Selection canceled") {
            if (barcodeTask?.isActive == true) return
            view.setValue("busy", XRackValue.Bool(true))
            barcodeTask = MainScope().launch {
                try {
                    val codes = task()
                    if (codes == null) {
                        status(emptyStatus)
                    } else {
                        status(if (codes.isEmpty()) "No barcodes found" else "Barcodes decoded")
                        view.setValue("contents", XRackValue.String(codes.joinToString(" | ") {
                            "${it.format.value}: ${it.text}"
                        }))
                    }
                } catch (canceled: CancellationException) {
                    throw canceled
                } catch (failure: Exception) {
                    status(failure.message ?: "Barcode decoding failed")
                } finally {
                    if (!isDestroyed) view.setValue("busy", XRackValue.Bool(false))
                }
            }
        }
        fun withCamera(task: suspend () -> List<XRackBarcodeReader.Barcode>?) {
            if (barcodeTask?.isActive == true || barcodeCameraPermission != null) return
            val camera = XRackMediaPermissions.Permission.CAMERA
            if (XRackMediaPermissions.status(this, camera) == XRackMediaPermissions.Status.GRANTED) {
                run(task)
                return
            }
            view.setValue("busy", XRackValue.Bool(true))
            barcodeCameraPermission = { granted ->
                if (!isDestroyed) {
                    view.setValue("busy", XRackValue.Bool(false))
                    if (granted) run(task) else status("Camera access is unavailable.")
                }
            }
            requestPermissions(arrayOf(camera.manifestPermission), BARCODE_CAMERA_PERMISSION)
        }
        view.on("scan-live") {
            withCamera { XRackBarcodeReader.scan(this@EmbeddedActivity)?.let(::listOf) }
            null
        }
        view.on("take-photo") {
            withCamera { XRackCamera.capturePhoto(this@EmbeddedActivity)?.use { XRackBarcodeReader.decodeImage(it.file) } }
            null
        }
        view.on("choose-photo") {
            run(task = {
                XRackPhotoPicker.pickImages(this@EmbeddedActivity)?.use {
                    XRackBarcodeReader.decodeImage(it.files.first())
                }
            })
            null
        }
        view.on("scan-sample") { run(task = { XRackBarcodeReader.decodeImage(sample) }); null }
        view.on("scan-blank") { run(task = { XRackBarcodeReader.decodeImage(blank) }); null }
        view.on("save-sample") {
            run(task = { XRackPhotoLibrary.saveImage(this@EmbeddedActivity, sample); null }, emptyStatus = "Sample saved")
            null
        }
        setContentView(view)
    }

    private fun showContactPicker(view: XRackSurfaceView) {
        fun pick(field: XRackContactPicker.Field) {
            if (contactPickerTask?.isActive == true) return
            view.setValue("busy", XRackValue.Bool(true))
            contactPickerTask = MainScope().launch {
                try {
                    val selected = XRackContactPicker.pick(this@EmbeddedActivity, field)
                    if (selected == null) {
                        view.setValue("status", XRackValue.String("Selection canceled"))
                    } else {
                        view.setValue("status", XRackValue.String("Contact selected"))
                        view.setValue("contact-name", XRackValue.String(selected.name))
                        val property = if (field == XRackContactPicker.Field.Phone) "phone" else "email-address"
                        view.setValue(property, XRackValue.String(selected.value))
                    }
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Exception) {
                    view.setValue("status", XRackValue.String(error.message ?: "Contact selection failed"))
                } finally {
                    if (!isDestroyed) view.setValue("busy", XRackValue.Bool(false))
                }
            }
        }
        view.on("pick-phone") { pick(XRackContactPicker.Field.Phone); null }
        view.on("pick-email") { pick(XRackContactPicker.Field.Email); null }
        setContentView(view)
    }

    private fun showVideoPicker(view: XRackSurfaceView) {
        val limitKey = "xrack-video-byte-limit"
        view.on("choose-video") {
            if (mediaPickerTask?.isActive != true) {
                view.setValue("picking", XRackValue.Bool(true))
                view.setValue("selection-status", XRackValue.String("Choosing a video"))
                mediaPickerTask = MainScope().launch {
                    var pending: XRackOpenedDocuments? = null
                    try {
                        val picked = if (intent.hasExtra(limitKey)) {
                            XRackPhotoPicker.pickVideos(this@EmbeddedActivity, maxTotalBytes = intent.getLongExtra(limitKey, 0L))
                        } else {
                            XRackPhotoPicker.pickVideos(this@EmbeddedActivity)
                        }
                        pending = picked
                        val file = picked?.files?.singleOrNull()
                        if (file != null) {
                            view.setValue("video-source", XRackValue.String(file.absolutePath))
                            selectedMedia?.close()
                            selectedMedia = picked
                            recordedVideo?.close()
                            recordedVideo = null
                            pending = null
                            view.setValue("selection-status", XRackValue.String("Video selected"))
                        } else {
                            view.setValue("selection-status", XRackValue.String("Selection canceled"))
                        }
                    } catch (error: CancellationException) {
                        throw error
                    } catch (_: Exception) {
                        view.setValue("selection-status", XRackValue.String("Video import failed"))
                    } finally {
                        pending?.close()
                        if (!isDestroyed) view.setValue("picking", XRackValue.Bool(false))
                    }
                }
            }
            null
        }
        view.on("record-video") {
            if (mediaPickerTask?.isActive != true) {
                view.setValue("picking", XRackValue.Bool(true))
                view.setValue("selection-status", XRackValue.String("Opening the camera"))
                mediaPickerTask = MainScope().launch {
                    try {
                        val video = XRackCamera.recordVideo(this@EmbeddedActivity)
                        if (video == null) {
                            view.setValue("selection-status", XRackValue.String("Recording canceled"))
                        } else {
                            view.setValue("video-source", XRackValue.String(video.file.absolutePath))
                            recordedVideo?.close()
                            recordedVideo = video
                            selectedMedia?.close()
                            selectedMedia = null
                            view.setValue("selection-status", XRackValue.String("Video recorded"))
                        }
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Exception) {
                        view.setValue("selection-status", XRackValue.String(error.message ?: "Video recording failed"))
                    } finally {
                        if (!isDestroyed) view.setValue("picking", XRackValue.Bool(false))
                    }
                }
            }
            null
        }
        view.on("save-video") {
            val file = recordedVideo?.file ?: selectedMedia?.files?.singleOrNull()
            if (file != null && mediaPickerTask?.isActive != true) {
                view.setValue("saving", XRackValue.Bool(true))
                view.setValue("selection-status", XRackValue.String("Saving a copy"))
                mediaPickerTask = MainScope().launch {
                    try {
                        XRackPhotoLibrary.saveVideo(this@EmbeddedActivity, file)
                        view.setValue("selection-status", XRackValue.String("Video saved to Photos"))
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Exception) {
                        view.setValue("selection-status", XRackValue.String(error.message ?: "Video could not be saved"))
                    } finally {
                        if (!isDestroyed) view.setValue("saving", XRackValue.Bool(false))
                    }
                }
            }
            null
        }
        setContentView(view)
        if (intent.getBooleanExtra("xrack-seed-video", false) && Build.VERSION.SDK_INT >= 29) {
            view.setValue("picking", XRackValue.Bool(true))
            mediaPickerTask = MainScope().launch {
                try {
                    seedTestVideo()
                    view.setValue("selection-status", XRackValue.String("Test video ready"))
                } catch (error: CancellationException) {
                    throw error
                } catch (_: Exception) {
                    view.setValue("selection-status", XRackValue.String("Test video unavailable"))
                } finally {
                    if (!isDestroyed) view.setValue("picking", XRackValue.Bool(false))
                }
            }
        }
    }

    private suspend fun seedTestVideo() {
        val file = withContext(Dispatchers.IO) {
            File.createTempFile("xrack-picker-", ".mov", cacheDir)
        }
        try {
            withContext(Dispatchers.IO) {
                assets.open("video-picker/hevc-hlg.mov").use { source ->
                    file.outputStream().use { output -> source.copyTo(output) }
                }
            }
            XRackPhotoLibrary.saveVideo(this, file, "xrack-picker-test.mov")
        } finally {
            file.delete()
        }
    }

    private fun showPhotoPicker(view: XRackSurfaceView) {
        fun status(text: String) { view.setValue("photo-status", XRackValue.String(text)) }
        fun busy(value: Boolean) { view.setValue("busy", XRackValue.Bool(value)) }
        fun choose(maxTotalBytes: Long) {
            if (mediaPickerTask?.isActive == true) return
            busy(true)
            status("Picking photos")
            mediaPickerTask = MainScope().launch {
                var pending: XRackOpenedDocuments? = null
                try {
                    val batch = XRackPhotoPicker.pickImages(this@EmbeddedActivity, 2, maxTotalBytes)
                    if (batch == null) {
                        status("Photo selection canceled")
                        return@launch
                    }
                    pending = batch
                    val sizes = withContext(Dispatchers.IO) {
                        batch.files.joinToString(" | ") { file ->
                            val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                            BitmapFactory.decodeFile(file.absolutePath, options)
                            check(options.outWidth > 0 && options.outHeight > 0) { "The copied photo could not be decoded." }
                            "${options.outWidth}x${options.outHeight}"
                        }
                    }
                    view.setValue("photo-sizes", XRackValue.String(sizes))
                    selectedMedia?.close()
                    selectedMedia = batch
                    pending = null
                    status("Imported ${batch.files.size} photos")
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Exception) {
                    status("Photo import failed")
                } finally {
                    pending?.close()
                    if (!isDestroyed) busy(false)
                }
            }
        }
        view.on("pick-photos") { choose(64L * 1024 * 1024); null }
        view.on("pick-small-budget") { choose(1); null }
        setContentView(view)
        if (intent.getBooleanExtra("xrack-seed-photos", false) && Build.VERSION.SDK_INT >= 29) {
            busy(true)
            mediaPickerTask = MainScope().launch {
                try {
                    withContext(Dispatchers.IO) { seedTestPhotos() }
                    status("Test photos ready")
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Exception) {
                    status("Test photos unavailable")
                } finally {
                    if (!isDestroyed) busy(false)
                }
            }
        }
    }

    private fun seedTestPhotos() {
        val fixtures = listOf(Triple("xrack-sdk-red.png", 48, 0xffff0000.toInt()),
            Triple("xrack-sdk-blue.png", 64, 0xff0000ff.toInt()))
        fixtures.forEachIndexed { index, (name, width, color) ->
            val collection = MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
            val directory = "Pictures/XRack SDK Tests/"
            contentResolver.delete(collection,
                "${MediaStore.Images.Media.RELATIVE_PATH}=? AND ${MediaStore.Images.Media.DISPLAY_NAME}=?",
                arrayOf(directory, name))
            val metadata = ContentValues().apply {
                put(MediaStore.Images.Media.DISPLAY_NAME, name)
                put(MediaStore.Images.Media.MIME_TYPE, "image/png")
                put(MediaStore.Images.Media.RELATIVE_PATH, directory)
                put(MediaStore.Images.Media.DATE_TAKEN, 1_955_174_400_000L + index * 86_400_000L)
                put(MediaStore.Images.Media.IS_PENDING, 1)
            }
            val uri = checkNotNull(contentResolver.insert(collection, metadata))
            try {
                val bitmap = Bitmap.createBitmap(width, 48, Bitmap.Config.ARGB_8888)
                try {
                    bitmap.eraseColor(color)
                    checkNotNull(contentResolver.openOutputStream(uri)).use { stream ->
                        check(bitmap.compress(Bitmap.CompressFormat.PNG, 100, stream))
                    }
                } finally {
                    bitmap.recycle()
                }
                contentResolver.update(uri, ContentValues().apply {
                    put(MediaStore.Images.Media.IS_PENDING, 0)
                }, null, null)
            } catch (failure: Exception) {
                contentResolver.delete(uri, null, null)
                throw failure
            }
        }
    }

    private fun showAnchoredFileDrag(view: XRackSurfaceView) {
        view.setValue("show-drag-source", XRackValue.Bool(true))
        view.on("imported") { values ->
            val paths = (values.single() as XRackValue.List).values.map { (it as XRackValue.String).value }
            view.setValue("contents", XRackValue.String(paths.joinToString(" | ") { path ->
                val file = File(path)
                "${file.name}: ${file.readText()}"
            }))
            null
        }
        setContentView(FrameLayout(this).apply { addView(view, FrameLayout.LayoutParams(-1, -1)) })
        val paths = listOf("巡检.TXT" to "first", "next.md" to "second").map { (name, contents) ->
            File(cacheDir, name).apply { writeText(contents) }
        }
        val source = view.attachFileDrag("file-drag-handle", paths)
        fileTask = MainScope().launch {
            try {
                source.awaitReady()
                view.setValue("drag-ready", XRackValue.Bool(true))
            } catch (canceled: CancellationException) {
                throw canceled
            } catch (failure: Exception) {
                view.setValue("contents", XRackValue.String(failure.message.orEmpty()))
            }
        }
    }

    @Suppress("DEPRECATION")
    private fun showFileDrop(view: XRackSurfaceView) {
        view.on("imported") { values ->
            val paths = (values.single() as XRackValue.List).values.map { (it as XRackValue.String).value }
            val summary = paths.joinToString(" | ") { path ->
                val file = File(path)
                "${file.name}: ${file.readText()}"
            }
            view.setValue("contents", XRackValue.String(summary))
            null
        }
        fun source(label: String, files: List<Pair<String, String>>): TextView {
            val paths = files.map { (name, contents) ->
                File(cacheDir, name).apply { writeText(contents) }.absolutePath
            }
            val payload = XRackShareProvider.prepare(this, paths.toTypedArray())
            fileDragSources += payload
            return TextView(this).apply {
                text = label
                textSize = 18f
                setPadding(24, 18, 24, 18)
                setOnTouchListener { source, event ->
                    event.actionMasked == MotionEvent.ACTION_DOWN && source.startDragAndDrop(
                        payload.clipData, View.DragShadowBuilder(source), null,
                        View.DRAG_FLAG_GLOBAL or View.DRAG_FLAG_GLOBAL_URI_READ,
                    )
                }
            }
        }
        setContentView(LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setOnApplyWindowInsetsListener { parent, insets ->
                val top = if (Build.VERSION.SDK_INT >= 30) {
                    insets.getInsets(WindowInsets.Type.systemBars()).top
                } else insets.systemWindowInsetTop
                // Keep the handles clear of the system's split-screen resize affordance.
                val dragClearance = (56 * resources.displayMetrics.density).toInt()
                parent.setPadding(0, top + dragClearance, 0, 0)
                insets
            }
            addView(source("Drag two documents", listOf("巡检.TXT" to "first", "next.md" to "second")))
            addView(source("Drag mixed batch", listOf("document.txt" to "first", "wrong.png" to "second")))
            addView(view, LinearLayout.LayoutParams(-1, 0, 1f))
        })
    }
}

class OrientationActivity : EmbeddedActivity()

class RestorationActivity : EmbeddedActivity()

class ReminderDocumentActivity : EmbeddedActivity()
