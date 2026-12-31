package dev.xrack.platform

import android.graphics.Matrix
import android.graphics.Rect
import android.os.Build
import android.text.Editable
import android.text.Selection
import android.view.View
import android.view.ViewTreeObserver
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.CursorAnchorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager

/** A single IME subscription to the rendered caret of the currently served editor. */
internal class XRackCursorUpdates(
    private val served: View,
    private val text: Editable,
    private val surface: View = served,
) : ViewTreeObserver.OnPreDrawListener {
    private var client: InputConnection? = null
    private var observer: ViewTreeObserver? = null
    private var last: CursorAnchorInfo? = null
    private var immediate = false
    private var monitor = false
    private var sensitive = false
    private var ready = false
    private var x = 0f
    private var top = 0f
    private var height = 0f

    fun request(connection: InputConnection, mode: Int, filter: Int = 0): Boolean {
        val modes = InputConnection.CURSOR_UPDATE_IMMEDIATE or InputConnection.CURSOR_UPDATE_MONITOR
        val marker = InputConnection.CURSOR_UPDATE_FILTER_INSERTION_MARKER
        // The legacy single-argument call can carry filters in its mode bits.
        // Do not promise per-character or line boxes that we do not publish.
        if (mode and (modes or marker).inv() != 0 || filter and marker.inv() != 0) return false
        if (mode and modes == 0) {
            if (mode != 0 || filter != 0) return false
            close(connection)
            return true
        }
        unsubscribe()
        client = connection
        immediate = mode and InputConnection.CURSOR_UPDATE_IMMEDIATE != 0
        monitor = mode and InputConnection.CURSOR_UPDATE_MONITOR != 0
        if (monitor) {
            observer = surface.viewTreeObserver.also { it.addOnPreDrawListener(this) }
        }
        publish()
        return true
    }

    fun close(connection: InputConnection) {
        if (client === connection) unsubscribe()
    }

    private fun unsubscribe() {
        observer?.takeIf { it.isAlive }?.removeOnPreDrawListener(this)
        observer = null
        client = null
        last = null
        immediate = false
        monitor = false
    }

    fun reset() {
        unsubscribe()
        invalidate()
    }

    // Do not combine a new selection or composing string with a previous frame.
    fun invalidate() {
        ready = false
        last = null
    }

    fun place(left: Float, y: Float, lineHeight: Float, privateText: Boolean) {
        x = left
        top = y
        height = lineHeight
        sensitive = privateText
        ready = true
        publish()
    }

    override fun onPreDraw(): Boolean {
        // Ancestor scrolling or translation need not change XRack layout.
        publish()
        return true
    }

    private fun screenMatrix(): Matrix {
        val transform = Matrix()
        if (Build.VERSION.SDK_INT >= 29) {
            surface.transformMatrixToGlobal(transform)
        } else {
            val origin = IntArray(2)
            surface.getLocationOnScreen(origin)
            transform.setTranslate(origin[0].toFloat(), origin[1].toFloat())
        }
        return transform
    }

    private fun publish() {
        if (!ready || client == null || !served.hasFocus() || !served.hasWindowFocus() ||
            !served.isAttachedToWindow) return
        val anchor = Selection.getSelectionStart(text)
        val caret = Selection.getSelectionEnd(text)
        if (anchor !in 0..text.length || caret !in 0..text.length) return
        val info = CursorAnchorInfo.Builder().setMatrix(screenMatrix()).setSelectionRange(anchor, caret)
        if (!sensitive) {
            val start = BaseInputConnection.getComposingSpanStart(text)
            val end = BaseInputConnection.getComposingSpanEnd(text)
            if (start >= 0 && end in (start + 1)..text.length) {
                info.setComposingText(start, text.subSequence(start, end).toString())
            }
        }
        val bottom = top + height
        if (height > 0f && x.isFinite() && top.isFinite() && bottom.isFinite()) {
            val clip = Rect()
            val visible = surface.getLocalVisibleRect(clip) &&
                x >= clip.left && x <= clip.right && top < clip.bottom && bottom > clip.top
            var flags = if (visible) CursorAnchorInfo.FLAG_HAS_VISIBLE_REGION else 0
            if (!visible || top < clip.top || bottom > clip.bottom) {
                flags = flags or CursorAnchorInfo.FLAG_HAS_INVISIBLE_REGION
            }
            // Use the bottom edge of the clipped caret as a conservative baseline.
            info.setInsertionMarkerLocation(x, top, bottom, bottom, flags)
        }
        val next = info.build()
        if (!immediate && next == last) return
        val manager = served.context.getSystemService(InputMethodManager::class.java) ?: return
        manager.updateCursorAnchorInfo(served, next)
        last = next
        immediate = false
        if (!monitor) unsubscribe()
    }
}
