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
    val returnKey: Int,
    val fieldNavigation: Int,
    val purpose: Int,
    val assistance: Int,
) {
    val inputType: Int get() = xrackAssistedInputType(xrackInputType(keyboard, multiline), assistance)
    val sensitive: Boolean get() = keyboard == 1 || purpose in 2..4
    val offersAutofill: Boolean get() =
        !multiline && (purpose != 0 || keyboard == 1 || keyboard == 5 || keyboard == 7)

    val action: Int get() = when {
        returnKey == 1 -> EditorInfo.IME_ACTION_NEXT
        returnKey == 2 -> EditorInfo.IME_ACTION_DONE
        returnKey == 3 -> EditorInfo.IME_ACTION_GO
        returnKey == 4 -> EditorInfo.IME_ACTION_SEND
        returnKey == 5 -> EditorInfo.IME_ACTION_SEARCH
        returnKey == 6 -> EditorInfo.IME_ACTION_PREVIOUS
        keyboard == 4 -> EditorInfo.IME_ACTION_SEARCH
        multiline -> EditorInfo.IME_ACTION_NONE
        else -> EditorInfo.IME_ACTION_DONE
    }

    val imeOptions: Int get() {
        var options = action or EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN
        if (sensitive) options = options or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
        if (fieldNavigation and 1 != 0) options = options or EditorInfo.IME_FLAG_NAVIGATE_PREVIOUS
        if (fieldNavigation and 2 != 0) options = options or EditorInfo.IME_FLAG_NAVIGATE_NEXT
        return options
    }
}

// The advertised primary key is a submit even when keyboard-navigation is off.
// Independent IME arrows must not activate a different primary action (e.g. Send).
internal fun xrackEditorAction(requested: Int, options: Int): Int? {
    val primary = options and EditorInfo.IME_MASK_ACTION
    return when (requested) {
        primary, EditorInfo.IME_ACTION_UNSPECIFIED, EditorInfo.IME_ACTION_DONE -> 0
        EditorInfo.IME_ACTION_PREVIOUS -> if (options and EditorInfo.IME_FLAG_NAVIGATE_PREVIOUS != 0) 1 else null
        EditorInfo.IME_ACTION_NEXT -> if (options and EditorInfo.IME_FLAG_NAVIGATE_NEXT != 0) 2 else null
        else -> null
    }
}

internal fun xrackInputType(keyboard: Int, multiline: Boolean = false): Int = when (keyboard) {
    1 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
    2 -> InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_SIGNED
    3 -> InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_SIGNED or InputType.TYPE_NUMBER_FLAG_DECIMAL
    5 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS
    6 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
    7 -> InputType.TYPE_CLASS_PHONE
    else -> InputType.TYPE_CLASS_TEXT or if (multiline) InputType.TYPE_TEXT_FLAG_MULTI_LINE else 0
}

internal fun xrackAssistedInputType(inputType: Int, assistance: Int): Int {
    if (inputType and InputType.TYPE_MASK_CLASS != InputType.TYPE_CLASS_TEXT) return inputType
    val capitalization = when (assistance and 3) {
        1 -> InputType.TYPE_TEXT_FLAG_CAP_WORDS
        2 -> InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
        3 -> InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS
        else -> 0
    }
    val correction = if ((assistance shr 2) and 3 == 1) 0 else InputType.TYPE_TEXT_FLAG_AUTO_CORRECT
    return inputType or capitalization or correction
}

