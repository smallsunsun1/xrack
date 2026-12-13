package dev.xrack.platform

import android.content.Context
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Stores explicit UI snapshots in the application's private files directory. */
class XRackStateStore(context: Context) {
    private val directory = context.applicationContext.filesDir.absolutePath

    init {
        System.loadLibrary("xrack_mobile_runtime")
    }

    /** Read a snapshot for [XRackSurfaceView.open], or null if the key is absent. */
    suspend fun load(key: String): ByteArray? = withContext(Dispatchers.IO) {
        nativeLoad(directory, key)
    }

    /** Replace the snapshot atomically. Capture the component state on the UI thread first. */
    suspend fun save(key: String, state: ByteArray) {
        val snapshot = state.copyOf()
        withContext(Dispatchers.IO) { nativeSave(directory, key, snapshot) }
    }

    /** Write only if the stored bytes equal [expected]. Null means absent.
     * A null replacement deletes the key. A conflict returns false.
     */
    suspend fun compareExchange(key: String, expected: ByteArray?, replacement: ByteArray?): Boolean {
        val base = expected?.copyOf()
        val next = replacement?.copyOf()
        return withContext(Dispatchers.IO) { nativeCompareExchange(directory, key, base, next) }
    }

    /** Delete the snapshot and report whether it existed. */
    suspend fun remove(key: String): Boolean = withContext(Dispatchers.IO) {
        nativeRemove(directory, key)
    }

    /** Keep one writer per key and close it when the owning screen is destroyed. */
    fun writer(key: String, intervalMillis: Long = 300): XRackStateWriter {
        require(intervalMillis >= 0) { "The write interval must be nonnegative" }
        return XRackStateWriter(directory, key, intervalMillis)
    }

    /** Copy the version read before editing. Null expects an absent record.
     * On conflict, review the latest snapshot and start a new writer.
     */
    fun guardedWriter(key: String, expected: ByteArray?, intervalMillis: Long = 300): XRackStateWriter {
        require(intervalMillis >= 0) { "The write interval must be nonnegative" }
        return XRackStateWriter(directory, key, intervalMillis, guarded = true, expected = expected)
    }

    private external fun nativeLoad(directory: String, key: String): ByteArray?
    private external fun nativeSave(directory: String, key: String, state: ByteArray)
    private external fun nativeCompareExchange(
        directory: String, key: String, expected: ByteArray?, replacement: ByteArray?,
    ): Boolean
    private external fun nativeRemove(directory: String, key: String): Boolean
}

enum class XRackStateWriteOutcome { APPLIED, SUPERSEDED }

class XRackStateWriteConflictException : java.io.IOException("The saved state changed in another editor")

/** Serializes snapshots for one key. Pending changes coalesce without extending the deadline. */
class XRackStateWriter internal constructor(
    directory: String, key: String, intervalMillis: Long, guarded: Boolean = false, expected: ByteArray? = null,
) : AutoCloseable {
    private var handle = if (guarded) nativeOpenGuarded(directory, key, expected, intervalMillis)
        else nativeOpen(directory, key, intervalMillis)

    /** Copies and queues immediately. Null removes the key. Cancelling the observer leaves the write queued. */
    @Synchronized
    fun stage(state: ByteArray?): Deferred<XRackStateWriteOutcome> {
        check(handle != 0L) { "The XRack state writer is closed" }
        val completion = Completion()
        nativeStage(handle, state, completion)
        return completion.result
    }

    /** Skip the batching delay. Await the staged result for confirmation. */
    @Synchronized
    fun requestFlush() {
        check(handle != 0L) { "The XRack state writer is closed" }
        nativeFlush(handle)
    }

    /** Request a final flush and release the worker without blocking this thread. */
    @Synchronized
    override fun close() {
        val current = handle
        handle = 0
        if (current != 0L) nativeClose(current)
    }

    private class Completion {
        val result = CompletableDeferred<XRackStateWriteOutcome>()

        @Suppress("unused") // Called through JNI from the writer or a replacing producer.
        fun finish(outcome: Int, message: String?) {
            when (outcome) {
                1 -> result.complete(XRackStateWriteOutcome.APPLIED)
                0 -> result.complete(XRackStateWriteOutcome.SUPERSEDED)
                -2 -> result.completeExceptionally(XRackStateWriteConflictException())
                else -> result.completeExceptionally(java.io.IOException(message))
            }
        }
    }

    private external fun nativeOpen(directory: String, key: String, intervalMillis: Long): Long
    private external fun nativeOpenGuarded(
        directory: String, key: String, expected: ByteArray?, intervalMillis: Long,
    ): Long
    private external fun nativeStage(handle: Long, state: ByteArray?, completion: Completion)
    private external fun nativeFlush(handle: Long)
    private external fun nativeClose(handle: Long)
}
