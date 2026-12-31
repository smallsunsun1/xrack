package dev.xrack.platform

import android.graphics.Rect
import android.os.Build
import android.text.Editable
import android.text.InputType
import android.text.Selection
import android.text.SpannableStringBuilder
import android.util.SparseArray
import android.view.KeyEvent
import android.view.View
import android.view.ViewStructure
import android.view.WindowInsets
import android.view.autofill.AutofillValue
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import kotlin.math.roundToInt

internal fun hideXrackKeyboard(view: View) {
    if (Build.VERSION.SDK_INT >= 30) {
        view.windowInsetsController?.hide(WindowInsets.Type.ime())
    } else {
        view.context.getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(view.windowToken, 0)
    }
}

internal class XRackTextInput(private val activity: XRackActivity) : View(activity) {
    private val value = SpannableStringBuilder()
    // This served view is 1x1. Caret positions are relative to NativeActivity's content.
    private val cursor = XRackCursorUpdates(this, value, checkNotNull(activity.findViewById<View>(android.R.id.content)))
    private var token = 0L
    private var epoch = 0L
    private var serial = 0L
    private var inputType = 0
    private var action = 0
    private var sensitive = false
    private var active = false
    private var scrollDismissed = false
    private var originalSelection = ""
    private var systemToken = 0L
    private var geometryToken = 0L
    private var imeTop = Int.MIN_VALUE
    private val imeInsets = XRackImeInsets(this) { publishWindowInsets(rootWindowInsets) }
    private val systemInsets = Rect(-1, -1, -1, -1)
    private var autofillFields = emptyArray<XRackAutofillField>()
    private val autofillBridge = XRackAutofill(this, true, { autofillFields }) { changes ->
        if (systemToken != 0L && isShown) {
            activity.autofillText(
                systemToken,
                IntArray(changes.size) { changes[it].first },
                Array(changes.size) { changes[it].second },
            )
        }
    }

    init {
        isFocusable = false
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        importantForAutofill = IMPORTANT_FOR_AUTOFILL_YES
        viewTreeObserver.addOnGlobalLayoutListener { publishWindowInsets(rootWindowInsets) }
    }

    override fun onApplyWindowInsets(insets: WindowInsets): WindowInsets {
        publishWindowInsets(insets)
        return super.onApplyWindowInsets(insets)
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        imeInsets.attach()
    }

    override fun onDetachedFromWindow() {
        cursor.reset()
        imeInsets.detach()
        super.onDetachedFromWindow()
    }

    fun watchInsets(token: Long) {
        if (systemToken != token) {
            autofillBridge.reset()
            autofillFields = emptyArray()
        }
        systemToken = token
        publishWindowInsets(rootWindowInsets)
    }

    @Suppress("DEPRECATION")
    private fun publishWindowInsets(fallback: WindowInsets?) {
        val insets = imeInsets.current(fallback)
        if (systemToken <= 0 || insets == null) return
        val root = rootView
        var top = -1
        var left = -1
        var status = -1
        var right = -1
        var navigation = -1
        if (Build.VERSION.SDK_INT >= 30) {
            val keyboard = WindowInsets.Type.ime()
            val bottom = insets.getInsets(keyboard).bottom
            if (bottom > 0) top = (activity.windowManager.currentWindowMetrics.bounds.height() - bottom).coerceAtLeast(0)
            if (Build.VERSION.SDK_INT >= 35 && activity.applicationInfo.targetSdkVersion >= 35) {
                val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
                left = bars.left
                status = bars.top
                right = bars.right
                navigation = bars.bottom
            }
        } else {
            val visible = Rect()
            root.getWindowVisibleDisplayFrame(visible)
            val origin = IntArray(2)
            root.getLocationOnScreen(origin)
            val bottom = root.height - (visible.bottom - origin[1])
            val margin = (80 * resources.displayMetrics.density).roundToInt()
            if (bottom > insets.stableInsetBottom + margin) top = (visible.bottom - origin[1]).coerceAtLeast(0)
        }
        if (geometryToken != systemToken || imeTop != top || systemInsets.left != left ||
            systemInsets.top != status || systemInsets.right != right || systemInsets.bottom != navigation
        ) {
            geometryToken = systemToken
            imeTop = top
            systemInsets.set(left, status, right, navigation)
            activity.windowInsets(systemToken, top, left, status, right, navigation)
        }
    }

