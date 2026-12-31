package dev.xrack.platform

import android.content.ClipData
import android.content.ClipboardManager
import android.graphics.Rect
import android.view.ActionMode
import android.view.GestureDetector
import android.view.Menu
import android.view.MenuItem
import android.view.MotionEvent
import android.view.View
import kotlin.math.roundToInt

internal data class XRackTextMenu(
    val session: Long, val commands: Int, val x: Float, val y: Float, val width: Float, val height: Float,
)

internal data class XRackClipboardRequest(
    val id: Long, val text: String?, val html: String?, val wantsHtml: Boolean,
)

internal data class XRackClipboardContent(val text: String, val html: String? = null)

internal class XRackTextEditing(
    private val view: View,
    private val begin: (Long, Float, Float) -> XRackTextMenu?,
    private val action: (Long, Long, Int) -> Boolean,
    private val close: (Long, Long) -> Unit,
) {
    private var touchToken = 0L
    private var active: Pair<XRackTextMenu, ActionMode>? = null
    private val labels = arrayOf("Undo", "Redo", "Cut", "Copy", "Paste", "Select All")
    private val detector = GestureDetector(view.context, object : GestureDetector.SimpleOnGestureListener() {
        override fun onDown(event: MotionEvent) = true

        override fun onLongPress(event: MotionEvent) {
            if (touchToken == 0L) return
            val menu = begin(touchToken, event.x, event.y) ?: return
            present(touchToken, menu)
        }
    })

    fun touch(token: Long, event: MotionEvent) {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            dismiss()
            touchToken = token
        }
        detector.onTouchEvent(event)
        if (event.actionMasked == MotionEvent.ACTION_UP || event.actionMasked == MotionEvent.ACTION_CANCEL) {
            touchToken = 0
        }
    }

    fun reconcile(isCurrent: (Long) -> Boolean) {
        if (active?.first?.session?.let(isCurrent) == false) dismiss()
    }

    fun dismiss() {
        val previous = active
        active = null
        touchToken = 0
        previous?.second?.finish()
    }

    fun present(token: Long, snapshot: XRackTextMenu) {
        dismiss()
        val mode = view.startActionMode(object : ActionMode.Callback2() {
            override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean {
                labels.forEachIndexed { index, title ->
                    if (snapshot.commands and (1 shl index) != 0) menu.add(0, index, index, title)
                }
                return menu.size() > 0
            }
            override fun onPrepareActionMode(mode: ActionMode, menu: Menu) = false
            override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
                val command = item.itemId
                if (active?.second !== mode || command !in labels.indices ||
                    snapshot.commands and (1 shl command) == 0) return false
                // Retire the menu before calling the host. It may synchronously
                // move focus, replace the view or present another selection.
                active = null
                return try {
                    action(token, snapshot.session, command)
                } finally {
                    mode.finish()
                }
            }
            override fun onDestroyActionMode(mode: ActionMode) {
                if (active?.second === mode) active = null
                close(token, snapshot.session)
            }
            override fun onGetContentRect(mode: ActionMode, view: View, output: Rect) {
                val density = view.resources.displayMetrics.density
                val left = (snapshot.x * density).roundToInt()
                val top = (snapshot.y * density).roundToInt()
                output.set(left, top, left + (snapshot.width * density).roundToInt().coerceAtLeast(1),
                    top + (snapshot.height * density).roundToInt().coerceAtLeast(1))
            }
        }, ActionMode.TYPE_FLOATING)
        if (mode == null) close(token, snapshot.session) else active = Pair(snapshot, mode)
    }

    fun clipboard(request: XRackClipboardRequest): XRackClipboardContent? {
        val clipboard = view.context.getSystemService(ClipboardManager::class.java) ?: return null
        return try {
            if (request.text != null) {
                val plain = request.text
                val html = request.html
                // Leave headroom for Binder metadata and UTF-16 encoding.
                val data = if (html != null && plain.length.toLong() + html.length <= 384 * 1024) {
                    ClipData.newHtmlText("XRack text", plain, html)
                } else {
                    ClipData.newPlainText("XRack text", plain)
                }
                clipboard.setPrimaryClip(data)
                XRackClipboardContent("")
            } else clipboard.primaryClip?.let { clip ->
                if (clip.itemCount == 0) return null
                val item = clip.getItemAt(0)
                // Do not coerce a URI into text or read a content provider.
                val text = item.text?.toString() ?: return null
                val html = if (request.wantsHtml) item.htmlText?.takeIf { it.length <= 1024 * 1024 } else null
                XRackClipboardContent(text, html)
            }
        } catch (_: SecurityException) { null }
    }
}
