package dev.xrack.platform

import android.app.Activity
import android.content.ComponentCallbacks2
import android.content.Context
import android.content.res.Configuration
import android.os.SystemClock
import android.graphics.PointF
import android.graphics.Rect
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.AttributeSet
import android.util.SparseArray
import android.view.Choreographer
import android.view.DragEvent
import android.view.KeyCharacterMap
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewStructure
import android.view.ViewTreeObserver
import android.view.WindowInsets
import android.view.autofill.AutofillValue
import android.view.inputmethod.EditorInfo
import android.widget.FrameLayout
import androidx.core.view.NestedScrollingChildHelper
import java.io.File
import java.lang.ref.WeakReference
import kotlin.math.ceil
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flowOn

/** Embeds an XRack component in a native Android layout on the main thread. */
class XRackSurfaceView @JvmOverloads constructor(
    context: Context,
    attributes: AttributeSet? = null,
) : SurfaceView(context, attributes), SurfaceHolder.Callback, AutoCloseable {
    /** Whether an editor automatically opens the on-screen keyboard when it receives focus. */
    var showSoftInputOnFocus: Boolean = true

    /**
     * Lets a native scrolling parent intercept a drag starting on passive XRack content.
     * XRack viewports scroll first and pass their remaining distance to a nested
     * scrolling parent. Sliders and custom gestures keep their own contacts.
     * Configure on the main thread before the next touch stream starts.
     */
    var allowParentScrollInterception: Boolean = false

    /** Use XRack content dimensions for wrap_content axes in a native layout. */
    var sizeToContent: Boolean = false
        set(value) {
            if (field == value) return
            field = value
            contentMeasure = null
            requestLayout()
        }

    var onRenderError: ((IllegalStateException) -> Unit)? = null
    /** A failed deferred observer is disconnected before this callback runs. */
    var onObservationError: ((String, Exception) -> Unit)? = null
    var lastRenderError: IllegalStateException? = null
        private set

    /** Called on the main thread when the presented scene starts or stops consuming system Back. */
    var onBackAvailabilityChanged: ((Boolean) -> Unit)? = null
    var canHandleBack: Boolean = false
        private set
    private var backMode = 0
    private var systemBack: XRackSystemBack? = null

    private var handle = 0L
    private var surfaceAttached = false
    private var frameDeadline: Long? = null
    private var forceNextPresentation = true

    /** Cap automatic animation refreshes. Zero uses the display cadence. */
    var animationFrameRate: Int = 0
        set(value) {
            checkUiThread()
            require(value in 0..65535) { "Animation frame rate must fit in an unsigned 16-bit value." }
            if (field == value) return
            field = value
            scheduleFrame(force = false)
        }

    /** Drawables submitted since [open]. Timer callbacks can run between submissions. */
    val submittedFrameCount: Long
        get() {
            checkUiThread()
            return if (handle == 0L) 0 else nativeSubmittedFrameCount(handle)
        }
    private val webViews = mutableListOf<XRackAnchoredWebView>()
    private var nativeViews: List<XRackNativeView> = emptyList()
    var frameProfiler: XRackFrameProfiler? = null
    private val fileDrags = mutableListOf<XRackFileDragSource>()
    private val nativeDialogs = XRackNativeDialogs(
        context, { handle }, ::nativeTakeDialog, ::nativeDialogIsCurrent, ::nativeFinishDialog, { scheduleFrame() },
    )
    private val screenAwakeRequests = mutableSetOf<Any>()
    private var previousKeepScreenOn: Boolean? = null
    private val droppedFiles = mutableListOf<XRackOpenedDocuments>()
    private val fileDrop = XRackFileDrop(
        context,
        canStart = { nativeHasFileDropTargets(handle) },
        offer = { sequence, x, y, drop ->
            nativeOfferFileDrop(handle, sequence, x / density, y / density, drop).also { scheduleFrame() }
        },
        leave = { sequence -> nativeLeaveFileDrop(handle, sequence); scheduleFrame() },
        finish = finish@ { sequence, copies, error ->
            val token = handle
            if (token == 0L || !surfaceAttached) return@finish false
            val paths = copies?.files?.map(File::getAbsolutePath)?.toTypedArray() ?: emptyArray()
            val delivered = nativeFinishFileDrop(token, sequence, paths, error)
            if (token != handle) return@finish false
            if (delivered && copies != null) droppedFiles += copies
            scheduleFrame()
            delivered
        },
    )
    private val pressedHardwareKeys = mutableMapOf<Long, Boolean>()
    private var deadKey: Pair<Int, Int>? = null
    private var tapStart: PointF? = null
    private var disallowsParentIntercept = false
    private var parentScroll: ParentScrollContact? = null
    private var parentFling: ParentScrollContact? = null
    private val nestedScroll = NestedScrollingChildHelper(this).apply { isNestedScrollingEnabled = true }
    private val deferredWindowTouches = ArrayDeque<MotionEvent>()
    private val expireWindowTouches = Runnable { discardWindowTouches() }
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
    private val minimumFlingVelocity = ViewConfiguration.get(context).scaledMinimumFlingVelocity.toFloat()
    private var lastConnection = 0L
    private val signalSlots = mutableMapOf<Long, XRackSurfaceView.(List<XRackValue>) -> Unit>()
    private class PropertySlot(val finish: ((Throwable?) -> Unit)?, val deliver: () -> Unit)
    private val propertySlots = mutableMapOf<Long, PropertySlot>()
    private val callbacks = mutableMapOf<String, XRackSurfaceView.(List<XRackValue>) -> XRackValue?>()
    private val density get() = resources.displayMetrics.density
    private var geometryDirty = true
    private val appearance = XRackAppearanceObserver(this) { invalidateAppearance() }
    private var appearanceDirty = true
    private var applicationLifecycle: XRackApplicationLifecycle? = null
    private data class ContentMeasure(val widthSpec: Int, val heightSpec: Int, val width: Int, val height: Int)
    private var contentMeasure: ContentMeasure? = null
    private var contentMeasureStyle: Pair<XRackSystemAppearance, FloatArray?>? = null
    private val contentMeasureOutput = FloatArray(2)
    private val geometryOrigin = IntArray(2)
    private val geometryBounds = Rect()
    private val geometryListener = ViewTreeObserver.OnGlobalLayoutListener { invalidateGeometry() }
    private val imeInsets = XRackImeInsets(this, ::invalidateGeometry)
    private val editor = XRackEmbeddedEditor(this, { state, text, anchor, caret, markedStart, markedEnd ->
        val token = handle
        val handled = nativeText(token, state.session, state.text, text, anchor, caret, markedStart, markedEnd)
        if (token == handle) {
            scheduleFrame()
            Pair(handled, nativeEditor(token))
        } else Pair(false, null)
    }, { session, action ->
        val token = handle
        val handled = nativeEditorAction(token, session, action)
        if (token == handle) {
            scheduleFrame()
            Pair(handled, nativeEditor(token))
        } else Pair(false, null)
    }, { showSoftInputOnFocus })
    private val textEditing = XRackTextEditing(this, { token, x, y ->
        if (surfaceAttached && token == handle) nativeBeginTextMenu(token, x / density, y / density)?.also {
            tapStart = null
            preventParentIntercept()
            scheduleFrame()
        } else null
    }, { token, session, command ->
        val handled = surfaceAttached && token == handle && nativeTextMenuAction(token, session, command)
        if (handled) {
            syncClipboard(token)
            scheduleFrame()
        }
        handled
    }, { token, session -> if (token == handle) nativeDismissTextMenu(token, session) })
    private val accessibility = XRackAccessibilityBridge(this, false, object : XRackAccessibilityActions {
        override fun enabled(active: Boolean) {
            if (handle != 0L) nativeResetAccessibility(handle)
            if (active) scheduleFrame()
        }

        override fun perform(id: Int, code: Int, value: String?, progress: Float): Boolean {
            if (!surfaceAttached) return false
            if (!nativeAccessibilityAction(handle, id, code, value, progress)) return false
            scheduleFrame()
            return true
        }
    })
    private val autofillBridge = XRackAutofill(this, false, {
        if (surfaceAttached && isShown && handle != 0L) nativeAutofillFields(handle) else emptyArray()
    }, { changes ->
        val token = handle
        for ((id, value) in changes) {
            if (!surfaceAttached || !isShown || token == 0L || token != handle) break
            if (nativeAutofillText(token, id, value)) scheduleFrame()
        }
    })
    private val frameCallback = Choreographer.FrameCallback {
        frameDeadline = null
        if (surfaceAttached && isShown && windowVisibility == View.VISIBLE) {
            val token = handle
            val profiler = frameProfiler
            val before = if (profiler != null) submittedFrameCount else 0L
            val started = if (profiler != null) System.nanoTime() else 0L
            val force = forceNextPresentation
            forceNextPresentation = false
            val delay = try {
                syncContentGeometry(token)
                syncAppearance(token)
                val next = if (profiler == null) nativePresentAtAnimationRate(token, force, animationFrameRate)
                    else nativeProfileDisplayFrame(token, force, animationFrameRate, profiler.stages)
                next.also {
                    if (handle != token || !surfaceAttached) return@FrameCallback
                    val measured = contentMeasure
                    if (sizeToContent && measured != null && !isLayoutRequested &&
                        measureContent(token, measured.widthSpec, measured.heightSpec)?.let { it != measured } == true) {
                        requestLayout()
                    }
                    deliverParentFling(token)
                    if (handle != token || !surfaceAttached) return@FrameCallback
                    lastRenderError = null
                    if (accessibility.active) nativePublishAccessibility(token)
                    if (hasWindowFocus()) {
                        val state = nativeEditor(token)
                        editor.present(state, density)
                        autofillBridge.sync(state?.offersAutofill == true)
                    }
                    textEditing.reconcile { nativeTextMenuIsCurrent(token, it) }
                    nativeTakeTextMenu(token)?.let { textEditing.present(token, it) }
                    syncClipboard(token)
                    if (handle == token && surfaceAttached) synchronizeWebViews(token)
                    if (handle == token && surfaceAttached) synchronizeFileDrags(token)
                    if (nativeViews.isNotEmpty()) {
                        for (overlay in nativeViews) {
                            if (handle != token || !surfaceAttached) return@FrameCallback
                            if (nativeViewRegion(token, overlay.anchor, overlay.region)) {
                                overlay.synchronize()
                            } else overlay.suspend()
                        }
                    }
                    if (handle == token && surfaceAttached) publishBackMode(nativeBackMode(token))
                    if (handle == token && surfaceAttached) nativeDialogs.synchronize(hasWindowFocus())
                }
            } catch (error: IllegalStateException) {
                report(error)
                -1L
            }
            if (handle == token && surfaceAttached && lastRenderError == null) {
                profiler?.record(System.nanoTime() - started, submittedFrameCount > before)
            }
            if (delay >= 0) scheduleFrame(delay, force = false)
        }
    }

    init {
        holder.addCallback(this)
        isFocusableInTouchMode = true
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_YES
        importantForAutofill = IMPORTANT_FOR_AUTOFILL_YES
    }

    /** Keep the module and its adjacent resources available until [close]. */
    @JvmOverloads
    fun open(module: File, exportedComponent: String, restoring: ByteArray? = null) {
        open(module, exportedComponent, restoring, null)
    }

    /** Check the generated schema before replacing the current component. */
    fun open(module: File, exportedComponent: String, restoring: ByteArray?, expectedInterface: String?) {
        checkUiThread()
        System.loadLibrary("xrack_mobile_runtime")
        val locales = preferredLocaleTags(context)
        val next = if (expectedInterface == null) {
            nativeOpen(module.absolutePath, exportedComponent, restoring, locales)
        } else {
            nativeOpenChecked(module.absolutePath, exportedComponent, restoring, locales, expectedInterface)
        }
        closeComponent()
        handle = next
        applicationLifecycle?.state?.value?.let { publishApplicationState(it, notify = false) }
        if (sizeToContent) requestLayout()
        val frame = holder.surfaceFrame
        if (holder.surface.isValid && frame.width() > 0 && frame.height() > 0) {
            updateSurface(holder.surface, frame.width(), frame.height())
        }
    }

    /** Mount a webpage over a named rectangle. This view must be a direct child of a FrameLayout. */
    fun attachWebView(anchor: String, url: String, enableMessages: Boolean = false): XRackAnchoredWebView {
        checkUiThread()
        openHandle()
        require(anchor.isNotBlank()) { "WebView requires a named layout anchor." }
        require(nativeViews.none { it.anchor == anchor }) { "Native view already occupies the anchor." }
        check(parent is FrameLayout) { "Place XRackSurfaceView directly inside a FrameLayout to attach a WebView." }
        val origin = webOrigin(url)
        return XRackAnchoredWebView(this, anchor, url, origin.takeIf { enableMessages }).also {
            webViews.add(it)
            scheduleFrame()
        }
    }

    internal fun webOrigin(url: String): String = nativeWebOrigin(url)

    internal fun webMessageScript(origin: String, text: String): String = nativeWebMessageScript(origin, text)

    internal fun scheduleWebFrame() = scheduleFrame()

    internal fun removeWebView(view: XRackAnchoredWebView) { webViews.remove(view) }

    /** Mount a native plugin over one named, visible and enabled XRack rectangle. */
    fun attachNativeView(anchor: String, create: (XRackSurfaceView) -> XRackNativeContent): XRackNativeView {
        checkUiThread()
        val token = openHandle()
        require(anchor.isNotBlank() && nativeViews.none { it.anchor == anchor } &&
            webViews.none { it.anchor == anchor }) { "Expected an unused native view anchor." }
        check(parent is FrameLayout) { "Place XRackSurfaceView directly in a FrameLayout." }
        val content = create(this)
        if (handle != token || nativeViews.any { it.anchor == anchor } || webViews.any { it.anchor == anchor }) {
            content.onClose()
            error("Host changed while creating a native view.")
        }
        return XRackNativeView(this, anchor, content).also {
            nativeViews = nativeViews + it
            scheduleFrame()
        }
    }

    internal fun removeNativeView(view: XRackNativeView) { nativeViews = nativeViews - view }

    private fun synchronizeWebViews(token: Long) {
        webViews.forEach { view -> view.synchronize(nativeWebPlacement(token, view.anchor)) }
    }

    /** Offer files when the user holds a dedicated named region. Preparation runs on a worker. */
    @JvmOverloads
    fun attachFileDrag(anchor: String, files: List<File>, maxTotalBytes: Long = 64L * 1024 * 1024): XRackFileDragSource {
        checkUiThread()
        openHandle()
        require(anchor.isNotBlank()) { "A file drag needs a named layout anchor." }
        require(files.size in 1..32 && maxTotalBytes > 0) { "A file drag needs one to 32 files and a positive byte limit." }
        require(files.all(File::isAbsolute)) { "File drag sources must be absolute file paths." }
        check(parent is FrameLayout) { "Place XRackSurfaceView directly inside a FrameLayout to attach a file drag." }
        return XRackFileDragSource(this, anchor, files, maxTotalBytes).also {
            fileDrags.add(it)
            scheduleFrame()
        }
    }

    internal fun removeFileDrag(source: XRackFileDragSource) { fileDrags.remove(source) }

    private fun synchronizeFileDrags(token: Long) {
        fileDrags.forEach { source -> source.synchronize(nativeFileDragPlacement(token, source.anchor)) }
    }

    /** Override the interface language. Passing null switches back to the app's system languages. */
    fun setLocale(locale: String?) {
        nativeSetLocale(openHandle(), locale)
        scheduleFrame()
    }

    /** Keep the screen awake while this view is shown. Acquire on the main thread after [open]. */
    fun keepScreenAwake(): XRackScreenAwakeRequest {
        checkUiThread()
        openHandle()
        if (screenAwakeRequests.isEmpty()) {
            previousKeepScreenOn = keepScreenOn
        }
        val token = Any()
        screenAwakeRequests.add(token)
        updateScreenAwake()
        val owner = WeakReference(this)
        return XRackScreenAwakeRequest { owner.get()?.releaseScreenAwake(token) }
    }

    private fun releaseScreenAwake(token: Any) {
        if (screenAwakeRequests.remove(token) && screenAwakeRequests.isEmpty()) clearScreenAwakeRequests()
    }

    private fun clearScreenAwakeRequests() {
        screenAwakeRequests.clear()
        previousKeepScreenOn?.let { keepScreenOn = it }
        previousKeepScreenOn = null
    }

    private fun updateScreenAwake(active: Boolean = isAttachedToWindow && isShown && hasWindowFocus()) {
        previousKeepScreenOn?.let { keepScreenOn = it || active }
    }

    /** Generated bindings check this accessor before using a reusable view. */
    fun bindComponent(): () -> XRackSurfaceView {
        val token = openHandle()
        val owner = WeakReference(this)
        return {
            val current = checkNotNull(owner.get()) { "The XRack view has been released" }
            check(current.openHandle() == token) { "The XRack binding belongs to a previously opened component" }
            current
        }
    }

    /** Access an exported global in this component tree. The first operation validates the name. */
    fun global(name: String): Global = Global(this, openHandle(), name)

    /** A retained handle must never target a replacement component opened in the same view. */
    class Global internal constructor(view: XRackSurfaceView, private val token: Long, private val name: String) {
        private val owner = WeakReference(view)

        private fun view(): XRackSurfaceView {
            val current = checkNotNull(owner.get()) { "The XRack view has been released" }
            check(current.openHandle() == token) { "The XRack global belongs to a previously opened component" }
            return current
        }

        fun getValue(property: String): XRackValue = view().getValue("$name.$property")
        fun setValue(property: String, value: XRackValue) = view().setValue("$name.$property", value)
        fun invoke(callback: String, vararg arguments: XRackValue): XRackValue? =
            view().invoke("$name.$callback", *arguments)
        fun on(callback: String, handler: XRackSurfaceView.(List<XRackValue>) -> XRackValue?) =
            view().on("$name.$callback", handler)
        fun connect(signal: String, handler: XRackSurfaceView.(List<XRackValue>) -> Unit): XRackConnection =
            view().connect("$name.$signal", handler)
        fun observe(property: String, emitInitial: Boolean = true, handler: (XRackValue) -> Unit): XRackConnection =
            view().observe("$name.$property", emitInitial, handler)
        fun watch(property: String, emitInitial: Boolean = true): Flow<XRackValue> =
            view().watch("$name.$property", emitInitial)
        fun <T : Any> bind(property: String, decode: (XRackValue) -> T): XRackProperty<T> =
            view().bind("$name.$property", decode)
        fun <T : Any> bindMutable(property: String, decode: (XRackValue) -> T, encode: (T) -> XRackValue): XRackMutableProperty<T> =
            view().bindMutable("$name.$property", decode, encode)
        fun recordModel(property: String): XRackRecordModel = view().recordModel("$name.$property")
    }

    /** Save selected public writable properties. Use "Global.member" for shared state. */
    fun saveState(vararg properties: String): ByteArray = nativeSaveState(openHandle(), properties)

    fun getValue(property: String): XRackValue = nativeValue(nativeGetValue(openHandle(), property))

    fun setValue(property: String, value: XRackValue) {
        nativeSetValue(openHandle(), property, value.toNative())
        if (sizeToContent && !surfaceAttached) requestLayout()
        scheduleFrame()
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val token = handle
        val measurement = if (sizeToContent && token != 0L &&
            (MeasureSpec.getMode(widthMeasureSpec) != MeasureSpec.EXACTLY ||
                MeasureSpec.getMode(heightMeasureSpec) != MeasureSpec.EXACTLY)) {
            measureContent(token, widthMeasureSpec, heightMeasureSpec)
        } else {
            null
        }
        contentMeasure = measurement
        if (measurement == null) {
            if (sizeToContent && token == 0L) {
                setMeasuredDimension(
                    resolveSize(suggestedMinimumWidth, widthMeasureSpec),
                    resolveSize(suggestedMinimumHeight, heightMeasureSpec),
                )
            } else {
                super.onMeasure(widthMeasureSpec, heightMeasureSpec)
            }
        } else {
            setMeasuredDimension(measurement.width, measurement.height)
        }
    }

    private fun measureContent(token: Long, widthSpec: Int, heightSpec: Int): ContentMeasure? {
        val scale = density
        fun bound(spec: Int): Float =
            if (MeasureSpec.getMode(spec) == MeasureSpec.UNSPECIFIED) -1f else MeasureSpec.getSize(spec) / scale
        val exactWidth = if (MeasureSpec.getMode(widthSpec) == MeasureSpec.EXACTLY) 1 else 0
        val exactHeight = if (MeasureSpec.getMode(heightSpec) == MeasureSpec.EXACTLY) 2 else 0
        val (style, fontSizes) = contentMeasureStyle ?: Pair(appearance.sample(), appearance.sampleFontSizes())
            .also { contentMeasureStyle = it }
        if (!nativeMeasureContent(token, bound(widthSpec), bound(heightSpec), exactWidth or exactHeight,
                style.textScale, fontSizes, style.boldText, contentMeasureOutput)) {
            return null
        }
        val width = resolveSize(maxOf(suggestedMinimumWidth, ceil(contentMeasureOutput[0] * scale).toInt()), widthSpec)
        val height = resolveSize(maxOf(suggestedMinimumHeight, ceil(contentMeasureOutput[1] * scale).toInt()), heightSpec)
        return ContentMeasure(widthSpec, heightSpec, width, height)
    }

    fun getInt(property: String): Long {
        val value = getValue(property)
        check(value is XRackValue.Int) { "XRack property $property is not an int" }
        return value.value
    }

    /** Request system touch feedback from this focused XRack view. Call on the main thread. */
    fun performHapticFeedback(feedback: XRackHapticFeedback): Boolean {
        checkUiThread()
        return surfaceAttached && XRackHaptics.perform(this, feedback)
    }

    fun setInt(property: String, value: Long) = setValue(property, XRackValue.Int(value))

    /** Invoke a declared callback with typed arguments on the Android UI thread. */
    fun invoke(name: String, vararg arguments: XRackValue): XRackValue? = try {
        nativeInvoke(openHandle(), name, Array(arguments.size) { arguments[it].toNative() })?.let(::nativeValue)
    } finally {
        scheduleFrame()
    }

    /** Replace the handler for this callback. Closing the view releases all handlers. */
    fun on(name: String, handler: XRackSurfaceView.(List<XRackValue>) -> XRackValue?) {
        val owner = WeakReference(this)
        nativeOn(openHandle(), name, XRackHostCallback { arguments ->
            val view = owner.get() ?: return@XRackHostCallback null
            view.callbacks[name]?.invoke(view, arguments.map(::nativeValue))?.toNative()
        }, 0L)
        callbacks[name] = handler
        scheduleFrame()
    }

    /** A subscription lasts until disconnect or until this component closes. */
    fun connect(name: String, handler: XRackSurfaceView.(List<XRackValue>) -> Unit): XRackConnection {
        val token = openHandle()
        check(lastConnection < Long.MAX_VALUE)
        val id = ++lastConnection
        val owner = WeakReference(this)
        nativeOn(token, name, XRackHostCallback { arguments ->
            val view = owner.get() ?: return@XRackHostCallback null
            view.signalSlots[id]?.invoke(view, arguments.map(::nativeValue))
            null
        }, id)
        signalSlots[id] = handler
        return XRackConnection(owner, id)
    }

    /**
     * Sample the property immediately, then deliver distinct values on the
     * next main-loop turn. Multiple writes before the read are coalesced.
     * The view need not be attached to a surface. Close the returned connection
     * to stop receiving changes.
     */
    fun observe(property: String, emitInitial: Boolean = true, handler: (XRackValue) -> Unit): XRackConnection =
        subscribe(property, emitInitial, null, true, handler)

    /** No observation is installed until the host starts using the handle. */
    fun <T : Any> bind(property: String, decode: (XRackValue) -> T): XRackProperty<T> =
        XRackProperty(bindComponent(), property, decode)

    fun <T : Any> bindMutable(property: String, decode: (XRackValue) -> T, encode: (T) -> XRackValue): XRackMutableProperty<T> =
        XRackMutableProperty(bindComponent(), property, decode, encode)

    internal fun trackBinding(property: String, handler: (XRackValue) -> Unit): XRackConnection =
        subscribe(property, true, null, false, handler)

    /**
     * Create on the UI thread and collect from any dispatcher. Each collector
     * subscribes independently and retains at most the newest pending value.
     * Closing or replacing this component completes its flows.
     */
    fun watch(property: String, emitInitial: Boolean = true): Flow<XRackValue> {
        val token = openHandle()
        val owner = WeakReference(this)
        return callbackFlow<XRackValue> {
            val connection = owner.get()?.takeIf { it.handle == token }?.subscribe(
                property, emitInitial, { cause -> channel.close(cause) }, true,
            ) { value -> trySend(value) }
            if (connection == null) {
                channel.close()
                return@callbackFlow
            }
            awaitClose { connection.disconnect() }
        }.buffer(Channel.CONFLATED).flowOn(Dispatchers.Main.immediate).distinctUntilChanged()
    }

    private fun subscribe(
        property: String,
        emitInitial: Boolean,
        finish: ((Throwable?) -> Unit)?,
        distinct: Boolean,
        handler: (XRackValue) -> Unit,
    ): XRackConnection {
        val token = openHandle()
        check(lastConnection < Long.MAX_VALUE)
        val id = ++lastConnection
        val owner = WeakReference(this)
        val queue = Handler(Looper.getMainLooper())
        val deliver = Runnable { owner.get()?.propertySlots?.get(id)?.deliver?.invoke() }
        nativeObserve(token, property, id, Runnable { queue.post(deliver) })
        try {
            val initial = nativeValue(nativeReadObservation(token, id))
            var previous = initial.takeIf { distinct }
            check(handle == token) { "XRack component changed during observation" }
            propertySlots[id] = PropertySlot(finish) {
                try {
                    val value = nativeValue(nativeReadObservation(token, id))
                    if (handle == token && id in propertySlots && (!distinct || previous != value)) {
                        if (distinct) previous = value
                        handler(value)
                    }
                } catch (error: Exception) {
                    disconnectSubscription(id, error)
                    if (finish == null) {
                        onObservationError?.invoke(property, error)
                            ?: android.util.Log.e("XRack", "Observation failed for $property", error)
                    }
                }
            }
            if (emitInitial) handler(initial)
        } catch (error: Throwable) {
            propertySlots.remove(id)
            if (handle == token) nativeDisconnect(token, id)
            throw error
        }
        return XRackConnection(owner, id)
    }

    internal fun hasSubscription(id: Long): Boolean {
        checkUiThread()
        return id in signalSlots || id in propertySlots
    }

    internal fun disconnectSubscription(id: Long, cause: Throwable? = null) {
        checkUiThread()
        val observation = propertySlots.remove(id)
        if (signalSlots.remove(id) != null || observation != null) {
            nativeDisconnect(openHandle(), id)
            observation?.finish?.invoke(cause)
        }
    }

    /** Read and edit the list currently bound to this public record-list property. */
    fun recordModel(property: String) = XRackRecordModel(this, openHandle(), property).also { it.count() }

    private fun checkModel(token: Long) {
        check(openHandle() == token) { "The XRack model belongs to a previously opened component" }
    }

    internal fun modelCount(token: Long, property: String): Int {
        checkModel(token)
        return nativeModelCount(token, property)
    }

    internal fun modelRow(token: Long, property: String, index: Int): XRackValue.Record {
        checkModel(token)
        return nativeValue(nativeModelRow(token, property, index)) as XRackValue.Record
    }

    internal fun modelKey(token: Long, property: String, index: Int): XRackRowKey {
        checkModel(token)
        val parts = nativeModelKey(token, property, index)
        return XRackRowKey(parts[0], parts[1], parts[2])
    }

    internal fun modelIndexOf(token: Long, property: String, key: XRackRowKey): Int? {
        checkModel(token)
        return nativeModelIndexOfKey(token, property, key.model, key.row, key.scope).takeIf { it >= 0 }
    }

    internal fun modelEdit(token: Long, property: String, operation: Int, index: Int, destination: Int,
                           row: XRackValue.Record?) {
        checkModel(token)
        nativeModelEdit(token, property, operation, index, destination, row?.toNative())
        scheduleFrame()
    }

    /** Dispatch one completed Back action; false leaves navigation to the native host. */
    fun handleBack(): Boolean {
        checkUiThread()
        if (!surfaceAttached || !hasWindowFocus() || !isShown) return false
        val handled = nativeHandleBack(handle)
        scheduleFrame()
        return handled
    }

    /** Connect API 33+ system Back to the view, including the predictive gesture on API 34+. */
    fun installSystemBack(activity: Activity, onUnhandled: () -> Unit) {
        checkUiThread()
        if (Build.VERSION.SDK_INT < 33) return
        systemBack?.close()
        systemBack = XRackSystemBack(activity) { phase, progress ->
            if (phase == XRackSystemBack.PRESSED) {
                if (!handleBack()) onUnhandled()
            } else if (handle != 0L) {
                nativeBackGesture(handle, phase, progress)
                if (phase != XRackSystemBack.STARTED) scheduleFrame()
            }
        }.also { it.update(backMode) }
    }

    private fun publishBackMode(mode: Int) {
        val next = mode != 0 && surfaceAttached && hasWindowFocus() && isShown
        backMode = if (next) mode else 0
        if (!surfaceAttached || !hasWindowFocus() || !isShown) systemBack?.suspendBack()
        else systemBack?.update(backMode)
        if (canHandleBack == next) return
        canHandleBack = next
        onBackAvailabilityChanged?.invoke(next)
    }

    /** Discards the component. Ordinary surface recreation keeps its state. */
    override fun close() {
        checkUiThread()
        systemBack?.close()
        systemBack = null
        closeComponent()
    }

    private fun closeComponent() {
        nativeViews.forEach(XRackNativeView::close)
        fileDrags.toList().forEach(XRackFileDragSource::close)
        nativeDialogs.close()
        webViews.toList().forEach(XRackAnchoredWebView::close)
        clearScreenAwakeRequests()
        detachSurface()
        editor.sync(null)
        if (handle != 0L) {
            nativeClose(handle)
            handle = 0
            if (sizeToContent) requestLayout()
        }
        callbacks.clear()
        signalSlots.clear()
        val subscriptions = propertySlots.values.toList()
        propertySlots.clear()
        droppedFiles.forEach(XRackOpenedDocuments::close)
        droppedFiles.clear()
        subscriptions.forEach { it.finish?.invoke(null) }
    }

    override fun onDragEvent(event: DragEvent): Boolean =
        surfaceAttached && handle != 0L && isShown && fileDrop.onDrag(event)

    override fun surfaceCreated(holder: SurfaceHolder) = Unit

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        if (handle != 0L && width > 0 && height > 0) updateSurface(holder.surface, width, height)
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) = detachSurface()

    private val memoryCallbacks = object : ComponentCallbacks2 {
        override fun onConfigurationChanged(configuration: Configuration) = Unit

        override fun onTrimMemory(level: Int) {
            if (shouldTrimRenderCaches(level)) onLowMemory()
        }

        @Suppress("OVERRIDE_DEPRECATION")
        override fun onLowMemory() {
            if (handle != 0L) nativeTrimRenderCaches(handle)
        }
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        context.applicationContext.registerComponentCallbacks(memoryCallbacks)
        updateScreenAwake()
        accessibility.attach()
        appearance.attach()
        viewTreeObserver.addOnGlobalLayoutListener(geometryListener)
        imeInsets.attach()
        requestApplyInsets()
        context.xrackHostActivity()?.takeUnless { it.isDestroyed }?.let { activity ->
            val lifecycle = XRackApplicationLifecycle(activity)
            applicationLifecycle = lifecycle
            lifecycle.onStateChanged = { publishApplicationState(it) }
            publishApplicationState(lifecycle.state.value, notify = false)
        }
    }

    override fun onDetachedFromWindow() {
        applicationLifecycle?.close()
        applicationLifecycle = null
        publishApplicationState(XRackApplicationState.Background, notify = false)
        imeInsets.detach()
        nativeDialogs.cancel()
        context.applicationContext.unregisterComponentCallbacks(memoryCallbacks)
        updateScreenAwake(active = false)
        if (viewTreeObserver.isAlive) viewTreeObserver.removeOnGlobalLayoutListener(geometryListener)
        accessibility.detach()
        appearance.detach()
        detachSurface()
        super.onDetachedFromWindow()
    }

    override fun onConfigurationChanged(configuration: Configuration) {
        super.onConfigurationChanged(configuration)
        invalidateAppearance()
        invalidateGeometry()
    }

    override fun onApplyWindowInsets(insets: WindowInsets): WindowInsets {
        invalidateGeometry()
        return super.onApplyWindowInsets(insets)
    }

    override fun onWindowVisibilityChanged(visibility: Int) {
        super.onWindowVisibilityChanged(visibility)
        if (visibility == View.VISIBLE) invalidateGeometry() else {
            nativeViews.forEach(XRackNativeView::suspend)
            webViews.forEach(XRackAnchoredWebView::suspend)
            fileDrags.forEach(XRackFileDragSource::suspendDrag)
            cancelFrame()
            discardWindowTouches()
            publishBackMode(0)
        }
    }

    override fun onVisibilityChanged(changedView: View, visibility: Int) {
        super.onVisibilityChanged(changedView, visibility)
        if (visibility == View.VISIBLE) invalidateGeometry() else publishBackMode(0)
    }

    override fun onVisibilityAggregated(isVisible: Boolean) {
        super.onVisibilityAggregated(isVisible)
        updateScreenAwake(active = isVisible && hasWindowFocus())
        if (isVisible) {
            scheduleFrame()
        } else {
            cancelFrame()
            if (handle != 0L) nativePauseFrameAnimations(handle)
            nativeViews.forEach(XRackNativeView::suspend)
            webViews.forEach(XRackAnchoredWebView::suspend)
            fileDrags.forEach(XRackFileDragSource::suspendDrag)
        }
    }

    override fun onWindowFocusChanged(focused: Boolean) {
        super.onWindowFocusChanged(focused)
        updateScreenAwake(active = focused && isShown)
        if (handle != 0L) nativeFocus(handle, focused)
        if (focused) {
            replayWindowTouches()
            appearanceDirty = true
            invalidateGeometry()
        } else {
            nativeViews.forEach(XRackNativeView::suspend)
            discardWindowTouches()
            clearHardwareKeys()
            finishTouchStream()
            textEditing.dismiss()
            editor.pauseInput()
            publishBackMode(0)
        }
    }

    private fun publishApplicationState(state: XRackApplicationState, notify: Boolean = true) {
        val token = handle
        if (token == 0L) return
        nativeApplicationState(token, state.ordinal, notify)
        if (handle == token) scheduleFrame()
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (surfaceAttached && hasWindowFocus() && hasFocus() &&
            event.flags and KeyEvent.FLAG_SOFT_KEYBOARD == 0 && routeHardwareKey(event)) return true
        return super.dispatchKeyEvent(event)
    }

    private fun routeHardwareKey(event: KeyEvent): Boolean {
        val pressed = event.action == KeyEvent.ACTION_DOWN
        if (!pressed && event.action != KeyEvent.ACTION_UP) return false
        val id = (event.deviceId.toLong() shl 32) or event.keyCode.toLong()
        val held = pressedHardwareKeys[id]
        if (!pressed) pressedHardwareKeys.remove(id)
        if (event.isCanceled) {
            if (held != null) {
                deadKey = null
                nativeCancelKeys(handle)
                scheduleFrame()
            }
            return held == true
        }
        if (!pressed && held == null) return false

        val raw = event.unicodeChar
        val accent = raw and KeyCharacterMap.COMBINING_ACCENT != 0
        if (pressed && accent && !event.isCtrlPressed && !event.isMetaPressed) {
            deadKey = Pair(event.deviceId, raw and KeyCharacterMap.COMBINING_ACCENT_MASK)
            pressedHardwareKeys[id] = true
            return true
        }
        if (!pressed && accent) return held == true
        val base = printableCharacter(event.getUnicodeChar(0))
        val key = namedHardwareKey(event.keyCode) ?: base ?: return held == true
        val token = handle
        // dispatchKeyEvent receives the keys that Android's input method left unhandled.
        if (pressed && !KeyEvent.isModifierKey(event.keyCode) && !editor.finishCompositionForHardwareKey()) {
            if (token == handle && surfaceAttached && hasWindowFocus()) pressedHardwareKeys[id] = true
            return true
        }
        val text = if (pressed && !event.isMetaPressed && (!event.isCtrlPressed || event.isAltPressed)) {
            val printable = printableCharacter(raw)
            if (printable != null && (!event.isAltPressed || printable != base)) {
                composeHardwareText(event.deviceId, raw, printable)
            } else ""
        } else ""
        val modifiers = (if (event.isShiftPressed) 1 else 0) or
            (if (event.isCtrlPressed) 2 else 0) or (if (event.isAltPressed) 4 else 0) or
            (if (event.isMetaPressed) 8 else 0)
        val handled = nativeKey(token, key, text, modifiers, pressed, event.repeatCount > 0)
        if (pressed) pressedHardwareKeys[id] = held == true || handled
        scheduleFrame()
        return if (pressed) held == true || handled else held == true
    }

    private fun composeHardwareText(device: Int, character: Int, text: String): String {
        val accent = deadKey
        deadKey = null
        if (accent == null || accent.first != device) return text
        return printableCharacter(KeyCharacterMap.getDeadChar(accent.second, character))
            ?: String(Character.toChars(accent.second)) + text
    }

    private fun printableCharacter(value: Int): String? =
        if (value > 0 && Character.isValidCodePoint(value) && !Character.isISOControl(value))
            String(Character.toChars(value)) else null

    private fun namedHardwareKey(code: Int): String? = when (code) {
        KeyEvent.KEYCODE_DPAD_LEFT -> "ArrowLeft"
        KeyEvent.KEYCODE_DPAD_RIGHT -> "ArrowRight"
        KeyEvent.KEYCODE_DPAD_UP -> "ArrowUp"
        KeyEvent.KEYCODE_DPAD_DOWN -> "ArrowDown"
        KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> "Enter"
        KeyEvent.KEYCODE_MOVE_HOME -> "Home"
        KeyEvent.KEYCODE_MOVE_END -> "End"
        KeyEvent.KEYCODE_PAGE_UP -> "PageUp"
        KeyEvent.KEYCODE_PAGE_DOWN -> "PageDown"
        KeyEvent.KEYCODE_SPACE -> " "
        KeyEvent.KEYCODE_TAB -> "Tab"
        KeyEvent.KEYCODE_DEL -> "Backspace"
        KeyEvent.KEYCODE_FORWARD_DEL -> "Delete"
        KeyEvent.KEYCODE_ESCAPE -> "Escape"
        KeyEvent.KEYCODE_INSERT -> "Insert"
        KeyEvent.KEYCODE_MENU -> "ContextMenu"
        KeyEvent.KEYCODE_SHIFT_LEFT, KeyEvent.KEYCODE_SHIFT_RIGHT -> "Shift"
        KeyEvent.KEYCODE_CTRL_LEFT, KeyEvent.KEYCODE_CTRL_RIGHT -> "Control"
        KeyEvent.KEYCODE_ALT_LEFT, KeyEvent.KEYCODE_ALT_RIGHT -> "Alt"
        KeyEvent.KEYCODE_META_LEFT, KeyEvent.KEYCODE_META_RIGHT -> "Meta"
        in KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12 -> "F${code - KeyEvent.KEYCODE_F1 + 1}"
        else -> null
    }

    private fun clearHardwareKeys() {
        pressedHardwareKeys.clear()
        deadKey = null
    }

    private enum class TouchPhase(val code: Int) { Begin(0), Move(1), End(2), Cancel(3) }

    private class ParentScrollContact(
        val id: Int, val axes: Int, val startX: Int, val startY: Int, val host: android.view.ViewParent?,
    ) {
        var sharing = true
        val origin = intArrayOf(startX, startY)
        var releaseX = 0
        var releaseY = 0
        // Move reports consumed x/y followed by unconsumed x/y. End reports velocity in x/y.
        val output = FloatArray(4)
        private val fraction = FloatArray(4)

        fun scrollPixels(index: Int, density: Float): Int {
            val distance = output[index] * density + fraction[index]
            val pixels = distance.toInt()
            fraction[index] = distance - pixels
            return pixels
        }
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (!surfaceAttached) return false
        // Android can deliver the tap selecting a split window before its focus callback.
        if (!hasWindowFocus()) {
            deferWindowTouch(event)
            return true
        }
        replayWindowTouches()
        return dispatchWindowTouch(event)
    }

    private fun deferWindowTouch(event: MotionEvent) {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                discardWindowTouches()
                postDelayed(expireWindowTouches, ViewConfiguration.getTapTimeout().toLong())
            }
            MotionEvent.ACTION_CANCEL -> {
                discardWindowTouches()
                return
            }
            else -> if (deferredWindowTouches.isEmpty()) return
        }
        if (event.actionMasked == MotionEvent.ACTION_MOVE &&
            deferredWindowTouches.lastOrNull()?.actionMasked == MotionEvent.ACTION_MOVE) {
            deferredWindowTouches.removeLast().recycle()
        }
        deferredWindowTouches.addLast(MotionEvent.obtain(event))
    }

    private fun discardWindowTouches() {
        removeCallbacks(expireWindowTouches)
        while (deferredWindowTouches.isNotEmpty()) deferredWindowTouches.removeFirst().recycle()
    }

    private fun replayWindowTouches() {
        if (deferredWindowTouches.isEmpty()) return
        removeCallbacks(expireWindowTouches)
        while (surfaceAttached && hasWindowFocus() && deferredWindowTouches.isNotEmpty()) {
            val event = deferredWindowTouches.removeFirst()
            try {
                dispatchWindowTouch(event)
            } finally {
                event.recycle()
            }
        }
        discardWindowTouches()
    }

    private fun dispatchWindowTouch(event: MotionEvent): Boolean {
        if (!surfaceAttached) return false
        val token = handle
        val index = event.actionIndex
        // Every pointer and phase derived from this event shares one origin.
        // Dispatching an unconsumed drag can move the parent synchronously.
        parentScroll?.let { getLocationInWindow(it.origin) }
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                finishTouchStream()
                requestFocus()
                tapStart = PointF(event.x, event.y)
                forwardContact(token, event, index, TouchPhase.Begin)
                if (token == handle && surfaceAttached) {
                    val id = event.getPointerId(index)
                    val policy = if (allowParentScrollInterception) nativeTouchScrollPolicy(token, id) else 0
                    if (policy >= 0) {
                        preventParentIntercept()
                        if (policy > 0) startParentScroll(token, id, policy)
                    }
                }
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                tapStart = null
                // Multi-touch is delivered to XRack. Keep the first pointer in
                // its original coordinate space if the parent already moved.
                parentScroll?.takeIf { it.sharing }?.let {
                    it.sharing = false
                    nativeSetTouchScrollAxes(token, it.id, 0)
                    nestedScroll.stopNestedScroll()
                }
                preventParentIntercept()
                forwardContact(token, event, index, TouchPhase.Begin)
            }
            MotionEvent.ACTION_MOVE -> {
                if (!withinTapSlop(event.x, event.y)) tapStart = null
                for (pointer in 0 until event.pointerCount) forwardContact(token, event, pointer, TouchPhase.Move)
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                val cancelled = event.flags and MotionEvent.FLAG_CANCELED != 0
                if (!cancelled && parentScroll?.sharing == true) {
                    forwardContact(token, event, index, TouchPhase.Move)
                }
                forwardContact(token, event, index, if (cancelled) TouchPhase.Cancel else TouchPhase.End)
                if (event.actionMasked == MotionEvent.ACTION_UP) {
                    val released = parentScroll?.takeIf {
                        !cancelled && it.sharing && it.id == event.getPointerId(index) &&
                            token == handle && surfaceAttached
                    }
                    if (!cancelled && token == handle && withinTapSlop(event.x, event.y)) performClick()
                    finishTouchStream()
                    if (released != null && token == handle && surfaceAttached) {
                        getLocationInWindow(released.origin)
                        released.releaseX = released.origin[0]
                        released.releaseY = released.origin[1]
                        parentFling = released
                    }
                } else if (parentScroll?.id == event.getPointerId(index)) {
                    parentScroll = null
                }
            }
            MotionEvent.ACTION_CANCEL -> {
                nativeCancelContacts(token)
                finishTouchStream()
            }
        }
        if (token == handle && surfaceAttached) textEditing.touch(token, event)
        scheduleFrame()
        return true
    }

    private fun forwardContact(token: Long, event: MotionEvent, index: Int, phase: TouchPhase) {
        if (handle != token || !surfaceAttached) return
        val id = event.getPointerId(index)
        val contact = parentScroll?.takeIf { it.id == id }
        var x = event.getX(index)
        var y = event.getY(index)
        if (contact != null) {
            // Compare positions in the same window space after a parent scroll
            // shifts this view underneath a finger.
            x += contact.origin[0] - contact.startX
            y += contact.origin[1] - contact.startY
        }
        val scroll = contact?.takeIf { it.sharing }
        val ageMillis = (SystemClock.uptimeMillis() - event.eventTime).coerceAtLeast(0L)
        val request = nativeContact(token, phase.code, id, x / density, y / density,
            event.getToolType(index) != MotionEvent.TOOL_TYPE_MOUSE, scroll?.output, ageMillis)
        if (token == handle && surfaceAttached) {
            when (request) {
                1 -> editor.dismissKeyboardForScroll()
                2 -> editor.showKeyboardForEditorTap()
            }
            if (scroll != null && parentScroll === scroll) {
                when (phase) {
                    TouchPhase.Move -> {
                        if (scroll.output.any { it != 0f }) tapStart = null
                        nestedScroll.dispatchNestedScroll(
                            scroll.scrollPixels(0, density), scroll.scrollPixels(1, density),
                            scroll.scrollPixels(2, density), scroll.scrollPixels(3, density), null,
                        )
                    }
                    TouchPhase.End -> {
                        dispatchParentFling(scroll.output[0], scroll.output[1])
                    }
                    else -> Unit
                }
            }
        }
    }

    private fun startParentScroll(token: Long, id: Int, axes: Int) {
        isNestedScrollingEnabled = true
        val origin = IntArray(2)
        getLocationInWindow(origin)
        if (!nestedScroll.startNestedScroll(axes)) return
        if (token != handle || !surfaceAttached) {
            nestedScroll.stopNestedScroll()
            return
        }
        parentScroll = ParentScrollContact(id, axes, origin[0], origin[1], parent)
        nativeSetTouchScrollAxes(token, id, axes)
    }

    private fun deliverParentFling(token: Long) {
        val fling = parentFling ?: return
        getLocationInWindow(fling.origin)
        if (!allowParentScrollInterception || parent !== fling.host ||
            fling.origin[0] != fling.releaseX || fling.origin[1] != fling.releaseY) {
            cancelParentFling()
            return
        }
        val status = nativeTakeScrollFling(token, fling.id, fling.output)
        if ((status and 1) == 0) parentFling = null
        if ((status and 2) == 0 || !nestedScroll.startNestedScroll(fling.axes)) return

        // Android closes the touch scroll when the finger lifts. Open a new
        // nested scroll for the distance and velocity left at the child's edge.
        try {
            if (handle != token || !surfaceAttached) return
            val dx = (fling.output[0] * density).roundToInt()
            val dy = (fling.output[1] * density).roundToInt()
            nestedScroll.dispatchNestedScroll(0, 0, dx, dy, null)
            if (handle == token && surfaceAttached) dispatchParentFling(fling.output[2], fling.output[3])
            if (parentFling === fling) {
                getLocationInWindow(fling.origin)
                fling.releaseX = fling.origin[0]
                fling.releaseY = fling.origin[1]
            }
        } finally {
            nestedScroll.stopNestedScroll()
        }
    }

    private fun dispatchParentFling(x: Float, y: Float) {
        val vx = (x * density).takeIf { kotlin.math.abs(it) >= minimumFlingVelocity } ?: 0f
        val vy = (y * density).takeIf { kotlin.math.abs(it) >= minimumFlingVelocity } ?: 0f
        if ((vx != 0f || vy != 0f) && !nestedScroll.dispatchNestedPreFling(vx, vy)) {
            nestedScroll.dispatchNestedFling(vx, vy, false)
        }
    }

    private fun cancelParentFling() {
        val fling = parentFling ?: return
        parentFling = null
        nativeCancelScrollFling(handle, fling.id)
    }

    private fun withinTapSlop(x: Float, y: Float): Boolean {
        val start = tapStart ?: return false
        val dx = x - start.x
        val dy = y - start.y
        return dx * dx + dy * dy <= touchSlop * touchSlop
    }

    private fun preventParentIntercept() {
        if (!disallowsParentIntercept) {
            disallowsParentIntercept = true
            parent?.requestDisallowInterceptTouchEvent(true)
        }
    }

    private fun finishTouchStream() {
        tapStart = null
        cancelParentFling()
        if (parentScroll != null) {
            parentScroll = null
            nestedScroll.stopNestedScroll()
        }
        if (disallowsParentIntercept) {
            disallowsParentIntercept = false
            parent?.requestDisallowInterceptTouchEvent(false)
        }
    }

    override fun performClick(): Boolean = super.performClick()

    override fun getAccessibilityNodeProvider() = accessibility.provider

    override fun dispatchHoverEvent(event: MotionEvent) =
        accessibility.hover(event) || super.dispatchHoverEvent(event)

    private fun updateAccessibility(token: Long, focus: Int, nodes: IntArray, ranges: FloatArray, strings: Array<String?>) {
        if (token == handle) accessibility.publish(focus, nodes, ranges, strings)
    }

    override fun onCheckIsTextEditor() = surfaceAttached && hasWindowFocus() && editor.active

    override fun onProvideAutofillVirtualStructure(structure: ViewStructure, flags: Int) {
        super.onProvideAutofillVirtualStructure(structure, flags)
        autofillBridge.provide(structure)
    }

    override fun autofill(values: SparseArray<AutofillValue>) {
        autofillBridge.apply(values)
    }

    override fun onCreateInputConnection(outAttrs: EditorInfo) =
        if (onCheckIsTextEditor()) editor.connection(outAttrs) else null

    private fun updateSurface(surface: Surface, width: Int, height: Int) {
        try {
            if (surfaceAttached) {
                syncContentGeometry(handle)
                nativeResize(handle, width, height, density)
            }
            else {
                nativeAttach(handle, surface, width, height, density)
                surfaceAttached = true
                nativeFocus(handle, hasWindowFocus())
            }
            scheduleFrame()
        } catch (error: IllegalStateException) {
            detachSurface()
            report(error)
        }
    }

    private fun syncContentGeometry(token: Long) {
        getLocationInWindow(geometryOrigin)
        val (x, y) = geometryOrigin
        if (!geometryDirty && geometryBounds.left == x && geometryBounds.top == y &&
            geometryBounds.width() == width && geometryBounds.height() == height) return
        val geometry = XRackWindowGeometry.sample(this, imeInsets.current())
        val keyboard = geometry.keyboard
        nativeGeometry(token, geometry.left, geometry.top, geometry.right, geometry.bottom,
            keyboard?.left ?: 0f, keyboard?.top ?: 0f, keyboard?.width() ?: 0f, keyboard?.height() ?: 0f)
        geometryBounds.set(x, y, x + width, y + height)
        geometryDirty = false
    }

    private fun invalidateGeometry() {
        geometryDirty = true
        scheduleFrame()
    }

    private fun syncAppearance(token: Long) {
        if (!appearanceDirty) return
        val next = appearance.sample()
        nativeSystemLocales(token, preferredLocaleTags(context))
        nativeAppearance(
            token, next.textScale, appearance.sampleFontSizes(), next.dark, next.rightToLeft,
            next.increasedContrast, next.boldText, next.reduceMotion,
        )
        appearanceDirty = false
    }

    private fun invalidateAppearance() {
        appearanceDirty = true
        contentMeasureStyle = null
        if (sizeToContent) requestLayout()
        scheduleFrame()
    }

    private fun report(error: IllegalStateException) {
        lastRenderError = error
        onRenderError?.invoke(error)
    }

    private fun detachSurface() {
        nativeViews.forEach(XRackNativeView::detach)
        webViews.forEach(XRackAnchoredWebView::suspend)
        fileDrags.forEach(XRackFileDragSource::suspendDrag)
        fileDrop.detach()
        discardWindowTouches()
        clearHardwareKeys()
        cancelFrame()
        textEditing.dismiss()
        autofillBridge.reset()
        if (surfaceAttached) {
            nativeDetach(handle)
            accessibility.publish(-1, IntArray(0), FloatArray(0), emptyArray())
        }
        surfaceAttached = false
        geometryDirty = true
        appearanceDirty = true
        editor.pauseInput()
        finishTouchStream()
        publishBackMode(0)
    }

    private fun syncClipboard(token: Long) {
        if (!surfaceAttached || token != handle || !hasWindowFocus()) return
        val request = nativeTakeClipboard(token) ?: return
        val content = textEditing.clipboard(request)
        nativeFinishClipboard(token, request.id, content != null, content?.text.orEmpty(), content?.html)
    }

    private fun scheduleFrame(delay: Long = 0, force: Boolean = true) {
        if (!surfaceAttached || !isShown || windowVisibility != View.VISIBLE) return
        forceNextPresentation = forceNextPresentation || force
        val now = SystemClock.uptimeMillis()
        val wait = delay.coerceAtMost(Long.MAX_VALUE - now)
        val deadline = now + wait
        if (frameDeadline?.let { it <= deadline } == true) return
        cancelFrame()
        frameDeadline = deadline
        val choreographer = Choreographer.getInstance()
        if (wait == 0L) choreographer.postFrameCallback(frameCallback)
        else choreographer.postFrameCallbackDelayed(frameCallback, wait)
    }

    private fun cancelFrame() {
        if (frameDeadline != null) Choreographer.getInstance().removeFrameCallback(frameCallback)
        frameDeadline = null
    }

    private fun openHandle(): Long {
        checkUiThread()
        check(handle != 0L) { "Open an XRack component before accessing its properties." }
        return handle
    }

    internal fun checkUiThread() = check(Looper.myLooper() == Looper.getMainLooper()) {
        "Use XRackSurfaceView on the Android main thread."
    }

    private external fun nativeWebOrigin(url: String): String
    private external fun nativeWebMessageScript(origin: String, text: String): String
    private external fun nativeWebPlacement(handle: Long, anchor: String): IntArray?
    private external fun nativeFileDragPlacement(handle: Long, anchor: String): IntArray?
    private external fun nativeViewRegion(handle: Long, anchor: String, output: IntArray): Boolean
    private external fun nativeOpen(path: String, component: String, restoring: ByteArray?, preferredLocales: String): Long
    private external fun nativeOpenChecked(path: String, component: String, restoring: ByteArray?, preferredLocales: String, expectedInterface: String): Long
    private external fun nativeSetLocale(handle: Long, locale: String?)
    private external fun nativeSystemLocales(handle: Long, preferredLocales: String)
    private external fun nativeSaveState(handle: Long, properties: Array<out String>): ByteArray
    private external fun nativeAttach(handle: Long, surface: Surface, width: Int, height: Int, scale: Float)
    private external fun nativeResize(handle: Long, width: Int, height: Int, scale: Float)
    private external fun nativeGeometry(handle: Long, left: Float, top: Float, right: Float, bottom: Float,
                                        keyboardX: Float, keyboardY: Float, keyboardWidth: Float, keyboardHeight: Float)
    private external fun nativeAppearance(
        handle: Long, textScale: Float, fontSizes: FloatArray?, dark: Boolean, rightToLeft: Boolean,
        increasedContrast: Boolean, boldText: Boolean, reduceMotion: Boolean,
    )
    private external fun nativePauseFrameAnimations(handle: Long)
    private external fun nativeTakeDialog(handle: Long): XRackDialogRequest?
    private external fun nativeDialogIsCurrent(handle: Long, id: Long): Boolean
    private external fun nativeFinishDialog(handle: Long, id: Long, code: Int, files: Array<String>, error: String): Boolean
    private external fun nativeTrimRenderCaches(handle: Long)
    private external fun nativeDetach(handle: Long)
    private external fun nativeClose(handle: Long)
    private external fun nativeHasFileDropTargets(handle: Long): Boolean
    private external fun nativeOfferFileDrop(handle: Long, sequence: Long, x: Float, y: Float, drop: Boolean): Boolean
    private external fun nativeLeaveFileDrop(handle: Long, sequence: Long)
    private external fun nativeFinishFileDrop(handle: Long, sequence: Long, paths: Array<String>, error: String?): Boolean
    private external fun nativePresentAtAnimationRate(handle: Long, force: Boolean, framesPerSecond: Int): Long
    private external fun nativeProfileDisplayFrame(handle: Long, force: Boolean, framesPerSecond: Int, stages: LongArray): Long
    private external fun nativeSubmittedFrameCount(handle: Long): Long
    private external fun nativeContact(
        handle: Long, phase: Int, id: Int, x: Float, y: Float, touch: Boolean, scroll: FloatArray?,
        ageMillis: Long,
    ): Int
    private external fun nativeTouchScrollPolicy(handle: Long, id: Int): Int
    private external fun nativeSetTouchScrollAxes(handle: Long, id: Int, axes: Int)
    private external fun nativeTakeScrollFling(handle: Long, id: Int, motion: FloatArray): Int
    private external fun nativeMeasureContent(
        handle: Long, width: Float, height: Float, exact: Int, textScale: Float,
        fontSizes: FloatArray?, bold: Boolean, output: FloatArray,
    ): Boolean
    private external fun nativeCancelScrollFling(handle: Long, id: Int)
    private external fun nativeCancelContacts(handle: Long)
    private external fun nativeBeginTextMenu(handle: Long, x: Float, y: Float): XRackTextMenu?
    private external fun nativeTakeTextMenu(handle: Long): XRackTextMenu?
    private external fun nativeTextMenuIsCurrent(handle: Long, session: Long): Boolean
    private external fun nativeTextMenuAction(handle: Long, session: Long, command: Int): Boolean
    private external fun nativeDismissTextMenu(handle: Long, session: Long)
    private external fun nativeTakeClipboard(handle: Long): XRackClipboardRequest?
    private external fun nativeFinishClipboard(handle: Long, id: Long, success: Boolean, text: String, html: String?)
    private external fun nativeBackMode(handle: Long): Int
    private external fun nativeBackGesture(handle: Long, phase: Int, progress: Float)
    private external fun nativeHandleBack(handle: Long): Boolean
    private external fun nativeFocus(handle: Long, focused: Boolean)
    private external fun nativeApplicationState(handle: Long, state: Int, notify: Boolean)
    private external fun nativeResetAccessibility(handle: Long)
    private external fun nativePublishAccessibility(handle: Long)
    private external fun nativeAccessibilityAction(handle: Long, id: Int, code: Int, value: String?, progress: Float): Boolean
    private external fun nativeEditor(handle: Long): XRackEditorState?
    private external fun nativeAutofillFields(handle: Long): Array<XRackAutofillField>
    private external fun nativeAutofillText(handle: Long, id: Int, text: String): Boolean
    private external fun nativeText(handle: Long, session: Long, expected: String, text: String,
                                    anchor: Int, caret: Int, markedStart: Int, markedEnd: Int): Boolean
    private external fun nativeEditorAction(handle: Long, session: Long, action: Int): Boolean
    private external fun nativeKey(handle: Long, key: String, text: String, modifiers: Int,
                                   pressed: Boolean, repeat: Boolean): Boolean
    private external fun nativeCancelKeys(handle: Long)
    private external fun nativeGetValue(handle: Long, property: String): Any
    private external fun nativeSetValue(handle: Long, property: String, value: Any)
    private external fun nativeInvoke(handle: Long, name: String, arguments: Array<Any>): Any?
    private external fun nativeOn(handle: Long, name: String, callback: XRackHostCallback, subscription: Long)
    private external fun nativeObserve(handle: Long, name: String, subscription: Long, wake: Runnable)
    private external fun nativeReadObservation(handle: Long, subscription: Long): Any
    private external fun nativeDisconnect(handle: Long, subscription: Long)
    private external fun nativeModelCount(handle: Long, property: String): Int
    private external fun nativeModelRow(handle: Long, property: String, index: Int): Any
    private external fun nativeModelKey(handle: Long, property: String, index: Int): LongArray
    private external fun nativeModelIndexOfKey(handle: Long, property: String, model: Long, row: Long, scope: Long): Int
    private external fun nativeModelEdit(handle: Long, property: String, operation: Int, index: Int,
                                         destination: Int, row: Any?)
}

