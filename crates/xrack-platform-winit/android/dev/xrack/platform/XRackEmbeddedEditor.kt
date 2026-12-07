package dev.xrack.platform

import android.os.Build
import android.text.Editable
import android.text.InputType
import android.text.Selection
import android.text.SpannableStringBuilder
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager

internal data class XRackEditorState(
    val session: Long,
    val text: String,
    val anchor: Int,
    val caret: Int,
    val keyboard: Int,
    val multiline: Boolean,
) {
    val inputType: Int get() = when (keyboard) {
        1 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
        2 -> InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_SIGNED
        3 -> InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_SIGNED or InputType.TYPE_NUMBER_FLAG_DECIMAL
        5 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS
        6 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
        7 -> InputType.TYPE_CLASS_PHONE
        else -> InputType.TYPE_CLASS_TEXT or if (multiline) InputType.TYPE_TEXT_FLAG_MULTI_LINE else 0
    }

    val action: Int get() = when {
        keyboard == 4 -> EditorInfo.IME_ACTION_SEARCH
        multiline -> EditorInfo.IME_ACTION_NONE
        else -> EditorInfo.IME_ACTION_DONE
    }
}

internal class XRackEmbeddedEditor(
    private val view: View,
    private val publish: (XRackEditorState, String, Int, Int, Int, Int) -> Pair<Boolean, XRackEditorState?>,
    private val submit: () -> Boolean,
    private val showSoftInputOnFocus: () -> Boolean,
) {
    private val value = SpannableStringBuilder()
    private var state: XRackEditorState? = null
    private var generation = 0L
    val active: Boolean get() = state != null
    val composing: Boolean get() = markedStart >= 0

    private fun manager() = view.context.getSystemService(InputMethodManager::class.java)
    private val anchor get() = Selection.getSelectionStart(value)
    private val caret get() = Selection.getSelectionEnd(value)
    private val markedStart get() = BaseInputConnection.getComposingSpanStart(value)
    private val markedEnd get() = BaseInputConnection.getComposingSpanEnd(value)

    fun sync(next: XRackEditorState?, discardMarked: Boolean = false, notify: Boolean = true) {
        val previous = state
        if (previous == null && next == null) return
        val changed = previous?.session != next?.session
        state = next
        if (changed) generation++
        if (next == null) {
            BaseInputConnection.removeComposingSpans(value)
            value.clear()
            if (view.hasWindowFocus() && view.hasFocus()) manager()?.hideSoftInputFromWindow(view.windowToken, 0)
            return
        }
        if (markedStart >= 0) {
            if (!changed && !discardMarked && previous == next) return
            BaseInputConnection.removeComposingSpans(value)
        }
        if (value.toString() != next.text) value.replace(0, value.length, next.text)
        if (anchor != next.anchor || caret != next.caret) Selection.setSelection(value, next.anchor, next.caret)
        if (changed) {
            view.requestFocus()
            manager()?.restartInput(view)
            if (showSoftInputOnFocus()) manager()?.showSoftInput(view, InputMethodManager.SHOW_IMPLICIT)
        }
        if (notify && (changed || previous != next || discardMarked)) updateSelection()
    }

    fun connection(info: EditorInfo): InputConnection? {
        val current = state ?: return null
        info.inputType = current.inputType
        info.imeOptions = current.action or EditorInfo.IME_FLAG_NO_EXTRACT_UI
        if (current.keyboard == 1) info.imeOptions = info.imeOptions or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
        info.initialSelStart = anchor
        info.initialSelEnd = caret
        if (Build.VERSION.SDK_INT >= 30 && current.keyboard != 1) info.setInitialSurroundingText(value)
        return Connection(generation)
    }

    private fun updateSelection() {
        manager()?.updateSelection(view, anchor, caret, markedStart, markedEnd)
    }

    private inner class Connection(private val token: Long) : BaseInputConnection(view, true) {
        private var batches = 0
        private var closed = false

        private fun valid() = !closed && token == generation && active && view.hasWindowFocus() && view.hasFocus()

        private fun changed(result: Boolean): Boolean {
            if (!result || !valid()) return false
            val current = state ?: return false
            val (accepted, next) = publish(current, value.toString(), anchor, caret, markedStart, markedEnd)
            if (accepted && next?.session == current.session && markedStart >= 0) {
                state = next
            } else {
                sync(next, discardMarked = !accepted, notify = false)
            }
            if (batches == 0 && valid()) updateSelection()
            return accepted
        }

        override fun getEditable(): Editable? = if (valid()) value else null

        override fun closeConnection() {
            // A connection replaced by restartInput must never commit the new editor's buffer.
            closed = true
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

        override fun setComposingText(text: CharSequence, position: Int) =
            valid() && changed(super.setComposingText(text, position))

        override fun setComposingRegion(start: Int, end: Int) =
            valid() && changed(super.setComposingRegion(start, end))

        override fun finishComposingText() = valid() && changed(super.finishComposingText())

        override fun commitText(text: CharSequence, position: Int) =
            valid() && changed(super.commitText(text, position))

        override fun deleteSurroundingText(before: Int, after: Int) =
            valid() && changed(super.deleteSurroundingText(before, after))

        override fun deleteSurroundingTextInCodePoints(before: Int, after: Int) =
            valid() && changed(super.deleteSurroundingTextInCodePoints(before, after))

        override fun setSelection(start: Int, end: Int) =
            valid() && changed(super.setSelection(start, end))

        override fun performEditorAction(actionCode: Int): Boolean {
            if (!valid()) return false
            if (markedStart >= 0 && !finishComposingText()) return false
            return submit()
        }

        override fun sendKeyEvent(event: KeyEvent): Boolean {
            if (!valid()) return false
            if (event.isCtrlPressed || event.isAltPressed || event.isMetaPressed) return super.sendKeyEvent(event)
            val codePoint = event.unicodeChar
            return when (event.keyCode) {
                KeyEvent.KEYCODE_DEL -> event.action != KeyEvent.ACTION_DOWN || delete(backward = true)
                KeyEvent.KEYCODE_FORWARD_DEL -> event.action != KeyEvent.ACTION_DOWN || delete(backward = false)
                KeyEvent.KEYCODE_ENTER -> event.action != KeyEvent.ACTION_DOWN ||
                    if (state?.multiline == true) commitText("\n", 1) else performEditorAction(EditorInfo.IME_ACTION_DONE)
                else -> if (codePoint == 0) super.sendKeyEvent(event)
                    else event.action != KeyEvent.ACTION_DOWN || commitText(String(Character.toChars(codePoint)), 1)
            }
        }

        private fun delete(backward: Boolean): Boolean {
            val start = minOf(anchor, caret)
            val end = maxOf(anchor, caret)
            if (start == end) {
                return if (backward) deleteSurroundingTextInCodePoints(1, 0)
                    else deleteSurroundingTextInCodePoints(0, 1)
            }
            value.delete(start, end)
            Selection.setSelection(value, start)
            return changed(true)
        }
    }
}
