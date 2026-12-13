package dev.xrack.platform

/** UI-thread samples of host work, including submission waits, not GPU presentation. */
class XRackFrameProfiler(capacity: Int = 600) {
    data class Summary(
        val samples: Int, val submitted: Int, val overBudget: Int,
        val p50Ms: Double, val p95Ms: Double, val maxMs: Double,
    )

    private val durations = LongArray(capacity.also { require(it in 1..65536) })
    private val submissions = BooleanArray(capacity)
    internal val stages = LongArray(8)
    private val history = LongArray(capacity * stages.size)
    private var next = 0
    private var count = 0

    internal fun record(nanos: Long, submitted: Boolean) {
        durations[next] = nanos.coerceAtLeast(0)
        submissions[next] = submitted
        stages.copyInto(history, next * stages.size)
        next = (next + 1) % durations.size
        count = minOf(count + 1, durations.size)
    }

    fun reset() { next = 0; count = 0 }

    /** Chronological, exclusive wall times in ns. The host column includes SDK work outside Rust. */
    fun csv(): String = buildString {
        appendLine("submitted,total_ns,scene_ns,layout_ns,acquire_ns,paint_ns,encode_ns,submit_ns,present_ns,bridge_ns,host_ns")
        repeat(count) { position ->
            val i = (next - count + durations.size + position) % durations.size
            append(if (submissions[i]) 1 else 0).append(',').append(durations[i])
            var remaining = durations[i]
            for (phase in stages.indices) {
                val value = history[i * stages.size + phase]
                append(',').append(value)
                remaining -= value
            }
            append(',').appendLine(remaining.coerceAtLeast(0))
        }
    }

    fun summary(budgetMs: Double = 1000.0 / 60): Summary {
        require(budgetMs.isFinite() && budgetMs > 0)
        val ms = DoubleArray(count) { durations[it] / 1_000_000.0 }
        ms.sort()
        fun percentile(p: Int) = if (count == 0) 0.0 else ms[(p * count - 1) / 100]
        return Summary(count, (0 until count).count { submissions[it] },
            ms.count { it > budgetMs }, percentile(50), percentile(95), percentile(100))
    }
}