    fun sync(
        newToken: Long, newEpoch: Long, acknowledged: Long, text: String,
        start: Int, end: Int, type: Int, imeAction: Int, assistance: Int, privateText: Boolean, enabled: Boolean,
        reopenKeyboard: Boolean,
    ) {
        if (newToken < token || (newToken == token && newEpoch < epoch)) return
        val changed = token != newToken || epoch != newEpoch
        if (reopenKeyboard || token != newToken || !enabled) scrollDismissed = false
        if (!enabled) {
            val hide = active && hasWindowFocus() && hasFocus()
            token = newToken
            epoch = newEpoch
            active = false
            cursor.reset()
            originalSelection = ""
            BaseInputConnection.removeComposingSpans(value)
            value.clear()
            // Clear eligibility to receive focus as well as the current focus.
            isFocusable = false
            if (hide) manager().hideSoftInputFromWindow(windowToken, 0)
            publishWindowInsets(rootWindowInsets)
            return
        }
        if (!changed && (acknowledged != serial || composing())) return
        val assistedType = xrackAssistedInputType(type, assistance)
        val restart = changed || inputType != assistedType || action != imeAction || sensitive != privateText
        token = newToken
        epoch = newEpoch
        inputType = assistedType
        action = imeAction
        sensitive = privateText
        active = true
        if (changed) {
            serial = 0
            BaseInputConnection.removeComposingSpans(value)
            originalSelection = ""
        }
        if (value.toString() != text) value.replace(0, value.length, text)
        Selection.setSelection(value, minOf(start, value.length), minOf(end, value.length))
        isFocusableInTouchMode = true
        requestFocus()
        if (restart) {
            cursor.reset()
            manager().restartInput(this)
        }
        if (changed && !scrollDismissed) manager().showSoftInput(this, InputMethodManager.SHOW_IMPLICIT)
        updateSelection()
        if (changed) {
            publishWindowInsets(rootWindowInsets)
            requestApplyInsets()
        }
    }

    private fun manager() = checkNotNull(context.getSystemService(InputMethodManager::class.java))

    fun dismissKeyboardForScroll() {
        if (!active || !hasFocus() || !hasWindowFocus() || composing()) return
        val visible = if (Build.VERSION.SDK_INT >= 30) {
            rootWindowInsets?.isVisible(WindowInsets.Type.ime()) == true || imeTop >= 0
        } else imeTop >= 0
        if (!visible || scrollDismissed) return
        scrollDismissed = true
        manager().hideSoftInputFromWindow(windowToken, 0)
    }

    override fun onCheckIsTextEditor() = active

    fun syncAutofill(fields: Array<XRackAutofillField>) {
        autofillFields = fields
        autofillBridge.sync(fields.any(XRackAutofillField::focused))
    }

    override fun onProvideAutofillVirtualStructure(structure: ViewStructure, flags: Int) {
        super.onProvideAutofillVirtualStructure(structure, flags)
        autofillBridge.provide(structure)
    }

    override fun autofill(values: SparseArray<AutofillValue>) {
        autofillBridge.apply(values)
    }

    fun placeCursor(source: Long, version: Long, acknowledged: Long, x: Float, y: Float, height: Float) {
        if (active && token == source && epoch == version && serial == acknowledged) {
            cursor.place(x, y, height, sensitive)
        }
    }

    override fun onCreateInputConnection(info: EditorInfo): InputConnection? {
        if (!active) return null
        info.inputType = inputType
        info.imeOptions = action or EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN
        if (sensitive) info.imeOptions = info.imeOptions or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
        info.initialSelStart = Selection.getSelectionStart(value)
        info.initialSelEnd = Selection.getSelectionEnd(value)
        if (Build.VERSION.SDK_INT >= 30 && !sensitive) info.setInitialSurroundingText(value)
        return Connection(epoch)
    }

    private fun composing() = BaseInputConnection.getComposingSpanStart(value) >= 0
    private fun selectionStart() = Selection.getSelectionStart(value)
    private fun selectionEnd() = Selection.getSelectionEnd(value)

    private fun captureSelection() {
        if (!composing()) {
            val start = selectionStart().coerceAtLeast(0)
            val end = selectionEnd().coerceAtLeast(0)
            originalSelection = value.subSequence(minOf(start, end), maxOf(start, end)).toString()
        }
    }

    private fun publish(kind: Int) {
        cursor.invalidate()
        val start = selectionStart().coerceAtLeast(0)
        val end = selectionEnd().coerceAtLeast(0)
        val composeStart = BaseInputConnection.getComposingSpanStart(value)
        val composeEnd = BaseInputConnection.getComposingSpanEnd(value)
        if (composeStart >= 0 && composeEnd >= composeStart && kind == 0) {
            val text = value.subSequence(0, composeStart).toString() + originalSelection +
                value.subSequence(composeEnd, value.length)
            val preedit = value.subSequence(composeStart, composeEnd).toString()
            activity.editText(token, epoch, ++serial, 1, text, preedit,
                (start - composeStart).coerceIn(0, preedit.length),
                (end - composeStart).coerceIn(0, preedit.length),
                composeStart, composeStart + originalSelection.length)
        } else {
            activity.editText(token, epoch, ++serial, kind, value.toString(), "", start, end, start, end)
        }
    }

