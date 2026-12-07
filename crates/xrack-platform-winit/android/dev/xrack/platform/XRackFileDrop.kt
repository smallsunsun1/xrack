package dev.xrack.platform

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.view.DragEvent
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** Owns the platform drag session and its temporary grants on the Android UI thread. */
internal class XRackFileDrop(
    private val context: Context,
    private val canStart: () -> Boolean,
    private val offer: (sequence: Long, x: Float, y: Float, drop: Boolean) -> Boolean,
    private val leave: (sequence: Long) -> Unit,
    private val finish: (sequence: Long, copies: XRackOpenedDocuments?, error: String?) -> Boolean,
) {
    private var sequence = 0L
    private var receiving = false
    private var job: Job? = null

    fun onDrag(event: DragEvent): Boolean {
        when (event.action) {
            DragEvent.ACTION_DRAG_STARTED -> {
                receiving = job?.isCompleted != false && canStart()
                if (receiving) sequence++
            }
            DragEvent.ACTION_DRAG_LOCATION -> {
                if (receiving) offer(sequence, event.x, event.y, false)
            }
            DragEvent.ACTION_DRAG_EXITED -> {
                if (receiving) leave(sequence)
            }
            DragEvent.ACTION_DRAG_ENDED -> {
                if (receiving) leave(sequence)
                receiving = false
                return true
            }
            DragEvent.ACTION_DROP -> return receiving && receive(event)
        }
        return receiving
    }

    private fun receive(event: DragEvent): Boolean {
        if (job?.isCompleted == false) return false
        val clip = event.clipData ?: return false
        if (clip.itemCount !in 1..32) return false
        val uris = (0 until clip.itemCount).map { index ->
            clip.getItemAt(index).uri?.takeIf { it.scheme == "content" } ?: return false
        }
        val drop = sequence
        if (!offer(drop, event.x, event.y, true)) return false
        val permissions = try {
            hostActivity(context)?.requestDragAndDropPermissions(event)
        } catch (error: RuntimeException) {
            finish(drop, null, error.message ?: "Could not access the dropped files.")
            return false
        }
        job = CoroutineScope(Dispatchers.Main.immediate).launch(start = CoroutineStart.UNDISPATCHED) {
            var copies: XRackOpenedDocuments? = null
            try {
                val batch = XRackOpenedDocuments.copyFromUris(context.applicationContext, uris, 64L * 1024 * 1024)
                copies = batch
                if (finish(drop, batch, null)) copies = null
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                finish(drop, null, error.message ?: "Could not read the dropped files.")
            } finally {
                copies?.close()
                permissions?.release()
            }
        }
        return true
    }

    fun detach() {
        if (receiving) leave(sequence)
        receiving = false
        job?.cancel()
        // Keep the canceled job until its worker has released the URI grants.
    }

    private tailrec fun hostActivity(context: Context): Activity? = when (context) {
        is Activity -> context
        is ContextWrapper -> if (context.baseContext !== context) hostActivity(context.baseContext) else null
        else -> null
    }
}
