package dev.xrack.platform

import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.view.MotionEvent
import android.view.View
import android.view.accessibility.AccessibilityEvent as Event
import android.view.accessibility.AccessibilityManager
import android.view.accessibility.AccessibilityNodeInfo as Info
import android.view.accessibility.AccessibilityNodeProvider

internal interface XRackAccessibilityActions {
    fun enabled(active: Boolean)
    fun perform(id: Int, code: Int, value: String?, progress: Float): Boolean
    fun select(id: Int, value: String, anchor: Int, focus: Int): Boolean = false
    fun traverse(id: Int, value: String, start: Int, end: Int, granularity: Int, forward: Boolean, extend: Boolean): Boolean = false
}

internal class XRackAccessibility(activity: XRackActivity, val token: Long) : View(activity) {
    private val bridge = XRackAccessibilityBridge(this, true, object : XRackAccessibilityActions {
        override fun enabled(active: Boolean) = activity.accessibilityEnabled(token, active)
        override fun perform(id: Int, code: Int, value: String?, progress: Float) =
            activity.accessibilityAction(token, id, code, value, progress)
        override fun select(id: Int, value: String, anchor: Int, focus: Int) =
            activity.accessibilitySetSelection(token, id, value, anchor, focus)
        override fun traverse(id: Int, value: String, start: Int, end: Int, granularity: Int, forward: Boolean, extend: Boolean) =
            activity.accessibilityTraverseText(token, id, value, start, end, granularity, forward, extend)
    })

    init {
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_YES
        isFocusable = false
        isClickable = false
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        bridge.attach()
    }

    override fun onDetachedFromWindow() {
        bridge.detach()
        super.onDetachedFromWindow()
    }

    override fun getAccessibilityNodeProvider() = bridge.provider
    override fun dispatchHoverEvent(event: MotionEvent) = bridge.hover(event) || super.dispatchHoverEvent(event)
    fun publish(inputFocus: Int, data: IntArray, ranges: FloatArray, strings: Array<String?>) =
        bridge.publish(inputFocus, data, ranges, strings)
    fun publishTraversal(id: Int, start: Int, end: Int, granularity: Int, forward: Boolean) =
        bridge.publishTraversal(id, start, end, granularity, forward)
}