    private fun updateSelection() {
        manager().updateSelection(
            this, selectionStart(), selectionEnd(), BaseInputConnection.getComposingSpanStart(value),
            BaseInputConnection.getComposingSpanEnd(value),
        )
    }

    private inner class Connection(private val generation: Long) : BaseInputConnection(this@XRackTextInput, true) {
        private val editorToken = token
        private var batches = 0

        private var closed = false
        private fun valid() = !closed && active && generation == epoch && editorToken == token &&
            hasWindowFocus() && hasFocus()

        private fun changed(result: Boolean): Boolean {
            if (result) {
                publish(0)
                if (batches == 0) updateSelection()
            }
            return result
        }

        override fun getEditable(): Editable? = if (valid()) value else null

        override fun requestCursorUpdates(cursorUpdateMode: Int) =
            valid() && cursor.request(this, cursorUpdateMode)

        override fun requestCursorUpdates(cursorUpdateMode: Int, cursorUpdateFilter: Int) =
            valid() && cursor.request(this, cursorUpdateMode, cursorUpdateFilter)

        override fun closeConnection() {
            closed = true
            cursor.close(this)
            super.closeConnection()
        }

        override fun beginBatchEdit(): Boolean {
            if (!valid()) return false
            batches++
            return true
        }

        override fun endBatchEdit(): Boolean {
            if (!valid()) return false
            if (batches > 0) batches--
            if (batches == 0) updateSelection()
            return batches > 0
        }

        override fun setComposingText(text: CharSequence, position: Int): Boolean {
            if (!valid()) return false
            captureSelection()
            return changed(super.setComposingText(text, position))
        }

        override fun setComposingRegion(start: Int, end: Int): Boolean {
            if (!valid()) return false
            if (composing()) {
                super.finishComposingText()
                publish(0)
            }
            val first = minOf(start, end).coerceIn(0, value.length)
            val last = maxOf(start, end).coerceIn(first, value.length)
            originalSelection = value.subSequence(first, last).toString()
            return changed(super.setComposingRegion(start, end))
        }

        override fun finishComposingText() = valid() && changed(super.finishComposingText())

        override fun commitText(text: CharSequence, position: Int) =
            valid() && changed(super.commitText(text, position))

        override fun deleteSurroundingText(before: Int, after: Int) =
            valid() && changed(super.deleteSurroundingText(before, after))

        override fun deleteSurroundingTextInCodePoints(before: Int, after: Int) =
            valid() && changed(super.deleteSurroundingTextInCodePoints(before, after))

        override fun setSelection(start: Int, end: Int): Boolean {
            if (start == selectionStart() && end == selectionEnd()) return valid()
            return valid() && changed(super.setSelection(start, end))
        }

        override fun performEditorAction(requested: Int): Boolean {
            if (!valid()) return false
            val event = xrackEditorAction(requested, action) ?: return false
            if (composing()) {
                super.finishComposingText()
                publish(0)
            }
            // The native edit protocol reserves 0 and 1 for committed and marked text.
            publish(2 + event)
            return true
        }

        override fun sendKeyEvent(event: KeyEvent): Boolean {
            if (!valid()) return false
            val codePoint = event.unicodeChar
            if (event.isCtrlPressed || event.isAltPressed || event.isMetaPressed ||
                (codePoint == 0 && event.keyCode != KeyEvent.KEYCODE_DEL && event.keyCode != KeyEvent.KEYCODE_ENTER)
            ) return super.sendKeyEvent(event)
            if (event.action != KeyEvent.ACTION_DOWN) return true
            if (event.keyCode == KeyEvent.KEYCODE_DEL) {
                var first = minOf(selectionStart(), selectionEnd())
                val last = maxOf(selectionStart(), selectionEnd())
                // The surrounding-text operations exclude the selection.
                if (first != last || composing()) {
                    if (first == last && first > 0) first = Character.offsetByCodePoints(value, first, -1)
                    if (first < last) {
                        value.delete(first, last)
                        Selection.setSelection(value, first)
                    }
                    return changed(true)
                }
                return deleteSurroundingTextInCodePoints(1, 0)
            }
            if (event.keyCode == KeyEvent.KEYCODE_ENTER) {
                return if (inputType and InputType.TYPE_TEXT_FLAG_MULTI_LINE != 0) commitText("\n", 1)
                    else performEditorAction(action and EditorInfo.IME_MASK_ACTION)
            }
            return codePoint != 0 && commitText(String(Character.toChars(codePoint)), 1)
        }
    }
}
