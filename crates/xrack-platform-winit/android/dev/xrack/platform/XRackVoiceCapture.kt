package dev.xrack.platform

import android.app.Activity
import android.os.Looper
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

/** Ten milliseconds of 48 kHz mono PCM. A gap in sequence numbers indicates lost frames. */
data class XRackVoiceFrame(val sequence: Long, val samples: FloatArray)

/** Foreground microphone capture. Close it on the main thread when done. */
class XRackVoiceCapture private constructor(
    token: Long,
    private val lifecycle: XRackApplicationLifecycle,
) : AutoCloseable {
    private val handle = AtomicLong(token)
    init { lifecycle.onBackground = ::close }

    /** Reads on a worker. Returns null once capture stops. */
    suspend fun nextFrame(): XRackVoiceFrame? = withContext(Dispatchers.IO) {
        val samples = FloatArray(SAMPLES_PER_FRAME)
        val sequence = LongArray(1)
        var token = handle.get()
        while (token != 0L) {
            ensureActive()
            when (XRackVoiceNative.read(token, samples, sequence)) {
                0 -> return@withContext null
                1 -> return@withContext XRackVoiceFrame(sequence[0], samples)
                2 -> token = handle.get()
                else -> error("Could not read the XRack microphone.")
            }
        }
        null
    }

    override fun close() {
        check(Looper.myLooper() === Looper.getMainLooper()) { "Close microphone capture on the main thread." }
        val token = handle.getAndSet(0)
        if (token == 0L) return
        XRackVoiceNative.close(token)
        lifecycle.close()
    }

    companion object {
        const val SAMPLE_RATE = 48_000
        const val SAMPLES_PER_FRAME = 480

        /** Call after the host has obtained RECORD_AUDIO permission and regained focus. */
        fun start(activity: Activity): XRackVoiceCapture {
            val lifecycle = XRackApplicationLifecycle(activity)
            try {
                check(lifecycle.state.value == XRackApplicationState.Active) { "Microphone capture requires a focused Activity." }
                check(XRackMediaPermissions.status(activity, XRackMediaPermissions.Permission.MICROPHONE) ==
                    XRackMediaPermissions.Status.GRANTED) { "Microphone access is unavailable." }
                val token = XRackVoiceNative.start()
                check(token != 0L) { "Could not start microphone capture." }
                return XRackVoiceCapture(token, lifecycle)
            } catch (error: Exception) {
                lifecycle.close()
                throw error
            }
        }
    }
}

internal object XRackVoiceNative {
    init { System.loadLibrary("xrack_mobile_runtime") }

    @JvmStatic external fun start(): Long
    @JvmStatic external fun read(token: Long, samples: FloatArray, sequence: LongArray): Int
    @JvmStatic external fun close(token: Long)
    @JvmStatic external fun openPlayback(): Long
    @JvmStatic external fun pushPlayback(token: Long, sequence: Long, samples: FloatArray): Int
    @JvmStatic external fun playedSamples(token: Long): Long
    @JvmStatic external fun closePlayback(token: Long)
}