internal class XRackEmbeddedEditor(
    private val view: View,
    private val publish: (XRackEditorState, String, Int, Int, Int, Int) -> Pair<Boolean, XRackEditorState?>,
    private val editorAction: (Long, Int) -> Pair<Boolean, XRackEditorState?>,
    private val showSoftInputOnFocus: () -> Boolean,
) {
    private val value = SpannableStringBuilder()
    private var state: XRackEditorState? = null
    private var generation = 0L
    private var advertisedOptions: Int? = null
    private var advertisedType: Int? = null
    private var scrollDismissedSession: Long? = null
    private var keyboardBeforePause: Boolean? = null
    val active: Boolean get() = state != null
    private val composing: Boolean get() = markedStart >= 0

    private fun manager() = view.context.getSystemService(InputMethodManager::class.java)
    private val anchor get() = Selection.getSelectionStart(value)
    private val caret get() = Selection.getSelectionEnd(value)
    private val markedStart get() = BaseInputConnection.getComposingSpanStart(value)
    private val markedEnd get() = BaseInputConnection.getComposingSpanEnd(value)

    fun sync(next: XRackEditorState?, discardMarked: Boolean = false, notify: Boolean = true) {
        val previous = state
        val showKeyboard = keyboardBeforePause ?: true
        keyboardBeforePause = null
        if (previous == null && next == null) return
        val changed = previous?.session != next?.session
        state = next
        if (changed) {
            generation++
            scrollDismissedSession = null
        }
        if (next == null) {
            advertisedOptions = null
            advertisedType = null
            BaseInputConnection.removeComposingSpans(value)
            value.clear()
            if (view.hasWindowFocus() && view.hasFocus()) manager()?.hideSoftInputFromWindow(view.windowToken, 0)
            return
        }
        if (markedStart >= 0) {
            if (!changed && !discardMarked && previous != null && previous.text == next.text &&
                previous.anchor == next.anchor && previous.caret == next.caret) return
            BaseInputConnection.removeComposingSpans(value)
        }
        if (value.toString() != next.text) value.replace(0, value.length, next.text)
        if (anchor != next.anchor || caret != next.caret) Selection.setSelection(value, next.anchor, next.caret)
        val restart = changed || advertisedOptions != next.imeOptions || advertisedType != next.inputType
        if (restart) {
            if (!changed) generation++
            advertisedOptions = next.imeOptions
            advertisedType = next.inputType
        }
        if (changed) view.requestFocus()
        if (restart) manager()?.restartInput(view)
        if (changed && showKeyboard && showSoftInputOnFocus()) {
            manager()?.showSoftInput(view, InputMethodManager.SHOW_IMPLICIT)
        }
        if (notify && (changed || previous != next || discardMarked)) updateSelection()
    }

    fun pauseInput() {
        if (state == null) return
        val keyboardWasVisible = XRackWindowGeometry.sample(view).keyboard != null
        sync(null)
        // Restoring the editor after a surface resize can create a new input session.
        keyboardBeforePause = keyboardWasVisible
    }

    fun finishCompositionForHardwareKey(): Boolean {
        val current = state ?: return true
        if (!composing) return true
        BaseInputConnection.removeComposingSpans(value)
        val (_, next) = publishEdit(current)
        sync(next, discardMarked = true)
        // An edited callback can replace the component or move focus to another field.
        return next?.session == current.session
    }

    fun connection(info: EditorInfo): InputConnection? {
        val current = state ?: return null
        info.inputType = advertisedType ?: current.inputType
        info.imeOptions = advertisedOptions ?: current.imeOptions
        info.initialSelStart = anchor
        info.initialSelEnd = caret
        if (Build.VERSION.SDK_INT >= 30 && !current.sensitive) info.setInitialSurroundingText(value)
        return Connection(generation)
    }

    fun dismissKeyboardForScroll() {
        val session = state?.session ?: return
        if (scrollDismissedSession == session || composing || !view.hasFocus() || !view.hasWindowFocus() ||
            XRackWindowGeometry.sample(view).keyboard == null
        ) return
        scrollDismissedSession = session
        hideXrackKeyboard(view)
    }

    fun showKeyboardForEditorTap() {
        if (state == null || !showSoftInputOnFocus()) return
        scrollDismissedSession = null
        manager()?.showSoftInput(view, InputMethodManager.SHOW_IMPLICIT)
    }

    private fun updateSelection() {
        manager()?.updateSelection(view, anchor, caret, markedStart, markedEnd)
    }

    private fun publishEdit(current: XRackEditorState): Pair<Boolean, XRackEditorState?> =
        publish(current, value.toString(), anchor, caret, markedStart, markedEnd)

    private inner class Connection(private val token: Long) : BaseInputConnection(view, true) {
        private var batches = 0
        private var closed = false

        private fun valid() = !closed && token == generation && active && view.hasWindowFocus() && view.hasFocus()

        private fun changed(result: Boolean): Boolean {
            if (!result || !valid()) return false
            val current = state ?: return false
            val (accepted, next) = publishEdit(current)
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
            val current = state ?: return false
            val action = xrackEditorAction(actionCode, advertisedOptions ?: current.imeOptions) ?: return false
            if (markedStart >= 0 && !finishComposingText()) return false
            if (state?.session != current.session) return false
            val (accepted, next) = editorAction(current.session, action)
            sync(next)
            return accepted
        }

        override fun sendKeyEvent(event: KeyEvent): Boolean {
            if (!valid()) return false
            if (event.isCtrlPressed || event.isAltPressed || event.isMetaPressed) return super.sendKeyEvent(event)
            val codePoint = event.unicodeChar
            return when (event.keyCode) {
                KeyEvent.KEYCODE_DEL -> event.action != KeyEvent.ACTION_DOWN || delete(backward = true)
                KeyEvent.KEYCODE_FORWARD_DEL -> event.action != KeyEvent.ACTION_DOWN || delete(backward = false)
                KeyEvent.KEYCODE_ENTER -> event.action != KeyEvent.ACTION_DOWN ||
                    if (state?.multiline == true) commitText("\n", 1) else performEditorAction(state?.action ?: EditorInfo.IME_ACTION_DONE)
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
