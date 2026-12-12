package dev.xrack.platform

import android.app.Activity
import android.os.Looper
import java.io.File
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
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

/** Records microphone input to a new WAV file. Call on the main thread. */
class XRackVoiceRecorder private constructor(
    private var token: Long,
    private val destination: File,
    private val lifecycle: XRackApplicationLifecycle,
) : AutoCloseable {
    data class Status(val samples: Long, val finished: Boolean)

    init { lifecycle.onBackground = ::stop }

    fun status(): Status {
        check(Looper.myLooper() === Looper.getMainLooper() && token != 0L) {
            "Read the open voice recorder on the main thread."
        }
        val samples = LongArray(1)
        val result = XRackVoiceNative.recorderStatus(token, samples)
        check(result >= 0) { "Voice recording failed." }
        return Status(samples[0], result == 1)
    }

    suspend fun awaitRecording(): File {
        while (!status().finished) delay(50)
        return destination
    }

    /** Stop recording and publish the finished file. */
    fun stop() {
        check(Looper.myLooper() === Looper.getMainLooper()) { "Stop voice recording on the main thread." }
        if (token != 0L) XRackVoiceNative.stopRecorder(token)
    }

    /** Closing an active recorder without a stop request discards the partial file. */
    override fun close() {
        check(Looper.myLooper() === Looper.getMainLooper()) { "Close the voice recorder on the main thread." }
        if (token == 0L) return
        XRackVoiceNative.closeRecorder(token)
        token = 0L
        lifecycle.close()
    }

    companion object {
        /** Obtain RECORD_AUDIO permission and wait for the Activity to regain focus before starting. */
        fun start(activity: Activity, destination: File, maxSeconds: Int = 300): XRackVoiceRecorder {
            require(maxSeconds > 0 && destination.isAbsolute) { "Provide an absolute recording path and a positive duration." }
            val lifecycle = XRackApplicationLifecycle(activity)
            try {
                check(lifecycle.state.value == XRackApplicationState.Active) { "Voice recording requires a focused Activity." }
                check(XRackMediaPermissions.status(activity, XRackMediaPermissions.Permission.MICROPHONE) ==
                    XRackMediaPermissions.Status.GRANTED) { "Microphone access is unavailable." }
                val token = XRackVoiceNative.openRecorder(destination.path, maxSeconds)
                check(token != 0L) { "Could not start voice recording." }
                return XRackVoiceRecorder(token, destination, lifecycle)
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
    @JvmStatic external fun openRecorder(path: String, maxSeconds: Int): Long
    @JvmStatic external fun recorderStatus(token: Long, samples: LongArray): Int
    @JvmStatic external fun stopRecorder(token: Long)
    @JvmStatic external fun closeRecorder(token: Long)
    @JvmStatic external fun openPlayback(context: android.content.Context): Long
    @JvmStatic external fun pushPlayback(token: Long, sequence: Long, samples: FloatArray): Int
    @JvmStatic external fun playedSamples(token: Long): Long
    @JvmStatic external fun closePlayback(token: Long)
}
