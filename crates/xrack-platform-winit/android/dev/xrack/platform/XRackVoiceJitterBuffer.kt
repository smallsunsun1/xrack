package dev.xrack.platform

/** Single-consumer receive queue. Call nextFrame every 10 ms on the playout clock.
 * Sequence numbers are monotonically increasing frame indices within one stream.
 */
class XRackVoiceJitterBuffer(private val prefill: Int = 3, private val capacity: Int = 32) {
    init { require(prefill in 1..capacity && capacity <= 512) }
    private val pending = sortedMapOf<Long, XRackVoiceFrame>()
    private var next: Long? = null
    private var started = false
    private var gaps = 0
    var concealedFrames = 0L
        private set
    var droppedFrames = 0L
        private set

    fun reset() {
        pending.clear()
        next = null
        started = false
        gaps = 0
        concealedFrames = 0
        droppedFrames = 0
    }

    /** Reject duplicate and late frames. A large forward gap starts a fresh prefill. */
    fun offer(frame: XRackVoiceFrame): Boolean {
        val sequence = frame.sequence
        require(sequence in 0 until Long.MAX_VALUE)
        require(frame.samples.size == XRackVoiceCapture.SAMPLES_PER_FRAME && frame.samples.all { it.isFinite() })
        val cursor = next ?: pending.keys.firstOrNull() ?: sequence
        if (pending.containsKey(sequence) ||
            (sequence < cursor && (next != null || pending.lastKey() - sequence >= capacity))) {
            droppedFrames++
            return false
        }
        if (sequence - cursor >= capacity) {
            droppedFrames += pending.size
            pending.clear()
            next = sequence
            started = false
            gaps = 0
        }
        pending[sequence] = frame.copy(samples = frame.samples.copyOf())
        return true
    }

    fun nextFrame(): XRackVoiceFrame? {
        val index = next ?: pending.keys.firstOrNull() ?: return null
        if (!started && pending.size < prefill) return null
        if (index == Long.MAX_VALUE) return null
        started = true
        next = index + 1
        val frame = pending.remove(index)
        if (frame != null) {
            gaps = 0
            return frame
        }
        concealedFrames++
        if (++gaps >= prefill && pending.isEmpty()) {
            started = false
            gaps = 0
        }
        return XRackVoiceFrame(index, FloatArray(XRackVoiceCapture.SAMPLES_PER_FRAME))
    }
}
