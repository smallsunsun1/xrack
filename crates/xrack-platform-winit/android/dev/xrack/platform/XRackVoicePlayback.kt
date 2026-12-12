package dev.xrack.platform

import android.app.Activity
import android.os.Looper
import java.util.concurrent.atomic.AtomicLong

enum class XRackVoicePlaybackWrite { Accepted, Opening, Stopped }

/** Foreground PCM output. A worker owns the system audio device. */
class XRackVoicePlayback private constructor(
    token: Long,
    private val lifecycle: XRackApplicationLifecycle,
) : AutoCloseable {
    private val handle = AtomicLong(token)
    init { lifecycle.onBackground = ::close }

    /**
     * Offer one 48 kHz mono frame from any thread. A full buffer drops its oldest samples.
     * Opening does not queue the frame. Focus loss or disconnecting the active output
     * discards pending audio and returns Stopped. Start a new player for fresh frames.
     */
    fun enqueue(frame: XRackVoiceFrame): XRackVoicePlaybackWrite {
        require(frame.samples.size == XRackVoiceCapture.SAMPLES_PER_FRAME) {
            "XRack voice frames require exactly 480 samples."
        }
        val token = handle.get()
        if (token == 0L) return XRackVoicePlaybackWrite.Stopped
        return when (XRackVoiceNative.pushPlayback(token, frame.sequence, frame.samples)) {
            0 -> XRackVoicePlaybackWrite.Stopped
            1 -> XRackVoicePlaybackWrite.Accepted
            2 -> XRackVoicePlaybackWrite.Opening
            else -> error("Could not queue the XRack voice frame.")
        }
    }

    /** Number of mono samples consumed by the current audio device, without underrun padding. */
    fun playedSamples(): Long {
        val token = handle.get()
        return if (token == 0L) 0 else XRackVoiceNative.playedSamples(token)
    }

    override fun close() {
        check(Looper.myLooper() === Looper.getMainLooper()) { "Close voice playback on the main thread." }
        val token = handle.getAndSet(0)
        if (token == 0L) return
        XRackVoiceNative.closePlayback(token)
        lifecycle.close()
    }

    companion object {
        fun start(activity: Activity): XRackVoicePlayback {
            val lifecycle = XRackApplicationLifecycle(activity)
            try {
                check(lifecycle.state.value == XRackApplicationState.Active) { "Voice playback requires a focused Activity." }
                val token = XRackVoiceNative.openPlayback(activity)
                check(token != 0L) { "Could not start voice playback." }
                return XRackVoicePlayback(token, lifecycle)
            } catch (error: Exception) {
                lifecycle.close()
                throw error
            }
        }
    }
}
