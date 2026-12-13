package dev.xrack.platform

import android.content.Context
import android.util.AtomicFile
import java.io.File
import java.io.FileNotFoundException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONObject

/** A routing hint, not a credential. Validate the destination and authorization in the app. */
data class XRackDelivery(val id: String, val route: String) {
    init {
        require(XRackServices.validDelivery(id, route)) { "Invalid XRack delivery" }
    }

    companion object {
        /** Pass RemoteMessage.data and RemoteMessage.messageId or notification intent extras. */
        fun fromPush(data: Map<String, String>, messageId: String? = null): XRackDelivery? {
            val id = data["xrack_id"] ?: messageId ?: return null
            val route = data["xrack_route"] ?: return null
            return try { XRackDelivery(id, route) } catch (_: IllegalArgumentException) { null }
        }
    }
}

/** Durable single-process FIFO. Acknowledge only after the app has handled the head. */
class XRackDeliveryInbox(context: Context) {
    private val file = AtomicFile(File(context.noBackupFilesDir, "xrack-deliveries-v1.json"))
    private companion object {
        val lock = Any()
        val consumer = Mutex()
        val revision = MutableStateFlow(0L)
    }

    private fun read(): ByteArray? = try {
        file.readFully()
    } catch (_: FileNotFoundException) {
        if (file.baseFile.exists()) throw java.io.IOException("Unreadable XRack delivery inbox")
        null
    }

    private fun write(state: ByteArray) {
        val out = file.startWrite()
        try {
            out.write(state)
            out.fd.sync()
            file.finishWrite(out)
        } catch (error: Exception) {
            file.failWrite(out)
            throw error
        }
    }

    /** False is a replay. A full queue throws rather than discarding an unhandled event. */
    suspend fun enqueue(event: XRackDelivery): Boolean = withContext(Dispatchers.IO) {
        synchronized(lock) {
            val updated = XRackServices.delivery(read(), event.id, event.route) ?: return@synchronized false
            write(updated)
            revision.value += 1
            true
        }
    }

    /**
     * Collect in a foreground lifecycle scope. A delivery persisted by another
     * service in this process wakes the collector immediately. A failed handler
     * leaves the head available for retry, including after process recreation.
     */
    suspend fun consume(handler: suspend (XRackDelivery) -> Unit) {
        revision.collect {
            consumer.withLock {
                while (true) {
                    val event = peek() ?: break
                    currentCoroutineContext().ensureActive()
                    handler(event)
                    // Once the UI committed, complete the acknowledgement even
                    // if onPause cancels this scope during the write.
                    if (!withContext(NonCancellable) { acknowledge(event.id) }) break
                }
            }
        }
    }

    suspend fun peek(): XRackDelivery? = withContext(Dispatchers.IO) {
        synchronized(lock) {
            val bytes = XRackServices.delivery(read(), null, null) ?: return@synchronized null
            val first = JSONObject(bytes.decodeToString())
            XRackDelivery(first.getString("id"), first.getString("route"))
        }
    }

    suspend fun acknowledge(id: String): Boolean = withContext(Dispatchers.IO) {
        synchronized(lock) {
            val updated = XRackServices.delivery(read(), id, null) ?: return@synchronized false
            write(updated)
            true
        }
    }
}
