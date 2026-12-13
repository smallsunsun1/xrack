package dev.xrack.platform

/** One timeline per stream. Use from a single playout task at 10 ms intervals. */
class XRackVoiceJitterBuffer(private val prefill: Int = 3, capacity: Int = 32) {
    init { require(prefill in 1..capacity && capacity <= 512) }

    // Rust schedules slots. Keep PCM on the JVM so JNI never copies audio.
    private val state = LongArray(4 + capacity)
    private val frames = arrayOfNulls<XRackVoiceFrame>(capacity)
    val concealedFrames: Long get() = state[2]
    val droppedFrames: Long get() = state[3]

    fun reset() {
        state.fill(0)
        frames.fill(null)
    }

    fun offer(frame: XRackVoiceFrame): Boolean {
        require(frame.sequence in 0 until Long.MAX_VALUE)
        require(frame.samples.size == XRackVoiceCapture.SAMPLES_PER_FRAME && frame.samples.all { it.isFinite() })
        val slot = XRackServices.jitter(state, prefill, frame.sequence)
        if (slot < 0) return false
        frames[slot] = frame.copy(samples = frame.samples.copyOf())
        return true
    }

    fun nextFrame(): XRackVoiceFrame? =
        when (val slot = XRackServices.jitter(state, prefill, -1)) {
            -1 -> null
            -2 -> XRackVoiceFrame(state[0] - 1, FloatArray(XRackVoiceCapture.SAMPLES_PER_FRAME))
            else -> checkNotNull(frames[slot]).also { frames[slot] = null }
        }
}