/** Projects the same native node provider into a window overlay or an embedded View. */
@Suppress("DEPRECATION")
internal class XRackAccessibilityBridge(
    private val view: View,
    private val rootCoordinates: Boolean,
    private val actions: XRackAccessibilityActions,
) {
    private companion object {
        // Node and action flags mirror the Rust accessibility bridge.
        const val CLICK = 1
        const val FOCUS = 2
        const val SET_TEXT = 4
        const val SET_PROGRESS = 8
        const val UP = 16
        const val DOWN = 32
        const val LEFT = 64
        const val RIGHT = 128
        const val INCREMENT = 256
        const val DECREMENT = 512
        const val SET_SELECTION = 1024
        const val COPY = 2048
        const val CUT = 4096
        const val PASTE = 8192
        const val EXPAND = 16384
        const val COLLAPSE = 32768
        const val TEXT_GRANULARITIES = Info.MOVEMENT_GRANULARITY_CHARACTER or Info.MOVEMENT_GRANULARITY_WORD
        const val DISABLED = 1
        const val CHECKABLE = 2
        const val CHECKED = 4
        const val SELECTED = 8
        const val PASSWORD = 16
        const val MULTILINE = 32
        const val MIXED = 64
        const val HEADING = 128
        const val HIERARCHICAL = 256
        const val EXPANDABLE = 512
        const val EXPANDED = 1024
        const val LIVE_POLITE = 2048
        const val LIVE_ASSERTIVE = 4096
        const val LIVE_CONTENT_CHANGES = Event.CONTENT_CHANGE_TYPE_TEXT or Event.CONTENT_CHANGE_TYPE_CONTENT_DESCRIPTION
        const val HOST = AccessibilityNodeProvider.HOST_VIEW_ID

        fun isTextBoundary(value: String, offset: Int): Boolean =
            offset in 0..value.length && (offset == 0 || offset == value.length ||
                !Character.isSurrogatePair(value[offset - 1], value[offset]))
    }

    private val manager = checkNotNull(view.context.getSystemService(AccessibilityManager::class.java))
    private val listener = AccessibilityManager.AccessibilityStateChangeListener(::setActive)
    val provider: AccessibilityNodeProvider = Provider()
    private var snapshot = Snapshot()
    var active = false
        private set
    private var accessibilityFocus = HOST
    private var hovered = HOST

    fun attach() {
        manager.addAccessibilityStateChangeListener(listener)
        setActive(manager.isEnabled)
    }

    fun detach() {
        manager.removeAccessibilityStateChangeListener(listener)
        setActive(false)
    }

    private fun setActive(enabled: Boolean) {
        if (active == enabled) return
        active = enabled
        if (!enabled) {
            snapshot = Snapshot()
            accessibilityFocus = HOST
            hovered = HOST
        }
        actions.enabled(enabled)
    }

    fun publish(inputFocus: Int, data: IntArray, ranges: FloatArray, strings: Array<String?>) {
        if (!active) return
        // A game may redraw every frame without changing any accessible
        // content. Repeated window invalidations keep accessibility services
        // busy indefinitely. Selection, order, focus and bounds all matter.
        if (snapshot.matches(inputFocus, data, ranges, strings)) return
        val next = Snapshot(inputFocus, data, ranges, strings)
        if (accessibilityFocus != HOST && accessibilityFocus !in next.rows) {
            send(accessibilityFocus, Event.TYPE_VIEW_ACCESSIBILITY_FOCUS_CLEARED)
            accessibilityFocus = HOST
        }
        if (hovered != HOST && hovered !in next.rows) {
            send(hovered, Event.TYPE_VIEW_HOVER_EXIT)
            hovered = HOST
        }
        val previous = snapshot
        snapshot = next
        send(HOST, Event.TYPE_WINDOW_CONTENT_CHANGED)
        for ((id, after) in next.rows) {
            val before = previous.rows[id] ?: continue
            publishLiveChanges(id, before, after)
            if (before.scrollX != after.scrollX || before.scrollY != after.scrollY) sendScroll(id, before, after)
            if (after.selectionStart >= 0 && after.selectionEnd >= 0 &&
                (before.selectionStart != after.selectionStart || before.selectionEnd != after.selectionEnd)
            ) sendSelection(id, after)
            if (Build.VERSION.SDK_INT >= 30 && (before.flags xor after.flags) and (EXPANDABLE or EXPANDED) != 0) {
                send(id, Event.TYPE_WINDOW_CONTENT_CHANGED, Event.CONTENT_CHANGE_TYPE_STATE_DESCRIPTION)
            }
        }
    }

    private fun publishLiveChanges(id: Int, before: Row, after: Row) {
        if (after.liveRegion == View.ACCESSIBILITY_LIVE_REGION_NONE) return
        var changes = 0
        if (after.accessibleText != before.accessibleText && !after.accessibleText.isNullOrBlank()) {
            changes = changes or Event.CONTENT_CHANGE_TYPE_TEXT
        }
        if (after.accessibleDescription != before.accessibleDescription && !after.accessibleDescription.isNullOrBlank()) {
            changes = changes or Event.CONTENT_CHANGE_TYPE_CONTENT_DESCRIPTION
        }
        if (changes != 0) send(id, Event.TYPE_WINDOW_CONTENT_CHANGED, changes)
    }

    private fun sendScroll(id: Int, before: Row, after: Row) {
        if (view.parent == null) return
        val event = Event.obtain(Event.TYPE_VIEW_SCROLLED).apply {
            packageName = view.context.packageName
            className = after.className
            setSource(view, id)
            isScrollable = true
            scrollX = after.scrollX
            scrollY = after.scrollY
            maxScrollX = after.maxScrollX
            maxScrollY = after.maxScrollY
            if (Build.VERSION.SDK_INT >= 28) {
                scrollDeltaX = after.scrollX - before.scrollX
                scrollDeltaY = after.scrollY - before.scrollY
            }
        }
        dispatchAccessibilityEvent(event)
    }

    private fun sendSelection(id: Int, row: Row) {
        if (view.parent == null) return
        val event = Event.obtain(Event.TYPE_VIEW_TEXT_SELECTION_CHANGED).apply {
            packageName = view.context.packageName
            className = row.className
            setSource(view, id)
            isEnabled = row.flags and DISABLED == 0
            fromIndex = row.selectionStart
            toIndex = row.selectionEnd
            val selection = row.value.orEmpty()
            itemCount = selection.length
            text.add(selection)
        }
        dispatchAccessibilityEvent(event)
    }

    fun publishTraversal(id: Int, start: Int, end: Int, granularity: Int, forward: Boolean) {
        val row = snapshot.rows[id] ?: return
        val value = row.value ?: return
        if (!active || view.parent == null) return
        val event = Event.obtain(Event.TYPE_VIEW_TEXT_TRAVERSED_AT_MOVEMENT_GRANULARITY).apply {
            packageName = view.context.packageName
            className = row.className
            setSource(view, id)
            isEnabled = row.flags and DISABLED == 0
            fromIndex = start
            toIndex = end
            itemCount = value.length
            movementGranularity = granularity
            action = if (forward) Info.ACTION_NEXT_AT_MOVEMENT_GRANULARITY else Info.ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY
            text.add(value)
        }
        dispatchAccessibilityEvent(event)
    }

    fun hover(event: MotionEvent): Boolean {
        if (!active || !manager.isTouchExplorationEnabled) return false
        val next = if (event.actionMasked == MotionEvent.ACTION_HOVER_EXIT) {
            HOST
        } else {
            val origin = IntArray(2)
            (if (rootCoordinates) view.rootView else view).getLocationOnScreen(origin)
            snapshot.hit(HOST, event.rawX.toInt() - origin[0], event.rawY.toInt() - origin[1])
        }
        if (hovered != next) {
            if (hovered != HOST) send(hovered, Event.TYPE_VIEW_HOVER_EXIT)
            if (next != HOST) send(next, Event.TYPE_VIEW_HOVER_ENTER)
            hovered = next
        }
        return true
    }

    private fun send(id: Int, type: Int, contentChange: Int = Event.CONTENT_CHANGE_TYPE_SUBTREE) {
        if (view.parent == null) return
        val event = Event.obtain(type).apply {
            packageName = view.context.packageName
            setSource(view, id)
            if (type == Event.TYPE_WINDOW_CONTENT_CHANGED) contentChangeTypes = contentChange
            snapshot.rows[id]?.let { row ->
                className = row.className
                isEnabled = row.flags and DISABLED == 0
                if (type == Event.TYPE_WINDOW_CONTENT_CHANGED && contentChange and LIVE_CONTENT_CHANGES != 0) {
                    row.accessibleText?.let(text::add)
                    contentDescription = row.accessibleDescription
                } else {
                    contentDescription = row.label
                }
            }
        }
        dispatchAccessibilityEvent(event)
    }

    private fun dispatchAccessibilityEvent(event: Event) {
        val owner = view.parent ?: return
        if (!manager.isEnabled) return
        try {
            owner.requestSendAccessibilityEvent(view, event)
        } catch (error: IllegalStateException) {
            // Accessibility may be disabled before the saved listener is called.
            if (manager.isEnabled) throw error
        }
    }

    private inner class Provider : AccessibilityNodeProvider() {
        override fun createAccessibilityNodeInfo(id: Int): Info? {
            if (id == HOST) {
                return Info.obtain(view).also { info ->
                    view.onInitializeAccessibilityNodeInfo(info)
                    addChildren(info, HOST)
                }
            }
            val row = snapshot.rows[id] ?: return null
            return Info.obtain().apply {
                setSource(view, id)
                if (row.parent == HOST) setParent(view) else setParent(view, row.parent)
                packageName = view.context.packageName
                className = row.className
                isEnabled = row.flags and DISABLED == 0
                isCheckable = row.flags and CHECKABLE != 0
                isChecked = row.flags and CHECKED != 0
                isSelected = row.flags and SELECTED != 0
                isPassword = row.flags and PASSWORD != 0
                isMultiLine = row.flags and MULTILINE != 0
                text = row.accessibleText
                contentDescription = row.accessibleDescription
                liveRegion = row.liveRegion
                if (Build.VERSION.SDK_INT >= 28) isHeading = row.flags and HEADING != 0
                if (Build.VERSION.SDK_INT >= 30) {
                    if (row.flags and MIXED != 0) stateDescription = view.context.getString(R.string.xrack_mixed)
                    if (row.flags and EXPANDABLE != 0) {
                        stateDescription = view.context.getString(
                            if (row.flags and EXPANDED != 0) R.string.xrack_expanded else R.string.xrack_collapsed
                        )
                    }
                }
                val relative = Rect(row.bounds)
                snapshot.rows[row.parent]?.let { relative.offset(-it.bounds.left, -it.bounds.top) }
                setBoundsInParent(relative)
                val origin = IntArray(2)
                (if (rootCoordinates) view.rootView else view).getLocationOnScreen(origin)
                val screen = Rect(row.bounds).apply { offset(origin[0], origin[1]) }
                setBoundsInScreen(screen)
                isVisibleToUser = view.isShown && !screen.isEmpty
                isFocusable = row.actions and FOCUS != 0
                isFocused = snapshot.focus == id
                isAccessibilityFocused = accessibilityFocus == id
                isClickable = row.actions and CLICK != 0
                isEditable = row.actions and SET_TEXT != 0
                if (row.selectionStart >= 0 && row.selectionEnd >= 0) {
                    setTextSelection(row.selectionStart, row.selectionEnd)
                }
                isScrollable = row.actions and (UP or DOWN or LEFT or RIGHT) != 0
                if (row.rowCount >= 0 && row.columnCount >= 0) {
                    collectionInfo = Info.CollectionInfo.obtain(
                        row.rowCount, row.columnCount, row.flags and HIERARCHICAL != 0, row.selection,
                    )
                }
                if (row.rowIndex >= 0 && row.columnIndex >= 0) {
                    collectionItemInfo = Info.CollectionItemInfo.obtain(
                        row.rowIndex, 1, row.columnIndex, 1, row.flags and HEADING != 0,
                        row.flags and SELECTED != 0,
                    )
                }
                if (row.valueNumber.isFinite() && row.minimum < row.maximum) {
                    rangeInfo = Info.RangeInfo.obtain(Info.RangeInfo.RANGE_TYPE_FLOAT, row.minimum, row.maximum, row.valueNumber)
                }
                addAction(if (accessibilityFocus == id) Info.ACTION_CLEAR_ACCESSIBILITY_FOCUS else Info.ACTION_ACCESSIBILITY_FOCUS)
                if (row.actions and FOCUS != 0) addAction(Info.ACTION_FOCUS)
                if (row.actions and CLICK != 0) addAction(Info.ACTION_CLICK)
                if (row.actions and SET_TEXT != 0) addAction(Info.ACTION_SET_TEXT)
                if (row.actions and SET_SELECTION != 0) addAction(Info.ACTION_SET_SELECTION)
                if (row.canTraverseText()) {
                    movementGranularities = TEXT_GRANULARITIES
                    addAction(Info.ACTION_NEXT_AT_MOVEMENT_GRANULARITY)
                    addAction(Info.ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY)
                }
                if (row.actions and COPY != 0) addAction(Info.ACTION_COPY)
                if (row.actions and CUT != 0) addAction(Info.ACTION_CUT)
                if (row.actions and PASTE != 0) addAction(Info.ACTION_PASTE)
                if (row.actions and EXPAND != 0) addAction(Info.ACTION_EXPAND)
                if (row.actions and COLLAPSE != 0) addAction(Info.ACTION_COLLAPSE)
                if (row.actions and SET_PROGRESS != 0) addAction(Info.AccessibilityAction.ACTION_SET_PROGRESS)
                if (row.actions and (DOWN or RIGHT or INCREMENT) != 0) addAction(Info.ACTION_SCROLL_FORWARD)
                if (row.actions and (UP or LEFT or DECREMENT) != 0) addAction(Info.ACTION_SCROLL_BACKWARD)
                if (row.actions and UP != 0) addAction(Info.AccessibilityAction.ACTION_SCROLL_UP)
                if (row.actions and DOWN != 0) addAction(Info.AccessibilityAction.ACTION_SCROLL_DOWN)
                if (row.actions and LEFT != 0) addAction(Info.AccessibilityAction.ACTION_SCROLL_LEFT)
                if (row.actions and RIGHT != 0) addAction(Info.AccessibilityAction.ACTION_SCROLL_RIGHT)
                addChildren(this, id)
            }
        }

        private fun addChildren(info: Info, id: Int) {
            for (child in snapshot.children(id)) info.addChild(view, child)
        }

        override fun findFocus(focusType: Int): Info? {
            val id = if (focusType == Info.FOCUS_ACCESSIBILITY) accessibilityFocus else snapshot.focus
            return if (id == HOST) null else createAccessibilityNodeInfo(id)
        }

        override fun performAction(id: Int, action: Int, arguments: Bundle?): Boolean {
            if (id == HOST) return view.performAccessibilityAction(action, arguments)
            val row = snapshot.rows[id] ?: return false
            if (action == Info.ACTION_ACCESSIBILITY_FOCUS && accessibilityFocus != id) {
                if (accessibilityFocus != HOST) send(accessibilityFocus, Event.TYPE_VIEW_ACCESSIBILITY_FOCUS_CLEARED)
                accessibilityFocus = id
                send(id, Event.TYPE_VIEW_ACCESSIBILITY_FOCUSED)
                return true
            }
            if (action == Info.ACTION_CLEAR_ACCESSIBILITY_FOCUS && accessibilityFocus == id) {
                accessibilityFocus = HOST
                send(id, Event.TYPE_VIEW_ACCESSIBILITY_FOCUS_CLEARED)
                return true
            }
            if (action == Info.ACTION_SET_SELECTION) {
                if (row.actions and SET_SELECTION == 0) return false
                val value = row.value.orEmpty()
                var anchor = arguments?.getInt(Info.ACTION_ARGUMENT_SELECTION_START_INT, -1) ?: -1
                var focus = arguments?.getInt(Info.ACTION_ARGUMENT_SELECTION_END_INT, -1) ?: -1
                if (anchor == -1 && focus == -1) {
                    focus = if (row.selectionEnd >= 0) row.selectionEnd else value.length
                    anchor = focus
                }
                if (!isTextBoundary(value, anchor) || !isTextBoundary(value, focus)) return false
                return actions.select(id, value, anchor, focus)
            }
            if (action == Info.ACTION_NEXT_AT_MOVEMENT_GRANULARITY || action == Info.ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY) {
                val value = row.value ?: return false
                if (!row.canTraverseText() || arguments == null) return false
                return actions.traverse(
                    id, value, row.selectionStart, row.selectionEnd,
                    arguments.getInt(Info.ACTION_ARGUMENT_MOVEMENT_GRANULARITY_INT),
                    action == Info.ACTION_NEXT_AT_MOVEMENT_GRANULARITY,
                    arguments.getBoolean(Info.ACTION_ARGUMENT_EXTEND_SELECTION_BOOLEAN),
                )
            }
            val code = when (action) {
                Info.ACTION_CLICK -> CLICK
                Info.ACTION_FOCUS -> FOCUS
                Info.ACTION_SET_TEXT -> SET_TEXT
                Info.ACTION_COPY -> COPY
                Info.ACTION_CUT -> CUT
                Info.ACTION_PASTE -> PASTE
                Info.ACTION_EXPAND -> EXPAND
                Info.ACTION_COLLAPSE -> COLLAPSE
                Info.ACTION_SCROLL_FORWARD -> Integer.lowestOneBit(row.actions and (DOWN or RIGHT or INCREMENT))
                Info.ACTION_SCROLL_BACKWARD -> Integer.lowestOneBit(row.actions and (UP or LEFT or DECREMENT))
                Info.AccessibilityAction.ACTION_SET_PROGRESS.id -> SET_PROGRESS
                Info.AccessibilityAction.ACTION_SCROLL_UP.id -> UP
                Info.AccessibilityAction.ACTION_SCROLL_DOWN.id -> DOWN
                Info.AccessibilityAction.ACTION_SCROLL_LEFT.id -> LEFT
                Info.AccessibilityAction.ACTION_SCROLL_RIGHT.id -> RIGHT
                else -> 0
            }
            if (code == 0 || row.actions and code == 0) return false
            val value = if (code == SET_TEXT) {
                arguments?.getCharSequence(Info.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE)?.toString() ?: return false
            } else null
            val progress = if (code == SET_PROGRESS) {
                arguments?.getFloat(Info.ACTION_ARGUMENT_PROGRESS_VALUE, Float.NaN) ?: Float.NaN
            } else Float.NaN
            val delivered = actions.perform(id, code, value, progress)
            if (delivered && code == CLICK) send(id, Event.TYPE_VIEW_CLICKED)
            return delivered
        }
    }

    private class Row(index: Int, data: IntArray, ranges: FloatArray, strings: Array<String?>) {
        companion object {
            const val STRIDE = 15
            const val RANGE_STRIDE = 7
        }

        private val start = index * STRIDE
        val parent = data[start + 1]
        val flags = data[start + 2]
        val actions = data[start + 3]
        val bounds = Rect(data[start + 4], data[start + 5], data[start + 6], data[start + 7])
        val rowCount = data[start + 8]
        val columnCount = data[start + 9]
        val rowIndex = data[start + 10]
        val columnIndex = data[start + 11]
        val selection = data[start + 12]
        val selectionStart = data[start + 13]
        val selectionEnd = data[start + 14]
        val className = strings[index * 4]
        val label = strings[index * 4 + 1]
        val value = strings[index * 4 + 2]
        val description = strings[index * 4 + 3]
        val accessibleText = value ?: label
        val accessibleDescription = if (value == null) description else label
        val liveRegion = when {
            flags and LIVE_ASSERTIVE != 0 -> View.ACCESSIBILITY_LIVE_REGION_ASSERTIVE
            flags and LIVE_POLITE != 0 -> View.ACCESSIBILITY_LIVE_REGION_POLITE
            else -> View.ACCESSIBILITY_LIVE_REGION_NONE
        }
        private val range = index * RANGE_STRIDE
        val minimum = ranges[range]
        val maximum = ranges[range + 1]
        val valueNumber = ranges[range + 2]
        val scrollX = Math.round(ranges[range + 3])
        val scrollY = Math.round(ranges[range + 4])
        val maxScrollX = Math.round(ranges[range + 5])
        val maxScrollY = Math.round(ranges[range + 6])

        fun canTraverseText() = actions and SET_SELECTION != 0 && !value.isNullOrEmpty()
    }

    private class Snapshot(
        val focus: Int = HOST,
        private val data: IntArray = intArrayOf(),
        private val ranges: FloatArray = floatArrayOf(),
        private val strings: Array<String?> = emptyArray(),
    ) {
        val rows = HashMap<Int, Row>()
        private val children = HashMap<Int, MutableList<Int>>()

        // JNI publishes fresh immutable arrays. FloatArray.contentEquals
        // treats the NaN sentinels for missing ranges as equal.
        fun matches(nextFocus: Int, nodes: IntArray, values: FloatArray, text: Array<String?>): Boolean =
            focus == nextFocus && data.contentEquals(nodes) && ranges.contentEquals(values) && strings.contentEquals(text)

        init {
            for (index in 0 until data.size / Row.STRIDE) {
                val id = data[index * Row.STRIDE]
                val row = Row(index, data, ranges, strings)
                rows[id] = row
                children.getOrPut(row.parent, ::ArrayList).add(id)
            }
        }

        fun children(id: Int): List<Int> = children[id].orEmpty()

        fun hit(id: Int, x: Int, y: Int): Int {
            for (child in children(id).asReversed()) {
                val row = rows.getValue(child)
                if (row.bounds.contains(x, y)) {
                    val hit = hit(child, x, y)
                    if (hit != HOST) return hit
                    if (row.label != null || row.value != null || row.actions != 0) return child
                }
            }
            return HOST
        }
    }
}
