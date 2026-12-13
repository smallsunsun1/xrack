package dev.xrack.platform

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import java.util.UUID
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.CancellableContinuation
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext

internal object XRackPicker {
    // Activity callbacks and request bookkeeping run on the main thread.
    private val requests = mutableMapOf<String, Request<*>>()
    private const val EXTRA_ID = "dev.xrack.platform.PICKER_REQUEST"

    suspend fun <T : Any> open(
        activity: Activity,
        launch: (Activity, Int) -> Unit,
        dispose: (T) -> Unit = {},
        consume: suspend (Activity, Intent?) -> T,
    ): T? {
        var transferred: T? = null
        try {
            return withContext(Dispatchers.Main.immediate) {
                check(!activity.isFinishing && !activity.isDestroyed) { "The picker requires an active Activity." }
                suspendCancellableCoroutine<T?> { continuation ->
                    if (!continuation.isActive) return@suspendCancellableCoroutine
                    val request = Request(continuation, launch, dispose, consume)
                    requests[request.id] = request
                    continuation.invokeOnCancellation { activity.runOnUiThread { request.detach() } }
                    if (request.id !in requests) return@suspendCancellableCoroutine
                    try {
                        activity.startActivity(Intent(activity, XRackPickerActivity::class.java).putExtra(EXTRA_ID, request.id))
                    } catch (error: RuntimeException) {
                        request.fail(error)
                    }
                }.also { transferred = it }
            }
        } catch (error: CancellationException) {
            transferred?.let(dispose)
            throw error
        }
    }

    fun claim(intent: Intent): Request<*>? = requests[intent.getStringExtra(EXTRA_ID)]
        ?.takeIf { it.presenter == null }

    class Request<T : Any>(
        private val reply: CancellableContinuation<T?>,
        private val launch: (Activity, Int) -> Unit,
        private val dispose: (T) -> Unit,
        private val consume: suspend (Activity, Intent?) -> T,
    ) {
        val id = UUID.randomUUID().toString()
        var presenter: XRackPickerActivity? = null

        fun start(activity: Activity, requestCode: Int) = launch(activity, requestCode)

        suspend fun finish(activity: Activity, intent: Intent?) {
            val value = try {
                consume(activity, intent)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                fail(error)
                return
            }
            complete(value)
        }

        fun complete(value: T?) {
            if (detach()) reply.resume(value) { _, lost, _ -> lost?.let(dispose) }
            else value?.let(dispose)
        }

        fun fail(error: Throwable) {
            if (detach()) reply.resumeWithException(error)
        }

        fun detach(): Boolean {
            if (requests.remove(id) == null) return false
            val host = presenter
            presenter = null
            host?.closePicker()
            return true
        }
    }

    fun selectedUris(data: Intent?): List<Uri> {
        val uris = LinkedHashSet<Uri>()
        data?.clipData?.let { clip ->
            for (index in 0 until clip.itemCount) {
                uris += requireNotNull(clip.getItemAt(index).uri) { "The picker returned an item without a URI." }
            }
        }
        data?.data?.let(uris::add)
        require(uris.isNotEmpty() && uris.all { it.scheme == "content" }) { "The picker returned no valid content URIs." }
        return uris.toList()
    }
}

/** Private Activity that keeps the URI grants alive through the file transfer. */
class XRackPickerActivity : Activity() {
    private var request: XRackPicker.Request<*>? = null
    private var picking = false
    private val worker = CoroutineScope(Dispatchers.Main.immediate)

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val pending = XRackPicker.claim(intent)
        if (pending == null) {
            finish()
            return
        }
        request = pending
        pending.presenter = this
        try {
            picking = true
            pending.start(this, PICK)
        } catch (error: RuntimeException) {
            pending.fail(error)
        }
    }

    @Suppress("DEPRECATION")
    override fun onActivityResult(code: Int, result: Int, data: Intent?) {
        super.onActivityResult(code, result, data)
        val pending = request ?: return
        if (code != PICK || !picking) return
        picking = false
        if (result == RESULT_OK) worker.launch { pending.finish(this@XRackPickerActivity, data) }
        else pending.complete(null)
    }

    @Suppress("DEPRECATION")
    internal fun closePicker() {
        request = null
        if (picking && !isDestroyed) finishActivity(PICK)
        picking = false
        worker.cancel()
        if (!isDestroyed && !isFinishing) finish()
    }

    override fun onDestroy() {
        request?.complete(null)
        super.onDestroy()
    }

    private companion object { const val PICK = 1 }
}
