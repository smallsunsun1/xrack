package dev.xrack.platform

/** UI-thread samples of host work, including submission waits. */
class XRackFrameProfiler(capacity: Int = 600) {
    data class Summary(
        val samples: Int, val submitted: Int, val overBudget: Int,
        val p50Ms: Double, val p95Ms: Double, val maxMs: Double,
    )

    init { require(capacity in 1..65536) }
    internal val stages = LongArray(8)
    private val history = LongArray(capacity * 10)
    private var written = 0L

    // No additional JNI call or allocation in the display callback.
    internal fun record(nanos: Long, submitted: Boolean) {
        val offset = (written % (history.size / 10)).toInt() * 10
        history[offset] = if (submitted) 1L else 0L
        history[offset + 1] = nanos.coerceAtLeast(0)
        stages.copyInto(history, offset + 2)
        written++
    }

    fun reset() { written = 0 }
    fun csv(): String = XRackServices.profileCsv(history, written)

    fun summary(budgetMs: Double = 1000.0 / 60): Summary {
        require(budgetMs.isFinite() && budgetMs > 0)
        val a = XRackServices.profileSummary(history, written, budgetMs)
        return Summary(a[0].toInt(), a[1].toInt(), a[2].toInt(), a[3], a[4], a[5])
    }
}
