package dev.xrack.platform

import android.app.Activity
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import android.service.chooser.ChooserResult
import android.view.View
import android.view.ViewTreeObserver
import java.io.File
import java.util.UUID
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.CancellableContinuation
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext

/** Presents Android's system sharesheet from an XRack host Activity. */
object XRackShareSheet {
    /** Returns true when Android reports a share target or a sharesheet action. */
    suspend fun shareText(activity: Activity, text: String): Boolean = open(
        activity,
        Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text),
    )

    /** Shares read-only copies. A destination can open the copies after the chooser closes. */
    suspend fun shareFiles(
        activity: Activity,
        files: List<File>,
        maxTotalBytes: Long = 64L * 1024 * 1024,
    ): Boolean {
        require(files.size in 1..32) { "Share between one and 32 files." }
        require(maxTotalBytes > 0) { "The shared file byte limit must be positive." }
        val paths = files.map(File::getPath).toTypedArray()
        val context = activity.applicationContext
        var prepared: Intent? = null
        var launched = false
        try {
            val target = withContext(Dispatchers.IO) {
                XRackShareProvider.prepare(context, paths, maxTotalBytes).also { prepared = it }
            }
            return open(activity, target) { launched = true }
        } finally {
            if (!launched) prepared?.let { target ->
                withContext(Dispatchers.IO + NonCancellable) { XRackShareProvider.discard(context, target) }
            }
        }
    }

    private val requests = mutableMapOf<String, Request>()

    private suspend fun open(activity: Activity, target: Intent, launched: () -> Unit = {}): Boolean =
        withContext(Dispatchers.Main.immediate) {
            val decor = activity.window.decorView
            check(!activity.isFinishing && !activity.isDestroyed && decor.isAttachedToWindow && decor.hasWindowFocus()) {
                "The share sheet requires the focused Android Activity."
            }
            check(requests.values.none { it.activity === activity }) { "A share sheet is already open for this Activity." }
            suspendCancellableCoroutine { continuation ->
                if (!continuation.isActive) return@suspendCancellableCoroutine
                val request = Request(activity, decor, continuation)
                requests[request.action] = request
                continuation.invokeOnCancellation { activity.runOnUiThread { request.detach() } }
                if (request.action !in requests) return@suspendCancellableCoroutine
                try {
                    request.present(target)
                    launched()
                } catch (failure: RuntimeException) {
                    request.detach()
                    continuation.resumeWithException(failure)
                }
            }
        }

    internal fun selected(result: Intent) {
        val confirmed = if (Build.VERSION.SDK_INT >= 35) {
            val type = result.getParcelableExtra(Intent.EXTRA_CHOOSER_RESULT, ChooserResult::class.java)?.type
            when (type) {
                ChooserResult.CHOOSER_RESULT_SELECTED_COMPONENT,
                ChooserResult.CHOOSER_RESULT_COPY,
                ChooserResult.CHOOSER_RESULT_EDIT -> true
                else -> result.hasExtra(Intent.EXTRA_CHOSEN_COMPONENT)
            }
        } else result.hasExtra(Intent.EXTRA_CHOSEN_COMPONENT)
        if (confirmed) requests[result.action]?.complete(true)
    }

    private class Request(
        val activity: Activity,
        private val decor: View,
        private val result: CancellableContinuation<Boolean>,
    ) : ViewTreeObserver.OnWindowFocusChangeListener, View.OnAttachStateChangeListener {
        val action = "${activity.packageName}.XRACK_SDK_SHARE.${UUID.randomUUID()}"
        private var callback: PendingIntent? = null
        private var observer: ViewTreeObserver? = null
        private var chooserTookFocus = false
        private val returned = Runnable { if (decor.hasWindowFocus()) complete(false) }

        fun present(target: Intent) {
            val intent = Intent(activity, XRackShareSheetReceiver::class.java).setAction(action)
            var flags = PendingIntent.FLAG_ONE_SHOT
            if (Build.VERSION.SDK_INT >= 31) flags = flags or PendingIntent.FLAG_MUTABLE
            val sender = PendingIntent.getBroadcast(activity, 0, intent, flags)
            callback = sender
            observer = decor.viewTreeObserver.also { it.addOnWindowFocusChangeListener(this) }
            decor.addOnAttachStateChangeListener(this)
            val chooser = if (Build.VERSION.SDK_INT >= 35) {
                Intent.createChooser(target, null).putExtra(Intent.EXTRA_CHOOSER_RESULT_INTENT_SENDER, sender.intentSender)
            } else Intent.createChooser(target, null, sender.intentSender)
            activity.startActivity(chooser)
        }

        override fun onWindowFocusChanged(hasFocus: Boolean) {
            if (!hasFocus) chooserTookFocus = true
            else if (chooserTookFocus) decor.postOnAnimation(returned)
        }

        override fun onViewAttachedToWindow(view: View) = Unit
        override fun onViewDetachedFromWindow(view: View) { complete(false) }

        fun complete(confirmed: Boolean) {
            if (action !in requests) return
            detach()
            result.resume(confirmed)
        }

        fun detach() {
            if (requests.remove(action) == null) return
            decor.removeCallbacks(returned)
            observer?.takeIf { it.isAlive }?.removeOnWindowFocusChangeListener(this)
            decor.removeOnAttachStateChangeListener(this)
            callback?.cancel()
            callback = null
        }
    }
}

/** Receives explicit, one-shot Sharesheet results for the requesting app. */
class XRackShareSheetReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) { XRackShareSheet.selected(intent) }
}