/** Model edits mutate rows in place and keep the identities of existing rows. */
class XRackRecordModel internal constructor(view: XRackSurfaceView, private val token: Long, private val property: String) {
    private val owner = WeakReference(view)
    private fun view() = checkNotNull(owner.get()) { "XRack surface view was released" }

    fun count() = view().modelCount(token, property)
    fun row(index: Int) = view().modelRow(token, property, index)
    fun key(index: Int) = view().modelKey(token, property, index)
    fun indexOf(key: XRackRowKey) = view().modelIndexOf(token, property, key)

    fun append(row: XRackValue.Record) = insert(count(), row)
    fun insert(index: Int, row: XRackValue.Record) = view().modelEdit(token, property, 0, index, 0, row)
    fun replace(index: Int, row: XRackValue.Record) = view().modelEdit(token, property, 1, index, 0, row)
    fun remove(index: Int) = view().modelEdit(token, property, 2, index, 0, null)
    fun move(from: Int, to: Int) = view().modelEdit(token, property, 3, from, to, null)
}

/** Close explicitly or use the connection in a use block. A closed view disconnects all slots. */
class XRackConnection internal constructor(
    private val owner: WeakReference<XRackSurfaceView>,
    private val id: Long,
) : AutoCloseable {
    val isConnected: Boolean get() = owner.get()?.hasSubscription(id) == true
    fun disconnect() { owner.get()?.disconnectSubscription(id) }
    override fun close() = disconnect()
}
