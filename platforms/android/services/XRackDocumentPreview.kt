package dev.xrack.platform

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext

/** Opens a read-only copy with the viewer registered for the document's MIME type. */
object XRackDocumentPreview {
    /** Returns false if the device has no compatible viewer. */
    suspend fun open(activity: Activity, file: File): Boolean {
        val context = activity.applicationContext
        var prepared: Intent? = null
        var opened = false
        try {
            val target = withContext(Dispatchers.IO) {
                XRackShareProvider.prepare(context, arrayOf(file.path)).also { prepared = it }
            }
            return withContext(Dispatchers.Main.immediate) {
                openPrepared(activity, target).also { opened = it }
            }
        } finally {
            if (!opened) prepared?.let { target ->
                withContext(Dispatchers.IO + NonCancellable) { XRackShareProvider.discard(context, target) }
            }
        }
    }

    internal fun openPrepared(activity: Activity, prepared: Intent): Boolean {
        check(!activity.isFinishing && !activity.isDestroyed && activity.window.decorView.hasWindowFocus()) {
            "Document preview requires a focused Android Activity."
        }
        val clip = checkNotNull(prepared.clipData)
        val uri = checkNotNull(clip.getItemAt(0).uri)
        val target = Intent(Intent.ACTION_VIEW).setDataAndType(uri, prepared.type).apply {
            clipData = clip
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        return try {
            activity.startActivity(target)
            true
        } catch (_: ActivityNotFoundException) {
            false
        }
    }
}
